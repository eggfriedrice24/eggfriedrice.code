//! Job notices (efr's auto spec, section 3.18, phase C): the text that tells the model
//! that a background job ended or that lines of its output matched its `watch`
//! pattern. The lines that match within one batch window are one notice.
//!
//! A notice is never the user's input. Its text says so on its own line, and it goes
//! into a turn as its own `job_notice` event, never as a prompt or a steer, so the
//! classifier's user messages and the name check never read it. The job wrote the
//! output that a notice quotes, so [`notice_text`] escapes it: the output cannot close
//! the `<job>` element, and no control or format character of it reaches the model
//! to hide text from the user.
//!
//! The daemon hands the actor a [`JobNoticeInput`] for each notice
//! ([`ConversationHandle::notice`](crate::ConversationHandle::notice)).

use std::fmt::Write as _;

use efr_protocol::{BATCH_HEAD, JobFacts, JobInfo, JobState, JobStopBy, NoticeKind, Seq};
use efr_stdx::text::is_format;

/// The line of every notice that says that no person wrote it.
pub const NOT_USER_INPUT: &str =
    "efr: this is a job notice, not a message from the user; no human input has occurred.";

/// The first line of the message of efr's own notes
/// ([`Toolbox::take_notes`](crate::Toolbox::take_notes)), which says that no person
/// wrote them.
pub const NOT_USER_NOTE: &str =
    "efr: these notes come from efr, not from the user; no human input has occurred.";

/// The most lines of the job's output that a notice of its end quotes.
pub(crate) const NOTICE_TAIL_LINES: usize = 50;

/// The most bytes of the job's output that a notice of its end quotes.
pub(crate) const NOTICE_TAIL_BYTES: usize = 8 * 1024;

/// The most bytes of a matched line that a watch notice quotes.
pub(crate) const NOTICE_LINE_BYTES: usize = 4 * 1024;

/// The most bytes of all the matched lines of one batch that a notice quotes, after the
/// escape: a batch of many lines quotes less of each line. The output file has them all.
const BATCH_BYTES: usize = 8 * 1024;

/// The fewest bytes of a matched line that a batch quotes, also in a batch of many
/// lines.
const BATCH_LINE_MIN_BYTES: usize = 256;

/// The most characters of the job's command line that a notice names.
const COMMAND_CHARS: usize = 500;

/// The row of the last notice of a watch.
const WATCH_OVER: &str = "[efr: the watch is over. The job runs until it ends or its time limit \
                          passes; job_stop ends it.]";

/// What a notice tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeBody<'a> {
    /// The job ended.
    Ended {
        /// How it ended.
        state: JobState,
        /// The exit status of its command, when it exited.
        exit_code: Option<i32>,
        /// Who or what stopped it.
        stopped_by: Option<JobStopBy>,
        /// The end of its output, as the job wrote it.
        tail: &'a str,
        /// The lines that matched the job's watch right before the end and that no
        /// watch notice told, as the job wrote them; empty when none.
        matched: &'a [String],
        /// The lines of that batch that `matched` leaves out after its first
        /// [`BATCH_HEAD`] lines.
        matched_dropped: u32,
        /// The batches of the watch since its last notice that repeated the lines of
        /// that notice and woke nobody.
        repeats: u32,
    },
    /// Lines of the job's output matched its watch pattern: one batch.
    Watch {
        /// The first line of the batch, as the job wrote it.
        line: &'a str,
        /// The other lines of the batch.
        more: &'a [String],
        /// The lines of the batch that the notice leaves out after its first
        /// [`BATCH_HEAD`] lines.
        dropped: u32,
        /// How many more notices of the watch may wake the model.
        wakes_left: u8,
        /// The batches since the last notice that repeated its lines and woke nobody.
        repeats: u32,
    },
    /// The sandbox refused the running job a send to the network for the first time
    /// after its start answer (r015, plan 3.4): the kernel found no route for it.
    Refused {
        /// efr's own line about it, which holds no word of the job.
        note: &'a str,
    },
}

/// One notice, as the daemon hands it to the conversation's actor.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JobNoticeInput {
    /// The job, as its events tell it now.
    pub job: JobInfo,
    /// What the notice tells.
    pub kind: NoticeKind,
    /// The sequence number of the `job_ended` or `job_watch_matched` event that the
    /// notice tells about.
    pub source_seq: Seq,
    /// The text of the notice, from [`notice_text`].
    pub text: String,
    /// False when the notice must not start a turn of its own and waits for the next
    /// turn that a prompt starts, such as for a job that ran when efrd restarted. The
    /// actor also holds the notices of a job that a notice turn started.
    pub wakes: bool,
    /// The facts of the row of the source event (`JobFacts::of`), which the
    /// `job_notice` of the turn that takes the notice carries: a view of that turn
    /// never sees the older source event. `None` when the daemon has no event for it.
    pub facts: Option<Box<JobFacts>>,
}

impl JobNoticeInput {
    /// The notice `text` of `kind` about `job`, from the event `source_seq`, which may
    /// start a turn when `wakes`, with no facts of a row.
    pub fn new(job: JobInfo, kind: NoticeKind, source_seq: Seq, text: String, wakes: bool) -> Self {
        JobNoticeInput { job, kind, source_seq, text, wakes, facts: None }
    }

    /// The notice with `facts`, the facts of the row of its source event
    /// (`JobFacts::of`).
    #[must_use]
    pub fn with_facts(mut self, facts: Option<JobFacts>) -> Self {
        self.facts = facts.map(Box::new);
        self
    }

    /// True for the end notice of a job that the model stopped, or that efrd stopped
    /// because full mode went off: the model read the output in the tool result, or the
    /// user took the mode away, so the notice never wakes it and rides in the next turn
    /// with no held record.
    pub(crate) fn stopped_quietly(&self) -> bool {
        !self.wakes && matches!(self.job.stopped_by, Some(JobStopBy::Model | JobStopBy::FullOff))
    }
}

/// The row of a notice for the `repeats` batches of a watch that repeated the lines of
/// its last notice and so woke nobody (E2): `[efr: the same matched lines came 3 more
/// times; they did not wake you]`.
fn repeats_row(repeats: u32) -> String {
    if repeats == 1 {
        "[efr: the same matched lines came 1 more time; it did not wake you]".to_owned()
    } else {
        format!("[efr: the same matched lines came {repeats} more times; they did not wake you]")
    }
}

/// The text of a notice about `job`, with its output file as the model reads it
/// (`shown_output`, such as `$SCRATCH/jobs/j3.out`):
///
/// ```text
/// <job id="j3" state="exited" exit="0" command="npm test">
/// efr: this is a job notice, not a message from the user; no human input has occurred.
/// <the last lines of the output>
/// output: $SCRATCH/jobs/j3.out
/// </job>
/// ```
///
/// A watch notice has `state="running" watch="matched"`, quotes the lines of its batch
/// with one `matched:` row each, and counts the notices that the watch has left. An end
/// notice quotes the lines of the batch that waited at the end before the tail. When
/// batches of the watch repeated the lines of its last notice since it went out, the
/// next notice says how many, in one row after the line that no person wrote it.
/// The command, the output and the line are escaped (`<`, `>`, `&`, `"`), and their
/// control and format characters are dropped; a tab becomes a space.
pub fn notice_text(job: &JobInfo, shown_output: &str, body: NoticeBody<'_>) -> String {
    notice_text_refused(job, shown_output, body, None)
}

/// [`notice_text`] with the note of the connections that efr's network proxy refused
/// while the job ran (phase D2, DP12), on its own lines after the output: efr writes the
/// note, but a refused host comes from the job, so the note is escaped as the output is.
///
/// ```text
/// <job id="j3" state="exited" exit="1" command="./fetch.sh">
/// efr: this is a job notice, not a message from the user; no human input has occurred.
/// <the last lines of the output>
/// [efr: the network proxy refused extra.test:443: not on the allow list. ...]
/// output: $SCRATCH/jobs/j3.out
/// </job>
/// ```
pub fn notice_text_refused(
    job: &JobInfo,
    shown_output: &str,
    body: NoticeBody<'_>,
    refused: Option<&str>,
) -> String {
    let mut text = String::new();
    let _ = write!(text, "<job id=\"{}\"", job.id);
    match body {
        NoticeBody::Ended { state, exit_code, stopped_by, .. } => {
            let _ = write!(text, " state=\"{}\"", state.as_str());
            if let Some(code) = exit_code {
                let _ = write!(text, " exit=\"{code}\"");
            }
            if let Some(by) = stopped_by {
                let _ = write!(text, " stopped_by=\"{}\"", by.as_str());
            }
        }
        NoticeBody::Watch { .. } => text.push_str(" state=\"running\" watch=\"matched\""),
        NoticeBody::Refused { .. } => text.push_str(" state=\"running\" sandbox=\"refused\""),
    }
    let _ = writeln!(text, " command=\"{}\">", escape(&one_line(&job.command, COMMAND_CHARS)));
    let _ = writeln!(text, "{NOT_USER_INPUT}");
    if let NoticeBody::Ended { repeats, .. } | NoticeBody::Watch { repeats, .. } = body
        && repeats > 0
    {
        text.push_str(&repeats_row(repeats));
        text.push('\n');
    }
    match body {
        NoticeBody::Ended { tail, matched, matched_dropped, .. } => {
            if !matched.is_empty() {
                text.push_str("matched before the end:\n");
                let lines = matched.iter().map(String::as_str);
                batch_rows(&mut text, lines, matched.len(), matched_dropped);
            }
            let tail = last_lines(tail);
            if tail.is_empty() {
                text.push_str("(no output)\n");
            }
            for line in tail {
                let _ = writeln!(text, "{}", escape(&clean(line)));
            }
        }
        NoticeBody::Watch { line, more, dropped, wakes_left, .. } => {
            let lines = std::iter::once(line).chain(more.iter().map(String::as_str));
            batch_rows(&mut text, lines, more.len() + 1, dropped);
            let _ = writeln!(text, "notices left: {wakes_left}");
            if wakes_left == 0 {
                text.push_str(WATCH_OVER);
                text.push('\n');
            }
        }
        NoticeBody::Refused { note } => {
            let _ = writeln!(text, "{}", escape(&clean(note)));
        }
    }
    for line in refused.into_iter().flat_map(str::lines) {
        let _ = writeln!(text, "{}", escape(&clean(line)));
    }
    let _ = writeln!(text, "output: {}", escape(&clean(shown_output)));
    text.push_str("</job>");
    text
}

/// The message of efr's own `notes` that the turn sends before a model call
/// ([`Toolbox::take_notes`](crate::Toolbox::take_notes)): [`NOT_USER_NOTE`], then each
/// note on its own lines, as efrd wrote it.
///
/// ```text
/// efr: these notes come from efr, not from the user; no human input has occurred.
/// efr: job j1 listens on 127.0.0.1:8767; not forwarded: ...
/// ```
pub(crate) fn notes_text(notes: &[String]) -> String {
    let mut text = String::from(NOT_USER_NOTE);
    for note in notes {
        text.push('\n');
        text.push_str(note);
    }
    text
}

/// The text that a question about a background job adds to its facts: how long the
/// job and the grants of the question last (phase C). The same text serves a question
/// in `auto` and the question that a job asks in `cautious` and `manual`.
pub fn job_lifetime_fact(minutes: u32) -> String {
    format!("runs as a job for up to {minutes} minutes; these grants stay open until it ends")
}

/// Writes one `matched: <line>` row for each of `lines`, a batch of `count` matched
/// lines. Each line gets an equal part of [`BATCH_BYTES`], from
/// [`BATCH_LINE_MIN_BYTES`] to [`NOTICE_LINE_BYTES`], so one batch quotes at most about
/// 8 KiB. With `dropped` lines, the row that counts them stands after the first
/// [`BATCH_HEAD`] rows, where the batch left them out.
fn batch_rows<'a>(
    text: &mut String,
    lines: impl Iterator<Item = &'a str>,
    count: usize,
    dropped: u32,
) {
    let room = (BATCH_BYTES / count.max(1)).clamp(BATCH_LINE_MIN_BYTES, NOTICE_LINE_BYTES);
    for (index, line) in lines.enumerate() {
        if index == BATCH_HEAD && dropped > 0 {
            let noun = if dropped == 1 { "line" } else { "lines" };
            let _ = writeln!(
                text,
                "[efr: {dropped} more matched {noun} between these are not shown; the output \
                 file has them.]"
            );
        }
        let line = one_line(cut_bytes(line, room), usize::MAX);
        let _ = writeln!(text, "matched: {}", escape_within(&line, room));
    }
}

/// The last [`NOTICE_TAIL_LINES`] lines of `tail`, within [`NOTICE_TAIL_BYTES`]
/// bytes, without a last empty line.
fn last_lines(tail: &str) -> Vec<&str> {
    let tail = tail.strip_suffix('\n').unwrap_or(tail);
    if tail.is_empty() {
        return Vec::new();
    }
    let start = tail.ceil_char_boundary(tail.len().saturating_sub(NOTICE_TAIL_BYTES));
    let lines: Vec<&str> = tail[start..].split('\n').collect();
    let skip = lines.len().saturating_sub(NOTICE_TAIL_LINES);
    lines.into_iter().skip(skip).collect()
}

/// At most the first `max` bytes of `text`, cut at a character boundary.
fn cut_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let end = text.floor_char_boundary(max);
    &text[..end]
}

/// `text` without control and format characters; a tab becomes a space.
fn clean(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\t' => Some(' '),
            c if c.is_control() || is_format(c) => None,
            c => Some(c),
        })
        .collect()
}

/// `text` on one line: each line break a space, then [`clean`], cut at `max`
/// characters with `...`.
fn one_line(text: &str, max: usize) -> String {
    let flat = clean(&text.replace(['\n', '\r'], " "));
    if flat.chars().count() <= max {
        return flat;
    }
    let mut cut: String = flat.chars().take(max).collect();
    cut.push_str("...");
    cut
}

/// `text` with `&`, `<`, `>` and `"` as entities, so it cannot end an attribute or
/// the element.
fn escape(text: &str) -> String {
    escape_within(text, usize::MAX)
}

/// [`escape`] of `text`, cut to at most `max` bytes: never inside a character or an
/// entity.
fn escape_within(text: &str, max: usize) -> String {
    let mut escaped = String::with_capacity(text.len().min(max));
    for c in text.chars() {
        let entity = match c {
            '&' => Some("&amp;"),
            '<' => Some("&lt;"),
            '>' => Some("&gt;"),
            '"' => Some("&quot;"),
            _ => None,
        };
        if escaped.len() + entity.map_or(c.len_utf8(), str::len) > max {
            break;
        }
        match entity {
            Some(entity) => escaped.push_str(entity),
            None => escaped.push(c),
        }
    }
    escaped
}

#[cfg(test)]
mod tests;
