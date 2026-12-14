//! `efr notice` (hidden): the rows above a waiting prompt (D1 of plan r017 slice 2,
//! ADR 0032, LN7-Wake). efrd marks the line of the notice file of the end of a job
//! notice turn and of each job row with `view:<conversation>:<first seq>-<last seq>`;
//! the zsh plugin runs `efr notice` once for the marked lines that follow one another,
//! with each mark as an argument, stdin from `/dev/null` and stdout on the terminal.
//!
//! Its stdout is the terminal, never a pipe, so the rows have the width, the colours,
//! the glyphs and the rendered Markdown of every other command (`TermFacts`): when
//! stdout is no terminal it writes nothing and fails. It reads the events of each mark
//! with `conversation.history`, which pages back from the newest event: the first read
//! asks for the events of the range and [`MARGIN`] more, and a read with the cursor
//! follows only while the page does not reach the first event of the range, at most
//! [`READS`] reads. The rows come from the transcript of `efr history`
//! ([`super::notice_rows`]): a job row, or the head row of the turn, its work, its
//! answer cut to the room of a held text, and its end rows.
//!
//! All rows go out in one write, or none: on any fault (a mark that is not one, a
//! failed read, a range that the reads do not reach, [`DEADLINE`] passed) it writes
//! nothing and exits 1, and the plugin prints the plain text that efrd wrote. It reads
//! no key and no stdin.

use std::future::Future;
use std::time::Duration;

use efr_protocol::{
    ConversationHistory, ConversationHistoryResult, ConversationId, Event, EventEnvelope, Method,
    Origin, PageCursor, Seq,
};
use efr_stdx::time::Clock as _;

use super::{Shown, head_of, notice_rows};
use crate::cli::NoticeArgs;
use crate::context::Context;
use crate::error::CliError;
use crate::format::fold::{TALK_ROWS, Talk};
use crate::live::effective_width;
use crate::output::Output;

/// The longest run of `efr notice`, from the connection to the last row: a waiting
/// prompt waits for it.
const DEADLINE: Duration = Duration::from_secs(1);

/// The events that the first read asks for beyond the range: the events that came after
/// its end, such as the rows of other jobs, until the plugin ran.
const MARGIN: u64 = 20;

/// The most events that one read asks for: efrd gives at most this many.
const MOST: u64 = 500;

/// The most reads of one mark.
const READS: usize = 3;

/// One marked range: the events `first` to `last` of a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) conversation: ConversationId,
    pub(crate) first: Seq,
    pub(crate) last: Seq,
}

impl Mark {
    /// The mark `text`, `<conversation id>:<first seq>-<last seq>` with `first <= last`;
    /// `None` for any other text.
    pub(crate) fn parse(text: &str) -> Option<Mark> {
        let (conversation, range) = text.split_once(':')?;
        let (first, last) = range.split_once('-')?;
        let number = |digits: &str| {
            digits.bytes().all(|byte| byte.is_ascii_digit()).then(|| digits.parse::<u64>().ok())?
        };
        let (first, last) = (number(first)?, number(last)?);
        (first <= last).then_some(Mark {
            conversation: conversation.parse().ok()?,
            first: Seq::new(first),
            last: Seq::new(last),
        })
    }
}

pub(crate) async fn run(
    ctx: &Context,
    out: &mut Output,
    args: &NoticeArgs,
) -> Result<(), CliError> {
    // NOTE: off a terminal the rows would be raw Markdown with no width (finding 17).
    if !ctx.term.formats_stdout() {
        return Err(CliError::NoticeNotShown);
    }
    let marks: Vec<Mark> = args
        .marks
        .iter()
        .map(|mark| Mark::parse(mark))
        .collect::<Option<_>>()
        .ok_or(CliError::NoticeNotShown)?;
    let rows = match ctx.clock.timeout(DEADLINE, rows(ctx, &marks)).await {
        Ok(Ok(rows)) if !rows.is_empty() => rows,
        Ok(Err(error)) => {
            tracing::debug!(%error, "the rows of a notice could not be read");
            return Err(CliError::NoticeNotShown);
        }
        _ => return Err(CliError::NoticeNotShown),
    };
    out.out(&rows)
}

/// The rows of `marks`, one after the other.
async fn rows(ctx: &Context, marks: &[Mark]) -> Result<String, CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    let size = ctx.screen.size();
    let options = ctx.render_options(effective_width(size));
    let room = if size.rows == 0 { TALK_ROWS } else { Talk::room(size.rows) };
    let mut text = String::new();
    for mark in marks {
        let read = |cursor, limit| {
            let method = Method::ConversationHistory(ConversationHistory {
                conversation_id: mark.conversation,
                cursor,
                limit: Some(limit),
            });
            let client = &client;
            async move { Ok(client.call::<ConversationHistoryResult>(method).await?) }
        };
        let events = range_events(mark, read).await?;
        // NOTE: only the head row of a turn names the title of the conversation.
        let turn = matches!(events.first(), Some(envelope) if envelope.event.turn_id().is_some());
        let head =
            if turn { head_of(&client, mark.conversation, options.glyphs()).await } else { None };
        let shown = Shown {
            options: &options,
            verbose: false,
            last: false,
            home: ctx.home.as_deref(),
            scratch_root: Some(&client.hello().paths.scratch_root),
            zone: &ctx.time_zone,
            head: head.as_ref(),
            file_links: !ctx.term.ssh,
            links: None,
            last_undone: false,
        };
        let page = ConversationHistoryResult { events, next_cursor: None };
        text.push_str(&notice_rows(mark.conversation, &page, &shown, room));
    }
    Ok(text)
}

/// The events of `mark`, read with `read(cursor, limit)`: the events of the range and
/// [`MARGIN`] more first, then, while the events so far do not reach the first one of
/// the range, the page before them with as many events as can stand between, at most
/// [`READS`] reads. For the range of a turn, only the events of that turn: the rows of
/// other jobs in it have lines of their own. Fails when the reads do not reach the first
/// event.
pub(crate) async fn range_events<F, R>(
    mark: &Mark,
    mut read: F,
) -> Result<Vec<EventEnvelope>, CliError>
where
    F: FnMut(Option<PageCursor>, u32) -> R,
    R: Future<Output = Result<ConversationHistoryResult, CliError>>,
{
    let (first, last) = (mark.first.get(), mark.last.get());
    let limit = |events: u64| u32::try_from(events.clamp(1, MOST)).unwrap_or(u32::MAX);
    let mut events: Vec<EventEnvelope> = Vec::new();
    let mut ask = (None, limit(last - first + 1 + MARGIN));
    for _ in 0..READS {
        let page = read(ask.0, ask.1).await?;
        let mut older = page.events;
        older.append(&mut events);
        events = older;
        match (events.first().map(|envelope| envelope.seq.get()), page.next_cursor) {
            (Some(oldest), Some(cursor)) if oldest > first => {
                ask = (Some(cursor), limit(oldest - first));
            }
            _ => break,
        }
    }
    events.retain(|envelope| (mark.first..=mark.last).contains(&envelope.seq));
    let Some(start) = events.first().filter(|envelope| envelope.seq == mark.first) else {
        return Err(CliError::NoticeNotShown);
    };
    // NOTE: the range of a turn starts at its first `job_notice`; an event of a turn
    // that is no such notice starts no range.
    match &start.event {
        Event::JobNotice { turn_id, woke: true, .. } => {
            let turn = *turn_id;
            events.retain(|envelope| envelope.event.turn_id() == Some(turn));
        }
        event if event.turn_id().is_some() => return Err(CliError::NoticeNotShown),
        _ => {}
    }
    Ok(events)
}

#[cfg(test)]
mod tests;
