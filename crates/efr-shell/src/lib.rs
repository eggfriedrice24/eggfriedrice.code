//! One long-lived hidden zsh per conversation, and running commands in it.
//!
//! - [`ShellSessions`]: the manager. It spawns a conversation's shell through an
//!   `Arc<dyn PtyHolder>`, gives it a screen from the injected [`ScreenFactory`], reads
//!   and writes its PTY master through tokio's `AsyncFd`, and follows its state from
//!   the OSC 133 and OSC 7 marks ([`ShellState`], [`Phase`]).
//! - [`ShellSessions::run_command`] (also the [`CommandRunner`] trait): types a
//!   [`RunRequest`], waits for the output to start and end, and returns a
//!   [`CommandResult`] with the exit status, the output, the truncation flag and the
//!   directory after; or, at the timeout, [`Completion::Interactive`] with the screen's
//!   last lines when the command waits for input ([`Completion::FullScreen`] for a
//!   full-screen program). Output that moves the cursor is
//!   replayed on a short-lived capture screen from the same factory, so the text is
//!   what the screen shows. [`RunProgress`] hears the output as it grows. Shells
//!   without the integration are driven with random-token sentinels ([`RunMode`],
//!   [`Delimiter`]).
//! - [`SandboxRun`] on a [`RunRequest`]: the auto mode's call. The command goes to the
//!   call's `line` file, the shell gets a fixed wrapper line, and the run ends only on
//!   facts that sandboxed code cannot make; [`CommandResult::sandbox`] holds the
//!   launcher's result.
//! - A command still running at its run's timeout is left running: a task watches its
//!   waits, [`ShellSessions::busy`] tells it as a [`LeftRunning`],
//!   [`ShellSessions::answer`] and [`ShellSessions::interrupt_left`] reach it, and
//!   [`ShellNotice`]s tell its detach, its waits and its end. [`Followers`] says who can
//!   answer a wait of it. [`ShellSessions::running`] tells the call whose run is active.
//! - [`ForegroundReads`] ([`ProcReads`] reads `/proc`): whether a process of the job in
//!   the foreground reads the terminal ([`ReadsTerminal`]), which decides whether a
//!   prompt that reads like no question is a wait.
//! - [`ShellSessions::request_move`]: a background job adopts a running call, its
//!   command and its shell, as an [`AdoptedRun`]; the call answers with
//!   [`Completion::Moved`], and the conversation's next run starts a new shell.
//! - [`ShellConfig`] and [`ShellDeps`]: what the daemon passes in. [`RecordingSink`]
//!   receives every byte for the PTY recording; [`ShellObserver`] hears
//!   [`ShellNotice`]s.
//! - The zsh integration (`assets/zsh/`): a ZDOTDIR shim that sources the user's own
//!   startup files and an original script that emits the marks, embedded with
//!   `include_str!` and written to [`ShellConfig::integration_dir`], next to the
//!   editor stub (`assets/efr-editor`) that every hidden shell gets as its editor.
//!   [`gets_integration`] says whether a shell program gets it.
//!
//! Allowed dependencies: `efr-holder`, `efr-screen`, `efr-protocol`, `efr-sandbox` and
//! `efr-stdx`.
//! What does not belong here: opening PTYs (`efr-pty`), terminal emulation
//! (`efr-screen`'s vt100 backend, `efr-screen-ghostty`), storing the recording and
//! turning notices into events (`efr-daemon`), and anything about tools or permissions
//! (`efr-tools`, `efr-conversation`).

mod adopt;
mod capture;
mod config;
#[cfg(test)]
mod e2e_zsh;
mod env;
mod error;
mod input;
mod integration;
mod live_tail;
mod modes;
mod nested_shell;
mod orphan;
mod reader;
mod reads;
mod recording_sink;
mod replay;
mod run;
mod sandbox;
mod screens;
mod sentinel;
mod session;
mod sessions;
mod state;
#[cfg(test)]
mod testing;
mod writer;

pub use adopt::{AdoptedEnd, AdoptedRun, TeeReader};
pub use config::{ShellConfig, ShellDeps};
pub use error::ShellError;
pub use input::takes_manual_answers;
pub use integration::supports as gets_integration;
pub use modes::{InputModes, TerminalModes, Termios};
pub use orphan::{Followers, LeftRunning};
pub use reads::{ForegroundReads, ProcReads, ReadsTerminal};
pub use recording_sink::{Discard, RecordingSink, ShellNotice, ShellObserver};
pub use run::{
    CommandResult, Completion, Delimiter, NoProgress, OutputGap, OutputUpdate, RunMode,
    RunProgress, RunRequest,
};
pub use sandbox::SandboxRun;
pub use screens::ScreenFactory;
pub use sessions::{CommandRunner, MOVE_TIMEOUT, ShellInfo, ShellSessions};
pub use state::{Phase, ShellState};
