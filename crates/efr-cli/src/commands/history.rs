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
//! `--verbose` adds one muted line of tokens at the end of each turn that carries its
//! usage, also an interrupted or failed one, such as `18.2k in, 1.1k out, cache 91%,
//! wrote 1.2k (1h)` (`format::usage_line`), and says when the reviewer asked its model
//! again because it wrote no real reason. It also adds one muted line under each shell
//! call that names `needs`: the members with their words, such as `needs: network, view
//! network`, so a view, which has no record, shows too.
//!
//! Background jobs show as the view shows them: a job's start, its end, a line that
//! matched its `watch` pattern, a notice that did not start a turn and a port that efr
//! forwards or not, with the URL as an OSC 8 link on a terminal. A call that the user
//! moved to a job with Ctrl+B shows `job j3 · output $SCRATCH/jobs/j3.out · ends in 60
//! min` and the exits that the answer to the move covered. A turn that a job notice
//! started shows `↪ a job notice started this turn (not your input)` where a prompt
//! would stand. `--verbose` adds the text of each notice and the tail of each end, through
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
    JudgeKind, Launch, Method, Origin, PageCursor, QuestionId, Seq, StoredCopyReason,
    SwitchedModel, TurnId, TurnUndoInfo, Usage, WebAction, WebResult, WebSource,
};
use efr_render::{Glyphs, RenderOptions, render, render_trace};
use efr_transport::client::Client;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use crate::cli::HistoryArgs;
use crate::context::Context;
use crate::error::CliError;
use crate::follow::{Call, Outcome, plain_marks};
use crate::format::changes::HomeChange;
use crate::format::ending::UNDER;
use crate::format::fold::{self, Proof, Verdict};
use crate::format::route::Pieces;
use crate::format::web::{self, End, Ended, Fit};
use crate::format::{
    self, Block, Spacing, Tone, accounts, attach, card, changes, context, ending, jobs, resume,
    sandbox,
};
use crate::live::effective_width;
use crate::output::Output;

/// What `--verbose` adds to the reviewer's line when it asked its model again (DV42).
const REASKED: &str = "asked again for a real reason";

/// Conversations asked for per page while matching the start of an id.
const PAGE: u32 = 100;
/// Pages read at most while matching.
const MAX_PAGES: usize = 10;
/// The shortest start of an id that is matched; shorter would match nearly all.
pub(crate) const MIN_PREFIX: usize = 4;

pub(crate) async fn run(
    ctx: &Context,
    out: &mut Output,
    args: &HistoryArgs,
) -> Result<(), CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    let cursor = args.cursor.as_deref().map(PageCursor::new);
    if args.list {
        let method =
            Method::ConversationsList(ConversationsList { cursor, limit: args.limit, tty: None });
        let list: ConversationsListResult = client.call(method).await?;
        let options = ctx.render_options(effective_width(ctx.screen.size()));
        return out.out(&format::conversations(&list, ctx.clock.now(), &options));
    }
    // NOTE: the bare command shows the conversation that the user most likely means
    // (TM-Commands 4); `--list` lists them.
    let chosen = choose(&client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
    let Some((conversation_id, picked)) = chosen else {
        return out.out("no conversations yet\n");
    };
    let method = Method::ConversationHistory(ConversationHistory {
        conversation_id,
        cursor,
        limit: args.limit,
    });
    let page: ConversationHistoryResult = client.call(method).await?;
    let size = ctx.screen.size();
    let options = ctx.render_options(effective_width(size));
    let head = head_of(&client, conversation_id, options.glyphs()).await;
    let shown = Shown {
        options: &options,
        verbose: args.verbose,
        home: ctx.home.as_deref(),
        zone: &ctx.time_zone,
        head: head.as_ref(),
        file_links: !ctx.term.ssh,
    };
    let mut text = String::new();
    if let Some(picked) = Picked::said(picked) {
        text.push_str(&picked.note("efr history --list lists them all", &options));
    }
    text.push_str(&transcript(conversation_id, &page, &shown));
    out.out(&text)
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
    /// Also show the record of each exit and how it was judged.
    pub(crate) verbose: bool,
    /// The home directory, which paths of the sandbox's lines start with as `~`.
    pub(crate) home: Option<&'a Path>,
    /// The time zone of the times of the prompts.
    pub(crate) zone: &'a TimeZone,
    /// What the head says of the conversation, when efrd named it.
    pub(crate) head: Option<&'a Head>,
    /// A `file://` link opens a file at this terminal: `efr` does not run over SSH, so
    /// the name in a chip row links to the copy of its file.
    pub(crate) file_links: bool,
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
    let options = shown.options;
    let mut out = head_line(conversation_id, page, shown);
    out.push('\n');
    if let Some(cursor) = &page.next_cursor {
        let earlier = format!(
            "earlier events: efr history {conversation_id} --cursor {}",
            format::one_line(cursor.as_str())
        );
        let _ = writeln!(out, "{}", format::paint(&earlier, Tone::Dim, options));
    }
    let mut transcript = Transcript::new(shown, out);
    for group in in_turn_order(&page.events) {
        transcript.home_changes(&group);
        transcript.web_group(&group);
        for envelope in group {
            transcript.event(envelope);
        }
        transcript.end_group();
    }
    let turns = transcript.turns;
    let mut out = transcript.finish();
    if turns > 0 && !shown.verbose {
        let _ = write!(out, "\n{}\n", format::paint(VERBOSE_ADDS, Tone::Dim, options));
    }
    out
}

/// The last line of a transcript without `--verbose`. The reasoning and the tokens of
/// each call are in no event, so `--verbose` cannot add them (TM-Commands frame 4).
const VERBOSE_ADDS: &str =
    "efr history --verbose adds the output tails and the tokens of each turn";

/// The first line of a transcript: the title in `text` bold, then, `muted`, its place,
/// the start of its id and its prompt turns, such as `fix steer race in turn loop · app
/// · 019a9b11 · 3 turns`. Without a head from efrd: the turns that the page started.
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
    let _ = write!(rest, "{short}{dot}{turns} {word}");
    format!(
        "{} {}\n",
        format::paint(&title, Tone::TextBold, options),
        format::paint(&format!("{}{rest}", dot.trim_start()), Tone::Dim, options)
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
/// its own at its place.
///
/// NOTE: the log is in event order, so the events of a turn and the prompts queued
/// while it ran interleave. A transcript in that order shows a queued prompt in the
/// middle of the turn before it.
fn in_turn_order(page: &[EventEnvelope]) -> Vec<Vec<&EventEnvelope>> {
    let mut groups: Vec<Group<'_>> = Vec::new();
    let mut by_turn: HashMap<TurnId, usize> = HashMap::new();
    for envelope in page {
        let at = match envelope.event.turn_id() {
            Some(turn) => *by_turn.entry(turn).or_insert_with(|| {
                groups.push(Group { events: Vec::new(), queued: None, started: None });
                groups.len() - 1
            }),
            None => {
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
            Event::TurnStarted { .. } if group.started.is_none() => {
                group.started = Some(envelope.seq);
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
    out: String,
    spacing: Spacing,
    tools: HashMap<CallId, String>,
    /// Calls that ran in the sandbox, whose failure says so.
    contained: HashSet<CallId>,
    /// The exit of each call, for the line of its approval and of the reviewer.
    exits: HashMap<CallId, sandbox::Requested>,
    /// For the `privilege` exits of the current turn so far: true when each opened a
    /// socket that gives root; `None` before the first. The record of a later exit
    /// names an earlier one by its kind only.
    root_sockets: Option<bool>,
    /// The command of each shell call, whose approval shows each of its lines.
    commands: HashMap<CallId, String>,
    /// The newest text of a message that has not completed, which a turn that ended
    /// early never completes.
    partial: Option<(TurnId, u32, String)>,
    /// The text of a message that a flush printed before its completion came: a
    /// completion of the same message with the same text prints nothing (C2.8a).
    printed: Option<(TurnId, u32, String)>,
    /// The turns that a job notice started, whose mark shows once.
    woken: HashSet<TurnId>,
    /// The files outside the roots that the calls of the current group changed, one
    /// entry for each path. A file's line shows at its first change.
    home_changes: Vec<HomeChange>,
    zone: &'a TimeZone,
    /// When the event that the transcript writes now was recorded.
    at: Option<Timestamp>,
    /// The effort of the turn that started last, for its line of a switch of model.
    effort: Option<String>,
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
    /// The calls of `calls` in the order that they started.
    order: Vec<CallId>,
    /// The files of a patch of several files with their counts, such as `src/a.rs +1 -1,
    /// new notes.md +1`: the row of its call counts them, and with no diff in the
    /// transcript this line names them.
    patches: HashMap<CallId, String>,
    /// The line of the needs that each shell call declared, for `--verbose`: it stands
    /// under the call's row (`sandbox::needs_line`).
    needs: HashMap<CallId, String>,
    /// The lines of the job that a call started, which stand under the call's row (the
    /// job's line and the exits that a move covered), and the job of a call that the
    /// user moved to one.
    jobs: HashMap<CallId, (Vec<String>, Option<efr_protocol::JobId>)>,
    /// What the question of each call asked about, such as `network (github.com)`, for
    /// the line of its answer, which takes the place of the question; and the lines of
    /// the question, which show when the page holds no answer.
    asked: HashMap<CallId, Asked>,
    /// The labels of the options of each question of the model that has no end yet,
    /// for the line of its answer.
    questions: HashMap<QuestionId, Vec<String>>,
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
    fold: (&'static str, Vec<fold::Item>),
}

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

impl<'a> Transcript<'a> {
    fn new(shown: &Shown<'a>, out: String) -> Transcript<'a> {
        let width = shown.options.width();
        Transcript {
            options: shown.options,
            inner: shown.options.clone().with_width(width.saturating_sub(2).max(1)),
            verbose: shown.verbose,
            home: shown.home,
            out,
            spacing: Spacing::default(),
            tools: HashMap::new(),
            contained: HashSet::new(),
            exits: HashMap::new(),
            root_sockets: None,
            commands: HashMap::new(),
            partial: None,
            printed: None,
            woken: HashSet::new(),
            home_changes: Vec::new(),
            zone: shown.zone,
            at: None,
            effort: None,
            turns: 0,
            prompt_at: None,
            switch: None,
            cwd: None,
            started: None,
            calls: HashMap::new(),
            denied: HashSet::new(),
            lined: HashSet::new(),
            refusals: HashMap::new(),
            order: Vec::new(),
            patches: HashMap::new(),
            needs: HashMap::new(),
            jobs: HashMap::new(),
            asked: HashMap::new(),
            questions: HashMap::new(),
            web: Box::default(),
            chips: HashMap::new(),
            known: attach::Known::default(),
            file_links: shown.file_links,
            // NOTE: `--verbose` shows each call in full (D13), so nothing folds there.
            proof: Proof::new(shown.options.is_terminal(), !shown.verbose),
            fold: ("", Vec::new()),
        }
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
    /// a file that several calls changed shows one line.
    fn home_changes(&mut self, group: &[&EventEnvelope]) {
        self.home_changes.clear();
        for change in group.iter().filter_map(|envelope| HomeChange::of(&envelope.event)) {
            changes::add_home_change(&mut self.home_changes, change);
        }
    }

    /// Takes one event. The run of folded calls before it, when it holds any, stands
    /// before what the event writes.
    fn event(&mut self, envelope: &EventEnvelope) {
        let mark = self.out.len();
        self.proof.event(&envelope.event);
        self.take_event(envelope);
        if self.out.len() > mark {
            let run = self.fold_row();
            self.out.insert_str(mark, &run);
        }
    }

    fn take_event(&mut self, envelope: &EventEnvelope) {
        if !matches!(envelope.event, Event::ConversationCompacted(_)) {
            self.release_switch(None);
        }
        self.at = Some(envelope.at);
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
                    self.message(text);
                }
            }
            other => {
                self.flush();
                self.other(other);
            }
        }
    }

    /// The model's question as the view leaves it (TM-Questions 0.0.12): the question
    /// with its options under it, then the line of its end.
    fn user_question(&mut self, event: &Event) {
        match event {
            Event::UserQuestionRequested { question_id, question, options, .. } => {
                let card = card::user_question(question, options, card::Asks::Elsewhere);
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
                let labels = options.iter().map(|option| option.label.clone()).collect();
                self.questions.insert(*question_id, labels);
            }
            Event::UserQuestionAnswered { question_id, answer, origin, .. } => {
                let labels = self.questions.remove(question_id).unwrap_or_default();
                let glyphs = self.options.glyphs();
                let (end, words) = card::question_end(answer, *origin, &labels, glyphs.separator);
                let (mark, tone) = end.mark(glyphs);
                self.pieces(&vec![
                    (mark.to_owned(), tone),
                    (" ".to_owned(), Tone::Plain),
                    (words, Tone::Dim),
                ]);
            }
            _ => {}
        }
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
            Event::TurnStarted { turn_id, settings, cwd, unread_attachments, .. } => {
                self.turns += 1;
                self.started = self.at;
                self.root_sockets = None;
                self.cwd = Some(cwd.clone());
                if let Some(settings) = settings {
                    self.effort =
                        settings.effort.clone().or_else(|| settings.default_effort.clone());
                    self.model_line(settings);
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
                    self.note(&sandbox::fallback_note(fallback, settings.mode));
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
                if matches!(launch, Some(Launch::Contained { .. })) {
                    self.contained.insert(*call_id);
                }
                if self.verbose
                    && let Some(line) = sandbox::needs_line(input)
                {
                    self.needs.insert(*call_id, line);
                }
                // NOTE: the row of a call says how it ended (TM-Commands frame 4), so it
                // shows at the call's end, as the view writes it.
                let text = format::call_text(tool, input).shortened(self.cwd.as_deref(), self.home);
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
                let moved = job.moved_from.is_some().then(|| job.id.clone());
                let mut lines = vec![jobs::started(job, self.options.glyphs())];
                lines.extend(jobs::moved_exits(job, self.home));
                self.jobs.insert(*call_id, (lines, moved));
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
            Event::JobNotice { turn_id, woke, job_id, text, .. } => {
                // Each notice of a turn that notices started says so; the mark shows once.
                if *woke && self.woken.insert(*turn_id) {
                    self.out.push_str(self.spacing.before(Block::Prompt));
                    let _ = writeln!(self.out, "{}", jobs::wake_painted(self.options));
                } else if !*woke {
                    self.note(&jobs::notice_rides(job_id));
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
                let url = jobs::link_of(event);
                // NOTE: a row of matched lines takes the room after the indent.
                let columns = format::columns(self.options)
                    .map(|(width, method)| (width.saturating_sub(INDENT.len()), method));
                for row in jobs::conversation_rows(event) {
                    self.out.push_str(self.spacing.before(Block::Row));
                    let painted = format::paint(&row.shown(columns), Tone::Dim, self.options);
                    let _ = writeln!(
                        self.out,
                        "{INDENT}{}",
                        jobs::linked(&painted, url.as_deref(), self.options)
                    );
                }
                if let Event::JobEnded { tail, surface_changes, .. } = event
                    && self.verbose
                {
                    let changed: Vec<String> = surface_changes
                        .iter()
                        .map(|change| {
                            format!("  {}", sandbox::surface_change(change, self.home).trim())
                        })
                        .collect();
                    if !changed.is_empty() {
                        self.dim_lines(&changed);
                    }
                    self.indented(tail);
                }
            }
            Event::ToolCallCompleted {
                call_id,
                is_error,
                exit_code,
                sandbox: summary,
                refusal,
                changes,
                diff,
                quiet,
                left_running,
                attachments,
                ..
            } => {
                self.known.add(attachments);
                let tool = self.tools.get(call_id).map_or("the tool", String::as_str);
                let contained = self.contained.contains(call_id)
                    || summary.as_ref().is_some_and(|summary| summary.confined);
                let setup = summary.as_ref().and_then(|summary| summary.setup_error.as_deref());
                let (job, moved) = self.jobs.remove(call_id).unzip();
                let moved = moved.flatten();
                self.order.retain(|started| started != call_id);
                if self.lined.remove(call_id) {
                    // NOTE: the `!` row named the line, and the floor's text that a
                    // refusal of the floor holds: a refusal is one row.
                    self.calls.remove(call_id);
                } else if let Some(mut call) = self.calls.remove(call_id) {
                    call.read(attachments);
                    call.changed(changes.as_ref());
                    // NOTE: the row of the view (TM-Commands frame 4), with no diff and no
                    // tail: `--verbose` adds the tails.
                    let words = self.refusals.remove(call_id);
                    let refusal = words.as_ref().or(refusal.as_ref());
                    let outcome = if self.denied.contains(call_id) && refusal.is_none() {
                        Outcome::Denied
                    } else {
                        Outcome::of_end(
                            refusal.map(String::as_str),
                            setup,
                            *exit_code,
                            moved.as_ref(),
                            *left_running,
                            *is_error,
                            *quiet,
                        )
                    };
                    // NOTE: the same proof as the view's decides the fold; the lines of a
                    // job and the needs of `--verbose` are notes under the call.
                    let noted = job.as_ref().is_some_and(|lines| !lines.is_empty())
                        || self.needs.contains_key(call_id);
                    if let Verdict::Joins(kind) = self.proof.verdict(event, noted) {
                        let item = call.fold_item(self.at, outcome, kind, &[], &self.inner);
                        if self.fold.1.is_empty() {
                            self.fold.0 = self.spacing.before(Block::Row);
                        }
                        self.fold.1.push(item);
                        return;
                    }
                    let edit = call.edit(changes.as_ref(), diff.as_deref());
                    let row = call.row(self.at, outcome, edit.as_ref(), &self.inner);
                    self.out.push_str(self.spacing.before(Block::Row));
                    self.out.push_str(&format::lane_rows(&row, format::LANE));
                    if let Some(files) = self.patches.remove(call_id) {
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
                for line in job.into_iter().flatten() {
                    self.note(&line);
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
            Event::ApprovalRequested { call_id, summary, exit: Some(exit), .. } => {
                let record = self.exits.get(call_id).map(|exit| &exit.record);
                let heading = sandbox::exit_heading(record)
                    .unwrap_or_else(|| vec![format::approval_summary(summary).0]);
                let lines = sandbox::exit_summary(exit, record, self.home);
                self.approval(heading, &lines, true);
            }
            // NOTE: as in the view, the line of the answer takes the place of the
            // question (TM-Commands frame 4: `✓ allowed · network (github.com)`).
            Event::ApprovalRequested { call_id, summary, .. } => {
                let tool = self.tools.get(call_id).map(String::as_str);
                let command = self.commands.get(call_id).map(String::as_str);
                let subject = card::approval(summary, tool, command).subject();
                let (heading, asking) = format::approval_heading(summary, tool.zip(command));
                let rest = asking.unwrap_or_default();
                self.asked.insert(*call_id, Asked { subject, heading, rest });
            }
            Event::ExitRequested { call_id, kinds, grants, source, record, .. } => {
                if self.verbose {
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
                let allowed =
                    *judge == JudgeKind::Classifier && *verdict == efr_protocol::Verdict::Allow;
                let reason =
                    sandbox::reviewed(*verdict, *risk, rationale.as_deref(), exit, self.home)
                        .filter(|_| self.verbose && allowed);
                // NOTE: `--verbose` keeps the `!` row of the refusal with its reason.
                let row = words.is_none() || self.verbose;
                let names_line = words.is_none() && sandbox::refusal_names_line(&judged, exit);
                if let Some(words) = words {
                    self.refusals.insert(*call_id, words);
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
                if self.verbose {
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
            Event::SurfaceQuestionRequested { changes, .. } => {
                let changes: Vec<String> = changes
                    .iter()
                    .map(|change| sandbox::surface_change(change, self.home).trim().to_owned())
                    .collect();
                self.note(&format!("{}: {}", sandbox::SURFACE_QUESTION, changes.join(", ")));
            }
            Event::SurfaceQuestionAnswered { keep, origin, .. } => {
                let origin = origin.map(format::origin);
                self.note(&sandbox::surface_answered(*keep, origin));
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
                // NOTE: as the view says it: what the question asked about, and where the
                // answer came from when it did not come from a terminal.
                let subject = self.asked.remove(call_id).and_then(|asked| asked.subject);
                let from =
                    (*origin != Origin::Shell).then(|| format!("from {}", format::origin(*origin)));
                let separator = format!(" {} ", self.options.glyphs().separator);
                let line = [Some(format::decision(*decision).to_owned()), subject, from]
                    .into_iter()
                    .flatten()
                    .collect::<Vec<_>>()
                    .join(&separator);
                let glyphs = self.options.glyphs();
                let (mark, tone) = if format::allows(*decision) {
                    (glyphs.ok, Tone::Success)
                } else {
                    (glyphs.failed, Tone::Failure)
                };
                self.pieces(&vec![
                    (mark.to_owned(), tone),
                    (" ".to_owned(), Tone::Plain),
                    (line, Tone::Dim),
                ]);
            }
            Event::AlwaysRuleSaved { outcome, .. } => self.note(&format::always::saved(outcome)),
            Event::ApprovalExpired { call_id, away, .. } => {
                self.denied.insert(*call_id);
                self.note(if *away { sandbox::AWAY_EXPIRED } else { "the approval expired" });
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
                if self.verbose {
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
            Event::TurnSteered { text, .. } => {
                self.note(&format!("steered: {}", format::one_line(text)));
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
            Event::TurnCompleted { stop, changes, undo, usage, context, .. } => {
                self.flush_calls();
                let glyphs = self.options.glyphs();
                if let Some(stop) = stop {
                    self.pieces(&ending::stop_line(stop, glyphs));
                }
                self.undo_lines(changes.as_ref(), undo.as_ref());
                let took = self.took();
                let verbose = self.verbose;
                let line =
                    ending::done_line(took, usage.as_ref(), context.as_ref(), verbose, glyphs);
                self.outcome(line);
                self.usage(usage.as_ref());
            }
            Event::TurnInterrupted { changes, undo, usage, context, .. } => {
                self.flush_calls();
                self.undo_lines(changes.as_ref(), undo.as_ref());
                let line =
                    ending::interrupted_line(self.took(), context.as_ref(), self.options.glyphs());
                self.outcome(line);
                self.usage(usage.as_ref());
            }
            Event::TurnFailed { error, changes, undo, usage, account_out, .. } => {
                self.flush_calls();
                self.undo_lines(changes.as_ref(), undo.as_ref());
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
                // NOTE: the reason stands under the outcome and the note of the stored
                // copy under both, as in the turn (`follow::view::ending`).
                let note = self.outcome_line(failed, None);
                self.note(&format::one_line(&error.message));
                self.stored_copy_note(note);
                self.usage(usage.as_ref());
            }
            Event::TurnCancelled { .. } => self.note("cancelled when the daemon restarted"),
            Event::PromptWithdrawn { .. } => self.note("withdrawn before it ran"),
            Event::SteeringWithdrawn { steers, .. } => {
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
        // The rows of web steps that wait for a step whose end the page does not hold.
        let rest = self.web.order.rest();
        self.web_rows(rest);
        // NOTE: a question whose answer the page does not hold shows as it asked.
        let mut waiting: Vec<(CallId, Asked)> = self.asked.drain().collect();
        waiting.sort_by_key(|(call_id, _)| *call_id);
        for (_, asked) in waiting {
            self.approval(asked.heading, &asked.rest, false);
        }
        for call_id in std::mem::take(&mut self.order) {
            let Some(call) = self.calls.remove(&call_id) else { continue };
            let (job, moved) = self.jobs.remove(&call_id).unzip();
            let row = match moved.flatten() {
                Some(job) => call.row(self.at, Outcome::Moved(&job), None, &self.inner),
                None => call.header(&self.inner),
            };
            self.out.push_str(self.spacing.before(Block::Row));
            self.out.push_str(&format::lane_rows(&row, format::LANE));
            for line in job.into_iter().flatten() {
                self.note(&line);
            }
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

    /// The lines of a turn's end: for a turn that `efr undo` could take back, what it
    /// changed and what no snapshot covers; for another turn, the count of the files that
    /// it changed, such as `3 files changed  +24 -7`.
    fn undo_lines(&mut self, changes: Option<&FileChanges>, undo: Option<&TurnUndoInfo>) {
        let Some(undo) = undo.filter(|undo| undo.undoable) else {
            // NOTE: the rows of the calls above name the files (TM-Commands 4).
            if let Some(changes) = changes {
                self.pieces(&changes::count_line(changes));
            }
            return;
        };
        self.pieces(&changes::undo_line(changes, undo, self.options));
        let lines: Vec<String> =
            changes::not_covered_line(&undo.not_covered, undo.not_covered_more)
                .into_iter()
                .collect();
        if !lines.is_empty() {
            self.dim_lines(&lines);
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
        let mark = format::paint(self.options.glyphs().prompt, Tone::Accent, self.options);
        let time = self.at.map(|at| short_time(at, self.zone));
        for (at, line) in format::lines(text).lines().enumerate() {
            if at == 0 {
                let _ =
                    write!(self.out, "{mark} {}", format::paint(line, Tone::Bold, self.options));
                if let Some(time) = &time {
                    let _ = write!(self.out, "  {}", format::paint(time, Tone::Dim, self.options));
                }
                self.out.push('\n');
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

    /// Dim rows that keep their indentation and their whole width, unlike a note,
    /// which is cut to the screen: an exit's line and its facts must stay complete.
    fn dim_lines(&mut self, lines: &[String]) {
        self.out.push_str(self.spacing.before(Block::Row));
        for line in lines {
            let _ = writeln!(self.out, "{INDENT}{}", format::paint(line, Tone::Dim, self.options));
        }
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
            self.message(&text);
            self.printed = Some((turn, index, text));
        }
    }

    fn finish(mut self) -> String {
        let mark = self.out.len();
        self.release_switch(None);
        self.flush_calls();
        let run = self.fold_row();
        self.out.insert_str(mark, &run);
        self.flush();
        self.out
    }

    /// The row of the run of folded calls with the separator that it took when its
    /// first call joined, at 2 columns under its prompt, and an empty run in its place;
    /// nothing while it holds no call.
    fn fold_row(&mut self) -> String {
        let (separator, items) = std::mem::take(&mut self.fold);
        if items.is_empty() {
            return String::new();
        }
        let row = fold::row(&items, &self.inner);
        format!("{separator}{}", format::lane_rows(&row, format::LANE))
    }
}

/// A switch of model that waits for the event after it: its turn, the model before, the
/// model after and when it was recorded.
type Switched = (TurnId, SwitchedModel, SwitchedModel, Option<Timestamp>);

/// A question of a call that waits for its answer in the transcript.
struct Asked {
    /// What it asked about, such as `network (github.com)`.
    subject: Option<String>,
    /// Its heading and what asks, as `approval needed:` lines.
    heading: Vec<String>,
    rest: String,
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

#[cfg(test)]
mod tests;
