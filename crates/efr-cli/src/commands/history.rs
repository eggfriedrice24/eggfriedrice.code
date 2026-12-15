//! `efr history`: the recent conversations, or the events of one as a transcript.
//!
//! A conversation is named by its id or by the start of it, which is matched against
//! the listed conversations.
//!
//! Every event stays in the log after a compaction of the model's context, so the
//! transcript shows the whole conversation and marks the place of each compaction with
//! the line that the turn showed, such as `context compacted (auto): 231k -> 24k
//! tokens, kept 3 turns, summary 3.2k`. `--verbose` adds what the user asked the
//! summary to keep and the summary itself.
//!
//! A conversation that came to another terminal shows one muted line at its
//! `terminal_attached` event, such as `picked up in /dev/pts/7`.
//!
//! An interrupted or failed turn completes the text that it had streamed, and an event
//! between the last update and that completion (such as `turn_interrupt_requested`)
//! prints the streamed text first: the completion of the same text then prints nothing,
//! so the partial answer shows once.
//!
//! `--verbose` (`-v`) shows each call in its full form (r016 T11, LN6-Full and
//! LN6-Rules): the whole command, the last output lines and the whole diff, wrapped
//! under its text; a call that efr holds in full also writes its file (`CallFiles`,
//! with file links on, not over SSH). It adds the thought rows (`▸ <title>  thought
//! 4s`), a text before a call in full, the reasons of the reviewer under the row of its
//! call, and the tokens on the done row of a completed turn. An interrupted or failed
//! turn keeps one muted line of tokens, such as `18.2k in, 1.1k out, cache 91%, wrote
//! 1.2k (1h)` (`format::usage_line`). It says when the reviewer asked its model again
//! because it wrote no real reason, and adds one muted line under each shell call that
//! names `needs`: the members with their words, such as `needs: network, view network`,
//! so a view, which has no record, shows too.
//!
//! `--last` shows only the last turn: it reads pages back from the newest until it has
//! the start of that turn. Its head is `turn 4 of 4`, with no blank row under it. On a
//! terminal each answer is one row, `● <first words>… (12 rows)`. `,last` of the zsh
//! plugin and Ctrl+O on an empty line run `efr history --last -v`.
//!
//! `--json` prints the daemon's answer in place of a transcript, for scripts (`json`):
//! the list, the page as it came, or the events of the last turn.
//!
//! Background jobs show as the view shows them: a job's start, its end, a line that
//! matched its `watch` pattern, a notice that did not start a turn and a port that efr
//! forwards or not, with the URL as an OSC 8 link on a terminal. A call that the user
//! moved to a job with Ctrl+B shows `job j3 · output $SCRATCH/jobs/j3.out · ends in 60
//! min` and the exits that the answer to the move covered. A turn that a job notice
//! started shows one head row in the lane where a prompt would stand, `↪ job j1 (CPU
//! monitor): a job notice started this turn (not your input)` (LN7-Wake). `--verbose`
//! adds the text of each notice and the tail of each end, through
//! `format::lines`, so the output of a job cannot drive the terminal.
//!
//! Web search shows as the turn showed it (TM-Web 14, `format::web`): one row for each
//! search and each opened page, in the order of their starts, with the count of results
//! and the time, a failed one with its reason; the list of sources after the answer, and
//! `· 5 searches` on the end line. The whole query shows: on a terminal a long one goes
//! on in the next rows, as a command does. `--verbose` (TM-Web 15) lists the first
//! results under a search, how many more there are and which of them the answer cites,
//! and under an opened page the finds in it.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use efr_protocol::{
    Attachment, CallId, ConversationHistory, ConversationHistoryResult, ConversationId,
    ConversationSummary, ConversationsList, ConversationsListResult, ConversationsRecent,
    ConversationsRecentResult, EffectiveSettings, Event, EventEnvelope, ExitKind, FileChanges,
    JudgeKind, Method, Origin, PageCursor, QuestionId, QuestionOption, Scope, Seq, StoppedCall,
    StoredCopyReason, SwitchedModel, TurnId, TurnUndoInfo, Usage, WebAction, WebResult, WebSource,
};
use efr_render::{
    Glyphs, RenderOptions, display_rows, display_width, render, render_trace, text_width,
};
use efr_transport::client::Client;
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::cli::HistoryArgs;
use crate::context::Context;
use crate::error::CliError;
use crate::follow::call_files::{self, CallFiles};
use crate::follow::{
    Approval, Call, CallEdit, EndFlags, LastLines, Outcome, Refusal, answered_rows, approval_card,
    call_diff, decision_words, expired_words, output_lines, plain_marks, stopped_changes,
};
use crate::format::Pieces;
use crate::format::changes::{HomeChange, TurnFiles};
use crate::format::ending::UNDER;
use crate::format::fold::{self, Form, Proof, Talk, Verdict};
use crate::format::web::{self, End, Ended, Fit};
use crate::format::{
    self, Block, Spacing, Tone, accounts, attach, card, changes, context, ending, full, jobs,
    resume, sandbox,
};
use crate::live::{effective_width, rows_of};
use crate::output::Output;

/// What `--verbose` adds to the reviewer's line when it asked its model again (DV42).
const REASKED: &str = "asked again for a real reason";

/// Conversations asked for per page while matching the start of an id.
const PAGE: u32 = 100;
/// Pages read at most while matching.
const MAX_PAGES: usize = 10;
/// Pages read at most to find the start of the last turn (`--last`).
const LAST_PAGES: usize = 50;
/// The shortest start of an id that is matched; shorter would match nearly all.
pub(crate) const MIN_PREFIX: usize = 4;

pub(crate) async fn run(
    ctx: &Context,
    out: &mut Output,
    args: &HistoryArgs,
) -> Result<(), CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    if args.json {
        return json::print(ctx, out, args, &client).await;
    }
    if args.list {
        let list: ConversationsListResult = client.call(list_method(args)).await?;
        let options = ctx.render_options(effective_width(ctx.screen.size()));
        return out.out(&format::conversations(&list, ctx.clock.now(), &options));
    }
    // NOTE: the bare command shows the conversation that the user most likely means
    // (TM-Commands 4); `--list` lists them.
    let chosen = choose(&client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
    let Some((conversation_id, picked)) = chosen else {
        return out.out("no conversations yet\n");
    };
    let (page, undone) = if args.last {
        let (events, undone) = last_turn(&client, conversation_id, args.limit).await?;
        (ConversationHistoryResult { events, next_cursor: None }, undone)
    } else {
        (client.call(page_method(conversation_id, args)).await?, false)
    };
    let size = ctx.screen.size();
    let options = ctx.render_options(effective_width(size));
    let head = head_of(&client, conversation_id, options.glyphs()).await;
    // NOTE: the files behind the link of a long command are in the runtime dir, which
    // no sandboxed command can write (D15); over SSH no file link goes out.
    let links = (!ctx.term.ssh).then(|| call_files::dir_in(ctx.dirs.runtime()));
    let shown = Shown {
        options: &options,
        verbose: args.verbose,
        last: args.last,
        home: ctx.home.as_deref(),
        scratch_root: Some(&client.hello().paths.scratch_root),
        zone: &ctx.time_zone,
        head: head.as_ref(),
        file_links: !ctx.term.ssh,
        links: links.as_deref(),
        last_undone: undone,
    };
    let mut text = String::new();
    if let Some(picked) = Picked::said(picked) {
        text.push_str(&picked.note("efr history --list lists them all", &options));
    }
    let printed = print(conversation_id, &page, &shown);
    text.push_str(&printed.text);
    if let Some(dir) = links {
        CallFiles::new(dir).write(&printed.files, std::time::SystemTime::from(ctx.clock.now()));
    }
    out.out(&text)
}

/// The `conversations.list` request of `--list`.
fn list_method(args: &HistoryArgs) -> Method {
    let cursor = args.cursor.as_deref().map(PageCursor::new);
    Method::ConversationsList(ConversationsList { cursor, limit: args.limit, tty: None })
}

/// The `conversation.history` request of the page that `args` name.
fn page_method(conversation_id: ConversationId, args: &HistoryArgs) -> Method {
    history_method(conversation_id, args.cursor.as_deref().map(PageCursor::new), args.limit)
}

/// The `conversation.history` request of the page of `conversation_id` before `cursor`
/// (the newest page with no cursor), of at most `limit` events.
fn history_method(
    conversation_id: ConversationId,
    cursor: Option<PageCursor>,
    limit: Option<u32>,
) -> Method {
    Method::ConversationHistory(ConversationHistory { conversation_id, cursor, limit })
}

/// Reads the pages of a conversation's history from the newest back, at most `reads`
/// pages. `read(cursor, ask)` reads one page, the newest with no cursor, and gives what
/// the caller keeps of its events, oldest first, with the cursor of the page before
/// it; `first` is the `ask` of the first read. After each read, `more(page)` sees what
/// that read kept and gives the `ask` of the next read, or `None` when the reads can
/// stop. Gives what all the reads kept, oldest first. Each page is kept once and joined
/// once at the end, so the cost is linear in the events read.
async fn pages_back<E, A, F, R>(
    reads: usize,
    first: A,
    mut read: F,
    mut more: impl FnMut(&[E]) -> Option<A>,
) -> Result<Vec<E>, CliError>
where
    F: FnMut(Option<PageCursor>, A) -> R,
    R: Future<Output = Result<(Vec<E>, Option<PageCursor>), CliError>>,
{
    let mut pages: Vec<Vec<E>> = Vec::new();
    let (mut cursor, mut ask) = (None, first);
    for _ in 0..reads {
        let (page, next) = read(cursor, ask).await?;
        let wanted = more(&page);
        pages.push(page);
        match (next, wanted) {
            (Some(next), Some(wanted)) => (cursor, ask) = (Some(next), wanted),
            _ => break,
        }
    }
    Ok(pages.into_iter().rev().flatten().collect())
}

/// A page of `conversation.history` whose events have the form `E`: typed for the
/// transcript, or the JSON that efrd sent for `--json`. The members are those of
/// [`ConversationHistoryResult`].
#[derive(Debug, Serialize, Deserialize)]
struct Page<E> {
    events: Vec<E>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_cursor: Option<PageCursor>,
}

/// An event of a page as [`last_turn`] keeps it.
trait Logged: DeserializeOwned {
    /// What [`last_turn`] reads of the event.
    fn marks(&self) -> Marks;
}

impl Logged for EventEnvelope {
    fn marks(&self) -> Marks {
        Marks::of(&self.event)
    }
}

impl Logged for serde_json::Value {
    fn marks(&self) -> Marks {
        // NOTE: the event is read once more only for its marks, and the JSON stays as
        // efrd sent it. An event that does not decode has no marks, so `--last --json`
        // leaves it out, as it leaves out an event of a kind that this efr does not know.
        EventEnvelope::deserialize(self).map_or_else(|_| Marks::default(), |e| Marks::of(&e.event))
    }
}

/// What [`last_turn`] reads of one event.
#[derive(Debug, Clone, Copy, Default)]
struct Marks {
    /// The turn of the event ([`Event::turn_id`]).
    turn: Option<TurnId>,
    /// The turn that a `turn_started` starts ([`started`]).
    started: Option<TurnId>,
    /// The turn whose first event this is ([`begins`]).
    begins: Option<TurnId>,
    /// The turn that an `undo_applied` takes back or gives back ([`undo_of`]).
    undo: Option<(TurnId, bool)>,
}

impl Marks {
    fn of(event: &Event) -> Marks {
        Marks {
            turn: event.turn_id(),
            started: started(event),
            begins: begins(event),
            undo: undo_of(event),
        }
    }
}

/// The events of the last turn of `conversation` that started: the newest page, and the
/// pages before it until one holds the start of that turn, at most [`LAST_PAGES`] pages
/// of `limit` events. Only the events of that turn stay. None when no turn started.
/// With them, true when `efr undo` took the turn back ([`undone`]).
async fn last_turn<E: Logged>(
    client: &Client,
    conversation: ConversationId,
    limit: Option<u32>,
) -> Result<(Vec<E>, bool), CliError> {
    let read = |cursor, ()| {
        let method = history_method(conversation, cursor, limit);
        async move {
            let page: Page<E> = client.call(method).await?;
            let events: Vec<(E, Marks)> = page
                .events
                .into_iter()
                .map(|event| {
                    let marks = event.marks();
                    (event, marks)
                })
                .collect();
            Ok((events, page.next_cursor))
        }
    };
    // NOTE: the newest start is in the newest page that holds one, and a turn whose
    // first event a newer page holds is seen once its start is found, so each read
    // looks only at its own page.
    let mut turn = None;
    let mut begun: HashSet<TurnId> = HashSet::new();
    let events = pages_back(LAST_PAGES, (), read, |page: &[(E, Marks)]| {
        turn = turn.or_else(|| page.iter().rev().find_map(|(_, marks)| marks.started));
        begun.extend(page.iter().filter_map(|(_, marks)| marks.begins));
        (!turn.is_some_and(|turn| begun.contains(&turn))).then_some(())
    })
    .await?;
    let Some(turn) = turn else {
        return Ok((Vec::new(), false));
    };
    // NOTE: an `undo_applied` is no event of the turn that it took back (O1).
    let undone = undone(events.iter().filter_map(|(_, marks)| marks.undo)).contains(&turn);
    let events = events
        .into_iter()
        .filter(|(_, marks)| marks.turn == Some(turn))
        .map(|(event, _)| event)
        .collect();
    Ok((events, undone))
}

/// The text of the newest `assistant_message_completed` of `conversation`: the answer of
/// the last turn that has one, also when a newer turn was interrupted or failed before
/// its answer (D17). It reads the newest page, and the pages before it until one holds
/// an answer, at most [`LAST_PAGES`] pages. `None` when no page holds one. `efr copy`
/// copies it.
pub(crate) async fn last_answer(
    client: &Client,
    conversation: ConversationId,
) -> Result<Option<String>, CliError> {
    // NOTE: a read keeps only the answers of its page, so the pages before the answer
    // cost no memory.
    let read = |cursor, ()| {
        let method = history_method(conversation, cursor, None);
        async move {
            let page: ConversationHistoryResult = client.call(method).await?;
            let answers: Vec<String> = page
                .events
                .into_iter()
                .filter_map(|envelope| match envelope.event {
                    Event::AssistantMessageCompleted { text, .. } => Some(text),
                    _ => None,
                })
                .collect();
            Ok((answers, page.next_cursor))
        }
    };
    let mut answers =
        pages_back(LAST_PAGES, (), read, |answers: &[String]| answers.is_empty().then_some(()))
            .await?;
    Ok(answers.pop())
}

/// The turns of `events` that `efr undo` took back ([`undone`]).
fn undone_turns(events: &[EventEnvelope]) -> HashSet<TurnId> {
    undone(events.iter().filter_map(|envelope| undo_of(&envelope.event)))
}

/// The turns that the `undo_applied` events of `undos`, oldest first, took back: each
/// turn whose newest one is an undo, not a redo (O1 of plan r017 slice 2).
fn undone(undos: impl Iterator<Item = (TurnId, bool)>) -> HashSet<TurnId> {
    let mut undone = HashSet::new();
    for (turn, redo) in undos {
        if redo {
            undone.remove(&turn);
        } else {
            undone.insert(turn);
        }
    }
    undone
}

/// The turn that an `undo_applied` takes back, and true when it gives it back (a redo).
fn undo_of(event: &Event) -> Option<(TurnId, bool)> {
    match event {
        Event::UndoApplied { undone_turn_id, redo, .. } => Some((*undone_turn_id, *redo)),
        _ => None,
    }
}

/// The turn of the last `turn_started` of `events`.
fn last_started(events: &[EventEnvelope]) -> Option<TurnId> {
    events.iter().rev().find_map(|envelope| started(&envelope.event))
}

/// The turn that a `turn_started` starts.
fn started(event: &Event) -> Option<TurnId> {
    match event {
        Event::TurnStarted { turn_id, .. } => Some(*turn_id),
        _ => None,
    }
}

/// The turn whose first event `event` is. The prompt of a turn comes before its start; a
/// turn that a job notice started has no prompt, and its notice comes with its start.
fn begins(event: &Event) -> Option<TurnId> {
    match event {
        Event::PromptQueued { turn_id, .. } => Some(*turn_id),
        Event::JobNotice { turn_id, woke: true, .. } => Some(*turn_id),
        _ => None,
    }
}

/// The most conversations of `conversations.recent`, where the head of a transcript
/// finds its title, its place and its turns.
const RECENT_ROWS: u32 = 50;

/// What the head of a transcript says of its conversation (TM-Commands frame 4): its
/// title, its place (`app`, `⌂ home`) and its prompt turns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Head {
    pub(crate) title: Option<String>,
    pub(crate) place: String,
    pub(crate) turns: u32,
}

/// The head of `conversation` from the recent conversations of efrd; `None` when it is
/// not among them or efrd does not answer. The transcript then says what its page
/// knows.
pub(crate) async fn head_of(
    client: &Client,
    conversation: ConversationId,
    glyphs: &Glyphs,
) -> Option<Head> {
    let method = Method::ConversationsRecent(ConversationsRecent {
        tty: None,
        pwd: None,
        limit: Some(RECENT_ROWS),
    });
    let recent: ConversationsRecentResult = match client.call(method).await {
        Ok(recent) => recent,
        Err(error) => {
            tracing::debug!(error = %error, "the head of the transcript could not be read");
            return None;
        }
    };
    let row = recent.conversations.into_iter().find(|row| row.summary.id == conversation)?;
    Some(Head {
        title: row.summary.title,
        place: resume::scope_word(&row.route, row.project.as_deref(), glyphs),
        turns: row.turns,
    })
}

/// Why `efr history --verbose` without a conversation shows the one it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Picked {
    /// The newest conversation of this terminal.
    Terminal,
    /// The newest conversation of all, because this terminal has none.
    Newest,
}

impl Picked {
    /// The pick that a command says on a line of its own: one that is not this
    /// terminal's conversation. The terminal's own conversation is what the user means,
    /// so its output starts with the table or the transcript (TM-Commands 3 to 5).
    pub(crate) fn said(picked: Option<Picked>) -> Option<Picked> {
        picked.filter(|picked| *picked == Picked::Newest)
    }

    pub(crate) fn words(self) -> &'static str {
        match self {
            Picked::Terminal => "the newest conversation of this terminal",
            Picked::Newest => "the newest conversation",
        }
    }

    /// The muted line that says which conversation a command picked, then `hint`.
    pub(crate) fn note(self, hint: &str, options: &RenderOptions) -> String {
        let line = format!("{}; {hint}", self.words());
        format!("{}\n", format::paint(&line, Tone::Dim, options))
    }
}

/// The conversation that `query` names, else the one that [`pick`] picks, with the
/// pick; `None` when there is none to pick.
pub(crate) async fn choose(
    client: &Client,
    query: Option<&str>,
    tty: Option<&str>,
) -> Result<Option<(ConversationId, Option<Picked>)>, CliError> {
    match query {
        Some(query) => Ok(Some((resolve(client, query).await?, None))),
        None => Ok(pick(client, tty).await?.map(|(id, picked)| (id, Some(picked)))),
    }
}

/// The conversation that `efr history --verbose` shows without one: the newest of the
/// terminal `tty`, else the newest of all; `None` when there is none.
pub(crate) async fn pick(
    client: &Client,
    tty: Option<&str>,
) -> Result<Option<(ConversationId, Picked)>, CliError> {
    if let Some(tty) = tty {
        match super::send::active_conversation(client, tty).await {
            Ok(id) => return Ok(Some((id, Picked::Terminal))),
            Err(CliError::NoActiveConversation { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    let method =
        Method::ConversationsList(ConversationsList { cursor: None, limit: Some(1), tty: None });
    let list: ConversationsListResult = client.call(method).await?;
    Ok(list.conversations.first().map(|summary| (summary.id, Picked::Newest)))
}

/// How a transcript is shown.
pub(crate) struct Shown<'a> {
    pub(crate) options: &'a RenderOptions,
    /// The full form (`--verbose`): each call with its whole command and its last
    /// lines, every diff whole, the thought rows, the tokens on the done row, and the
    /// record of each exit and how it was judged.
    pub(crate) verbose: bool,
    /// The last turn alone (`--last`): its head names the turn, and each answer is one
    /// row.
    pub(crate) last: bool,
    /// The home directory, which paths of the sandbox's lines start with as `~`.
    pub(crate) home: Option<&'a Path>,
    /// The scratch root that `hello` names: a file tool's path in the conversation's
    /// dir below it shows as `$SCRATCH/...`.
    pub(crate) scratch_root: Option<&'a Path>,
    /// The time zone of the times of the prompts.
    pub(crate) zone: &'a TimeZone,
    /// What the head says of the conversation, when efrd named it.
    pub(crate) head: Option<&'a Head>,
    /// A `file://` link opens a file at this terminal: `efr` does not run over SSH, so
    /// the name in a chip row links to the copy of its file.
    pub(crate) file_links: bool,
    /// The directory of the files behind the link of a long command of the full form
    /// (D15); `None` when no such link goes out.
    pub(crate) links: Option<&'a Path>,
    /// `efr undo` took back the last turn, which `--last` shows alone: its page no
    /// longer holds the `undo_applied` (O1). A transcript of a whole page finds its
    /// undone turns on the page.
    pub(crate) last_undone: bool,
}

/// A transcript and the files that its links need.
#[derive(Debug, Default)]
pub(crate) struct Printed {
    /// The rows.
    pub(crate) text: String,
    /// The calls whose command the full form put behind a link, each with its whole
    /// command: the caller writes each into its file (`follow::call_files`).
    pub(crate) files: Vec<(CallId, String)>,
}

/// The conversation that `query` names: a whole id, or the start of exactly one
/// listed conversation's id.
pub(crate) async fn resolve(client: &Client, query: &str) -> Result<ConversationId, CliError> {
    if let Ok(id) = query.parse::<ConversationId>() {
        return Ok(id);
    }
    let matches = prefix_matches(client, query, PAGE, MAX_PAGES).await?;
    match matches.as_slice() {
        [summary] => Ok(summary.id),
        [] => Err(CliError::ConversationNotFound { query: query.to_owned() }),
        _ => {
            Err(CliError::AmbiguousConversation { query: query.to_owned(), matches: matches.len() })
        }
    }
}

/// The listed conversations whose ids start with `query`, from at most `max_pages`
/// pages of `page` conversations. A start shorter than [`MIN_PREFIX`] matches nothing
/// and fails as not found.
pub(crate) async fn prefix_matches(
    client: &Client,
    query: &str,
    page: u32,
    max_pages: usize,
) -> Result<Vec<ConversationSummary>, CliError> {
    let prefix = query.to_ascii_lowercase();
    if prefix.len() < MIN_PREFIX {
        return Err(CliError::ConversationNotFound { query: query.to_owned() });
    }
    let mut matches = Vec::new();
    let mut cursor = None;
    for _ in 0..max_pages {
        let method = Method::ConversationsList(ConversationsList {
            cursor: cursor.take(),
            limit: Some(page),
            tty: None,
        });
        let listed: ConversationsListResult = client.call(method).await?;
        matches.extend(
            listed
                .conversations
                .into_iter()
                .filter(|summary| summary.id.to_string().starts_with(&prefix)),
        );
        match listed.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    Ok(matches)
}

/// One page of a conversation's events as a transcript: prompts, rendered replies,
/// and dim notes for each turn's mode, model and effort, tool calls, approvals, the
/// sandbox's notes, the compactions of the context and how turns ended. Verbose, also
/// each exit's record and verdict, and the summary of each compaction.
pub(crate) fn transcript(
    conversation_id: ConversationId,
    page: &ConversationHistoryResult,
    shown: &Shown<'_>,
) -> String {
    print(conversation_id, page, shown).text
}

/// The [`transcript`] of `page` with the files that its links need.
pub(crate) fn print(
    conversation_id: ConversationId,
    page: &ConversationHistoryResult,
    shown: &Shown<'_>,
) -> Printed {
    let options = shown.options;
    let mut out = head_line(conversation_id, page, shown);
    // NOTE: the prompt of the last turn follows its head with no blank row.
    if !shown.last {
        out.push('\n');
    }
    if let Some(cursor) = &page.next_cursor {
        let earlier = format!(
            "earlier events: efr history {conversation_id} --cursor {}",
            format::one_line(cursor.as_str())
        );
        let _ = writeln!(out, "{}", format::paint(&earlier, Tone::Dim, options));
    }
    let mut undone = undone_turns(&page.events);
    if shown.last_undone {
        undone.extend(last_started(&page.events));
    }
    let transcript = Transcript::new(conversation_id, shown, out, undone);
    let (mut printed, turns) = transcript.events(page);
    if turns > 0 && !shown.verbose {
        let footer = format::paint(VERBOSE_ADDS, Tone::Dim, options);
        let _ = write!(printed.text, "\n{footer}\n");
    }
    // NOTE: `--verbose` ends with the done row, as a turn that the view follows does:
    // the prompt theme sets the space above the next prompt (user decision of
    // 2026-12-08).
    printed
}

/// The rows of `page` above a waiting prompt (`efr notice`, LN7-Wake): the rows of a
/// job event, or the turn of a job notice as a transcript writes it, with no head of
/// the conversation and no model row, each answer cut between its lines to `room` rows
/// with `… 5 more rows · ,last shows all` for the rest, and one blank row after the end
/// of a turn.
pub(crate) fn notice_rows(
    conversation_id: ConversationId,
    page: &ConversationHistoryResult,
    shown: &Shown<'_>,
    room: usize,
) -> String {
    let mut transcript =
        Transcript::new(conversation_id, shown, String::new(), undone_turns(&page.events));
    transcript.notice = Some(room);
    let (printed, turns) = transcript.events(page);
    let mut rows = printed.text;
    if turns > 0 {
        rows.push('\n');
    }
    rows
}

/// The last line of a transcript without `--verbose`.
const VERBOSE_ADDS: &str =
    "efr history --verbose adds the whole commands, the output lines, the diffs and the tokens";

/// The first line of a transcript: the title in `text` bold, then, `muted`, its place,
/// the start of its id and its prompt turns, such as `fix steer race in turn loop · app
/// · 019a9b11 · 3 turns`. Without a head from efrd: the turns that the page started. On
/// a terminal the head is one row: a long title is cut after a whole word.
fn head_line(
    conversation_id: ConversationId,
    page: &ConversationHistoryResult,
    shown: &Shown<'_>,
) -> String {
    let options = shown.options;
    let dot = format::status::separator(options);
    let id = conversation_id.to_string();
    let short = id.get(..8).unwrap_or(&id);
    let started = |event: &Event| matches!(event, Event::TurnStarted { .. });
    let turns = shown.head.map_or_else(
        || page.events.iter().filter(|envelope| started(&envelope.event)).count(),
        |head| usize::try_from(head.turns).unwrap_or(usize::MAX),
    );
    let title = shown
        .head
        .and_then(|head| head.title.as_deref())
        .map_or_else(|| "(no title)".to_owned(), format::one_line);
    let mut rest = String::new();
    if let Some(head) = shown.head {
        let _ = write!(rest, "{}{dot}", head.place);
    }
    let word = if turns == 1 { "turn" } else { "turns" };
    match shown.head.filter(|_| shown.last) {
        // NOTE: the last turn of a conversation is its turn N of N.
        Some(_) => {
            let _ = write!(rest, "{short}{dot}turn {turns} of {turns}");
        }
        // NOTE: with no head the page knows only that it is the last turn.
        None if shown.last => {
            let _ = write!(rest, "{short}{dot}last turn");
        }
        None => {
            let _ = write!(rest, "{short}{dot}{turns} {word}");
        }
    }
    let rest = format!("{}{rest}", dot.trim_start());
    // NOTE: on a terminal the head is one row: a long title, such as the prompt of a
    // conversation with no title, is cut after a whole word (smoke fail E of r016).
    let title = if options.is_terminal() {
        let method = options.width_method();
        let room = usize::from(options.width())
            .saturating_sub(1)
            .saturating_sub(text_width(&rest, method) + 1)
            .max(1);
        format::cut_words(&title, room, options.glyphs().more, method)
    } else {
        title
    };
    format!(
        "{} {}\n",
        format::paint(&title, Tone::TextBold, options),
        format::paint(&rest, Tone::Dim, options)
    )
}

/// The events of one turn, or one event of no turn, and where they go in the
/// transcript.
struct Group<'a> {
    events: Vec<&'a EventEnvelope>,
    /// When the prompt of the turn was queued; `None` before the page.
    queued: Option<Seq>,
    /// When the turn started; `None` when it did not start on the page.
    started: Option<Seq>,
}

impl Group<'_> {
    /// The turn started, on the page or before it: its prompt is not on the page
    /// either.
    fn ran(&self) -> bool {
        self.started.is_some() || self.queued.is_none()
    }
}

/// The events of `page` by turn, each turn's events together and in their order. The
/// turns come in the order they started. A prompt that never started on the page
/// (taken back, cancelled, or still waiting) comes where it was in the queue: after
/// the turns whose prompts were queued before it. An event of no turn is a group of
/// its own at its place, but the event of a job row that comes while a turn runs joins
/// that turn, so its row stands where the view showed it (M3 of r017 slice 2).
///
/// NOTE: the log is in event order, so the events of a turn and the prompts queued
/// while it ran interleave. A transcript in that order shows a queued prompt in the
/// middle of the turn before it.
fn in_turn_order(page: &[EventEnvelope]) -> Vec<Vec<&EventEnvelope>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut by_turn: HashMap<TurnId, usize> = HashMap::new();
    // The group of the turn that runs at this point of the page.
    let mut running: Option<usize> = None;
    for envelope in page {
        let at = match (envelope.event.turn_id(), running) {
            (Some(turn), _) => *by_turn.entry(turn).or_insert_with(|| {
                groups.push(Group { events: Vec::new(), queued: None, started: None });
                groups.len() - 1
            }),
            (None, Some(turn)) if jobs::is_row_event(&envelope.event) => turn,
            (None, _) => {
                let seq = Some(envelope.seq);
                groups.push(Group { events: Vec::new(), queued: seq, started: seq });
                groups.len() - 1
            }
        };
        let group = &mut groups[at];
        match envelope.event {
            Event::PromptQueued { .. } if group.queued.is_none() => {
                group.queued = Some(envelope.seq);
            }
            Event::TurnStarted { .. } => {
                group.started = group.started.or(Some(envelope.seq));
                running = Some(at);
            }
            Event::TurnCompleted { .. }
            | Event::TurnInterrupted { .. }
            | Event::TurnFailed { .. }
            | Event::TurnCancelled { .. }
                if running == Some(at) =>
            {
                running = None;
            }
            _ => {}
        }
        group.events.push(envelope);
    }
    // The turns that started, by the start. A turn that started before the page
    // comes first. The sort is stable, so equal keys keep the order of the page.
    let (mut ordered, mut waiting): (Vec<Group<'_>>, Vec<Group<'_>>) =
        groups.into_iter().partition(Group::ran);
    ordered.sort_by_key(|group| group.started);
    waiting.sort_by_key(|group| group.queued);
    for group in waiting {
        let at =
            ordered.iter().rposition(|other| other.queued < group.queued).map_or(0, |at| at + 1);
        ordered.insert(at, group);
    }
    ordered.into_iter().map(|group| group.events).collect()
}

/// Builds a transcript event by event.
struct Transcript<'a> {
    options: &'a RenderOptions,
    /// The options of the rows under a prompt: 2 columns narrower.
    inner: RenderOptions,
    verbose: bool,
    home: Option<&'a Path>,
    /// The conversation's `$SCRATCH`, which the row of a file tool names as
    /// `$SCRATCH/`.
    scratch: Option<format::ScratchDir>,
    out: String,
    spacing: Spacing,
    tools: HashMap<CallId, String>,
    /// Calls that ran in the sandbox, whose failure says so, each with what it got at
    /// its launch: `-v` writes the `sandbox:` row of a call with a view (D6).
    contained: HashMap<CallId, sandbox::Launched>,
    /// The turn runs in a registered project: the `sandbox:` row of a call says where
    /// it could write, as the view's does.
    in_project: bool,
    /// The exit of each call, for the line of its approval and of the reviewer.
    exits: HashMap<CallId, sandbox::Requested>,
    /// For the `privilege` exits of the current turn so far: true when each opened a
    /// socket that gives root; `None` before the first. The record of a later exit
    /// names an earlier one by its kind only.
    root_sockets: Option<bool>,
    /// The command of each shell call, whose approval shows each of its lines.
    commands: HashMap<CallId, String>,
    /// The steers of the turn that no model call read yet, by their `turn_steered`:
    /// a steer row stands where the model read it (`steering_delivered`), as in the
    /// view, so a steer typed while a call ran stands after the row of that call.
    steers: Vec<(Seq, String)>,
    /// The newest text of a message that has not completed, which a turn that ended
    /// early never completes.
    partial: Option<(TurnId, u32, String)>,
    /// The text of a message that a flush printed before its completion came: a
    /// completion of the same message with the same text prints nothing (C2.8a).
    printed: Option<(TurnId, u32, String)>,
    /// The turns that a job notice started, whose head row shows once.
    woken: HashSet<TurnId>,
    /// The title of the conversation, which the head row of a job notice turn names.
    title: Option<&'a str>,
    /// The files outside the roots that the calls of the current group changed, one
    /// entry for each path. A file's line shows at its first change.
    home_changes: Vec<HomeChange>,
    zone: &'a TimeZone,
    /// When the event that the transcript writes now was recorded.
    at: Option<Timestamp>,
    /// The end of the call that an interrupt stopped, whose row waits for the end of its
    /// turn (D27 of plan r017 slice 2).
    stopped: Option<Box<EventEnvelope>>,
    /// The effort of the turn that started last, for its line of a switch of model.
    effort: Option<String>,
    /// The provider that ran the turn that started last: the login fix of a failed turn
    /// names its login.
    provider: Option<String>,
    /// The turns that started on the page.
    turns: usize,
    /// The prompt that was written last: its turn and where its lines start in `out`.
    /// The `⇄` line of its turn goes before it.
    prompt_at: Option<(TurnId, usize)>,
    /// The switch of model of a turn, until the event after it: a compaction right after
    /// it puts its counts on the `⇄` line. The turn, both sides and when it was recorded.
    switch: Option<Box<Switched>>,
    /// The user's directory of the turn that started last: the path of a file tool's
    /// call below it shows relative to it.
    cwd: Option<PathBuf>,
    /// When the turn that started last started, for the time on its outcome line.
    started: Option<Timestamp>,
    /// The calls that started and did not end yet: the row of a call shows at its end,
    /// as the view writes it.
    calls: HashMap<CallId, Call>,
    /// The calls whose approval was denied or expired: they never ran.
    denied: HashSet<CallId>,
    /// The calls whose `!` row of the reviewer or of the floor named their line: they
    /// get no row of their own, as in the view (TM-Calls 24, 25, 26).
    lined: HashSet<CallId>,
    /// The calls that the reviewer or efr's floor refused, with the words after
    /// `refused · ` on their row, as in the view.
    refusals: HashMap<CallId, String>,
    /// With `--verbose`, the line of the reviewer's refusal of each call of
    /// [`refusals`](Self::refusals) with its rationale, which stands under the row of the
    /// call.
    rationales: HashMap<CallId, String>,
    /// The calls of `calls` in the order that they started.
    order: Vec<CallId>,
    /// The files of a patch of several files with their counts, such as `src/a.rs +1 -1,
    /// new notes.md +1`: the row of its call counts them, and with no diff in the
    /// transcript this line names them.
    patches: HashMap<CallId, String>,
    /// The line of the needs that each shell call declared, for `--verbose`: it stands
    /// under the call's row (`sandbox::needs_line`).
    needs: HashMap<CallId, String>,
    /// The job that each call started, while the call has not ended.
    jobs: HashMap<CallId, StartedJob>,
    /// The events with rows (`format::jobs::event_rows`) of a job whose start call has
    /// not ended, by that call: they follow the call's row, as in the view, so the end
    /// of a quick job never stands above the row that started it.
    held_jobs: HashMap<CallId, Vec<EventEnvelope>>,
    /// What the question of each call asked about, such as `network (github.com)`, for
    /// the line of its answer, which takes the place of the question; and the lines of
    /// the question, which show when the page holds no answer.
    asked: HashMap<CallId, Asked>,
    /// Each question of the model that has no end yet, with its options, for the rows
    /// of its answer.
    questions: HashMap<QuestionId, (String, Vec<QuestionOption>)>,
    /// What each quarantine question that has no answer yet asks about, for the line of
    /// its answer.
    surfaces: HashMap<QuestionId, sandbox::SurfaceSubject>,
    /// The steps of web search of the current group and its report.
    web: Box<WebSteps>,
    /// The attachments of each prompt on the page, until its turn starts: its chip row
    /// stands under the model row of the prompt.
    chips: HashMap<TurnId, Vec<Attachment>>,
    /// The attachments on the page, for the row of those that efrd stops to send.
    known: attach::Known,
    /// A `file://` link opens a file at this terminal ([`Shown::file_links`]).
    file_links: bool,
    /// The facts of the turn that decide which of its calls fold, as in the view
    /// (`format::fold`).
    proof: Proof,
    /// The run of folded calls that waits for what is written next, with what the
    /// spacing put before it when its first call joined.
    fold: fold::Run,
    /// Each answer is one row (`--last`).
    last: bool,
    /// The directory of the files behind the link of a long command ([`Shown::links`]).
    links: Option<&'a Path>,
    /// The calls whose command the full form put behind a link, with the command.
    files: Vec<(CallId, String)>,
    /// The paths that the calls of the turn changed, in the order of the calls, and
    /// whether a shell call changed one, for the changes row at its end.
    changed: TurnFiles,
    /// The turns that `efr undo` took back ([`undone_turns`]): their end rows give no
    /// undo hint (O1).
    undone: HashSet<TurnId>,
    /// The rows above a waiting prompt ([`notice_rows`]): the room of an answer. A turn
    /// there has no model row.
    notice: Option<usize>,
}

/// The rows that a text of the model has to be a lane note in a transcript (D37): a
/// transcript knows no screen, so it takes the most rows that a held text has.
const NOTE_ROWS: usize = fold::TALK_ROWS;

/// The widest count of rows after the first words of an answer of `--last`, whose room
/// the cut of its words leaves.
const WIDE_COUNT: &str = " (99 rows)";

/// What a transcript keeps of the steps of web search of one turn (`format::web`).
#[derive(Debug, Default)]
struct WebSteps {
    /// When each step started and what it does, until its row.
    started: HashMap<CallId, (Option<Timestamp>, web::Step)>,
    /// The rows that wait for the rows of the steps that started before them.
    order: web::Order,
    /// The results of each search, for `--verbose`.
    results: HashMap<CallId, Vec<WebResult>>,
    /// The finds in each opened page, for `--verbose`: a find belongs to the nearest
    /// open before it of the same page, else to the nearest open before it.
    finds: HashMap<CallId, Vec<String>>,
    /// The pages that the answer of the turn cites, from its report, for `--verbose`.
    sources: Vec<WebSource>,
    /// The count of the searches, the stored copy, its note and why the searches read
    /// it, from the report.
    report: Option<(u32, bool, bool, Option<StoredCopyReason>)>,
}

/// The note of the stored copy belongs under the end line of a turn, with why the
/// searches read it.
struct Noted(Option<StoredCopyReason>);

/// The job that a call started, while the call has not ended.
#[derive(Debug)]
struct StartedJob {
    /// The job.
    job: efr_protocol::JobId,
    /// The lines that stand under the call's row: the job's line and the exits that a
    /// move covered.
    lines: Vec<String>,
    /// The user moved the call to the job.
    moved: bool,
}

impl StartedJob {
    /// The lines of `started` and the job of a call that the user moved to it.
    fn split(started: Option<StartedJob>) -> (Option<Vec<String>>, Option<efr_protocol::JobId>) {
        match started {
            Some(StartedJob { job, lines, moved }) => (Some(lines), moved.then_some(job)),
            None => (None, None),
        }
    }
}

impl<'a> Transcript<'a> {
    fn new(
        conversation_id: ConversationId,
        shown: &Shown<'a>,
        out: String,
        undone: HashSet<TurnId>,
    ) -> Transcript<'a> {
        let width = shown.options.width();
        Transcript {
            options: shown.options,
            inner: shown.options.clone().with_width(width.saturating_sub(2).max(1)),
            verbose: shown.verbose,
            home: shown.home,
            scratch: shown
                .scratch_root
                .and_then(|root| format::ScratchDir::new(root, conversation_id)),
            out,
            spacing: Spacing::default(),
            tools: HashMap::new(),
            contained: HashMap::new(),
            in_project: false,
            exits: HashMap::new(),
            root_sockets: None,
            commands: HashMap::new(),
            steers: Vec::new(),
            partial: None,
            printed: None,
            woken: HashSet::new(),
            title: shown.head.and_then(|head| head.title.as_deref()),
            home_changes: Vec::new(),
            zone: shown.zone,
            at: None,
            stopped: None,
            effort: None,
            provider: None,
            turns: 0,
            prompt_at: None,
            switch: None,
            cwd: None,
            started: None,
            calls: HashMap::new(),
            denied: HashSet::new(),
            lined: HashSet::new(),
            refusals: HashMap::new(),
            rationales: HashMap::new(),
            order: Vec::new(),
            patches: HashMap::new(),
            needs: HashMap::new(),
            jobs: HashMap::new(),
            held_jobs: HashMap::new(),
            asked: HashMap::new(),
            questions: HashMap::new(),
            surfaces: HashMap::new(),
            web: Box::default(),
            chips: HashMap::new(),
            known: attach::Known::default(),
            file_links: shown.file_links,
            // NOTE: `--verbose` shows each call in full (D13), so nothing folds there.
            proof: Proof::new(shown.options.is_terminal(), !shown.verbose),
            fold: fold::Run::default(),
            last: shown.last,
            links: shown.links,
            files: Vec::new(),
            changed: TurnFiles::default(),
            undone,
            notice: None,
        }
    }

    /// Writes the events of `page` by turn ([`in_turn_order`]); gives the transcript and
    /// the count of the turns that started on the page.
    fn events(mut self, page: &ConversationHistoryResult) -> (Printed, usize) {
        for group in in_turn_order(&page.events) {
            self.home_changes(&group);
            self.web_group(&group);
            for (at, envelope) in group.iter().enumerate() {
                self.event(envelope, group.get(at + 1..).unwrap_or_default());
            }
            self.end_group();
        }
        let turns = self.turns;
        (self.finish(), turns)
    }

    /// Starts the steps of web search of `group`: the sources that its report names
    /// and the finds of each opened page, which `--verbose` shows under the rows that
    /// come before them.
    fn web_group(&mut self, group: &[&EventEnvelope]) {
        *self.web = WebSteps::default();
        // NOTE: each step with what its end knows, in the order of the starts: OpenAI
        // names the action of a step only at its end, so its start says `search`.
        let mut steps: Vec<(CallId, web::Step)> = Vec::new();
        for envelope in group {
            if let Event::TurnWebReport { sources, .. } = &envelope.event {
                self.web.sources.clone_from(sources);
            }
            let Some((call_id, step)) = web::Step::of(&envelope.event) else { continue };
            match steps.iter_mut().find(|(id, _)| *id == call_id) {
                Some((_, held)) => *held = held.clone().with(step),
                None => steps.push((call_id, step)),
            }
        }
        let mut opens: Vec<(CallId, Option<String>)> = Vec::new();
        for (call_id, step) in steps {
            match step.action {
                WebAction::Open => opens.push((call_id, step.url)),
                WebAction::Find => {
                    let page =
                        opens.iter().rev().find(|(_, url)| url.is_some() && *url == step.url);
                    if let Some((open, _)) = page.or_else(|| opens.last()) {
                        let pattern = step.pattern.unwrap_or_default();
                        self.web.finds.entry(*open).or_default().push(pattern);
                    }
                }
                _ => {}
            }
        }
    }

    /// The rows of the web steps that ended, as the turn wrote them, with what
    /// `--verbose` adds under each.
    fn web_rows(&mut self, ended: Vec<Ended>) {
        for ended in ended {
            let row = web::row(&ended, Fit::Wrap, &self.inner);
            if row.is_empty() {
                continue;
            }
            self.out.push_str(self.spacing.before(Block::Row));
            self.out.push_str(&format::lane_rows(&row, format::LANE));
            if !self.verbose {
                continue;
            }
            let under = match ended.step.action {
                WebAction::Search => self.web.results.get(&ended.call_id).map(|results| {
                    web::results_rows(results, &self.web.sources, VERBOSE_INDENT, &self.inner)
                }),
                WebAction::Open => self
                    .web
                    .finds
                    .get(&ended.call_id)
                    .map(|finds| web::finds_row(finds, VERBOSE_INDENT, &self.inner)),
                _ => None,
            };
            self.out.push_str(&format::lane_rows(&under.unwrap_or_default(), format::LANE));
        }
    }

    /// The outcome line of a turn's end with the count of its searches last on its
    /// cost, then the note of the stored copy of the first such turn (TM-Web 13).
    fn outcome(&mut self, line: Pieces) {
        let note = self.outcome_line(line, None);
        self.stored_copy_note(note);
    }

    /// The outcome line of a turn's end with the count of its searches last on its
    /// cost, then `reason` muted after two spaces; the reason of the stored copy when its
    /// note belongs under it.
    fn outcome_line(&mut self, mut line: Pieces, reason: Option<String>) -> Option<Noted> {
        let report = self.web.report.take();
        let glyphs = self.options.glyphs();
        let count = report.and_then(|(searches, stored, ..)| web::count(searches, stored));
        if let Some(count) = &count {
            web::add_count(&mut line, count, glyphs);
        }
        if let Some(reason) = reason {
            line.push(("  ".to_owned(), Tone::Plain));
            line.push((reason, Tone::Dim));
        }
        self.pieces(&line);
        report
            .filter(|(_, stored, note, _)| count.is_some() && *stored && *note)
            .map(|(.., why)| Noted(why))
    }

    /// The note of the stored copy, when it is `due`, with what gives the live web.
    fn stored_copy_note(&mut self, due: Option<Noted>) {
        if let Some(Noted(why)) = due {
            let note = web::stored_copy_note(why, self.options.glyphs());
            self.pieces(&vec![(note, Tone::Dim)]);
        }
    }

    /// Gathers the files outside the roots that the events of `group` changed, so that
    /// a file that several calls changed shows one line. A covered file that the
    /// changes of the completed turn list gets no line, as in the view: the changes row
    /// names and counts it (D42).
    fn home_changes(&mut self, group: &[&EventEnvelope]) {
        self.home_changes.clear();
        for change in group.iter().filter_map(|envelope| HomeChange::of(&envelope.event)) {
            changes::add_home_change(&mut self.home_changes, change);
        }
        let listed: Vec<&str> = group
            .iter()
            .filter_map(|envelope| match &envelope.event {
                Event::TurnCompleted { changes: Some(changes), .. } => Some(changes),
                _ => None,
            })
            .flat_map(|changes| changes.files.iter().map(|file| file.path.as_str()))
            .collect();
        let home = self.home;
        self.home_changes.retain(|change| {
            change.backup.is_some()
                || !change.covered
                || !listed.contains(&sandbox::tilde(&change.path, home).as_str())
        });
    }

    /// Takes one event. The run of folded calls before it, when it holds any, stands
    /// before what the event writes.
    /// `after` holds the events of the group that follow it, which decide what a text of
    /// the model is (D37).
    fn event(&mut self, envelope: &EventEnvelope, after: &[&EventEnvelope]) {
        // NOTE: the row of a stopped call waits for the end of its turn, which says what
        // it changed, as in the view (D27).
        if let Event::ToolCallCompleted { interrupted: true, .. } = envelope.event {
            self.stopped = Some(Box::new(envelope.clone()));
            return;
        }
        let starts = self.jobs.iter().map(|(call_id, started)| (call_id, &started.job));
        if let Some(call_id) = jobs::start_call_of(&envelope.event, starts) {
            self.held_jobs.entry(call_id).or_default().push(envelope.clone());
            return;
        }
        let mark = self.out.len();
        self.proof.event(&envelope.event);
        self.take_event(envelope, after);
        if self.out.len() > mark {
            let run = self.fold_row();
            self.out.insert_str(mark, &run);
        }
        if let Event::ToolCallCompleted { call_id, .. } = &envelope.event {
            self.release_jobs(*call_id);
        }
    }

    /// Takes the job events that waited for the end of the call `call_id`, at their own
    /// times.
    fn release_jobs(&mut self, call_id: CallId) {
        let at = self.at;
        for held in self.held_jobs.remove(&call_id).unwrap_or_default() {
            self.event(&held, &[]);
        }
        self.at = at;
    }

    /// Takes the end of the stopped call that waits, with what it changed from `facts`
    /// (`stopped_call` of `turn_interrupted`), at its own time.
    fn release_stopped(&mut self, facts: Option<&StoppedCall>) {
        let Some(mut held) = self.stopped.take() else { return };
        stopped_changes(&mut held.event, facts);
        let at = self.at;
        self.proof.event(&held.event);
        self.take_event(&held, &[]);
        self.at = at;
        if let Event::ToolCallCompleted { call_id, .. } = &held.event {
            self.release_jobs(*call_id);
        }
    }

    fn take_event(&mut self, envelope: &EventEnvelope, after: &[&EventEnvelope]) {
        if !matches!(envelope.event, Event::ConversationCompacted(_)) {
            self.release_switch(None);
        }
        self.at = Some(envelope.at);
        // NOTE: the call's time starts as in the view: at the reviewer's allow, an always
        // rule or the allow of its approval (M7).
        if let Event::ExitJudged { call_id, .. } | Event::ApprovalResolved { call_id, .. } =
            &envelope.event
            && let Some(call) = self.calls.get_mut(call_id)
        {
            call.started_by(&envelope.event, self.at);
        }
        match &envelope.event {
            Event::AssistantMessageUpdated { turn_id, index, offset, delta } => {
                if self.partial.as_ref().is_some_and(|(t, i, _)| (t, i) != (turn_id, index)) {
                    self.flush();
                }
                match &mut self.partial {
                    Some((_, _, text)) if *offset == text.len() as u64 => text.push_str(delta),
                    // The page may start in the middle of a message, whose start it lacks.
                    _ if *offset == 0 => self.partial = Some((*turn_id, *index, delta.clone())),
                    _ => {}
                }
            }
            Event::AssistantMessageCompleted { turn_id, index, text } => {
                if self.partial.as_ref().is_some_and(|(t, i, _)| (t, i) == (turn_id, index)) {
                    self.partial = None;
                }
                self.flush();
                // NOTE: an interrupt completes the text that streamed, after the event
                // that flushed it.
                let shown = self.printed.take().is_some_and(|(t, i, printed)| {
                    (t, i) == (*turn_id, *index) && printed == *text
                });
                if !shown {
                    self.text(text, after);
                }
            }
            // NOTE: a steer row stands where the model read the steer, as in the view
            // (`steering_delivered`): a steer typed while a call ran stands after it.
            Event::TurnSteered { text, .. } => self.steers.push((envelope.seq, text.clone())),
            Event::JobNotice { turn_id, woke: true, .. } if self.woken.insert(*turn_id) => {
                self.flush();
                self.wake_head(*turn_id, &envelope.event, after);
                self.other(&envelope.event);
            }
            other => {
                self.flush();
                self.other(other);
            }
        }
    }

    /// The model's question as the view leaves it (the spec row "Questions"): when it
    /// ended, two rows at column 0, `? <question>` and `› <answer>`. A question whose end
    /// the page does not hold shows as it asked, with its options under it
    /// ([`flush_calls`](Self::flush_calls)).
    fn user_question(&mut self, event: &Event) {
        match event {
            Event::UserQuestionRequested { question_id, question, options, .. } => {
                self.questions.insert(*question_id, (question.clone(), options.clone()));
            }
            Event::UserQuestionAnswered { question_id, answer, origin, .. } => {
                let (question, options) = self.questions.remove(question_id).unwrap_or_default();
                let labels: Vec<String> = options.into_iter().map(|option| option.label).collect();
                let (words, rest) = card::question_answer(answer, *origin, &labels);
                let question = card::user_question(&question, &[], card::Asks::Elsewhere).title;
                self.answered(Some(&question), &words, rest);
            }
            _ => {}
        }
    }

    /// The rows of a question that was answered (the spec row "Questions"), at column 0
    /// between blank rows: `? <question>` when the page holds the question, then
    /// `› <answer>`, with `rest` muted after ` · `, such as `› allow · phone`.
    fn answered(&mut self, question: Option<&str>, answer: &str, rest: Option<&str>) {
        self.out.push_str(self.spacing.before(Block::Steer));
        let question = question.filter(|question| !question.trim().is_empty());
        self.out.push_str(&answered_rows(question, answer, rest, self.verbose, self.options));
    }

    fn other(&mut self, event: &Event) {
        match event {
            Event::PromptQueued { text, turn_id, attachments, .. } => {
                self.prompt_at = Some((*turn_id, self.out.len()));
                self.prompt(text);
                if !attachments.is_empty() {
                    self.known.add(attachments);
                    self.chips.insert(*turn_id, attachments.clone());
                }
            }
            // NOTE: a turn recorded before turn settings names none.
            Event::TurnStarted { turn_id, settings, cwd, scope, unread_attachments } => {
                self.turns += 1;
                self.started = self.at;
                self.root_sockets = None;
                self.cwd = Some(cwd.clone());
                self.in_project = matches!(scope, Scope::Project(_));
                if let Some(settings) = settings {
                    self.effort =
                        settings.effort.clone().or_else(|| settings.default_effort.clone());
                    self.provider.clone_from(&settings.provider);
                    // NOTE: above a waiting prompt the head row of the turn stands alone
                    // (LN7-Wake).
                    if self.notice.is_none() {
                        self.model_line(settings);
                    }
                }
                if let Some(attachments) = self.chips.remove(turn_id) {
                    let rows = attach::chip_rows(
                        &attachments,
                        unread_attachments,
                        self.file_links,
                        &self.inner,
                    );
                    self.out.push_str(self.spacing.before(Block::Row));
                    self.out.push_str(&format::lane_rows(&rows, format::LANE));
                }
                if let Some(settings) = settings
                    && let Some(fallback) = &settings.fallback
                {
                    self.note(&sandbox::fallback_note(fallback, settings.mode, &self.inner));
                }
            }
            Event::AttachmentsWithheld { attachments, reason, .. } => {
                let row = self.known.withheld(attachments, *reason);
                self.pieces(&row);
            }
            // NOTE: the line waits for a compaction that comes right after it, whose
            // counts it carries (TM-Commands 4), as the view's line does.
            Event::ModelSwitched { from, to, turn_id } => {
                self.switch = Some(Box::new((*turn_id, from.clone(), to.clone(), self.at)));
            }
            // NOTE: the question of the model is its call, so the call has no row, as in
            // the view (TM-Questions 0.0.12, frame 8).
            Event::ToolCallStarted { call_id, tool, .. } if tool == card::ASK_USER => {
                self.tools.insert(*call_id, tool.clone());
            }
            Event::ToolCallCompleted { call_id, .. }
                if self.tools.get(call_id).is_some_and(|tool| tool == card::ASK_USER) => {}
            Event::UserQuestionRequested { .. } | Event::UserQuestionAnswered { .. } => {
                self.user_question(event);
            }
            Event::ToolCallStarted { call_id, tool, input, launch, .. } => {
                self.tools.insert(*call_id, tool.clone());
                if let Some(command) = format::command_of(input) {
                    self.commands.insert(*call_id, command.to_owned());
                }
                if let Some(launched) = sandbox::Launched::of(launch.as_ref()) {
                    self.contained.insert(*call_id, launched);
                }
                if self.audit()
                    && let Some(line) = sandbox::needs_line(input)
                {
                    self.needs.insert(*call_id, line);
                }
                // NOTE: the row of a call says how it ended (TM-Commands frame 4), so it
                // shows at the call's end, as the view writes it.
                let bases = format::Bases {
                    scratch: self.scratch.as_ref(),
                    cwd: self.cwd.as_deref(),
                    home: self.home,
                };
                let text = format::call_text(tool, input).shortened(&bases);
                let mut call = Call::new(*call_id, text, self.at);
                if input.get("background").and_then(serde_json::Value::as_bool) == Some(true) {
                    call = call.in_background();
                }
                self.calls.insert(*call_id, call);
                self.order.push(*call_id);
                if tool == format::patch::TOOL
                    && let Some(text) = format::patch::text(input)
                    && let files = format::patch::files(text)
                    && files.len() > 1
                {
                    self.patches.insert(*call_id, format::patch::summary(&files));
                }
            }
            Event::JobStarted { call_id, job, .. } if self.calls.contains_key(call_id) => {
                // NOTE: the line of the job stands under the row of its call.
                let moved = job.moved_from.is_some();
                let mut lines = vec![jobs::started(job, self.options.glyphs())];
                lines.extend(jobs::moved_exits(job, self.home));
                self.jobs.insert(*call_id, StartedJob { job: job.id.clone(), lines, moved });
            }
            Event::JobStarted { job, .. } => {
                self.note(&jobs::started(job, self.options.glyphs()));
                // NOTE: a call that the user moved with Ctrl+B names the exits that the
                // answer to the move covered, as an approval names its exit.
                for line in jobs::moved_exits(job, self.home) {
                    self.note(&line);
                }
            }
            // NOTE: the conversation came to another terminal: a new split picked it up,
            // or the user resumed it there.
            Event::TerminalAttached { tty, how, .. } => {
                self.note(&format::route::attached(tty, *how));
            }
            Event::JobNotice { woke, job_id, text, facts, .. } => {
                // NOTE: the head row of a turn that notices started shows at its first
                // notice (`take_event`).
                if !*woke {
                    let rows = jobs::riding_rows(facts.as_deref(), self.home, &self.inner);
                    if rows.is_empty() {
                        self.note(&jobs::notice_rides(job_id));
                    } else {
                        self.job_rows(&rows);
                    }
                }
                if self.verbose {
                    self.indented(text);
                }
            }
            event @ (Event::JobEnded { .. }
            | Event::JobWatchMatched { .. }
            | Event::JobNoticeHeld { .. }
            | Event::JobRefused { .. }
            | Event::JobPortForwarded { .. }) => {
                let rows = jobs::event_rows(event, self.home, &self.inner);
                self.job_rows(&rows);
                if let Event::JobEnded { tail, surface_changes, .. } = event
                    && self.verbose
                {
                    // NOTE: under the row, the facts of the end that the row leaves out.
                    let details = jobs::end_details(event).into_iter();
                    let changed = sandbox::surface_rows(surface_changes, false, self.home);
                    let lines: Vec<String> =
                        details.chain(changed).map(|line| format!("  {line}")).collect();
                    self.dim_lines(&lines);
                    self.indented(tail);
                }
            }
            Event::ToolCallCompleted {
                call_id,
                output,
                truncated,
                is_error,
                exit_code,
                sandbox: summary,
                refusal,
                changes,
                diff,
                attachments,
                refusal_kind,
                left_running,
                quiet,
                interrupted,
                ..
            } => {
                self.known.add(attachments);
                let tool = self.tools.get(call_id).map_or("the tool", String::as_str);
                let launched = self.contained.remove(call_id);
                let contained =
                    launched.is_some() || summary.as_ref().is_some_and(|summary| summary.confined);
                let setup = summary.as_ref().and_then(|summary| summary.setup_error.as_deref());
                let proxied = summary.as_ref().is_some_and(|summary| summary.proxied);
                let trace = launched
                    .and_then(|launched| sandbox::call_trace(self.in_project, launched, proxied));
                let (job, moved) = StartedJob::split(self.jobs.remove(call_id));
                self.order.retain(|started| started != call_id);
                // NOTE: the lines of a job stand under the row of its call, as the view
                // writes them.
                let mut rowed = false;
                if self.lined.remove(call_id) {
                    // NOTE: the `!` row named the line, and the floor's text that a
                    // refusal of the floor holds: a refusal is one row.
                    self.calls.remove(call_id);
                } else if let Some(mut call) = self.calls.remove(call_id) {
                    call.read(attachments);
                    call.changed(changes.as_ref());
                    // NOTE: the full form writes it only for a call that ran (`Call::full`).
                    call.traced(trace);
                    // NOTE: the row of the view (TM-Commands frame 4), with no diff and no
                    // tail: `--verbose` adds the tails.
                    let words = self.refusals.remove(call_id);
                    // NOTE: the parts of efrd's text do not fit the words that take its
                    // place.
                    let kind = refusal_kind.as_deref().filter(|_| words.is_none());
                    let refusal = words.as_ref().or(refusal.as_ref());
                    let outcome = if self.denied.contains(call_id) && refusal.is_none() {
                        Outcome::Denied
                    } else {
                        let refusal = refusal.map(|text| Refusal { text, kind });
                        let end = EndFlags {
                            exit_code: *exit_code,
                            left_running: *left_running,
                            is_error: *is_error,
                            quiet: *quiet,
                            interrupted: *interrupted,
                        };
                        Outcome::of_end(refusal, setup, moved.as_ref(), end)
                    };
                    // NOTE: the same proof as the view's decides the fold; the lines of a
                    // job and the needs of `--verbose` are notes under the call.
                    let noted = job.as_ref().is_some_and(|lines| !lines.is_empty())
                        || self.needs.contains_key(call_id);
                    if let Verdict::Joins(kind) = self.proof.verdict(event, noted) {
                        let item = call.fold_item(self.at, outcome, kind, &self.inner);
                        let spacing = &mut self.spacing;
                        self.fold.push(item, || spacing.before(Block::Row));
                        return;
                    }
                    // NOTE: the changes row at the end of the turn names the files in the
                    // order of the calls, and a shell call that changed one adds the hint
                    // of `efr undo`, as the view's does.
                    if let Some(changes) = &changes {
                        self.changed.add(changes, call.shell());
                    }
                    let edit = call.edit(changes.as_ref(), diff.as_deref());
                    let row = if self.verbose {
                        let patch =
                            self.tools.get(call_id).is_some_and(|tool| tool == format::patch::TOOL);
                        self.full_call(
                            &call,
                            outcome,
                            edit.as_ref(),
                            &output_lines(output, *truncated),
                            diff.as_deref(),
                            changes.as_ref(),
                            patch,
                        )
                    } else {
                        call.row(self.at, outcome, edit.as_ref(), &self.inner)
                    };
                    self.out.push_str(self.spacing.before(Block::Row));
                    self.out.push_str(&format::lane_rows(&row, format::LANE));
                    rowed = true;
                    // NOTE: the whole diff of the full form names each file of a patch.
                    let named = self.verbose && diff.is_some();
                    if let Some(files) = self.patches.remove(call_id).filter(|_| !named) {
                        self.note(&files);
                    }
                } else if let Some(reason) = refusal {
                    self.note(&format::refused(tool, reason));
                } else if let Some(line) = sandbox::setup_failed(setup) {
                    self.note(&line);
                } else if let Some(mut line) = format::tool_result(tool, *is_error, *exit_code) {
                    if contained {
                        line.push_str(" (sandbox)");
                    }
                    self.note(&line);
                }
                // NOTE: a view is no exit and has no record, so only this line shows
                // what the model declared (efr's r015 fix plan, C7).
                if let Some(line) = self.needs.remove(call_id) {
                    self.dim_lines(&[line]);
                }
                let rationale = self.rationales.remove(call_id);
                for line in rationale.into_iter().chain(job.into_iter().flatten()) {
                    if rowed {
                        // NOTE: at the column of what stands under a row, and whole: it
                        // wraps at its words in the lane.
                        self.dim_line(&format!("{INDENT}{line}"));
                    } else {
                        self.note(&line);
                    }
                }
                if let Some(summary) = summary {
                    for line in sandbox::blocked_lines(&summary.blocked, summary.blocked_more) {
                        self.note(&line);
                    }
                    if let Some(line) = sandbox::background_stopped(&summary.background_stopped) {
                        self.note(&line);
                    }
                    if let Some(line) = sandbox::survivors(&summary.survivors) {
                        self.note(&line);
                    }
                }
            }
            Event::WebCallStarted { .. } => {
                if let Some((call_id, step)) = web::Step::of(event) {
                    self.web.order.start(call_id, &step);
                    self.web.started.insert(call_id, (self.at, step));
                }
            }
            Event::WebCallCompleted { results, .. } => {
                let (Some((call_id, step)), Some(end)) = (web::Step::of(event), End::of(event))
                else {
                    return;
                };
                let (step, since) = match self.web.started.remove(&call_id) {
                    Some((since, started)) => (started.with(step), since),
                    None => (step, None),
                };
                if let Some(results) = results {
                    self.web.results.insert(call_id, results.clone());
                }
                let took = since.zip(self.at).and_then(|(since, end)| {
                    std::time::Duration::try_from(end.duration_since(since)).ok()
                });
                let ready = self.web.order.end(Ended { call_id, step, end, took });
                self.web_rows(ready);
            }
            // NOTE: the list of sources stands after the answer, one blank row before it,
            // as the turn showed it (TM-Web 10).
            Event::TurnWebReport {
                searches,
                stored_copy,
                stored_copy_note,
                stored_copy_reason,
                sources,
                ..
            } => {
                let rest = self.web.order.rest();
                self.web_rows(rest);
                self.web.report =
                    Some((*searches, *stored_copy, *stored_copy_note, *stored_copy_reason));
                if !sources.is_empty() {
                    self.out.push_str(self.spacing.before(Block::Message));
                    self.out.push_str(&format::lane_rows(
                        &web::sources(sources, &self.inner),
                        format::LANE,
                    ));
                }
            }
            // NOTE: as in the view, the rows of the answer take the place of the question
            // (the spec row "Questions"): `? allow network (github.com) for git push`,
            // then `› allow`. A question whose answer the page does not hold shows as
            // it asked ([`flush_calls`](Self::flush_calls)).
            Event::ApprovalRequested { call_id, summary, exit, reason, .. } => {
                let tool = self.tools.get(call_id).map(String::as_str);
                let command = self.commands.get(call_id).map(String::as_str);
                let record = self.exits.get(call_id).map(|exit| &exit.record);
                let approval = Approval {
                    summary,
                    tool,
                    command,
                    exit: exit.as_ref(),
                    record,
                    reviewed: None,
                    reason: reason.as_deref(),
                };
                let call = self.calls.get(call_id);
                let (_, question) =
                    approval_card(&approval, call, self.home, self.options.glyphs());
                let asked = match exit {
                    Some(exit) => Asked {
                        question,
                        heading: sandbox::exit_heading(record)
                            .unwrap_or_else(|| vec![format::approval_summary(summary).0]),
                        rest: sandbox::exit_summary(exit, record, self.home),
                        whole: true,
                        at: self.at,
                    },
                    None => {
                        let (heading, asking) =
                            format::approval_heading(summary, tool.zip(command));
                        let rest = asking.unwrap_or_default();
                        Asked { question, heading, rest, whole: false, at: self.at }
                    }
                };
                self.asked.insert(*call_id, asked);
            }
            Event::ExitRequested { call_id, kinds, grants, source, record, .. } => {
                if self.audit() {
                    let earlier = self.root_sockets == Some(true);
                    let lines =
                        sandbox::exit_record(kinds, grants, *source, record, self.home, earlier);
                    self.dim_lines(&lines);
                }
                if kinds.contains(&ExitKind::Privilege) {
                    let root_socket = sandbox::opens_root_socket(record);
                    self.root_sockets = Some(self.root_sockets.unwrap_or(true) && root_socket);
                }
                let exit = sandbox::Requested::new(kinds, grants, *source, record);
                self.exits.insert(*call_id, exit);
            }
            Event::ExitJudged {
                call_id,
                judge,
                verdict,
                category,
                risk,
                rationale,
                model,
                latency_ms,
                chain_step,
                cached,
                skipped,
                reasked,
                refused,
                ..
            } => {
                // NOTE: the allow or the refusal of the reviewer, of an always rule (with
                // no question) and of efr's floor shows as the follow view shows it; how
                // the reviewer came to it only with `--verbose`.
                let judged = sandbox::Judged {
                    judge: *judge,
                    verdict: *verdict,
                    risk: *risk,
                    category: category.as_deref(),
                    rationale: rationale.as_deref(),
                    skipped,
                };
                let exit = self.exits.get(call_id);
                // NOTE: the row of a call that the reviewer or the floor refused says so
                // itself (the spec row "efr rows"); the reason shows only in `--verbose`.
                let words = sandbox::refusal_words(&judged, refused, exit, self.home)
                    .filter(|_| self.calls.contains_key(call_id));
                // NOTE: the reviewer's line shows only in `--verbose`: under the allowed
                // row as its reason, or with its rationale under the row of the call that
                // says it was refused.
                let reviewed = (self.verbose && *judge == JudgeKind::Classifier)
                    .then(|| {
                        sandbox::reviewed(*verdict, *risk, rationale.as_deref(), exit, self.home)
                    })
                    .flatten();
                let (reason, refusal_line) = match verdict {
                    efr_protocol::Verdict::Allow => (reviewed, None),
                    efr_protocol::Verdict::Deny => (None, reviewed),
                    _ => (None, None),
                };
                let row = words.is_none();
                let names_line = words.is_none() && sandbox::refusal_names_line(&judged, exit);
                if let Some(words) = words {
                    self.refusals.insert(*call_id, words);
                    if let Some(line) = refusal_line {
                        self.rationales.insert(*call_id, line);
                    }
                }
                if let Some(row) =
                    sandbox::judged_row(&judged, exit, self.home, &self.inner).filter(|_| row)
                {
                    self.pieces(&row);
                    if names_line {
                        self.lined.insert(*call_id);
                    }
                }
                if let Some(reason) = reason {
                    self.dim_lines(&[reason]);
                }
                if self.audit() {
                    self.note(&sandbox::exit_judged(*judge, *verdict, category.as_deref()));
                    let mut details = sandbox::judge_details(
                        model.as_deref(),
                        *chain_step,
                        *latency_ms,
                        *cached,
                        skipped,
                    );
                    if *reasked {
                        details = Some(match details {
                            Some(details) => format!("{details}; {REASKED}"),
                            None => format!("  {REASKED}"),
                        });
                    }
                    if let Some(details) = details {
                        self.dim_lines(&[details]);
                    }
                }
            }
            Event::SandboxSurfaceChanged { changes, asks, .. } => {
                // NOTE: as the view: one muted row per change under the call.
                let rows: Vec<String> = sandbox::surface_rows(changes, *asks, self.home)
                    .into_iter()
                    .map(|row| format!("  {row}"))
                    .collect();
                if !rows.is_empty() {
                    self.dim_lines(&rows);
                }
            }
            Event::SurfaceQuestionRequested { question_id, changes, .. } => {
                let subject = sandbox::SurfaceSubject::of(changes);
                self.note(&sandbox::surface_question(&subject, changes, self.home));
                self.surfaces.insert(*question_id, subject);
            }
            Event::SurfaceQuestionAnswered { question_id, keep, origin, .. } => {
                let subject = self.surfaces.remove(question_id).unwrap_or_default();
                let origin = origin.map(format::origin);
                self.note(&sandbox::surface_answered(&subject, *keep, origin));
            }
            Event::TurnSurfaceReport { files, .. } => {
                self.dim_lines(&sandbox::surface_report(files));
            }
            Event::SandboxUnavailable { reason } => {
                let reason = format::one_line(reason);
                self.note(&format!("sandbox unavailable: {reason}; auto turns run as cautious"));
            }
            Event::ApprovalResolved { call_id, decision, origin, .. } => {
                if *decision == efr_protocol::ApprovalDecision::Deny {
                    self.denied.insert(*call_id);
                }
                // NOTE: as the view says it: what the question asked about, and the phone
                // when the answer came from there.
                let question = self.asked.remove(call_id).map(|asked| asked.question);
                let (answer, rest) = decision_words(*decision, *origin);
                self.answered(question.as_deref(), answer, rest);
            }
            Event::AlwaysRuleSaved { outcome, .. } => self.note(&format::always::saved(outcome)),
            Event::ApprovalExpired { call_id, away, .. } => {
                self.denied.insert(*call_id);
                let asked = self.asked.remove(call_id);
                // NOTE: as the view says it: how long the question waited, or that the
                // user was away.
                let waited = asked.as_ref().and_then(|asked| asked.at).zip(self.at).and_then(
                    |(from, to)| std::time::Duration::try_from(to.duration_since(from)).ok(),
                );
                let (answer, rest) = expired_words(*away, waited);
                let question = asked.map(|asked| asked.question);
                self.answered(question.as_deref(), answer, rest.as_deref());
            }
            Event::ClassifierPaused { reason, denials, .. } => {
                self.pieces(&sandbox::paused_row(*reason, *denials, self.options.glyphs()));
            }
            Event::CacheDeleteApplied { paths, freed_bytes, .. } => {
                self.note(&sandbox::cache_freed(paths, *freed_bytes, self.home));
            }
            Event::HomeFileChanged { path, .. } => {
                // NOTE: a later change of a file that already has its line shows nothing.
                let Some(at) = self.home_changes.iter().position(|change| change.path == *path)
                else {
                    return;
                };
                let change = self.home_changes.remove(at);
                let real = change.real.as_deref();
                let separator = self.options.glyphs().separator;
                let line = match change.backup.as_deref() {
                    // NOTE: whole, not cut to the screen: the line names where the copy is.
                    Some(backup) => {
                        Some(sandbox::home_changed(path, real, Some(backup), self.home, separator))
                    }
                    None => sandbox::home_undo_line(
                        path,
                        real,
                        change.floor,
                        change.covered,
                        None,
                        self.home,
                        separator,
                    ),
                };
                if let Some(line) = line {
                    self.dim_lines(&[line]);
                }
            }
            Event::SnapshotTaken { root, phase, commit, files, skipped, ms, .. } => {
                if self.audit() {
                    self.note(&changes::snapshot_line(root, *phase, commit, *files, *skipped, *ms));
                }
            }
            Event::UndoApplied {
                undone_turn_id,
                redo,
                restored,
                trashed,
                deleted,
                conflicts,
                not_covered,
                refs,
                stopped,
                ..
            } => {
                let size = |count: &u32| usize::try_from(*count).unwrap_or(usize::MAX);
                let counts = changes::UndoCounts {
                    restored: size(restored),
                    trashed: size(trashed),
                    deleted: size(deleted),
                    conflicts: size(conflicts),
                    not_covered: size(not_covered),
                    stopped: *stopped,
                };
                self.note(&changes::undo_applied_line(*undone_turn_id, *redo, counts, refs));
            }
            Event::PresenceChanged { presence, source, .. } => {
                self.note(&sandbox::presence_changed(*presence, *source));
            }
            Event::SteeringDelivered { steers, .. } => {
                for seq in steers {
                    if let Some(at) = self.steers.iter().position(|(steer, _)| steer == seq) {
                        let (_, text) = self.steers.remove(at);
                        self.steer(&text);
                    }
                }
            }
            Event::ThoughtEnded { title, words, secs, .. } if self.verbose => {
                self.thought(title.as_deref(), words.as_deref(), *secs);
            }
            Event::ConversationCompacted(compaction) if self.switch.is_some() => {
                self.release_switch(Some((compaction.tokens_before, compaction.tokens_after)));
                if self.verbose {
                    self.summary(compaction.focus.as_deref(), compaction.summary.as_deref());
                }
            }
            Event::ConversationCompacted(compaction) => {
                self.out.push_str(self.spacing.before(Block::Row));
                let rows = context::compacted_rows(compaction, &self.inner);
                self.out.push_str(&format::lane_rows(&rows, format::LANE));
                if self.verbose {
                    self.summary(compaction.focus.as_deref(), compaction.summary.as_deref());
                }
            }
            // NOTE: the end lines of the view (TM-Commands frame 4, TM-Endings): the stop
            // reason, what the turn changed, then how it ended.
            Event::TurnCompleted { turn_id, stop, changes, undo, usage, context, .. } => {
                self.flush_calls();
                self.unread_steers();
                self.end_block();
                let glyphs = self.options.glyphs();
                if let Some(stop) = stop {
                    self.pieces(&ending::stop_line(stop, glyphs));
                }
                self.end_rows(*turn_id, true, changes.as_ref(), undo.as_ref());
                // NOTE: with `--verbose` the tokens stand on the done row.
                let took = self.took();
                let verbose = self.verbose;
                let line =
                    ending::done_line(took, usage.as_ref(), context.as_ref(), verbose, glyphs);
                self.outcome(line);
            }
            Event::TurnInterrupted { turn_id, changes, undo, usage, context, stopped_call } => {
                self.release_stopped(stopped_call.as_deref());
                self.flush_calls();
                // NOTE: an interrupt sends the steers that the model did not read again
                // as the next prompt, or the user takes them back: that prompt or the
                // note of `steering_withdrawn` shows them.
                self.steers.clear();
                self.end_block();
                self.end_rows(*turn_id, false, changes.as_ref(), undo.as_ref());
                let line =
                    ending::interrupted_line(self.took(), context.as_ref(), self.options.glyphs());
                self.outcome(line);
                self.usage(usage.as_ref());
            }
            Event::TurnFailed { turn_id, error, changes, undo, usage, account_out, .. } => {
                self.flush_calls();
                self.unread_steers();
                self.end_block();
                self.end_rows(*turn_id, false, changes.as_ref(), undo.as_ref());
                let failed = ending::failed_line(self.took(), self.options.glyphs());
                // NOTE: an account that was out keeps its reason on the row of the
                // outcome; the offer is not repeated: it is stale once a switch or a
                // reset happened (TM-Accounts 7).
                if let Some(out) = account_out {
                    // NOTE: each envelope has its time. Time is injected, so with none the
                    // reset names its full date, which reads right at any time.
                    let now = self.at.unwrap_or(Timestamp::UNIX_EPOCH);
                    let reason = accounts::history_reason(out, now, self.zone);
                    let note = self.outcome_line(failed, Some(reason));
                    self.stored_copy_note(note);
                    self.usage(usage.as_ref());
                    return;
                }
                // NOTE: the reason and its fix stand under the outcome, each on its row,
                // and the note of the stored copy under them, as in the turn
                // (`follow::view::ending`, TM-Endings 21, 22).
                let note = self.outcome_line(failed, None);
                let provider = self.provider.as_deref().unwrap_or(efr_config::DEFAULT_PROVIDER);
                let (reason, fix) = crate::error::turn_failure(error, provider);
                for row in ending::failure_rows(&reason, fix.as_ref()) {
                    self.out.push_str(&format::lane_rows(
                        &ending::rows(&row, UNDER, &self.inner),
                        format::LANE,
                    ));
                }
                self.stored_copy_note(note);
                self.usage(usage.as_ref());
            }
            Event::TurnCancelled { .. } => {
                self.unread_steers();
                self.note("cancelled when the daemon restarted");
            }
            Event::PromptWithdrawn { .. } => self.note("withdrawn before it ran"),
            Event::SteeringWithdrawn { steers, .. } => {
                self.steers.retain(|(seq, _)| !steers.contains(seq));
                let what = if steers.len() == 1 { "a steer" } else { "steers" };
                self.note(&format!("took back {what} that the model did not read"));
            }
            _ => {}
        }
    }

    /// The rows of the calls that started and whose end the page does not hold, such as
    /// a call of a turn that was interrupted: the rows that name them, or the row of a
    /// call that the user moved to a job, then the lines of their jobs.
    fn flush_calls(&mut self) {
        // NOTE: with no end of the turn, the row of a stopped call has no fact.
        self.release_stopped(None);
        // The rows of web steps that wait for a step whose end the page does not hold.
        let rest = self.web.order.rest();
        self.web_rows(rest);
        // NOTE: a question whose answer the page does not hold shows as it asked.
        let mut waiting: Vec<(CallId, Asked)> = self.asked.drain().collect();
        waiting.sort_by_key(|(call_id, _)| *call_id);
        for (_, asked) in waiting {
            self.approval(asked.heading, &asked.rest, asked.whole);
        }
        let mut questions: Vec<(QuestionId, (String, Vec<QuestionOption>))> =
            self.questions.drain().collect();
        questions.sort_by_key(|(question_id, _)| *question_id);
        for (_, (question, options)) in questions {
            let card = card::user_question(&question, &options, card::Asks::Elsewhere);
            self.pieces(&vec![
                (self.options.glyphs().question.to_owned(), Tone::Attention),
                (" ".to_owned(), Tone::Plain),
                (card.title, Tone::Text),
            ]);
            for row in &card.rows {
                if let card::Row::Text(pieces) = row {
                    let rows = ending::rows(pieces, UNDER, &self.inner);
                    self.out.push_str(&format::lane_rows(&rows, format::LANE));
                }
            }
        }
        for call_id in std::mem::take(&mut self.order) {
            let Some(call) = self.calls.remove(&call_id) else { continue };
            let (job, moved) = StartedJob::split(self.jobs.remove(&call_id));
            let row = match moved {
                Some(job) => call.row(self.at, Outcome::Moved(&job), None, &self.inner),
                None => call.header(&self.inner),
            };
            self.out.push_str(self.spacing.before(Block::Row));
            self.out.push_str(&format::lane_rows(&row, format::LANE));
            for line in job.into_iter().flatten() {
                self.note(&line);
            }
            self.release_jobs(call_id);
        }
    }

    /// How long the turn that started last ran until the event that the transcript
    /// writes now.
    fn took(&self) -> Option<std::time::Duration> {
        let (start, end) = (self.started?, self.at?);
        std::time::Duration::try_from(end.duration_since(start)).ok()
    }

    /// One row of the design at 2 columns under its prompt, as `pieces` paint it.
    fn pieces(&mut self, pieces: &Pieces) {
        if pieces.iter().all(|(text, _)| text.is_empty()) {
            return;
        }
        self.out.push_str(self.spacing.before(Block::Row));
        self.out.push_str(&format::lane_rows(&ending::rows(pieces, 0, &self.inner), format::LANE));
    }

    /// With `--verbose`, the tokens of a turn that carries its usage (DV10).
    fn usage(&mut self, usage: Option<&Usage>) {
        if let Some(usage) = usage.filter(|_| self.verbose) {
            self.dim_lines(&[format::usage_line(usage)]);
        }
    }

    /// Above a waiting prompt, the blank row before the end rows of a turn, after a row
    /// too, as the view writes it (`Block::End`, LN7-Wake 12). The end rows that follow
    /// stand together.
    fn end_block(&mut self) {
        // NOTE: a transcript keeps its end rows right under a row, as its snapshots
        // and TM-Web 14 have them.
        if self.notice.is_none() {
            return;
        }
        self.out.push_str(self.spacing.before(Block::End));
        // NOTE: the end rows go out as rows of the design, with no blank row between
        // them.
        let _ = self.spacing.before(Block::Row);
    }

    /// The end rows of a turn that `completed` or not, as the view shows them
    /// (`changes::end_rows`): the changes row, the line of `efr undo` or the count of the
    /// files, then muted the files of another program and what undo does not cover
    /// (`not covered: tools (job j1 runs)`). The files of the turn's calls go in the order
    /// of the calls. A turn that `efr undo` took back has no undo hint (O1).
    fn end_rows(
        &mut self,
        turn: TurnId,
        completed: bool,
        changes: Option<&FileChanges>,
        undo: Option<&TurnUndoInfo>,
    ) {
        let order = std::mem::take(&mut self.changed);
        let facts = changes::EndFacts {
            completed,
            changes,
            undo,
            order: &order,
            not_covered: undo.map_or(&[], |undo| undo.not_covered.as_slice()),
            undone: self.undone.contains(&turn),
        };
        let rows = changes::end_rows(&facts, format::lane_fit(&self.inner), self.options);
        if let Some(row) = &rows.changed {
            self.pieces(row);
        }
        let muted: Vec<String> = rows.muted.into_iter().chain(rows.not_covered).collect();
        if !muted.is_empty() {
            self.dim_lines(&muted);
        }
    }

    /// An approval: `approval needed:` with the lines of its heading and, after them,
    /// `rest`. A heading of one line and the rest share a line, which a note cuts to
    /// the screen unless `whole`; the lines of a command of several lines stay whole.
    fn approval(&mut self, mut heading: Vec<String>, rest: &str, whole: bool) {
        if let [only] = heading.as_slice() {
            let line = match rest {
                "" => format!("approval needed: {only}"),
                rest => format!("approval needed: {only}; {rest}"),
            };
            if whole {
                self.dim_lines(&[line]);
            } else {
                self.note(&line);
            }
            return;
        }
        if let Some(first) = heading.first_mut() {
            *first = format!("approval needed: {first}");
        }
        if !rest.is_empty() {
            heading.push(rest.to_owned());
        }
        self.dim_lines(&heading);
    }

    /// What a compaction kept, for `--verbose`: the focus that the user asked for, then
    /// the summary as the model wrote it, each line dim and indented.
    fn summary(&mut self, focus: Option<&str>, summary: Option<&str>) {
        let mut lines = Vec::new();
        if let Some(focus) = focus {
            lines.push(format!("  focus: {}", format::one_line(focus)));
        }
        if let Some(summary) = summary {
            lines.push("  summary:".to_owned());
            lines.extend(format::lines(summary).lines().map(|line| match line {
                "" => String::new(),
                line => format!("    {line}"),
            }));
        }
        if !lines.is_empty() {
            self.dim_lines(&lines);
        }
    }

    /// Text that a program or a notice wrote, for `--verbose`: each line dim, indented
    /// and safe to print. Nothing for a blank text.
    fn indented(&mut self, text: &str) {
        let lines: Vec<String> =
            format::lines(text).lines().map(|line| format!("    {line}")).collect();
        if lines.iter().any(|line| !line.trim().is_empty()) {
            self.dim_lines(&lines);
        }
    }

    /// A prompt as the view shows it (TM-Commands frame 4): `› <first line>  14:31`, the
    /// mark in `accent`, the prompt bold, the time `muted`; each further line at 2
    /// columns, bold.
    fn prompt(&mut self, text: &str) {
        self.out.push_str(self.spacing.before(Block::Prompt));
        let glyphs = self.options.glyphs();
        let time = self.at.map(|at| short_time(at, self.zone));
        for (at, line) in format::lines(text).lines().enumerate() {
            if at == 0 {
                let mut pieces = vec![
                    (glyphs.prompt.to_owned(), Tone::Accent),
                    (" ".to_owned(), Tone::Plain),
                    (line.to_owned(), Tone::Bold),
                ];
                if let Some(time) = &time {
                    pieces.push(("  ".to_owned(), Tone::Plain));
                    pieces.push((time.clone(), Tone::Dim));
                }
                // NOTE: in the full form the line wraps under its text (section 7); else
                // the terminal wraps it.
                if self.verbose {
                    let hang = text_width(glyphs.prompt, self.options.width_method()) + 1;
                    self.out.push_str(&full::hung_rows(&pieces, hang, self.options));
                } else {
                    self.out.push_str(&format::own_line(&pieces, self.options));
                }
            } else {
                let _ = writeln!(self.out, "  {}", format::paint(line, Tone::Bold, self.options));
            }
        }
    }

    /// The muted line under a prompt at 2 columns: the model as `,model` takes it, its
    /// effort and the mode, such as `work/claude-opus-5-5 high · cautious`. The default
    /// account of a kind has a name only when two or more accounts listed the model when
    /// the turn ran, such as `openai/gpt-6.1-sol` (TM-Accounts 7).
    fn model_line(&mut self, settings: &EffectiveSettings) {
        let dot = format::status::separator(self.options);
        let model = format::one_line(&settings.model);
        let mut line =
            match accounts::model_account(settings.provider.as_deref(), settings.many_accounts) {
                Some(account) => format!("{account}/{model}"),
                None => model,
            };
        if let Some(effort) = settings.effort.as_ref().or(settings.default_effort.as_ref()) {
            let _ = write!(line, " {}", format::one_line(effort));
        }
        let _ = write!(line, "{dot}{}", settings.mode);
        self.out.push_str(self.spacing.before(Block::Row));
        let _ = writeln!(self.out, "{INDENT}{}", format::paint(&line, Tone::Dim, self.options));
        // NOTE: on a terminal one blank row stands under the lines of the prompt, as the
        // view writes it (the Lanes build).
        if self.options.is_terminal() {
            self.spacing = Spacing::under_prompt();
        }
    }

    /// The line of a switch of model between two turns (TM-Commands frame 4) that waits,
    /// with the counts of a compaction that came right after it: the pieces of the
    /// view's `⇄` line, then the time of the switch. It stands before the prompt of its
    /// turn, apart by a blank line on each side, as the board draws it.
    fn release_switch(&mut self, compacted: Option<(u64, u64)>) {
        let Some(switch) = self.switch.take() else {
            return;
        };
        let (turn, from, to, at) = *switch;
        // NOTE: an older efrd records no effort of the new side; the turn's settings
        // name it.
        let mut to = to;
        if to.effort.is_none() && to.default_effort.is_none() {
            to.effort.clone_from(&self.effort);
        }
        let mut line = String::new();
        for (text, tone) in &format::route::model_line(&from, &to, compacted, self.options.glyphs())
        {
            line.push_str(&format::paint(text, *tone, self.options));
        }
        if let Some(at) = at {
            let time =
                format!("{}{}", format::status::separator(self.options), short_time(at, self.zone));
            line.push_str(&format::paint(&time, Tone::Dim, self.options));
        }
        line.push('\n');
        match self.prompt_at {
            // NOTE: after the blank line before the prompt; the prompt keeps a blank line
            // of its own after the switch.
            Some((prompted, offset)) if prompted == turn => {
                let blank =
                    self.out[offset..].len() - self.out[offset..].trim_start_matches('\n').len();
                line.push('\n');
                self.out.insert_str(offset + blank, &line);
            }
            _ => {
                self.out.push_str(self.spacing.before(Block::Prompt));
                self.out.push_str(&line);
            }
        }
    }

    /// The rows of `call` in the full form (`--verbose`, D13): its row with nothing cut,
    /// the whole command of a shell call and the last lines of its output (`lines`, with
    /// the count of the lines before them), then the whole `diff` of a file write,
    /// wrapped (section 7 of the r016 plan). A long command links to its file (D15).
    #[expect(clippy::too_many_arguments, reason = "the facts of one call's end")]
    fn full_call(
        &mut self,
        call: &Call,
        outcome: Outcome<'_>,
        edit: Option<&CallEdit>,
        lines: &LastLines,
        diff: Option<&str>,
        changes: Option<&FileChanges>,
        patch: bool,
    ) -> String {
        let full = call.full(self.at, outcome, edit, lines, &self.inner);
        let written = full::full_call(&full, self.home, self.links, &self.inner);
        self.files.extend(written.files);
        let mut rows = written.rows;
        let deleted = edit.is_some_and(CallEdit::deleted) && outcome == Outcome::Ran;
        if deleted {
            rows.push_str(&crate::follow::call_deleted(&self.inner));
        } else if let Some(diff) = diff.filter(|diff| !diff.trim().is_empty()) {
            // NOTE: a patch's diff names each of its files; the row of an `edit` call
            // names its one file and gives the diff its syntax.
            let path = if patch { None } else { call.subject() };
            rows.push_str(&call_diff(diff, path, None, changes, &self.inner));
        }
        rows
    }

    /// A text of the model, written in the form that the events of `after` give it (D37):
    /// on a terminal, a text that a work call follows is a lane note when it takes 10
    /// rows or less at the width of the print (`format::fold::Talk`), else an answer.
    /// Off a terminal every text is an answer.
    fn text(&mut self, text: &str, after: &[&EventEnvelope]) {
        if !self.options.is_terminal() {
            self.message(text);
            return;
        }
        let answer = self.options.clone().with_answer_mark(true);
        let rendered = render(text, &answer);
        let rows = rows_of(&rendered, self.options.width(), self.options.width_method());
        let talk = Talk::new(rows, NOTE_ROWS);
        let form = after
            .iter()
            .find_map(|envelope| talk.next(Some(&envelope.event)))
            .or_else(|| talk.next(None));
        match form {
            Some(Form::Note) => {
                let note = if self.verbose {
                    fold::whole_note(text, self.home, &self.inner)
                } else {
                    fold::note_row(text, self.home, &self.inner)
                };
                if !note.is_empty() {
                    self.out.push_str(self.spacing.before(Block::Row));
                    self.out.push_str(&format::lane_rows(&note, format::LANE));
                }
            }
            Some(Form::Answer) | None => self.answer(text, &rendered, rows),
        }
    }

    /// An answer on a terminal: `rendered`, its `rows` rows with the mark of an answer
    /// before its first block, at column 0. With `--last`, one row: the mark, its first
    /// words cut after a whole word, and how many rows it has, such as `● Pushed. A
    /// steer that lands… (5 rows)`.
    fn answer(&mut self, text: &str, rendered: &str, rows: usize) {
        self.out.push_str(self.spacing.before(Block::Message));
        if let Some(room) = self.notice {
            self.capped(rendered, room);
            return;
        }
        if !self.last {
            self.out.push_str(rendered);
            if !rendered.ends_with('\n') {
                self.out.push('\n');
            }
            return;
        }
        let glyphs = self.options.glyphs();
        let method = self.options.width_method();
        let count = if rows == 1 { " (1 row)".to_owned() } else { format!(" ({rows} rows)") };
        // NOTE: the cut leaves room for a count of 2 digits, so the words of an answer
        // do not depend on its count.
        let room = format::lane_room(self.options)
            .saturating_sub(text_width(glyphs.answer, method) + 1)
            .saturating_sub(text_width(&count, method).max(text_width(WIDE_COUNT, method)));
        let words = fold::note_words(text, text.len(), self.home);
        let words = format::cut_words(&words, room, glyphs.more, method);
        let row = vec![
            (glyphs.answer.to_owned(), format::Piece::Answer.tone()),
            (" ".to_owned(), Tone::Plain),
            (words, Tone::Text),
            (count, Tone::Dim),
        ];
        self.out.push_str(&format::own_line(&row, self.options));
    }

    /// An answer above a waiting prompt (LN7-Wake): the lines of `rendered` that fit in
    /// `room` rows, cut between two lines (`fold::cut_at_block`), then the muted row
    /// `… 5 more rows · ,last shows all` in the lane for the rest.
    fn capped(&mut self, rendered: &str, room: usize) {
        let (width, method) = (self.options.width(), self.options.width_method());
        let lines: Vec<&str> = rendered.split_inclusive('\n').collect();
        let sizes: Vec<(usize, bool)> = lines
            .iter()
            .map(|line| {
                let line = line.strip_suffix('\n').unwrap_or(line);
                (display_rows(line, usize::from(width), method), display_width(line, method) == 0)
            })
            .collect();
        let (shown, hidden) = fold::cut_at_block(&sizes, room);
        for line in &lines[..shown] {
            self.out.push_str(line);
        }
        if !self.out.ends_with('\n') {
            self.out.push('\n');
        }
        if hidden > 0 {
            self.out
                .push_str(&format::lane_rows(&full::more_rows(hidden, &self.inner), format::LANE));
        }
    }

    /// The row of a phase of reasoning that ran `secs` seconds (`--verbose`, the spec row
    /// "Thought"): `▸ <title>  thought 4s` at the lane, the title in italic, all muted;
    /// a phase with no title shows its first words.
    fn thought(&mut self, title: Option<&str>, words: Option<&str>, secs: u64) {
        let Some(label) = title.or(words) else { return };
        let label = fold::note_words(label, label.len(), self.home);
        let took = format::elapsed(std::time::Duration::from_secs(secs));
        self.pieces(&vec![
            (format!("{} ", self.options.glyphs().thought), Tone::Dim),
            (label, format::Piece::Purpose.tone()),
            (format!("  thought {took}"), Tone::Dim),
        ]);
    }

    /// The user's steer after the model read it, at column 0 between blank rows, as the
    /// prompt: `› use TurnState, not a new enum`.
    fn steer(&mut self, text: &str) {
        self.out.push_str(self.spacing.before(Block::Steer));
        let pieces = [
            (self.options.glyphs().prompt.to_owned(), Tone::Accent),
            (" ".to_owned(), Tone::Plain),
            (format::one_line(text), Tone::TextBold),
        ];
        self.out.push_str(&format::own_line(&pieces, self.options));
    }

    /// The steers of a turn that ended, or of a page that ended, with no model call that
    /// read them, before the rows of its end, so no steer of the page goes unseen.
    fn unread_steers(&mut self) {
        for (_, text) in std::mem::take(&mut self.steers) {
            self.steer(&text);
        }
    }

    /// The text of an answer at 2 columns under its prompt, as the rows of the turn, so
    /// a turn is one block and the prompts stand out at the left edge. The text is
    /// rendered 2 columns narrower, so no row gets wider than the screen. Off a
    /// terminal, each citation mark is `[n]`, as a followed turn writes it.
    fn message(&mut self, text: &str) {
        self.out.push_str(self.spacing.before(Block::Message));
        let mut rows = if self.options.is_terminal() {
            render(text, &self.inner)
        } else {
            render(&plain_marks(text, true).0, &self.inner)
        };
        if !self.options.is_terminal() && !rows.ends_with('\n') {
            rows.push('\n');
        }
        self.out.push_str(&format::lane_rows(&rows, format::LANE));
    }

    /// A row of the turn at 2 columns under its prompt (TM-Commands frame 4), cut to the
    /// screen.
    fn note(&mut self, text: &str) {
        self.out.push_str(self.spacing.before(Block::Row));
        self.out.push_str(&format::lane_rows(&render_trace(text, &self.inner), format::LANE));
    }

    /// The head row of turn `turn`, which the job notice `notice` started, where a prompt
    /// would stand (`format::jobs::wake_head`, LN7-Wake): it names the jobs of every
    /// notice that started the turn, from `notice` and the events `after` it, and the
    /// title of the conversation, in the error colour for a turn that failed.
    fn wake_head(&mut self, turn: TurnId, notice: &Event, after: &[&EventEnvelope]) {
        let mut woke: Vec<efr_protocol::JobId> = Vec::new();
        let mut failed = false;
        for event in std::iter::once(notice).chain(after.iter().map(|envelope| &envelope.event)) {
            match event {
                Event::JobNotice { turn_id, woke: true, job_id, .. }
                    if *turn_id == turn && !woke.contains(job_id) =>
                {
                    woke.push(job_id.clone());
                }
                Event::TurnFailed { turn_id, .. } if *turn_id == turn => failed = true,
                _ => {}
            }
        }
        let head = jobs::wake_head(&woke, self.title, failed, &self.inner);
        self.out.push_str(self.spacing.before(Block::Prompt));
        self.out.push_str(&format::lane_rows(&ending::rows(&head, 0, &self.inner), format::LANE));
    }

    /// The rows of a job event (`format::jobs::notice_row`), made in the options of the
    /// lane, as rows of the turn under its prompt.
    fn job_rows(&mut self, rows: &str) {
        if rows.is_empty() {
            return;
        }
        self.out.push_str(self.spacing.before(Block::Row));
        self.out.push_str(&format::lane_rows(rows, format::LANE));
    }

    /// Dim rows that keep their indentation and all their words, unlike a note, which
    /// is cut to the screen: an exit's line and its facts must stay complete. On a
    /// terminal a line wider than the lane wraps at its words, each next row
    /// [`format::DIM_HANG`] columns in from the line's own indent, so no row starts at
    /// column 0.
    fn dim_lines(&mut self, lines: &[String]) {
        self.out.push_str(self.spacing.before(Block::Row));
        for line in lines {
            self.dim_line(line);
        }
    }

    /// The rows of one line of [`dim_lines`](Self::dim_lines), in the block that stands.
    fn dim_line(&mut self, line: &str) {
        // NOTE: the room of the lane, from the options of the lane: each row stands
        // after `INDENT`.
        let text = line.trim_start();
        let indent = &line[..line.len() - text.len()];
        // NOTE: the indent is spaces, so its length is its width.
        let rows = format::wrap_dim(text, indent.len(), &self.inner);
        // NOTE: a blank line stays a blank row.
        let rows = if rows.is_empty() { vec![String::new()] } else { rows };
        for row in rows {
            let row = format::paint(&format!("{indent}{row}"), Tone::Dim, self.options);
            let _ = writeln!(self.out, "{INDENT}{row}");
        }
    }

    /// True for the rows of `--verbose` that only audit a call: the snapshots, the
    /// needs that a call declared and the record of an exit with its judge. `--last`
    /// (`,last`) shows the work of the turn in full without them, as the last-* frames
    /// draw it.
    fn audit(&self) -> bool {
        self.verbose && !self.last
    }

    /// The end of the events of a group: the run of folded calls, then the partial
    /// message.
    fn end_group(&mut self) {
        let run = self.fold_row();
        self.out.push_str(&run);
        self.flush();
    }

    /// Writes the partial message, if any. The run of folded calls before it stands
    /// before it ([`event`](Self::event)).
    fn flush(&mut self) {
        if let Some((turn, index, text)) = self.partial.take() {
            // NOTE: a text that the turn never completed is an answer.
            self.text(&text, &[]);
            self.printed = Some((turn, index, text));
        }
    }

    fn finish(mut self) -> Printed {
        let mark = self.out.len();
        self.release_switch(None);
        self.flush_calls();
        let run = self.fold_row();
        self.out.insert_str(mark, &run);
        self.flush();
        // NOTE: a page that ends before a model call read a steer (a turn that still
        // runs, or a page border inside a turn) shows the steer last, as the end of a
        // turn does. A `steering_delivered` on the next page then names no steer of its
        // own page and adds no row.
        self.unread_steers();
        Printed { text: self.out, files: self.files }
    }

    /// The row of the run of folded calls with the separator that it took when its
    /// first call joined, at 2 columns under its prompt, and an empty run in its place;
    /// nothing while it holds no call.
    fn fold_row(&mut self) -> String {
        // NOTE: the separator is blank rows, which stay empty in the lane.
        format::lane_rows(&self.fold.take(&self.inner), format::LANE)
    }
}

/// A switch of model that waits for the event after it: its turn, the model before, the
/// model after and when it was recorded.
type Switched = (TurnId, SwitchedModel, SwitchedModel, Option<Timestamp>);

/// A question of a call that waits for its answer in the transcript.
struct Asked {
    /// The text of its `?` row, such as `allow network (github.com) for git push`.
    question: String,
    /// Its heading and what asks, as `approval needed:` lines, for a question whose
    /// answer the page does not hold.
    heading: Vec<String>,
    rest: String,
    /// Those lines stay whole: the lines of an exit.
    whole: bool,
    /// When it asked.
    at: Option<Timestamp>,
}

/// The indent of the rows of a turn under its prompt.
const INDENT: &str = "  ";

/// The indent of what `--verbose` puts under a row of web search, after [`INDENT`]: 6
/// columns in all (TM-Web 15).
const VERBOSE_INDENT: &str = "    ";

/// `at` in `zone` as hours and minutes, `14:31`.
fn short_time(at: Timestamp, zone: &TimeZone) -> String {
    let zoned = at.to_zoned(zone.clone());
    jiff::fmt::strtime::format("%H:%M", &zoned).unwrap_or_default()
}

mod json;
pub(crate) mod notice;
#[cfg(test)]
mod tests;
