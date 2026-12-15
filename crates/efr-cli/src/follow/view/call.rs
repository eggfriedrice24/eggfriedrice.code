//! A tool call of the followed turn: one row in the live zone while it runs, and one
//! row written once when it ends (the Calls board of the terminal design).
//!
//! ```text
//! ⠼ $ cargo test -p app  12s   ctx 38%
//!     test turn::tests::steer_during_turn ... ok
//!
//! ✓ $ cargo test -p app  38s
//! ✗ $ make  exit 2 · 1.5s
//!     make: *** No rule to make target 'all'.  Stop.
//! ! $ curl -sI https://example.com  refused · no network in the sandbox
//! · $ cargo update -p rusqlite  did not run
//! → $ cargo test --workspace  moved to job j4 after 42s
//!   job j4 · output $SCRATCH/jobs/j4.out · ends in 60 min
//! ```
//!
//! The first column is a scan line: one glyph for each call (`Glyphs::ok`, `failed`,
//! `refused`, `denied`, `moved`, or the spinner while it runs). While the call runs,
//! its row carries the spinner (`accent`), the name of the call (`$`, `read`, ...) in
//! `muted`, what it does in `text`, cut to the width with `…`, from 1 s on how long it
//! has run after two spaces, the tag `full` in `error` in a full turn and the gauge of
//! the model's context after three spaces each. The last [`TAIL_LINES`] lines of its
//! output with text in them follow, 4 columns in, `muted`. The status row hides
//! meanwhile, so the screen shows one sign of work. A call whose approval waits shows
//! nothing yet: the question is on the screen.
//!
//! When the call ends, one row takes the place of the live rows:
//!
//! - A call that went well: `✓` in `success`, the rest `muted`, the time after two
//!   spaces from 2 s on ([`ROW_TIME`], the spec row "Times"); the full form shows it
//!   from a tenth of a second on. A file tool shows no time; a read of an image names
//!   its pixels there: `✓ read docs/shot.png  image 1920x1080`.
//! - A failed call: a bold `✗` in `error`, the name `muted`, what it ran in `text`, then
//!   `exit 2` or `failed` in `error` and ` · ` and the time, which always shows. The last
//!   lines of its output follow, 4 columns in, in `text`.
//! - A quiet probe that said "no" (`quiet` of its end, the Lanes build): the `✗` and the
//!   whole row `muted`, `exit 1`, the time from 2 s, no output lines. When it cannot fold
//!   (`format::fold`), its long label keeps its command row.
//! - A call that efr refused before it ran: `!` and `refused` in `warning`, ` · ` and why
//!   in `muted`. A sandbox that could not start says so in the same shape.
//! - A call whose approval was denied: `·` and the whole row in `muted`, `did not run`.
//! - A call that the user moved to a job with Ctrl+B: `→` in `accent`, the row `muted`,
//!   `moved to job j4 after 42s`. A call whose command still runs in the hidden shell
//!   has the same mark and says so.
//!
//! A command of several lines shows each line, the next ones under the first. The time
//! follows the last line. On a terminal efr cuts each row of a finished call at the
//! room of the lane (`format::lane_room`, D22), so no row reaches the last column of
//! the window; off a terminal efr cuts nothing (D18), so a copy gives the command as it
//! ran.
//!
//! A file write names its file, muted, and the lines that it added (`success`) and
//! removed (`error`). The first edit of a file in a turn shows its diff under it
//! (`format::patch`): 4 changed lines and `… n more lines` when that saves 2 rows or
//! more, else every line. A later edit of the same file is its row only:
//!
//! ```text
//! ✓ edit src/turn.rs  +5 -1
//!   @@ 88 impl Turn
//!   -     self.state = State::Done;
//!   +     while let Ok(msg) = self.rx.try_recv() {
//!   +         self.pending.push(msg);
//!   +     }
//!   … 4 more lines
//! ✓ edit src/turn.rs  +1 -1
//! ✓ write notes.md new  +12
//! ✓ delete src/cache.rs  -212
//!   deleted; its lines are in efr diff
//! ✓ move src/expr.rs → src/expression.rs  +1 -1
//! ✓ patch 3 files  +9 -2
//!   src/turn.rs  +5 -1
//!     @@ 131 fn steer
//! ```
//!
//! A shell call that changed files names them on its row after its label
//! (`format::changes::call_fact`): `✓ write the imv config  new
//! ~/.config/imv/config +3`, a file outside the project by its `~` path. A connection that the proxy blocked gets a muted row with the host in `warning`.

use std::borrow::Cow;
use std::collections::HashSet;
use std::time::Duration;

use efr_protocol::{
    Attachment, AttachmentKind, Blocked, CallId, ChangeKind, ContextUse, DeleteForm, Event,
    FileChanges, JobId, JudgeKind, ONE_COMMAND_SHORT, RefusalKind, StoppedCall, Verdict,
};
use efr_render::{RenderOptions, text_width};
use jiff::Timestamp;

use super::status::{AnotherTurn, FULL, MIN_WORDS, gauge_room, take};
use crate::follow::since_then;
use crate::format::Painted;
use crate::format::fold::{self, ROW_TIME};
use crate::format::full;
use crate::format::patch::{self, DiffFile, DiffForm, Op};
use crate::format::{self, CallText, Tone};

/// The lines of output that a running call shows and a failed one keeps.
pub(crate) const TAIL_LINES: usize = 3;

/// The time from which a running call says how long it has run: its time counts whole
/// seconds.
const SHOW_TIME: Duration = Duration::from_secs(1);

/// What starts a line of a call's output: 2 columns further in than the row of the
/// call, at column [`format::DETAIL`] of a lane.
pub(crate) const TAIL_INDENT: &str = "  ";

/// What starts the rows under a call: the files it changed, its notes, its diff, at
/// column [`format::DETAIL`] of a lane.
const INDENT: &str = "  ";

// NOTE: the rows of a call are written in the options of the lane, so their columns
// count from the mark of the call.
const _: () = assert!(TAIL_INDENT.len() == format::DETAIL - format::LANE);
const _: () = assert!(INDENT.len() == format::DETAIL - format::LANE);

/// The lines after the first that a running call shows. With more, the last of these
/// rows says how many lines follow.
const LIVE_LINES: usize = 3;

/// The rows of the command under the running row of a long shell command, at most
/// (section 6 of the r016 plan).
const COMMAND_ROWS: usize = 4;

/// The spaces before the first row of the command under a running row, in the lane:
/// column 6 of the screen.
const COMMAND_INDENT: &str = "    ";

/// The spaces before each next row of the command: column 8 of the screen.
const COMMAND_HANG: &str = "      ";

/// The spaces between what a call does and its time, as between the fields of a row of
/// efr's own that are not the same piece.
const GAP: &str = "  ";

/// The spaces before the gauge and the tag `full` of a running call, as between the
/// fields of the status row.
const FIELD_GAP: &str = "   ";

/// The words of a call that efr ran and that gave a result without its exit code.
const FAILED: &str = "failed";

/// The words of a call that efr refused before it ran.
const REFUSED: &str = "refused";

/// The words of a call that an interrupt stopped (D27 of plan r017 slice 2).
const INTERRUPTED: &str = "interrupted";

/// The fewest columns of a reason that the row of a refused call shows after `refused
/// · `: with less room the row ends at `refused`.
const MIN_REASON: usize = 8;

/// The fewest columns that the label of a refused call keeps before its reason gives
/// way, a command with its `$ `: the first part of a one-command reason shows while the
/// label keeps them, else its short words (D38 of plan r017 slice 2); the command of a
/// refused delete is cut in its middle down to them before its words drop the
/// parenthesis (LN8-Refusals 2).
const LABEL_FLOOR: usize = 16;

/// The fewest columns that the command of a refused delete keeps, with its `$ `, once
/// its words have no parenthesis: below them it keeps only its program, `$ sudo…`, then
/// `$ …` (LN8-Refusals 2).
const COMMAND_FLOOR: usize = 10;

/// The reason of a call that efr refused or whose sandbox could not start, on one line;
/// `None` for another outcome and for an empty reason.
fn refusal_reason(outcome: Outcome<'_>) -> Option<String> {
    let why = match outcome {
        Outcome::Refused(refusal) => format::one_line(refusal.text),
        Outcome::NotStarted(reason) => format!(
            "the sandbox could not start: {}; efr checks it again",
            format::one_line(reason)
        ),
        _ => return None,
    };
    (!why.trim().is_empty()).then_some(why)
}

/// What follows the label of a refused call: `refused`, then ` · why` for a reason.
fn refused_suffix(why: Option<&str>, options: &RenderOptions) -> Vec<Painted> {
    let mut suffix = vec![(GAP.to_owned(), Tone::Plain), (REFUSED.to_owned(), Tone::Attention)];
    if let Some(why) = why {
        suffix.push((" ".to_owned(), Tone::Plain));
        suffix.push((format!("{} {why}", options.glyphs().separator), Tone::Dim));
    }
    suffix
}

/// The short words of `refusal` (`tool_call_completed.refusal`) for the row of its call
/// (plan T6 of r016): its first reason, and of a need that efr cannot serve its member
/// and its words, such as `write ~/.local/share/applications/imv.desktop` for
/// `needs.write ~/.local/share/applications/imv.desktop: efr cannot open this path in
/// the sandbox (...)`. Any other reason stays as it is, such as `session bus`, `efr's
/// config (floor)` or `needs.reason is missing`. A pipe, the full form and `efr history
/// -v` keep the whole text.
pub(crate) fn short_reason(refusal: &str) -> &str {
    let first = refusal.split("; ").next().unwrap_or(refusal);
    first
        .strip_prefix("needs.")
        .and_then(|need| need.split_once(": "))
        .map_or(first, |(words, _)| words)
}

/// The words of a call whose approval was denied or expired.
const DID_NOT_RUN: &str = "did not run";

/// The row under a file that a patch deleted: its diff would only be its old lines.
pub(crate) const DELETED: &str = "deleted; its lines are in efr diff";

/// The words of a file tool's call that the row names a file with, and that shows the
/// counts of its lines in place of a time.
const FILE_WORDS: &[&str] = &["read", "write", "edit", "delete", "move", "patch", "apply_patch"];

/// How a call ended, for its row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outcome<'a> {
    /// It ran and went well.
    Ran,
    /// Its command exited with this code.
    Exited(i32),
    /// It is a quiet probe that said "no" with this exit code (`quiet` of its end): a
    /// check, not an error.
    Quiet(i32),
    /// The tool failed without an exit code.
    Failed,
    /// efr refused it before it ran, for this reason.
    Refused(Refusal<'a>),
    /// Its sandbox could not start, for this reason.
    NotStarted(&'a str),
    /// It answered the model while its command still runs in the hidden shell
    /// (`left_running`), such as after its timeout.
    LeftRunning,
    /// The user moved it to this background job with Ctrl+B: its command runs on there.
    Moved(&'a JobId),
    /// Its approval was denied or expired, so it never ran.
    Denied,
    /// An interrupt stopped its command (`interrupted` of its end, D27 of plan r017
    /// slice 2).
    Interrupted,
}

/// Why efr refused a call: the whole text of its `refusal`, and the parts of that text
/// when efrd gives them (`refusal_kind`, v0.0.17), from which its row fits the words to
/// its room (D5 and D23 of plan r017 slice 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Refusal<'a> {
    /// The whole text for a person.
    pub(crate) text: &'a str,
    /// Its parts; `None` for a refusal of another kind, from an older efrd, and for the
    /// words of the reviewer or of the floor that take the place of efrd's text.
    pub(crate) kind: Option<&'a RefusalKind>,
}

#[cfg(test)]
impl<'a> Refusal<'a> {
    /// A refusal with `text` and no parts.
    pub(crate) fn of(text: &'a str) -> Refusal<'a> {
        Refusal { text, kind: None }
    }
}

/// Gives `end`, the held `tool_call_completed` of the call that an interrupt stopped,
/// what the call changed from `facts` (`stopped_call` of `turn_interrupted`), when the
/// facts are of that call: its row then says `interrupted · deleted 212 files`
/// (LN8-Refusals 3). The one rule of the live view and of `efr history`.
pub(crate) fn stopped_changes(end: &mut Event, facts: Option<&StoppedCall>) {
    if let Event::ToolCallCompleted { call_id, changes, .. } = end
        && let Some(stopped) = facts.filter(|stopped| stopped.call_id == *call_id)
    {
        changes.clone_from(&stopped.changes);
    }
}

/// The members of a call's `tool_call_completed` that say how its command ended, which
/// the caller copies from its own match of the event ([`Outcome::of_end`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct EndFlags {
    /// `exit_code`.
    pub(crate) exit_code: Option<i32>,
    /// `left_running`.
    pub(crate) left_running: bool,
    /// `is_error`.
    pub(crate) is_error: bool,
    /// `quiet`.
    pub(crate) quiet: bool,
    /// `interrupted`.
    pub(crate) interrupted: bool,
}

impl<'a> Outcome<'a> {
    /// How a call that ran ended, from the members of its `tool_call_completed`
    /// (`end`): a refusal first, then a sandbox that could not start (`setup`), a stop
    /// by an interrupt, a command left running, a move to a job, an exit code that is
    /// not 0 (of a quiet probe when efrd says `quiet`, D8) and a failure without one.
    pub(crate) fn of_end(
        refusal: Option<Refusal<'a>>,
        setup: Option<&'a str>,
        moved: Option<&'a JobId>,
        end: EndFlags,
    ) -> Outcome<'a> {
        let EndFlags { exit_code, left_running, is_error, quiet, interrupted } = end;
        match (refusal, setup, exit_code, moved) {
            (Some(reason), ..) => Outcome::Refused(reason),
            (None, Some(reason), ..) => Outcome::NotStarted(reason),
            (None, None, ..) if interrupted => Outcome::Interrupted,
            (None, None, ..) if left_running => Outcome::LeftRunning,
            (None, None, _, Some(job)) => Outcome::Moved(job),
            (None, None, Some(code), None) if code != 0 && quiet => Outcome::Quiet(code),
            (None, None, Some(code), None) if code != 0 => Outcome::Exited(code),
            (None, None, None, None) if is_error => Outcome::Failed,
            _ => Outcome::Ran,
        }
    }

    /// True when the command of the call ran, whatever its end: it can have changed
    /// files, and a long label keeps its command row under it.
    pub(crate) fn ran(self) -> bool {
        matches!(
            self,
            Outcome::Ran
                | Outcome::Exited(_)
                | Outcome::Quiet(_)
                | Outcome::Failed
                | Outcome::LeftRunning
                | Outcome::Interrupted
        )
    }

    /// True when what the call changed stands right after its label: for each call that
    /// ran but a stopped one, whose fact ends its row after its time.
    fn fact_first(self) -> bool {
        self.ran() && self != Outcome::Interrupted
    }

    /// True when the call failed, so its last output lines stay on the screen.
    pub(crate) fn failed(self) -> bool {
        matches!(self, Outcome::Exited(_) | Outcome::Failed)
    }

    /// True when the last output lines stay on the screen under the call: it failed, or
    /// its command still runs, and its last line may be the prompt that it waits at.
    pub(crate) fn keeps_tail(self) -> bool {
        self.failed() || self == Outcome::LeftRunning
    }

    /// The mark of the scan column and its tone.
    fn mark(self, options: &RenderOptions) -> Painted {
        let glyphs = options.glyphs();
        match self {
            Outcome::Ran => (glyphs.ok.to_owned(), Tone::Success),
            Outcome::Exited(_) | Outcome::Failed => {
                (glyphs.failed.to_owned(), format::Piece::Failed.tone())
            }
            // NOTE: a quiet probe keeps the mark of a "no", dim: it is no error.
            Outcome::Quiet(_) => (glyphs.failed.to_owned(), format::Piece::Probe.tone()),
            Outcome::Refused(_) | Outcome::NotStarted(_) => {
                (glyphs.refused.to_owned(), Tone::Attention)
            }
            Outcome::Denied => (glyphs.denied.to_owned(), Tone::Dim),
            // NOTE: no check mark: the command did not end. It runs on elsewhere, as a
            // job or in the hidden shell, whose end comes later as a line of its own.
            Outcome::Moved(_) | Outcome::LeftRunning => (glyphs.moved.to_owned(), Tone::Accent),
            Outcome::Interrupted => (glyphs.interrupted.to_owned(), Tone::Attention),
        }
    }

    /// The tone of the purpose of the call: in the text role, italic, for a real error,
    /// else muted and italic.
    fn purpose_tone(self) -> Tone {
        if self.failed() { format::Piece::FailedPurpose } else { format::Piece::Purpose }.tone()
    }

    /// The tone of what the call does: `text` where the row asks to be read (a failure,
    /// a call that did not start), `muted` where it only says what happened. A refused
    /// call is muted: its `refused` label and its mark carry the row (LN7-Calls frame 5).
    fn text_tone(self) -> Tone {
        match self {
            Outcome::Exited(_) | Outcome::Failed | Outcome::NotStarted(_) => {
                format::Piece::FailedLabel.tone()
            }
            _ => Tone::Dim,
        }
    }
}

/// What a file write changed, for the row of its call: `✓ edit src/turn.rs  +5 -1`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edit {
    /// The word of the row: `write`, `edit`, `delete`, `move` or `patch`.
    pub(crate) word: &'static str,
    /// The file, safe to print, or for a patch of several files how many: `3 files`.
    pub(crate) path: String,
    /// Where a moved file went.
    pub(crate) to: Option<String>,
    /// The file is new.
    pub(crate) new: bool,
    /// The lines added and removed, when they are known.
    pub(crate) counts: Option<(u32, u32)>,
}

impl Edit {
    /// True when the call deleted its one file: the row under it says so in place of a
    /// diff.
    pub(crate) fn deleted(&self) -> bool {
        self.word == "delete"
    }
}

/// A tool call of the followed turn, from its start to its end.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) call_id: CallId,
    text: CallText,
    /// The daemon's time when it began to run: its start, or the answer to its
    /// approval.
    since: Option<Timestamp>,
    /// The time of the first frame that showed it running.
    shown: Option<Timestamp>,
    /// Its approval waits for an answer, so it does not run yet.
    pub(crate) awaiting: bool,
    /// Its first rows wait for stderr when stdout is not a terminal. The row of a call
    /// says how it ended, so it is written once at its end and nothing waits: the view
    /// leaves this false (`due_header`).
    pub(crate) header_due: bool,
    /// It starts a background job (`background: true`): its row says so after its time.
    background: bool,
    /// The size of the image that it read, such as `image 1920x1080`, which its row
    /// names after two spaces (TM-Attach 5).
    image: Option<String>,
    /// What a shell call changed, which its row names after its label (`changed`).
    fact: Option<FileChanges>,
    /// The `sandbox:` row of a call that had a view of the host ([`Call::traced`]).
    trace: Option<String>,
    /// The rows of the command under the label of a long shell command while it runs,
    /// and the columns that they were wrapped in ([`Call::fit`]): a frame wraps the
    /// command again only when the width changed.
    command: Option<(usize, Vec<String>)>,
}

impl Call {
    /// Call `call_id`, which does `text`, started at `since` on the daemon's clock.
    pub(crate) fn new(call_id: CallId, text: CallText, since: Option<Timestamp>) -> Call {
        Call {
            call_id,
            text,
            since,
            shown: None,
            awaiting: false,
            header_due: false,
            background: false,
            image: None,
            fact: None,
            trace: None,
            command: None,
        }
    }

    /// Wraps the command of a long shell command for the rows under its running row,
    /// in a lane of `options`: `$ ` and the command at its spaces (`format::wrap_words`)
    /// at column 4, the next rows at column 6, [`COMMAND_ROWS`] rows at most; the last
    /// ends with ` …` when more is left (frame `live-command`). Only the first rows are
    /// wrapped, and only when the width changed, so a command of 100 KB costs little on
    /// each frame. A call whose label is the command itself has no such rows.
    pub(crate) fn fit(&mut self, options: &RenderOptions) {
        let room = usize::from(options.width()).saturating_sub(COMMAND_INDENT.len());
        if self.command.as_ref().is_some_and(|(columns, _)| *columns == room) {
            return;
        }
        let glyphs = options.glyphs();
        let method = options.width_method();
        let long = self.text.label(glyphs, method).is_some_and(|label| label.long());
        if !long {
            return;
        }
        // NOTE: each line of a command of several lines starts a row of its own at the
        // column of the next rows.
        let hang = COMMAND_HANG.len() - COMMAND_INDENT.len();
        let mut rows = Vec::new();
        let mut rest = false;
        for (at, line) in self.text.lines.iter().enumerate() {
            let left = COMMAND_ROWS - rows.len();
            if left == 0 {
                rest = true;
                break;
            }
            let wrapped = if at == 0 {
                format::wrap_words(&format!("$ {line}"), room, hang, left, method)
            } else {
                format::wrap_words(line, room.saturating_sub(hang), 0, left, method)
            };
            rows.extend(wrapped.rows);
            if wrapped.rest {
                rest = true;
                break;
            }
        }
        let row_room = if rows.len() == 1 { room } else { room.saturating_sub(hang) };
        if rest && let Some(last) = rows.last_mut() {
            let ended = format!("{last} {}", glyphs.more);
            *last = if text_width(&ended, method) <= row_room {
                ended
            } else {
                format::cut_words(last, row_room, glyphs.more, method)
            };
        }
        self.command = Some((room, rows));
    }

    /// The call ended with `changes`: a shell call names them on its row, such as `new
    /// ~/.config/imv/config +6` (`format::changes::call_fact`). A file tool's row counts its own
    /// lines ([`Call::edit`]).
    pub(crate) fn changed(&mut self, changes: Option<&FileChanges>) {
        self.fact = changes
            .filter(|changes| self.shell() && (!changes.files.is_empty() || changes.more > 0))
            .cloned();
    }

    /// The call ran in the sandbox with a view of the host: `trace` is its `sandbox:` row
    /// (`format::sandbox::call_trace`), which the full form writes under its command.
    pub(crate) fn traced(&mut self, trace: Option<String>) {
        self.trace = trace;
    }

    /// The call ended with `attachments`: the first image of them is what it read.
    pub(crate) fn read(&mut self, attachments: &[Attachment]) {
        self.image = attachments.iter().find_map(|attachment| match attachment.kind {
            AttachmentKind::Image { width, height } => Some(format!("image {width}x{height}")),
            _ => None,
        });
    }

    /// The same call, which starts a background job.
    pub(crate) fn in_background(mut self) -> Call {
        self.background = true;
        self
    }

    /// True when the call starts a background job (`background: true`).
    pub(crate) fn background(&self) -> bool {
        self.background
    }

    /// How long the call has shown as running at `now`: from the first frame that
    /// showed it, as its line counts.
    pub(crate) fn ran_for(&self, now: Timestamp) -> Duration {
        self.shown.map_or(Duration::ZERO, |shown| since_then(shown, now))
    }

    /// The one rule for the start of the call's time, for the view and `efr history`
    /// (M7 of plan r017 slice 2): `event`, which came at `at`, lets the call run when it
    /// is the reviewer's allow of an exit of the call, an always rule that covered the
    /// call, or an allow of its approval. Its time then counts from `at`. True when
    /// `event` is one of them.
    pub(crate) fn started_by(&mut self, event: &Event, at: Option<Timestamp>) -> bool {
        let runs = match event {
            Event::ExitJudged {
                call_id,
                judge: JudgeKind::Classifier | JudgeKind::Always,
                verdict: Verdict::Allow,
                ..
            } => *call_id == self.call_id,
            Event::ApprovalResolved { call_id, decision, .. } => {
                *call_id == self.call_id && format::allows(*decision)
            }
            _ => false,
        };
        if runs {
            self.approved(at);
        }
        runs
    }

    /// Its approval was answered at `at`: the call runs from then.
    pub(crate) fn approved(&mut self, at: Option<Timestamp>) {
        self.awaiting = false;
        if at.is_some() {
            self.since = at;
        }
        self.shown = None;
    }

    /// The frame at `now` shows the call: its time counts from the first such frame.
    pub(crate) fn show(&mut self, now: Timestamp) {
        self.shown.get_or_insert(now);
    }

    /// The first line of what the call does: the path of a file tool's call.
    pub(crate) fn subject(&self) -> Option<&str> {
        self.text.lines.first().map(String::as_str)
    }

    /// The call by its short name, for the `?` row of a question about it: the program
    /// of a command and its next plain word (`git push`, `format::card::short_name`),
    /// else its name and what it does (`read README`).
    pub(crate) fn short_name(&self) -> Option<String> {
        if let Some(command) = &self.text.command {
            return format::card::short_name(command);
        }
        Some(self.name_and_what())
    }

    /// The name of the call and the first line of what it does, such as `read README`.
    fn name_and_what(&self) -> String {
        let (name, lines) = self.named();
        let what = lines.first().map_or("", String::as_str);
        format!("{name} {what}").trim_end().to_owned()
    }

    /// What a question about the call asks for by the call's own needs, when its card
    /// names nothing: the hosts of `needs.hosts` as `network (github.com)`.
    pub(crate) fn need_subject(&self) -> Option<String> {
        let hosts = &self.text.hosts;
        (!hosts.is_empty()).then(|| format!("network ({})", hosts.join(", ")))
    }

    /// The call as an item of a fold (`format::fold`): a call of `kind` that ended at
    /// `end` on the daemon's clock as `outcome` says. A read is `read` and its path, a
    /// check its label (`$ cmd`, the purpose in italic, the programs).
    pub(crate) fn fold_item(
        &self,
        end: Option<Timestamp>,
        outcome: Outcome<'_>,
        kind: fold::Kind,
        options: &RenderOptions,
    ) -> fold::Item {
        let label =
            self.label_pieces(self.text.label(options.glyphs(), options.width_method()).as_ref());
        let code = match outcome {
            Outcome::Quiet(code) => Some(code),
            _ => None,
        };
        fold::Item { kind, label, code, took: self.took(end), image: self.image.clone() }
    }

    /// The call in the full form (`format::full`), when it ended at `end` on the
    /// daemon's clock as `outcome` says, with `lines`, the last lines of its output and
    /// the count of the lines before them, and what it wrote (`edit`) for a file write
    /// that went well. The head is the row of the call with nothing cut: a shell call
    /// names its whole purpose, else its command or its programs, and the time shows
    /// from 100 ms. A shell call whose head is not its command has the command under
    /// it, and a shell call that ran keeps its last lines. A call that ran with a view
    /// of the host keeps its `sandbox:` row ([`Call::traced`]). A call that moved to a
    /// job keeps its row (D35).
    pub(crate) fn full(
        &self,
        end: Option<Timestamp>,
        outcome: Outcome<'_>,
        edit: Option<&Edit>,
        lines: &LastLines,
        options: &RenderOptions,
    ) -> full::Full {
        let glyphs = options.glyphs();
        let method = options.width_method();
        let mark = outcome.mark(options);
        let hang = text_width(&mark.0, method) + 1;
        let suffix = self.suffix(end, outcome, full::FULL_TIME, options);
        let tone = outcome.text_tone();
        let mut head = vec![vec![mark, (" ".to_owned(), Tone::Plain)]];
        let mut command = None;
        let label = self.text.full_label(glyphs, method);
        match (edit.filter(|_| outcome == Outcome::Ran), label) {
            (Some(edit), _) => {
                head[0].push((edit.word.to_owned(), Tone::Dim));
                head[0].push((" ".to_owned(), Tone::Plain));
                head[0].extend(edit_pieces(edit, options));
            }
            // NOTE: the row of a call that moved to a job is the same in both forms.
            (None, Some(_)) if matches!(outcome, Outcome::Moved(_)) => {
                let command = self.moved_command(&head[0][0], &suffix, options);
                head[0].push(("$".to_owned(), Tone::Dim));
                head[0].push((" ".to_owned(), Tone::Plain));
                head[0].push((command, tone));
            }
            (None, Some(label)) => {
                match &label {
                    format::Label::Command(text) => {
                        head[0].push(("$".to_owned(), Tone::Dim));
                        head[0].push((" ".to_owned(), Tone::Plain));
                        head[0].push((text.clone(), tone));
                    }
                    format::Label::Purpose(text) => {
                        let italic = outcome.purpose_tone();
                        head[0].push((text.clone(), italic));
                    }
                    format::Label::Programs(text) | format::Label::Start(text) => {
                        head[0].push((text.clone(), tone));
                    }
                }
                if let Some(fact) = self.fact.as_ref().filter(|_| outcome.fact_first()) {
                    head[0].push((GAP.to_owned(), Tone::Plain));
                    head[0].extend(format::changes::call_fact(fact, options));
                }
                if label.long()
                    && let Some(whole) = &self.text.command
                {
                    let parts = self.text.command_parts();
                    command = Some(full::Command { parts, whole: whole.clone() });
                }
            }
            (None, None) => {
                let (name, rows) = self.named();
                head[0].push((name.clone().into_owned(), Tone::Dim));
                match &*rows {
                    [] => {}
                    [from, to] if name == "move" => head[0].extend([
                        (" ".to_owned(), Tone::Plain),
                        (from.clone(), tone),
                        (format!(" {} ", glyphs.arrow), Tone::Dim),
                        (to.clone(), tone),
                    ]),
                    [first, rest @ ..] => {
                        head[0].push((" ".to_owned(), Tone::Plain));
                        head[0].push((first.clone(), tone));
                        // NOTE: the next lines of what the call does stand under its text.
                        let column = name.chars().count() + 1;
                        head.extend(rest.iter().map(|row| {
                            vec![(" ".repeat(column), Tone::Plain), (row.clone(), tone)]
                        }));
                    }
                }
            }
        }
        if let Some(last) = head.last_mut() {
            last.extend(suffix);
        }
        let ran = self.shell() && outcome.ran();
        let LastLines { lines, earlier } = if ran { lines.clone() } else { LastLines::default() };
        let sandbox = self.trace.clone().filter(|_| outcome.ran());
        full::Full { call_id: self.call_id, head, hang, command, sandbox, lines, earlier }
    }

    /// The label `label` of the call as pieces, as its folded row shows it: `$ cmd`, the
    /// purpose in italic, the programs; with no label, its name and what it does.
    fn label_pieces(&self, label: Option<&format::Label>) -> Vec<(String, Tone)> {
        let work = format::Piece::Work.tone();
        match label {
            Some(label @ format::Label::Purpose(_)) => {
                vec![(label.text(), format::Piece::Purpose.tone())]
            }
            Some(label) => vec![(label.text(), work)],
            None => vec![(self.name_and_what(), work)],
        }
    }

    /// True for a call of the shell tool: only its text has the facts of a command.
    pub(crate) fn shell(&self) -> bool {
        self.text.facts.is_some()
    }

    /// True for a call of a file tool: its row shows no time.
    fn file_tool(&self) -> bool {
        FILE_WORDS.contains(&self.text.name.as_str())
    }

    /// How long the call ran until `end` on the daemon's clock, when both times are
    /// known.
    fn took(&self, end: Option<Timestamp>) -> Option<Duration> {
        self.since.zip(end).map(|(since, end)| since_then(since, end))
    }

    /// The name of the call and what it does, as its rows show them: a patch of one
    /// file names it with the word of what it does (`edit`, `write`, `delete`, `move`),
    /// a patch of several files counts them. Any other call borrows its name and its
    /// lines: the running row asks for them on each frame, and the lines of a shell call
    /// are its whole command.
    fn named(&self) -> (Cow<'_, str>, Cow<'_, [String]>) {
        if self.text.name == patch::TOOL {
            let files = &self.text.files;
            if let [file] = files.as_slice() {
                let path = format::one_line(&file.path);
                let (word, lines) = match &file.op {
                    Op::Update => ("edit", vec![path]),
                    Op::Add => ("write", vec![path]),
                    Op::Delete => ("delete", vec![path]),
                    Op::Move(to) => ("move", vec![path, format::one_line(to)]),
                };
                return (Cow::Borrowed(word), Cow::Owned(lines));
            }
            if !files.is_empty() {
                return (Cow::Borrowed("patch"), Cow::Owned(vec![format::files(files.len())]));
            }
        }
        (Cow::Borrowed(self.text.name.as_str()), Cow::Borrowed(self.text.lines.as_slice()))
    }

    /// What the call wrote, for its row: its word, its file, whether the file is new and
    /// the lines it added and removed, from `changes` (what the daemon's snapshots saw),
    /// else from `diff`. `None` for a call that is no file write.
    pub(crate) fn edit(&self, changes: Option<&FileChanges>, diff: Option<&str>) -> Option<Edit> {
        let (word, lines) = self.named();
        let word: &'static str = match &*word {
            "write" => "write",
            "edit" => "edit",
            "delete" => "delete",
            "move" => "move",
            "patch" => "patch",
            _ => return None,
        };
        let changes = changes.filter(|changes| !changes.files.is_empty());
        let counts = match (changes, diff) {
            (Some(changes), _) => Some((changes.added, changes.removed)),
            (None, Some(diff)) => Some(patch::count(diff)),
            (None, None) if word == "patch" => {
                Some(self.text.files.iter().fold((0_u32, 0_u32), |(added, removed), file| {
                    (added.saturating_add(file.added), removed.saturating_add(file.removed))
                }))
            }
            (None, None) => None,
        };
        let new = word == "write"
            && (changes.is_some_and(|changes| {
                changes.files.iter().all(|file| file.kind == ChangeKind::Added)
            }) || diff.is_some_and(|diff| {
                patch::file_diffs(diff)
                    .first()
                    .is_some_and(|file| matches!(file.file, DiffFile::Add(_)))
            }));
        let to = lines.get(1).filter(|_| word == "move").cloned();
        let path = lines.first().cloned().unwrap_or_default();
        Some(Edit { word, path, to, new, counts })
    }

    /// The rows of the running call at `now`, with `spinner`, the tag `full` when `full`,
    /// the gauge of `context`, the note of another terminal when `another_turn`
    /// ([`AnotherTurn`], as the status row has it) and their newlines, each cut to the
    /// width with `…` at the cut. A long shell command shows by its label, with the rows
    /// of its command under it ([`Call::fit`]); a short one by `$ cmd` alone; a file
    /// write by its row alone (D31); a call of another tool by its name and its lines.
    pub(crate) fn running(
        &self,
        spinner: char,
        now: Timestamp,
        full: bool,
        context: Option<&ContextUse>,
        another_turn: bool,
        options: &RenderOptions,
    ) -> String {
        let elapsed = self.ran_for(now);
        let time = (elapsed >= SHOW_TIME).then(|| format::elapsed(elapsed));
        let method = options.width_method();
        let width = usize::from(options.width());
        let (name, lines) = self.named();
        // The spinner and a space, the name and a space, the time after two spaces, and
        // `full` and the gauge after three each.
        let glyphs = options.glyphs();
        // NOTE: a long shell command shows by its label, as its row does when it ends,
        // with its command under it (frame `live-command`); any other call by its name
        // and what it does.
        let label = self.text.label(glyphs, method).filter(format::Label::long);
        let head = match &label {
            Some(label) => self.label_pieces(Some(label)),
            None => {
                let mut head = vec![(name.clone().into_owned(), Tone::Dim)];
                if let Some(first) = lines.first() {
                    head.push((format!(" {first}"), Tone::Text));
                }
                head
            }
        };
        let mut reserve = 2;
        if let Some(time) = &time {
            reserve += GAP.len() + text_width(time, method);
        }
        if full {
            reserve += FIELD_GAP.len() + FULL.len();
        }
        let mut room = width.saturating_sub(reserve);
        // NOTE: the note keeps the head [`MIN_WORDS`] columns, as the gauge does, and
        // its long form keeps the head whole.
        let gap = FIELD_GAP.len();
        let mut another = AnotherTurn::reserve(
            another_turn,
            gap,
            &mut |columns| take(&mut room, MIN_WORDS, columns),
            method,
        );
        // NOTE: `gauge_room` counts two spaces before the gauge; the row has three.
        let spare = room.saturating_sub(1);
        let mut left = spare;
        let gauge = gauge_room(context, &mut left, options);
        if gauge.is_some() {
            room = left;
        }
        let whole = format::pieces_width(&head, method);
        another.grow(&mut |columns| take(&mut room, whole, columns), method);
        let mut out = format::paint(&spinner.to_string(), Tone::Accent, options);
        out.push(' ');
        for (text, tone) in format::cut_pieces(&head, room, glyphs.more, method) {
            out.push_str(&format::paint(&text, tone, options));
        }
        if let Some(time) = time {
            out.push_str(GAP);
            out.push_str(&format::paint(&time, Tone::Dim, options));
        }
        if full {
            out.push_str(FIELD_GAP);
            out.push_str(&format::paint(FULL, Tone::Failure, options));
        }
        if let Some(gauge) = gauge {
            out.push_str(FIELD_GAP);
            out.push_str(&gauge.paint(options));
        }
        if let Some(note) = another.text() {
            out.push_str(FIELD_GAP);
            out.push_str(&format::paint(note, Tone::Attention, options));
        }
        out.push('\n');
        if let Some((_, rows)) = self.command.as_ref().filter(|_| label.is_some()) {
            for (at, row) in rows.iter().enumerate() {
                out.push_str(if at == 0 { COMMAND_INDENT } else { COMMAND_HANG });
                out.push_str(&format::paint(row, Tone::Dim, options));
                out.push('\n');
            }
            return out;
        }
        // NOTE: a moved file's second line is where it goes, which the head names. A
        // shell command is its label alone, and a file write its row alone (D31).
        if self.text.name == patch::TOOL || self.shell() || self.file_tool() {
            return out;
        }
        let indent = " ".repeat(self.text_column(&name));
        let room = width.saturating_sub(indent.len());
        let more = &lines[1.min(lines.len())..];
        // A note in place of one line would take its row and show less.
        let shown = if more.len() <= LIVE_LINES { more.len() } else { LIVE_LINES - 1 };
        for line in &more[..shown] {
            out.push_str(&indent);
            out.push_str(&format::paint(
                &format::cut(line, room, options.glyphs().more, method),
                Tone::Text,
                options,
            ));
            out.push('\n');
        }
        let hidden = more.len() - shown;
        if hidden > 0 {
            let unit = if hidden == 1 { "line" } else { "lines" };
            out.push_str(&indent);
            out.push_str(&format::paint(&format!("({hidden} more {unit})"), Tone::Dim, options));
            out.push('\n');
        }
        out
    }

    /// The column where the text of each line starts: after the mark and the name.
    fn text_column(&self, name: &str) -> usize {
        // NOTE: every mark of the scan column is one column wide.
        1 + 1 + name.chars().count() + 1
    }

    /// The rows that name the call before it ends, without a mark of how it ended: for
    /// the view's `due_header`, which nothing asks for any more ([`Call::header_due`]).
    pub(crate) fn header(&self, options: &RenderOptions) -> String {
        let (name, lines) = self.named();
        let body = Body::Command { lines: &lines, tone: Tone::Text };
        let mark = (options.glyphs().denied.to_owned(), Tone::Dim);
        layout(mark, &name, body, Vec::new(), options)
    }

    /// The row of the call that ended at `end` on the daemon's clock as `outcome` says,
    /// with its newline: what it wrote (`edit`) for a file write that went well.
    pub(crate) fn row(
        &self,
        end: Option<Timestamp>,
        outcome: Outcome<'_>,
        edit: Option<&Edit>,
        options: &RenderOptions,
    ) -> String {
        let (name, lines) = self.named();
        let tone = outcome.text_tone();
        let mark = outcome.mark(options);
        if let Outcome::Refused(Refusal { kind: Some(kind), .. }) = outcome
            && options.is_terminal()
            && let Some(rows) = self.delete_row(&mark, outcome, kind, options)
        {
            return rows;
        }
        let suffix = match outcome {
            Outcome::Refused(_) | Outcome::NotStarted(_) => {
                self.fit_reason(&mark, outcome, options)
            }
            Outcome::Interrupted => self.fit_stopped(&mark, end, options),
            _ => self.suffix(end, outcome, ROW_TIME, options),
        };
        if let Some(edit) = edit.filter(|_| outcome == Outcome::Ran) {
            return layout(
                mark,
                edit.word,
                Body::Spans(edit_pieces(edit, options)),
                suffix,
                options,
            );
        }
        // NOTE: what a shell call changed stands right after its label, before how it
        // ended: `✓ write the imv config  new ~/.config/imv/config +3`.
        let fact = match self.fact.as_ref().filter(|_| outcome.fact_first()) {
            Some(fact) => format::changes::call_fact(fact, options),
            None => Vec::new(),
        };
        if let Some(rows) = self.shell_rows(mark.clone(), outcome, &fact, &suffix, options) {
            return rows;
        }
        let body = match &*lines {
            // NOTE: a moved file reads `move a → b`, with the arrow muted.
            [from, to] if name == "move" => Body::Spans(vec![
                (from.clone(), tone),
                (format!(" {} ", options.glyphs().arrow), Tone::Dim),
                (to.clone(), tone),
            ]),
            _ => Body::Command { lines: &lines, tone },
        };
        layout(mark, &name, body, suffix, options)
    }

    /// What follows the label of the row of a call that ended at `end` as `outcome`
    /// says: how it ended, its image, its time, as pieces after the gap. The time of a
    /// call that went well, and of a quiet probe, shows from `from`: [`ROW_TIME`] in
    /// the folded form, `format::full::FULL_TIME` in the full form. The time of a call
    /// that failed shows from `FULL_TIME` in both forms: `0.0s` tells nothing (D14 of
    /// plan r017 slice 2).
    fn suffix(
        &self,
        end: Option<Timestamp>,
        outcome: Outcome<'_>,
        from: Duration,
        options: &RenderOptions,
    ) -> Vec<Painted> {
        let mut suffix: Vec<Painted> = Vec::new();
        let took = self.took(end);
        let separator = options.glyphs().separator;
        match outcome {
            Outcome::Ran => {
                if let Some(image) = &self.image {
                    suffix.push((GAP.to_owned(), Tone::Plain));
                    suffix.push((image.clone(), Tone::Dim));
                }
                if let Some(took) = took.filter(|took| *took >= from && !self.file_tool()) {
                    suffix.push((GAP.to_owned(), Tone::Plain));
                    suffix.push((format::row_time(took), Tone::Dim));
                }
                if self.background {
                    suffix.push((GAP.to_owned(), Tone::Plain));
                    suffix.push((BACKGROUND.to_owned(), Tone::Dim));
                }
            }
            Outcome::Exited(_) | Outcome::Failed => {
                let what = match outcome {
                    Outcome::Exited(code) => format!("exit {code}"),
                    _ => FAILED.to_owned(),
                };
                suffix.push((GAP.to_owned(), Tone::Plain));
                suffix.push((what, format::Piece::FailedExit.tone()));
                if let Some(took) = took.filter(|took| *took >= full::FULL_TIME) {
                    suffix.push((" ".to_owned(), Tone::Plain));
                    suffix.push((format!("{separator} {}", format::row_time(took)), Tone::Dim));
                }
            }
            // NOTE: a quiet probe is a check: all of its row is muted, and its time shows
            // as the time of a check does (LN6-Fail 11, LN6-Rules 1).
            Outcome::Quiet(code) => {
                let took = took.filter(|took| *took >= from);
                suffix.extend(fold::exit_pieces(code, took, separator));
            }
            Outcome::Refused(_) | Outcome::NotStarted(_) => {
                suffix = refused_suffix(refusal_reason(outcome).as_deref(), options);
            }
            Outcome::Denied => {
                suffix.push((GAP.to_owned(), Tone::Plain));
                suffix.push((DID_NOT_RUN.to_owned(), Tone::Dim));
            }
            // NOTE: the move asks to be read, so its words are in the text role and the
            // time muted (LN5-Long 2): `moved to job j4 after 42s`.
            Outcome::Moved(job) => {
                suffix.push((GAP.to_owned(), Tone::Plain));
                let words = format!("moved to job {}", format::one_line(job.as_str()));
                suffix.push((words, Tone::Text));
                if let Some(took) = took.filter(|took| *took >= ROW_TIME) {
                    suffix.push((format!(" after {}", format::row_time(took)), Tone::Dim));
                }
            }
            Outcome::LeftRunning => {
                suffix.push((GAP.to_owned(), Tone::Plain));
                suffix.push((LEFT_RUNNING.to_owned(), Tone::Dim));
            }
            Outcome::Interrupted => {
                let took = took.filter(|took| *took >= from && !self.file_tool());
                suffix = self.stopped_suffix(took, options);
            }
        }
        suffix
    }

    /// The suffix of a call that an interrupt stopped: `interrupted`, then its time
    /// (`took`) and what it changed, muted, each after ` · `: `interrupted · 2s ·
    /// deleted 212 files` (LN8-Refusals 3).
    fn stopped_suffix(&self, took: Option<Duration>, options: &RenderOptions) -> Vec<Painted> {
        let separator = options.glyphs().separator;
        let mut suffix =
            vec![(GAP.to_owned(), Tone::Plain), (INTERRUPTED.to_owned(), Tone::Attention)];
        let fact = self.fact.as_ref().map(|fact| format::changes::call_fact(fact, options));
        let parts = took
            .map(|took| vec![(format::row_time(took), Tone::Dim)])
            .into_iter()
            .chain(fact.filter(|fact| !fact.is_empty()));
        for (at, part) in parts.enumerate() {
            if at == 0 {
                suffix.push((" ".to_owned(), Tone::Plain));
                suffix.push((format!("{separator} "), Tone::Dim));
            } else {
                suffix.push((format!(" {separator} "), Tone::Dim));
            }
            suffix.extend(part);
        }
        suffix
    }

    /// The suffix of a call that an interrupt stopped, in the row that `mark` starts: with
    /// its time when the row fits the lane, else without it, and then the label gives
    /// the room (LN8-Refusals 3 at 60 columns).
    fn fit_stopped(
        &self,
        mark: &Painted,
        end: Option<Timestamp>,
        options: &RenderOptions,
    ) -> Vec<Painted> {
        let suffix = self.suffix(end, Outcome::Interrupted, ROW_TIME, options);
        let method = options.width_method();
        let label = self.text.label(options.glyphs(), method);
        let width = text_width(&mark.0, method)
            + 1
            + format::pieces_width(&self.label_pieces(label.as_ref()), method)
            + format::pieces_width(&suffix, method);
        if width <= format::lane_fit(options) {
            return suffix;
        }
        self.stopped_suffix(None, options)
    }

    /// The suffix of a call that ended as `outcome`, refused or with a sandbox that
    /// could not start ([`refused_suffix`]), with its reason ([`refusal_reason`]) cut to
    /// the room that `mark`, the label and `refused` leave in the lane, so the label
    /// keeps its room. A refusal (not a sandbox that could not start) shows first its
    /// short words ([`short_reason`]): `! write the imv desktop file  refused · write
    /// ~/…/applications/imv.desktop`. A one-command refusal keeps the first part of its
    /// reason while the label keeps [`LABEL_FLOOR`] columns, else it says
    /// [`ONE_COMMAND_SHORT`] while the label keeps them; the label gives the room (D38
    /// of plan r017 slice 2). Else a path in the reason is cut in its middle when that
    /// fits, else the reason is cut after its last whole word. With no room for a word
    /// of the reason, the row ends at `refused`; a reason of [`MIN_REASON`] columns or
    /// less stays whole. The full form keeps the whole reason.
    fn fit_reason(
        &self,
        mark: &Painted,
        outcome: Outcome<'_>,
        options: &RenderOptions,
    ) -> Vec<Painted> {
        // NOTE: a pipe cuts nothing and keeps the whole reason (D18).
        let why = match refusal_reason(outcome) {
            Some(why) if options.is_terminal() => why,
            why => return refused_suffix(why.as_deref(), options),
        };
        let method = options.width_method();
        let glyphs = options.glyphs();
        let refusal = match outcome {
            Outcome::Refused(refusal) => Some(refusal),
            _ => None,
        };
        let why = if refusal.is_some() { short_reason(&why).to_owned() } else { why };
        let lead = text_width(glyphs.separator, method) + 1;
        let label = self.label_pieces(self.text.label(glyphs, method).as_ref());
        // NOTE: the mark and its space, `refused` and the space before the reason.
        let fixed = text_width(&mark.0, method)
            + 1
            + format::pieces_width(&refused_suffix(None, options), method)
            + 1;
        let taken = fixed + format::pieces_width(&label, method);
        if taken + lead + text_width(&why, method) <= format::lane_fit(options) {
            return refused_suffix(Some(&why), options);
        }
        if refusal.is_some_and(|refusal| refusal.kind == Some(&RefusalKind::OneCommand)) {
            // NOTE: the label is cut to its room by `layout`.
            let keeps = |reason: &str| {
                let left = format::lane_room(options)
                    .checked_sub(fixed + lead + text_width(reason, method));
                left.is_some_and(|left| left >= LABEL_FLOOR)
            };
            if let Some(reason) = [why.as_str(), ONE_COMMAND_SHORT].into_iter().find(|r| keeps(r)) {
                return refused_suffix(Some(reason), options);
            }
        }
        // NOTE: a reason as short as the fewest columns stays whole, such as `network`:
        // the label gives the room then, as it does for any row that does not fit.
        if text_width(&why, method) <= MIN_REASON {
            return refused_suffix(Some(&why), options);
        }
        let left = format::lane_room(options).saturating_sub(taken + lead);
        if left < MIN_REASON {
            return refused_suffix(None, options);
        }
        let shown = format::path_cut(&why, left, glyphs.more, method)
            .unwrap_or_else(|| format::cut_words(&why, left, glyphs.more, method));
        refused_suffix(Some(&shown), options)
    }

    /// The row of a shell call that efr refused as a delete of a whole tree, on a
    /// terminal (D23 of plan r017 slice 2, LN8-Refusals): `!`, `$ ` and the command, also
    /// for a call with a purpose, because the words name parts of the command, then
    /// `refused` and the words of `kind`. In the order of
    /// the board, the row gives way so: the command is cut in its middle down to
    /// [`LABEL_FLOOR`] columns, keeping more of its start (`format::cut_command`); the
    /// words drop their parenthesis; the command is cut down to [`COMMAND_FLOOR`]
    /// columns, then keeps only its program (`$ sudo…`), then `$ …`; only then the names
    /// become `if empty`. `!`, `refused` and the tree never go. A line with a group of
    /// names and more groups shows its first group (T13). `None` for another kind and
    /// for a call of another tool.
    fn delete_row(
        &self,
        mark: &Painted,
        outcome: Outcome<'_>,
        kind: &RefusalKind,
        options: &RenderOptions,
    ) -> Option<String> {
        let RefusalKind::Delete { if_empty, .. } = kind else { return None };
        let glyphs = options.glyphs();
        let method = options.width_method();
        self.text.label(glyphs, method)?;
        let command = self.text.lines.first().map_or("", String::as_str);
        let groups = if_empty.iter().filter(|group| !group.is_empty()).count();
        let (main, end): (&[DeleteForm], &[DeleteForm]) = if groups == 0 {
            (&[DeleteForm::Whole, DeleteForm::NoParenthesis], &[DeleteForm::NoParenthesis])
        } else if groups > 1 && if_empty.iter().any(|group| group.len() > 1) {
            (&[DeleteForm::FirstGroup], &[DeleteForm::FirstGroup, DeleteForm::IfEmpty])
        } else {
            (&[DeleteForm::Whole], &[DeleteForm::Whole, DeleteForm::IfEmpty])
        };
        let tone = outcome.text_tone();
        let row = |text: String, suffix: Vec<Painted>| {
            layout(mark.clone(), "$", Body::Spans(vec![(text, tone)]), suffix, options)
        };
        let whole = "$ ".len() + text_width(command, method);
        // The suffix of `form` and the room that it leaves the label, the `$ ` with it.
        let fit = |form: DeleteForm| {
            let suffix = refused_suffix(kind.delete_words(form).as_deref(), options);
            let taken = text_width(&mark.0, method) + 1 + format::pieces_width(&suffix, method);
            let left = format::lane_room(options).checked_sub(taken);
            (suffix, left)
        };
        let cut =
            |left: usize| format::cut_command(command, left - "$ ".len(), glyphs.more, method);
        for &form in main {
            let (suffix, left) = fit(form);
            let Some(left) = left else { continue };
            // NOTE: a row that fits the window stays whole (`format::lane_fit`).
            if left + 1 >= whole {
                return Some(row(command.to_owned(), suffix));
            }
            if left >= LABEL_FLOOR {
                return Some(row(cut(left), suffix));
            }
        }
        let program = command.split_whitespace().next().unwrap_or_default();
        let short = [format!("{program}{}", glyphs.more), glyphs.more.to_owned()];
        for &form in end {
            let (suffix, left) = fit(form);
            let Some(left) = left else { continue };
            if left >= COMMAND_FLOOR {
                return Some(row(cut(left), suffix));
            }
            let start = short.iter().find(|text| "$ ".len() + text_width(text, method) <= left);
            if let Some(start) = start {
                return Some(row(start.clone(), suffix));
            }
        }
        let last = end.last().copied().unwrap_or(DeleteForm::IfEmpty);
        Some(row(glyphs.more.to_owned(), fit(last).0))
    }

    /// The first line of the command of a call that moved to a job, cut at its words to
    /// the room that its row leaves after `mark`, the `$` and `suffix` (D35). The row is
    /// the same in the folded and the full form.
    fn moved_command(&self, mark: &Painted, suffix: &[Painted], options: &RenderOptions) -> String {
        let method = options.width_method();
        let first = self.text.lines.first().map_or("", String::as_str);
        // NOTE: the space after the mark, then `$` and its space.
        let taken =
            text_width(&mark.0, method) + " $ ".len() + format::pieces_width(suffix, method);
        let room = format::lane_room(options).saturating_sub(taken);
        format::cut_words(first, room, options.glyphs().more, method)
    }

    /// The rows of a shell call that ended as `outcome`, with `mark`, `fact` (what it
    /// changed, `format::changes::call_fact`) and `suffix`: its label
    /// ([`CallText::label`](format::CallText::label)), and the command row under a long
    /// label of a call that ran. The label keeps its room: a fact that does not fit after
    /// it is cut with `…` (D22). A call that moved to a job names its command, cut (D35).
    /// `None` for a call of another tool.
    fn shell_rows(
        &self,
        mark: Painted,
        outcome: Outcome<'_>,
        fact: &[Painted],
        suffix: &[Painted],
        options: &RenderOptions,
    ) -> Option<String> {
        let glyphs = options.glyphs();
        let method = options.width_method();
        let label = self.text.label(glyphs, method)?;
        let tone = outcome.text_tone();
        let suffix = &fact_suffix(&label, &mark, fact, suffix, options);
        if let Outcome::Moved(_) = outcome {
            let command = self.moved_command(&mark, suffix, options);
            let body = Body::Spans(vec![(command, tone)]);
            return Some(layout(mark, "$", body, suffix.to_vec(), options));
        }
        let mut out = match &label {
            format::Label::Command(command) => {
                // NOTE: a stopped call keeps the target of its command (LN8-Refusals 3).
                let command = match outcome {
                    Outcome::Interrupted => middle_cut(command, &mark, suffix, options),
                    _ => command.clone(),
                };
                let lines = [command];
                layout(mark, "$", Body::Command { lines: &lines, tone }, suffix.to_vec(), options)
            }
            format::Label::Purpose(text) => {
                let italic = outcome.purpose_tone();
                layout(
                    mark,
                    "",
                    Body::Spans(vec![(text.clone(), italic)]),
                    suffix.to_vec(),
                    options,
                )
            }
            format::Label::Programs(text) | format::Label::Start(text) => {
                layout(mark, "", Body::Spans(vec![(text.clone(), tone)]), suffix.to_vec(), options)
            }
        };
        if label.long() && outcome.ran() {
            let room = format::lane_room(options).saturating_sub(format::COMMAND - format::LANE);
            if let Some(row) = self.text.command_row(room, glyphs, method) {
                out.push_str(&" ".repeat(format::COMMAND - format::LANE));
                format::paint_pieces(&mut out, &row, options);
                out.push('\n');
            }
        }
        Some(out)
    }
}

/// `command` of the row that `mark` starts and `suffix` ends, whole when the row fits the
/// lane (`format::lane_fit`), else cut in its middle to the room that the row leaves
/// it (`format::cut_command`): `■ $ rm -rf dist…s/.cache  interrupted`.
fn middle_cut(
    command: &str,
    mark: &Painted,
    suffix: &[Painted],
    options: &RenderOptions,
) -> String {
    let method = options.width_method();
    let taken = text_width(&mark.0, method) + " $ ".len() + format::pieces_width(suffix, method);
    if taken + text_width(command, method) <= format::lane_fit(options) {
        return command.to_owned();
    }
    let room = format::lane_room(options).saturating_sub(taken);
    format::cut_command(command, room, options.glyphs().more, method)
}

/// The pieces of a file write after its word, muted as the rest of a row of work: the
/// file (`a → b` for a move), `new` after a new file, then two spaces and the counts in
/// colour: `✓ edit crates/efr-daemon/src/turn.rs  +4 -1` (LN5-Long).
fn edit_pieces(edit: &Edit, options: &RenderOptions) -> Vec<Painted> {
    let mut pieces = vec![(edit.path.clone(), Tone::Dim)];
    if let Some(to) = &edit.to {
        pieces.push((format!(" {} ", options.glyphs().arrow), Tone::Dim));
        pieces.push((to.clone(), Tone::Dim));
    }
    if edit.new {
        pieces.push((" ".to_owned(), Tone::Plain));
        pieces.push(("new".to_owned(), Tone::Dim));
    }
    if let Some((added, removed)) = edit.counts {
        let counts = format::changes::counts(added, removed);
        if !counts.is_empty() {
            pieces.push((GAP.to_owned(), Tone::Plain));
            pieces.extend(counts);
        }
    }
    pieces
}

/// What a row of a call names after its name.
enum Body<'a> {
    /// The lines of what the call does, in `tone`, each one row.
    Command { lines: &'a [String], tone: Tone },
    /// Pieces with their own tones, on one row.
    Spans(Vec<Painted>),
}

/// The rows of a call in the options of the lane (`format::lane_options`): `mark`, a
/// space, `name` and a space when it has one, then `body`, and `suffix` after the last
/// row, each row with its newline. On a terminal each row is cut at the room of the lane
/// (`format::lane_room`, D22); off a terminal nothing is cut (D18). The next lines of a
/// command of several lines stand under the first, at the column of its text.
fn layout(
    mark: Painted,
    name: &str,
    body: Body<'_>,
    suffix: Vec<Painted>,
    options: &RenderOptions,
) -> String {
    let method = options.width_method();
    let mut head = vec![mark, (" ".to_owned(), Tone::Plain)];
    if !name.is_empty() {
        head.push((name.to_owned(), Tone::Dim));
        head.push((" ".to_owned(), Tone::Plain));
    }
    let column = format::pieces_width(&head, method);
    let mut rows: Vec<Vec<Painted>> = match body {
        Body::Spans(pieces) if pieces.iter().all(|(text, _)| text.is_empty()) => {
            vec![Vec::new()]
        }
        Body::Spans(pieces) => vec![pieces],
        Body::Command { lines, tone } => {
            lines.iter().map(|line| vec![(line.clone(), tone)]).collect()
        }
    };
    if rows.is_empty() {
        rows.push(Vec::new());
    }
    if rows.first().is_some_and(Vec::is_empty) {
        // NOTE: a row with no body ends after its name.
        head.pop();
    }
    let last = rows.len() - 1;
    let room = format::lane_room(options);
    let fit = format::lane_fit(options);
    let more = options.glyphs().more;
    let mut out = String::new();
    for (at, body) in rows.into_iter().enumerate() {
        let mut row = if at == 0 { head.clone() } else { vec![(" ".repeat(column), Tone::Plain)] };
        let end: &[Painted] = if at == last { &suffix } else { &[] };
        // NOTE: a row of work that does not fit the window is cut at the room of the
        // lane (D22): the body first, after its last whole word (D23), so the mark and
        // what follows the body stay; then the whole row, when those alone do not fit.
        let fixed = format::pieces_width(&row, method) + format::pieces_width(end, method);
        if fixed + format::pieces_width(&body, method) > fit {
            let left = room.saturating_sub(fixed);
            row.extend(format::cut_pieces_at_words(&body, left, more, method));
        } else {
            row.extend(body);
        }
        row.extend_from_slice(end);
        if format::pieces_width(&row, method) > fit {
            row = format::cut_pieces(&row, room, more, method);
        }
        format::paint_pieces(&mut out, &row, options);
        out.push('\n');
    }
    out
}

/// `suffix` with the gap and `fact` before it, the fact of a shell call cut by whole
/// items (`format::changes::cut_fact`) to the room that `mark`, `label` and `suffix`
/// leave in the lane (D22), so the label keeps its room and no file loses its counts.
/// The same `suffix` for no fact.
fn fact_suffix(
    label: &format::Label,
    mark: &Painted,
    fact: &[Painted],
    suffix: &[Painted],
    options: &RenderOptions,
) -> Vec<Painted> {
    if fact.is_empty() {
        return suffix.to_vec();
    }
    let method = options.width_method();
    let taken = format::pieces_width(std::slice::from_ref(mark), method)
        + 1
        + text_width(&label.text(), method)
        + text_width(GAP, method)
        + format::pieces_width(suffix, method);
    let mut out = vec![(GAP.to_owned(), Tone::Plain)];
    if taken + format::pieces_width(fact, method) > format::lane_fit(options) {
        let room = format::lane_room(options).saturating_sub(taken);
        out.extend(format::changes::cut_fact(fact, room, options));
    } else {
        out.extend_from_slice(fact);
    }
    out.extend_from_slice(suffix);
    out
}

/// The row under a file that the call deleted, in place of its diff.
pub(crate) fn deleted(options: &RenderOptions) -> String {
    format!("{INDENT}{}\n", format::paint(DELETED, Tone::Dim, options))
}

/// The result of a call whose command still runs in the hidden shell.
pub(crate) const LEFT_RUNNING: &str = "still runs in the hidden shell";

/// The mark after the time of a call that starts a background job.
const BACKGROUND: &str = "(background)";

/// Muted rows of notes about a call under its row, each 2 columns in, such as the line
/// of the job it started.
pub(crate) fn notes(lines: &[Vec<Painted>], options: &RenderOptions) -> String {
    lines.iter().map(|pieces| indented_pieces(pieces, options)).collect()
}

/// A note as one muted piece.
pub(crate) fn note(text: String) -> Vec<Painted> {
    vec![(text, Tone::Dim)]
}

/// The row of a connection that efr's proxy blocked: `network: blocked
/// registry.npmjs.org:443 (not on the allow list) · 3 times`, muted with the host in
/// `warning`.
pub(crate) fn blocked(blocked: &Blocked, options: &RenderOptions) -> Vec<Painted> {
    let host = format!("{}:{}", format::one_line(&blocked.host), blocked.port);
    let mut rest = format!(" ({})", format::sandbox::block_reason(blocked.reason));
    if blocked.count > 1 {
        rest.push_str(&format!(" {} {} times", options.glyphs().separator, blocked.count));
    }
    vec![("network: blocked ".to_owned(), Tone::Dim), (host, Tone::Attention), (rest, Tone::Dim)]
}

/// The rows of the connections that efr's proxy blocked, then `network: and N more
/// refused` for those that the list leaves out.
pub(crate) fn blocked_rows(
    list: &[Blocked],
    more: u32,
    options: &RenderOptions,
) -> Vec<Vec<Painted>> {
    let mut rows: Vec<Vec<Painted>> = list.iter().map(|entry| blocked(entry, options)).collect();
    if more > 0 {
        rows.push(note(format!("network: and {more} more refused")));
    }
    rows
}

/// The rows of a file write's diff under the call's row, 2 columns in, by the cut rule
/// of `format::patch::layout`. The file headers stay out, because the row names the
/// file; they only give the file's syntax colours, as `path`, the file that the call
/// writes, does for a diff without them. Only the first edit of a file in a turn shows
/// its lines: a file in `edited` shows none, and each file that shows goes into it. A
/// diff of several files, such as the one of an `apply_patch` call, shows one row for
/// each file at 2 columns, the file with its counts, and the diff of each file that is
/// new to `edited` at 4 columns. With no `edited`, the full form (section 7 of the r016
/// plan): every edit shows its whole diff, wrapped ([`DiffForm::Whole`]).
pub(crate) fn diff(
    diff: &str,
    path: Option<&str>,
    mut edited: Option<&mut HashSet<String>>,
    changes: Option<&FileChanges>,
    options: &RenderOptions,
) -> String {
    let form = if edited.is_some() { DiffForm::Cut } else { DiffForm::Whole };
    // NOTE: a file shows its lines at its first edit of the turn, or always in full.
    let mut shows =
        |path: &str| edited.as_mut().is_none_or(|edited| edited.insert(path.to_owned()));
    let files = patch::file_diffs(diff);
    if files.len() < 2 {
        let named = path.or_else(|| files.first().and_then(|file| file.file.path()));
        if named.is_some_and(|named| !shows(named)) {
            return String::new();
        }
        let parts = format::changes::diff_parts(diff);
        return patch::layout(&parts, path, INDENT, form, options);
    }
    let inner = format!("{INDENT}{INDENT}");
    let mut out = String::new();
    for file in &files {
        let mut pieces = file_pieces(&file.file, options);
        // NOTE: the daemon may cut the diff of a file; the counts of its snapshots are
        // whole.
        let counted = file
            .file
            .path()
            .and_then(|path| changes.and_then(|changes| file_counts(changes, path)))
            .unwrap_or_else(|| patch::count_parts(&file.parts));
        let counts = format::changes::counts(counted.0, counted.1);
        if !counts.is_empty() {
            if !pieces.is_empty() {
                pieces.push((GAP.to_owned(), Tone::Plain));
            }
            pieces.extend(counts);
        }
        if !pieces.is_empty() {
            out.push_str(&indented_pieces(&pieces, options));
        }
        if matches!(file.file, DiffFile::Delete(_)) {
            out.push_str(&inner);
            out.push_str(&format::paint(DELETED, Tone::Dim, options));
            out.push('\n');
            continue;
        }
        if file.file.path().is_some_and(|path| !shows(path)) {
            continue;
        }
        out.push_str(&patch::layout(&file.parts, file.file.path(), &inner, form, options));
    }
    out
}

/// The lines added and removed in the file at `path`, as `changes` counts them: the file
/// whose path is `path`, or ends with it after a `/`, or the other way round.
fn file_counts(changes: &FileChanges, path: &str) -> Option<(u32, u32)> {
    let same = |known: &str| {
        known == path
            || known.strip_suffix(path).is_some_and(|start| start.ends_with('/'))
            || path.strip_suffix(known).is_some_and(|start| start.ends_with('/'))
    };
    changes.files.iter().find(|file| same(&file.path)).map(|file| (file.added, file.removed))
}

/// The row that names one file of a patch of several: the path in `text`, a muted
/// `new` before a new file, `delete` before a deleted one, `move a → b` for a moved one.
fn file_pieces(file: &DiffFile, options: &RenderOptions) -> Vec<Painted> {
    let arrow = options.glyphs().arrow;
    match file {
        DiffFile::Unknown => Vec::new(),
        DiffFile::Update(path) => vec![(format::one_line(path), Tone::Text)],
        DiffFile::Add(path) => {
            vec![("new ".to_owned(), Tone::Dim), (format::one_line(path), Tone::Text)]
        }
        DiffFile::Delete(path) => {
            vec![("delete ".to_owned(), Tone::Dim), (format::one_line(path), Tone::Text)]
        }
        DiffFile::Move { from, to } => vec![
            ("move ".to_owned(), Tone::Dim),
            (format::one_line(from), Tone::Text),
            (format!(" {arrow} "), Tone::Dim),
            (format::one_line(to), Tone::Text),
        ],
    }
}

/// Pieces of text with their tones after [`INDENT`], as one row with its newline, cut
/// at the room of the lane on a terminal when it does not fit the window
/// (`format::lane_fit`, D22).
fn indented_pieces(pieces: &[Painted], options: &RenderOptions) -> String {
    let mut out = INDENT.to_owned();
    let room = format::lane_room(options).saturating_sub(INDENT.len());
    let fit = format::lane_fit(options).saturating_sub(INDENT.len());
    let method = options.width_method();
    if format::pieces_width(pieces, method) > fit {
        let cut = format::cut_pieces(pieces, room, options.glyphs().more, method);
        format::paint_pieces(&mut out, &cut, options);
    } else {
        format::paint_pieces(&mut out, pieces, options);
    }
    out.push('\n');
    out
}

/// The last lines of output of a running call, 2 columns under the text of its row,
/// muted, with the spaces at their start, as the output wrote them (`    Checking`
/// of cargo, frame `live-fold`), and cut to the lane on a terminal. The prompt of a
/// command that waits for input stays muted too: the answer line under it is the one
/// row in the warning colour (TM-Live 21 to 23, "one warning colour at a time"). Each
/// path under `home` starts with `~` (D25, frame `live-command`).
pub(crate) fn tail(
    lines: &[String],
    home: Option<&std::path::Path>,
    options: &RenderOptions,
) -> String {
    tail_in(lines, home, None, options)
}

/// The columns at the end of an error line that its cut keeps: the place of a panic or
/// the time of a test run, such as `rn/tests.rs:212:9:` (the spec row "Errors").
pub(crate) const ERROR_END: usize = 18;

/// The last lines of output of a failed call, 2 columns under the text of its row,
/// muted (LN6-Fail 9 and 10), with the spaces at their start, as the output wrote them
/// (`   --> src/a.rs:9:9`), and each path under `home` from `~` (D25). A line that does
/// not fit is cut in its middle and keeps its last [`ERROR_END`] columns:
/// `panicked at crates/efr-daemon/s…rn/tests.rs:212:9:`.
pub(crate) fn failed_tail(
    lines: &[String],
    home: Option<&std::path::Path>,
    options: &RenderOptions,
) -> String {
    tail_in(lines, home, Some(ERROR_END), options)
}

/// The rows of [`tail`] and [`failed_tail`]: the lines muted, each path under `home`
/// from `~`, cut at the room of the lane: at its end, or in its middle with the last
/// `keep_end` columns.
fn tail_in(
    lines: &[String],
    home: Option<&std::path::Path>,
    keep_end: Option<usize>,
    options: &RenderOptions,
) -> String {
    let method = options.width_method();
    let room = format::lane_room(options).saturating_sub(TAIL_INDENT.len());
    let fit = format::lane_fit(options).saturating_sub(TAIL_INDENT.len());
    let more = options.glyphs().more;
    let mut out = String::new();
    for line in lines {
        let line = match home {
            Some(home) => format::tilde_in(line, home),
            None => line.clone(),
        };
        // NOTE: elsewhere than on a terminal no screen sets a width, so nothing is cut.
        let line = match keep_end {
            _ if !options.is_terminal() || format::fits(&line, fit, method) => line,
            Some(keep_end) => format::cut_middle(&line, room, keep_end, more, method),
            None => format::cut(&line, room, more, method),
        };
        out.push_str(TAIL_INDENT);
        out.push_str(&format::paint(&line, Tone::Dim, options));
        out.push('\n');
    }
    out
}

/// The last [`TAIL_LINES`] lines of `output` with text in them, without the spaces at
/// their end and safe to print. The spaces at their start stay: a failed call keeps
/// them, as in `   --> src/a.rs:9:9` under an error.
pub(crate) fn last_lines(output: &str) -> Vec<String> {
    last_of(output.lines())
}

/// [`last_lines`] of `lines`.
fn last_of<'a>(lines: impl DoubleEndedIterator<Item = &'a str>) -> Vec<String> {
    let mut lines: Vec<String> = lines
        .rev()
        .map(str::trim_end)
        .filter(|line| !line.is_empty())
        .take(TAIL_LINES)
        .map(format::one_line)
        .collect();
    lines.reverse();
    lines
}

/// The last lines of the output of a call that ended, and how many lines with text in
/// them came before them in its output: the full form writes `… 212 earlier lines`
/// above the lines (LN7-Calls 6).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct LastLines {
    /// The last [`TAIL_LINES`] lines with text in them, as [`last_lines`] gives them.
    pub(crate) lines: Vec<String>,
    /// The lines with text in them before [`Self::lines`]; 0 when efr does not know
    /// them, such as for an output that efr cut.
    pub(crate) earlier: usize,
}

impl LastLines {
    /// `lines` that no count of earlier lines comes with.
    pub(crate) fn only(lines: &[String]) -> LastLines {
        LastLines { lines: lines.to_vec(), earlier: 0 }
    }
}

/// The last lines of a tool's `output` as the model got it, for a call whose output
/// showed no line while it ran: the notes that efr adds at its end in brackets, such
/// as `[exit code 2, cwd /home/me]`, are left out. An output that efr cut in its middle
/// (`truncated`) counts no earlier lines: the count would be wrong (decision D37 of
/// plan r017 slice 2).
pub(crate) fn output_lines(output: &str, truncated: bool) -> LastLines {
    let mut lines: Vec<&str> = output.lines().collect();
    while lines.last().is_some_and(|line| {
        let line = line.trim();
        line.is_empty() || (line.starts_with('[') && line.ends_with(']'))
    }) {
        lines.pop();
    }
    let last = last_of(lines.iter().copied());
    let earlier = if truncated {
        0
    } else {
        let with_text = lines.iter().filter(|line| !line.trim_end().is_empty()).count();
        with_text.saturating_sub(last.len())
    };
    LastLines { lines: last, earlier }
}

/// The last lines that a finished call shows, when `shown` are the lines that its
/// updates brought while it ran and `output` is its output as the model got it, cut
/// when `truncated`.
///
/// An update can lag behind the command: its last line can stop in the middle, such as
/// `ls: cannot access '/x'` without the reason after it, and lines can still be missing.
/// So when `output` holds the last shown line, whole or as the start of a line, the
/// last lines of `output` are the truth. When it does not, `output` is efr's own text
/// about the call, such as the note of a command that timed out, and `shown` stays,
/// with no count of earlier lines.
pub(crate) fn settled_lines(shown: &[String], output: &str, truncated: bool) -> LastLines {
    let whole = output_lines(output, truncated);
    let held = shown.last().is_some_and(|last| {
        output.lines().any(|line| format::one_line(line.trim_end()).starts_with(last.as_str()))
    });
    if held && !whole.lines.is_empty() { whole } else { LastLines::only(shown) }
}

#[cfg(test)]
mod tests;
