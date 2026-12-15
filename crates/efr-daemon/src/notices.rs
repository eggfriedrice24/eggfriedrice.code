//! Notices for terminals that do not show their conversation right now.
//!
//! When a turn finishes or fails, an approval waits, a background job ends, a batch of
//! lines of a watch matches, efr forwards a port of a job or says why not
//! (`efr: <title>: job j1 listens on 127.0.0.1:8765 -> http://localhost:8765`, DL15),
//! or a job's notice waits for the next prompt because it could start no turn, and no
//! subscription from the conversation's terminal was handed the event (nor a live
//! lease from it names the conversation), the daemon appends one line to
//! `$XDG_RUNTIME_DIR/efr/notices/<tty>` (`docs/storage.md`). The zsh plugin prints and
//! removes the file at its next prompt. `<tty>` is `$TTY` without `/dev/`, with `/` as
//! `-`, so `/dev/pts/3` is `pts-3`.
//!
//! The end of a turn that job notices started (a wake turn) has no prompt of the user
//! to name, so its line names the jobs, then `; ,last shows it` ([`Wake`], DV29). The
//! line holds no text of the answer: `efr notice` shows the answer (below). The file is
//! 0600 below the runtime root, and a wake turn needs a live conversation, so its
//! terminal is the one that the conversation uses now.
//!
//! The line of a job row (a job's end, a batch of lines of a watch that matched, a
//! notice that waits, a port that efr forwards) and the line of the end of a wake turn
//! are marked for `efr notice` (v0.0.17, ADR 0032): the first piece is the role word
//! `view:<conversation id>:<first>-<last>` with an empty text, where `<first>` and
//! `<last>` are the sequence numbers of the events that the rows show. A job row shows
//! its one event; a wake turn shows its events from its first `job_notice` to its end,
//! so the job rows that started it come before it on lines of their own. The plugin of
//! 0.0.17 runs `efr notice` with the marks, and `efr` writes the rows in the form of a
//! turn. The pieces after the mark are the plain text, which the plugin prints when
//! `efr` fails. A plugin of 0.0.16 paints a piece of an unknown role as its text, which
//! is empty, so it prints only the plain text. The plain text of a job row is the
//! protocol's own words, in the parts of `efr_protocol::JobWords::parts` (`job j3 ended
//! after 4m 12s · npm run build`). The mark is not a part of the text that the line's
//! cut counts.
//!
//! A command that a call left running in the hidden shell gets a line too
//! ([`shell_line`]): when it stays there (`efr: <title>: the hidden shell still runs
//! rsync -a ...`), when it waits for input that efr keeps for the user, with the row that
//! asks and who approved the call, and when efr stopped it at its limit. The line says
//! to answer only after `,shell`, never at the prompt where the notice shows, so a
//! password never becomes a command line or a prompt to the agent. The events of such a
//! command name only its call, so [`LeftCommands`] keeps the line and the approver of
//! each one from its `shell_command_detached` until its `shell_command_ended`. The
//! command and the row went through the screen of the hidden shell; a line keeps
//! neither a control nor a format character of them.
//!
//! Each line is one row, muted, as the plugin prints it. A line whose parts have roles of
//! their own is marked: it is `<role>\t<text>` pieces one after the other, such as
//! `muted\tjob j4 ended after 42s  \terror\texit 101\tmuted\t · cargo test`. The
//! plugin reads the marks with no fork and paints each piece in its role (`muted`,
//! `error`, `warning`); a line with no tab is muted. No text of a line holds a tab: each
//! piece goes through [`one_line`]. The design draws these lines on `TM-Endings` 11-13.
//!
//! The decision waits while a client in the terminal may still show the event: `efr`
//! sends a prompt and then follows its turn, which may already have ended, and it
//! leaves as soon as it has shown the end, often before this task reads the commit.
//! `connections.rs` holds such a notice and hands it back here once nobody was handed
//! its event.
//!
//! After each line, the daemon wakes the terminal's waiting prompt through its FIFO
//! ([`wake_fifo`]), so the plugin prints the rows at once and not at the next Enter.
//! A row that needs the user also gives the body of a desktop notice ([`desktop_what`]):
//! a question, the end of a job notice turn, job notices held at the wake limit and a
//! command left in the hidden shell that waits for input. The body is `<place>: <what>`
//! and holds no text of the event. The plugin is the one gate of the desktop notice
//! (`notify.terminal`, which efrd gives it in `prompt.tsv`). A notice that was held
//! keeps its body and sends it when it is written later, after the client in its
//! terminal ends. Only a notice that is written reads the project registry for its
//! `<place>`; a notice that a client shows reads nothing more.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs::OpenOptions;
use std::io::Write as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use efr_protocol::{
    ApprovedBy, CallId, ConversationId, ErrorCode, Event, EventEnvelope, GuardForm, HeldReason,
    InputWait, JobFacts, JobPart, Scope, Seq, ShellCommandEnd,
};
use efr_stdx::text::{INPUT_WAITS, QUESTION_WAITS, elapsed, notice_body, notice_place, one_line};
use jiff::Timestamp;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::DaemonError;
use crate::connections::{Decision, Desktop, Notice};
use crate::state::State;

pub(crate) mod wake_fifo;

/// The directory under the runtime root.
pub(crate) const NOTICES_DIR: &str = "notices";

/// The longest notice, in characters; a terminal line is not the place for more.
const MAX_CHARS: usize = 200;

const FILE_MODE: u32 = 0o600;

/// The notice file name for `tty`, or `None` for a name that is empty, `.`, `..` or
/// holds anything but letters, digits, `.`, `_` and `-` once `/` became `-`.
pub(crate) fn file_name(tty: &str) -> Option<String> {
    let name = tty.strip_prefix("/dev/").unwrap_or(tty).replace('/', "-");
    let allowed = |c: char| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-');
    (!name.is_empty() && name != "." && name != ".." && name.chars().all(allowed)).then_some(name)
}

/// The next step after a turn failed for want of usable credentials. The provider's
/// message says what is wrong, not what to do, and a terminal that shows only the
/// notice has no other place to learn it.
const LOGIN_HINT: &str = "; run efr login openai";

/// What follows the head of a finished job notice turn: the answer is in `,last`.
const LAST_HINT: &str = "; ,last shows it";

/// The role word of the mark of a line that `efr notice` renders, before the
/// conversation and the range of its events (see the module).
const VIEW: &str = "view:";

/// A turn that job notices started (a wake turn), for its notice: the jobs that it
/// names and where its events start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wake {
    /// The ids of the jobs whose notices started the turn, as the turn's prompt names
    /// them: `j3` or `j3, j4`.
    pub(crate) jobs: String,
    /// The sequence number of the turn's first `job_notice`, the first event that its
    /// rows show.
    pub(crate) first: Seq,
}

/// The [`Wake`] of a job notice turn whose prompt column is `prompt` (such as `job
/// notice: j3, j4`) and whose first `job_notice` is `first` (the turn's `queued_seq`).
pub(crate) fn wake_of(prompt: &str, first: Seq) -> Wake {
    let jobs = prompt.strip_prefix(efr_store::conversations::WAKE_PROMPT).unwrap_or(prompt);
    Wake { jobs: jobs.trim().to_owned(), first }
}

/// What the notice task knows of an event beyond the event itself, for its line.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Known<'a> {
    /// The conversation of the event.
    pub(crate) conversation: Option<ConversationId>,
    /// The sequence number of the event. With the conversation, it marks the line of a
    /// row that `efr notice` renders.
    pub(crate) seq: Option<Seq>,
    /// The terminal that holds the conversation, such as `/dev/pts/4`.
    pub(crate) tty: Option<&'a str>,
    /// The user's home directory: a path below it in a job row reads `~/...`.
    pub(crate) home: Option<&'a Path>,
}

/// The notice for `event` of a conversation titled `title`, if the event deserves one.
/// `wake` is the job notice turn that a `turn_completed` or `turn_failed` ends.
pub(crate) fn line(event: &Event, title: Option<&str>, wake: Option<&Wake>) -> Option<String> {
    line_with(event, title, wake, Known::default())
}

/// [`line`], with what the notice task knows of the event: the place of a question,
/// the home directory of a job row, and the conversation and the sequence number that
/// mark the line of a row that `efr notice` renders (see the module).
pub(crate) fn line_with(
    event: &Event,
    title: Option<&str>,
    wake: Option<&Wake>,
    known: Known<'_>,
) -> Option<String> {
    let text = plain_line(event, title, wake, known)?;
    let Some((conversation, last)) = known.conversation.zip(known.seq) else {
        return Some(text);
    };
    let first = match event {
        Event::TurnCompleted { .. } | Event::TurnFailed { .. } => wake.map(|wake| wake.first),
        Event::JobEnded { .. }
        | Event::JobWatchMatched { .. }
        | Event::JobNoticeHeld { .. }
        | Event::JobPortForwarded { .. } => Some(last),
        _ => None,
    };
    Some(match first {
        Some(first) => marked(conversation, first, last, &text),
        None => text,
    })
}

/// `line` behind the mark of the events `first` to `last` of `conversation`, in the
/// marked form: a line with no role of its own becomes one muted piece.
fn marked(conversation: ConversationId, first: Seq, last: Seq, line: &str) -> String {
    let muted = if line.contains('\t') { "" } else { "muted\t" };
    format!("{VIEW}{conversation}:{first}-{last}\t\t{muted}{line}")
}

/// The line of `event` with no mark: the plain text of its row.
fn plain_line(
    event: &Event,
    title: Option<&str>,
    wake: Option<&Wake>,
    known: Known<'_>,
) -> Option<String> {
    let named = title.filter(|title| !title.trim().is_empty());
    let title = named.unwrap_or("a conversation");
    match event {
        Event::TurnCompleted { .. } => {
            let Some(wake) = wake else {
                return Some(one_line(&format!("efr: turn finished: {title}"), MAX_CHARS));
            };
            let head =
                format!("efr: job notice turn finished ({}): {title}", job_words(&wake.jobs));
            // NOTE: the hint goes on after the cut, so a long title cannot push it out.
            Some(with_extra(&head, LAST_HINT))
        }
        Event::TurnFailed { error, .. } => {
            // NOTE: the hint goes on after the cut, so a long title cannot push it out.
            let hint = if error.code == ErrorCode::Unauthorized { LOGIN_HINT } else { "" };
            let rest = format!(": {title}: {}", error.message);
            let Some(wake) = wake else {
                return Some(with_extra(&format!("efr: turn failed{rest}"), hint));
            };
            // NOTE: nobody saw this turn, so its head is in the error role, as
            // `TM-Endings` draws it; the rest stays muted.
            let head = format!("efr: job notice turn failed ({})", job_words(&wake.jobs));
            let head = one_line(&head, MAX_CHARS);
            let room = MAX_CHARS.saturating_sub(head.chars().count() + hint.chars().count());
            let mut tail = one_line(&rest, room);
            tail.push_str(hint);
            Some(painted(&[("error", &head), ("muted", &tail)]))
        }
        Event::ApprovalRequested { .. } | Event::UserQuestionRequested { .. } => {
            Some(question_line(named, known))
        }
        // NOTE: the range of a job notice turn starts at its first `job_notice`, so the
        // matched lines that started it are a row of their own (LN7-Notices).
        Event::JobEnded { .. } | Event::JobWatchMatched { .. } | Event::JobNoticeHeld { .. } => {
            JobFacts::of(event).map(|facts| job_line(&facts, known.home))
        }
        Event::JobPortForwarded { job_id, listen, port, outcome, by_job, reason } => {
            // NOTE: the title comes first, so a long one is cut and the URL at the end
            // of the line stays whole.
            let forward = crate::jobs::forward::line(
                job_id,
                listen,
                *port,
                *outcome,
                by_job.as_ref(),
                reason.as_deref(),
            );
            let forward = one_line(&forward, MAX_CHARS);
            Some(with_extra(&format!("efr: {title}"), &format!(": {forward}")))
        }
        _ => None,
    }
}

/// The most characters of a command line in a notice, so the rest of the line fits.
const COMMAND_CHARS: usize = 60;

/// The plain text of the row of `facts`, as LN7-Notices draws the row without its
/// mark: `job j3 ended after 4m 12s · npm run build`, muted, with a path below `home` as
/// `~/...`. The exit code of a failed exit is in the error role (`exit 101`). The
/// command is cut first, so the end of the line (`· efr jobs`) stays. The parts and
/// their order are the one list [`efr_protocol::JobWords::parts`].
fn job_line(facts: &JobFacts, home: Option<&Path>) -> String {
    let mut words = facts.words(elapsed, home);
    if let Some(command) = &mut words.command {
        *command = one_line(command.trim(), COMMAND_CHARS);
    }
    // NOTE: the job wrote the matched line; `painted` makes each piece safe after the
    // cut of all pieces, so only its blanks at the ends go here.
    if let Some(line) = &mut words.line {
        *line = line.trim().to_owned();
    }
    let mut pieces: Vec<(&str, String)> = Vec::new();
    let mut add = |role: &'static str, text: &str| match pieces.last_mut() {
        Some((last, line)) if *last == role => line.push_str(text),
        _ if text.is_empty() => {}
        _ => pieces.push((role, text.to_owned())),
    };
    for (part, gap, text) in words.parts(GuardForm::Whole) {
        add("muted", gap.text(" \u{b7} "));
        add(if part == JobPart::Exit { "error" } else { "muted" }, &text);
    }
    let pieces = cut_pieces(pieces, MAX_CHARS);
    let pieces: Vec<(&str, &str)> = pieces.iter().map(|(role, text)| (*role, &**text)).collect();
    painted(&pieces)
}

/// The `pieces` of one line cut to `max` characters in all, as [`one_line`] cuts one
/// text: a longer line keeps `max - 3` characters and ends with `...`.
fn cut_pieces(pieces: Vec<(&str, String)>, max: usize) -> Vec<(&str, String)> {
    let total: usize = pieces.iter().map(|(_, text)| text.chars().count()).sum();
    if total <= max {
        return pieces;
    }
    let mut room = max.saturating_sub(3);
    let mut cut = Vec::new();
    for (role, text) in pieces {
        let kept: String = text.chars().take(room).collect();
        room -= kept.chars().count();
        if !kept.is_empty() {
            cut.push((role, kept));
        }
        if room == 0 {
            break;
        }
    }
    match cut.last_mut() {
        Some((_, text)) => text.push_str("..."),
        None => cut.push(("muted", "...".to_owned())),
    }
    cut
}

/// The line of a question that waits, as `TM-Endings` 13 draws it, in the warning
/// role: `efr: a question waits in "fix steer race" (/dev/pts/4) \u{b7} ,resume 019a7c02`.
/// The terminal is the one that holds the conversation; `,resume` takes the start of
/// the conversation's id, which stays the same, where the number of a list would not.
fn question_line(title: Option<&str>, known: Known<'_>) -> String {
    let mut text = match title {
        Some(title) => format!("efr: a question waits in \"{}\"", one_line(title, TITLE_CHARS)),
        None => "efr: a question waits in a conversation".to_owned(),
    };
    if let Some(tty) = known.tty {
        text.push_str(&format!(" ({})", one_line(tty, COMMAND_CHARS)));
    }
    if let Some(conversation) = known.conversation {
        let id = conversation.to_string();
        let short = id.get(..8).unwrap_or(&id);
        text.push_str(&format!(" \u{b7} ,resume {short}"));
    }
    painted(&[("warning", &text)])
}

/// The most characters of a title in a question's line.
const TITLE_CHARS: usize = 80;

/// A marked line (see the module): `role\ttext` for each piece, each text on one line.
fn painted(pieces: &[(&str, &str)]) -> String {
    let parts: Vec<String> = pieces
        .iter()
        .map(|(role, text)| format!("{role}\t{}", one_line(text, MAX_CHARS)))
        .collect();
    parts.join("\t")
}

/// The most characters of the row that asks for input in a notice.
const PROMPT_CHARS: usize = 40;

/// The longest notice of a command left running that waits for input, in characters.
/// It is longer than [`MAX_CHARS`]: it must keep the row that asks, who approved the
/// call and where to type, and a cut must never take one of them.
const MAX_WAIT_CHARS: usize = 300;

/// The most characters after the command in such a notice: what it waits for, the row
/// that asks ([`PROMPT_CHARS`]), the approver and where to type.
const MAX_WAIT_EXTRA: usize = 170;

/// The most commands left running that the notices keep in mind. A command leaves at
/// its end, which a lagging subscription to the commits can miss, so the table is
/// emptied once it is full.
const MAX_LEFT: usize = 1024;

/// What the notices know of a command that a call left running in a hidden shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Left {
    /// The first characters of its line.
    pub(crate) command: String,
    /// When it started.
    pub(crate) since: Timestamp,
    /// True when it runs in the sandbox.
    pub(crate) contained: bool,
    /// Who approved its call.
    pub(crate) approved_by: Option<ApprovedBy>,
    /// True while its latest wait is for a secret: a hidden wait, or a visible one whose
    /// row looks like a password prompt.
    pub(crate) secret: bool,
}

/// The commands left running in the hidden shells, by call, from the committed events.
#[derive(Debug, Default)]
pub(crate) struct LeftCommands {
    by_call: HashMap<CallId, Left>,
}

impl LeftCommands {
    /// Takes the news of `event` and answers what is known of its command: at its end,
    /// the last that was known, and the command is forgotten.
    pub(crate) fn see(&mut self, event: &Event) -> Option<Left> {
        match event {
            Event::ShellCommandDetached {
                call_id,
                command,
                since,
                contained,
                input,
                looks_secret,
                approved_by,
                ..
            } => {
                if self.by_call.len() >= MAX_LEFT {
                    self.by_call.clear();
                }
                let left = Left {
                    command: command.clone(),
                    since: *since,
                    contained: *contained,
                    approved_by: *approved_by,
                    secret: secret_wait(*input, *looks_secret),
                };
                self.by_call.insert(*call_id, left.clone());
                Some(left)
            }
            Event::ShellCommandInputChanged { call_id, input, looks_secret, .. } => {
                let left = self.by_call.get_mut(call_id)?;
                left.secret = secret_wait(*input, *looks_secret);
                Some(left.clone())
            }
            Event::ShellCommandEnded { call_id, .. } => self.by_call.remove(call_id),
            _ => None,
        }
    }
}

/// True for a wait for a secret: a hidden one, or a visible one that looks like a
/// password prompt.
fn secret_wait(input: InputWait, looks_secret: bool) -> bool {
    input == InputWait::Hidden || (input == InputWait::Visible && looks_secret)
}

/// The notice for `event` of a command left running in a hidden shell, of a
/// conversation titled `title`, if the event deserves one. `left` is what
/// [`LeftCommands::see`] knew of the command, `at` when the event was recorded and
/// `limit` how long such a command may wait for input
/// (`shell.interactive_timeout_minutes`).
///
/// A wait that efr does not keep for the user gets no line: the hidden shell stops it
/// at once, and its end gets one. That is a wait for a secret in the sandbox, or one
/// of a call that neither the user nor the user's own rule approved.
pub(crate) fn shell_line(
    event: &Event,
    title: Option<&str>,
    left: Option<&Left>,
    at: Timestamp,
    limit: Duration,
) -> Option<String> {
    let title = title.filter(|title| !title.trim().is_empty()).unwrap_or("a conversation");
    match event {
        Event::ShellCommandDetached {
            command,
            contained,
            input,
            looks_secret,
            prompt,
            approved_by,
            ..
        } => {
            let command = one_line(command, COMMAND_CHARS);
            if *input == InputWait::None {
                let text = format!("efr: {title}: the hidden shell still runs {command}");
                return Some(with_extra(&text, "; ,shell shows it and stops it"));
            }
            let wait = Wait { input: *input, looks_secret: *looks_secret, prompt };
            wait_line(title, &command, *contained, &wait, *approved_by)
        }
        Event::ShellCommandInputChanged { input, contained, looks_secret, prompt, .. } => {
            if *input == InputWait::None {
                return None;
            }
            let (command, approved_by) = match left {
                Some(left) => (one_line(&left.command, COMMAND_CHARS), left.approved_by),
                None => ("a command".to_owned(), None),
            };
            let wait = Wait { input: *input, looks_secret: *looks_secret, prompt };
            wait_line(title, &command, *contained, &wait, approved_by)
        }
        Event::ShellCommandEnded { how: ShellCommandEnd::Limit, .. } => {
            let Some(left) = left else {
                let text = format!(
                    "efr: {title}: efr stopped a command in the hidden shell: it waited for \
                     input too long"
                );
                return Some(one_line(&text, MAX_CHARS));
            };
            let command = one_line(&left.command, COMMAND_CHARS);
            let waited = Duration::try_from(at.duration_since(left.since)).unwrap_or_default();
            // NOTE: both stops end as `limit`. A wait for a secret that nobody may answer
            // stops at the look that sees it, long before the limit.
            let why = if left.secret && left.contained {
                // NOTE: the word password shows only for a command outside the sandbox
                // (DS50).
                "it asked for a secret in the sandbox, where efr types none".to_owned()
            } else if left.secret && waited < limit {
                "it asked for a password while nobody followed".to_owned()
            } else {
                match waited.as_secs() / 60 {
                    1 => "it waited for input for 1 minute".to_owned(),
                    minutes => format!("it waited for input for {minutes} minutes"),
                }
            };
            let text = format!("efr: {title}: efr stopped {command} in the hidden shell");
            Some(with_extra(&text, &format!(": {why}")))
        }
        _ => None,
    }
}

/// A wait of a command left running, as its event tells it.
struct Wait<'a> {
    input: InputWait,
    looks_secret: bool,
    /// The row that asks.
    prompt: &'a str,
}

/// The notice for a command left running that waits for input, or `None` when efr
/// does not keep the wait for the user.
fn wait_line(
    title: &str,
    command: &str,
    contained: bool,
    wait: &Wait<'_>,
    approved_by: Option<ApprovedBy>,
) -> Option<String> {
    let secret = secret_wait(wait.input, wait.looks_secret);
    let person = matches!(approved_by, Some(ApprovedBy::You | ApprovedBy::YourRule));
    if secret && (contained || !person) {
        return None;
    }
    let mut asked = Vec::new();
    let prompt = one_line(wait.prompt.trim(), PROMPT_CHARS);
    if !prompt.is_empty() {
        asked.push(format!("asked by \"{prompt}\""));
    }
    asked.extend(approved_by.and_then(approver).map(str::to_owned));
    let asked = if asked.is_empty() { String::new() } else { format!(" ({})", asked.join("; ")) };
    let (what, hint) = if secret {
        ("a password", ". Type the password only after ,shell; never at this prompt.")
    } else {
        ("input", ". Answer it only after ,shell; never at this prompt.")
    };
    let text = format!("efr: {title}: the hidden shell still runs {command}");
    let mut line = one_line(&text, MAX_WAIT_CHARS.saturating_sub(MAX_WAIT_EXTRA));
    line.push_str(&format!(" and waits for {what}{asked}{hint}"));
    Some(line)
}

/// Who let a call run, in a few words; `None` for a way that this build does not know.
fn approver(approved_by: ApprovedBy) -> Option<&'static str> {
    match approved_by {
        ApprovedBy::You => Some("you approved it"),
        ApprovedBy::YourRule => Some("your rule allowed it"),
        ApprovedBy::Reviewer => Some("the reviewer allowed it"),
        ApprovedBy::FullMode => Some("full mode let it run"),
        _ => None,
    }
}

/// `job j3`, or `jobs j3, j4` for the ids `jobs` of a job notice turn.
fn job_words(jobs: &str) -> String {
    if jobs.contains(',') { format!("jobs {jobs}") } else { format!("job {jobs}") }
}

/// `text` cut so that `extra` fits after it on one line of [`MAX_CHARS`], then `extra`:
/// a long title cannot push the end of the line out.
fn with_extra(text: &str, extra: &str) -> String {
    let mut line = one_line(text, MAX_CHARS.saturating_sub(extra.chars().count()));
    line.push_str(extra);
    line
}

/// The notice for the `count` prompts of `conversation` that waited when the daemon
/// stopped and were recorded as not run at the next start.
///
/// NOTE: it names the conversation, never the prompts' text. It goes to the terminal
/// name that the conversation recorded last, and after a restart, a reboot above all,
/// that name may belong to another terminal of the user by now, one that may be
/// shared; a prompt can hold a pasted secret. `efr history` shows the prompts to whoever
/// asks for them.
pub(crate) fn not_run(conversation: ConversationId, count: usize) -> String {
    let text = if count == 1 {
        format!(
            "efr restarted; a queued prompt did not run; see it with efr history {conversation} and send it again"
        )
    } else {
        format!(
            "efr restarted; {count} queued prompts did not run; see them with efr history {conversation} and send them again"
        )
    };
    one_line(&text, MAX_CHARS)
}

/// The `<what>` of the desktop notice at the end of a job notice turn.
const WAKE_FINISHED: &str = "job notice turn finished";

/// The `<what>` of the desktop notice when a job notice turn failed.
const WAKE_FAILED: &str = "job notice turn failed";

/// The `<what>` of the desktop notice when job notices wait at the wake limit, before
/// the words of that limit.
const WAKE_HELD: &str = "job notices wait for your next prompt";

/// The `<what>` of the desktop notice that the row of `event` asks for, or `None` for
/// a row that does not need the user now. `wake` is the job notice turn that a
/// `turn_completed` or `turn_failed` ends. A shell event gets one only when its row is
/// a wait for input ([`shell_line`]). Notices held at an hourly limit name the limit
/// in the words of their row (`HeldReason::words`): `job notices wait for your next
/// prompt · the hourly limit of all conversations (12) is reached`.
pub(crate) fn desktop_what(event: &Event, wake: Option<&Wake>) -> Option<Cow<'static, str>> {
    let what = match event {
        Event::ApprovalRequested { .. } | Event::UserQuestionRequested { .. } => QUESTION_WAITS,
        Event::TurnCompleted { .. } => wake.map(|_| WAKE_FINISHED)?,
        Event::TurnFailed { .. } => wake.map(|_| WAKE_FAILED)?,
        Event::JobNoticeHeld {
            reason: reason @ HeldReason::WakeLimit, limit, limit_of, ..
        } => {
            let words = reason.words(*limit, *limit_of, false);
            return Some(Cow::Owned(format!("{WAKE_HELD} \u{b7} {words}")));
        }
        Event::ShellCommandDetached { input, .. }
        | Event::ShellCommandInputChanged { input, .. }
            if *input != InputWait::None =>
        {
            INPUT_WAITS
        }
        _ => return None,
    };
    Some(Cow::Borrowed(what))
}

/// The [`notice_place`] of a conversation of the scope `scope` and the working
/// directory `cwd`. Only a project's name reads the registry.
pub(crate) async fn place_of(state: &State, scope: Option<&Scope>, cwd: Option<&Path>) -> String {
    let project = match scope {
        Some(Scope::Project(id)) => {
            let registry = state.registry.current().await;
            crate::routing::name_of(&registry, id)
        }
        _ => None,
    };
    notice_place(project, cwd)
}

/// Makes `dir`, the notices directory, mode 0700, when it is missing.
fn make_dir(dir: &Path) -> Result<(), DaemonError> {
    efr_stdx::fs::create_private_dir_all(dir)
        .map_err(|source| DaemonError::Io { path: dir.to_path_buf(), source })
}

/// Appends `line` to the notice file of `tty` under `dir` and wakes the terminal's
/// prompt with an empty line: the row needs no desktop notice. Blocks; async code calls
/// it on the blocking pool.
pub(crate) fn append(dir: &Path, tty: &str, line: &str) -> Result<Option<PathBuf>, DaemonError> {
    append_and_wake(dir, tty, line, None)
}

/// [`append`], and then wakes the terminal's prompt with `body`, the body of the
/// desktop notice that the row asks for ([`wake_fifo::send`]). A wake that fails
/// changes nothing: the row shows at the next prompt.
pub(crate) fn append_and_wake(
    dir: &Path,
    tty: &str,
    line: &str,
    body: Option<&str>,
) -> Result<Option<PathBuf>, DaemonError> {
    let Some(name) = file_name(tty) else {
        return Ok(None);
    };
    make_dir(dir)?;
    let path = dir.join(&name);
    let mut file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(FILE_MODE)
        .open(&path)
        .map_err(|source| DaemonError::Io { path: path.clone(), source })?;
    file.write_all(format!("{line}\n").as_bytes())
        .map_err(|source| DaemonError::Io { path: path.clone(), source })?;
    if let Err(error) = wake_fifo::send(&wake_fifo::path(dir, &name), body) {
        tracing::debug!(error = %error, "the prompt of a terminal could not be woken");
    }
    Ok(Some(path))
}

/// Makes the wake FIFO of the terminal `tty` on the blocking pool ([`wake_fifo`]), and
/// does not wait for it: a prompt never waits for a file of its terminal's plugin.
pub(crate) fn ensure_wake(state: &State, tty: &str) {
    let dir = state.dirs.runtime().join(NOTICES_DIR);
    let tty = tty.to_owned();
    drop(tokio::task::spawn_blocking(move || {
        if let Err(error) = wake_fifo::ensure(&dir, &tty) {
            tracing::warn!(error = %error, "the wake FIFO of a terminal could not be made");
        }
    }));
}

/// Writes a notice for every committed event that deserves one, and every held notice
/// that became ready, until `stop`.
pub(crate) async fn follow(state: Arc<State>, stop: CancellationToken) {
    let mut committed = state.writer.subscribe();
    let mut left = LeftCommands::default();
    loop {
        let batch = tokio::select! {
            () = stop.cancelled() => return,
            batch = committed.recv() => Some(batch),
            () = state.connections.readied() => None,
        };
        // NOTE: what became ready before this batch was committed is written first, so
        // notices keep the order of the moments they were decided in.
        write_ready(&state).await;
        match batch {
            None => {}
            Some(Ok(batch)) => {
                for envelope in batch.events() {
                    let known = left.see(&envelope.event);
                    notify(&state, envelope, known.as_ref()).await;
                }
            }
            Some(Err(RecvError::Lagged(missed))) => {
                tracing::warn!(missed, "notices fell behind; some were not written");
            }
            Some(Err(RecvError::Closed)) => return,
        }
    }
}

/// Writes the held notices that became ready.
async fn write_ready(state: &State) {
    for notice in state.connections.take_ready() {
        write(state, notice).await;
    }
}

async fn notify(state: &State, envelope: &EventEnvelope, left: Option<&Left>) {
    let Some(conversation_id) = envelope.conversation_id else {
        return;
    };
    let minutes = state.settings.borrow().shell.interactive_timeout_minutes;
    let limit = Duration::from_secs(minutes.saturating_mul(60));
    let shell = |title| shell_line(&envelope.event, title, left, envelope.at, limit);
    if line(&envelope.event, None, None).is_none() && shell(None).is_none() {
        return;
    }
    let summary =
        state.readers.with(move |conn| efr_store::conversations::get(conn, conversation_id)).await;
    let summary = match summary {
        Ok(Some(summary)) => summary,
        Ok(None) => return,
        Err(error) => {
            tracing::warn!(error = %error, %conversation_id, "a notice could not be prepared");
            return;
        }
    };
    let wake = wake_turn(&state.readers, conversation_id, envelope).await;
    // NOTE: a push needs no terminal: a conversation of the phone has none.
    if let Some(row) = crate::push::row(state, conversation_id, envelope, wake.as_ref()).await {
        state.push.queue().hand_over(row);
    }
    let Some(tty) = summary.tty else {
        return;
    };
    let title = summary.title.as_deref();
    // NOTE: `job_ended` carries the first line of its command (v0.0.17), so the line of
    // a job's end reads no store.
    let known = Known {
        conversation: Some(conversation_id),
        seq: Some(envelope.seq),
        tty: Some(tty.as_str()),
        home: Some(state.sandbox.home().path()),
    };
    let text = line_with(&envelope.event, title, wake.as_ref(), known).or_else(|| shell(title));
    let Some(text) = text else {
        return;
    };
    // NOTE: the desktop notice comes before the decision, so a notice that waits for a
    // client keeps it (`write_ready`).
    let desktop = desktop_what(&envelope.event, wake.as_ref()).map(|what| Desktop {
        what,
        scope: summary.scope,
        cwd: summary.cwd,
    });
    let notice = Notice { tty, conversation: conversation_id, seq: envelope.seq, text, desktop };
    match state.connections.decide(notice, state.clock.now()) {
        Decision::Write(notice) => write(state, notice).await,
        Decision::Shown | Decision::Held => {}
    }
}

/// The [`Wake`] of the turn that `envelope` ends, when it is a `turn_completed` or a
/// `turn_failed` of a job notice turn; `None` for any other event or turn. It reads the
/// turn's row only: the first notice of a wake turn makes the row, so its `queued_seq`
/// is that notice.
pub(crate) async fn wake_turn(
    readers: &efr_store::Readers,
    conversation_id: ConversationId,
    envelope: &EventEnvelope,
) -> Option<Wake> {
    let (Event::TurnCompleted { turn_id, .. } | Event::TurnFailed { turn_id, .. }) =
        &envelope.event
    else {
        return None;
    };
    let turn_id = *turn_id;
    let read = readers
        .with(move |conn| {
            let turn = efr_store::conversations::turn(conn, turn_id)?;
            Ok(turn.filter(|turn| turn.wake).map(|turn| wake_of(&turn.prompt, turn.queued_seq)))
        })
        .await;
    read.unwrap_or_else(|error| {
        tracing::warn!(error = %error, %conversation_id, "the turn of a notice could not be read");
        None
    })
}

/// Appends a decided notice to its terminal's file under the runtime root and wakes the
/// terminal's prompt with the body of its desktop notice.
async fn write(state: &State, notice: Notice) {
    let dir = state.dirs.runtime().join(NOTICES_DIR);
    let Notice { tty, conversation: conversation_id, text, desktop, .. } = notice;
    let body = match desktop {
        Some(Desktop { what, scope, cwd }) => {
            Some(notice_body(&place_of(state, scope.as_ref(), cwd.as_deref()).await, &what))
        }
        None => None,
    };
    let written =
        tokio::task::spawn_blocking(move || append_and_wake(&dir, &tty, &text, body.as_deref()));
    match written.await {
        Ok(Ok(_)) => {}
        Ok(Err(error)) => {
            tracing::warn!(error = %error, %conversation_id, "a notice could not be written");
        }
        Err(_) => tracing::warn!("writing a notice panicked"),
    }
}

#[cfg(test)]
mod tests;
