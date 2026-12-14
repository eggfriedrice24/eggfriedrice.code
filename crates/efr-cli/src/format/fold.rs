//! The fold of the Lanes build (r016, T4): calls that changed nothing fold into one row
//! of work, such as `✓ 3 checks  look for imv in the installer (exit 1) · find which
//! image viewer it installs (+1)`. One type decides which call folds ([`Proof`]), and
//! one function writes the row of a run of folded calls ([`row`]). The follow view and
//! `efr history` both use them, so the two cannot drift.
//!
//! A call joins a fold only when every fact below is present and true (section 4 of
//! the plan). A missing fact means no fold.
//!
//! For every fold, reads too:
//!
//! 1. stdout is a terminal, and the calls show folded (`render.calls`).
//! 2. The mode of the turn is known and is not `full`.
//! 3. The mode is `auto`, or the turn has a project.
//! 4. No call of the turn so far had `proof: off` or `proof: too_large`.
//!
//! A read (`read_file`): the call went well, and fact 10. A shell call:
//!
//! 5. It ran contained in the sandbox (any grants).
//! 6. No `exit_requested` names it, and it started no job.
//! 7. It ended with an exit code: not left running, not refused.
//! 8. Its `proof` is `unchanged`, and it has no `changes`.
//! 9. Its exit code is 0 and it is no error, or efrd marked it `quiet`.
//! 10. efr has nothing to say under the call: the caller has no note row for it, and
//!     its `sandbox` summary holds no blocked host, no bus refusal, no stopped
//!     background process, no survivor, no surface change and no setup error.
//!
//! What `unchanged` proves, and what it does not (files that git ignores, `/tmp`, the
//! tool caches), is the daemon's rule: `efr_protocol::CallProof`.
//!
//! The row: the mark, `N checks`, the items in the order of the calls (each quiet probe
//! that failed first, with `(exit N)`), whole items only while the row fits, `(+n)` for
//! the rest, the images that the reads took, and the sum of the times from 2 s. A fold
//! of one call is the row of that call alone, with no command row.

use std::collections::HashSet;
use std::path::Path;
use std::time::Duration;

use efr_protocol::{CallId, CallProof, Event, Launch, Mode, SandboxSummary, Scope};
use efr_render::{RenderOptions, WidthMethod};

pub(crate) use super::call::READ_TOOL;
use super::call::{MODEL_TEXT, SHELL_TOOL, plain_words};
use super::{
    Piece, Tone, cut_pieces, cut_pieces_at_words, cut_words, lane_room, paint, paint_pieces,
    pieces_width,
};

/// The time from which a row of work names how long its calls ran.
pub(crate) const ROW_TIME: Duration = Duration::from_secs(2);

/// From this sum on, the time of a fold counts whole seconds, rounded: 38 s and 7.8 s
/// give `46s` (D10).
const ROUNDED_FROM: Duration = Duration::from_secs(10);

/// What a call that folds is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A call of the read tool.
    Read,
    /// A shell call that changed nothing.
    Check,
}

/// What [`Proof`] says about a completed call.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    /// The call joins the run of folded calls.
    Joins(Kind),
    /// The call is a row of its own, and ends the run before it.
    Breaks,
}

/// The facts of one turn that decide which of its calls fold: fed with the events of
/// the turn ([`Proof::event`]), it judges each completed call ([`Proof::verdict`]). No
/// IO and no view state.
#[derive(Debug, Default)]
pub(crate) struct Proof {
    /// Fact 1: stdout is a terminal and the calls show folded.
    shows: bool,
    /// The mode of the turn, from its start (fact 2).
    mode: Option<Mode>,
    /// The turn runs in a registered project (fact 3).
    project: bool,
    /// A call of the turn had `proof: off` or `too_large` (fact 4).
    unproved: bool,
    /// The calls of the read tool.
    reads: HashSet<CallId>,
    /// The shell calls that run contained, with no exit and no job so far (facts 5, 6).
    contained: HashSet<CallId>,
}

impl Proof {
    /// The proof of a turn that is shown on a terminal when `terminal`, with its calls
    /// folded when `folded` (`render.calls`). Each call breaks until the turn starts.
    pub(crate) fn new(terminal: bool, folded: bool) -> Proof {
        Proof { shows: terminal && folded, ..Proof::default() }
    }

    /// Takes one event of the turn: its start, the start of a call, an exit, a job or a
    /// question of a call, and the end of a call (fact 4). Other events change nothing.
    pub(crate) fn event(&mut self, event: &Event) {
        match event {
            Event::TurnStarted { settings, scope, .. } => {
                *self = Proof {
                    shows: self.shows,
                    mode: settings.as_ref().map(|settings| settings.mode),
                    project: matches!(scope, Scope::Project(_)),
                    ..Proof::default()
                };
            }
            Event::ToolCallStarted { call_id, tool, input, launch, .. } => {
                let job = input.get("background").and_then(serde_json::Value::as_bool);
                if tool == READ_TOOL {
                    self.reads.insert(*call_id);
                } else if tool == SHELL_TOOL
                    && matches!(launch, Some(Launch::Contained { .. }))
                    && job != Some(true)
                {
                    self.contained.insert(*call_id);
                }
            }
            Event::ExitRequested { call_id, .. } | Event::JobStarted { call_id, .. } => {
                self.contained.remove(call_id);
            }
            // NOTE: a call that asked the user is a row of its own: its question and
            // the answer stay above it (fact 10).
            Event::ApprovalRequested { call_id, .. } => {
                self.contained.remove(call_id);
                self.reads.remove(call_id);
            }
            Event::ToolCallCompleted {
                proof: Some(CallProof::Off | CallProof::TooLarge), ..
            } => {
                self.unproved = true;
            }
            _ => {}
        }
    }

    /// Whether the completed call of `completed` joins the run, after
    /// [`event`](Self::event) took it; `notes` says that the caller has a note row of
    /// efr's own for it, such as the line of its job. Any other event breaks.
    pub(crate) fn verdict(&self, completed: &Event, notes: bool) -> Verdict {
        let Event::ToolCallCompleted {
            call_id,
            is_error,
            exit_code,
            sandbox,
            refusal,
            changes,
            proof,
            quiet,
            left_running,
            ..
        } = completed
        else {
            return Verdict::Breaks;
        };
        let mode = match self.mode {
            Some(Mode::Auto) => true,
            Some(Mode::Manual | Mode::Cautious) => self.project,
            // NOTE: `full`, and a mode that this build does not know, fold nothing.
            Some(_) | None => false,
        };
        let unproved = self.unproved || matches!(proof, Some(CallProof::Off | CallProof::TooLarge));
        let quiet_sandbox = sandbox.as_ref().is_none_or(|summary| !says_something(summary));
        if !self.shows || !mode || unproved || notes || !quiet_sandbox || refusal.is_some() {
            return Verdict::Breaks;
        }
        if self.reads.contains(call_id) {
            return if *is_error || *left_running {
                Verdict::Breaks
            } else {
                Verdict::Joins(Kind::Read)
            };
        }
        let proved = *proof == Some(CallProof::Unchanged) && changes.is_none();
        let fine = match exit_code {
            Some(0) => !is_error,
            Some(_) => *quiet,
            None => false,
        };
        if self.contained.contains(call_id) && !left_running && proved && fine {
            Verdict::Joins(Kind::Check)
        } else {
            Verdict::Breaks
        }
    }
}

/// True when the sandbox's summary of a call holds something that efr shows under the
/// call (fact 10).
fn says_something(summary: &SandboxSummary) -> bool {
    !summary.blocked.is_empty()
        || summary.blocked_more > 0
        || !summary.bus_refused.is_empty()
        || summary.bus_refused_more > 0
        || !summary.background_stopped.is_empty()
        || !summary.survivors.is_empty()
        || !summary.surface_changes.is_empty()
        || summary.setup_error.is_some()
}

/// One call of a fold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Item {
    /// What the call is.
    pub(crate) kind: Kind,
    /// What names the call, with its tones: `$ cmd`, the purpose in italic, the
    /// programs, or `read` and the path.
    pub(crate) label: Vec<(String, Tone)>,
    /// The exit code of a quiet probe that said "no".
    pub(crate) code: Option<i32>,
    /// How long the call ran, when both of its times are known.
    pub(crate) took: Option<Duration>,
    /// The size of the image that a read took, such as `image 1920x1080` (D38).
    pub(crate) image: Option<String>,
}

/// A run of folded calls: the calls that fold into one row, and what the spacing of
/// the turn put before the row when its first call joined. The follow view and `efr
/// history` both keep one.
#[derive(Debug, Default)]
pub(crate) struct Run {
    /// What the turn's spacing put before the row, when the first call joined.
    separator: &'static str,
    /// The calls of the run, in order.
    items: Vec<Item>,
}

impl Run {
    /// True while it holds no call.
    pub(crate) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds `item` to the run; `separator` is what stands before the row, taken from
    /// the turn's spacing when the run was empty.
    pub(crate) fn push(&mut self, item: Item, separator: impl FnOnce() -> &'static str) {
        if self.is_empty() {
            self.separator = separator();
        }
        self.items.push(item);
    }

    /// The row of the run ([`row`]) after its separator, in the options of the lane;
    /// nothing while it holds no call.
    pub(crate) fn row(&self, options: &RenderOptions) -> String {
        if self.is_empty() {
            return String::new();
        }
        format!("{}{}", self.separator, row(&self.items, options))
    }

    /// The row of the run as [`row`](Self::row) writes it, and an empty run in its
    /// place.
    pub(crate) fn take(&mut self, options: &RenderOptions) -> String {
        let written = self.row(options);
        *self = Run::default();
        written
    }
}

/// The spaces between the fields of a row of work.
const GAP: &str = "  ";

/// The row of the folded calls `items` in the options of the lane, with its newline;
/// nothing for no call. A fold of one call is its row alone: `✓ $ cmd  38s`, `✓ read
/// path`, or for a quiet probe the dim `✗ label  exit N`, with no command row.
pub(crate) fn row(items: &[Item], options: &RenderOptions) -> String {
    let pieces = match items {
        [] => return String::new(),
        [one] => alone(one, options),
        many => folded(many, options),
    };
    let method = options.width_method();
    let room = lane_room(options);
    let pieces = if pieces_width(&pieces, method) > room {
        cut_pieces(&pieces, room, options.glyphs().more, method)
    } else {
        pieces
    };
    let mut out = String::new();
    paint_pieces(&mut out, &pieces, options);
    out.push('\n');
    out
}

/// What follows the label on the row of a quiet probe: two spaces, then `exit N` and,
/// when `took` is given, ` · ` and the time, all muted as a probe is (LN6-Fail 11). A
/// caller gives `took` only from the time at which its row shows one.
pub(crate) fn exit_pieces(
    code: i32,
    took: Option<Duration>,
    separator: &str,
) -> [(String, Tone); 2] {
    let mut words = format!("exit {code}");
    if let Some(took) = took {
        words.push_str(&format!(" {separator} {}", super::row_time(took)));
    }
    [(GAP.to_owned(), Tone::Plain), (words, Piece::Probe.tone())]
}

/// The row of one folded call, as pieces.
fn alone(item: &Item, options: &RenderOptions) -> Vec<(String, Tone)> {
    let glyphs = options.glyphs();
    let mut pieces = match item.code {
        Some(_) => vec![(glyphs.failed.to_owned(), Piece::Probe.tone())],
        None => vec![(glyphs.ok.to_owned(), Piece::Done.tone())],
    };
    pieces.push((" ".to_owned(), Tone::Plain));
    let mut end = Vec::new();
    if let Some(image) = &item.image {
        end.push((GAP.to_owned(), Tone::Plain));
        end.push((image.clone(), Piece::Work.tone()));
    }
    let time = item.took.filter(|took| *took >= ROW_TIME && item.kind == Kind::Check);
    match item.code {
        Some(code) => end.extend(exit_pieces(code, time, glyphs.separator)),
        None => {
            if let Some(took) = time {
                end.push((GAP.to_owned(), Tone::Plain));
                end.push((super::row_time(took), Piece::Work.tone()));
            }
        }
    }
    // NOTE: a label that does not fit is cut after its last whole word (D23); the mark
    // and what follows the label stay.
    let method = options.width_method();
    let left = lane_room(options)
        .saturating_sub(pieces_width(&pieces, method) + pieces_width(&end, method));
    if pieces_width(&item.label, method) > left {
        pieces.extend(cut_pieces_at_words(&item.label, left, glyphs.more, method));
    } else {
        pieces.extend(item.label.iter().cloned());
    }
    pieces.extend(end);
    pieces
}

/// The row of two or more folded calls, as pieces: `✓ N checks  `, the items that fit
/// with each quiet probe that failed first, `(+n)`, the images, the time.
fn folded(items: &[Item], options: &RenderOptions) -> Vec<(String, Tone)> {
    let glyphs = options.glyphs();
    let method = options.width_method();
    let room = lane_room(options);
    let work = Piece::Work.tone();
    let head = vec![
        (glyphs.ok.to_owned(), Piece::Done.tone()),
        (" ".to_owned(), Tone::Plain),
        (format!("{} checks{GAP}", items.len()), work),
    ];
    // NOTE: a quiet probe that said "no" goes first, in every form, and never inside
    // `(+n)`; the rest keep the order of the calls.
    let (failed, rest): (Vec<&Item>, Vec<&Item>) =
        items.iter().partition(|item| item.code.is_some());
    let forced = failed.len().max(1);
    let order: Vec<&Item> = failed.into_iter().chain(rest).collect();
    // The pieces after the `(+n)`, the same for each count: the images and the time.
    let mut tail: Vec<(String, Tone)> = images(items).into_iter().collect();
    if let Some(time) = time(items) {
        tail.push((GAP.to_owned(), Tone::Plain));
        tail.push((time, work));
    }
    let more = |left: usize| format!(" (+{left})");
    let tail_width = pieces_width(&tail, method);
    let end_width = |left: usize| {
        tail_width + if left > 0 { efr_render::text_width(&more(left), method) } else { 0 }
    };
    let fixed = pieces_width(&head, method);
    let between = (glyphs.between_calls.to_owned(), work);
    let between_width = pieces_width(std::slice::from_ref(&between), method);
    let mut body: Vec<(String, Tone)> = Vec::new();
    let mut body_width = 0;
    let mut shown = 0;
    for (at, item) in order.iter().enumerate() {
        let exit = exit(item);
        let added = if at > 0 { between_width } else { 0 }
            + pieces_width(&item.label, method)
            + pieces_width(&exit, method);
        let wide = fixed + body_width + added + end_width(order.len() - at - 1);
        if at >= forced && wide > room {
            break;
        }
        if at > 0 {
            body.push(between.clone());
        }
        body.extend(item.label.iter().cloned());
        body.extend(exit);
        body_width += added;
        shown = at + 1;
    }
    let left = order.len() - shown;
    let mut end = Vec::new();
    if left > 0 {
        end.push((more(left), work));
    }
    end.extend(tail);
    // NOTE: the items shown do not fit, as the first item alone or two or more quiet
    // probes that said "no": each label is cut after its last whole word to its share
    // of the room, and each `(exit N)`, the `(+n)` and the time stay whole.
    if fixed + pieces_width(&body, method) + pieces_width(&end, method) > room {
        let shown = &order[..shown];
        let between = pieces_width(&[(glyphs.between_calls.to_owned(), work)], method);
        let exits: usize = shown.iter().map(|item| pieces_width(&exit(item), method)).sum();
        let used = fixed + between * (shown.len() - 1) + exits + pieces_width(&end, method);
        let shares = shares(shown, room.saturating_sub(used), method);
        body = Vec::new();
        for (at, (item, share)) in shown.iter().zip(shares).enumerate() {
            if at > 0 {
                body.push((glyphs.between_calls.to_owned(), work));
            }
            if pieces_width(&item.label, method) > share {
                body.extend(cut_pieces_at_words(&item.label, share, glyphs.more, method));
            } else {
                body.extend(item.label.iter().cloned());
            }
            body.extend(exit(item));
        }
    }
    let mut pieces = head;
    pieces.extend(body);
    pieces.extend(end);
    pieces
}

/// The columns that the label of each of `items` may take of `room`: a fair share,
/// where a label narrower than its share gives the rest to the labels after it.
fn shares(items: &[&Item], room: usize, method: WidthMethod) -> Vec<usize> {
    let mut widths: Vec<(usize, usize)> = items
        .iter()
        .enumerate()
        .map(|(at, item)| (pieces_width(&item.label, method), at))
        .collect();
    widths.sort_unstable();
    let mut shares = vec![0; items.len()];
    let mut left = room;
    for (n, (width, at)) in widths.iter().enumerate() {
        let share = (left / (widths.len() - n)).min(*width);
        shares[*at] = share;
        left -= share;
    }
    shares
}

/// ` (exit N)` after the label of a quiet probe that said "no", with the code in the
/// warning role; nothing for another call.
fn exit(item: &Item) -> Vec<(String, Tone)> {
    match item.code {
        Some(code) => vec![
            (" (".to_owned(), Piece::Work.tone()),
            (format!("exit {code}"), Piece::Warning.tone()),
            (")".to_owned(), Piece::Work.tone()),
        ],
        None => Vec::new(),
    }
}

/// The images that the reads of a fold took, after two spaces: the size of one, such as
/// `image 1920x1080`, else their count, such as `2 images` (D38).
fn images(items: &[Item]) -> Vec<(String, Tone)> {
    let mut sizes = items.iter().filter_map(|item| item.image.as_deref());
    let text = match (sizes.next(), sizes.count()) {
        (None, _) => return Vec::new(),
        (Some(one), 0) => one.to_owned(),
        (Some(_), more) => format!("{} images", more + 1),
    };
    vec![(GAP.to_owned(), Tone::Plain), (text, Piece::Work.tone())]
}

/// The time of a run: the sum of the times of its calls, from [`ROW_TIME`] on, in whole
/// seconds rounded from [`ROUNDED_FROM`] on (D10).
fn time(items: &[Item]) -> Option<String> {
    let sum: Duration = items.iter().filter_map(|item| item.took).sum();
    if sum < ROW_TIME {
        return None;
    }
    let shown = if sum >= ROUNDED_FROM {
        let half = Duration::from_millis(500);
        Duration::from_secs(sum.saturating_add(half).as_secs())
    } else {
        sum
    };
    Some(super::row_time(shown))
}

/// What a text of the model becomes (section 6 of the plan, "A text of the model").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Form {
    /// One dim row in the lane before the call that follows it.
    Note,
    /// The answer: the text at column 0, with the mark before its first block.
    Answer,
}

/// The most rows that a held text has: past them it is an answer (D4).
pub(crate) const TALK_ROWS: usize = 10;

/// The decision about a text of the model: it gets the rows of the text at the width
/// and the room that a held text has ([`Talk::room`]), then the event that follows the
/// text, and answers [`Form::Note`], [`Form::Answer`] or not yet (`None`). The follow
/// view and `efr history` both use it. No IO and no view state.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Talk {
    rows: usize,
    room: usize,
}

impl Talk {
    /// A text of `rows` rows with `room` rows to be held in.
    pub(crate) fn new(rows: usize, room: usize) -> Talk {
        Talk { rows, room }
    }

    /// The room of a held text on a screen of `screen_rows` rows: 10 rows or a third of
    /// the screen, whichever is less.
    pub(crate) fn room(screen_rows: u16) -> usize {
        TALK_ROWS.min(usize::from(screen_rows) / 3)
    }

    /// True when the text is taller than its room: it is an answer, whatever comes
    /// after it (rule 3).
    pub(crate) fn past_room(self) -> bool {
        self.rows > self.room
    }

    /// The form of the text when `next` follows it, or `None` while nothing decides.
    /// With no next event (the end of the stream or of a page of history) the text is
    /// an answer.
    ///
    /// 1. A call of a tool other than `ask_user`, or a web call: a lane note (D2).
    /// 2. `ask_user`, a question of the model, the end of the turn, a steer that the
    ///    model read, an interrupt: an answer.
    /// 3. A text past its room: an answer.
    /// 4. Anything else, such as a job row or a notice, decides nothing.
    pub(crate) fn next(self, next: Option<&Event>) -> Option<Form> {
        if self.past_room() {
            return Some(Form::Answer);
        }
        let Some(event) = next else { return Some(Form::Answer) };
        match event {
            Event::ToolCallStarted { tool, .. } if tool != efr_protocol::ASK_USER => {
                Some(Form::Note)
            }
            Event::WebCallStarted { .. } => Some(Form::Note),
            Event::ToolCallStarted { .. }
            | Event::UserQuestionRequested { .. }
            | Event::SteeringDelivered { .. }
            | Event::TurnInterruptRequested { .. }
            | Event::TurnInterrupted { .. }
            | Event::TurnCompleted { .. }
            | Event::TurnFailed { .. }
            | Event::TurnCancelled { .. } => Some(Form::Answer),
            _ => None,
        }
    }
}

/// The cut of an answer to `room` rows (LN7-Wake "Longer than its room"): `lines` gives
/// for each line of the rendered answer the rows that the terminal wraps it into and
/// whether it is blank. Gives how many lines from the first show, and how many rows the
/// rest takes, blank rows too. The cut comes only between two lines, so it is never
/// inside a wrapped paragraph or list item; no blank line ends the shown part. An
/// answer that fits shows whole. An answer whose first line alone takes more than
/// `room` rows shows no line. Pure: the caller writes the rows and
/// [`super::full::more_rows`] for the rest.
pub(crate) fn cut_at_block(lines: &[(usize, bool)], room: usize) -> (usize, usize) {
    let total: usize = lines.iter().map(|(rows, _)| rows).sum();
    if total <= room {
        return (lines.len(), 0);
    }
    let mut shown: usize = 0;
    let mut used = 0;
    for (rows, _) in lines {
        if used + rows > room {
            break;
        }
        used += rows;
        shown += 1;
    }
    while let Some(&(rows, true)) = shown.checked_sub(1).and_then(|last| lines.get(last)) {
        used -= rows;
        shown -= 1;
    }
    (shown, total - used)
}

/// The row of a lane note, with its newline, for the options of the lane: `text`, a text
/// of the model, as one plain line (no marks of Markdown, `format::markdown_words`; safe
/// to print, `plain_words`; a path under `home` from `~`), in `DimItalic`, cut after a
/// whole word at [`lane_room`]. Empty when the text has no words.
pub(crate) fn note_row(text: &str, home: Option<&Path>, options: &RenderOptions) -> String {
    let words = note_words(text, MODEL_TEXT, home);
    if words.is_empty() {
        return String::new();
    }
    let glyphs = options.glyphs();
    let cut = cut_words(&words, lane_room(options), glyphs.more, options.width_method());
    let mut row = paint(&cut, Piece::Purpose.tone(), options);
    row.push('\n');
    row
}

/// The rows of a lane note in the full form (`render.calls = "full"`), each with its
/// newline: the whole text as [`note_row`] reads it, wrapped at its spaces at the width
/// of the lane, at most [`super::ROW_MAX`] columns (D24); off a terminal one row. Empty
/// when the text has no words.
pub(crate) fn whole_note(text: &str, home: Option<&Path>, options: &RenderOptions) -> String {
    let words = note_words(text, text.len(), home);
    if words.is_empty() {
        return String::new();
    }
    let rows = if options.is_terminal() {
        let room = usize::from(options.width()).min(super::ROW_MAX - super::LANE);
        super::wrap_words(&words, room, 0, usize::MAX, options.width_method()).rows
    } else {
        vec![words]
    };
    let mut out = String::new();
    for row in rows {
        out.push_str(&paint(&row, Piece::Purpose.tone(), options));
        out.push('\n');
    }
    out
}

/// The words of `text`, a text of the model, for a lane note: its first `max`
/// characters as one plain line, with each path under `home` from `~`.
pub(crate) fn note_words(text: &str, max: usize, home: Option<&Path>) -> String {
    let words = plain_words(&super::markdown_words(text), max);
    match home {
        Some(home) => super::tilde_in(&words, home),
        None => words,
    }
}

#[cfg(test)]
mod tests;
