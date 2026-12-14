//! The one error type of the CLI, the exit code each failure maps to, and what fixes
//! a failure (TM-Endings 14, 21, 22, TM-Legend 36): a command that the user can copy,
//! alone on its row in the `code` role, or a sentence when no one command fixes it.

use std::io;

use efr_config::ConfigError;
use efr_protocol::{ErrorBody, ErrorCode, FullRefusal};
use efr_stdx::StdxError;
use efr_stdx::env::Var;
use efr_transport::client::ClientError;

use crate::format::Pieces;
use crate::format::Tone;
use crate::turn_settings::SettingSource;

/// What fixes a failure, on a row of its own under it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Fix {
    /// The commands that fix it, each one whole so a double click copies it; more than
    /// one are choices, such as `,compact` or `efr new`.
    Commands(Vec<String>),
    /// What to do, in a sentence: no one command fixes it. It shows muted.
    Sentence(&'static str),
}

impl Fix {
    /// One command that fixes the failure.
    fn command(command: impl Into<String>) -> Fix {
        Fix::Commands(vec![command.into()])
    }

    /// The fix as pieces: each command in `code`, with a muted `or` between two; a
    /// sentence muted.
    pub(crate) fn pieces(&self) -> Pieces {
        match self {
            Fix::Commands(commands) => {
                let mut pieces = Vec::new();
                for (at, command) in commands.iter().enumerate() {
                    if at > 0 {
                        pieces.push((" ".to_owned(), Tone::Plain));
                        pieces.push(("or".to_owned(), Tone::Dim));
                        pieces.push((" ".to_owned(), Tone::Plain));
                    }
                    pieces.push((command.clone(), Tone::Code));
                }
                pieces
            }
            Fix::Sentence(sentence) => vec![((*sentence).to_owned(), Tone::Dim)],
        }
    }

    /// The fix as plain text, such as `,compact or efr new`.
    #[cfg(test)]
    pub(crate) fn text(&self) -> String {
        crate::format::ending::plain(&self.pieces())
    }
}

/// The next step when the model provider `provider` (an id of `[model] provider`) has
/// no usable credentials, as a sentence, for `efr status` and `efr logout`.
pub(crate) fn login_hint(provider: &str) -> &'static str {
    match provider {
        "openai-api" => "log in with: efr login openai-api",
        "anthropic-api" => "log in with: efr login anthropic",
        _ => "log in with: efr login openai",
    }
}

/// The command that logs in to the model provider `provider` (an id of `[model]
/// provider`, or the provider of a turn), such as `efr login anthropic`; an account's
/// id, such as `anthropic-api.work`, gives `--account work` (TM-Accounts 5).
pub(crate) fn login_command(provider: &str) -> String {
    let (kind, account) = match provider.split_once('.') {
        Some((kind, account)) if !account.is_empty() => (kind, Some(account)),
        _ => (provider, None),
    };
    let name = match kind {
        "openai-api" => "openai-api",
        "anthropic-api" => "anthropic",
        _ => "openai",
    };
    match account {
        Some(account) => {
            format!("efr login {name} --account {}", crate::format::one_line(account))
        }
        None => format!("efr login {name}"),
    }
}

/// The next step when the provider refuses the model. Which model ids the
/// subscription serves to efr is unknown until it answers, so a first run may meet it.
pub(crate) const MODEL_HINT: &str = "choose another model: ,model <model> for this terminal, or name = \"<model>\" under [model] in config.toml, which the daemon reloads without a restart";

/// The cause that efrd names in the data of a turn that failed because its context is
/// full (`efr-conversation` `context_full`).
const CONTEXT_OVERFLOW: &str = "context_overflow";

/// Why a turn failed and what fixes it, for the rows under `✗ failed` (TM-Endings 21,
/// 22): the daemon's message, with its own way out left out where the fix names it, and
/// the fix; a login fix names the login of `provider`, the provider that ran the turn.
pub(crate) fn turn_failure(body: &ErrorBody, provider: &str) -> (String, Option<Fix>) {
    let message = crate::format::one_line(&body.message);
    let cause = body.data.as_ref().and_then(|data| data.get("cause"));
    if cause.is_some_and(|cause| cause == CONTEXT_OVERFLOW) {
        // NOTE: efrd ends the message with its way out after `; `: `run ,compact or
        // start a new conversation`, or only the new conversation when the newest
        // messages alone do not fit, which a compaction cannot help.
        if let Some((reason, way_out)) = message.rsplit_once("; ") {
            let commands = if way_out.contains(",compact") {
                vec![",compact".to_owned(), "efr new".to_owned()]
            } else {
                vec!["efr new".to_owned()]
            };
            return (reason.to_owned(), Some(Fix::Commands(commands)));
        }
    }
    let fix = match body.code {
        // A turn fails as unauthorized when the provider has no usable credentials.
        ErrorCode::Unauthorized => Some(Fix::command(login_command(provider))),
        // The daemon names the refused model in the data of an `invalid` turn: the
        // provider's refusal has a `model`, a turn setting that no longer fits has a
        // `setting`, which names the model for an effort too.
        ErrorCode::Invalid
            if body.data.as_ref().is_some_and(|data| match data.get("setting") {
                Some(setting) => setting == "model",
                None => data.get("model").is_some(),
            }) =>
        {
            Some(Fix::Sentence(MODEL_HINT))
        }
        _ => None,
    };
    (message, fix)
}

/// How `efr` exits. The zsh plugin and scripts tell the cases apart by the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Exit {
    /// 0: the command did what it was asked.
    Success,
    /// 1: the daemon failed the request, the turn failed, or the connection broke.
    DaemonError,
    /// 1: a config file has an error (`efr config check`, `edit`, `set`, `unset`), the
    /// daemon refused one on `efr config reload`, `efr sandbox check` found the
    /// sandbox unavailable, the rule that `efr sandbox allow remove` asked about
    /// changed in the file, or `efr copy` copied nothing.
    Invalid,
    /// 2: the command line or its input is wrong.
    Usage,
    /// 3: no daemon listens on the socket.
    NotRunning,
    /// 130: the user pressed Ctrl+C, or Esc in the input row, the shell convention for
    /// an interrupt.
    Interrupted,
    /// 128 and the signal's number: SIGTERM or SIGHUP ended a followed turn. `main`
    /// first lets the signal take its default action, so the shell sees the signal.
    Signal(i32),
}

impl Exit {
    /// The process exit code.
    pub(crate) fn code(self) -> u8 {
        match self {
            Exit::Success => 0,
            Exit::DaemonError | Exit::Invalid => 1,
            Exit::Usage => 2,
            Exit::NotRunning => 3,
            Exit::Interrupted => 130,
            Exit::Signal(signal) => {
                u8::try_from(signal).ok().and_then(|signal| 128_u8.checked_add(signal)).unwrap_or(1)
            }
        }
    }
}

/// Every way an `efr` command can fail.
///
/// The message says what failed in one sentence; [`report`](crate::run) adds the
/// sources after it and a hint where there is a useful next step.
#[derive(Debug, thiserror::Error)]
pub(crate) enum CliError {
    /// The XDG directories, and so the socket, could not be found.
    #[error("the efr directories could not be found")]
    Dirs {
        #[source]
        source: StdxError,
    },

    /// An `EFR_*` variable holds a value that cannot be used.
    #[error("an environment variable cannot be used")]
    Environment {
        #[source]
        source: StdxError,
    },

    /// The system random number generator could not be seeded for command ids.
    #[error("the random number generator could not be seeded")]
    Random {
        #[source]
        source: StdxError,
    },

    /// Talking to the daemon failed, including when no daemon is running.
    #[error(transparent)]
    Client(#[from] ClientError),

    /// `--context-json` or `EFR_CONTEXT`, named by `input`, is not the JSON object the
    /// zsh plugin sends.
    #[error("{input} is not a shell context object")]
    InvalidContext {
        input: &'static str,
        #[source]
        source: serde_json::Error,
    },

    /// `EFR_MODE` names no mode and is not `default`. A flag with no mode is clap's usage
    /// error.
    #[error("{} names the mode {value:?}, which does not exist; choose one of: {}", .input.name(), crate::turn_settings::ModeWord::words().collect::<Vec<_>>().join(", "))]
    UnknownMode { input: Var, value: String },

    /// `--mode full` while the daemon's config does not allow full mode
    /// (`permissions.allow_full` is false). The text is the daemon's own for a prompt.
    #[error(
        "full mode is off; to turn it on, run efr config set permissions.allow_full true \
         (docs/permissions.md, \"Full mode\")"
    )]
    FullModeOff,

    /// `--mode full` while the daemon allows full mode but cannot run it, such as when
    /// efrd runs as root.
    #[error("full mode cannot run: {}", .refusal.describe())]
    FullModeRefused { refusal: FullRefusal },

    /// The daemon's model list has no model with this id.
    #[error("the daemon has no model {model:?} ({from}); choose one of: {}", .choices.join(", "))]
    UnknownModel { model: String, from: SettingSource, choices: Vec<String> },

    /// The model does not take the effort.
    #[error("{model} does not take the effort {effort:?} ({from}); choose one of: {}", .choices.join(", "))]
    UnknownEffort { model: String, effort: String, from: SettingSource, choices: Vec<String> },

    /// The effort, for a model whose efforts efr does not know, is not one word of an
    /// effort's form, which the daemon refuses for every model.
    #[error("{model} does not take the effort {effort:?} ({from}); an effort is one word of at most {max} lowercase letters, digits, - and _", max = efr_protocol::EFFORT_MAX_LEN)]
    EffortNotAWord { model: String, effort: String, from: SettingSource },

    /// The daemon's model list marks no model as the default, so a prompt that names
    /// none has no model.
    #[error("the daemon marks no model as its default")]
    NoDefaultModel,

    /// The current directory is unknown, so a relative path or the default project
    /// cannot be found.
    #[error("the current directory is unknown; name the directory with an absolute path")]
    NoWorkingDirectory,

    /// `efr project icon --clear` got an icon as well as a path.
    #[error("efr project icon --clear takes no icon; give only the PATH")]
    IconWithClear,

    /// The daemon refused `efr project icon` as invalid: its reason is a full message
    /// that names the icon and says what to use (TM-Scope 29).
    #[error("{reason}")]
    IconRefused { reason: String },

    /// There is no prompt text to send.
    #[error("the prompt is empty")]
    EmptyPrompt,

    /// An `@path` of the prompt names a file that cannot attach, so nothing was sent;
    /// its note said why (`attach`).
    #[error("a file of the prompt cannot attach")]
    NotAttached,

    /// `efr copy` copied nothing: the last turn has no answer, or the terminal takes no
    /// clipboard write. Its muted row said so.
    #[error("nothing was copied")]
    NothingCopied,

    /// efrd still missed uploads of the prompt after it was sent again.
    #[error("the upload did not arrive")]
    UploadLost,

    /// `efr new` came without the first prompt that a conversation needs.
    #[error("efr new needs the first prompt of the new conversation")]
    NewWithoutPrompt,

    /// `efr send --steer` cannot tell which conversation to steer.
    #[error("efr send --steer needs --conversation, or a shell context with a tty")]
    SteerNeedsConversation,

    /// The terminal has no active conversation to steer.
    #[error("no conversation is active in {tty}")]
    NoActiveConversation { tty: String },

    /// No conversation id starts with what the user typed.
    #[error("no conversation matches {query:?}")]
    ConversationNotFound { query: String },

    /// More than one conversation id starts with what the user typed.
    #[error("{query:?} matches {matches} conversations; type more of the id")]
    AmbiguousConversation { query: String, matches: usize },

    /// `efr resume N` names a row that the list of recent conversations does not have.
    #[error("the list of recent conversations has no row {n}; it has {count}")]
    NoResumeRow { n: usize, count: usize },

    /// The id start of `efr resume` matches more than one conversation; each match is
    /// its id and its title.
    #[error("{query:?} matches {} conversations: {}; type more of the id", .matches.len(), .matches.join(", "))]
    ResumeAmbiguous { query: String, matches: Vec<String> },

    /// `efr resume` with a conversation came without a terminal, which it moves the
    /// conversation to.
    #[error(
        "efr resume needs a terminal: run it in the shell that is to continue the conversation"
    )]
    ResumeNeedsTerminal,

    /// `efr resume --take` came without N or a conversation to move.
    #[error("efr resume --take needs N or a conversation id")]
    ResumeTakeWithoutTarget,

    /// `efr search` came without words to find.
    #[error("efr search needs the words to find")]
    SearchWithoutWords,

    /// The query of a search has more code points than efrd takes.
    #[error("the query is longer than {max} characters", max = crate::commands::search::MAX_QUERY_CHARS)]
    QueryTooLong { chars: usize },

    /// The query of a search has more words and phrases than efrd takes.
    #[error("the query has more than {max} words", max = crate::commands::search::MAX_QUERY_TERMS)]
    QueryTooManyWords { words: usize },

    /// `efr shell` found a command that waits for a password, and stdin is not a
    /// terminal: efr reads a password only where nothing shows it.
    #[error("efr shell reads a password only on a terminal, and stdin is not one")]
    ShellNeedsTerminal,

    /// Another open terminal holds the conversation, and there is no terminal to ask
    /// on. Nothing moved.
    #[error("{} is open in {tty}; efr resume --take {target} moves it", .title.as_deref().map_or_else(|| "the conversation".to_owned(), |title| format!("{title:?}")))]
    ResumeHeld { title: Option<String>, tty: String, target: String },

    /// `efr conversation delete` cannot ask its question: stdin is no terminal, and
    /// `--yes` is not given. Nothing was deleted.
    #[error("efr conversation delete needs a terminal or --yes; nothing was deleted")]
    DeleteNeedsYes,

    /// Another open terminal holds the conversation that `efr conversation delete`
    /// should delete, and efr cannot ask: stdin is no terminal. Nothing was deleted.
    #[error("{} is open in {tty}; efr conversation delete --force {target} deletes it", .title.as_deref().map_or_else(|| "the conversation".to_owned(), |title| format!("{title:?}")))]
    DeleteHeld { title: Option<String>, tty: String, target: String },

    /// A turn runs in the conversation that `efr conversation delete` should delete,
    /// and efr cannot ask: stdin is no terminal. Nothing was deleted.
    #[error(
        "a turn runs in the conversation; efr conversation delete --force {target} stops it and deletes the conversation"
    )]
    DeleteBusy { target: String },

    /// The daemon does not know a method of this efr: it is an older build.
    #[error("efrd is older than this efr; restart it: systemctl --user restart efrd")]
    OlderDaemon,

    /// `efr diff` found no conversation, so there is no turn to show.
    #[error("there is no conversation yet, so no turn changed a file")]
    NoConversation,

    /// `efr compact` found no conversation, so there is no context to compact.
    #[error("there is no conversation yet, so there is no context to compact")]
    NothingToCompact,

    /// `efr undo` found no conversation, so there is no turn to undo.
    #[error("there is no conversation yet, so there is no turn to undo")]
    NothingToUndo,

    /// `efr undo` cannot ask its question: stdin is no terminal, and `--yes` is not
    /// given. It changed nothing.
    #[error("efr undo needs a terminal or --yes; nothing changed")]
    UndoNeedsYes,

    /// The preview of `efr undo` without `--force` writes nothing: each path or ref
    /// that it would act on changed after the turn, or waits for a later turn. Nothing
    /// changed.
    #[error(
        "efr undo changed nothing: {count} {} only with --force; efr undo --force acts on {}",
        if *.count == 1 { "path acts" } else { "paths act" },
        if *.count == 1 { "it" } else { "them" }
    )]
    UndoNeedsForce { count: usize },

    /// The daemon refused the undo, or it must wait: the turn's undo needs `--force`, a
    /// turn runs, or nothing is left to undo. Nothing changed.
    #[error("efr undo changed nothing: {}", .body.message)]
    UndoRefused { body: ErrorBody },

    /// `efr away` found no conversation, so there is none to be away from.
    #[error("there is no conversation yet, so there is none to be away from")]
    NobodyToBeAwayFrom,

    /// `efr jobs stop` found no conversation, so there is no job to stop.
    #[error("there is no conversation yet, so there is no job to stop")]
    NoConversationForJobs,

    /// The daemon has no diff of the turn that `efr diff` asked for: the conversation
    /// has no turn, or efr took no snapshot of it.
    #[error("there is no diff of {what}: {reason}")]
    NoDiff { what: String, reason: String },

    /// The turn ended with an error from the daemon or the model provider.
    #[error("the turn failed with {}: {}", .body.code, .body.message)]
    TurnFailed { body: ErrorBody },

    /// Another client interrupted the turn.
    #[error("the turn was interrupted")]
    TurnInterrupted,

    /// The daemon restarted while the turn ran, so it was cancelled.
    #[error("the turn was cancelled because the daemon restarted")]
    TurnCancelled,

    /// `efr notice` wrote no rows: its stdout is no terminal, a mark is not one, or the
    /// read failed or took too long. The plugin then prints the plain text of the lines.
    #[error("the rows of the notice could not be written")]
    NoticeNotShown,

    /// The daemon ended the subscription before the turn ended.
    #[error("the daemon stopped sending the turn's events before it ended")]
    SubscriptionEnded,

    /// The subscription fell behind again and again; the terminal cannot keep up.
    #[error("the turn's events arrived faster than they could be shown, {times} times")]
    FellBehind { times: u32 },

    /// The login stream ended without a completed login.
    #[error("the daemon ended the login before it completed")]
    LoginIncomplete,

    /// `--from-env` named a variable that this shell does not set.
    #[error("{name} is not set in this shell")]
    KeyVariableUnset { name: &'static str },

    /// The prompt, stdin or the variable gave no key.
    #[error("no key came from {from}")]
    NoKey { from: &'static str },

    /// Stdin held more than any API key.
    #[error("{from} holds more than an API key")]
    KeyTooLong { from: &'static str },

    /// Stdin could not be read.
    #[error("the key could not be read from stdin")]
    KeyInput {
        #[source]
        source: io::Error,
    },

    /// The check of a key with its provider got no answer, or a busy one. `retry` is
    /// the command that stores the key without the check.
    #[error("the daemon failed the login with {}: {}", .body.code, .body.message)]
    KeyNotChecked { body: ErrorBody, retry: &'static str },

    /// The user pressed Ctrl+C.
    #[error("interrupted")]
    Interrupted,

    /// The user pressed Esc in the input row, and the turn that it stopped was the last
    /// one to follow.
    #[error("interrupted with Esc")]
    Escaped,

    /// A signal that asks the process to end (SIGTERM, SIGHUP) came while a turn was
    /// followed.
    #[error("ended by signal {signal}")]
    Ended { signal: i32 },

    /// Writing to stdout failed, usually because the reader of a pipe went away.
    #[error("the output could not be written")]
    Output {
        #[source]
        source: io::Error,
    },

    /// Reading keys from the terminal failed.
    #[error("the terminal could not be read")]
    Terminal {
        #[source]
        source: io::Error,
    },

    /// A config file has an error, which the command has already printed with its
    /// place.
    #[error("the config file has an error")]
    ConfigInvalid,

    /// The config file could not be read, created or written.
    #[error("config.toml could not be changed")]
    ConfigFile {
        #[source]
        source: Box<ConfigError>,
    },

    /// The editor of `efr config edit` could not be started.
    #[error("the editor {editor:?} could not be started")]
    Editor {
        editor: String,
        #[source]
        source: io::Error,
    },

    /// The editor of `efr config edit` failed, so the file is not checked.
    #[error("the editor {editor:?} exited with {status}")]
    EditorFailed { editor: String, status: std::process::ExitStatus },

    /// `efr sandbox check` found the sandbox unavailable; it has already printed why.
    #[error("the sandbox is not available")]
    SandboxUnavailable,

    /// `efr sandbox allow remove N` names a rule that `config.toml` does not have.
    #[error("sandbox.allow has no rule {index}; config.toml has {count}")]
    NoAllowRule { index: usize, count: usize },

    /// `efr sandbox allow remove` cannot ask its question: stdin is no terminal. It
    /// changed nothing.
    #[error("efr sandbox allow remove needs a terminal for its question; nothing changed")]
    AllowRemoveNeedsTerminal,

    /// `efr sandbox allow add` cannot ask its question: stdin is no terminal, and
    /// `--yes` was not given. It changed nothing.
    #[error("efr sandbox allow add needs a terminal for its question, or --yes; nothing changed")]
    AllowAddNeedsTerminal,

    /// The port of `efr sandbox allow add host HOST:PORT` is no number from 1 to 65535.
    #[error("{port:?} is no port; give HOST or HOST:PORT, such as example.com:8443")]
    AllowAddPort { port: String },

    /// The rule at the index that `efr sandbox allow remove` showed is another rule now:
    /// the file changed after the question. Nothing changed.
    #[error("sandbox.allow[{index}] changed after the question; nothing changed")]
    AllowRuleMoved { index: usize },

    /// `efr device add` cannot ask about the phone: stdin is no terminal. Nothing was
    /// paired.
    #[error("efr device add needs a terminal to ask about the phone; nothing was paired")]
    DeviceAddNeedsTerminal,

    /// The pairing of `efr device add` ended without a device, for `reason`.
    #[error("{}; nothing was paired", pair_end_text(*.reason))]
    PairingEnded { reason: efr_protocol::PairEnd },

    /// The stream of `efr device add` ended before it said how the pairing ended.
    #[error("efrd ended the pairing without a result; nothing was paired")]
    PairingIncomplete,

    /// The QR code of `efr device add` could not be made from efrd's payload.
    #[error("the pairing code could not be drawn: {reason}")]
    PairingCode { reason: String },

    /// No device id starts with what the user typed.
    #[error("no device matches {query:?}; efr device list shows the devices")]
    DeviceNotFound { query: String },

    /// More than one device id starts with what the user typed.
    #[error("{query:?} matches {matches} devices; type more of the id")]
    AmbiguousDevice { query: String, matches: usize },
}

/// Why a pairing ended, as a person reads it.
fn pair_end_text(reason: efr_protocol::PairEnd) -> &'static str {
    match reason {
        efr_protocol::PairEnd::Expired => {
            "the pairing expired, or the phone left before the answer"
        }
        efr_protocol::PairEnd::Attempts => "efrd closed the pairing after too many wrong tokens",
        efr_protocol::PairEnd::Refused => "the pairing was refused",
        _ => "the pairing ended",
    }
}

impl CliError {
    /// The exit code for this failure.
    pub(crate) fn exit(&self) -> Exit {
        match self {
            // NOTE: no daemon can listen on a socket path that long, and nothing was sent.
            CliError::Client(
                ClientError::DaemonNotRunning { .. } | ClientError::SocketPathTooLong { .. },
            ) => Exit::NotRunning,
            CliError::InvalidContext { .. }
            | CliError::UnknownMode { .. }
            | CliError::UnknownModel { .. }
            | CliError::FullModeOff
            | CliError::FullModeRefused { .. }
            | CliError::UnknownEffort { .. }
            | CliError::EffortNotAWord { .. }
            | CliError::EmptyPrompt
            | CliError::NotAttached
            | CliError::NewWithoutPrompt
            | CliError::SteerNeedsConversation
            | CliError::NoWorkingDirectory
            | CliError::IconWithClear
            | CliError::KeyVariableUnset { .. }
            | CliError::NoKey { .. }
            | CliError::KeyTooLong { .. }
            | CliError::UndoNeedsYes
            | CliError::DeleteNeedsYes
            | CliError::NoAllowRule { .. }
            | CliError::AllowRemoveNeedsTerminal
            | CliError::AllowAddNeedsTerminal
            | CliError::AllowAddPort { .. }
            | CliError::AmbiguousConversation { .. }
            | CliError::NoResumeRow { .. }
            | CliError::ResumeAmbiguous { .. }
            | CliError::ResumeNeedsTerminal
            | CliError::ResumeTakeWithoutTarget
            | CliError::SearchWithoutWords
            | CliError::QueryTooLong { .. }
            | CliError::QueryTooManyWords { .. }
            | CliError::ShellNeedsTerminal
            | CliError::DeviceAddNeedsTerminal
            | CliError::AmbiguousDevice { .. } => Exit::Usage,
            CliError::Interrupted | CliError::Escaped => Exit::Interrupted,
            CliError::Ended { signal } => Exit::Signal(*signal),
            CliError::ConfigInvalid
            | CliError::SandboxUnavailable
            | CliError::NothingCopied
            | CliError::AllowRuleMoved { .. } => Exit::Invalid,
            _ => Exit::DaemonError,
        }
    }

    /// What fixes the failure, as plain text, with the default provider in a login fix.
    /// See [`hint_for`](Self::hint_for).
    #[cfg(test)]
    pub(crate) fn hint(&self) -> Option<String> {
        self.hint_for(efr_config::DEFAULT_PROVIDER).as_ref().map(Fix::text)
    }

    /// What fixes the failure, on its own row after the error. The ones a first run
    /// meets most (no daemon, no login) name the command that fixes them; a login fix
    /// names the login of `provider`, the provider of the config.
    pub(crate) fn hint_for(&self, provider: &str) -> Option<Fix> {
        match self {
            CliError::Client(ClientError::DaemonNotRunning { .. }) => {
                Some(Fix::command("systemctl --user start efrd"))
            }
            CliError::Client(ClientError::SocketPathTooLong { .. }) => {
                Some(Fix::Sentence("set EFR_RUNTIME_DIR, or EFR_HOME, to a shorter directory"))
            }
            CliError::Client(
                ClientError::ConnectTimedOut { .. } | ClientError::HelloTimedOut { .. },
            ) => Some(Fix::Sentence(
                "the daemon is not answering; its log: journalctl --user -u efrd",
            )),
            CliError::Client(ClientError::ProtocolMismatch { .. }) => Some(Fix::Sentence(
                "efr and efrd come from different builds; install both from one build",
            )),
            CliError::Dirs { source: StdxError::RuntimeDirUnset } => Some(Fix::Sentence(
                "a systemd login sets XDG_RUNTIME_DIR; without one, set EFR_HOME or EFR_RUNTIME_DIR",
            )),
            CliError::Dirs { source: StdxError::HomeNotFound } => {
                Some(Fix::Sentence("set HOME, or EFR_HOME"))
            }
            CliError::TurnFailed { body } => turn_failure(body, provider).1,
            CliError::KeyNotChecked { retry, .. } => Some(Fix::Sentence(retry)),
            CliError::KeyVariableUnset { .. } | CliError::NoKey { .. } => Some(Fix::Sentence(
                "give the key on a terminal, which does not show it, or on stdin, such as: printenv OPENAI_API_KEY | efr login openai-api",
            )),
            CliError::UndoRefused { body } => match crate::commands::undo::refused_kind(body) {
                Some("later_turns_not_undone") => Some(Fix::Sentence(
                    "undo the newer turn first, or add --force to undo this one anyway",
                )),
                Some("nothing_to_undo") => {
                    Some(Fix::Sentence("efr undo --list shows the turns and their state"))
                }
                Some("no_redo") => {
                    Some(Fix::Sentence("efr undo --list shows which turns are undone"))
                }
                _ => None,
            },
            CliError::SearchWithoutWords => {
                Some(Fix::Sentence(",resume in zsh, or efr resume, lists the recent conversations"))
            }
            CliError::NewWithoutPrompt => Some(Fix::Sentence(
                "in zsh, a bare ,new makes the next , line start a new conversation",
            )),
            CliError::NoAllowRule { .. } | CliError::AllowRuleMoved { .. } => {
                Some(Fix::Sentence("efr sandbox allow lists the rules with their numbers"))
            }
            // NOTE: efrd names a tailnet listener that is off or down in the error data.
            CliError::Client(ClientError::Server { body }) => {
                match body.data.as_ref().and_then(|data| data.get("remote")) {
                    Some(remote) if remote == "off" => Some(Fix::Sentence(
                        "turn it on with: efr config set remote.enabled true, then restart efrd: systemctl --user restart efrd",
                    )),
                    Some(remote) if remote == "not_listening" => Some(Fix::Sentence(
                        "check that Tailscale runs and is logged in: tailscale status; efrd's log: journalctl --user -u efrd",
                    )),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// True when the failure needs no message: the reader of stdout went away, the user
    /// interrupted and already sees that, the view of the turn showed how it ended, or
    /// the note of a file that cannot attach said why nothing was sent.
    pub(crate) fn is_silent(&self) -> bool {
        match self {
            CliError::Output { source } => source.kind() == io::ErrorKind::BrokenPipe,
            // NOTE: the view of the turn showed a failed or interrupted turn already:
            // `✗ failed` with its reason and its fix, or `■ interrupted`.
            CliError::TurnFailed { .. } | CliError::TurnInterrupted => true,
            CliError::Interrupted
            | CliError::Escaped
            | CliError::Ended { .. }
            | CliError::ConfigInvalid
            | CliError::SandboxUnavailable
            | CliError::NothingCopied
            | CliError::NotAttached => true,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests;
