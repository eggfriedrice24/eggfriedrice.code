//! What a followed turn looks like: the turn's events in, the text to write out.
//!
//! No IO here: the follow loop feeds events and writes what comes back, so the whole
//! appearance of a turn can be tested with events and a fixed screen size.
//!
//! On a terminal, assistant messages stream through an `efr_render::Renderer`: its
//! committed output is written once and its live zone is redrawn in place through a
//! [`LiveZone`]. A turn is a list of blocks with one blank line between them: prose,
//! tool calls (`call`), questions and notes. A pending question is a card in the live
//! zone (`format::card`): when it is answered, it gives its place to one line, such as
//! `✓ allowed`, so what runs is written once, in the block of the call. A card taller
//! than the screen is written to the scrollback instead, and its keys stay live. Every
//! colour goes through a role of the palette in the render options. When stdout is not
//! a terminal, the messages are written as raw markdown and everything else goes to
//! stderr in the same blocks and in the same order as a terminal keeps them: a
//! question and its answer before the rows of its call. stdout holds the reply alone.
//!
//! While the turn waits behind another one, the other turn's approvals show too, and so
//! do its running call's last output line and the input it waits for: that turn may be
//! parked on a question nobody else will answer, and the prompt runs only once it is
//! answered. This client tells the daemon that a person here can answer, so it must
//! ask for the running turn's input as well.
//!
//! While a tool call of this turn runs on a terminal, its row (`call`) sits in the
//! live zone at column 2 with the spinner and its time, in place of the status row. A
//! long command shows by its programs, with the command under it in 4 rows at most
//! (`$ cmd` at column 6), and the last three lines of its output with text in them
//! follow at column 4, muted, cut to the width, with `~` for the home directory. When
//! the call ends, one row is written once in its place that says how it ended, and a
//! failed call keeps its last lines of output. Calls that follow each other and that
//! changed nothing fold into one row (`fold`), as `format::fold::Proof` decides. When
//! the call's command waits for input and
//! keys can be read, the view
//! asks for an answer line below it: a hidden answer (a password) never reaches the
//! view at all, and a visible one is echoed here as the user types it, unless its
//! prompt looks like a password prompt behind another program (`looks_secret`).
//!
//! A call of this turn that takes a manual input (`manual_input` on its
//! `tool_call_started`, a shell call whose command does not type into a shell that reads
//! command lines), reports no wait and has printed nothing for a while gets one dim line
//! that offers `Ctrl+\` ([`TurnView::silence`], [`TurnView::silent`]). The view reads no
//! key for it: text typed meanwhile stays typeahead for the user's shell (until
//! `Ctrl+\`, which makes the terminal throw it away). Only `Ctrl+\`
//! opens an answer line ([`TurnView::manual`]), which goes as a manual answer. That line
//! is never shown as it is typed: nothing reported a prompt, so nothing tells whether
//! the command asks for a password, and the program's own echo still shows in its
//! output. `Ctrl+\` again closes the line unsent ([`TurnView::manual_cancelled`]).
//!
//! A call whose approval says it may wait for input at the terminal (`interactive`) and
//! that the user allowed with a key here keeps the keys typed while it runs
//! ([`Ask::Retain`]): the follow loop reads them, without echo, into a pending line that
//! is neither shown nor sent. When the call then reports a visible wait, that text
//! starts the answer line, shown unless the prompt looks secret (then a note gives how
//! many characters it starts with), and the user still presses Enter after the
//! question appears: an Enter typed before it is dropped. A hidden wait throws the
//! pending text away, and so does the call's end. After a wait
//! that ends without asking for a password the keys are kept again; after one that
//! asked for a password, or after a manual answer line that may have held one, they are
//! thrown away as before. Keys typed outside such a call stay typeahead for the user's
//! shell, or go to the input row.
//!
//! With the input row, a running call whose open last line of output (one without a
//! line break at its end) looks like a password
//! prompt (`efr_protocol::looks_secret`) holds the keys the same way until the daemon
//! reports its wait ([`Running::held`]): the daemon reports a wait only after a quiet
//! time, and a password typed meanwhile must never land in the row or go as a steer. A
//! new last line, or the call's end, lets them go, and the pending text is thrown away.
//!
//! Events change the view and collect committed output; they write no escape sequence.
//! [`TurnView::frame`] turns what changed into one write: the committed output since the
//! last frame, then the live zone, inside synchronized output. The follow loop decides
//! when a frame goes out (at most one per 16 ms, a question and the end at once), and
//! [`TurnView::tick`] draws the status row again ten times a second. A message's text
//! goes into its renderer at the pace of the frames (`message`), and the status row
//! (`status`) says what the turn does: waiting for the model, thinking, writing,
//! preparing a tool call or running one. The status row stands at column 2. While the
//! model reasons, the status row says `thinking` and no row shows the reasoning: a
//! phase of reasoning does not change the height of the live zone, and it leaves
//! nothing in the scrollback. With the input row, a blank row stands above the input
//! row. Drafts ([`TurnView::draft`]), the part of a running turn that the daemon sends
//! before it records it, merge with the persisted updates: a persisted update that
//! repeats text the drafts showed changes nothing. On a terminal the cursor hides while
//! the status row shows, and comes back for a question and at the end. A completed turn
//! ends with one muted line of its time and tokens, and a progress bar in the terminal's
//! tab (OSC 9;4) runs while the turn does, when the terminal draws one. A desktop notice
//! (OSC 777, `crate::notify`) goes with the frame when the follow loop says that a wait
//! of the user is old ([`TurnView::wait_noticed`]), and at the end of the last turn of
//! the view when that turn took at least `notify.after_secs` and no key came in the last
//! 10 s ([`TurnView::keyed`]); an interrupted turn sends none.
//!
//! The model's context shows as a gauge, `ctx 43%` in the colour of its level
//! (`format::context`): in the status row and in the running call's line, from the
//! newest `context` draft, and in the end-of-turn line, from the end event. While the
//! turn compacts the context (a `compacting` draft), the status row says `compacting
//! context`; each `conversation_compacted` of the turn ends that and leaves one muted
//! line in the scrollback, such as `context compacted (auto): 231k -> 24k tokens, kept
//! 3 turns, summary 3.2k`.
//!
//! What a call changed comes with its end: a file write's row names its file and its
//! counts, and the diff of the first edit of a file in the turn follows, cut to 4
//! changed lines when that saves 2 rows or more (`format::patch::layout`), a patch the
//! diff of each file that is new to the turn, and a shell call that changed files names
//! them on its row (`format::changes::call_fact`). A turn that changed files ends with one
//! line that counts them and names three, right before the line of its time and
//! tokens. Before both, however the turn ended, comes one muted line for
//! each file outside the project that runs code later and that the turn changed, such
//! as `changed ~/.zshrc; efr undo reverts it` (or, in an event from before the home
//! store, `changed ~/.zshrc; backup at <path>`), and for each file outside the roots
//! that efr could not copy, shown whole. An `auto` turn that `efr undo` can take back
//! says so in its line instead, also when it failed or was interrupted: `changed 4
//! files (+12 -3) in <project> and 2 in ~; efr undo reverts this turn`, then a line
//! `not covered: ...` for what no snapshot holds.
//!
//! In `auto`, a turn with a call that ran in the sandbox ends with one muted line that
//! says where the sandbox can write; the result of a failed call names no sandbox.
//! An approval for an exit shows the whole line of the call, what a "yes" allows and
//! why, the full-rights warning and every program word of a line that runs outside the
//! sandbox (with the untrusted mark for a program that the sandbox wrote), efr's own
//! facts and the model's reason, labelled as the model's. While the reviewer of `auto`
//! judges an exit, the status row says `reviewer checks   <line>`; its allow or refusal is
//! one muted line before the call's rows, and an unsure verdict is a row of the card
//! that follows. An exit question that offers an always rule (phase E) shows `a` with
//! the rule in its keys row; after an `a`, the row asks to confirm the rule
//! ([`TurnView::confirm_always`]). The line of what the rule became follows the answer,
//! and a call that a rule covered gets one muted line, as a reviewer's allow does. A
//! turn whose mode fell back says so at its start. When a call changed git settings
//! that run programs, the
//! quarantine question ([`Ask::Surface`]) asks whether to keep them, with its own
//! question id: it is not an approval of a call.
//!
//! The model's question (`ask_user`, [`Ask::Question`]) is its own card with one row
//! per option, and the view hides the row of its call: the card is the call. A digit
//! answers it, `t` opens an answer line in the card ([`TurnView::user_typing`]), and
//! Esc skips it. One line takes the place of the card at its end, such as `✓ answered ·
//! Postgres 16`, cut to one row.
//!
//! A command that a shell call left running in the hidden shell (`left`) belongs to the
//! conversation too: the call's block says that it still runs, its waits ask for an
//! answer line that takes the place of the input row at once and whose Ctrl+C stops the
//! command (`shell.interrupt`), and its end is a note. At the end of the last followed
//! turn one line names it; while it waits for an answer here, `efr` stays open with that
//! line ([`TurnView::lingers`]) until the wait ends or Esc leaves it.
//!
//! A background job belongs to the conversation, not to a turn: the end of a job, a
//! line that matched its `watch` pattern and a notice that did not start a turn show
//! while the view follows any turn of the conversation (`format::jobs`). A call that
//! starts a job says `(background)`, and the row under it names the job. A turn that a job
//! notice started is marked once. Ctrl+X asks whether to stop the newest running job
//! ([`TurnView::stop_question`]).
//!
//! Web search runs at the provider inside the model call (`web`): the status row says
//! `searching` while it runs, each search and each opened page leaves one row in the
//! order in which they started, the cited pages follow the answer, and the end line
//! counts the searches.
//!
//! Ctrl+B moves the running shell call of the followed turn to the background
//! ([`TurnView::background_call`]): efrd moves a call in the sandbox at once, and for a
//! call outside the sandbox it answers a preview, which the view asks about with one
//! key ([`TurnView::move_question`]). The empty input row names the key once such a
//! call has run for [`BACKGROUND_AFTER`]. A moved call's row says `moved to job j3`,
//! and the line of the job, from its `job_started`, follows it.

mod asking;
mod call;
mod calls;
mod ending;
mod fold;
mod input;
mod left;
mod message;
mod newest;
mod status;
mod waits;
mod web;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use efr_protocol::{
    ApprovedBy, CallId, ContextUse, Draft, DraftPart, EffectiveSettings, ErrorBody, Event,
    EventEnvelope, ExitInfo, FileChanges, InputWait, JobId, JudgeKind, Presence, QuestionId, Seq,
    ShellCommandEnd, TurnId, TurnInterruptResult, Verdict,
};
use efr_render::{RenderOptions, WidthMethod, display_width, render_trace};
use jiff::Timestamp;
use unicode_width::UnicodeWidthChar as _;

use crate::format::card::{self, Card, Footer};
use crate::format::changes::HomeChange;
use crate::format::fold::{Form, Proof, Talk, note_row, whole_note};
use crate::format::{self, Block, SHELL_TOOL, Spacing, Tone, jobs, sandbox};
use crate::keys::Key;
use crate::live::{Cursor, LiveZone, Tail, effective_width, rows_of};
use crate::notify::{self, Notices};
use crate::progress;
use crate::row::Action;
use crate::terminal::{Size, at_width};
use asking::{SentAnswer, UserQuestion};
use ending::{Ended, Ending};
use fold::Fold;
use input::{Input, Queued, user_message};
use left::Left;
use message::Message;
pub(crate) use message::plain_marks;
use newest::ToolInput;
use status::{Model, State, Status};
use waits::{HIDDEN_INPUT_SANDBOXED, echo_prefix, program, silence_hint};

pub(crate) use asking::{Approval, answered_rows, approval_card, decision_words, expired_words};
pub(crate) use call::{
    Call, Edit as CallEdit, EndFlags, LastLines, Outcome, Refusal, deleted as call_deleted,
    diff as call_diff, output_lines, stopped_changes,
};
pub(crate) use status::{TICK, spinner};

/// Hides the cursor while the status row shows.
const HIDE_CURSOR: &str = "\x1b[?25l";

/// Shows the cursor again.
const SHOW_CURSOR: &str = "\x1b[?25h";

/// The bell, once when a question card shows (`render.bell`).
const BELL: char = '\x07';

/// Turns bracketed paste on while the input row shows: a pasted newline never sends.
const PASTE_ON: &str = "\x1b[?2004h";

/// Turns bracketed paste off again.
const PASTE_OFF: &str = "\x1b[?2004l";

/// How the row under an interrupted turn starts when the interrupt sent the unread
/// steers again as a new prompt: `your steer "use TurnState" goes again as a new
/// prompt` (TM-Endings 20, `format::ending::resent_row`). Tests look for it.
#[cfg(test)]
const RESENT: &str = "your steer";

/// The note when the followed prompt was taken back before it ran.
const WITHDRAWN: &str = "the prompt was taken back before it ran";

/// What starts the title of an approval of the turn that the followed one waits
/// behind.
const BLOCKING: &str = "the running turn asks: ";

/// How long a shell call runs before the empty input row names Ctrl+B: a short call
/// ends before anyone could move it, so the hint would only flash.
pub(crate) const BACKGROUND_AFTER: Duration = Duration::from_secs(2);

/// The answer line when the call ended while its move question waited.
const MOVE_ENDED: &str = "the command ended; nothing moved";

/// The answer line when the call began to wait for input while its move question
/// waited: a call that waits for input cannot move.
const MOVE_WAITS: &str = "the command waits for input; nothing moved";

/// How a turn ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum TurnEnd {
    /// It finished normally.
    Completed,
    /// It failed with this error.
    Failed(ErrorBody),
    /// Someone interrupted it.
    Interrupted,
    /// The daemon cancelled it at a restart.
    Cancelled,
    /// Its prompt was taken back before it started (`prompt_withdrawn`).
    Withdrawn,
}

/// What one input to the view produced.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Step {
    /// Text for stdout when it is not a terminal; on a terminal, [`TurnView::frame`]
    /// writes it.
    pub(crate) out: String,
    /// Text for stderr.
    pub(crate) err: String,
    /// Something to ask the user: read keys for it.
    pub(crate) ask: Option<Ask>,
    /// What was asked is settled elsewhere or no longer waits; stop reading keys.
    pub(crate) settled: bool,
    /// The turn ended.
    pub(crate) end: Option<TurnEnd>,
}

/// The step of `first` and then of `then`: the text of both, and what the later one
/// asks or ends.
fn joined(mut first: Step, then: Step) -> Step {
    first.out.push_str(&then.out);
    first.err.push_str(&then.err);
    first.ask = then.ask.or(first.ask);
    first.settled |= then.settled;
    first.end = then.end.or(first.end);
    first
}

/// How an answer line is read and sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnswerKind {
    /// The terminal's echo is off: never shown, sent as a hidden answer.
    Hidden,
    /// Shown as it is typed, sent as a visible answer.
    Visible,
    /// A visible wait whose prompt looks like a password prompt behind a relay: not
    /// shown, but sent as a visible answer, the kind the daemon reported.
    Masked,
    /// A line the user asked for with `Ctrl+\` while the command reported no wait: not
    /// shown, because it may be a password, and sent as a visible, manual answer.
    Manual,
}

impl AnswerKind {
    /// True when what is typed is shown as it is typed.
    pub(crate) fn shown(self) -> bool {
        self == AnswerKind::Visible
    }

    /// True when the answer goes as a hidden one.
    pub(crate) fn hidden(self) -> bool {
        self == AnswerKind::Hidden
    }

    /// True when the answer goes as a manual one, without a reported wait.
    pub(crate) fn manual(self) -> bool {
        self == AnswerKind::Manual
    }

    /// True when what is typed may be a password: until the call completes, keys typed
    /// while it asks nothing are read and thrown away.
    fn guards(self) -> bool {
        matches!(self, AnswerKind::Hidden | AnswerKind::Masked)
    }

    /// The answer line under the prompt of a command whose first program is `program`,
    /// as pieces: `? the command waits for input  enter answers · ctrl+c stops the
    /// command` (TM-Live 21-23).
    fn line(self, program: Option<&str>, glyphs: &efr_render::Glyphs) -> Vec<(String, Tone)> {
        waits::answer_line(self, program, glyphs)
    }
}

/// What the user is asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ask {
    /// An approval, answered with one key.
    Approval(CallId),
    /// A line for the running call `call_id`, whose command waits for input, read and
    /// sent as `kind` says.
    Input { call_id: CallId, kind: AnswerKind },
    /// Nothing to answer now, but keep reading keys and throw them away until call
    /// `call_id` completes. It asked for a hidden answer, or a manual one of a call that
    /// kept its keys, and may ask again, as `sudo` does after a wrong password, and a
    /// password typed again meanwhile must neither show nor stay queued for the user's
    /// shell.
    Discard(CallId),
    /// Nothing to answer now, but keep reading keys into a pending line for call
    /// `call_id`, which the user approved here as one that may wait for input: a
    /// visible wait of the call starts its answer line with them. Keys already queued
    /// stay, because they were typed for the call.
    Retain(CallId),
    /// The quarantine question, answered with one key: `y` keeps the change, `n` leaves
    /// it in quarantine.
    Surface(QuestionId),
    /// The question of the stop key, answered with one key: `y` stops the job that the
    /// view asks about ([`TurnView::stop_answered`]), `n` lets it run.
    StopJob,
    /// The question of the background key about call `call_id`, which runs outside the
    /// sandbox, answered with one key: `y` moves it with the preview's `token`
    /// ([`TurnView::move_answered`]), `n` leaves it in the turn.
    Move { call_id: CallId, token: u64 },
    /// The model's question, with this many options: a digit answers it, `t` opens its
    /// answer line ([`TurnView::user_typing`]), Esc skips it.
    Question { question_id: QuestionId, options: u8 },
}

/// A wait of the user ([`TurnView::user_wait`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct UserWait(Waits);

/// What a wait of the user is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waits {
    /// A card, with what it asks about when it shows.
    Card(Option<About>),
    /// The answer line of a call.
    Line(CallId),
}

/// What a question on the screen asks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum About {
    Approval(CallId),
    Surface(QuestionId),
    StopJob,
    Move,
    /// The model's question.
    User(QuestionId),
}

/// The question on a terminal, as a card in the live zone until it is answered.
#[derive(Debug)]
struct Shown {
    card: Card,
    about: About,
    footer: Footer,
    /// A frame showed the card, with its bell when `render.bell` is on.
    rung: bool,
    /// The card is in the scrollback, because it did not fit on the screen; only its
    /// keys stay in the live zone.
    committed: bool,
    /// The card as the live zone showed it last. Each frame shows the card, and most
    /// frames change neither the options nor the footer. In a box, so the view stays
    /// small in the futures that hold it.
    rendered: RefCell<Option<Box<Rendered>>>,
}

/// A card as the live zone showed it, with the options and the footer that it was
/// rendered with (none while the footer is the tail).
#[derive(Debug)]
struct Rendered {
    at: RenderOptions,
    footer: Option<Footer>,
    text: String,
}

impl Shown {
    fn new(card: Card, about: About, footer: Footer) -> Shown {
        Shown { card, about, footer, rung: false, committed: false, rendered: RefCell::new(None) }
    }

    /// The same question with `card` and `footer`, such as the card of the model's
    /// question when its answer line opens or closes: the next frame renders it again.
    fn set(&mut self, card: Card, footer: Footer) {
        self.card = card;
        self.footer = footer;
        *self.rendered.get_mut() = None;
    }

    /// The open answer line shows `text`. Only the tail changes: the card keeps its
    /// rendered rows. False when the footer is not the open answer line.
    fn type_text(&mut self, text: &str) -> bool {
        let Footer::Typing(typed) = &mut self.footer else {
            return false;
        };
        typed.clear();
        typed.push_str(text);
        true
    }

    /// The footer that the card renders: none while it is the tail.
    fn card_footer(&self) -> Option<&Footer> {
        (!self.typing()).then_some(&self.footer)
    }

    /// True while the footer is the open answer line of the model's question, which is
    /// the tail of the live zone ([`typing_tail`](Self::typing_tail)), not a part of
    /// the card.
    fn typing(&self) -> bool {
        matches!(self.footer, Footer::Typing(_))
    }

    /// The open answer line as the tail of the live zone: its rows (the text, the keys,
    /// the hint), with the cursor at the end of the typed text, where the next key goes
    /// (TM-Questions 0.0.12, frame 3). `None` for any other footer.
    fn typing_tail(&self, options: &RenderOptions) -> Option<Tail> {
        let Footer::Typing(text) = &self.footer else {
            return None;
        };
        let (text, typed) = card::typing_row(text, options);
        let rows = text.get(..typed).unwrap_or_default();
        let line = rows.matches('\n').count().saturating_sub(1);
        let last = rows.strip_suffix('\n').unwrap_or(rows).rsplit('\n').next().unwrap_or_default();
        // NOTE: after a full row the cursor waits on its last column.
        let column = display_width(last, options.width_method())
            .min(usize::from(options.width()).saturating_sub(1));
        Some(Tail { text, cursor: Some(Cursor { line, column }) })
    }

    /// Adds the card with its footer at `options` to `out`, without the footer while it
    /// is the tail. It is rendered again only when the options or the footer that the
    /// card renders changed, so a key in the answer line renders no card.
    fn push_card(&self, out: &mut String, options: &RenderOptions) {
        let mut rendered = self.rendered.borrow_mut();
        let footer = self.card_footer();
        match rendered.as_deref() {
            Some(shown) if shown.at == *options && shown.footer.as_ref() == footer => {
                out.push_str(&shown.text);
            }
            _ => {
                let text = self.card.render(footer, options);
                out.push_str(&text);
                let at = options.clone();
                *rendered = Some(Box::new(Rendered { at, footer: footer.cloned(), text }));
            }
        }
    }
}

/// What the slices of the terminal look keep beside the view's own fields. NOTE: in one
/// box, so a view that follows a turn keeps the future of `efr send` small.
#[derive(Debug, Default)]
struct Kept {
    /// The calls that fold into one row (`fold`).
    fold: Fold,
    /// The facts of the turn that decide which of its calls fold (`format::fold`).
    proof: Proof,
    /// The tool calls of the turn so far.
    calls: usize,
    /// The blocks that came while the text of the model was held (rule 4 of
    /// `format::fold::Talk`): they are written after the text got its form, a block of a
    /// known kind with the blank rows that it takes after that form.
    after_held: Vec<(Option<Block>, String)>,
    /// The rows of the jobs that came while text of the model shows, held or streaming:
    /// they stand after the whole text, never inside it (M3 of r017 slice 2).
    after_answer: Vec<String>,
    /// The model writes the input of a work tool while its text is held: the live zone
    /// shows the text in the form of a lane note.
    noting: bool,
    /// The files whose diff a call of the turn showed: a later edit of one shows its
    /// row only (`call::diff`).
    edited: HashSet<String>,
    /// The model of the turn, for the status row.
    model: Option<Model>,
    /// The question shown last, for the rows that take its place.
    asked: Option<asking::Asked>,
    /// An `a` answer to the approval of a call, on a terminal, while it waits for the
    /// line of what the rule became: the two make one answer row. It holds the muted
    /// words of the answer row, such as `phone`.
    held: Option<(CallId, Option<String>)>,
    /// The user's directory of the turn, from its start: the path of a file tool's call
    /// below it shows relative to it.
    cwd: Option<PathBuf>,
    /// The steps of web search of the turn and its report (`web`).
    web: web::Web,
    /// Refused calls whose `!` row of the reviewer or of the floor named their line:
    /// they get no row of their own (TM-Calls 24, 25, 26).
    lined: HashSet<CallId>,
    /// Running calls that the reviewer or efr's floor refused, with the words after
    /// `refused · ` on their row (`format::sandbox::refusal_words`).
    refusals: HashMap<CallId, String>,
    /// The directory of the files behind the link of a long command in the full form
    /// (D15): `None` when no file link goes out.
    links: Option<PathBuf>,
    /// The commands that the full form put behind a link and whose file the follow
    /// loop did not write yet ([`TurnView::take_call_files`]).
    files: Vec<(CallId, String)>,
}

/// The tool call whose output is arriving now.
#[derive(Debug)]
struct Running {
    call_id: CallId,
    /// The last line of its output with text in it.
    tail: String,
    /// The last lines of its output with text in them, at most `call::TAIL_LINES`.
    lines: Vec<String>,
    /// What its command waits for, as the daemon said last.
    wait: InputWait,
    /// The answer the user is being asked for now, if any.
    asking: Option<AnswerKind>,
    /// It asked for an answer that may be a password and still runs: keys are read and
    /// thrown away while it asks nothing.
    guarding: bool,
    /// Its last line of output looks like a password prompt and no wait was reported
    /// yet: with the input row, the keys wait in a line that is never shown or sent
    /// ([`Ask::Retain`]), so a password typed now never lands in the row.
    held: bool,
    /// What the user typed so far, for a visible answer only.
    typed: String,
    /// A call of the followed turn that takes a manual input, which may offer `Ctrl+\`
    /// when it is silent.
    takes_manual: bool,
    /// Changes whenever the call shows a sign of life: output, a wait, an answer. The
    /// follow loop times the silence from the last change.
    activity: u64,
    /// The line that offers `Ctrl+\` is shown.
    hinted: bool,
}

impl Running {
    fn new(call_id: CallId) -> Running {
        Running {
            call_id,
            tail: String::new(),
            lines: Vec::new(),
            wait: InputWait::None,
            asking: None,
            guarding: false,
            held: false,
            typed: String::new(),
            takes_manual: false,
            activity: 0,
            hinted: false,
        }
    }

    /// True while keys are read for it, to answer, to hold or to throw away.
    fn reads_keys(&self) -> bool {
        self.asking.is_some() || self.guarding || self.held
    }

    /// The call shows a sign of life: its silence starts again, and the line that
    /// offers `Ctrl+\` goes.
    fn stirred(&mut self) {
        self.activity = self.activity.wrapping_add(1);
        self.hinted = false;
    }

    /// True when the call takes a manual input, waits for nothing the daemon reported
    /// and nothing reads keys for it.
    fn quiet(&self) -> bool {
        // NOTE: keys held for a prompt that looks like a password prompt still let the
        // user type a manual answer for it.
        self.takes_manual && self.wait == InputWait::None && self.asking.is_none() && !self.guarding
    }
}

/// What `config.toml` switches in the look of a turn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Look {
    /// The spinner turns and a band moves over the state (`render.motion`).
    pub(crate) motion: bool,
    /// A muted line ends each completed turn (`render.turn_summary`).
    pub(crate) summary: bool,
    /// The progress bar of the terminal's tab shows while the turn runs
    /// (`render.progress`, already checked against the terminal).
    pub(crate) progress: bool,
    /// One BEL with the frame that first shows a question card (`render.bell`).
    pub(crate) bell: bool,
    /// Each call shows in full when it ends and nothing folds (`render.calls =
    /// "full"`): Ctrl+O does nothing, and a lane note shows whole.
    pub(crate) full: bool,
}

impl Look {
    /// The look that `render` sets, with the progress bar when `progress` (already
    /// checked against the terminal). `render.diff_lines` and `render.diff_lines_long`
    /// have no effect: the cut rule of a diff is fixed (`format::patch::layout`).
    pub(crate) fn of(render: &efr_config::RenderSettings, progress: bool) -> Look {
        Look {
            motion: render.motion,
            summary: render.turn_summary,
            progress,
            bell: render.bell,
            full: render.calls == efr_config::CallsView::Full,
        }
    }
}

/// What a call changed in the files of the turn's roots, from its
/// `tool_call_completed`.
#[derive(Debug, Clone, Copy, Default)]
struct Changed<'a> {
    changes: Option<&'a FileChanges>,
    /// The unified diff of a file tool's write.
    diff: Option<&'a str>,
}

/// What efrd's preview of a move to the background says, for the question of the
/// background key.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Preview<'a> {
    /// What `confirm` sends back after a `y`.
    pub(crate) token: u64,
    /// The command line of the call.
    pub(crate) command: &'a str,
    /// The time limit of the job, in minutes.
    pub(crate) max_minutes: u32,
    /// The exits of the job decision.
    pub(crate) exits: &'a [ExitInfo],
}

/// The wait of a command left running in the hidden shell, from its event.
struct Wait<'a> {
    input: InputWait,
    looks_secret: bool,
    prompt: &'a str,
}

/// What a view keeps of background jobs.
#[derive(Debug, Default)]
struct Jobs {
    /// The line of each job that a call of this turn started (`job_started`), with the
    /// job, for the call's block when it ends.
    lines: HashMap<CallId, (JobId, String)>,
    /// The rows of the job events (`format::jobs::event_rows`) of a job whose start call
    /// has not ended, by that call: they follow the call's block, so the end of a quick
    /// job never stands above the row of the call that started it.
    held: HashMap<CallId, Vec<String>>,
    /// The turns that a job notice started, whose head row showed.
    woken: HashSet<TurnId>,
    /// The turn that job notices start now, with the jobs of its notices so far: its
    /// head row names them all, so it waits for the first event after the notices,
    /// which efrd sends in one batch before `turn_started`.
    waking: Option<(TurnId, Vec<JobId>)>,
    /// The job that the question of the stop key asks about, while it waits for a key.
    stopping: Option<JobId>,
    /// The call that the question of the background key asks about, while it waits for
    /// a key.
    moving: Option<CallId>,
    /// The calls of this turn that the user moved to a job, with the job.
    moved: HashMap<CallId, JobId>,
}

/// The state of one followed turn on the screen.
#[derive(Debug)]
pub(crate) struct TurnView {
    turn: TurnId,
    /// The options for the turn; the width is replaced by the screen's at each use.
    options: RenderOptions,
    message: Option<Message>,
    /// Messages with a smaller index are complete.
    next_index: u32,
    /// The input of the tool call that the status row shows while the model writes it,
    /// for the newest words at the end of the row. In a box, so the view stays small in
    /// the futures that hold it.
    tool_input: Option<Box<ToolInput>>,
    tools: HashMap<CallId, String>,
    live: LiveZone,
    spacing: Spacing,
    /// The blocks on stderr when stdout is not a terminal.
    err_spacing: Spacing,
    /// The question on a terminal's screen.
    question: Option<Shown>,
    /// The size of the screen at the last event or frame.
    size: Size,
    /// Raw markdown messages written so far, to separate them by a blank line.
    raw_messages: u32,
    /// The approval waiting for a key.
    asking: Option<CallId>,
    /// The rule that an `a` answer to the approval [`asking`](Self::asking) saves, in
    /// words and safe to print, when its question offers one (phase E).
    offered: Option<String>,
    /// The call whose question got an `a` answer, until the line of what it saved: when
    /// stdout is not a terminal, the first rows of the call wait for that line, as they
    /// wait for an answer.
    saving: Option<CallId>,
    /// The approval that this client answered, whose resolution needs no second note.
    answered: Option<CallId>,
    /// What the live slice keeps of the model, the question shown last and an answer
    /// that waits.
    // NOTE: boxed, so a view that follows a turn keeps the future of `efr send` small.
    kept: Box<Kept>,
    /// The turn waits behind another one and has not started.
    queued: bool,
    /// The other turn's approvals shown while this one waited.
    blocking: HashSet<CallId>,
    /// Calls whose approval was denied or expired: a note said so already, so their
    /// failed end needs no second one.
    refused: HashSet<CallId>,
    /// The tool call that runs, once its output or an input wait arrived.
    running: Option<Running>,
    /// The tool call of this turn from its start to its end, whose line shows in the
    /// live zone while it runs, on a terminal.
    call: Option<Call>,
    /// When stdout is not a terminal: stderr's last line is the echo of a visible answer
    /// (`> ` and what is typed), without its newline.
    echo_line: bool,
    /// Approvals asked for calls that may wait for input at the terminal.
    interactive: HashSet<CallId>,
    /// The call that the user allowed here as one that may wait for input, while it
    /// runs: its keys are kept for it whenever nothing else reads them.
    retained: Option<CallId>,
    /// Calls whose approval said that they may wait for input at the terminal, such as
    /// for a password: when one is left running in the hidden shell, the keys wait for
    /// its first wait.
    flagged: HashSet<CallId>,
    /// The command that a shell call left running in the conversation's hidden shell,
    /// until it ends.
    // NOTE: boxed, so a view that follows a turn keeps the future of `efr send` small.
    left: Option<Box<Left>>,
    /// The home directory, which the sandbox's lines print as `~`.
    home: Option<PathBuf>,
    /// The conversation's `$SCRATCH`, which the row of a file tool prints as
    /// `$SCRATCH/`.
    scratch: Option<format::ScratchDir>,
    /// The scope of the prompt, such as `app` or `⌂ ~/notes`, at the end of the status
    /// row (DV52).
    scope: Option<String>,
    /// The user's prompt has efr's corner, which shows the scope and the permission
    /// mode on the prompt line. The status row and the row of a running call then show
    /// neither the scope nor `full`: they would only say it again.
    corner: bool,
    /// The turn runs in a registered project, which its sandbox can write.
    in_project: bool,
    /// A call of this turn runs in the sandbox: the end of the turn says where it can
    /// write.
    traced: bool,
    /// A contained call of this turn had the network view: the end of the turn says so.
    traced_net_view: bool,
    /// The most network that a contained call of this turn had (efr's proxy, also for a
    /// job's start, or the whole network): the end of the turn says so.
    traced_network: sandbox::TraceNetwork,
    /// Calls that run in the sandbox, whose failure says so, each with its views of the
    /// host and whether it has the whole network (`Grant::OpenNetwork`).
    contained: HashMap<CallId, sandbox::Launched>,
    /// The exit of each call, for the lines of its approval and of the reviewer.
    exits: HashMap<CallId, sandbox::Requested>,
    /// The row of what the reviewer thought of a call's exit before it handed the
    /// question over, for the card when the question does not carry it.
    reviewed: HashMap<CallId, String>,
    /// The command of each shell call, whose approval shows each of its lines.
    commands: HashMap<CallId, String>,
    /// efr counts the user away from the conversation (`presence_changed`): the status
    /// row says so, and so does the card of a question, which waits only a short time.
    away: bool,
    /// A turn of another terminal runs at the place of this turn (`turns.tsv`, D8): the
    /// status row says so.
    another_turn: bool,
    /// What the lines at the end of the turn name, gathered while it runs.
    // NOTE: boxed, so a view that follows a turn keeps the future of `efr send` small.
    ending: Box<Ending>,
    /// What the turn changed and what `efr undo` can take back of it, from its end
    /// event, for the lines before the end.
    // NOTE: boxed, so a view that follows a turn keeps the future of `efr send` small.
    end_facts: Option<Box<Ended>>,
    /// The quarantine question waiting for a key.
    surface: Option<QuestionId>,
    /// The quarantine question that this client answered, whose answer needs no second
    /// note.
    surface_answered: Option<QuestionId>,
    /// Every quarantine question shown, of this turn or of the turn it waits behind.
    surfaces: HashSet<QuestionId>,
    /// The model's question on the screen, of this turn or of the turn it waits
    /// behind.
    user_question: Option<Box<UserQuestion>>,
    /// The answer of this client to the model's question, whose end needs no second
    /// line when efrd took it.
    user_answered: Option<Box<SentAnswer>>,
    /// What the view keeps of background jobs.
    // NOTE: boxed, so a view that follows a turn keeps the future of `efr send` small.
    jobs: Box<Jobs>,
    /// What `config.toml` switches.
    look: Look,
    /// The desktop notices; `None` when none goes out (`notify.terminal`).
    // NOTE: boxed, as `jobs`, so a view that follows a turn keeps the future of
    // `efr send` small.
    notices: Option<Box<Notices>>,
    /// The body of a desktop notice that goes with the next frame.
    notice: Option<Box<str>>,
    /// On a terminal: the committed output since the last frame.
    pending: String,
    /// Something changed since the last frame.
    dirty: bool,
    /// The view erased its live zone for a stop of its own ([`suspend`](Self::suspend))
    /// and the process did not run on since (SIGCONT, [`continued`](Self::continued)).
    suspended: bool,
    /// The status row, once the follow loop started the view on a terminal.
    status: Option<Status>,
    /// The turn ended or the view was closed: the live zone and the status row are gone.
    ended: bool,
    /// The progress bar's sequence for the end: cleared, or failed.
    end_progress: Option<&'static str>,
    /// The progress bar's sequence sent last.
    progress_sent: Option<&'static str>,
    /// The cursor is hidden.
    cursor_hidden: bool,
    /// The daemon's time of the event that is being taken, and of the turn's start.
    event_at: Option<Timestamp>,
    started_at: Option<Timestamp>,
    /// The end of the call that an interrupt stopped (`interrupted`), with its time: its
    /// row waits for the end of the turn, whose `stopped_call` says what the call
    /// changed (D27 of plan r017 slice 2).
    stopped: Option<Box<(Event, Option<Timestamp>)>>,
    /// The sequence number of the newest event of this turn that ends what a draft
    /// shows ([`ends_drafts`]); a draft made before it is old. Other events, such as a
    /// steer that the conversation records and not the turn, move nothing: the drafts
    /// after them still name the turn's own last event.
    draft_boundary: Option<Seq>,
    /// The sequence number of the event that is being taken.
    event_seq: Option<Seq>,
    /// The input row, on a terminal whose keys the follow loop reads for it.
    input: Option<Input>,
    /// The steers of another client that no model call read yet, by their
    /// `turn_steered`: the note of each stands where the model read it
    /// (`steering_delivered`), so a steer sent while a call ran stands after its row.
    others_steers: Vec<(Seq, String)>,
    /// This view asked to interrupt the followed turn (Esc).
    interrupting: bool,
    /// The interrupt of this view sent its unread steers again: the note that says so
    /// waits for the end of the followed turn, so that it comes after what the turn
    /// still shows, such as the call that the interrupt stopped.
    resent_note: bool,
}

impl TurnView {
    /// A view of turn `turn` rendered with `options`.
    pub(crate) fn new(turn: TurnId, options: RenderOptions) -> TurnView {
        // NOTE: the calls fold until `with_look` says `render.calls = "full"`.
        let proof = Proof::new(options.is_terminal(), true);
        TurnView {
            turn,
            live: live_zone(options.width_method()),
            options,
            message: None,
            next_index: 0,
            tool_input: None,
            tools: HashMap::new(),
            // NOTE: on a terminal one blank line stands under the prompt line.
            spacing: Spacing::under_prompt(),
            err_spacing: Spacing::default(),
            question: None,
            size: Size::default(),
            raw_messages: 0,
            asking: None,
            offered: None,
            saving: None,
            answered: None,
            kept: Box::new(Kept { proof, ..Kept::default() }),
            queued: false,
            blocking: HashSet::new(),
            refused: HashSet::new(),
            running: None,
            call: None,
            echo_line: false,
            interactive: HashSet::new(),
            retained: None,
            flagged: HashSet::new(),
            left: None,
            home: None,
            scratch: None,
            scope: None,
            corner: false,
            in_project: false,
            traced: false,
            traced_net_view: false,
            traced_network: sandbox::TraceNetwork::None,
            contained: HashMap::new(),
            exits: HashMap::new(),
            reviewed: HashMap::new(),
            commands: HashMap::new(),
            away: false,
            another_turn: false,
            ending: Box::default(),
            end_facts: None,
            surface: None,
            surface_answered: None,
            surfaces: HashSet::new(),
            user_question: None,
            user_answered: None,
            jobs: Box::default(),
            look: Look::default(),
            notices: None,
            notice: None,
            pending: String::new(),
            dirty: false,
            suspended: false,
            status: None,
            ended: false,
            end_progress: None,
            progress_sent: None,
            cursor_hidden: false,
            event_at: None,
            started_at: None,
            stopped: None,
            draft_boundary: None,
            event_seq: None,
            input: None,
            others_steers: Vec::new(),
            interrupting: false,
            resent_note: false,
        }
    }

    /// The same view with frames that write only what changed, as outside the tests.
    #[cfg(test)]
    pub(crate) fn writing_changes(mut self) -> TurnView {
        self.live = LiveZone::new(self.options.width_method());
        self
    }

    /// The same view with `look`.
    pub(crate) fn with_look(mut self, look: Look) -> TurnView {
        self.look = look;
        self.kept.proof = Proof::new(self.options.is_terminal(), !look.full);
        self
    }

    /// The same view with the desktop notices of `notices` (`None`: none goes out).
    pub(crate) fn with_notices(mut self, notices: Option<Notices>) -> TurnView {
        self.notices = notices.map(Box::new);
        self
    }

    /// The same view with the input row, on a terminal: the follow loop reads its keys.
    pub(crate) fn with_input(mut self) -> TurnView {
        if self.terminal() {
            self.input = Some(Input::default());
        }
        self
    }

    /// The turn that the view follows now. It changes when the turn ends and a prompt
    /// that this view queued runs next.
    pub(crate) fn turn(&self) -> TurnId {
        self.turn
    }

    /// True while the input row can take keys: it exists and the view did not end.
    pub(crate) fn has_row(&self) -> bool {
        self.input.is_some() && !self.ended
    }

    /// Keys come to the input row (`shown`), or something else takes them meanwhile:
    /// a question or an answer line. The row hides then and keeps its text.
    pub(crate) fn show_row(&mut self, shown: bool) {
        if let Some(input) = &mut self.input
            && input.shown != shown
        {
            input.shown = shown;
            self.dirty = true;
        }
    }

    /// Takes a key for the input row and says what it asks for.
    pub(crate) fn row_key(&mut self, key: Key) -> Action {
        let Some(input) = &mut self.input else {
            return Action::None;
        };
        let action = input.line.key(key);
        if action == Action::Edited {
            self.dirty = true;
        }
        action
    }

    /// True while a bracketed paste into the input row has started and not ended.
    pub(crate) fn row_pasting(&self) -> bool {
        self.input.as_ref().is_some_and(|input| input.line.pasting())
    }

    /// The keys come back to the input row after a question: an escape sequence that
    /// was cut by the question is dropped, and a paste goes on.
    pub(crate) fn row_resumed(&mut self) {
        if let Some(input) = &mut self.input {
            input.line.drop_partial();
        }
    }

    /// Ends a paste into the input row whose end did not come in time.
    pub(crate) fn row_end_paste(&mut self) {
        if let Some(input) = &mut self.input {
            input.line.end_paste();
            self.dirty = true;
        }
    }

    /// The text of the input row; empty without one.
    pub(crate) fn row_text(&self) -> &str {
        self.input.as_ref().map_or("", |input| input.line.text())
    }

    /// True when the input row holds text that is not blank, which Enter and Tab send.
    pub(crate) fn row_ready(&self) -> bool {
        self.input.as_ref().is_some_and(|input| !input.line.is_blank())
    }

    /// Takes the text of the input row and leaves it empty.
    pub(crate) fn row_take(&mut self) -> String {
        self.dirty = true;
        self.input.as_mut().map(|input| input.line.take()).unwrap_or_default()
    }

    /// Clears the input row; true when it held text.
    pub(crate) fn row_clear(&mut self) -> bool {
        let cleared = self.input.as_mut().is_some_and(|input| input.line.clear());
        self.dirty |= cleared;
        cleared
    }

    /// Puts `text` into the input row after its text, on a line of its own.
    pub(crate) fn row_append(&mut self, text: &str) {
        if let Some(input) = &mut self.input {
            input.line.append(text);
            self.dirty = true;
        }
    }

    /// The daemon recorded `text` as steer `seq` of this view: it waits for a model call
    /// to read it.
    pub(crate) fn steered(&mut self, seq: Seq, text: String) {
        if let Some(input) = &mut self.input {
            input.steered(seq, text);
            self.dirty = true;
        }
    }

    /// The daemon queued `text` as the prompt of `turn` for this view. `late` for a
    /// steer that came after its turn stopped reading steers.
    pub(crate) fn queued_prompt(&mut self, turn: TurnId, text: String, late: bool) {
        if let Some(input) = &mut self.input {
            input.queued(turn, text, late);
            self.dirty = true;
        }
    }

    /// The unread steers of this view, by sequence number.
    pub(crate) fn unread_steers(&self) -> Vec<Seq> {
        self.input.as_ref().map(Input::unread).unwrap_or_default()
    }

    /// The prompts that this view queued and that did not start, in queue order.
    pub(crate) fn queued_turns(&self) -> Vec<TurnId> {
        self.input.as_ref().map(Input::queued_turns).unwrap_or_default()
    }

    /// The newest prompt that this view queued and that did not start.
    pub(crate) fn newest_queued(&self) -> Option<TurnId> {
        self.input.as_ref().and_then(Input::newest)
    }

    /// The prompt of `turn` left the queue: it started, or someone took it back. Its
    /// text stays where it is.
    pub(crate) fn drop_queued(&mut self, turn: TurnId) {
        if let Some(input) = &mut self.input
            && input.remove(turn).is_some()
        {
            self.dirty = true;
        }
    }

    /// The prompt of `turn`, which this view queued, was taken back with `text`: it
    /// leaves the list, and its text comes into the input row after the text there.
    pub(crate) fn withdrawn(&mut self, turn: TurnId, text: &str) {
        self.drop_queued(turn);
        self.row_append(text);
    }

    /// What an interrupt from the input row (Esc) did: the prompts it took back come
    /// into the row, and the unread steers that it sent again are now a prompt that
    /// runs next, which this view follows, with a note that says so. The note comes
    /// at the end of the interrupted turn, after the call that the interrupt stopped;
    /// when that turn already ended, it comes now.
    pub(crate) fn interrupt_result(&mut self, result: &TurnInterruptResult, size: Size) -> Step {
        let following = result.turn_id == self.turn && !self.ended;
        // The interrupt is this view's own: its request needs no note.
        if following {
            self.interrupting = true;
        }
        for withdrawn in &result.withdrawn {
            self.withdrawn(withdrawn.turn_id, &withdrawn.text);
        }
        let Some(resent) = &result.resent else {
            return self.commit(String::new());
        };
        if let Some(input) = &mut self.input {
            input.resent(resent.turn_id, &resent.steers);
        }
        if following {
            self.resent_note = true;
            return self.commit(String::new());
        }
        self.resent_late(size)
    }

    /// The connection to the daemon ended for good: the prompt that the view follows
    /// and that did not start, the steers that no model call read and the prompts that
    /// this view queued come back into the input row, oldest first, because nothing
    /// says whether they will run. True when any came back.
    pub(crate) fn give_back_pending(&mut self) -> bool {
        let queued = self.queued;
        let Some(input) = &mut self.input else {
            return false;
        };
        let mut texts: Vec<String> = Vec::new();
        if queued {
            texts.extend(input.prompt.take());
        }
        texts.extend(input.take_unread());
        while let Some(prompt) = input.next() {
            texts.push(prompt.text);
        }
        for text in &texts {
            input.line.append(text);
        }
        self.dirty = true;
        !texts.is_empty()
    }

    /// What an interrupt with Ctrl+C took back: the steers and the prompts that the
    /// daemon names come into the input row, in that order, and leave the lists. A
    /// steer that it does not name stays unread: a model call read it, or it stays
    /// part of the turn, so it does not come back.
    pub(crate) fn taken_back(&mut self, result: &TurnInterruptResult) {
        // NOTE: the interrupt is this view's own: its request needs no note while the
        // view follows the turn to its end.
        let following = result.turn_id == self.turn && !self.ended;
        if following {
            self.interrupting = true;
        }
        if let Some(input) = &mut self.input {
            let seqs: Vec<Seq> = result.withdrawn_steers.iter().map(|steer| steer.seq).collect();
            input.delivered(&seqs);
            for steer in &result.withdrawn_steers {
                input.line.append(&steer.text);
            }
            // NOTE: the end of the turn gives back the steers that are still unread;
            // those that the daemon did not name were read, so they leave the list.
            if following {
                input.take_unread();
            }
            self.dirty = true;
        }
        for withdrawn in &result.withdrawn {
            self.withdrawn(withdrawn.turn_id, &withdrawn.text);
        }
    }

    /// Starts the status row, on a terminal: the prompt's line was just sent, and the
    /// row shows from the next frame until the turn ends.
    pub(crate) fn start(&mut self) {
        if self.terminal() && self.status.is_none() {
            let mut status = Status::new(self.look.motion);
            if self.queued {
                status.set(State::Queued);
            }
            status.set_away(self.away);
            status.set_another_turn(self.another_turn);
            status.set_scope(self.shown_scope());
            status.set_model(self.kept.model.clone());
            self.status = Some(status);
            self.dirty = true;
        }
    }

    /// A turn of another terminal runs at the place of this turn, or none: the status
    /// row says so with a note (LN7-Status).
    pub(crate) fn set_another_turn(&mut self, another: bool) {
        self.another_turn = another;
        if let Some(status) = &mut self.status {
            status.set_another_turn(another);
            self.dirty = true;
        }
    }

    /// The same view, whose status row ends with the scope of the prompt, such as `app`
    /// or `⌂ ~/notes`.
    pub(crate) fn with_scope(mut self, scope: Option<String>) -> TurnView {
        self.scope = scope;
        self
    }

    /// The same view for a prompt whose line has efr's corner when `corner`: the status
    /// row and the row of a running call show no scope and no `full`.
    pub(crate) fn with_corner(mut self, corner: bool) -> TurnView {
        self.corner = corner;
        self
    }

    /// The scope that the status row shows: none when the corner of the prompt shows it.
    fn shown_scope(&self) -> Option<String> {
        self.scope.clone().filter(|_| !self.corner)
    }

    /// The same view, whose status row names the model of the turn's `settings`, such
    /// as `work/claude-opus-5-5 high`.
    pub(crate) fn with_model(mut self, settings: Option<&EffectiveSettings>) -> TurnView {
        self.kept.model = settings.map(Model::of);
        self
    }

    /// The same view, which prints paths below `home` as `~`.
    pub(crate) fn with_home(mut self, home: Option<PathBuf>) -> TurnView {
        self.home = home;
        self
    }

    /// The same view, which prints a file tool's path below the conversation's
    /// `scratch` as `$SCRATCH/...`.
    pub(crate) fn with_scratch(mut self, scratch: Option<format::ScratchDir>) -> TurnView {
        self.scratch = scratch;
        self
    }

    /// Where the path of a file tool shows from: `$SCRATCH`, the turn's directory and
    /// the home directory.
    fn bases(&self) -> format::Bases<'_> {
        format::Bases {
            scratch: self.scratch.as_ref(),
            cwd: self.kept.cwd.as_deref(),
            home: self.home.as_deref(),
        }
    }

    /// True while an approval, the quarantine question, the model's question or the
    /// question of the stop key or of the background key waits for a key.
    fn question_pending(&self) -> bool {
        self.asking.is_some()
            || self.surface.is_some()
            || self.user_question.as_ref().is_some_and(|asked| asked.keys)
            || self.jobs.stopping.is_some()
            || self.jobs.moving.is_some()
    }

    /// The turn waits behind the running one: until it starts, the running turn's
    /// approvals show and can be answered here.
    pub(crate) fn queue(&mut self) {
        self.queued = true;
        self.state(State::Queued);
    }

    /// Takes one event of the conversation with its sequence number and its time on the
    /// daemon's clock, which time the turn for its end-of-turn line.
    pub(crate) fn envelope(&mut self, envelope: &EventEnvelope, size: Size, can_ask: bool) -> Step {
        if envelope.event.turn_id() == Some(self.turn) {
            if ends_drafts(&envelope.event) {
                self.draft_boundary = Some(envelope.seq);
            }
            self.event_at = Some(envelope.at);
        }
        self.event_seq = Some(envelope.seq);
        let step = self.event(&envelope.event, size, can_ask);
        self.event_at = None;
        self.event_seq = None;
        step
    }

    /// Takes a draft: the part of this turn that the daemon sends before it records it.
    /// Text merges with the persisted updates of its message; the input of a tool call
    /// only changes the status row. Reasoning only makes the status row say `thinking`:
    /// no row shows its words, so the live zone keeps its height. A draft of another
    /// turn, or one older than an event of this turn that ends what drafts show, changes
    /// nothing.
    pub(crate) fn draft(&mut self, draft: &Draft, size: Size) -> Step {
        self.size = size;
        if draft.turn_id != self.turn
            || self.ended
            || self.draft_boundary.is_some_and(|seq| draft.after_seq < seq)
        {
            return Step::default();
        }
        if let Some(status) = &mut self.status {
            status.stir();
        }
        match &draft.draft {
            DraftPart::Text { index, offset, delta } => {
                if *index < self.next_index {
                    return Step::default();
                }
                self.state(State::Writing);
                // NOTE: a text that starts with no characters says only that the model
                // writes: a message with nothing in it would leave a blank row.
                if delta.is_empty()
                    && self.message.as_ref().is_none_or(|message| message.index != *index)
                {
                    return Step::default();
                }
                self.message_delta(*index, *offset, delta, size)
            }
            DraftPart::Reasoning { .. } => {
                // NOTE: only the first draft of a phase changes the screen. The ticks move
                // the time and the spinner of the status row.
                if self.status.as_ref().is_some_and(|status| *status.state() != State::Thinking) {
                    self.state(State::Thinking);
                }
                Step::default()
            }
            DraftPart::ToolInput { call, tool, bytes, tail } => {
                // NOTE: the card of the model's question is its call, and the call has no
                // row, so the status row says that the model writes, not `preparing`.
                if tool == card::ASK_USER {
                    self.state(State::Writing);
                    return Step::default();
                }
                // NOTE: a held text before a work call shows as the lane note that it
                // becomes; the scrollback gets it only when the call starts.
                if self.message.as_ref().is_some_and(Message::held) && !self.kept.noting {
                    self.kept.noting = true;
                    self.dirty = true;
                }
                // The calls of one answer come one after another: the newest one shows.
                let shown = match self.status.as_ref().map(Status::state) {
                    Some(State::Preparing { call: shown, .. }) => Some(*shown),
                    _ => None,
                };
                if shown.is_some_and(|shown| *call < shown) {
                    return Step::default();
                }
                // NOTE: the input of the call that shows grows; any other starts anew,
                // as does call 0 of the next answer, which comes after another state.
                let same = shown == Some(*call)
                    && self.tool_input.as_ref().is_some_and(|input| input.call() == *call);
                if !same {
                    self.tool_input = None;
                }
                if let Some(tail) = tail.as_deref().filter(|_| self.terminal()) {
                    self.tool_input
                        .get_or_insert_with(|| Box::new(ToolInput::new(*call)))
                        .take(*bytes, tail);
                }
                let tool = format::one_line(tool);
                self.state(State::Preparing { call: *call, tool, bytes: *bytes, words: None });
                Step::default()
            }
            DraftPart::Context(context) => {
                self.context(*context);
                Step::default()
            }
            DraftPart::Compacting { .. } => {
                self.state(State::Compacting);
                Step::default()
            }
            DraftPart::Connecting => {
                // NOTE: only a turn that waits for the model connects; the next attempt
                // after a wait keeps the words of the wait. The row says `connecting`
                // only after a while, so the tick shows it and this needs no frame.
                if let Some(status) = &mut self.status
                    && *status.state() == State::Model
                {
                    status.set(State::Connecting);
                }
                Step::default()
            }
            DraftPart::Connected => {
                match self.status.as_ref().map(Status::state) {
                    Some(State::Retrying { .. }) => self.state(State::Model),
                    // A fast connect showed nothing, and a slow one goes at the next tick.
                    Some(State::Connecting) => {
                        if let Some(status) = &mut self.status {
                            status.set(State::Model);
                        }
                    }
                    _ => {}
                }
                Step::default()
            }
            DraftPart::Retrying { attempt, wait_ms, reason, .. } => {
                let wait = Duration::from_millis(*wait_ms);
                let reason = format::one_line(reason);
                self.state(State::Retrying { attempt: *attempt, wait, reason });
                Step::default()
            }
            // NOTE: the newest windows of the turn's account; the row shows the fullest
            // one from 90 %, and nothing counts down (TM-Accounts 10).
            DraftPart::Limits { limits, .. } => {
                if let Some(status) = &mut self.status {
                    status.set_limit(format::accounts::status_note(limits));
                    self.dirty = true;
                }
                Step::default()
            }
            _ => Step::default(),
        }
    }

    /// One write that brings the screen up to date at `now`: the committed output since
    /// the last frame, then the live zone with the status row, inside synchronized
    /// output, and the cursor and the progress bar as they must be now. Empty when
    /// nothing changed, and always empty when stdout is not a terminal.
    pub(crate) fn frame(&mut self, size: Size, now: Timestamp) -> String {
        self.draw(size, now, false)
    }

    /// The frame of a tick: the status row moves on, and the progress bar is sent again,
    /// because a terminal hides a bar that is not sent again.
    pub(crate) fn tick(&mut self, size: Size, now: Timestamp) -> String {
        self.draw(size, now, true)
    }

    /// True while a frame would write something new: a change, or text that waits to
    /// show.
    pub(crate) fn wants_frame(&self) -> bool {
        self.dirty || self.message.as_ref().is_some_and(Message::waiting)
    }

    /// True while text of the answer that arrived waits to show: the next frame shows
    /// new text.
    pub(crate) fn text_waits(&self) -> bool {
        self.message.as_ref().is_some_and(Message::waiting)
    }

    /// True while the status row runs and needs a tick.
    pub(crate) fn ticks(&self) -> bool {
        self.status.is_some() && !self.ended
    }

    /// The process runs again after a stop (Ctrl+Z, then `fg`). The shell wrote its
    /// lines below the live zone and showed the cursor, so the next frame starts a new
    /// live zone below them, hides the cursor again and sends the progress bar again.
    fn resumed(&mut self) {
        self.live.forget();
        self.cursor_hidden = false;
        self.progress_sent = None;
        // The shell turns bracketed paste off while it runs a command such as `fg`.
        if let Some(input) = &mut self.input {
            input.paste = false;
        }
        self.dirty = true;
    }

    /// What a stop (Ctrl+Z) writes before the process stops: the erase of the live zone,
    /// then [`restore`](Self::restore). The shell writes its lines where the live zone
    /// was. The view then stands as after [`resumed`](Self::resumed), so the next frame
    /// starts a new live zone below the shell's lines.
    pub(crate) fn suspend(&mut self) -> String {
        let mut out = self.live.erase();
        out.push_str(&self.restore());
        self.resumed();
        self.suspended = true;
        out
    }

    /// The process runs again (SIGCONT). After a stop of the view's own
    /// ([`suspend`](Self::suspend)) the next frame already starts a new live zone, and
    /// a frame of a tick can have drawn it before the signal came: a second
    /// [`resumed`](Self::resumed) would draw the zone again below it and leave that
    /// first copy above. After a stop from outside, such as `kill -STOP`, the live zone
    /// stayed, so the next frame starts a new one below the shell's lines.
    pub(crate) fn continued(&mut self) {
        if !std::mem::take(&mut self.suspended) {
            self.resumed();
        }
        self.dirty = true;
    }

    /// What a sudden way out must write to leave the terminal as it was: the cursor
    /// back, bracketed paste off, and no progress bar.
    pub(crate) fn restore(&self) -> String {
        let mut text = String::new();
        if self.cursor_hidden {
            text.push_str(SHOW_CURSOR);
        }
        if self.input.as_ref().is_some_and(|input| input.paste) {
            text.push_str(PASTE_OFF);
        }
        if matches!(self.progress_sent, Some(sent) if sent == progress::RUNNING || sent == progress::PAUSED)
        {
            text.push_str(progress::CLEAR);
        }
        text
    }

    fn draw(&mut self, size: Size, now: Timestamp, tick: bool) -> String {
        if !self.terminal() {
            return String::new();
        }
        self.size = size;
        if let Some(message) = &mut self.message {
            let committed = message.push_all();
            self.pending.push_str(&committed);
            // NOTE: a held text taller than its room is an answer (rule 3 of `Talk`).
            if message.held() {
                let columns = usize::from(effective_width(size));
                let rows = message.held_rows(columns, self.options.width_method());
                if Talk::new(rows, Talk::room(size.rows)).past_room() {
                    self.answer_held();
                }
            }
        }
        self.fit_question(size, now);
        let committed = std::mem::take(&mut self.pending);
        self.dirty = false;
        let call_shown = self.call_shown();
        if call_shown && let Some(call) = &mut self.call {
            call.show(now);
        }
        let asking = self.waits_for_user();
        if let Some(status) = &mut self.status
            && !self.ended
        {
            status.at(now, asking);
        }
        let options = self.options_at(size);
        if let Some(input) = &mut self.tool_input {
            input.at(now);
            if let Some(status) = &mut self.status {
                status.set_input_words(
                    input.call(),
                    input.words(options.glyphs().more, options.width_method()),
                );
            }
        }
        // NOTE: the rows of work and the status row stand in the lane.
        let lane = self.options_of(Block::Row, size);
        if let Some(call) = &mut self.call {
            call.fit(&lane);
        }
        self.fit_fold_view(size);
        let (mut body, fold_view) = self.live_body(size, now);
        // NOTE: a card is the last thing on the screen: the status row and the input row
        // hide while it shows, also when another client answers it (TM-Questions note,
        // frame 6).
        let card = self.question.as_ref().is_some_and(|shown| !shown.committed);
        // A running call's line carries the spinner instead of the row.
        let mut row = match &self.status {
            Some(status) if !self.ended && !asking && !call_shown && !card => {
                self.laned(Block::Row, &status.row(now, &lane))
            }
            _ => String::new(),
        };
        // NOTE: under the rows of the calls the status row keeps the blank row that the
        // next prose gets, so the rows do not touch it (TM-Sequence 6 to 8). Under the
        // event line of the turn's start it has none (TM-Scope 21).
        // While the provider searches, the next block is the row of the search, so the
        // status row stands right under the rows (TM-Web 4).
        let searching =
            self.status.as_ref().is_some_and(|status| matches!(status.state(), State::Web { .. }));
        if !row.is_empty()
            && body.is_empty()
            && self.kept.calls > 0
            && self.spacing.after_row()
            && !searching
        {
            body.push('\n');
        }
        // NOTE: before the first block the status row stands under the blank row under
        // the prompt line, where the first row of work comes, so the live zone does not
        // move then (LN6 "Layout", smoke note N1 of r016).
        if !row.is_empty() && body.is_empty() && self.spacing.fresh() {
            body.push('\n');
        }
        // NOTE: the hint names Ctrl+B only once the call has run for a moment, so a
        // short call does not make it flash.
        let background = call_shown
            && self.background_call().is_some()
            && self.call.as_ref().is_some_and(|call| call.ran_for(now) >= BACKGROUND_AFTER);
        if let Some(input) = &mut self.input {
            input.background = background;
        }
        // The input row is the last part of the live zone, and the cursor waits in it.
        // While a card shows, the open answer line of the model's question takes its
        // place.
        let input = self.input.as_ref().filter(|input| input.shown && !self.ended && !card);
        // NOTE: a blank row stands between the input row and the rows above it (the
        // frames of the Lanes build, such as `live-command`).
        if input.is_some() {
            if !row.is_empty() {
                row.push('\n');
            } else if !body.is_empty() && !body.ends_with("\n\n") {
                body.push('\n');
            }
        }
        let tail = match input {
            Some(input) => input.row(&options, effective_width(size), self.fold_hint()),
            None => self
                .question
                .as_ref()
                .and_then(|shown| shown.typing_tail(&options))
                .unwrap_or_default(),
        };
        // NOTE: the open view of Ctrl+O takes the room that the rest of the live zone
        // leaves, so the status row, the running call and the input row keep their
        // place.
        if let Some(at) = fold_view {
            let width = effective_width(size);
            let method = options.width_method();
            let others = [body.as_str(), &row, &tail.text]
                .into_iter()
                .map(|text| rows_of(text, width, method))
                .sum();
            let (more, rows) = self.fold_view_fit(others, size);
            body.insert_str(at, rows);
            if let Some(more) = more {
                body.insert_str(at, &more);
            }
        }
        let hide = self.ticks() && !asking && input.is_none();
        let paste = self.input.is_some() && !self.ended;
        let mut out = String::new();
        if hide && !self.cursor_hidden {
            out.push_str(HIDE_CURSOR);
            self.cursor_hidden = true;
        }
        if let Some(input) = &mut self.input
            && input.paste != paste
        {
            out.push_str(if paste { PASTE_ON } else { PASTE_OFF });
            input.paste = paste;
        }
        out.push_str(&self.live.draw(&committed, &body, &row, &tail, size));
        // NOTE: one BEL with the frame that first shows a card, so most terminals mark
        // the tab (`render.bell`, off by default).
        if let Some(shown) = self.question.as_mut().filter(|shown| !shown.rung) {
            shown.rung = true;
            if self.look.bell {
                out.push(BELL);
            }
        }
        if let Some(body) = self.notice.take()
            && !self.notices.as_ref().is_some_and(|notices| notices.at_the_keys(now))
        {
            out.push_str(&notify::sequence(&body));
        }
        if !hide && self.cursor_hidden {
            out.push_str(SHOW_CURSOR);
            self.cursor_hidden = false;
        }
        if let Some(sequence) = self.progress_now(asking)
            && (Some(sequence) != self.progress_sent || (tick && !self.ended))
        {
            out.push_str(sequence);
            self.progress_sent = Some(sequence);
        }
        out
    }

    /// The progress bar's sequence for now, when the bar is on.
    fn progress_now(&self, asking: bool) -> Option<&'static str> {
        if !self.look.progress || self.status.is_none() {
            return None;
        }
        if self.ended {
            return Some(self.end_progress.unwrap_or(progress::CLEAR));
        }
        Some(if asking { progress::PAUSED } else { progress::RUNNING })
    }

    /// True while the user is asked something here: a question that waits for a key
    /// ([`question_pending`](Self::question_pending): an approval, the quarantine
    /// question, the model's question, the stop or the background question) or the
    /// answer line of a command.
    fn waits_for_user(&self) -> bool {
        self.question_pending()
            || self.running.as_ref().is_some_and(|running| running.asking.is_some())
            || self.left.as_ref().is_some_and(|left| left.asking.is_some())
    }

    /// The wait of the user here, for the time of its desktop notice: `None` while
    /// nothing waits or the view sends no notices. Another value is another wait, so a
    /// card that follows a card, or an answer line that waits on after a card, gets a
    /// time of its own.
    pub(crate) fn user_wait(&self) -> Option<UserWait> {
        self.notices.as_ref()?;
        if self.question_pending() {
            let about = self.question.as_ref().map(|shown| shown.about);
            return Some(UserWait(Waits::Card(about)));
        }
        let running = self.running.as_ref().filter(|running| running.asking.is_some());
        let left = self.left.as_ref().filter(|left| left.asking.is_some());
        running
            .map(|running| running.call_id)
            .or_else(|| left.map(|left| left.call_id))
            .map(|call_id| UserWait(Waits::Line(call_id)))
    }

    /// A key came at `now`: for [`notify::WAIT_AFTER`] the user is at the keys, and the
    /// end of the turn sends no desktop notice ([`Notices::at_the_keys`]). A key at a
    /// card answers it: the time of the turn up to it was a wait for the user, which the
    /// end notice does not count.
    pub(crate) fn keyed(&mut self, now: Timestamp) {
        let card = self.question_pending();
        if let Some(notices) = &mut self.notices {
            notices.keyed(now, card);
        }
    }

    /// The wait of the user is old and no key came: the next frame sends the desktop
    /// notice of a card, or of an answer line when no card waits.
    pub(crate) fn wait_noticed(&mut self) {
        if let Some(notices) = &self.notices
            && self.waits_for_user()
        {
            self.notice = Some(notices.wait(self.question_pending()).into());
            self.dirty = true;
        }
    }

    /// True when a turn ends with a line of its time and tokens: on a terminal, where
    /// it closes the turn in the scrollback. Piped output keeps its notes as they were.
    /// The note of a turn that the user stopped with Ctrl+C at `now`: on a terminal it
    /// says how long the turn ran, as the end-of-turn line does.
    pub(crate) fn interrupted(&self, now: Timestamp) -> String {
        let ran = self
            .status
            .as_ref()
            .filter(|_| self.summary())
            .map(|status| status.elapsed(now))
            .filter(|ran| !ran.is_zero());
        match ran {
            Some(ran) => format!("interrupted after {}", format::took(ran)),
            None => "interrupted".to_owned(),
        }
    }

    fn summary(&self) -> bool {
        self.look.summary && self.terminal()
    }

    /// How long the turn took on the daemon's clock, from its start to the event being
    /// taken; `None` when one of the two times is not known.
    fn took(&self) -> Option<Duration> {
        let (start, end) = (self.started_at?, self.event_at?);
        Duration::try_from(end.duration_since(start)).ok()
    }

    /// The approval of call `call_id` was answered or expired: an answer that came from
    /// elsewhere lets the call go on.
    fn answer_came(&mut self, call_id: CallId) {
        if self.status.as_ref().is_some_and(|status| *status.state() == State::Answer) {
            let tool =
                self.tools.get(&call_id).map_or_else(String::new, |tool| format::one_line(tool));
            self.state(State::Tool(tool));
        }
    }

    /// The status row says `state` now.
    fn state(&mut self, state: State) {
        if let Some(status) = &mut self.status {
            status.set(state);
            self.dirty = true;
        }
    }

    /// The model's context holds `context` now: the gauge shows it, and a count ends
    /// a compaction that the status row shows.
    fn context(&mut self, context: ContextUse) {
        if let Some(status) = &mut self.status {
            status.set_context(context);
            if *status.state() == State::Compacting {
                status.set(State::Model);
            }
            self.dirty = true;
        }
    }

    /// True while the turn waits behind another one.
    pub(crate) fn is_queued(&self) -> bool {
        self.queued
    }

    fn terminal(&self) -> bool {
        self.options.is_terminal()
    }

    fn options_at(&self, size: Size) -> RenderOptions {
        at_width(&self.options, effective_width(size))
    }

    /// The options at the size of the last event or frame.
    fn options_now(&self) -> RenderOptions {
        self.options_at(self.size)
    }

    /// True when the live zone shows the line of the running call of this turn: it
    /// runs, no question about it or another waits, and the view did not end.
    fn call_shown(&self) -> bool {
        self.call.as_ref().is_some_and(|call| {
            !call.awaiting && !self.refused.contains(&call.call_id) && !self.question_pending()
        }) && self.terminal()
            && !self.ended
    }

    /// Takes one event of the conversation. Events of other turns change nothing,
    /// except approvals while this turn waits behind another one. `can_ask` says
    /// whether one-key answers can be read.
    pub(crate) fn event(&mut self, event: &Event, size: Size, can_ask: bool) -> Step {
        // NOTE: the head row of a job notice turn stands before the first event after
        // its notices.
        let head = self.wake_due(event, size);
        let step = self.take_event(event, size, can_ask);
        joined(head, step)
    }

    /// [`event`](Self::event) after the head row of a job notice turn.
    fn take_event(&mut self, event: &Event, size: Size, can_ask: bool) -> Step {
        self.size = size;
        // NOTE: the presence of the conversation belongs to no turn, and the view
        // follows one conversation.
        if let Event::PresenceChanged { presence, .. } = event {
            self.away = *presence == Presence::Away;
            if let Some(status) = &mut self.status {
                status.set_away(self.away);
                self.dirty = true;
            }
            return Step::default();
        }
        // NOTE: a job outlives its turn, so its end, a matched line, a notice that did
        // not start a turn and a port of it belong to the conversation; they show while
        // the view follows any turn of it.
        let job_rows =
            jobs::event_rows(event, self.home.as_deref(), &self.options_of(Block::Row, size));
        if !job_rows.is_empty() {
            let starts = self.jobs.lines.iter().map(|(call_id, (job, _))| (call_id, job));
            if let Some(call_id) = jobs::start_call_of(event, starts) {
                self.jobs.held.entry(call_id).or_default().push(job_rows);
                return Step::default();
            }
            return self.job_rows(&job_rows);
        }
        // NOTE: a command left running in the hidden shell belongs to the conversation
        // too, and the shell takes no other call until it ends.
        if let Some(step) = self.left_event(event, size, can_ask) {
            return step;
        }
        self.keep_attachments(event);
        if event.turn_id() != Some(self.turn) {
            return self.other_turn(event, size, can_ask);
        }
        if let Some(status) = &mut self.status {
            status.stir();
        }
        self.decide_held(event);
        let at = self.event_at;
        if let Some(call) = self.call.as_mut() {
            call.started_by(event, at);
        }
        // NOTE: the question of the call and its answer come before its first rows, as
        // on a terminal; anything else of the turn shows the call first.
        let question = match event {
            Event::ExitRequested { call_id, .. }
            | Event::ExitReviewStarted { call_id, .. }
            | Event::ExitJudged { call_id, .. }
            | Event::AlwaysRuleSaved { call_id, .. }
            | Event::ApprovalRequested { call_id, .. }
            | Event::ApprovalResolved { call_id, .. }
            | Event::ApprovalExpired { call_id, .. } => {
                self.call.as_ref().is_some_and(|call| call.call_id == *call_id)
            }
            _ => false,
        };
        let header = if question { String::new() } else { self.due_header(size) };
        // NOTE: the line of an `a` answer waits only for the line of what it saved.
        let held = match event {
            Event::AlwaysRuleSaved { .. } => None,
            _ => self.release_answer(None, size),
        };
        let held = held.map(|step| step.err).unwrap_or_default();
        let step = self.turn_event(event, size, can_ask);
        Step { err: format!("{held}{header}{}", step.err), ..step }
    }

    /// The first rows of the call of this turn, for stderr, when stdout is not a
    /// terminal and they wait; empty otherwise. They wait from the call's start until
    /// its question is answered or anything else of the turn comes, so a question shows
    /// what runs once, and its answer comes before the call, as on a terminal.
    fn due_header(&mut self, size: Size) -> String {
        if self.terminal() {
            return String::new();
        }
        let options = self.options_at(size);
        // NOTE: the question about the call shows what runs while it waits.
        let Some(call) = self.call.as_mut().filter(|call| call.header_due && !call.awaiting) else {
            return String::new();
        };
        call.header_due = false;
        let header = call.header(&options);
        let mut err = self.err_spacing.before(Block::Call).to_owned();
        err.push_str(&header);
        self.raw_err(err)
    }

    /// One event of this turn.
    fn turn_event(&mut self, event: &Event, size: Size, can_ask: bool) -> Step {
        self.kept.proof.event(event);
        match event {
            Event::TurnStarted { .. } => self.turn_started(event, size),
            Event::ModelSwitched { .. } => self.model_switched(event, size),
            Event::AttachmentsWithheld { .. } => self.withheld(event, size),
            Event::AssistantMessageUpdated { index, offset, delta, .. } => {
                // NOTE: drafts showed most of this text before it was recorded; an update
                // that adds nothing must not take the row back from a newer draft state.
                if *index >= self.next_index && self.adds_text(*index, *offset, delta) {
                    self.state(State::Writing);
                }
                self.message_delta(*index, *offset, delta, size)
            }
            Event::AssistantMessageCompleted { index, text, .. } => {
                // Reasoning or a call's input that drafts showed after the text is newer.
                let drafted = matches!(
                    self.status.as_ref().map(Status::state),
                    Some(State::Thinking | State::Preparing { .. })
                );
                if !drafted {
                    self.state(State::Model);
                }
                self.message_text(*index, text, true, size)
            }
            // NOTE: the card of the model's question is its call, so the call has no row
            // (TM-Questions 0.0.12); the model reads a bad input as the call's error.
            Event::ToolCallStarted { call_id, tool, .. } if tool == card::ASK_USER => {
                self.tools.insert(*call_id, tool.clone());
                Step::default()
            }
            Event::ToolCallCompleted { call_id, .. }
                if self.tools.get(call_id).is_some_and(|tool| tool == card::ASK_USER) =>
            {
                self.state(State::Model);
                Step::default()
            }
            Event::ToolCallStarted { .. } => self.tool_call_started(event),
            Event::ToolCallOutputUpdated { call_id, tail, .. } => self.output(*call_id, tail),
            Event::ToolCallInputChanged { call_id, input, looks_secret, .. } => {
                self.input_changed(*call_id, *input, *looks_secret, size, can_ask)
            }
            Event::ToolCallCompleted { interrupted: true, .. } => {
                self.stopped = Some(Box::new((event.clone(), self.event_at)));
                Step::default()
            }
            Event::ToolCallCompleted { .. } => self.tool_call_completed(event, size, can_ask),
            Event::WebCallStarted { .. } => self.web_call_started(event),
            Event::WebCallCompleted { .. } => self.web_call_completed(event, size),
            Event::TurnWebReport { .. } => self.web_report(event, size),
            Event::ExitRequested { call_id, kinds, grants, source, record, .. } => {
                let exit = sandbox::Requested::new(kinds, grants, *source, record);
                self.exits.insert(*call_id, exit);
                Step::default()
            }
            Event::ExitReviewStarted { call_id, kinds, .. } => {
                // NOTE: the call waits for the verdict, so the status row shows what
                // the reviewer reviews in place of the call's line.
                if let Some(call) = self.call.as_mut().filter(|call| call.call_id == *call_id) {
                    call.awaiting = true;
                }
                let exit = self.exits.get(call_id);
                let subject = sandbox::reviewing(exit, kinds, self.home.as_deref());
                self.state(State::Reviewing(subject));
                Step::default()
            }
            Event::ExitJudged {
                call_id,
                judge: JudgeKind::Classifier,
                verdict,
                risk,
                rationale,
                skipped,
                refused,
                ..
            } => {
                let review = asking::Review {
                    rationale: rationale.as_deref(),
                    skipped: skipped.as_slice(),
                    refused: refused.as_slice(),
                };
                self.judged(*call_id, *verdict, *risk, review, size)
            }
            Event::ExitJudged {
                call_id,
                judge: JudgeKind::Always,
                verdict: Verdict::Allow,
                category,
                rationale,
                ..
            } => {
                let judged = sandbox::Judged {
                    judge: JudgeKind::Always,
                    verdict: Verdict::Allow,
                    risk: None,
                    category: category.as_deref(),
                    rationale: rationale.as_deref(),
                    skipped: &[],
                };
                let exit = self.exits.get(call_id);
                let options = self.options_of(Block::Settled, size);
                let row = sandbox::judged_row(&judged, exit, self.home.as_deref(), &options)
                    .unwrap_or_default();
                self.covered(*call_id, &row, size)
            }
            // NOTE: efr's own floor refused the exit before any review (TM-Calls 25).
            Event::ExitJudged {
                call_id,
                judge: JudgeKind::Floor,
                verdict: Verdict::Deny,
                rationale,
                ..
            } => self.floor_refused(*call_id, rationale.as_deref(), size),
            // NOTE: full mode lets an exit through with no review and no question; the
            // end of the turn lists what it let through, once.
            Event::ExitJudged {
                call_id, judge: JudgeKind::Full, verdict: Verdict::Allow, ..
            } => {
                if let Some(exit) = self.exits.get(call_id) {
                    for part in sandbox::exit_parts(exit, self.home.as_deref()) {
                        if !self.ending.full_exits.contains(&part) {
                            self.ending.full_exits.push(part);
                        }
                    }
                }
                Step::default()
            }
            Event::AlwaysRuleSaved { call_id, outcome, .. } => {
                if self.saving == Some(*call_id) {
                    self.saving = None;
                }
                let ours = self.call.as_ref().is_some_and(|call| call.call_id == *call_id);
                let line = format::always::saved(outcome);
                if self.kept.held.as_ref().is_some_and(|(held, _)| held == call_id) {
                    return self.release_answer(Some(&line), size).unwrap_or_default();
                }
                self.verdict_line(ours.then_some(*call_id), &line, size)
            }
            Event::ApprovalRequested {
                call_id,
                summary,
                diff_preview,
                interactive,
                exit,
                expires_in_secs,
                reason,
                ..
            } => {
                if *interactive {
                    self.interactive.insert(*call_id);
                    self.flagged.insert(*call_id);
                }
                if let Some(call) = self.call.as_mut().filter(|call| call.call_id == *call_id) {
                    call.awaiting = true;
                }
                if !can_ask {
                    self.state(State::Answer);
                }
                let request = Request {
                    blocking: false,
                    summary,
                    diff: diff_preview.as_deref(),
                    exit: exit.as_ref(),
                    expires_in_secs: *expires_in_secs,
                    reason: reason.as_deref(),
                };
                self.approval(*call_id, &request, size, can_ask)
            }
            Event::SandboxSurfaceChanged { changes, asks, .. } => {
                let rows = sandbox::surface_rows(changes, *asks, self.home.as_deref());
                self.dim_rows(&rows, size)
            }
            Event::SurfaceQuestionRequested { question_id, changes, .. } => {
                self.surface_question(*question_id, changes, size, can_ask)
            }
            Event::SurfaceQuestionAnswered { question_id, keep, origin, .. } => {
                self.surface_resolved(*question_id, *keep, *origin, size)
            }
            Event::UserQuestionRequested { question_id, question, options, .. } => {
                self.user_question(*question_id, question, options, size, can_ask)
            }
            Event::UserQuestionAnswered { question_id, answer, origin, .. } => {
                self.user_question_ended(*question_id, answer, *origin, size)
            }
            Event::TurnSurfaceReport { files, .. } => {
                self.dim_block(&sandbox::surface_report(files), size)
            }
            Event::ApprovalResolved { call_id, decision, origin, .. } => {
                // NOTE: an allow started the call's time (`Call::started_by`); any answer
                // ends the wait.
                if let Some(call) = self.call.as_mut().filter(|call| call.call_id == *call_id) {
                    call.awaiting = false;
                }
                self.answer_came(*call_id);
                self.resolved(*call_id, *decision, *origin, size)
            }
            Event::ApprovalExpired { call_id, away, .. } => {
                if let Some(call) = self.call.as_mut().filter(|call| call.call_id == *call_id) {
                    call.awaiting = false;
                }
                self.answer_came(*call_id);
                self.expired(*call_id, *away, size)
            }
            Event::HomeFileChanged { .. } => {
                if let Some(change) = HomeChange::of(event) {
                    format::changes::add_home_change(&mut self.ending.home_changes, change);
                }
                Step::default()
            }
            Event::ClassifierPaused { reason, denials, .. } => {
                let row = sandbox::paused_row(*reason, *denials, self.options.glyphs());
                self.rendered_after(String::new(), |options| piece_rows(&row, options), size)
            }
            Event::JobStarted { call_id, job, .. } => {
                if job.moved_from.is_some() {
                    self.jobs.moved.insert(*call_id, job.id.clone());
                }
                let line = jobs::started(job, self.options.glyphs());
                // NOTE: efrd records the start before the call ends, so the line goes in
                // the call's block, under its result.
                if self.call.as_ref().is_some_and(|call| call.call_id == *call_id) {
                    self.jobs.lines.insert(*call_id, (job.id.clone(), line));
                    return Step::default();
                }
                self.whole_note(&line, size)
            }
            Event::JobNotice { turn_id, woke: true, job_id, .. } => {
                self.wake_mark(*turn_id, job_id)
            }
            Event::JobNotice { job_id, facts, .. } => {
                let options = self.options_of(Block::Row, size);
                let rows = jobs::riding_rows(facts.as_deref(), self.home.as_deref(), &options);
                if rows.is_empty() {
                    self.whole_note(&jobs::notice_rides(job_id), size)
                } else {
                    self.job_rows(&rows)
                }
            }
            Event::CacheDeleteApplied { paths, freed_bytes, .. } => {
                let line = sandbox::cache_freed(paths, *freed_bytes, self.home.as_deref());
                self.whole_note(&line, size)
            }
            // A steer of this view shows as unread until a model call reads it.
            Event::TurnSteered { .. }
                if self.event_seq.is_some_and(|seq| {
                    self.input.as_ref().is_some_and(|input| input.is_steer(seq))
                }) =>
            {
                Step::default()
            }
            // NOTE: the note of a steer of another client stands where the model read it,
            // as the row of a steer of this view does.
            Event::TurnSteered { text, .. } => match self.event_seq {
                Some(seq) => {
                    self.others_steers.push((seq, text.clone()));
                    Step::default()
                }
                None => self.steered_note(text, size),
            },
            Event::SteeringWithdrawn { steers, .. } => {
                self.others_steers.retain(|(seq, _)| !steers.contains(seq));
                Step::default()
            }
            Event::SteeringDelivered { steers, .. } => {
                let mut step = self.delivered(steers, size);
                for seq in steers {
                    let at = self.others_steers.iter().position(|(steer, _)| steer == seq);
                    if let Some((_, text)) = at.map(|at| self.others_steers.remove(at)) {
                        step = joined(step, self.steered_note(&text, size));
                    }
                }
                step
            }
            Event::PromptWithdrawn { .. } => self.withdrawn_end(size),
            Event::TurnInterruptRequested { .. } if self.interrupting => Step::default(),
            Event::TurnInterruptRequested { origin, .. } => {
                self.note(&format!("interrupt requested from {}", format::origin(*origin)), size)
            }
            Event::ConversationCompacted { .. } => self.compacted(event, size),
            Event::TurnCompleted { .. } => {
                let step = self.others_unread(size);
                joined(step, self.turn_completed(event, size))
            }
            Event::TurnFailed { .. } => {
                let step = self.others_unread(size);
                joined(step, self.turn_failed(event, size))
            }
            // NOTE: an interrupt sends the steers that the model did not read again as the
            // next prompt, or the user takes them back.
            Event::TurnInterrupted { stopped_call, .. } => {
                self.others_steers.clear();
                let step = self.stopped_row(stopped_call.as_deref(), size, can_ask);
                joined(step, self.turn_interrupted(event, size))
            }
            Event::TurnCancelled { .. } => {
                let step = self.others_unread(size);
                joined(step, self.turn_cancelled(size))
            }
            _ => Step::default(),
        }
    }

    /// The note of a steer of another client: `steered: use TurnState`.
    fn steered_note(&mut self, text: &str, size: Size) -> Step {
        self.note(&format!("steered: {}", format::one_line(text)), size)
    }

    /// The notes of the steers of other clients that no model call read, before the
    /// rows of the end of the turn, so no steer goes unseen.
    fn others_unread(&mut self, size: Size) -> Step {
        let mut step = Step::default();
        for (_, text) in std::mem::take(&mut self.others_steers) {
            step = joined(step, self.steered_note(&text, size));
        }
        step
    }

    /// The rows of the steers of this view among `steers`, which a model call read.
    fn delivered(&mut self, steers: &[Seq], size: Size) -> Step {
        let texts = self.input.as_mut().map(|input| input.delivered(steers));
        let options = self.options_at(size);
        let mut committed = String::new();
        for text in texts.unwrap_or_default() {
            committed.push_str(self.spacing.before(Block::Steer));
            committed.push_str(&user_message(&text, &options));
            // NOTE: the blank line below a steer is written with it, so the live zone
            // stands one row below it at once (TM-Sequence 12); the block after it then
            // needs no blank line of its own.
            committed.push('\n');
            self.spacing = Spacing::default();
        }
        self.dirty = true;
        self.commit(committed)
    }

    /// An event of another turn: only the approvals of the turn this one waits behind
    /// and its running call show, and only until this one starts.
    fn other_turn(&mut self, event: &Event, size: Size, can_ask: bool) -> Step {
        if let Some(step) = self.own_prompt(event) {
            return step;
        }
        if !self.queued {
            return Step::default();
        }
        match event {
            // The turn ahead is one that a job notice started, not the user.
            Event::JobNotice { turn_id, woke: true, job_id, .. } => {
                self.wake_mark(*turn_id, job_id)
            }
            Event::ToolCallStarted { call_id, tool, input, launch, .. } => {
                self.tools.insert(*call_id, tool.clone());
                if let Some(command) = format::command_of(input) {
                    self.commands.insert(*call_id, command.to_owned());
                }
                // NOTE: the waits of the turn ahead show here too, so a call of it in
                // the sandbox must never get an answer that may be a secret either.
                if let Some(launched) = sandbox::Launched::of(launch.as_ref()) {
                    self.contained.insert(*call_id, launched);
                }
                Step::default()
            }
            Event::ExitRequested { call_id, kinds, grants, source, record, .. } => {
                let exit = sandbox::Requested::new(kinds, grants, *source, record);
                self.exits.insert(*call_id, exit);
                Step::default()
            }
            Event::ApprovalRequested {
                call_id,
                summary,
                diff_preview,
                interactive,
                exit,
                expires_in_secs,
                reason,
                ..
            } => {
                self.blocking.insert(*call_id);
                if *interactive {
                    self.interactive.insert(*call_id);
                    self.flagged.insert(*call_id);
                }
                let request = Request {
                    blocking: true,
                    summary,
                    diff: diff_preview.as_deref(),
                    exit: exit.as_ref(),
                    expires_in_secs: *expires_in_secs,
                    reason: reason.as_deref(),
                };
                self.approval(*call_id, &request, size, can_ask)
            }
            Event::SurfaceQuestionRequested { question_id, changes, .. } => {
                self.surface_question(*question_id, changes, size, can_ask)
            }
            Event::SurfaceQuestionAnswered { question_id, keep, origin, .. }
                if self.surfaces.contains(question_id) =>
            {
                self.surface_resolved(*question_id, *keep, *origin, size)
            }
            Event::UserQuestionRequested { question_id, question, options, .. } => {
                self.user_question(*question_id, question, options, size, can_ask)
            }
            Event::UserQuestionAnswered { question_id, answer, origin, .. }
                if self.user_question.as_ref().is_some_and(|asked| asked.id == *question_id) =>
            {
                self.user_question_ended(*question_id, answer, *origin, size)
            }
            Event::ApprovalResolved { call_id, decision, origin, .. }
                if self.blocking.contains(call_id) =>
            {
                self.resolved(*call_id, *decision, *origin, size)
            }
            Event::ApprovalExpired { call_id, away, .. } if self.blocking.contains(call_id) => {
                self.expired(*call_id, *away, size)
            }
            Event::ToolCallOutputUpdated { call_id, tail, .. } => self.output(*call_id, tail),
            Event::ToolCallInputChanged { call_id, input, looks_secret, .. } => {
                self.input_changed(*call_id, *input, *looks_secret, size, can_ask)
            }
            Event::ToolCallCompleted { call_id, .. }
                if self.running.as_ref().is_some_and(|running| running.call_id == *call_id)
                    || self.retained == Some(*call_id) =>
            {
                let settled = self.call_ended(*call_id);
                Step { settled, ..self.commit(String::new()) }
            }
            _ => Step::default(),
        }
    }

    /// An event of a prompt that this view queued and does not follow yet; `None` for
    /// any other event. Steers that an interrupt sent again become that prompt. A prompt
    /// that ended before it started leaves the list: the daemon cancelled it at a
    /// restart, which puts its text back into the input row, or someone took it back.
    fn own_prompt(&mut self, event: &Event) -> Option<Step> {
        let input = self.input.as_mut()?;
        match event {
            Event::PromptQueued { turn_id, steers, .. } if !steers.is_empty() => {
                if !input.resent(*turn_id, steers) {
                    return None;
                }
            }
            Event::TurnCancelled { turn_id } => {
                let queued = input.remove(*turn_id)?;
                input.line.append(&queued.text);
            }
            Event::PromptWithdrawn { turn_id, .. }
            | Event::TurnCompleted { turn_id, .. }
            | Event::TurnFailed { turn_id, .. }
            | Event::TurnInterrupted { turn_id, .. } => {
                input.remove(*turn_id)?;
            }
            _ => return None,
        }
        self.dirty = true;
        Some(Step::default())
    }

    /// Dim note lines, one after the other; with none, only the live zone is redrawn.
    fn notes(&mut self, lines: &[String], size: Size) -> Step {
        let mut step = Step::default();
        if lines.is_empty() {
            return self.commit(String::new());
        }
        for line in lines {
            let noted = self.note(line, size);
            step.out.push_str(&noted.out);
            step.err.push_str(&noted.err);
        }
        step
    }

    /// Writes `lines` muted and 2 columns in as rows of the design, right under the row
    /// before them, such as the changes of a call under its row (TM-Questions 13). A
    /// line wider than the screen wraps. Nothing for no lines.
    fn dim_rows(&mut self, lines: &[String], size: Size) -> Step {
        if lines.is_empty() {
            return Step::default();
        }
        let options = self.options_of(Block::Row, size);
        let pieces: Vec<_> = lines.iter().cloned().map(call::note).collect();
        let text = call::notes(&pieces, &options);
        self.placed(Block::Row, &text)
    }

    /// Dim lines that keep their indentation and their whole width, unlike a note, which
    /// is cut to the screen: a list of files must stay complete.
    fn dim_block(&mut self, lines: &[String], size: Size) -> Step {
        let options = self.options_of(Block::Note, size);
        let mut text = String::new();
        for line in lines {
            text.push_str(&format::paint(line, Tone::Dim, &options));
            text.push('\n');
        }
        self.placed(Block::Note, &text)
    }

    /// The call that the background key (Ctrl+B) can move: the running `shell` call of
    /// the followed turn, which does not start a job, waits for no approval and was not
    /// moved yet. With no call running, the call whose command was left running in the
    /// hidden shell, while that command waits for nothing (OQS16): efrd moves the
    /// command by its call's id. `None` while the followed prompt waits behind another
    /// turn: the view may not have seen the start of that turn's call, such as of a turn
    /// that a job notice started.
    pub(crate) fn background_call(&self) -> Option<CallId> {
        if self.queued {
            return None;
        }
        let Some(call) = self.call.as_ref() else {
            let left = self.left.as_deref()?;
            let movable = left.wait == InputWait::None
                && left.asking.is_none()
                && !self.jobs.moved.contains_key(&left.call_id);
            return movable.then_some(left.call_id);
        };
        let shell = self.tools.get(&call.call_id).is_some_and(|tool| tool == SHELL_TOOL);
        let movable = shell
            && !call.awaiting
            && !call.background()
            && !self.ended
            && !self.jobs.moved.contains_key(&call.call_id);
        movable.then_some(call.call_id)
    }

    /// efrd moved call `call_id` to job `job_id`. The call's block says so when it ends;
    /// its `job_started` names the job too.
    pub(crate) fn moved(&mut self, call_id: CallId, job_id: JobId) {
        self.jobs.moved.insert(call_id, job_id);
        self.dirty = true;
    }

    /// efrd did not move call `call_id`: a note says why, and the keys go back to the
    /// call when it held them.
    pub(crate) fn not_moved(&mut self, call_id: CallId, reason: &str, size: Size) -> Step {
        let step = self.whole_note(&jobs::not_moved(reason), size);
        self.keys_back(call_id, step)
    }

    /// A dim note line, such as `queued behind the running turn`.
    pub(crate) fn note(&mut self, text: &str, size: Size) -> Step {
        self.note_after(String::new(), text, size)
    }

    /// A dim note that a terminal shows whole: a row wider than the screen goes on in
    /// the next one, where a note is cut. For what the user must read to the end, such
    /// as why the reviewer paused or where a backup is.
    fn whole_note(&mut self, text: &str, size: Size) -> Step {
        self.rendered_after(String::new(), |options| rows(text, Tone::Dim, options), size)
    }

    /// The rows of a job event (`format::jobs::notice_row`), made in the options of the
    /// lane: rows of work in the lane on a terminal, on stderr otherwise. On a terminal
    /// they stand before the answer when no text of it came yet, else after the whole
    /// answer ([`after_answer`](Self::after_answer)).
    fn job_rows(&mut self, rows: &str) -> Step {
        // NOTE: a job row never stands inside an answer: while text of the model shows,
        // it waits for the end of that text (M3).
        let shows = self.message.as_ref().is_some_and(|message| !message.received().is_empty());
        if shows && self.terminal() {
            let laned = self.laned(Block::Row, rows);
            self.kept.after_answer.push(laned);
            self.dirty = true;
            return Step::default();
        }
        self.placed(Block::Row, rows)
    }

    /// The job rows that waited for the end of the text of the model, each after its
    /// blank rows.
    fn after_answer(&mut self) -> String {
        let mut out = String::new();
        for rows in std::mem::take(&mut self.kept.after_answer) {
            out.push_str(self.spacing.before(Block::Row));
            out.push_str(&rows);
        }
        out
    }

    /// A note written after `before`, the end of a message: muted and cut to the
    /// screen on a terminal, plain otherwise.
    fn note_after(&mut self, before: String, text: &str, size: Size) -> Step {
        self.rendered_after(before, |options| render_trace(text, options), size)
    }

    /// A note that `render` makes at the screen's width, written after `before`: on a
    /// terminal to the scrollback, otherwise to stderr.
    fn rendered_after(
        &mut self,
        before: String,
        render: impl FnOnce(&RenderOptions) -> String,
        size: Size,
    ) -> Step {
        let options = self.options_of(Block::Note, size);
        if !self.terminal() {
            let text = format!("{}{}", self.err_spacing.before(Block::Note), render(&options));
            let err = self.raw_err(text);
            return Step { out: before, err, ..Step::default() };
        }
        if !before.is_empty() {
            self.stage(&before);
        }
        let laned = self.laned(Block::Note, &render(&options));
        self.spaced(Block::Note, laned);
        Step::default()
    }

    /// An event of a command that a shell call left running in the hidden shell;
    /// `None` for any other event.
    fn left_event(&mut self, event: &Event, size: Size, can_ask: bool) -> Option<Step> {
        let step = match event {
            Event::ShellCommandDetached {
                call_id,
                command,
                contained,
                input,
                looks_secret,
                prompt,
                approved_by,
                ..
            } => {
                let wait = Wait { input: *input, looks_secret: *looks_secret, prompt };
                self.left_detached(
                    *call_id,
                    command,
                    *contained,
                    *approved_by,
                    &wait,
                    can_ask,
                    size,
                )
            }
            Event::ShellCommandInputChanged { call_id, input, contained, looks_secret, prompt } => {
                let wait = Wait { input: *input, looks_secret: *looks_secret, prompt };
                self.left_input(*call_id, *contained, &wait, can_ask, size)
            }
            Event::ShellCommandEnded { call_id, exit_code, how } => {
                self.left_ended(*call_id, *exit_code, *how, size)
            }
            _ => return None,
        };
        Some(step)
    }

    /// The command of call `call_id` still runs in the hidden shell after its call
    /// answered the model. A call of this view whose approval said it may wait for input
    /// and that runs outside the sandbox holds the keys until its first wait is known,
    /// so a password typed for it never reaches the input row.
    #[expect(clippy::too_many_arguments, reason = "the fields of one event")]
    fn left_detached(
        &mut self,
        call_id: CallId,
        command: &str,
        contained: bool,
        approved_by: Option<ApprovedBy>,
        wait: &Wait<'_>,
        can_ask: bool,
        size: Size,
    ) -> Step {
        let mut settled = self.left_gone();
        // NOTE: the detach and the call's completion come in either order. The line of
        // the running call goes, and the command's own line takes its place.
        if self.running.as_ref().is_some_and(|running| running.call_id == call_id) {
            settled |= self.running.take().is_some_and(|running| running.reads_keys());
        }
        if self.retained == Some(call_id) {
            self.retained = None;
            settled = true;
        }
        let mut left = Left::new(call_id, command, contained, approved_by);
        left.waits(wait.input, wait.looks_secret, wait.prompt);
        left.can_ask = can_ask;
        left.holding =
            !contained && wait.input == InputWait::None && self.flagged.contains(&call_id);
        self.left = Some(Box::new(left));
        let step = self.left_wait(size);
        Step { settled: settled || step.settled, ..step }
    }

    /// The command left running by call `call_id` began or stopped waiting for input.
    fn left_input(
        &mut self,
        call_id: CallId,
        contained: bool,
        wait: &Wait<'_>,
        can_ask: bool,
        size: Size,
    ) -> Step {
        let mut settled = false;
        if !self.left.as_ref().is_some_and(|left| left.call_id == call_id) {
            // The view did not see it start: it knows the call, not the command.
            settled = self.left_gone();
            self.left = Some(Box::new(Left::new(call_id, "", contained, None)));
        }
        let Some(left) = self.left.as_deref_mut() else {
            return Step::default();
        };
        if left.asking.is_some_and(AnswerKind::guards) {
            left.guarding = true;
        }
        settled |= left.reads_keys();
        left.asking = None;
        left.held = false;
        left.holding = false;
        left.typed.clear();
        left.contained = contained;
        left.can_ask = can_ask;
        left.waits(wait.input, wait.looks_secret, wait.prompt);
        let step = self.left_wait(size);
        Step { settled: settled || step.settled, ..step }
    }

    /// The command left running by call `call_id` ended: a note says how, and its line
    /// goes.
    fn left_ended(
        &mut self,
        call_id: CallId,
        exit_code: Option<i32>,
        how: ShellCommandEnd,
        size: Size,
    ) -> Step {
        let Some(left) = self.left.take_if(|left| left.call_id == call_id) else {
            return Step::default();
        };
        let secret_in_sandbox = left.contained && left.secret_wait();
        let note = format::hidden_shell::ended(&left.command(), exit_code, how, secret_in_sandbox);
        let step = self.note(&note, size);
        Step { settled: left.reads_keys(), ..step }
    }

    /// The command left running drops out of the view; true when keys were read for it.
    fn left_gone(&mut self) -> bool {
        self.left.take().is_some_and(|left| left.reads_keys())
    }

    /// What the wait of the command left running asks for now: a note in the sandbox
    /// or without keys, else its answer line when nothing else asks.
    fn left_wait(&mut self, size: Size) -> Step {
        let Some(left) = self.left.as_deref() else {
            return Step::default();
        };
        if left.wait != InputWait::None {
            if left.contained && left.secret_wait() {
                return self.note(HIDDEN_INPUT_SANDBOXED, size);
            }
            if !left.can_ask {
                let note = left.elsewhere_note();
                return self.note(&note, size);
            }
        }
        match self.left_offer() {
            Some(step) => step,
            None => self.commit(String::new()),
        }
    }

    /// True while keys are read for the command left running in the hidden shell.
    fn left_reads_keys(&self) -> bool {
        self.left.as_ref().is_some_and(|left| left.reads_keys())
    }

    /// The command left running in the hidden shell whose line reads the keys now, to
    /// answer or to hold: Ctrl+C stops that command (`shell.interrupt`), not the turn.
    pub(crate) fn left_keys(&self) -> Option<CallId> {
        self.left.as_ref().filter(|left| left.reads_keys()).map(|left| left.call_id)
    }

    /// True when `ask` is the line of the command left running in the hidden shell.
    pub(crate) fn left_asks(&self, ask: &Ask) -> bool {
        let call = match ask {
            Ask::Input { call_id, .. } | Ask::Discard(call_id) => *call_id,
            _ => return false,
        };
        self.left.as_ref().is_some_and(|left| left.call_id == call && left.reads_keys())
    }

    /// Another question took the keys from the line of the command left running: the
    /// line closes, and [`left_offer`](Self::left_offer) opens it again afterwards.
    pub(crate) fn left_yield(&mut self) {
        if let Some(left) = self.left.as_deref_mut().filter(|left| left.reads_keys()) {
            left.asking = None;
            left.held = false;
            left.typed.clear();
            self.dirty = true;
        }
    }

    /// The answer line of the command left running, or the hold of the keys for it,
    /// when it needs the keys, they can be read, and nothing else asks; `None`
    /// otherwise. The line takes the place of the input row at once.
    pub(crate) fn left_offer(&mut self) -> Option<Step> {
        if self.question_pending() || self.running.as_ref().is_some_and(Running::reads_keys) {
            return None;
        }
        let left = self.left.as_deref_mut()?;
        if left.reads_keys() || !left.can_ask {
            return None;
        }
        let ask = match left.kind() {
            Some(kind) => {
                left.asking = Some(kind);
                left.holding = false;
                Ask::Input { call_id: left.call_id, kind }
            }
            // NOTE: before its first wait is known, or after it asked for a password,
            // what is typed may be a password: it never goes to the row.
            None if left.wait == InputWait::None && (left.holding || left.guarding) => {
                left.held = true;
                Ask::Discard(left.call_id)
            }
            None => return None,
        };
        Some(self.left_shown(ask))
    }

    /// `ask` for the line of the command left running, with what shows it: the live zone
    /// on a terminal, otherwise its rows on stderr.
    fn left_shown(&mut self, ask: Ask) -> Step {
        let Some(left) = self.left.as_deref() else {
            return Step::default();
        };
        let shown = left.asking.is_some_and(AnswerKind::shown);
        let raw = left.raw(&self.options);
        let mut step = if self.terminal() {
            self.commit(String::new())
        } else {
            let spacing = self.err_spacing.before(Block::Note);
            let mut err = self.raw_err(format!("{spacing}{raw}"));
            if shown {
                err.push_str(&echo_prefix(self.options.glyphs()));
                self.echo_line = true;
            }
            Step { err, ..Step::default() }
        };
        step.ask = Some(ask);
        step
    }

    /// The line under the end of the last followed turn while a command still runs in
    /// the hidden shell. When it waits for input that can be answered here, `efr` stays
    /// open with its answer line ([`lingers`](Self::lingers)); otherwise the line says
    /// where to answer or stop it.
    fn left_at_end(&mut self, size: Size) -> Step {
        let Some(left) = self.left.as_deref_mut() else {
            return Step::default();
        };
        let kind = left.kind().filter(|_| left.can_ask);
        let line = left.end_line(kind.is_some(), self.options.glyphs());
        left.held = false;
        left.holding = false;
        left.guarding = false;
        let ask = match kind {
            Some(kind) => {
                left.lingering = true;
                left.asking = Some(kind);
                Some(Ask::Input { call_id: left.call_id, kind })
            }
            None => {
                left.asking = None;
                None
            }
        };
        let mut step = self.whole_note(&line, size);
        if let Some(ask) = ask {
            let shown = self.left_shown(ask);
            step.err.push_str(&shown.err);
            step.ask = shown.ask;
        }
        step
    }

    /// True while the followed turns ended but `efr` stays open for the answer line of a
    /// command that waits in the hidden shell.
    pub(crate) fn lingers(&self) -> bool {
        self.left.as_ref().is_some_and(|left| left.lingering && left.asking.is_some())
    }

    /// Esc at the answer line of `call_id` after the turn: `efr` leaves the command
    /// waiting and ends. `None` when that line does not stay open after the turn.
    pub(crate) fn left_leave(&mut self, call_id: CallId, size: Size) -> Option<Step> {
        let left = self.left.as_deref_mut().filter(|left| left.call_id == call_id)?;
        if !left.lingering {
            return None;
        }
        left.lingering = false;
        left.asking = None;
        left.typed.clear();
        let step = self.note(left::LEFT_WAITING, size);
        Some(Step { settled: true, ..step })
    }

    /// The daemon did not stop the command left running, for the reason `message`.
    pub(crate) fn left_not_stopped(&mut self, message: &str, size: Size) -> Step {
        let line = format!("the command was not stopped: {}", format::one_line(message));
        self.note(&line, size)
    }

    /// Ends the view early: commits what the current message has so far and clears the
    /// live zone, before an error or an interrupt is reported.
    pub(crate) fn close(&mut self) -> Step {
        self.ended = true;
        self.end_progress.get_or_insert(progress::CLEAR);
        self.wrap_up()
    }

    /// Ends what the followed turn shows: commits what the current message has so far,
    /// a question that nobody answered and the sandbox's line, and drops the running
    /// call and the questions.
    fn wrap_up(&mut self) -> Step {
        // NOTE: with no end of the turn, the row of a stopped call has no fact.
        let stopped = self.stopped_row(None, self.size, false);
        joined(stopped, self.wrap_up_rest())
    }

    /// [`wrap_up`](Self::wrap_up) after the row of a stopped call.
    fn wrap_up_rest(&mut self) -> Step {
        // The rows of a call that still wait show what ran.
        let header = self.due_header(self.size);
        self.asking = None;
        self.saving = None;
        self.surface = None;
        self.user_question = None;
        self.running = None;
        self.call = None;
        self.retained = None;
        let committed = self.finish_message();
        // An echo line left open would carry what is written after the view.
        let mut err = header;
        err.push_str(&self.raw_err(String::new()));
        self.flush_fold();
        // NOTE: the open view of Ctrl+O closes with the turn, and its rows in the
        // scrollback stay folded: `,last` shows them in full. A press before the start
        // of a queued prompt's turn finds no run to open.
        self.kept.fold.forget();
        let mut step = Step { err, ..self.commit(committed) };
        // The rows of web steps that still wait for a step that never ended.
        let web = self.web_flush(self.size);
        step.out.push_str(&web.out);
        step.err.push_str(&web.err);
        // A question that nobody answered stays in the scrollback.
        self.commit_question();
        self.question = None;
        let net_view = std::mem::take(&mut self.traced_net_view);
        let network = std::mem::take(&mut self.traced_network);
        // NOTE: the folded turn has no trace (the Lanes boards draw none): the rows of
        // the calls and the changes row say what the turn wrote. The full form
        // (`render.calls = "full"`) and a pipe keep it.
        let traced = std::mem::take(&mut self.traced);
        if traced && (self.look.full || !self.terminal()) {
            // NOTE: the roots that the turn changed, from its end event, which comes
            // before this; without it the trace says where the calls could write (C2.3).
            let wrote: Vec<String> = self
                .end_facts
                .as_ref()
                .and_then(|ended| ended.undo.as_ref())
                .map(|undo| {
                    undo.roots
                        .iter()
                        .map(|root| root.shown.clone())
                        .filter(|shown| !shown.starts_with("$SCRATCH"))
                        .collect()
                })
                .unwrap_or_default();
            // NOTE: the buses of a call are on its own row (D6).
            let views = sandbox::Views { net: net_view, ..sandbox::Views::default() };
            let trace = sandbox::contained_trace(self.in_project, views, network, &wrote);
            // NOTE: whole, not cut to the width as a note is: it says where the calls
            // wrote. On a terminal efr wraps it at its words in the lane, each next row
            // 2 columns further in, as a row of the full form.
            let options = self.options_of(Block::Note, self.size);
            let lines: Vec<String> = if options.is_terminal() {
                format::wrap_dim(&trace, 0, &options)
            } else {
                vec![trace]
            };
            let noted = self.dim_block(&lines, self.size);
            step.out.push_str(&noted.out);
            step.err.push_str(&noted.err);
        }
        step
    }

    /// True when the text of message `index` from `offset` on reaches past the text held.
    fn adds_text(&self, index: u32, offset: u64, delta: &str) -> bool {
        let held = self
            .message
            .as_ref()
            .filter(|message| message.index == index)
            .map_or(0, |message| message.received().len());
        usize::try_from(offset).map_or(true, |offset| offset.saturating_add(delta.len()) > held)
    }

    /// An update of message `index`: `delta` at byte `offset` of its text. An update
    /// that starts past what this view holds, because it joined in the middle of the
    /// message, is skipped; the completed message fills the gap. It costs the delta,
    /// not the text that arrived before it.
    fn message_delta(&mut self, index: u32, offset: u64, delta: &str, size: Size) -> Step {
        let held = self
            .message
            .as_ref()
            .filter(|message| message.index == index)
            .map_or("", Message::received);
        let Some(offset) =
            usize::try_from(offset).ok().filter(|offset| held.get(..*offset).is_some())
        else {
            return Step::default();
        };
        self.message_with(index, false, size, |message| message.receive_at(offset, delta))
    }

    fn message_text(&mut self, index: u32, text: &str, complete: bool, size: Size) -> Step {
        self.message_with(index, complete, size, |message| message.receive(text))
    }

    /// Message `index` takes text through `receive`, after the message before it ends.
    fn message_with(
        &mut self,
        index: u32,
        complete: bool,
        size: Size,
        receive: impl FnOnce(&mut Message),
    ) -> Step {
        if index < self.next_index {
            return Step::default();
        }
        // NOTE: the `⇄` line and the chip row that wait in the live zone stand before
        // the reply.
        self.release_start();
        let mut committed = String::new();
        if self.message.as_ref().is_some_and(|message| message.index != index) {
            committed.push_str(&self.finish_message());
        }
        // NOTE: on a terminal the blank line before the text waits for its form: a lane
        // note has none (`answer_held`, `note_held`).
        if self.message.is_none() {
            if !self.terminal() && self.raw_messages > 0 {
                committed.push('\n');
            }
            self.message = Some(Message::new(index, self.options_at(size)));
        }
        let terminal = self.terminal();
        let mut held = false;
        if let Some(message) = &mut self.message {
            receive(message);
            // On a terminal the text goes into the renderer at the pace of the frames.
            if !terminal {
                committed.push_str(&message.push_all());
            }
            message.complete |= complete;
            held = message.held();
        }
        // NOTE: a held text stays held after its end, until the event that decides its
        // form (`format::fold::Talk`).
        if complete && !held {
            committed.push_str(&self.finish_message());
        }
        if !terminal {
            return Step { out: committed, ..Step::default() };
        }
        // NOTE: not `stage`, which would push the waiting text of this message before
        // the output that comes ahead of it. The run of folded calls stands before the
        // message.
        self.flush_fold();
        self.pending.push_str(&committed);
        self.dirty = true;
        Step::default()
    }

    /// Finishes the current message and returns the rest of its output.
    fn finish_message(&mut self) -> String {
        let Some(message) = self.message.take() else {
            return String::new();
        };
        self.next_index = message.index.saturating_add(1);
        let text = message.received();
        let open_line = !text.is_empty() && !text.ends_with('\n');
        // NOTE: a held text is an answer here: every way out of the follow writes it.
        let mut rest = if message.held() {
            self.spacing.before(Block::Message).to_owned()
        } else {
            String::new()
        };
        rest.push_str(&message.finish());
        if !self.terminal() {
            self.raw_messages += 1;
            if open_line {
                rest.push('\n');
            }
        }
        self.kept.noting = false;
        rest.push_str(&self.after_held());
        rest.push_str(&self.after_answer());
        rest
    }

    /// Writes the held text as an answer, with the mark: the blocks that the renderer
    /// committed so far, then the blocks that waited for it. The rest of the text
    /// streams as it comes; a text that ended is finished.
    fn answer_held(&mut self) {
        let Some(message) = self.message.as_mut().filter(|message| message.held()) else {
            return;
        };
        if message.complete {
            let committed = self.finish_message();
            self.pending.push_str(&committed);
        } else {
            let held = message.release();
            self.pending.push_str(self.spacing.before(Block::Message));
            self.pending.push_str(&held);
            self.kept.noting = false;
            let after = self.after_held();
            self.pending.push_str(&after);
        }
        self.dirty = true;
    }

    /// Writes the held text as one lane note row (`format::fold::note_row`): no blank
    /// line stands between it and the call after it, and the run of folded calls ends.
    fn note_held(&mut self) {
        let Some(message) = self.message.take() else { return };
        self.next_index = message.index.saturating_add(1);
        self.kept.noting = false;
        let options = self.options_of(Block::Row, self.size);
        let row = self.lane_note(message.received(), &options);
        if !row.is_empty() {
            self.pending.push_str(self.spacing.before(Block::Row));
            self.pending.push_str(&self.laned(Block::Row, &row));
        }
        let after = self.after_held();
        self.pending.push_str(&after);
        let after = self.after_answer();
        self.pending.push_str(&after);
        self.dirty = true;
    }

    /// The rows of a lane note of `text` in the options of the lane: one row cut after a
    /// whole word (`format::fold::note_row`), or the whole text in the full form
    /// (`render.calls = "full"`, `format::fold::whole_note`).
    fn lane_note(&self, text: &str, lane: &RenderOptions) -> String {
        if self.look.full {
            whole_note(text, self.home.as_deref(), lane)
        } else {
            note_row(text, self.home.as_deref(), lane)
        }
    }

    /// Gives the held text its form when `event` decides it (`format::fold::Talk`).
    fn decide_held(&mut self, event: &Event) {
        let Some(message) = self.message.as_mut().filter(|message| message.held()) else {
            return;
        };
        // NOTE: the text that arrived since the last frame counts too; a held text
        // writes nothing here.
        message.push_all();
        let columns = usize::from(effective_width(self.size));
        let rows = message.held_rows(columns, self.options.width_method());
        match Talk::new(rows, Talk::room(self.size.rows)).next(Some(event)) {
            Some(Form::Note) => self.note_held(),
            Some(Form::Answer) => self.answer_held(),
            None => {}
        }
    }

    /// Clears the question when it was about `call_id`; true when it was.
    fn settle(&mut self, call_id: CallId) -> bool {
        let settled = self.asking == Some(call_id);
        if settled {
            self.asking = None;
        }
        settled
    }

    /// Follows `next`, a prompt that this view queued, after the turn before it ended:
    /// it waits behind the running turn until it starts.
    fn advance(&mut self, next: Queued) {
        self.turn = next.turn;
        self.queued = true;
        self.message = None;
        self.next_index = 0;
        self.blocking.clear();
        self.interactive.clear();
        self.in_project = false;
        self.started_at = None;
        self.draft_boundary = None;
        self.interrupting = false;
        self.resent_note = false;
        self.kept.calls = 0;
        self.kept.web = web::Web::default();
        self.ending.home_changes.clear();
        self.ending.full_exits.clear();
        if let Some(input) = &mut self.input {
            input.prompt = Some(next.text);
        }
        if self.terminal() {
            // The next turn has the same conversation, so the same context until it
            // counts again.
            let context = self.status.as_ref().and_then(|status| status.context().copied());
            let mut status = Status::new(self.look.motion);
            status.set(State::Queued);
            status.set_away(self.away);
            status.set_another_turn(self.another_turn);
            status.set_scope(self.shown_scope());
            if let Some(context) = context {
                status.set_context(context);
            }
            self.status = Some(status);
        }
        self.dirty = true;
    }

    /// `text` for stderr when stdout is not a terminal, on a line of its own: an open
    /// echo line ends first.
    fn raw_err(&mut self, text: String) -> String {
        if std::mem::take(&mut self.echo_line) { format!("\n{text}") } else { text }
    }

    /// Writes `committed` once: through the live zone on a terminal, as it is
    /// otherwise.
    fn commit(&mut self, committed: String) -> Step {
        if self.terminal() {
            self.stage(&committed);
            Step::default()
        } else {
            Step { out: committed, ..Step::default() }
        }
    }

    /// `text` as a block of `kind`: on a terminal to the scrollback, a block of work in
    /// the lane ([`laned`](Self::laned)), otherwise to stderr.
    fn placed(&mut self, kind: Block, text: &str) -> Step {
        if !self.terminal() {
            let text = format!("{}{text}", self.err_spacing.before(kind));
            return Step { err: self.raw_err(text), ..Step::default() };
        }
        let laned = self.laned(kind, text);
        self.spaced(kind, laned);
        Step::default()
    }

    /// Stages `text`, a block of `kind`, after the blank rows that it takes. While the
    /// text of the model is held, the block waits for its form, and its blank rows are
    /// counted after that form ([`after_held`](Self::after_held)).
    fn spaced(&mut self, kind: Block, text: String) {
        if self.message.as_ref().is_some_and(Message::held) {
            self.kept.after_held.push((Some(kind), text));
            self.dirty = true;
            return;
        }
        let mut committed = self.spacing.before(kind).to_owned();
        committed.push_str(&text);
        self.stage(&committed);
    }

    /// The blocks that waited for the form of the held text, each after its blank rows.
    fn after_held(&mut self) -> String {
        let mut out = String::new();
        for (kind, text) in std::mem::take(&mut self.kept.after_held) {
            if let Some(kind) = kind {
                out.push_str(self.spacing.before(kind));
            }
            out.push_str(&text);
        }
        out
    }

    /// The options of a block of `kind` at `size`: for a block of work, the options of
    /// the lane (`format::lane_options`), whose width leaves the lane out; for the rest,
    /// the window's.
    fn options_of(&self, kind: Block, size: Size) -> RenderOptions {
        let options = self.options_at(size);
        if kind.work() { format::lane_options(&options) } else { options }
    }

    /// `text`, a block of `kind` that [`options_of`](Self::options_of) made, where the
    /// terminal shows it: a block of work stands in the lane, [`format::LANE`] columns
    /// in, and an empty row stays empty. Off a terminal nothing moves (D18).
    fn laned(&self, kind: Block, text: &str) -> String {
        if kind.work() && self.terminal() {
            format::lane_rows(text, format::LANE)
        } else {
            text.to_owned()
        }
    }

    /// Keeps `committed` for the next frame, after the text that the current message
    /// still holds back, and marks the live zone for that frame.
    fn stage(&mut self, committed: &str) {
        // NOTE: the `⇄` line and the chip row that wait in the live zone stand before any
        // other block.
        self.release_start();
        // NOTE: a block that comes while the text of the model is held decides nothing
        // (rule 4 of `Talk`): it waits for the form of the text and stands after it.
        if self.message.as_ref().is_some_and(Message::held) {
            self.kept.after_held.push((None, committed.to_owned()));
            self.dirty = true;
            return;
        }
        // NOTE: the run of folded calls ends with anything that is written after it.
        if !committed.is_empty() {
            self.flush_fold();
        }
        if !committed.is_empty()
            && let Some(message) = &mut self.message
        {
            let held = message.push_all();
            self.pending.push_str(&held);
        }
        self.pending.push_str(committed);
        self.dirty = true;
    }

    /// The live zone above the status row at `now`: the current message's live text,
    /// the row of the run of folded calls and the open view of Ctrl+O, the running
    /// call's line, the last lines of its output and the input it waits for, then the
    /// question when one is pending. Also gives the byte where the rows of the open
    /// view of Ctrl+O go, which [`draw`](Self::draw) inserts as the room that the rest
    /// leaves lets them.
    fn live_body(&self, size: Size, now: Timestamp) -> (String, Option<usize>) {
        let options = self.options_at(size);
        // NOTE: the rows of work stand in the lane, rendered in its options (`laned`).
        let lane = self.options_of(Block::Row, size);
        // NOTE: the first rows of the live zone under the prompt line get the blank row
        // that they get when they are written, so the zone does not move then (LN6
        // "Layout").
        let mut live = self.start_live(&options);
        if !live.is_empty() {
            live.insert_str(0, self.spacing.peek(Block::Row));
        }
        let mut last_row = !live.is_empty();
        let prose_start = live.len();
        if let Some(message) = &self.message {
            if !message.held() {
                live.push_str(&message.live());
            } else if self.kept.noting {
                // NOTE: the form that the text gets when the call starts (LN4-Talk).
                let row = self.lane_note(message.received(), &lane);
                if !row.is_empty() {
                    live.push_str(self.spacing.peek(Block::Row));
                    live.push_str(&self.laned(Block::Row, &row));
                    last_row = true;
                }
            } else {
                let text = message.live();
                if !text.is_empty() {
                    live.push_str(self.spacing.peek(Block::Message));
                    live.push_str(&text);
                    last_row = false;
                }
            }
        }
        let prose_end = (!self.kept.noting).then_some(live.len()).filter(|end| *end > prose_start);
        let fold = self.laned(Block::Row, &self.kept.fold.live(&lane));
        if !fold.is_empty() {
            if live.is_empty() {
                live.push_str(self.spacing.peek(Block::Row));
            }
            live.push_str(&fold);
            last_row = true;
        }
        // NOTE: the open view of Ctrl+O stands under the row of the run that it opens,
        // and hides while a card shows: the card is the last thing on the screen.
        let card = self.question.as_ref().is_some_and(|shown| !shown.committed);
        let opened = self.kept.fold.made(effective_width(size)) && !self.ended && !card;
        let fold_view = opened.then(|| {
            if prose_end == Some(live.len()) {
                live.push('\n');
            } else if !last_row {
                live.push_str(self.spacing.peek(Block::Row));
            }
            let at = live.len();
            // NOTE: a blank row under the view sets it apart from the running call and
            // the status row (frames `ctrl-o-*`).
            live.push('\n');
            last_row = true;
            at
        });
        // NOTE: the unread steers and the queued prompts stand above the call row or the
        // status row, whichever the live zone shows (the rules of TM-Live).
        let pending = self
            .input
            .as_ref()
            .filter(|_| !self.ended)
            .map(|input| input.pending(&options, effective_width(size)))
            .unwrap_or_default();
        let call_row = self.call_shown() && self.call.is_some();
        if call_row {
            live.push_str(&pending);
        }
        let mut work = String::new();
        if self.call_shown()
            && let Some(call) = &self.call
        {
            // NOTE: rows of work right before it are its lane: no blank row between.
            if !last_row || !pending.is_empty() {
                work.push_str(self.spacing.peek(Block::Call));
            }
            let spinner = match &self.status {
                Some(status) => status.spinner(now, options.glyphs()),
                None => spinner(self.look.motion, 0, options.glyphs()),
            };
            // NOTE: a command that waits for input shows no gauge on its row: the
            // answer line or the offer under it is what the row is about (TM-Live 21
            // to 24).
            let waits = self
                .running
                .as_ref()
                .is_some_and(|running| running.asking.is_some() || running.hinted);
            let context = self.status.as_ref().and_then(Status::context).filter(|_| !waits);
            let full = self.status.as_ref().is_some_and(Status::full);
            work.push_str(&call.running(spinner, now, full, context, self.another_turn, &lane));
        }
        if let Some(running) = &self.running {
            work.push_str(&call::tail(&running.lines, self.home.as_deref(), &lane));
            if let Some(kind) = running.asking {
                let command = self.commands.get(&running.call_id).map(String::as_str);
                let line = kind.line(command.and_then(program), lane.glyphs());
                work.push_str(&waits::piece_row(&line, &lane));
                work.push_str(&waits::echo_row(
                    kind.shown().then_some(running.typed.as_str()),
                    &lane,
                ));
            } else if running.hinted && !self.question_pending() {
                work.push_str(&waits::piece_row(
                    &[(silence_hint(lane.glyphs()), Tone::Dim)],
                    &lane,
                ));
            }
        }
        // NOTE: also after the end of the turn, while `efr` stays open for it.
        if let Some(left) = &self.left {
            work.push_str(&left.live(&lane));
        }
        live.push_str(&self.laned(Block::Row, &work));
        if let Some(shown) = &self.question {
            // NOTE: an open answer line is the tail of the live zone, with the cursor.
            if shown.committed {
                if !shown.typing() {
                    live.push_str(&card::footer_row(&shown.footer, &options));
                }
            } else {
                live.push_str(self.spacing.peek(Block::Question));
                shown.push_card(&mut live, &options);
            }
        }
        if !call_row {
            live.push_str(&pending);
        }
        // NOTE: a blank row stands between the text of the model and the rows under it,
        // as between prose and a row in the scrollback (LN4-Talk, `note-live-1`).
        if prose_end == Some(live.len()) && self.status.is_some() && !self.ended {
            live.push('\n');
        }
        (live, fold_view)
    }
}

/// The live zone of a view: its frames write only what changed.
#[cfg(not(test))]
fn live_zone(method: WidthMethod) -> LiveZone {
    LiveZone::new(method)
}

/// The live zone of a view in the tests: its frames erase the whole live zone and write
/// it again. NOTE: the view tests read the text of a frame or play it on screens that
/// know only such frames. The frames that write only what changed leave the same screen
/// (`live::tests`, `tests/changes.rs`), and [`TurnView::writing_changes`] gives a test
/// those.
#[cfg(test)]
fn live_zone(method: WidthMethod) -> LiveZone {
    LiveZone::whole(method)
}

/// What turns the echo `shown` into `text` on a line that a terminal shows: each
/// character after their common start is erased with Backspace, space, Backspace per
/// column it takes, then the rest of `text` is written. The text never holds a control
/// character: the answer line drops them.
fn echo_edit(shown: &str, text: &str) -> String {
    let common = shown
        .char_indices()
        .zip(text.chars())
        .find(|((_, a), b)| a != b)
        .map_or_else(|| shown.len().min(text.len()), |((at, _), _)| at);
    // Both strings share their first `common` bytes, which end on a character boundary.
    let (Some(removed), Some(added)) = (shown.get(common..), text.get(common..)) else {
        return String::new();
    };
    let mut edit = String::new();
    for c in removed.chars().rev() {
        for _ in 0..c.width().unwrap_or(0) {
            edit.push_str("\x08 \x08");
        }
    }
    edit.push_str(added);
    edit
}

/// `text` painted as `tone`, as one row with its newline: one logical line, never cut
/// for the width (TM-Narrow), so a row wider than the screen wraps where the terminal
/// wraps it.
fn rows(text: &str, tone: Tone, options: &RenderOptions) -> String {
    piece_rows(&[(text.to_owned(), tone)], options)
}

/// [`rows`] of `pieces`, each in its own tone.
fn piece_rows(pieces: &[(String, Tone)], options: &RenderOptions) -> String {
    format::own_line(pieces, options)
}

/// The last line of `tail` with text in it, without the spaces around it; empty when
/// there is none.
fn last_line(tail: &str) -> String {
    tail.lines().rev().map(str::trim).find(|line| !line.is_empty()).unwrap_or("").to_owned()
}

/// The line of `tail` that the cursor is on: the text after its last line break,
/// trimmed. Empty when `tail` ends with a line break, as the output of `grep password`
/// or `cat` does.
fn open_line(tail: &str) -> &str {
    tail.rsplit('\n').next().unwrap_or_default().trim()
}

/// An approval request as the view shows it.
struct Request<'a> {
    /// It is an approval of the turn that the followed one waits behind.
    blocking: bool,
    summary: &'a str,
    diff: Option<&'a str>,
    /// What the call would do outside the sandbox, for an exit.
    exit: Option<&'a ExitInfo>,
    /// How long the question waits before the call does not run, when it has a fixed
    /// limit, such as a delete that full mode guarded up to v0.0.16.
    expires_in_secs: Option<u32>,
    /// Why the turn's mode asks, in the daemon's words, for the `why` row of a question
    /// that has no other.
    reason: Option<&'a str>,
}

/// True for an event after which the drafts made before it show nothing new: the end
/// of the text of a message, the start of a tool call (after the whole answer of the
/// model), and the end of a turn. The daemon drops old drafts by the same rule. NOTE:
/// the start of a web step too: the message before it is complete, and reasoning that
/// a draft made before it belongs to the phase that the step ended.
fn ends_drafts(event: &Event) -> bool {
    matches!(
        event,
        Event::AssistantMessageCompleted { .. }
            | Event::ToolCallStarted { .. }
            | Event::WebCallStarted { .. }
            | Event::TurnCompleted { .. }
            | Event::TurnFailed { .. }
            | Event::TurnInterrupted { .. }
            | Event::TurnCancelled { .. }
    )
}

#[cfg(test)]
mod tests;
