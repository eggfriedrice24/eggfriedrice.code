//! Typed access to the environment variables that efr reads.
//!
//! This is the one module that reads the process environment. Other crates call
//! [`var`], [`path`] or [`flag`] with a [`Var`], so the list of variables lives in one
//! enum. The crate README holds the same list, and a test fails when the two disagree.
//!
//! An empty value counts as unset, as the XDG specification does for its own
//! variables, so `EFR_DATA_DIR= efrd` behaves like plain `efrd`.

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fmt;
use std::path::PathBuf;

use crate::StdxError;

/// An environment variable that efr reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Var {
    /// `EFR_LOG`: the tracing filter for `efrd` and `efr`, in `EnvFilter` syntax.
    Log,
    /// `EFR_SCREEN`: the screen backend, `vt100` or `ghostty`.
    Screen,
    /// `EFR_HOME`: an absolute path below which every root lives, in `config/`, `data/`,
    /// `state/` and `runtime/`; each root's own variable wins over it.
    Home,
    /// `EFR_CONFIG_DIR`: an absolute path that replaces `$XDG_CONFIG_HOME/efr`.
    ConfigDir,
    /// `EFR_DATA_DIR`: an absolute path that replaces `$XDG_DATA_HOME/efr`.
    DataDir,
    /// `EFR_STATE_DIR`: an absolute path that replaces `$XDG_STATE_HOME/efr`.
    StateDir,
    /// `EFR_RUNTIME_DIR`: an absolute path that replaces `$XDG_RUNTIME_DIR/efr`.
    RuntimeDir,
    /// `EFR_OPEN_BROWSER`: a flag; when it is on, `efr login openai` opens the login
    /// URL in a browser.
    OpenBrowser,
    /// `EFR_TEST_ZSH`: a flag; tests that drive a real zsh run only when it is on.
    TestZsh,
    /// `EFR_TEST_SBX_BIN`: an absolute path to a built `efr-sbx`; the sandbox tests
    /// that need the real launcher run only when it is set (`just test-sandbox` sets
    /// it).
    TestSbxBin,
    /// `EFR_TEST_PROXY_HOSTS`: test names and the servers behind them, such as
    /// `registry.test=127.0.0.2:41001,git.test=127.0.0.3:41002`; an `efrd` built with
    /// the test seams sends its proxy's connections for those names to those servers,
    /// and refuses every other name. Only the smoke sets it.
    TestProxyHosts,
    /// `EFR_TEST_SYSTEM_BUS`: an absolute path to a test's own system bus socket; an
    /// `efrd` built with the test seams uses it as the system bus, and without it has
    /// none. Only the smoke sets it.
    TestSystemBus,
    /// `EFR_TEST_SESSION_BUS`: an absolute path to a test's own session bus socket; an
    /// `efrd` built with the test seams uses it as the session bus, and without it has
    /// none. Only the smoke sets it.
    TestSessionBus,
    /// `EFR_BENCH_PROJECT`: an absolute path to the project in which efrd's bench
    /// `shell_call_phases_in_a_project` runs its calls; without it, the bench makes a
    /// small git repository.
    BenchProject,
    /// `EFR_MARK`: an absolute path to a file; `efrd` and `efr` append their timing
    /// marks to it (`efr_stdx::mark`). The streaming benches set it for the processes
    /// that they start. Without it the marks are off.
    Mark,
    /// `EFR_RECORD_STREAMS`: a flag; when it is on at the start of `efrd`, efrd writes the
    /// body of each model request and the stream of its answer to private files below
    /// `<state dir>/streams/`, never a header. Off by default.
    RecordStreams,
    /// `EFR_EXPO_PUSH_URL`: an `http` or `https` URL that replaces
    /// `https://exp.host` for the push requests of `efrd`, read once at its start.
    /// Only the tests and the smoke set it, to a fake push server.
    ExpoPushUrl,
    /// `EFR_EVAL_CASES`: an absolute path to the cases of the live reviewer eval
    /// (`just eval-reviewer`); without it, the eval does not run.
    EvalCases,
    /// `EFR_EVAL_OUT`: an absolute path where the live reviewer eval writes one result
    /// line per case.
    EvalOut,
    /// `EFR_EVAL_ANTHROPIC_KEY`: the Anthropic API key with which the live reviewer eval
    /// asks the real reviewer model. Private: see [`Var::PRIVATE`].
    EvalAnthropicKey,
    /// `EFR_MODE`: the permission mode that `efr send`, `efr new` and `efr settings` ask
    /// for, `manual`, `cautious` or `auto`; a flag wins over it. The zsh plugin hands
    /// over the terminal's choice in it.
    Mode,
    /// `EFR_MODEL`: the model that `efr send`, `efr new` and `efr settings` ask for; a
    /// flag wins over it. The zsh plugin hands over the terminal's choice in it.
    Model,
    /// `EFR_EFFORT`: the reasoning effort that `efr send`, `efr new` and `efr settings`
    /// ask for; a flag wins over it. The zsh plugin hands over the terminal's choice in
    /// it.
    Effort,
    /// `EFR_CONTEXT`: the shell context JSON that the zsh plugin hands to `efr send`
    /// and `efr new`. Private: see [`Var::PRIVATE`].
    Context,
    /// `EFR_LAST_COMMAND`: the last command line of the user's shell, which the zsh
    /// plugin hands to `efr send` and `efr new`. Private: see [`Var::PRIVATE`].
    LastCommand,
    /// `EFR_RECENT_COMMANDS`: the recent command lines of the user's terminal as JSON,
    /// which the zsh plugin hands to `efr send` and `efr new`. Private: see
    /// [`Var::PRIVATE`].
    RecentCommands,
    /// `EFR_PROMPT`: the prompt that the zsh plugin hands to `efr send` and `efr new`,
    /// and the focus it hands to `efr compact`. Private: see [`Var::PRIVATE`].
    Prompt,
    /// `EFR_TERMINAL_BG`: `dark` or `light`, the background of the terminal, for
    /// `render.theme = "auto"`. The zsh plugin asks the terminal once when it loads and
    /// sets it; the user can set it by hand.
    TerminalBg,
    /// `EFR_DRAFT_FILE`: an absolute path where `efr send` and `efr new` write the text
    /// that is still in the input row of a turn when they end. The zsh plugin sets it
    /// and puts the text back on the command line.
    DraftFile,
    /// `EFR_MODE_FILE`: an absolute path where `efr send` writes the mode that a turn
    /// took from the conversation, and `efr resume` the mode of the conversation that it
    /// resumed, so the terminal takes it. The zsh plugin sets it and reads the file.
    ModeFile,
    /// `EFR_CORNER`: `1` when the user's zsh prompt has efr's corner, which shows the
    /// scope and the permission mode of the next prompt. The zsh plugin sets it for
    /// `efr send` and `efr new`, so the status row of the turn does not show them again.
    Corner,
    /// `EFR_SHOWN_MODE`: the permission mode that the prompt of the terminal showed when
    /// the user sent the prompt. The zsh plugin sets it for the one `efr` command, so
    /// the pick-up row of a turn names the mode of the conversation only when it is not
    /// the mode that the user saw.
    ShownMode,
    /// `EFR_TERMINAL_MODEL`: the model that the user picked for this terminal with
    /// `,model`. The zsh plugin exports it while the pick is set, and `efr models` marks
    /// its row.
    TerminalModel,
    /// `EFR_RESUME_WORDS`: the words of `,resume` that are not an option, which the zsh
    /// plugin hands to `efr resume` in the environment, never in its arguments.
    /// Private: see [`Var::PRIVATE`].
    ResumeWords,
    /// `EFR_QUEUED_PROMPTS`: the prompts that `efr send` and `efr new` queue behind the
    /// prompt of `EFR_PROMPT`, one per line, in their order. The zsh plugin hands them
    /// over for a paste whose lines are all `,` prompts. Private: see [`Var::PRIVATE`].
    QueuedPrompts,
    /// `EFR_CLIP_EVENT`: the paste event of the terminal (OSC 5522) that the zsh plugin
    /// hands to `efr clip`. It holds the one-time password of the clipboard read.
    /// Private: see [`Var::PRIVATE`].
    ClipEvent,
}

impl Var {
    /// Every variable, in the order of the README table.
    pub const ALL: &'static [Var] = &[
        Var::Log,
        Var::Screen,
        Var::Home,
        Var::ConfigDir,
        Var::DataDir,
        Var::StateDir,
        Var::RuntimeDir,
        Var::OpenBrowser,
        Var::TestZsh,
        Var::TestSbxBin,
        Var::TestProxyHosts,
        Var::TestSystemBus,
        Var::TestSessionBus,
        Var::BenchProject,
        Var::Mark,
        Var::RecordStreams,
        Var::ExpoPushUrl,
        Var::EvalCases,
        Var::EvalOut,
        Var::EvalAnthropicKey,
        Var::Mode,
        Var::Model,
        Var::Effort,
        Var::Context,
        Var::LastCommand,
        Var::RecentCommands,
        Var::Prompt,
        Var::TerminalBg,
        Var::DraftFile,
        Var::ModeFile,
        Var::Corner,
        Var::ShownMode,
        Var::TerminalModel,
        Var::ResumeWords,
        Var::QueuedPrompts,
        Var::ClipEvent,
    ];

    /// The variables that carry what the user typed from the zsh plugin to `efr`.
    ///
    /// They exist because a command line is public: any local user can read
    /// `/proc/<pid>/cmdline`, while `/proc/<pid>/environ` is readable only by the
    /// process's own user. So they stay out of every child process
    /// ([`process::command`](crate::process::command) removes them) and out of `Debug`
    /// output. The key of the live reviewer eval is private for the same reason.
    pub const PRIVATE: &'static [Var] = &[
        Var::Context,
        Var::LastCommand,
        Var::RecentCommands,
        Var::Prompt,
        Var::ResumeWords,
        Var::QueuedPrompts,
        Var::ClipEvent,
        Var::EvalAnthropicKey,
    ];

    /// True for a variable in [`Var::PRIVATE`].
    pub fn is_private(self) -> bool {
        Self::PRIVATE.contains(&self)
    }

    /// The name of the variable in the environment.
    pub const fn name(self) -> &'static str {
        match self {
            Var::Log => "EFR_LOG",
            Var::Screen => "EFR_SCREEN",
            Var::Home => "EFR_HOME",
            Var::ConfigDir => "EFR_CONFIG_DIR",
            Var::DataDir => "EFR_DATA_DIR",
            Var::StateDir => "EFR_STATE_DIR",
            Var::RuntimeDir => "EFR_RUNTIME_DIR",
            Var::OpenBrowser => "EFR_OPEN_BROWSER",
            Var::TestZsh => "EFR_TEST_ZSH",
            Var::TestSbxBin => "EFR_TEST_SBX_BIN",
            Var::TestProxyHosts => "EFR_TEST_PROXY_HOSTS",
            Var::TestSystemBus => "EFR_TEST_SYSTEM_BUS",
            Var::TestSessionBus => "EFR_TEST_SESSION_BUS",
            Var::BenchProject => "EFR_BENCH_PROJECT",
            Var::Mark => "EFR_MARK",
            Var::RecordStreams => "EFR_RECORD_STREAMS",
            Var::ExpoPushUrl => "EFR_EXPO_PUSH_URL",
            Var::EvalCases => "EFR_EVAL_CASES",
            Var::EvalOut => "EFR_EVAL_OUT",
            Var::EvalAnthropicKey => "EFR_EVAL_ANTHROPIC_KEY",
            Var::Mode => "EFR_MODE",
            Var::Model => "EFR_MODEL",
            Var::Effort => "EFR_EFFORT",
            Var::Context => "EFR_CONTEXT",
            Var::LastCommand => "EFR_LAST_COMMAND",
            Var::RecentCommands => "EFR_RECENT_COMMANDS",
            Var::Prompt => "EFR_PROMPT",
            Var::TerminalBg => "EFR_TERMINAL_BG",
            Var::DraftFile => "EFR_DRAFT_FILE",
            Var::ModeFile => "EFR_MODE_FILE",
            Var::Corner => "EFR_CORNER",
            Var::ShownMode => "EFR_SHOWN_MODE",
            Var::TerminalModel => "EFR_TERMINAL_MODEL",
            Var::ResumeWords => "EFR_RESUME_WORDS",
            Var::QueuedPrompts => "EFR_QUEUED_PROMPTS",
            Var::ClipEvent => "EFR_CLIP_EVENT",
        }
    }
}

impl fmt::Display for Var {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The values a flag variable accepts, for the error message.
const FLAG_VALUES: &str = "a flag (1, true, yes, on, 0, false, no or off)";

/// Where variables are read from.
///
/// Production code reads the process environment through the free functions of this
/// module. Tests build a fixed environment instead: edition 2024 does not allow
/// `std::env::set_var` in safe code, because it races with other test threads.
///
/// ```
/// use efr_stdx::env::{Env, Var};
///
/// let env = Env::fixed([(Var::TestZsh, "1")]);
/// assert!(env.flag(Var::TestZsh)?);
/// assert_eq!(env.var(Var::Log)?, None);
/// # Ok::<(), efr_stdx::StdxError>(())
/// ```
#[derive(Debug, Clone)]
pub struct Env {
    source: Source,
}

#[derive(Clone)]
enum Source {
    Process,
    Fixed(BTreeMap<Var, OsString>),
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Source::Process => f.write_str("Process"),
            Source::Fixed(vars) => {
                let shown =
                    vars.iter().map(|(var, value)| (var.name(), Shown { var: *var, value }));
                f.debug_map().entries(shown).finish()
            }
        }
    }
}

/// A value as `Debug` shows it: a private variable's by its length only.
struct Shown<'a> {
    var: Var,
    value: &'a OsString,
}

impl fmt::Debug for Shown<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.var.is_private() {
            write!(f, "<{} bytes>", self.value.len())
        } else {
            fmt::Debug::fmt(self.value, f)
        }
    }
}

impl Env {
    /// The environment of this process, read at each call.
    pub fn process() -> Self {
        Env { source: Source::Process }
    }

    /// An environment that holds only the given variables.
    pub fn fixed<I, V>(vars: I) -> Self
    where
        I: IntoIterator<Item = (Var, V)>,
        V: Into<OsString>,
    {
        let vars = vars.into_iter().map(|(var, value)| (var, value.into())).collect();
        Env { source: Source::Fixed(vars) }
    }

    /// The value of `var` as text, or `None` when it is unset or empty.
    pub fn var(&self, var: Var) -> Result<Option<String>, StdxError> {
        self.raw(var)
            .map(|value| value.into_string().map_err(|_| StdxError::NotUnicode { var }))
            .transpose()
    }

    /// The value of `var` as an absolute path, or `None` when it is unset or empty.
    ///
    /// The value may hold any bytes; only a relative path is an error.
    pub fn path(&self, var: Var) -> Result<Option<PathBuf>, StdxError> {
        let Some(value) = self.raw(var) else {
            return Ok(None);
        };
        let path = PathBuf::from(value);
        if path.is_absolute() {
            Ok(Some(path))
        } else {
            Err(StdxError::RelativeEnvPath { var, path })
        }
    }

    /// The value of `var` as a flag. Unset and empty mean off.
    pub fn flag(&self, var: Var) -> Result<bool, StdxError> {
        let Some(value) = self.var(var)? else {
            return Ok(false);
        };
        parse_flag(&value).ok_or(StdxError::InvalidEnvValue { var, value, expected: FLAG_VALUES })
    }

    fn raw(&self, var: Var) -> Option<OsString> {
        let value = match &self.source {
            Source::Process => std::env::var_os(var.name()),
            Source::Fixed(vars) => vars.get(&var).cloned(),
        };
        value.filter(|value| !value.is_empty())
    }
}

/// The value of `var` in the process environment as text, or `None` when it is unset
/// or empty. This is the replacement for `std::env::var` that `clippy.toml` names.
pub fn var(var: Var) -> Result<Option<String>, StdxError> {
    Env::process().var(var)
}

/// The value of `var` in the process environment as an absolute path, or `None` when
/// it is unset or empty.
pub fn path(var: Var) -> Result<Option<PathBuf>, StdxError> {
    Env::process().path(var)
}

/// The value of `var` in the process environment as a flag. Unset and empty mean off.
pub fn flag(var: Var) -> Result<bool, StdxError> {
    Env::process().flag(var)
}

fn parse_flag(value: &str) -> Option<bool> {
    const ON: &[&str] = &["1", "true", "yes", "on"];
    const OFF: &[&str] = &["0", "false", "no", "off"];
    if ON.iter().any(|on| value.eq_ignore_ascii_case(on)) {
        Some(true)
    } else if OFF.iter().any(|off| value.eq_ignore_ascii_case(off)) {
        Some(false)
    } else {
        None
    }
}

#[cfg(test)]
mod tests;
