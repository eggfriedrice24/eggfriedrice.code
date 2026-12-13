//! The engine's answer: `Allow`, `Ask` or `Deny`, with the reasons behind it.

use std::fmt;
use std::path::PathBuf;

use efr_protocol::{BusKind, ExitKind, Grant, Origin};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::exits::ExitNeed;
use crate::{Access, Construct, CriticalDelete, PathClass};

/// What happens to a tool call, ordered from the least to the most strict, so the
/// strictest of several effects is their maximum.
///
/// The enum is deliberately exhaustive: the check point in `efr-conversation` must
/// handle every effect, and a new one must not fall into a wildcard arm.
// NOTE: a rule in the configuration may not use `contain`: only the built-in policy of
// the `auto` mode decides it, `Policy::new` refuses it, and the JSON schema of a rule
// leaves it out. This text stays a comment, because the doc comment goes into the
// published schema of `config.toml`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Effect {
    /// The call runs.
    Allow,
    /// The call runs at once in the `auto` sandbox, with no question. Only the `auto`
    /// mode gives it; the check point runs the call with `Launch::Contained`.
    #[schemars(skip)]
    Contain,
    /// The call waits until the user approves or denies it.
    Ask,
    /// The call does not run; the model gets an error that names the reason.
    Deny,
}

impl fmt::Display for Effect {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Effect::Allow => "allow",
            Effect::Contain => "contain",
            Effect::Ask => "ask",
            Effect::Deny => "deny",
        })
    }
}

/// The decision about one tool call: the strictest effect of its reasons.
///
/// Only the engine builds decisions, so the effect always agrees with the reasons.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decision {
    effect: Effect,
    reasons: Vec<Reason>,
    notes: Vec<String>,
    /// The real path of each write grant path and named socket of a shell call in
    /// `auto`, from the daemon's facts ([`CallFacts::real_paths`](crate::CallFacts)), for
    /// the always-allow matcher (phase E).
    real_paths: Vec<(PathBuf, PathBuf)>,
}

impl Decision {
    /// A decision from the reasons for every requirement. No reasons means a bug in the
    /// engine, and the decision fails closed.
    pub(crate) fn from_reasons(reasons: Vec<Reason>) -> Self {
        let effect = reasons.iter().map(|reason| reason.effect).max().unwrap_or(Effect::Deny);
        Decision { effect, reasons, notes: Vec::new(), real_paths: Vec::new() }
    }

    /// The decision with `notes` for the model.
    #[must_use]
    pub(crate) fn with_notes(mut self, notes: Vec<String>) -> Self {
        self.notes = notes;
        self
    }

    /// The decision with the real paths of the call's grants, for
    /// [`Engine::always`](crate::Engine::always).
    #[must_use]
    pub(crate) fn with_real_paths(mut self, real_paths: Vec<(PathBuf, PathBuf)>) -> Self {
        self.real_paths = real_paths;
        self
    }

    /// The real path of each write grant path and named socket of the call, as the
    /// daemon's facts gave them (phase E). Empty outside `auto` and for a file tool.
    pub(crate) fn real_paths(&self) -> &[(PathBuf, PathBuf)] {
        &self.real_paths
    }

    /// Notes for the model about what the engine dropped from the call's `needs`, one
    /// sentence each in brackets, such as a host that the proxy's allow list already
    /// holds (efr's auto spec, 7.3). The turn adds them to the tool result. Empty for
    /// most calls.
    pub fn notes(&self) -> &[String] {
        &self.notes
    }

    /// What happens to the call.
    pub fn effect(&self) -> Effect {
        self.effect
    }

    /// One reason per requirement, in the order the requirements were declared, then
    /// the reasons for an interactive call, for a change of efr's settings and for a
    /// delete or a move.
    pub fn reasons(&self) -> &[Reason] {
        &self.reasons
    }

    /// The reasons that set the effect: why the call is denied, or what needs approval.
    pub fn deciding(&self) -> impl Iterator<Item = &Reason> {
        self.reasons.iter().filter(move |reason| reason.effect == self.effect)
    }

    /// The exits of the call in the `auto` mode: what it needs beyond the sandbox, in
    /// the order the engine found them. The check point turns them into a launch.
    pub fn exits(&self) -> impl Iterator<Item = &ExitNeed> {
        self.reasons.iter().filter_map(|reason| match &reason.subject {
            Subject::Exit { need } => Some(need),
            _ => None,
        })
    }

    /// The deletes of the call that the delete guard refused, in the order the engine
    /// found them. Only tests read them so; a client reads each reason with its cause.
    #[cfg(test)]
    pub(crate) fn critical(&self) -> impl Iterator<Item = &CriticalDelete> {
        self.reasons.iter().filter_map(|reason| match &reason.subject {
            Subject::CriticalDelete { delete } => Some(delete),
            _ => None,
        })
    }

    /// The grants of the views of the call, in the order the engine found them: what
    /// the launch gets with no exit and no question, such as `Grant::NetView`.
    pub fn view_grants(&self) -> impl Iterator<Item = &Grant> {
        self.reasons.iter().filter_map(|reason| match &reason.subject {
            Subject::View { grant } => Some(grant),
            _ => None,
        })
    }
}

/// Why one requirement got its effect.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reason {
    /// The requirement.
    pub subject: Subject,
    /// The effect for this requirement alone.
    pub effect: Effect,
    /// What set the effect.
    pub cause: Cause,
}

/// The requirement that a [`Reason`] is about.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Subject {
    /// A path that the call reads or writes.
    Path {
        /// The path in lexical normal form, or as declared when it is relative.
        path: PathBuf,
        /// Read or write.
        access: Access,
        /// The class, or `None` for a relative path.
        class: Option<PathClass>,
    },
    /// A command line that the call runs.
    Command {
        /// The line as the model wrote it.
        line: String,
        /// The simple commands that gave a line of several its effect, when that
        /// effect is `ask` or `deny`, each as its words (without the harmless
        /// assignments and the redirections), in the order of the line. Empty for a
        /// line of one simple command, a line that cannot be split and an allowed line.
        /// An approval names them, so the user sees which parts of a long line ask.
        deciding: Vec<Vec<String>>,
    },
    /// Network access by the call itself.
    Network,
    /// The call may wait for input at the terminal.
    Interactive,
    /// The call changes efr's own settings.
    Settings {
        /// What changes, in plain words.
        summary: String,
        /// True when the change loosens permissions.
        loosens: bool,
    },
    /// The call deletes or moves a file, and `efr undo` cannot bring every file back
    /// for this turn.
    Destructive,
    /// An action of the call that leaves the `auto` sandbox: an exit.
    Exit {
        /// The exit.
        need: ExitNeed,
    },
    /// The call types its line into a shell that runs inside the hidden one.
    NestedShell,
    /// The call starts a background job (the shell tool's `background: true`), which
    /// runs on after its turn, while nobody watches it.
    Job,
    /// A part of a background job's line that no job may hold (`crate::job_refusal`).
    JobPart {
        /// The simple command, its words joined by spaces, or the whole line.
        part: String,
        /// The kind of its exit.
        kind: ExitKind,
    },
    /// A delete or a move of a tree that the delete guard refuses: in `auto` home, `/`,
    /// a system dir, a project, a dir that holds several projects, a floor, efr's files
    /// or a secret, or a target that efr cannot read; in full mode only the whole tree
    /// of `/`, of home or of a dir above home.
    CriticalDelete {
        /// The delete.
        delete: CriticalDelete,
    },
    /// A read-only view of the host that the call gets with no exit and no question,
    /// such as `Grant::NetView` (phase D1) or `Grant::BusFilter`, the call's own
    /// filtered bus (phase E). It never raises the effect: its reason is `Contain`, and
    /// it is never an exit.
    View {
        /// The grant of the view.
        grant: Grant,
    },
    /// The call declared no requirement.
    Nothing,
    /// The model's `needs` of a shell call in `auto` (efr's r014 plan, 3.2).
    Needs,
}

/// What set the effect of a [`Reason`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Cause {
    /// A rule matched, and it was the last rule to match.
    Rule {
        /// The policy that holds the rule.
        layer: Layer,
        /// The rule's position in that policy, counted from 0.
        index: usize,
    },
    /// A rule matched one simple command of a command line with several, and that
    /// command set the line's effect.
    Part {
        /// The policy that holds the rule.
        layer: Layer,
        /// The rule's position in that policy, counted from 0.
        index: usize,
        /// The simple command, its words joined by spaces.
        part: String,
    },
    /// The command line holds something that no command rule can judge, so only a rule
    /// for every command line matched it, and that rule decided.
    Opaque {
        /// What the line holds.
        construct: Construct,
        /// The policy that holds the rule.
        layer: Layer,
        /// The rule's position in that policy, counted from 0.
        index: usize,
    },
    /// The command line runs a program as another user, which always needs approval.
    Privileged {
        /// The program, such as `sudo`.
        program: String,
    },
    /// A rule allowed reading everything below the path, but a secret lies below it,
    /// so the user must approve.
    ReachesSecret {
        /// The first secret below the path that no rule allows.
        secret: PathBuf,
    },
    /// A rule allowed writing the path, but efr's configuration lies below it, so the
    /// user must approve.
    ReachesWriteSealed {
        /// The write-sealed location below the path.
        root: PathBuf,
    },
    /// The path holds efr's own credentials, which no rule opens.
    Sealed,
    /// The call writes efr's configuration, which no tool may write and no rule opens.
    WriteSealed,
    /// The call writes efr's own programs, or its runtime, data or state outside
    /// `$SCRATCH` and efr's trash, which no tool may write and no rule opens: they hold
    /// the hidden shells' startup files, the launcher, the database and the backups.
    EfrOwn,
    /// No rule matched, so the engine refused.
    NoRule,
    /// The path is relative, so its class is unknown.
    NotAbsolute,
    /// The turn comes from a remote origin. Outside `auto`, a rule allowed the
    /// requirement, but a remote turn needs approval for everything outside `$SCRATCH`.
    /// In every mode, the call declared nothing, so the engine cannot judge it.
    RemoteOrigin {
        /// The origin.
        origin: Origin,
    },
    /// The call may wait for input at the terminal, so the user must be there.
    Interactive,
    /// The call changes efr's own settings, which only the user approves, in every
    /// mode and whatever the rules say.
    SettingsChange,
    /// The call changes efr's own settings, and the turn comes from a remote origin,
    /// which may read the settings but never change them.
    RemoteSettings {
        /// The origin.
        origin: Origin,
    },
    /// The call deletes or moves a file, so the user approves it, in every mode and
    /// whatever the rules say. Only in `auto`, and only when `efr undo` can bring back
    /// every file that the call writes, does it run with no question (phase B).
    Destructive,
    /// The call declared nothing that needs a decision.
    NoRequirements,
    /// The `auto` sandbox holds what the requirement does, so the call runs contained
    /// and nobody is asked. A rule that allows a command line cannot lift the sandbox.
    Contained,
    /// The requirement leaves the `auto` sandbox: the classifier or the user approves
    /// it, as its [`Approver`](crate::Approver) says, or a floor refuses it before any
    /// question.
    Exit {
        /// The kind of the exit.
        kind: ExitKind,
    },
    /// A file tool in `auto` writes a path that a built-in rule asks about, outside the
    /// turn's project and `$SCRATCH`. efrd writes it outside the sandbox, so the exit of
    /// the same path decides, by the classifier or the user (spec 7.4). The effect is
    /// `Contain`, never `Allow`: a file tool does not run in the launcher, and the check
    /// point asks for every such `Contain`, so a call whose exit got lost still asks.
    ExitDecides,
    /// The call asks for a nested shell, which the `auto` mode never runs: no shell
    /// outlives a contained call.
    NestedShell,
    /// A delete in a real tool cache after a contained call names a path that efr does
    /// not delete there: one outside every cache, a floor such as `~/.cargo/bin`, or a
    /// mask.
    NotCacheFile,
    /// The call starts a background job outside `auto`, so the user approves it first,
    /// whatever the rules say: no classifier and no rule decides it.
    JobAsks,
    /// A part of the line cannot run as a background job, in every mode and whatever
    /// the user answers ([`crate::JOB_REFUSAL`]).
    NotAsJob,
    /// Full mode lets the requirement run with no question.
    Full,
    /// An `ask` rule of the user or of the conversation matched a call of full mode.
    /// Full mode asks no question, so the call does not run (efr's r017 plan, D6).
    AskRuleInFull {
        /// The policy that holds the rule.
        layer: Layer,
        /// The rule's position in that policy, counted from 0.
        index: usize,
    },
    /// A need of the call that efr cannot use, or cannot serve in the `auto` sandbox
    /// (efr's r014 plan, 3.2). The call does not run, and the model reads the text.
    NeedError {
        /// What the model reads, one or two sentences that say what to change.
        text: String,
    },
    /// A contained call of `auto` runs a program as another user, such as `sudo`, with
    /// no `needs.outside` (efr's r014 plan, 3.7). It cannot work in the sandbox, so efr
    /// refuses it before any review and names the need.
    NeedsOutside {
        /// The program, such as `sudo`.
        program: String,
    },
    /// A delete of a tree that only the user may give up (efr's r014 plan, 3.9): the
    /// delete guard refuses it before any review. In `auto` it covers every hit of the
    /// guard that the sandbox does not hold; in full mode only a delete of the whole
    /// tree of `/`, of the home directory or of a dir above it (efr's r017 plan, D4).
    GuardedDelete,
}

/// What the model reads when a contained call of `auto` runs `program`, a program that
/// runs as another user, with no `needs.outside` ([`Cause::NeedsOutside`]).
pub fn needs_outside_text(program: &str) -> String {
    format!(
        "{program} does not work in the auto sandbox. Call again with needs.outside, with \
         this command alone in the line."
    )
}

/// The policy that a rule belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    /// The engine's policy: the built-in policy of the turn's permission mode, then the
    /// user's configured rules.
    Machine,
    /// The rules of one conversation.
    Conversation,
}

impl fmt::Display for Layer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Layer::Machine => "machine",
            Layer::Conversation => "conversation",
        })
    }
}

impl Reason {
    /// The line that the model reads, such as `write /home/u/.zshrc (user config): ask,
    /// by efr's policy for this mode`: the [`Display`](fmt::Display) line without the
    /// number of a rule. The number is an index into efr's tables. It tells the model
    /// nothing, and a model that repeats "rule 5" tells the user nothing. Logs keep
    /// the number.
    pub fn for_model(&self) -> impl fmt::Display + '_ {
        ForModel(self)
    }

    fn write(&self, f: &mut fmt::Formatter<'_>, numbered: bool) -> fmt::Result {
        write!(f, "{}: {}", self.subject, self.effect)?;
        let rule = |layer: Layer, index: usize| -> String {
            match (numbered, layer) {
                (true, layer) => format!("by rule {index} of the {layer} policy"),
                (false, Layer::Machine) => "by efr's policy for this mode".to_owned(),
                (false, Layer::Conversation) => "by a rule of this conversation".to_owned(),
            }
        };
        match &self.cause {
            Cause::Rule { layer, index } => write!(f, ", {}", rule(*layer, *index)),
            Cause::Part { layer, index, part } => {
                write!(f, ", {} for {part:?}", rule(*layer, *index))
            }
            Cause::Opaque { construct, layer, index } => write!(
                f,
                ", {}, because the line holds {construct}, which no command rule can judge",
                rule(*layer, *index)
            ),
            Cause::Privileged { program } => {
                write!(f, ", because {program} runs commands as another user")
            }
            Cause::ReachesSecret { secret } => {
                write!(f, ", because the secret {} lies below it", secret.display())
            }
            Cause::ReachesWriteSealed { root } => {
                write!(f, ", because efr's configuration at {} lies below it", root.display())
            }
            Cause::Sealed => {
                f.write_str(", because efr keeps its own credentials there and no rule opens them")
            }
            Cause::WriteSealed => f.write_str(
                ", because efr's configuration is there, and only the user changes it, not a tool",
            ),
            Cause::EfrOwn => f.write_str(
                ", because efr keeps its own programs or state there, and no tool changes them",
            ),
            Cause::NoRule => f.write_str(", because no rule matched"),
            Cause::NotAbsolute => f.write_str(", because the path is not absolute"),
            Cause::RemoteOrigin { origin } if self.subject == Subject::Nothing => write!(
                f,
                ", because the turn comes from {} and the call declares nothing to judge",
                origin_name(*origin)
            ),
            Cause::RemoteOrigin { origin } => {
                write!(
                    f,
                    ", because the turn comes from {} and is outside $SCRATCH",
                    origin_name(*origin)
                )
            }
            Cause::Interactive => f.write_str(", because the user must answer at the terminal"),
            Cause::SettingsChange => {
                f.write_str(", because only the user approves a change of efr's settings")
            }
            Cause::RemoteSettings { origin } => write!(
                f,
                ", because a turn from {} may read efr's settings but not change them",
                origin_name(*origin)
            ),
            Cause::Destructive => f.write_str(
                ", because the user approves each delete and move that efr undo cannot \
                 bring back",
            ),
            Cause::NoRequirements => Ok(()),
            Cause::Contained => f.write_str(", because the auto sandbox holds it"),
            Cause::Exit { kind } if kind.is_floor() => {
                f.write_str(", because it reaches a floor of efr, which no approval opens")
            }
            Cause::Exit { .. } => {
                f.write_str(", because it is an action that the auto sandbox holds back")
            }
            Cause::ExitDecides => {
                f.write_str(", because efr writes it outside the sandbox and its exit decides")
            }
            Cause::NotCacheFile => f.write_str(
                ", because efr deletes only the plain files of a tool cache, never a path \
                 outside it, a pinned file or a mask",
            ),
            Cause::NestedShell => f.write_str(
                ", because nested_shell is not available in auto: no shell outlives a \
                 contained call. For sudo or ssh, call shell without it; the command is an exit",
            ),
            Cause::JobAsks => f.write_str(
                ", because outside auto the user approves each background job before it starts",
            ),
            Cause::NotAsJob => write!(f, ", because {}", crate::JOB_REFUSAL),
            Cause::Full => f.write_str(", because full mode runs it with no question"),
            Cause::AskRuleInFull { layer, index } => write!(
                f,
                ", {}; full mode asks no question, so it did not run",
                rule(*layer, *index)
            ),
            Cause::NeedError { text } => write!(f, ": {text}"),
            Cause::NeedsOutside { program } => write!(f, ": {}", needs_outside_text(program)),
            Cause::GuardedDelete => f.write_str(", because only the user may give up this tree"),
        }
    }
}

/// One line for a log or an approval summary, such as `write /home/u/.zshrc (user
/// config): ask, by rule 4 of the machine policy`. The model reads
/// [`Reason::for_model`].
impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.write(f, true)
    }
}

/// The line of [`Reason::for_model`].
struct ForModel<'a>(&'a Reason);

impl fmt::Display for ForModel<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.write(f, false)
    }
}

impl fmt::Display for Subject {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Subject::Path { path, access, class: Some(class) } => {
                write!(f, "{access} {} ({class})", path.display())
            }
            Subject::Path { path, access, class: None } => write!(f, "{access} {}", path.display()),
            Subject::Command { line, .. } => write!(f, "run {line:?}"),
            Subject::Network => f.write_str("network access"),
            Subject::Interactive => f.write_str("input at the terminal"),
            Subject::Settings { summary, loosens: false } => {
                write!(f, "change settings: {summary}")
            }
            Subject::Settings { summary, loosens: true } => {
                write!(f, "change settings: {summary} (loosens permissions)")
            }
            Subject::Destructive => f.write_str("delete or move files"),
            Subject::Exit { need } => write!(f, "exit {need}"),
            Subject::NestedShell => f.write_str("a nested shell"),
            Subject::Job => f.write_str("start a background job"),
            Subject::JobPart { part, kind } => write!(f, "run {part:?} as a job ({kind})"),
            Subject::View { grant: Grant::NetView } => f.write_str("the host's network view"),
            Subject::View { grant: Grant::BusFilter { bus: BusKind::System } } => {
                f.write_str("the filtered system bus")
            }
            Subject::View { grant: Grant::BusFilter { bus: BusKind::Session } } => {
                f.write_str("the filtered session bus")
            }
            Subject::CriticalDelete { delete } => write!(f, "delete {}", delete.target),
            Subject::View { .. } => f.write_str("a view of the host"),
            Subject::Nothing => f.write_str("no requirements"),
            Subject::Needs => f.write_str("the needs of the call"),
        }
    }
}

fn origin_name(origin: Origin) -> &'static str {
    match origin {
        Origin::Shell => "the shell",
        Origin::Cli => "the CLI",
        Origin::Proxy => "the PTY proxy",
        Origin::Phone => "the phone",
        _ => "a remote client",
    }
}

#[cfg(test)]
mod tests;
