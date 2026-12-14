//! One hidden shell: the actor that owns its state, its runs and its end.
//!
//! Every byte the shell prints reaches the actor in stream order (`Msg::Chunk`), and
//! the actor scans it for marks itself, so a run sees each mark exactly between the
//! bytes before and after it; nothing depends on two channels agreeing on an order.
//! The logic lives in [`SessionCore`], which does no IO and so is tested with plain
//! byte strings; [`SessionActor`] wraps it with the channels, the startup timer and
//! the shutdown.

use std::collections::VecDeque;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use bytes::Bytes;
use efr_holder::{ChildStatus, HolderError, PtyHolder, Signal, SignalTarget, Size};
use efr_protocol::{
    ApprovedBy, CallId, ConversationId, InputWait, PtyId, SecretText, Seq, ShellCall,
    ShellCommandEnd,
};
use efr_screen::{ScreenHandle, SemanticPromptEvent, ShellMark, ShellMarkKind, ShellMarkScanner};
use efr_stdx::time::{Clock, Sleep, Stopwatch};
use jiff::Timestamp;
use tokio::sync::{mpsc, oneshot, watch};
use tokio::task::JoinHandle;

use crate::adopt::{Adoption, Tee};
use crate::capture::Kept;
use crate::input::{self, InputWatch, Look, Offer, Probe, Quiet, Waiting};
use crate::modes::{Job, Terminal};
use crate::reads::ShellReads;
use crate::run::{
    Check, Delimiter, FORGET_CREDENTIALS, Facts, MarkRun, MarkStep, Progress, RunMode, RunOutput,
    SandboxWatch, marked_line, wrapped_line,
};
use crate::sentinel::{SentinelRun, sentinel_line};
use crate::{
    LeftRunning, Phase, SandboxRun, ShellError, ShellNotice, ShellObserver, ShellState, sandbox,
};

/// The most marks of a sandboxed run that the state holds back between its `C` and its
/// end mark. The trusted shell prints a handful there when the wrapper never ran, which
/// the state then takes after all; only sandboxed code prints more, and then the state
/// takes none of them.
const HELD_MARKS: usize = 16;

/// How many messages may wait for a session's actor.
pub(crate) const INBOX_CAPACITY: usize = 64;

/// The key the integration binds to send-break, which cancels an unfinished line at a
/// continuation prompt.
const CANCEL_LINE: &[u8] = b"\x1b[efr-cancel~";

/// What a session's actor is asked to do.
#[derive(Debug)]
pub(crate) enum Msg {
    /// Bytes the shell printed, starting at stream offset `start`.
    Chunk { start: Seq, bytes: Bytes },
    /// The holder reaped the shell.
    Exited(Option<ChildStatus>),
    /// Type a command and answer when it ends.
    Run(RunOrder),
    /// Stop waiting for a run whose caller timed out; `left` when its command was left
    /// running at its timeout.
    Detach { id: u64, left: bool, reply: oneshot::Sender<Detached> },
    /// Tell the shell's state.
    State { reply: oneshot::Sender<ShellState> },
    /// Tell what a look at run `id` needs, also when its command was left running;
    /// `None` once the command ended, or its run was left another way.
    Probe { id: u64, reply: oneshot::Sender<Option<Probe>> },
    /// The wait that run `id` reported last changed: its kind and the process group of
    /// the job that waits, as the look read it, or `None` when nothing waits, with the
    /// cursor's row of the screen while it waits.
    Waiting { id: u64, waiting: Option<Waiting>, prompt: String },
    /// The command of run `id`, left running, is being stopped for `how`; `None` takes
    /// that back, when the stop did not go out.
    Stopping { id: u64, how: Option<ShellCommandEnd> },
    /// Mark the command left running of `call` as being stopped for `how`, and tell what
    /// to signal.
    Stop {
        call: CallId,
        how: ShellCommandEnd,
        reply: oneshot::Sender<Result<StopTarget, ShellError>>,
    },
    /// Hand run `id`, whose command runs, to a background job: the session keeps it as
    /// its adopted run, sends its output to `tee` from now on, and answers its end on
    /// the run's reply channel. The reason says why it cannot move.
    Adopt { id: u64, tee: Tee, reply: oneshot::Sender<Result<Adoption, &'static str>> },
    /// Hand the command that `call` left running to a background job (OQS16): the
    /// session keeps it as its adopted run, sends its output to `tee` from now on, and
    /// answers its end on `end`. The reason says why it cannot move.
    AdoptLeft {
        call: CallId,
        tee: Tee,
        end: oneshot::Sender<Result<RunEnd, ShellError>>,
        reply: oneshot::Sender<Result<LeftAdoption, &'static str>>,
    },
    /// Type `text` for the running command of `call`, if it waits for such input, or,
    /// with `manual`, if the job that the last look saw holds the terminal. `Debug` shows no text:
    /// `SecretText` hides it.
    Answer {
        call: CallId,
        text: SecretText,
        hidden: bool,
        manual: bool,
        reply: oneshot::Sender<Result<(), ShellError>>,
    },
}

/// One run, as the caller hands it to the actor.
#[derive(Debug)]
pub(crate) struct RunOrder {
    pub(crate) id: u64,
    pub(crate) command: String,
    pub(crate) mode: RunMode,
    pub(crate) output_limit: usize,
    /// The tool call that runs the command, whose answers may reach it.
    pub(crate) call: Option<CallId>,
    /// Make the shell forget the cached sudo and doas credentials when the run ends.
    pub(crate) forget_credentials: bool,
    /// Make the shell forget them before the line, too; a shell without the
    /// integration fails the run before the line.
    pub(crate) forget_before: bool,
    /// The sentinel token, drawn by the caller from the injected generator.
    pub(crate) token: String,
    /// The auto mode's call, whose command is in its `line` file already.
    pub(crate) sandbox: Option<SandboxRun>,
    /// When the caller asked for the run.
    pub(crate) since: Timestamp,
    /// Who approved the call.
    pub(crate) approved_by: Option<ApprovedBy>,
    pub(crate) reply: oneshot::Sender<Result<RunEnd, ShellError>>,
    pub(crate) progress: watch::Sender<Progress>,
}

/// A run that ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RunEnd {
    pub(crate) output: RunOutput,
    pub(crate) cwd: PathBuf,
    pub(crate) delimiter: Delimiter,
}

/// The answer to [`Msg::Detach`].
#[derive(Debug)]
pub(crate) enum Detached {
    /// The run had already ended; its answer is on its reply channel.
    Gone,
    /// The run was still waiting for a prompt and was dropped without being typed.
    Unstarted,
    /// The run was typed and goes on without a caller.
    Running {
        kept: Kept,
        range: Option<Range<Seq>>,
        last_output: Option<Timestamp>,
        cwd: PathBuf,
        delimiter: Delimiter,
    },
}

/// Whether the shell still runs; the actor publishes it, handles watch it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Life {
    Running,
    Ended(Option<ChildStatus>),
}

/// What an answer for the running command of a call is checked against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Answerable {
    /// The wait that the run reported last with the process group of its job.
    pub(crate) waiting: Option<Waiting>,
    /// Which waits the run reports.
    pub(crate) offer: Offer,
    /// The process group in the terminal's foreground at the last look while the
    /// command ran.
    pub(crate) looked: Option<u32>,
    /// The command runs in the auto mode's sandbox, which no hidden answer reaches.
    pub(crate) contained: bool,
    /// The command was left running at its run's timeout; only an answer to a wait
    /// that a look reported reaches it, never a manual one.
    pub(crate) left: bool,
}

/// What a stop of a command left running signals: the job whose wait was reported, or
/// the one that the last look saw.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StopTarget {
    /// The run's id.
    pub(crate) id: u64,
    /// The process group of that job; `None` when no look saw one.
    pub(crate) group: Option<u32>,
}

/// Which run a [`Check`] belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Target {
    Active(u64),
    Orphan,
    Adopted,
}

/// A check of a sandboxed run's end that the actor runs after the chunk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CheckOrder {
    target: Target,
    check: Check,
    /// The call's dir.
    pub(crate) dir: PathBuf,
}

/// Where [`SessionCore::submit`] puts a run.
enum Placement {
    Now(Delimiter),
    Wait,
    Refuse,
}

struct Active {
    id: u64,
    call: Option<CallId>,
    /// The first [`LEFT_COMMAND_CHARS`] characters of the line.
    command: String,
    /// When the caller asked for the run.
    since: Timestamp,
    approved_by: Option<ApprovedBy>,
    machine: Machine,
    reply: oneshot::Sender<Result<RunEnd, ShellError>>,
    progress: watch::Sender<Progress>,
    /// True once the caller was told that the command runs.
    started: bool,
    /// How many answers were typed for this run.
    answers: u64,
    /// The wait that the run reported last with the process group of its job; `None`
    /// while it reports none. Only that job gets an answer, and only of that kind.
    waiting: Option<Waiting>,
    /// Which waits the run reports. A run that reports hidden waits only types into a
    /// shell or a REPL that reads command lines, so it takes no manual answer.
    offer: Offer,
    /// The process group of the job in the terminal's foreground at the last look while
    /// the command ran; `None` before the first such look and while the shell itself
    /// held the terminal then. A manual answer reaches only that job.
    looked: Option<u32>,
    /// The cursor's row of the screen at the last change of the wait.
    prompt: String,
    /// Since the line was typed, and since the command started, for the `phase` lines.
    typed: Stopwatch,
    ran: Option<Stopwatch>,
}

impl Active {
    /// Tells the caller once that the command runs, so it starts to look for input.
    fn note_start(&mut self) {
        if !self.started && self.machine.running() {
            self.started = true;
            self.progress.send_modify(|progress| progress.started = true);
            tracing::debug!(call_id = ?self.call, phase = "shell_typing", elapsed_ms = %self.typed, "phase=shell_typing elapsed_ms={}", self.typed);
            self.ran = Some(Stopwatch::start());
        }
    }
}

/// A typed run whose caller stopped waiting, as when its timeout passed: its command
/// goes on in the shell, which takes no other marked line until it ends. It keeps what
/// is known of the run, so its call, its line and its start can be told.
struct Orphan {
    /// The run's id, which a look names.
    id: u64,
    machine: Machine,
    call: Option<CallId>,
    /// The first [`LEFT_COMMAND_CHARS`] characters of the line.
    command: String,
    /// When the caller asked for the run.
    started: Timestamp,
    /// The command runs in the auto mode's sandbox.
    contained: bool,
    approved_by: Option<ApprovedBy>,
    /// Which waits the run reports.
    offer: Offer,
    /// The wait that the run reported last, with the process group of its job.
    waiting: Option<Waiting>,
    /// The process group in the terminal's foreground at the last look while the
    /// command ran.
    looked: Option<u32>,
    /// The cursor's row of the screen at the last change of the wait.
    prompt: String,
    /// How many answers were typed for the run.
    answers: u64,
    /// Why the command is being stopped, once efr or the user stopped it.
    stopping: Option<ShellCommandEnd>,
    /// The caller left the run at its timeout: the command was left running, and the
    /// session tells of it. A run whose caller went away, or that is being stopped
    /// because nobody can answer its hidden wait, is not.
    left: bool,
}

impl Orphan {
    fn of(active: Active, left: bool) -> Self {
        Orphan {
            id: active.id,
            contained: active.machine.contained(),
            machine: active.machine,
            call: active.call,
            command: active.command,
            started: active.since,
            approved_by: active.approved_by,
            offer: active.offer,
            waiting: active.waiting,
            looked: active.looked,
            prompt: active.prompt,
            answers: active.answers,
            stopping: None,
            left,
        }
    }

    fn input(&self) -> InputWait {
        self.waiting.map_or(InputWait::None, Waiting::input)
    }

    fn looks_secret(&self) -> bool {
        self.waiting.is_some_and(|waiting| waiting.looks_secret)
    }

    /// The public view of a command left running.
    fn view(&self) -> Option<LeftRunning> {
        if !self.left {
            return None;
        }
        Some(LeftRunning {
            call: self.call,
            command: self.command.clone(),
            since: self.started,
            contained: self.contained,
            input: self.input(),
            looks_secret: self.looks_secret(),
            prompt: self.prompt.clone(),
            approved_by: self.approved_by,
        })
    }
}

/// A run that a background job adopted: its command goes on, its output goes to the
/// job, and its end answers the run's reply channel, which the job holds now.
struct Adopted {
    /// The run's id, which a look names.
    id: u64,
    /// Only a marked run moves: a sentinel run types into whatever holds the terminal.
    run: MarkRun,
    reply: oneshot::Sender<Result<RunEnd, ShellError>>,
    tee: Tee,
}

/// Why a run cannot move: its command has not started yet.
pub(crate) const NOT_STARTED: &str = "the call has not started";

/// Why a command left running cannot move: the hidden shell no longer runs it.
pub(crate) const NOT_LEFT: &str = "the command no longer runs in the hidden shell";

/// A command left running that a background job adopted (OQS16), with what the watch of
/// the adopted run needs.
#[derive(Debug)]
pub(crate) struct LeftAdoption {
    /// The run's id, which a look names.
    pub(crate) id: u64,
    /// Which waits the run reports.
    pub(crate) offer: Offer,
    /// The command runs in the auto mode's sandbox.
    pub(crate) contained: bool,
    pub(crate) adoption: Adoption,
}

/// Why a run cannot move: it ended, or it is no run of this shell.
pub(crate) const ENDED: &str = "the call ended";

/// How many characters of its line a run keeps for the time that its command runs on
/// without a caller, as a background job's command is cut.
pub(crate) const LEFT_COMMAND_CHARS: usize = 200;

/// The first [`LEFT_COMMAND_CHARS`] characters of `command`.
fn head(command: &str) -> String {
    command.chars().take(LEFT_COMMAND_CHARS).collect()
}

enum Machine {
    Marks(MarkRun),
    Sentinel(SentinelRun),
}

impl Machine {
    fn delimiter(&self) -> Delimiter {
        match self {
            Machine::Marks(_) => Delimiter::Marks,
            Machine::Sentinel(_) => Delimiter::Sentinel,
        }
    }

    /// True between the command's start and its end.
    fn running(&self) -> bool {
        match self {
            Machine::Marks(run) => run.running(),
            Machine::Sentinel(run) => run.running(),
        }
    }

    /// True while the stream's marks may be sandboxed code's.
    fn shields(&self) -> bool {
        matches!(self, Machine::Marks(run) if run.shields())
    }

    /// True for a sandboxed run that is contained, not an exit child.
    fn contained(&self) -> bool {
        matches!(self, Machine::Marks(run) if run.contained())
    }

    /// True for a run of a call through the sandbox's launcher.
    fn sandboxed(&self) -> bool {
        matches!(self, Machine::Marks(run) if run.sandbox_dir().is_some())
    }

    /// True when the shell must forget the cached credentials once the run ends.
    fn forgets_credentials(&self) -> bool {
        match self {
            Machine::Marks(run) => run.forgets_credentials(),
            Machine::Sentinel(run) => run.forgets_credentials(),
        }
    }
}

/// What a session's runs do, as its actor publishes it after each message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Activity {
    /// No run is active, waits or was left running.
    pub(crate) free: bool,
    /// A run of a call through the sandbox's launcher is active or was left running.
    pub(crate) sandboxed: bool,
    /// The shell has shown no marked prompt yet, and its startup timeout has not passed.
    pub(crate) starting: bool,
    /// A command line was typed into the shell.
    pub(crate) used: bool,
    /// The id of the run whose command goes on without a caller, if any.
    pub(crate) orphan: Option<u64>,
    /// A command left running waits for input: the shell takes no run until it ends.
    pub(crate) held_waiting: bool,
    /// The id of the run that a background job adopted, while its command goes on.
    pub(crate) adopted: Option<u64>,
}

impl Default for Activity {
    fn default() -> Self {
        Activity {
            free: true,
            sandboxed: false,
            starting: false,
            used: false,
            orphan: None,
            held_waiting: false,
            adopted: None,
        }
    }
}

/// The state and runs of one shell, without IO. Each method returns the bytes to
/// write to the shell.
pub(crate) struct SessionCore {
    conversation: ConversationId,
    state: ShellState,
    scanner: ShellMarkScanner,
    /// The stream offset after the last byte read: where the next typed line's echo
    /// and output begin.
    next: Seq,
    last_output: Option<Timestamp>,
    active: Option<Active>,
    queued: Option<RunOrder>,
    /// The run that a background job adopted, while its command goes on.
    adopted: Option<Adopted>,
    /// A background job adopted a run of this shell: the shell is no longer its
    /// conversation's, and its end is no `Exited` notice.
    adopted_shell: bool,
    /// A typed run whose caller stopped waiting, still read so that the next run knows
    /// when the shell is free again. Without it, a run detached before its `C` mark
    /// would leave the phase at `Ready` and the next line would be typed ahead into
    /// the running one.
    orphan: Option<Orphan>,
    /// A run that forgets credentials has ended: type [`FORGET_CREDENTIALS`] at the
    /// next ready prompt.
    forget_pending: bool,
    /// The warning that this shell cannot forget credentials was logged.
    forget_warned: bool,
    /// [`FORGET_CREDENTIALS`] went out at this prompt in the same step that starts a
    /// queued run, so a run that forgets before its line needs no second key. A run
    /// that comes later types its own key ([`submit`](Self::submit)).
    forgot_at_prompt: bool,
    /// A sandboxed run's end to check once the current chunk is read.
    check: Option<CheckOrder>,
    /// A command line was typed into the shell.
    used: bool,
    /// The marks that a sandboxed run held back from the state, newest last.
    held: VecDeque<ShellMarkKind>,
    /// The `aid` on the integration's own marks; `None` for a shell that got no id,
    /// where every mark counts.
    mark_id: Option<String>,
    /// A mark with [`mark_id`](Self::mark_id) came: from then on only such marks count.
    id_seen: bool,
    /// The last own mark started a prompt, so a `B`, which has no `aid`, is its end.
    own_prompt: bool,
    observer: Arc<dyn ShellObserver>,
}

impl SessionCore {
    pub(crate) fn new(
        conversation: ConversationId,
        state: ShellState,
        observer: Arc<dyn ShellObserver>,
    ) -> Self {
        SessionCore {
            conversation,
            state,
            scanner: ShellMarkScanner::new(),
            next: Seq::ZERO,
            last_output: None,
            active: None,
            queued: None,
            adopted: None,
            adopted_shell: false,
            orphan: None,
            forget_pending: false,
            forget_warned: false,
            forgot_at_prompt: false,
            check: None,
            used: false,
            held: VecDeque::new(),
            mark_id: None,
            id_seen: false,
            own_prompt: false,
            observer,
        }
    }

    /// The same session for a shell whose integration writes `mark_id` as the `aid` of
    /// its own marks. A mark of a command (a nested shell's, a printed recording's)
    /// then is output: it moves no state and ends no run.
    pub(crate) fn with_mark_id(mut self, mark_id: Option<String>) -> Self {
        self.mark_id = mark_id;
        self
    }

    pub(crate) fn state(&self) -> &ShellState {
        &self.state
    }

    pub(crate) fn pty_id(&self) -> PtyId {
        self.state.pty_id
    }

    /// True when no run is active, waits or was left running: a run submitted now
    /// waits for nothing but the prompt.
    pub(crate) fn is_free(&self) -> bool {
        self.active.is_none()
            && self.queued.is_none()
            && self.orphan.is_none()
            && self.adopted.is_none()
    }

    /// The command left running in the shell, if any.
    pub(crate) fn left_running(&self) -> Option<LeftRunning> {
        self.orphan.as_ref().and_then(Orphan::view)
    }

    /// The `shell` call whose run is active, which its caller still waits for: its
    /// turn view answers it. `None` for a run that names no call, and while a command
    /// left running holds the shell, which [`left_running`](Self::left_running) tells.
    pub(crate) fn running_call(&self) -> Option<ShellCall> {
        if self.orphan.as_ref().is_some_and(|orphan| orphan.left) {
            return None;
        }
        let active = self.active.as_ref()?;
        Some(ShellCall {
            call_id: active.call?,
            command: active.command.clone(),
            since: active.since,
        })
    }

    /// What the runs do now.
    pub(crate) fn activity(&self) -> Activity {
        Activity {
            free: self.is_free(),
            sandboxed: self.active.as_ref().is_some_and(|active| active.machine.sandboxed())
                || self.orphan.as_ref().is_some_and(|orphan| orphan.machine.sandboxed())
                || self.adopted.as_ref().is_some_and(|adopted| adopted.run.sandbox_dir().is_some()),
            starting: self.state.phase == Phase::Starting,
            used: self.used,
            orphan: self.orphan.as_ref().map(|orphan| orphan.id),
            held_waiting: self.held_by().is_some(),
            adopted: self.adopted.as_ref().map(|adopted| adopted.id),
        }
    }

    /// [`ShellError::HeldBy`] while a command left running waits for input. A run then
    /// would wait for the user, who answers or stops the command, and a line typed into
    /// whatever holds the terminal could answer its prompt.
    fn held_by(&self) -> Option<ShellError> {
        let orphan = self.orphan.as_ref().filter(|orphan| orphan.left)?;
        orphan.waiting?;
        Some(ShellError::HeldBy {
            conversation: self.conversation,
            command: orphan.command.clone(),
            waiting: orphan.input(),
        })
    }

    /// Takes a run: types it now, keeps it until the shell is free, or refuses it when
    /// another run is under way or an unfinished line waits for input. A run whose
    /// caller has stopped waiting is dropped, never typed: the turn that asked for it
    /// may have been interrupted, and an approved command must not run after that.
    pub(crate) fn submit(&mut self, order: RunOrder) -> Vec<Bytes> {
        // NOTE: a key that went out at this prompt may be minutes old, and the user's
        // own `sudo` in another terminal may have filled a shared cache since; a run
        // that forgets before its line types its own key.
        self.forgot_at_prompt = false;
        self.place(order)
    }

    /// [`submit`](Self::submit), also for a queued run that starts in the step that
    /// typed the forget key.
    fn place(&mut self, order: RunOrder) -> Vec<Bytes> {
        if order.reply.is_closed() {
            return Vec::new();
        }
        if self.active.is_some() || self.queued.is_some() {
            self.refuse(order);
            return Vec::new();
        }
        if let Some(error) = self.held_by() {
            let _ = order.reply.send(Err(error));
            return Vec::new();
        }
        // A sandboxed call needs the integration's wrapper and its marks: a shell
        // without them, or a line typed into whatever runs in the foreground, could run
        // the wrapper line nowhere it can be checked. Nothing is typed.
        if order.sandbox.is_some()
            && (order.mode == RunMode::Sentinel || self.state.phase == Phase::Unmarked)
        {
            let end = RunEnd {
                output: RunOutput::sandbox_refused(),
                cwd: self.state.cwd.clone(),
                delimiter: Delimiter::Marks,
            };
            let _ = order.reply.send(Ok(end));
            return Vec::new();
        }
        match self.placement(order.mode, order.forget_before) {
            Placement::Now(delimiter) => self.start(order, delimiter),
            Placement::Wait => {
                self.queued = Some(order);
                Vec::new()
            }
            Placement::Refuse => {
                self.refuse(order);
                Vec::new()
            }
        }
    }

    /// Whether a run in `mode` can be typed now; `forget_before` for a run that needs
    /// the forget key at a ready prompt before its line.
    fn placement(&self, mode: RunMode, forget_before: bool) -> Placement {
        // NOTE: an adopted command owns the terminal until its end; no run reaches this
        // shell then anyway, because it is out of its conversation's slot.
        if self.adopted.is_some() {
            return Placement::Wait;
        }
        // An orphaned sentinel run owns the foreground until its end marker. An
        // orphaned marked run holds the next marked line until its `D`, but a sentinel
        // run is meant for whatever runs in the foreground, such as a nested shell.
        match (self.orphan.as_ref().map(|orphan| &orphan.machine), mode) {
            (Some(Machine::Sentinel(_)), _) | (Some(Machine::Marks(_)), RunMode::Auto) => {
                return Placement::Wait;
            }
            _ => {}
        }
        // NOTE: between a command's end and the next prompt's `B`, where a pending forget
        // key goes out, a sentinel line also waits for that `B`. Typed now, it would be
        // read before the key, and the key would reach that line's command, which could
        // take it as part of an answer, or the drain before the next `D` would throw it
        // away and sudo would keep its credentials.
        // A run that forgets before its line waits for that `B` the same way, and for a
        // new shell's first prompt, which says whether the shell has the integration.
        if (self.forget_pending || forget_before)
            && matches!(self.state.phase, Phase::Finished | Phase::Prompting { .. })
        {
            return Placement::Wait;
        }
        if forget_before && self.state.phase == Phase::Starting {
            return Placement::Wait;
        }
        match (mode, self.state.phase) {
            (RunMode::Sentinel, _) | (_, Phase::Unmarked) => Placement::Now(Delimiter::Sentinel),
            (_, Phase::Ready) => Placement::Now(Delimiter::Marks),
            // Only the user can finish that line, at the attached screen.
            (_, Phase::Continuation) => Placement::Refuse,
            (_, Phase::Starting | Phase::Prompting { .. } | Phase::Running | Phase::Finished) => {
                Placement::Wait
            }
        }
    }

    /// Takes bytes the shell printed.
    pub(crate) fn chunk(&mut self, start: Seq, bytes: &[u8], now: Timestamp) -> Vec<Bytes> {
        self.last_output = Some(now);
        let base = start.get();
        let end = base.saturating_add(bytes.len() as u64);
        self.next = Seq::new(end);
        let slice = |from: u64, to: u64| {
            let offset = |at: u64| {
                usize::try_from(at.saturating_sub(base)).unwrap_or(bytes.len()).min(bytes.len())
            };
            &bytes[offset(from)..offset(to)]
        };
        let mut writes = Vec::new();
        let mut cursor = base;
        for mark in self.scanner.scan(bytes, start) {
            // The bytes of a command's own mark stay in the output, as the terminal
            // showed them.
            if !self.own(&mark.kind) {
                continue;
            }
            // A mark that began in an earlier chunk starts before this one.
            let before = mark.start.get().max(cursor);
            if before > cursor {
                self.bytes(Seq::new(cursor), slice(cursor, before));
            }
            self.mark(&mark, &mut writes);
            cursor = cursor.max(mark.end.get());
        }
        if cursor < end {
            self.bytes(Seq::new(cursor), slice(cursor, end));
        }
        writes.extend(self.start_queued());
        writes
    }

    /// What a look at run `id` needs from the session, with `job`, the job in the
    /// terminal's foreground that the actor read; for a run left at its timeout or
    /// adopted by a background job, what a look at its command needs. `None` once the command ended, or its run was left
    /// another way. While the command runs, the job's group is kept as the one a manual
    /// answer may reach.
    pub(crate) fn probe(&mut self, id: u64, job: Option<Job>) -> Option<Probe> {
        let last_output = self.last_output;
        let probe =
            |running, job, answers| Probe { running, last_output, job, answers, reading: None };
        if let Some(adopted) = self.adopted.as_ref().filter(|adopted| adopted.id == id) {
            return Some(probe(adopted.run.running(), job, 0));
        }
        let busy = self.active.is_some();
        if let Some(orphan) = self.orphan.as_mut().filter(|orphan| orphan.id == id && orphan.left) {
            // NOTE: while a run is active, such as a sentinel run typed into a shell that
            // the command started, the terminal is that run's: a wait there is its wait.
            let job = job.filter(|_| !busy);
            let running = orphan.machine.running();
            if running {
                orphan.looked = job.map(|job| job.group);
            }
            return Some(probe(running, job, orphan.answers));
        }
        let active = self.active.as_mut().filter(|active| active.id == id)?;
        let running = active.machine.running();
        if running {
            active.looked = job.map(|job| job.group);
        }
        Some(probe(running, job, active.answers))
    }

    /// Records the wait that run `id` reported with the process group of its job, or
    /// that nothing waits, and the cursor's row of the screen then. A change of a
    /// command left running is a notice.
    pub(crate) fn waiting(&mut self, id: u64, waiting: Option<Waiting>, prompt: String) {
        if let Some(active) = self.active.as_mut().filter(|active| active.id == id) {
            active.waiting = waiting;
            active.prompt = prompt;
            return;
        }
        let conversation = self.conversation;
        let Some(orphan) = self.orphan.as_mut().filter(|orphan| orphan.id == id && orphan.left)
        else {
            return;
        };
        if orphan.waiting == waiting && orphan.prompt == prompt {
            return;
        }
        orphan.waiting = waiting;
        orphan.prompt = prompt;
        self.observer.notice(ShellNotice::CommandInputChanged {
            conversation,
            call: orphan.call,
            input: orphan.input(),
            contained: orphan.contained,
            looks_secret: orphan.looks_secret(),
            prompt: orphan.prompt.clone(),
        });
        // A run that waits for the shell would wait for the user now.
        if let Some(error) = self.held_by()
            && let Some(order) = self.queued.take()
        {
            let _ = order.reply.send(Err(error));
        }
    }

    /// Records why the command of run `id`, left running, is being stopped.
    pub(crate) fn stopping(&mut self, id: u64, how: Option<ShellCommandEnd>) {
        if let Some(orphan) = self.orphan.as_mut().filter(|orphan| orphan.id == id) {
            orphan.stopping = how;
        }
    }

    /// Refuses an answer for `call` unless that call's command runs now; returns what an
    /// answer to it is checked against.
    pub(crate) fn answerable(&self, call: CallId) -> Result<Answerable, ShellError> {
        let conversation = self.conversation;
        if let Some(orphan) =
            self.orphan.as_ref().filter(|orphan| orphan.left && orphan.call == Some(call))
        {
            // A run that is active, such as a sentinel run typed into a shell that the
            // command started, holds the terminal.
            if self.active.is_some() {
                return Err(ShellError::NotWaiting { conversation, reason: "another call runs" });
            }
            if !orphan.machine.running() {
                return Err(ShellError::NotWaiting {
                    conversation,
                    reason: "the command does not run now",
                });
            }
            return Ok(Answerable {
                waiting: orphan.waiting,
                offer: orphan.offer,
                looked: orphan.looked,
                contained: orphan.contained,
                left: true,
            });
        }
        let Some(active) = &self.active else {
            return Err(ShellError::NoCall { conversation });
        };
        if active.call != Some(call) {
            return Err(ShellError::NotWaiting { conversation, reason: "another call runs" });
        }
        if !active.machine.running() {
            return Err(ShellError::NotWaiting {
                conversation,
                reason: "the command does not run now",
            });
        }
        Ok(Answerable {
            waiting: active.waiting,
            offer: active.offer,
            looked: active.looked,
            contained: active.machine.contained(),
            left: false,
        })
    }

    /// An answer was typed for the command of `call`.
    pub(crate) fn answered(&mut self, call: CallId) {
        if let Some(orphan) =
            self.orphan.as_mut().filter(|orphan| orphan.left && orphan.call == Some(call))
        {
            orphan.answers = orphan.answers.saturating_add(1);
        } else if let Some(active) = &mut self.active {
            active.answers = active.answers.saturating_add(1);
        }
    }

    /// Marks the command left running of `call` as being stopped for `how`; tells what
    /// to signal. [`ShellError::NoCall`] when no command of that call goes on.
    pub(crate) fn stop(
        &mut self,
        call: CallId,
        how: ShellCommandEnd,
    ) -> Result<StopTarget, ShellError> {
        let conversation = self.conversation;
        let orphan = self
            .orphan
            .as_mut()
            .filter(|orphan| orphan.left && orphan.call == Some(call))
            .ok_or(ShellError::NoCall { conversation })?;
        orphan.stopping = Some(how);
        let group = orphan.waiting.map(|waiting| waiting.group).or(orphan.looked);
        Ok(StopTarget { id: orphan.id, group })
    }

    /// Hands run `id` to a background job: from now on its output goes to `tee` and its
    /// end to the run's reply channel. Only a marked run whose command runs, reports
    /// visible waits and waits for nothing moves; else the reason says why not.
    pub(crate) fn adopt(&mut self, id: u64, tee: Tee) -> Result<Adoption, &'static str> {
        if self.queued.as_ref().is_some_and(|order| order.id == id) {
            return Err(NOT_STARTED);
        }
        let active = self.active.as_ref().filter(|active| active.id == id).ok_or(ENDED)?;
        if !active.machine.running() {
            return Err(NOT_STARTED);
        }
        // NOTE: a sentinel run types into whatever holds the terminal, such as a nested
        // shell, and its end is a line that the command can print too; a shell or a
        // REPL reads command lines. Neither is one command that a job can own.
        if !matches!(active.machine, Machine::Marks(_)) {
            return Err("the shell gives no marks for this command, so it cannot move");
        }
        if active.offer != Offer::All {
            return Err("a shell or a REPL cannot move");
        }
        if active.waiting.is_some() {
            return Err("the command waits for input; answer it first");
        }
        let Some(Active { machine: Machine::Marks(run), reply, .. }) = self.active.take() else {
            unreachable!("the active run was checked above as a marked run");
        };
        let (kept, range) = run.partial();
        let call_dir = run.sandbox_dir().map(PathBuf::from);
        self.adopted = Some(Adopted { id, run, reply, tee });
        self.adopted_shell = true;
        Ok(Adoption { kept, range, cwd: self.state.cwd.clone(), call_dir })
    }

    /// Hands the command that `call` left running to a background job, as [`adopt`]
    /// hands a running call (OQS16): from now on its output goes to `tee` and its end to
    /// `end`. Only a marked command that runs, reports visible waits, waits for nothing
    /// and is not being stopped moves; else the reason says why not. Its identity as a
    /// command left running ends with `how: moved`.
    ///
    /// [`adopt`]: Self::adopt
    pub(crate) fn adopt_left(
        &mut self,
        call: CallId,
        tee: Tee,
        end: oneshot::Sender<Result<RunEnd, ShellError>>,
    ) -> Result<LeftAdoption, &'static str> {
        let orphan = self
            .orphan
            .as_ref()
            .filter(|orphan| orphan.left && orphan.call == Some(call))
            .ok_or(NOT_LEFT)?;
        if !orphan.machine.running() {
            return Err(NOT_LEFT);
        }
        // NOTE: the rules of a running call's move: one command that a job can own,
        // with no wait that nobody could answer in a job (DS27).
        if !matches!(orphan.machine, Machine::Marks(_)) {
            return Err("the shell gives no marks for this command, so it cannot move");
        }
        if orphan.offer != Offer::All {
            return Err("a shell or a REPL cannot move");
        }
        if orphan.waiting.is_some() {
            return Err("the command waits for input; answer it first");
        }
        if orphan.stopping.is_some() {
            return Err("efr is stopping the command");
        }
        let Some(Orphan { id, machine: Machine::Marks(run), contained, offer, .. }) =
            self.orphan.take()
        else {
            unreachable!("the orphan was checked above as a marked command left running");
        };
        let (kept, range) = run.partial();
        let call_dir = run.sandbox_dir().map(PathBuf::from);
        self.adopted = Some(Adopted { id, run, reply: end, tee });
        self.adopted_shell = true;
        self.observer.notice(ShellNotice::CommandEnded {
            conversation: self.conversation,
            call: Some(call),
            exit_code: None,
            how: ShellCommandEnd::Moved,
        });
        let adoption = Adoption { kept, range, cwd: self.state.cwd.clone(), call_dir };
        Ok(LeftAdoption { id, offer, contained, adoption })
    }

    /// The adopted run's command ended with `output`.
    fn end_adopted(&mut self, output: RunOutput) {
        let Some(adopted) = self.adopted.take() else {
            return;
        };
        // A command that sudo ran may have authenticated by the time it ends.
        self.forget_pending |= adopted.run.forgets_credentials();
        let cwd = output.cwd.clone().unwrap_or_else(|| self.state.cwd.clone());
        let _ = adopted.reply.send(Ok(RunEnd { output, cwd, delimiter: Delimiter::Marks }));
    }

    /// The first marked prompt did not come in time.
    pub(crate) fn startup_expired(&mut self) -> Vec<Bytes> {
        self.state.startup_expired();
        self.start_queued()
    }

    /// Lets go of a run whose caller stopped waiting; `left` when the caller left it at
    /// its timeout, so that its command was left running.
    pub(crate) fn detach(&mut self, id: u64, left: bool) -> Detached {
        if self.queued.as_ref().is_some_and(|order| order.id == id) {
            self.queued = None;
            return Detached::Unstarted;
        }
        let Some(active) = self.active.take_if(|active| active.id == id) else {
            return Detached::Gone;
        };
        let delimiter = active.machine.delimiter();
        let (kept, range) = match &active.machine {
            Machine::Marks(run) => run.partial(),
            Machine::Sentinel(run) => run.partial(),
        };
        let orphan = Orphan::of(active, left);
        if left {
            self.observer.notice(ShellNotice::CommandDetached {
                conversation: self.conversation,
                call: orphan.call,
                command: orphan.command.clone(),
                since: orphan.started,
                contained: orphan.contained,
                input: orphan.input(),
                looks_secret: orphan.looks_secret(),
                prompt: orphan.prompt.clone(),
                approved_by: orphan.approved_by,
            });
        }
        self.orphan = Some(orphan);
        Detached::Running {
            kept,
            range,
            last_output: self.last_output,
            cwd: self.state.cwd.clone(),
            delimiter,
        }
    }

    /// The shell ended: every waiting run fails.
    pub(crate) fn exited(&mut self, status: Option<ChildStatus>) {
        let conversation = self.conversation;
        let error = || ShellError::Exited { conversation, status };
        if let Some(active) = self.active.take() {
            let _ = active.reply.send(Err(error()));
        }
        if let Some(order) = self.queued.take() {
            let _ = order.reply.send(Err(error()));
        }
        if let Some(adopted) = self.adopted.take() {
            let _ = adopted.reply.send(Err(error()));
        }
        if let Some(orphan) = self.orphan.take().filter(|orphan| orphan.left) {
            // A close that efr or the user asked for ends the shell on purpose.
            let how = match orphan.stopping {
                Some(how @ (ShellCommandEnd::Closed | ShellCommandEnd::Limit)) => how,
                _ => ShellCommandEnd::ShellExited,
            };
            self.observer.notice(ShellNotice::CommandEnded {
                conversation,
                call: orphan.call,
                exit_code: None,
                how,
            });
        }
        // NOTE: a shell that a job adopted is no longer its conversation's, so no
        // client may read that the conversation's hidden shell exited.
        let pty_id = self.state.pty_id;
        self.observer.notice(if self.adopted_shell {
            ShellNotice::AdoptedExited { conversation, pty_id, status }
        } else {
            ShellNotice::Exited { conversation, pty_id, status }
        });
    }

    fn refuse(&self, order: RunOrder) {
        let _ = order.reply.send(Err(ShellError::Busy { conversation: self.conversation }));
    }

    /// Types [`FORGET_CREDENTIALS`] at a ready prompt.
    fn forget_now(&mut self, writes: &mut Vec<Bytes>) {
        self.forget_pending = false;
        self.forgot_at_prompt = true;
        writes.push(Bytes::from_static(FORGET_CREDENTIALS));
    }

    fn start(&mut self, order: RunOrder, delimiter: Delimiter) -> Vec<Bytes> {
        // NOTE: only the integration binds the forget key. A run that must forget before
        // its line, as every call of full mode must, never runs in a shell without it:
        // a cached password would let a `sudo` in a script run with no question.
        if order.forget_before && !self.state.integration {
            let conversation = self.conversation;
            let _ = order.reply.send(Err(ShellError::NoIntegration { conversation }));
            return Vec::new();
        }
        self.used = true;
        let forgot = std::mem::take(&mut self.forgot_at_prompt);
        let mut writes = Vec::new();
        if order.forget_before {
            if self.state.phase == Phase::Ready {
                // NOTE: the line editor runs the key's widget before it reads the line
                // that follows, so `sudo -k` runs before the command.
                if !forgot {
                    writes.push(Bytes::from_static(FORGET_CREDENTIALS));
                }
            } else {
                // NOTE: a program such as a nested shell holds the terminal, so the
                // line goes to it; the outer zsh gets the key at its next prompt.
                self.forget_pending = true;
            }
        }
        // NOTE: only the integration binds the forget key, and only its prompt marks
        // say when to type it, so a shell without it keeps sudo's cache.
        if order.forget_credentials && !self.state.integration && !self.forget_warned {
            self.forget_warned = true;
            tracing::warn!(
                conversation = %self.conversation,
                "this hidden shell has no efr integration, so it keeps sudo's cached credentials although shell.sudo_cache is per_call"
            );
        }
        let (line, machine) = match (delimiter, &order.sandbox) {
            (Delimiter::Marks, Some(run)) => (
                wrapped_line(run.call),
                Machine::Marks(
                    MarkRun::new(self.next(), order.output_limit)
                        .forgetting(order.forget_credentials)
                        .sandboxed(SandboxWatch::new(run)),
                ),
            ),
            (Delimiter::Marks, None) => (
                marked_line(&order.command),
                Machine::Marks(
                    MarkRun::new(self.next(), order.output_limit)
                        .forgetting(order.forget_credentials),
                ),
            ),
            // NOTE: submit never places a sandboxed run here.
            (Delimiter::Sentinel, _) => (
                sentinel_line(&order.command, &order.token),
                Machine::Sentinel(
                    SentinelRun::new(&order.token, order.output_limit)
                        .forgetting(order.forget_credentials),
                ),
            ),
        };
        match line {
            Ok(line) => {
                self.held.clear();
                self.active = Some(Active {
                    id: order.id,
                    call: order.call,
                    command: head(&order.command),
                    since: order.since,
                    approved_by: order.approved_by,
                    machine,
                    reply: order.reply,
                    progress: order.progress,
                    started: false,
                    answers: 0,
                    waiting: None,
                    offer: Offer::of(order.mode, &order.command),
                    looked: None,
                    prompt: String::new(),
                    typed: Stopwatch::start(),
                    ran: None,
                });
                writes.push(line);
                writes
            }
            Err(error) => {
                let _ = order.reply.send(Err(error));
                Vec::new()
            }
        }
    }

    /// Types the waiting run when the shell is free; [`submit`](Self::submit) drops it
    /// when its caller has gone in the meantime.
    fn start_queued(&mut self) -> Vec<Bytes> {
        if self.active.is_some() {
            return Vec::new();
        }
        let Some(order) = self.queued.take() else {
            return Vec::new();
        };
        self.place(order)
    }

    fn next(&self) -> Seq {
        self.next
    }

    /// The command of the run left without a caller ended with `exit_code`; a command
    /// left running at its timeout ends with a notice.
    fn end_orphan(&mut self, exit_code: Option<i32>) {
        let Some(orphan) = self.orphan.take() else {
            return;
        };
        // A command left running at its timeout, such as sudo at its password prompt,
        // may have authenticated by the time it ends.
        self.forget_pending |= orphan.machine.forgets_credentials();
        if orphan.left {
            self.observer.notice(ShellNotice::CommandEnded {
                conversation: self.conversation,
                call: orphan.call,
                exit_code,
                how: orphan.stopping.unwrap_or(ShellCommandEnd::Ended),
            });
        }
    }

    /// Bytes between marks: output for the active run, or for an orphaned sentinel run.
    fn bytes(&mut self, at: Seq, bytes: &[u8]) {
        let ended = match &mut self.orphan {
            Some(Orphan { machine: Machine::Sentinel(orphan), .. }) => {
                orphan.on_bytes(at, bytes).0.map(|output| output.exit_code)
            }
            _ => None,
        };
        if let Some(exit_code) = ended {
            self.end_orphan(exit_code);
        }
        if let Some(adopted) = &mut self.adopted
            && adopted.run.on_bytes(at, bytes)
        {
            adopted.tee.send(Bytes::copy_from_slice(bytes));
        }
        let Some(active) = &mut self.active else {
            return;
        };
        let (ended, captured) = match &mut active.machine {
            Machine::Marks(run) => (None, run.on_bytes(at, bytes)),
            Machine::Sentinel(run) => run.on_bytes(at, bytes),
        };
        active.note_start();
        if captured {
            let capture = match &active.machine {
                Machine::Marks(run) => run.capture(),
                Machine::Sentinel(run) => run.capture(),
            };
            active.progress.send_replace(Progress::of(capture, active.started));
        }
        if let Some(output) = ended {
            // NOTE: the key goes out at the outer zsh's next prompt: right away for a
            // line typed at that prompt, and when a nested shell exits for a line typed
            // into it. A shell without the integration shows no prompt mark, so it
            // never gets the key, which it has no binding for.
            if let Machine::Sentinel(run) = &active.machine {
                self.forget_pending |= run.forgets_credentials();
            }
            self.finish(output);
        }
    }

    /// True when `kind` is a mark of this shell's integration, which writes the shell's
    /// id as `aid` on `A`, `P`, `C` and `D`; a `B` is its own when it ends an own
    /// prompt. Every mark counts in a shell with no id, and until the first mark with
    /// the id: the integration prints that mark at the first prompt, before any line
    /// is typed.
    fn own(&mut self, kind: &ShellMarkKind) -> bool {
        let Some(mark_id) = &self.mark_id else {
            return true;
        };
        let ShellMarkKind::SemanticPrompt(event) = kind else {
            return true;
        };
        let (aid, prompt) = match event {
            SemanticPromptEvent::InputStart => return !self.id_seen || self.own_prompt,
            SemanticPromptEvent::PromptStart { aid, .. } => (aid, true),
            SemanticPromptEvent::OutputStart { aid, .. }
            | SemanticPromptEvent::CommandEnd { aid, .. } => (aid, false),
            _ => return !self.id_seen,
        };
        if aid.as_ref() == Some(mark_id) {
            self.id_seen = true;
            self.own_prompt = prompt;
            return true;
        }
        !self.id_seen
    }

    /// True while a sandboxed run, active or orphaned, is between its `C` and its end
    /// mark, where any mark may be sandboxed code's.
    fn shielded(&self) -> bool {
        self.active.as_ref().is_some_and(|active| active.machine.shields())
            || self.orphan.as_ref().is_some_and(|orphan| orphan.machine.shields())
            || self.adopted.as_ref().is_some_and(|adopted| adopted.run.shields())
    }

    fn mark(&mut self, mark: &ShellMark, writes: &mut Vec<Bytes>) {
        if self.shielded() {
            // NOTE: a fake `D`, `A` and `B` would make the shell look ready, and the
            // next line would be typed while sandboxed code still reads the terminal; a
            // fake OSC 7 would move the directory that the engine resolves paths
            // against. These marks are held back instead (efr's auto spec, 3.11).
            if self.held.len() == HELD_MARKS {
                self.held.pop_front();
            }
            self.held.push_back(mark.kind.clone());
        } else if self.state.apply(&mark.kind) {
            self.notice_cwd();
        }
        // NOTE: the forget key waits for the next prompt's `B`: before the line editor
        // reads, the terminal is in cooked mode and would echo the key onto the screen.
        // It still goes out before a queued line, which is typed after the marks of
        // this chunk, and before any later run, which is typed only at a ready prompt.
        if self.forget_pending && self.state.phase == Phase::Ready {
            self.forget_now(writes);
        }
        let step = match &mut self.orphan {
            Some(Orphan { machine: Machine::Marks(orphan), .. }) => {
                Some((orphan.on_mark(mark), orphan.sandbox_dir().map(PathBuf::from)))
            }
            _ => None,
        };
        match step {
            None | Some((MarkStep::Continue, _)) => {}
            Some((MarkStep::Cancel, _)) => writes.push(Bytes::from_static(CANCEL_LINE)),
            Some((MarkStep::Ended(output), _)) => self.end_orphan(output.exit_code),
            Some((MarkStep::Check(check), dir)) => {
                if let Some(dir) = dir {
                    self.check = Some(CheckOrder { target: Target::Orphan, check, dir });
                }
            }
        }
        let step = self.adopted.as_mut().map(|adopted| {
            // The start of the mark may have reached the job already, read before the
            // scanner could tell it was a mark.
            adopted.tee.mark();
            (adopted.run.on_mark(mark), adopted.run.sandbox_dir().map(PathBuf::from))
        });
        match step {
            None | Some((MarkStep::Continue, _)) => {}
            Some((MarkStep::Cancel, _)) => writes.push(Bytes::from_static(CANCEL_LINE)),
            Some((MarkStep::Ended(output), _)) => self.end_adopted(output),
            Some((MarkStep::Check(check), dir)) => {
                if let Some(dir) = dir {
                    self.check = Some(CheckOrder { target: Target::Adopted, check, dir });
                }
            }
        }
        let Some(active) = &mut self.active else {
            return;
        };
        let Machine::Marks(run) = &mut active.machine else {
            return;
        };
        let step = run.on_mark(mark);
        let forget = run.forgets_credentials();
        let dir = run.sandbox_dir().map(PathBuf::from);
        active.note_start();
        match step {
            MarkStep::Continue => {}
            MarkStep::Cancel => writes.push(Bytes::from_static(CANCEL_LINE)),
            MarkStep::Ended(output) => {
                self.forget_pending |= forget;
                self.finish(output);
            }
            MarkStep::Check(check) => {
                if let Some(dir) = dir {
                    self.check = Some(CheckOrder { target: Target::Active(active.id), check, dir });
                }
            }
        }
    }

    /// The check of a sandboxed run's end that the last chunk asked for, if any. The
    /// actor reads its facts and answers with [`checked`](Self::checked).
    pub(crate) fn take_check(&mut self) -> Option<CheckOrder> {
        self.check.take()
    }

    /// Ends the sandboxed run of `order` when `facts` agree, and returns what to type
    /// then. A run that does not end goes on until its timeout.
    pub(crate) fn checked(&mut self, order: &CheckOrder, facts: &Facts) -> Vec<Bytes> {
        let early = matches!(order.check, Check::Early { .. });
        let output = match order.target {
            Target::Orphan => {
                let output = match &mut self.orphan {
                    Some(Orphan { machine: Machine::Marks(orphan), .. }) => {
                        orphan.checked(order.check, facts)
                    }
                    _ => None,
                };
                if let Some(output) = &output {
                    self.end_orphan(output.exit_code);
                }
                output.map(|output| (output, false))
            }
            Target::Adopted => self
                .adopted
                .as_mut()
                .and_then(|adopted| adopted.run.checked(order.check, facts))
                .map(|output| (output, false)),
            Target::Active(id) => match self.active.as_mut().filter(|active| active.id == id) {
                Some(Active { machine: Machine::Marks(run), .. }) => {
                    let forget = run.forgets_credentials();
                    run.checked(order.check, facts).map(|output| (output, forget))
                }
                _ => None,
            },
        };
        let Some((output, forget)) = output else {
            return Vec::new();
        };
        let held = std::mem::take(&mut self.held);
        if early {
            // NOTE: the launcher never started, so only the trusted shell printed the
            // marks that the run held back; the state takes them after all.
            for kind in &held {
                if self.state.apply(kind) {
                    self.notice_cwd();
                }
            }
        }
        match order.target {
            Target::Active(_) => {
                self.forget_pending |= forget;
                self.finish(output);
            }
            Target::Adopted => self.end_adopted(output),
            Target::Orphan => {}
        }
        let mut writes = Vec::new();
        // The prompt may be ready already: no later mark would send the key.
        if self.forget_pending && self.state.phase == Phase::Ready {
            self.forget_now(&mut writes);
        }
        writes.extend(self.start_queued());
        writes
    }

    fn finish(&mut self, output: RunOutput) {
        let Some(active) = self.active.take() else {
            return;
        };
        // NOTE: the `phase` lines of the run (docs/sandbox.md): the command from its
        // start to its end, the launcher's own steps from `result.json`, and the whole
        // run from the typed line.
        let call_id = active.call;
        if let Some(ran) = &active.ran {
            tracing::debug!(call_id = ?call_id, phase = "shell_command", elapsed_ms = %ran, "phase=shell_command elapsed_ms={}", ran);
        }
        for step in output.sandbox.iter().flat_map(|result| &result.timings) {
            let elapsed_ms = format!("{:.1}", step.us as f64 / 1000.0);
            tracing::debug!(call_id = ?call_id, phase = %format!("launcher_{}", step.phase), %elapsed_ms, "phase={} elapsed_ms={}", format!("launcher_{}", step.phase), elapsed_ms);
        }
        tracing::debug!(call_id = ?call_id, phase = "shell_total", elapsed_ms = %active.typed, "phase=shell_total elapsed_ms={}", active.typed);
        let delimiter = active.machine.delimiter();
        // Without the integration the sentinel's `$PWD` is the shell's own directory.
        // In a nested shell it is the nested one's, which says nothing about the
        // hidden zsh, so the state keeps what the marks said.
        if self.state.phase == Phase::Unmarked
            && let Some(cwd) = &output.cwd
            && *cwd != self.state.cwd
        {
            self.state.cwd.clone_from(cwd);
            self.notice_cwd();
        }
        if let Some(result) = &output.sandbox {
            // The call may have ended in the sandbox's private tmp, which the shell
            // cannot enter; the next call's paths resolve against it.
            self.state.sandbox_cwd = result.cwd.clone().filter(|cwd| *cwd != self.state.cwd);
        }
        let cwd = output.cwd.clone().unwrap_or_else(|| self.state.cwd.clone());
        let _ = active.reply.send(Ok(RunEnd { output, cwd, delimiter }));
    }

    fn notice_cwd(&self) {
        self.observer.notice(ShellNotice::CwdChanged {
            conversation: self.conversation,
            pty_id: self.state.pty_id,
            cwd: self.state.cwd.clone(),
            host: self.state.host.clone(),
        });
    }
}

/// The task that owns one shell's [`SessionCore`].
pub(crate) struct SessionActor {
    pub(crate) core: SessionCore,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) holder: Arc<dyn PtyHolder>,
    pub(crate) writer: mpsc::Sender<Bytes>,
    /// The master and its modes, for answers.
    pub(crate) terminal: Terminal,
    pub(crate) screen: ScreenHandle,
    /// The reader, writer and reply tasks, stopped when the shell ends.
    pub(crate) tasks: Vec<JoinHandle<()>>,
    pub(crate) life: watch::Sender<Life>,
    /// The core's [activity](SessionCore::activity), after each message.
    pub(crate) activity: watch::Sender<Activity>,
    /// The command left running in the shell, after each message.
    pub(crate) left: watch::Sender<Option<LeftRunning>>,
    /// The `shell` call whose run is active, after each message.
    pub(crate) running: watch::Sender<Option<ShellCall>>,
    /// The deadline for the first marked prompt; `None` once it passed or is moot.
    pub(crate) startup: Option<Sleep>,
}

impl SessionActor {
    pub(crate) async fn run(mut self, mut inbox: mpsc::Receiver<Msg>) {
        let status = loop {
            let msg = tokio::select! {
                biased;
                () = until(&mut self.startup) => {
                    self.startup = None;
                    let writes = self.core.startup_expired();
                    write_all(&self.writer, writes).await;
                    self.publish_activity();
                    continue;
                }
                msg = inbox.recv() => msg,
            };
            // Every sender gone means the reader and the waiter are gone too; the
            // shell's end can no longer be learnt.
            let Some(msg) = msg else {
                break None;
            };
            match msg {
                Msg::Chunk { start, bytes } => {
                    let writes = self.core.chunk(start, &bytes, self.clock.now());
                    write_all(&self.writer, writes).await;
                    // NOTE: the facts are read after the whole chunk, with no other
                    // message in between; the chunk's later marks were taken already,
                    // and the run stays active, so nothing is typed meanwhile.
                    while let Some(order) = self.core.take_check() {
                        let (pty_id, shell) = (self.core.pty_id(), self.core.state().pid);
                        let watch = Stopwatch::start();
                        let facts = sandbox::facts(&*self.holder, pty_id, shell, &order.dir).await;
                        tracing::debug!(phase = "shell_check", elapsed_ms = %watch, "phase=shell_check elapsed_ms={}", watch);
                        let writes = self.core.checked(&order, &facts);
                        write_all(&self.writer, writes).await;
                    }
                }
                Msg::Run(order) => {
                    let writes = self.core.submit(order);
                    write_all(&self.writer, writes).await;
                }
                Msg::Detach { id, left, reply } => {
                    let _ = reply.send(self.core.detach(id, left));
                }
                Msg::State { reply } => {
                    let _ = reply.send(self.core.state().clone());
                }
                Msg::Probe { id, reply } => {
                    let job = self.terminal.job().ok().flatten();
                    let _ = reply.send(self.core.probe(id, job));
                }
                Msg::Waiting { id, waiting, prompt } => self.core.waiting(id, waiting, prompt),
                Msg::Stopping { id, how } => self.core.stopping(id, how),
                Msg::Stop { call, how, reply } => {
                    let _ = reply.send(self.core.stop(call, how));
                }
                Msg::Adopt { id, tee, reply } => {
                    let _ = reply.send(self.core.adopt(id, tee));
                }
                Msg::AdoptLeft { call, tee, end, reply } => {
                    let _ = reply.send(self.core.adopt_left(call, tee, end));
                }
                Msg::Answer { call, text, hidden, manual, reply } => {
                    let typed = answer(&mut self.core, &self.terminal, call, &text, hidden, manual);
                    let _ = reply.send(typed);
                }
                Msg::Exited(status) => break status,
            }
            self.publish_activity();
        };
        // Published first, so a caller whose message is never read learns why.
        self.life.send_replace(Life::Ended(status));
        self.core.exited(status);
        for task in &self.tasks {
            task.abort();
        }
        let _ = self.screen.shutdown().await;
        // The holder's copy of the master goes; the shell is gone or gets SIGHUP.
        let _ = self.holder.release(self.core.pty_id()).await;
        drop(inbox);
    }
}

impl SessionActor {
    fn publish_activity(&self) {
        // NOTE: the command left running goes first, so a reader that saw the activity
        // change finds it.
        publish(&self.left, self.core.left_running());
        publish(&self.running, self.core.running_call());
        let now = self.core.activity();
        self.activity.send_if_modified(|published| std::mem::replace(published, now) != now);
    }
}

/// Sends `value` on `sender` only when it differs from the value published last, so a
/// reader wakes only for a change.
fn publish<T: PartialEq>(sender: &watch::Sender<Option<T>>, value: Option<T>) {
    sender.send_if_modified(|published| {
        if *published == value {
            return false;
        }
        *published = value;
        true
    });
}

/// Types an answer for `call` when its command runs, the run reported a wait of the
/// answer's kind, the job whose wait it was still holds the terminal, and, for a hidden
/// answer, the terminal reads a line with echo off. A visible answer takes any modes:
/// behind a relay such as `sudo`'s own terminal they are the relay's. The group and the
/// modes are read right before the one write, with no await between them: a
/// getpass-style read that ended, the shell back in its hooks or at its prompt, or
/// another job in the foreground is seen and refused.
///
/// NOTE: zsh takes the terminal back as soon as the command's job ends, before its
/// precmd hooks run, and the integration's hook, the first of them, drains unread input
/// before it prints `D`. An answer written before zsh takes the terminal back is
/// drained, and one tried after it, while `D` is still on its way here, finds the
/// shell's own group in the foreground and is refused. A precmd hook that runs after
/// the integration's and starts an external command puts that command in the
/// foreground, in a process group of its own and in cooked mode, after the drain; an
/// answer tried then finds a group other than the one the look recorded with the wait,
/// and is refused too, so it never waits there for the line editor. What is left is a
/// new wait: a look that runs while such a command holds the terminal and `D` still has
/// not reached this actor reports `None` and, at the look after, a wait of that command
/// when it looks like one (the cursor after text, or a getpass-style read), and
/// an answer to that wait is typed for that command. That takes the reader held up on
/// the chunk with `D` for two looks, as a slow recording sink can hold it, while the
/// command holds the terminal.
///
/// A `manual` answer is one that the user chose to type while no wait was reported, such
/// as for a command that printed nothing for a while. It skips the check against the
/// reported wait and its kind, and keeps the rest: the call's command runs, a job and
/// not the shell itself holds the terminal, and the modes suit the answer. Two checks
/// take the place of the wait's. The run must report visible waits: a run that reports
/// hidden waits only types into a shell or a REPL started inside the hidden one, which
/// reads the next line as a command line once the command ends, with no drain of its
/// own. And the job in the foreground must be the one that the last look saw while the
/// command ran, as the wait's job is for an answer to a wait: a precmd hook's command
/// that holds the terminal after the command ended is a group that no look saw, and
/// the line editor would run an answer typed for it. What is left is a look that ran
/// while such a hook's command held the terminal, which is the window that the answer
/// to a new wait has too.
fn answer(
    core: &mut SessionCore,
    terminal: &Terminal,
    call: CallId,
    text: &SecretText,
    hidden: bool,
    manual: bool,
) -> Result<(), ShellError> {
    let run = core.answerable(call)?;
    let conversation = core.conversation;
    let refused = |reason| ShellError::NotWaiting { conversation, reason };
    // NOTE: sandboxed code can fake a password prompt to collect a password that the
    // user would type for a later approved exit, so no answer that may be a secret
    // reaches it (efr's auto spec, 3.12): no hidden one, none to a wait that looks
    // secret, and no manual one. The exit child of an approved exit is not sandboxed and
    // takes them.
    if run.contained {
        input::check_contained(run.waiting, hidden, manual).map_err(refused)?;
    }
    if manual {
        if run.left {
            return Err(refused("a manual answer reaches only a call that runs"));
        }
        input::check_manual(run.offer).map_err(refused)?;
    }
    let job = terminal.job().map_err(|source| ShellError::Terminal { conversation, source })?;
    // The shell holds the terminal again as soon as the command's job ended, and `D`
    // may still be on its way here: an answer then would wait for the line editor.
    let job = job.ok_or(refused("the shell itself holds the terminal"))?;
    if manual {
        input::check_looked(run.looked, job.group).map_err(refused)?;
    } else {
        let waiting = input::check_job(run.waiting, job.group).map_err(refused)?;
        input::check_kind(waiting, hidden).map_err(refused)?;
    }
    input::check_modes(job.modes, hidden).map_err(refused)?;
    // NOTE: this write bypasses the writer task, so bytes still queued there (a reply to
    // a terminal query) can arrive after the answer; they cannot split it, because the
    // answer is a single write of its own. Nothing locks the terminal between the read
    // of the group and the modes above and this write: when `sudo`'s own password
    // timeout turns echo back on in those microseconds, the terminal echoes a hidden
    // answer, and a job that ends in them leaves the answer to the integration's drain.
    terminal
        .write_line(text.expose_secret())
        .map_err(|source| ShellError::Terminal { conversation, source })?;
    core.answered(call);
    Ok(())
}

// NOTE: a free function rather than a method, because `&SessionActor` is not `Send`
// (the startup sleep is not `Sync`) and the actor's future must be.
async fn write_all(writer: &mpsc::Sender<Bytes>, writes: Vec<Bytes>) {
    for bytes in writes {
        // A writer that is gone means the PTY failed; the shell's end follows.
        let _ = writer.send(bytes).await;
    }
}

/// Completes when the sleep does; never when there is none.
pub(crate) async fn until(sleep: &mut Option<Sleep>) {
    match sleep {
        Some(sleep) => sleep.as_mut().await,
        None => std::future::pending().await,
    }
}

/// What one [look](SessionHandle::look) found.
#[derive(Debug)]
pub(crate) enum Looked {
    /// The command ended, or no run or command of that id goes on.
    Gone,
    /// The wait did not change.
    Same,
    /// The wait changed to `wait`; `told` says whether the actor heard of it.
    Changed { wait: InputWait, told: Result<(), ShellError> },
}

/// The manager's side of one session.
#[derive(Debug, Clone)]
pub(crate) struct SessionHandle {
    pub(crate) conversation: ConversationId,
    pub(crate) pty_id: PtyId,
    pub(crate) pid: u32,
    pub(crate) screen: ScreenHandle,
    pub(crate) inbox: mpsc::Sender<Msg>,
    pub(crate) writer: mpsc::Sender<Bytes>,
    /// The master and who holds it, read right before a stop sends `SIGINT`.
    pub(crate) terminal: Terminal,
    pub(crate) life: watch::Receiver<Life>,
    /// What the shell's runs do, as the actor last published it.
    pub(crate) activity: watch::Receiver<Activity>,
    /// The command left running in the shell, as the actor last published it.
    pub(crate) left: watch::Receiver<Option<LeftRunning>>,
    /// The `shell` call whose run is active, as the actor last published it.
    pub(crate) running: watch::Receiver<Option<ShellCall>>,
    /// Reads whether the job in the foreground reads the terminal, for a look.
    pub(crate) reads: ShellReads,
    /// The terminal size the shell's programs see, shared by every clone; a finished
    /// command's output is replayed at this width.
    pub(crate) size: Arc<Mutex<Size>>,
    /// The trusted programs the shell's integration read when it started; `None` for a
    /// shell without the integration, which removes no alias.
    pub(crate) trusted: Option<Arc<[String]>>,
    /// The `$SCRATCH` that efr gave the shell, in its environment or with a typed
    /// `export`; `None` before efr gave it one. A command may change the variable
    /// itself; efr does not look.
    pub(crate) scratch: Arc<Mutex<Option<PathBuf>>>,
}

impl SessionHandle {
    pub(crate) fn is_ended(&self) -> bool {
        self.inbox.is_closed() || matches!(*self.life.borrow(), Life::Ended(_))
    }

    pub(crate) fn size(&self) -> Size {
        // A size is copied in and out whole, so a poisoned lock still holds a valid one.
        *self.size.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(crate) fn set_size(&self, size: Size) {
        *self.size.lock().unwrap_or_else(PoisonError::into_inner) = size;
    }

    pub(crate) fn scratch(&self) -> Option<PathBuf> {
        // A path is replaced whole, so a poisoned lock still holds a valid one.
        self.scratch.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    pub(crate) fn set_scratch(&self, scratch: &Path) {
        *self.scratch.lock().unwrap_or_else(PoisonError::into_inner) = Some(scratch.to_path_buf());
    }

    pub(crate) async fn send(&self, msg: Msg) -> Result<(), ShellError> {
        self.inbox.send(msg).await.map_err(|_| self.exited())
    }

    pub(crate) async fn state(&self) -> Result<ShellState, ShellError> {
        let (reply, answer) = oneshot::channel();
        self.send(Msg::State { reply }).await?;
        answer.await.map_err(|_| self.exited())
    }

    pub(crate) async fn write(&self, bytes: Bytes) -> Result<(), ShellError> {
        self.writer.send(bytes).await.map_err(|_| self.exited())
    }

    /// Waits until the shell has left its start: its first marked prompt came, or its
    /// startup timeout passed and its runs fall back to sentinels. The actor's startup
    /// timer is the limit of this wait. A shell that ends ends the wait too; a run then
    /// fails as it would anyway.
    pub(crate) async fn until_started(&self) {
        let mut activity = self.activity.clone();
        tokio::select! {
            _ = activity.wait_for(|activity| !activity.starting) => {}
            _ = self.ended() => {}
        }
    }

    /// A [`ShellError::HeldBy`] for the command left running in this shell, as the
    /// actor last published it.
    pub(crate) fn held_by(&self) -> ShellError {
        let left = self.left.borrow();
        ShellError::HeldBy {
            conversation: self.conversation,
            command: left.as_ref().map(|left| left.command.clone()).unwrap_or_default(),
            waiting: left.as_ref().map_or(InputWait::None, |left| left.input),
        }
    }

    /// A [`ShellError::NotReady`] for this shell.
    pub(crate) fn not_ready(&self) -> ShellError {
        ShellError::NotReady {
            conversation: self.conversation,
            fresh: !self.activity.borrow().used,
        }
    }

    /// One look at whether run `id`, or its command left running, waits for input.
    /// `watch` holds the wait reported last; a change goes to the actor first, with the
    /// cursor's row of the screen while the command waits, so an answer sent for the
    /// wait is checked against its job. The caller tells others of the change after.
    /// `contained` is true for a command in the sandbox, whose visible wait looks secret
    /// by its prompt alone, in any modes (DS50).
    pub(crate) async fn look(
        &self,
        id: u64,
        offer: Offer,
        quiet: Quiet,
        clock: &dyn Clock,
        watch: &mut InputWatch,
        contained: bool,
    ) -> Result<Looked, ShellError> {
        let (reply, probed) = oneshot::channel();
        self.send(Msg::Probe { id, reply }).await?;
        // A run that ended meanwhile is answered on its reply channel.
        let Ok(Some(mut probe)) = probed.await else {
            return Ok(Looked::Gone);
        };
        let group = probe.job.map(|job| job.group);
        probe.reading = watch.reading(probe.last_output, group);
        // A terminal that is not in line mode while a job waits is a relay's, such as
        // `sudo`'s own pty, or a program's raw mode: only then can a password prompt be
        // a visible wait. A contained command can fake any prompt, so its prompt alone
        // counts: efr never types an answer that may be a secret into it (DS50).
        let prompt_counts = probe.job.is_some_and(|job| !job.modes.canonical) || contained;
        let mut seen = None;
        let now = clock.now();
        let (wait, secret) = match input::look(&probe, now, quiet, offer) {
            Look::Settled(wait) => (wait, false),
            // A screen that failed only loses the guess; the command goes on.
            Look::ReadScreen { questions_only, reading } => match self.screen.snapshot(0).await {
                Ok(capture) if input::visible_prompt(&capture.snapshot) => {
                    let counts = if !questions_only || input::question_prompt(&capture.snapshot) {
                        true
                    } else if reading && let Some(group) = group {
                        // NOTE: read once for each quiet row, only for a prompt that reads
                        // like no question, never on a tick (D18).
                        let reads = self.reads.of(self.conversation, group).await;
                        watch.read(probe.last_output, group, reads);
                        probe.reading = Some(reads);
                        let again = input::look(&probe, now, quiet, offer);
                        matches!(again, Look::ReadScreen { questions_only: false, .. })
                    } else {
                        false
                    };
                    if counts {
                        let secret = prompt_counts && input::secret_prompt(&capture.snapshot);
                        seen = Some(capture.snapshot);
                        (InputWait::Visible, secret)
                    } else {
                        (InputWait::None, false)
                    }
                }
                _ => (InputWait::None, false),
            },
        };
        let Some(changed) = watch.settle(wait, secret, group, probe.answers) else {
            // The same wait, whose row that asks may have reached the screen since.
            if watch.needs_prompt() {
                let prompt = match seen {
                    Some(snapshot) => input::prompt_row(&snapshot),
                    None => match self.screen.snapshot(0).await {
                        Ok(capture) => input::prompt_row(&capture.snapshot),
                        Err(_) => String::new(),
                    },
                };
                if !prompt.is_empty() {
                    watch.prompt_read(&prompt);
                    self.send(Msg::Waiting { id, waiting: watch.waiting(), prompt }).await?;
                }
            }
            return Ok(Looked::Same);
        };
        // NOTE: the row that asks is read at each change, and at a later look only while
        // it is empty. It shows the user which host asks for a password, or a host key
        // with its fingerprint.
        let prompt = match (changed, seen) {
            (InputWait::None, _) => String::new(),
            (_, Some(snapshot)) => input::prompt_row(&snapshot),
            (_, None) => match self.screen.snapshot(0).await {
                Ok(capture) => input::prompt_row(&capture.snapshot),
                Err(_) => String::new(),
            },
        };
        watch.prompt_read(&prompt);
        // The actor learns which job waits before any client hears of the wait, so an
        // answer sent for it is checked against that job. The caller tells the client
        // of the change even when the actor is gone, so the `None` that the caller
        // reports then follows a wait that the client heard.
        let told = self.send(Msg::Waiting { id, waiting: watch.waiting(), prompt }).await;
        Ok(Looked::Changed { wait: changed, told })
    }

    /// Ends the shell: `SIGHUP`, then `SIGKILL` when it has not ended within `grace`.
    pub(crate) async fn close(
        &self,
        holder: &dyn PtyHolder,
        clock: &dyn Clock,
        grace: Duration,
    ) -> Result<(), ShellError> {
        let conversation = self.conversation;
        match holder.signal(self.pty_id, Signal::Hangup, SignalTarget::Child).await {
            Ok(()) | Err(HolderError::Exited { .. } | HolderError::NotFound { .. }) => {}
            Err(source) => return Err(ShellError::Holder { conversation, source }),
        }
        if Clock::timeout(&clock, grace, self.ended()).await.is_err() {
            // Too late to matter whether the kill or the shell's own end came first.
            let _ = holder.signal(self.pty_id, Signal::Kill, SignalTarget::Child).await;
            self.ended().await;
        }
        Ok(())
    }

    /// Waits until a background job adopted run `id` (OQS16), or the shell ended.
    pub(crate) async fn adopted(&self, id: u64) {
        let mut activity = self.activity.clone();
        tokio::select! {
            _ = activity.wait_for(|activity| activity.adopted == Some(id)) => {}
            _ = self.ended() => {}
        }
    }

    /// Waits until run `id` no longer goes on without a caller: its command ended, or
    /// the shell did.
    pub(crate) async fn orphan_gone(&self, id: u64) {
        let mut activity = self.activity.clone();
        tokio::select! {
            _ = activity.wait_for(|activity| activity.orphan != Some(id)) => {}
            _ = self.ended() => {}
        }
    }

    /// Waits until the shell has ended and tells how.
    pub(crate) async fn ended(&self) -> Option<ChildStatus> {
        let mut life = self.life.clone();
        match life.wait_for(|life| matches!(life, Life::Ended(_))).await {
            Ok(life) => match *life {
                Life::Ended(status) => status,
                Life::Running => None,
            },
            Err(_) => None,
        }
    }

    pub(crate) fn exited(&self) -> ShellError {
        let status = match *self.life.borrow() {
            Life::Ended(status) => status,
            Life::Running => None,
        };
        ShellError::Exited { conversation: self.conversation, status }
    }
}

#[cfg(test)]
mod tests;
