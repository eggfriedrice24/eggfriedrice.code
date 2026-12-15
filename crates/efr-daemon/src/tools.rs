//! The tools: the registry composed from `efr-tools`, offered to conversations through
//! the `Toolbox` trait of `efr-conversation`.
//!
//! `efr-conversation` cannot depend on `efr-tools` (the chain reaches `efr-shell`, a
//! forbidden edge), so [`DaemonToolbox`] copies between the two, field by field: specs
//! to tool definitions, tool requirements to permission requirements, results to
//! outcomes. It never decides a permission; the conversation's check point does.
//!
//! Next to the registry it offers the settings tool ([`SettingsTool`], in
//! `tools/settings_tool.rs`), which needs `efr-config` and the daemon's settings and so
//! cannot live in `efr-tools`. Its changes declare a settings change, which the engine
//! always asks about. It also offers `jobs` and `job_stop` (`tools/job_tools.rs`),
//! which read and stop the background jobs of a conversation, and starts the job of a
//! `shell` call with `background: true` there, in every mode, on efrd's job table
//! (`jobs.rs`).
//!
//! It also decides who can answer a command that waits for hidden input, such as a
//! password: a call's sink says yes while the conversation has a live subscription
//! with `answers_input` (see `connections.rs`), so a command that asks for a password
//! while nobody who can type it follows the turn is stopped at once instead of waiting
//! for its timeout. The same subscriptions keep a call outside the sandbox whose line may
//! ask at the terminal running past the model's timeout, and any call whose command
//! waits for input at its timeout, up to `shell.interactive_timeout_minutes`, while one
//! of them follows the conversation. A command that still runs at the end of its call
//! stays in the hidden shell: the next call fails at once while it waits for input
//! (`not_ready_text` names it), [`Toolbox::busy_shell`] tells the turn's preamble, and
//! the shells hear the same count for its waits (`shells.rs`).
//!
//! Before any call runs, it copies the targets of the call's approved exits
//! ([`ExitNeed::copies`](efr_permissions::ExitNeed::copies)) into the home store of
//! `efr-snapshot` (`home.rs`); a copy that fails stops the call, and after the call
//! each changed file comes back as a `FileBackup`. It also applies the cache deletes
//! that the turn allowed (`tools/cache_deletes.rs`), after its own check of each path,
//! with a copy within the same limits first.
//!
//! In `auto` it answers what the engine asks efr to hold before a call
//! ([`FactRequest::covers`](efr_permissions::FactRequest)): a snapshot ask from a
//! snapshot taken now under the plan lock, a home ask from the sizes and the masks
//! (plan PB15). Under the call's own plan lock, after the call's snapshot, it asks again
//! each snapshot ask that was covered, and a call whose answer changed does not start.
//! [`Toolbox::undo`] is in `tools/undo.rs`.
//!
//! The user can move a running foreground `shell` call into a background job with
//! Ctrl+B (`call.background`): each such call registers while it runs, with the
//! requirements that the turn judged, and a call that moved answers with the output so
//! far and the job (`tools/moves.rs`, `jobs/moves.rs`).

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use efr_config::{Settings, SudoCache, WriteProjects};
use efr_conversation::{
    CacheDeleteOutcome, CallContext, FileBackup, OutputSink, SnapshotRecord, ToolCall, ToolImage,
    ToolOutcome, Toolbox, TurnChanges, UndoRequest,
};
use efr_permissions::{CoverAsk, Coverage, Engine, Requirements};
use efr_protocol::{
    BusKind, CallId, CallProof, ConversationId, FileChange, FileChanges, HOME_ROOT, InputWait,
    Launch, NeedView, Needs, ReportedFile, SandboxSummary, Scope, SnapshotPhase, SurfaceChange,
    TurnId, TurnUndoResult, UndoRefused,
};
use efr_provider::{ToolDefinition, ToolGrammar as ProviderGrammar};
use efr_scope::Home;
use efr_shell::{ShellError, ShellSessions};
use efr_stdx::time::{Clock, Stopwatch};
use efr_tools::{
    AccessMode, ApplyPatchTool, CallIds, EditTool, JournalEntry, NotReady, ProbeAsk, ReadFileTool,
    ShellTool, ToolContext, ToolError, ToolOutputSink, ToolRegistry, ToolRequirements, ToolResult,
    ToolSpec, WriteFileTool, WriteJournal, WrittenKind, blocked_note, bus_note, not_ready_text,
};
use serde_json::Value;
use tokio::sync::watch;

use crate::DaemonError;
use crate::connections::Connections;
use crate::full::FullTurns;
use crate::home::state;
use crate::home::{self, HomeLimits};
use crate::jobs::JobTable;
use crate::jobs::forward::reach;
use crate::sandbox::{PrepareInput, SandboxService, facts, lock, quarantine};
use crate::trusted_programs::TrustedPrograms;

mod cache_deletes;
mod home_count;
mod job_tools;
mod moves;
mod settings_tool;
mod shell_children;
mod snapshot;
mod undo;

use home_count::HomeChange;
pub(crate) use settings_tool::SettingsTool;
pub(crate) use snapshot::CallSnapshots;
use snapshot::Reach;

/// What the model reads for a call that must run through the sandbox's launcher while
/// this toolbox has no sandbox; it never runs in the hidden shell instead.
pub(crate) const SANDBOX_NOT_STARTED: &str =
    "[the sandbox could not start: this efrd does not run the sandbox. The command did not run.]";

/// What the model reads for a call whose files efr's snapshot held when the call was
/// judged, and no longer holds under the plan lock: it did not run, and the next
/// decision sees the new facts.
pub(crate) const COVERAGE_CHANGED: &str = "[efr: the files of this command changed after efr \
     checked that its snapshot holds them, so efr undo could not bring them back. The command \
     did not run; run it again.]";

/// How many turns of `auto` efrd keeps in mind for `efr undo --list`; a turn id is a
/// version 7 UUID, so the smallest is the oldest.
const MAX_AUTO_TURNS: usize = 4096;

/// What the model reads for a call whose home files efr could no longer copy.
pub(crate) const HOME_COPY_CHANGED: &str = "[efr: a file outside the project changed after \
     efr checked that it can copy it, so efr undo could not bring it back. The call did not \
     run; run it again.]";

/// The tools that write files in the daemon, outside the hidden shell: they take the
/// plan lock of their projects and the turn's first snapshot before they write.
const FILE_WRITERS: [&str; 3] = [WriteFileTool::NAME, ApplyPatchTool::NAME, EditTool::NAME];

/// The tools that change files, of which a request offers the model one: the one that
/// the model knows ([`efr_provider::EditTool`]).
const EDIT_TOOLS: [&str; 2] = [ApplyPatchTool::NAME, EditTool::NAME];

/// The name of the tool with which a model that knows `edit` changes files.
fn edit_tool_name(edit: efr_provider::EditTool) -> &'static str {
    match edit {
        efr_provider::EditTool::Replace => EditTool::NAME,
        // NOTE: `apply_patch` is the default; a kind that this daemon does not know yet
        // gets it too.
        _ => ApplyPatchTool::NAME,
    }
}

/// True when a request for a model that knows `edit` offers the tool `name`: every tool
/// but the edit tool that the model does not know.
fn offered(name: &str, edit: efr_provider::EditTool) -> bool {
    !EDIT_TOOLS.contains(&name) || name == edit_tool_name(edit)
}

/// The registry: the shell, `read_file`, `write_file`, `apply_patch` and `edit`. A
/// request offers a model `apply_patch` or `edit`, never both. A provider sends
/// `apply_patch` in its freeform form to a model that takes it, and in its function
/// form to every other model.
pub(crate) fn registry(shells: &ShellSessions) -> Result<ToolRegistry, DaemonError> {
    let mut registry = ToolRegistry::new();
    let shell = ShellTool::new(Arc::new(shells.clone()));
    registry.register(Arc::new(shell)).map_err(|source| DaemonError::Tool { source })?;
    registry
        .register(Arc::new(ReadFileTool::new()))
        .map_err(|source| DaemonError::Tool { source })?;
    registry
        .register(Arc::new(WriteFileTool::new()))
        .map_err(|source| DaemonError::Tool { source })?;
    // NOTE: a delete or a move of a patch declares itself destructive, and the engine
    // asks about it in every mode (`efr_permissions::Requirements::destructive`).
    registry.register(Arc::new(ApplyPatchTool)).map_err(|source| DaemonError::Tool { source })?;
    registry.register(Arc::new(EditTool)).map_err(|source| DaemonError::Tool { source })?;
    Ok(registry)
}

/// The registry and the settings tool as a conversation's `Toolbox`.
#[derive(Debug)]
pub(crate) struct DaemonToolbox {
    registry: ToolRegistry,
    /// The settings tool, offered after the registry's tools.
    settings_tool: SettingsTool,
    shells: ShellSessions,
    home: Home,
    clock: Arc<dyn Clock>,
    journal: Arc<dyn WriteJournal>,
    /// The live subscriptions, which say whether a person can answer a waiting command.
    connections: Arc<Connections>,
    /// The daemon's settings; each call reads `shell.sudo_cache` from the latest.
    settings: watch::Receiver<Arc<Settings>>,
    /// The `auto` sandbox and the engine whose locations a call's facts and spec read;
    /// `None` refuses every call through the launcher.
    sandbox: Option<(SandboxService, watch::Receiver<Arc<Engine>>)>,
    /// The snapshots of the calls that can write, and the home store; `None` takes
    /// none.
    snapshots: Option<CallSnapshots>,
    /// The undo trash, `$XDG_DATA_HOME/efr/undo-trash`; `None` keeps no trash, so undo
    /// writes over nothing.
    undo_trash: Option<PathBuf>,
    /// efr's own roots, which undo never writes in the home directory.
    efr_roots: Vec<PathBuf>,
    /// What the facts of each call said efr covers, until the call runs: the home asks
    /// that the copy must cover, and the snapshot asks that are asked again under the
    /// call's plan lock (plan PB15).
    covered: Arc<Mutex<HashMap<CallId, Answers>>>,
    /// What the home copies of each running turn found, for its end.
    home_turns: Arc<Mutex<HashMap<TurnId, HomeTally>>>,
    /// The turns that ran in `auto` or `full` since efrd started, each with whether it
    /// ran in `full`.
    auto_turns: Arc<Mutex<HashMap<TurnId, bool>>>,
    /// The `crontab` and `loginctl` that efrd runs for the state copies of cron and
    /// linger (`trusted_programs.rs`).
    programs: TrustedPrograms,
    /// The background jobs; `None` starts none.
    jobs: Option<JobTable>,
    /// The environment that a test gives every job in place of the hidden shell's.
    job_env: Option<BTreeMap<String, String>>,
    /// How long the start answer of a job waits for what the job does first, on
    /// efrd's clock (r015, plan 3.4): [`START_WAIT`](crate::jobs::refusals::START_WAIT),
    /// or what a test set.
    job_answer_wait: Duration,
    /// The wake turns of every conversation in the last hour, for
    /// `jobs.max_wakes_per_hour_daemon`.
    wakes: Arc<crate::jobs::wakes::DaemonWakes>,
    /// The full work that runs: each turn from its first full call to its end, which a
    /// reload reads for the config hold.
    full: FullTurns,
    /// What the turn judged of each `shell` call, until it runs: the job decision of a
    /// move reads it again (DS19), and the plan reads its variables (r017 A8).
    judged: Arc<Mutex<HashMap<CallId, Answered>>>,
}

/// The requirements of a call, with their facts, as the turn judged them in its turn.
type Answered = (TurnId, Requirements);

/// What the facts of one call said efr covers: its turn and each ask with its answer.
type Answers = (TurnId, Vec<(CoverAsk, Coverage)>);

/// What the home copies of one turn found.
#[derive(Debug, Clone, Default)]
struct HomeTally {
    /// Each home file that a call changed and a copy covers.
    changed: Vec<PathBuf>,
    /// Each one that no copy covers, as the end of the turn names it.
    not_covered: Vec<String>,
    /// One record per copy.
    records: Vec<SnapshotRecord>,
    /// The targets of each copy whose "after" is not written yet, by call: a copy that
    /// still waits at the end of the turn did not finish (its call was interrupted or
    /// its "after" failed), so undo leaves its paths alone (plan PB12).
    pending: Vec<(CallId, Vec<String>)>,
    /// Each home file that a call of the turn changed, with what the copy before the
    /// first such call and the copy after the last one hold, for the turn's `changes`.
    files: Vec<HomeChange>,
    /// The paths of `changed`, the lines of `not_covered` and the place of each file in
    /// `files`: a call that changes thousands of home files adds each one in O(1), and
    /// the lists keep their order.
    seen: TallySeen,
    /// The newest copy of each target name of the copies, as the end of the turn names
    /// it. The undo of a home file follows the newest copy that holds it, so a file
    /// whose newest copy got no "after" needs `--force` ([`HomeTally::unfinished`]).
    newest: HashMap<String, NewestCopy>,
    /// How many copies the turn started.
    copies: u64,
}

/// The newest copy of one target name of a turn ([`HomeTally::newest`]).
#[derive(Debug, Clone, Copy)]
struct NewestCopy {
    /// The place of the copy in the order of the turn's copies.
    order: u64,
    call: CallId,
    /// True when the copy got its "after".
    done: bool,
}

/// What the lists of a [`HomeTally`] hold, for a look-up in O(1).
#[derive(Debug, Clone, Default)]
struct TallySeen {
    changed: HashSet<PathBuf>,
    not_covered: HashSet<String>,
    files: HashMap<PathBuf, usize>,
}

impl HomeTally {
    /// Adds the home files that a call changed: a new file with both its sides, one
    /// that an earlier call changed with its new "after".
    fn add_files(&mut self, changes: Vec<HomeChange>) {
        for change in changes {
            match self.seen.files.get(&change.path) {
                Some(&at) => self.files[at].after = change.after,
                None => {
                    self.seen.files.insert(change.path.clone(), self.files.len());
                    self.files.push(change);
                }
            }
        }
    }

    /// Notes the copy before the call `call` of the targets `names`: it waits for its
    /// "after", and it is the newest copy of each name.
    fn start_copy(&mut self, call: CallId, names: Vec<String>) {
        let order = self.copies;
        self.copies = self.copies.saturating_add(1);
        for name in &names {
            self.newest.insert(name.clone(), NewestCopy { order, call, done: false });
        }
        self.pending.push((call, names));
    }

    /// True when the newest copy that holds the home file `shown` (in the form of the
    /// end of the turn) got no "after", so only a forced undo reverts the file: the copy
    /// of its call did not finish, or a job wrote it. A copy holds the files at and
    /// below its target.
    fn unfinished(&self, shown: &str) -> bool {
        let newest = Path::new(shown)
            .ancestors()
            .filter_map(|target| self.newest.get(target.to_str()?))
            .max_by_key(|copy| copy.order);
        newest.is_some_and(|copy| !copy.done)
    }

    /// Adds the changed files of the copy after the call `call`: a covered file to
    /// `changed`, else its line to `not_covered`. The copy no longer waits.
    fn add_after(&mut self, call: CallId, changed: &[FileBackup], shown: impl Fn(&Path) -> String) {
        let names = self.pending.iter().filter(|(pending, _)| *pending == call);
        for name in names.flat_map(|(_, names)| names) {
            if let Some(copy) = self.newest.get_mut(name).filter(|copy| copy.call == call) {
                copy.done = true;
            }
        }
        self.pending.retain(|(pending, _)| *pending != call);
        for backup in changed {
            match backup.reason {
                None => {
                    if self.seen.changed.insert(backup.path.clone()) {
                        self.changed.push(backup.path.clone());
                    }
                }
                Some(reason) => {
                    self.add_not_covered(format!(
                        "{} ({})",
                        shown(&backup.path),
                        reason_text(reason)
                    ));
                }
            }
        }
    }

    /// Ends each copy of the call `call` that waits, and names its targets as not
    /// covered for `why`.
    fn end_pending(&mut self, call: CallId, why: &str) {
        let names: Vec<String> = self
            .pending
            .iter()
            .filter(|(pending, _)| *pending == call)
            .flat_map(|(_, names)| names.clone())
            .collect();
        self.pending.retain(|(pending, _)| *pending != call);
        for name in names {
            self.add_not_covered(format!("{name} ({why})"));
        }
    }

    /// Adds `line` to `not_covered`, unless it is there: the first one stays.
    fn add_not_covered(&mut self, line: String) {
        if self.seen.not_covered.insert(line.clone()) {
            self.not_covered.push(line);
        }
    }

    /// Adds each of `lines` to `not_covered`, also a line that is there.
    fn extend_not_covered(&mut self, lines: Vec<String>) {
        self.seen.not_covered.extend(lines.iter().cloned());
        self.not_covered.extend(lines);
    }
}

/// One home copy of a call, between the copy before it and the copy after it.
struct Copying {
    copy: efr_snapshot::HomeCopy,
    before: home::Prepared,
    masks: Vec<PathBuf>,
    limits: HomeLimits,
}

impl DaemonToolbox {
    pub(crate) fn new(
        registry: ToolRegistry,
        shells: ShellSessions,
        home: Home,
        clock: Arc<dyn Clock>,
        connections: Arc<Connections>,
        settings: watch::Receiver<Arc<Settings>>,
        settings_tool: SettingsTool,
    ) -> Self {
        DaemonToolbox {
            registry,
            settings_tool,
            shells,
            home,
            clock,
            journal: Arc::new(LogJournal),
            connections,
            settings,
            sandbox: None,
            snapshots: None,
            undo_trash: None,
            efr_roots: Vec::new(),
            covered: Arc::default(),
            home_turns: Arc::default(),
            auto_turns: Arc::default(),
            programs: TrustedPrograms::none(),
            jobs: None,
            job_env: None,
            job_answer_wait: Duration::ZERO,
            wakes: Arc::default(),
            full: FullTurns::default(),
            judged: Arc::default(),
        }
    }

    /// Counts each turn with a full call in `full` until the turn ends.
    pub(crate) fn with_full_turns(mut self, full: FullTurns) -> Self {
        self.full = full;
        self
    }

    /// Counts the wake turns of `starts`, which the store recorded in the last hour,
    /// for the daemon-wide limit of such turns.
    pub(crate) fn with_wake_starts(mut self, starts: Vec<jiff::Timestamp>) -> Self {
        self.wakes = Arc::new(crate::jobs::wakes::DaemonWakes::seeded(starts));
        self
    }

    /// Starts background jobs on `jobs`; a test gives each job `job_env` in place of
    /// the hidden shell's environment.
    pub(crate) fn with_jobs(
        mut self,
        jobs: JobTable,
        job_env: Option<BTreeMap<String, String>>,
    ) -> Self {
        self.jobs = Some(jobs);
        self.job_env = job_env;
        self
    }

    /// Lets the start answer of a job wait up to `wait` for what the job does first.
    pub(crate) fn with_job_answer_wait(mut self, wait: Duration) -> Self {
        self.job_answer_wait = wait;
        self
    }

    /// Takes snapshots before and after the calls that can write, with `snapshots`.
    pub(crate) fn with_snapshots(mut self, snapshots: CallSnapshots) -> Self {
        self.snapshots = Some(snapshots);
        self
    }

    /// Keeps the undo trash in `dir`, `$XDG_DATA_HOME/efr/undo-trash`.
    pub(crate) fn with_undo_trash(mut self, dir: PathBuf) -> Self {
        self.undo_trash = Some(dir);
        self
    }

    /// Runs `programs` for the state copies of cron and linger.
    pub(crate) fn with_programs(mut self, programs: TrustedPrograms) -> Self {
        self.programs = programs;
        self
    }

    /// Never lets undo write in efr's own roots `roots` (`$C`, `$D`, `$S`, `$R`).
    pub(crate) fn with_efr_roots(mut self, roots: Vec<PathBuf>) -> Self {
        self.efr_roots = roots;
        self
    }

    /// The snapshots before a `shell` call of `call`; `named` adds the projects that a
    /// line of `auto` names.
    async fn snapshot_before(
        &self,
        call: &CallContext,
        named: &[PathBuf],
    ) -> Option<(efr_snapshot::CallSnapshot, efr_snapshot::Limits)> {
        self.snapshots.as_ref()?.before_call(call, named).await
    }

    /// What a `shell` call changed since [`snapshot_before`](Self::snapshot_before), and
    /// what its snapshots prove; `reach` is what the call could write. Neither with no
    /// store.
    async fn snapshot_after(
        &self,
        before: Option<(efr_snapshot::CallSnapshot, efr_snapshot::Limits)>,
        reach: &Reach,
    ) -> (Option<FileChanges>, Option<CallProof>) {
        match &self.snapshots {
            Some(snapshots) => snapshots.after_call(before, reach).await,
            None => (None, None),
        }
    }

    /// Before a `write_file`, `apply_patch` or `edit` call: the turn's first snapshot of
    /// each root that holds one of its targets.
    async fn snapshot_before_write(&self, call: &ToolCall) {
        let Some(snapshots) = &self.snapshots else { return };
        let context = self.context(&call.context);
        let Ok(declared) = self.registry.requirements(&call.name, &context, &call.input) else {
            return;
        };
        let projects = match &self.sandbox {
            Some((sandbox, _)) => sandbox.projects().await,
            None => Vec::new(),
        };
        for access in &declared.paths {
            snapshots.before_write(&call.context, &access.path, &projects).await;
        }
    }

    /// Runs the calls through the launcher with `sandbox`, and reads the latest engine
    /// from `engine` for their facts and specs.
    pub(crate) fn with_sandbox(
        mut self,
        sandbox: SandboxService,
        engine: watch::Receiver<Arc<Engine>>,
    ) -> Self {
        self.sandbox = Some((sandbox, engine));
        self
    }

    fn context(&self, call: &CallContext) -> ToolContext {
        let ids = CallIds {
            conversation_id: call.conversation_id,
            turn_id: call.turn_id,
            call_id: call.call_id,
        };
        ToolContext::new(
            ids,
            &call.cwd,
            &call.scratch,
            self.home.clone(),
            Arc::clone(&self.clock),
            Arc::clone(&self.journal),
        )
        .with_scope(call.scope.clone())
        .with_origin(call.origin)
        .with_shell_cwd(call.shell_cwd.clone())
        // NOTE: a full call, and an `auto` call that runs outside the sandbox, clear sudo's
        // cache before and after the line whatever `shell.sudo_cache` says (DF11): the
        // password that the user typed for one line approves that line only, and a cache
        // from an earlier call or from the user's own terminal must not let a `sudo` in
        // a script run with no password.
        .with_forget_credentials(self.forgets_credentials() || forgets_around(call))
        .with_forget_before(forgets_around(call))
        .with_interactive_limit(self.interactive_limit(call))
        .with_input_limit(Some(self.input_limit()))
        .with_approved_by(call.approved_by)
        .with_read_images(self.settings.borrow().attachments.enabled)
    }

    /// How long any command may run past the model's timeout while it waits for input
    /// and someone who can answer follows it, and how long a command left running in the
    /// hidden shell may wait for input: `shell.interactive_timeout_minutes` of the latest
    /// settings, so a change reaches the next call.
    fn input_limit(&self) -> Duration {
        let minutes = self.settings.borrow().shell.interactive_timeout_minutes;
        Duration::from_secs(minutes.saturating_mul(60))
    }

    /// How long a call outside the sandbox whose line may ask at the terminal may run
    /// while someone who can answer follows it, from the latest settings, so a change
    /// reaches the next call; `None` for any other call, which keeps the model's
    /// timeout.
    fn interactive_limit(&self, call: &CallContext) -> Option<Duration> {
        let minutes = self.settings.borrow().shell.interactive_timeout_minutes;
        call.may_wait.then(|| Duration::from_secs(minutes.saturating_mul(60)))
    }

    /// What holds the conversation's hidden shell when a call found it not free: the
    /// command that an earlier call left running there, from the shell's live state, so
    /// the model reads its line and whether it waits.
    fn not_ready(&self, conversation: ConversationId, error: &ShellError) -> NotReady {
        if matches!(error, ShellError::NotReady { fresh: true, .. }) {
            return NotReady::Fresh;
        }
        let left = self.shells.busy(conversation);
        if let ShellError::HeldBy { command, waiting, .. } = error {
            // NOTE: a wait for a secret of a contained command never stays (DS50), so
            // only a command outside the sandbox may wait for a password here.
            let (contained, looks_secret) =
                left.as_ref().map_or((false, false), |left| (left.contained, left.looks_secret));
            let secret = !contained && (*waiting == InputWait::Hidden || looks_secret);
            // NOTE: in `auto` the model has no nested shell to type into.
            return NotReady::Waiting {
                command: command.clone(),
                input: *waiting,
                secret,
                nested: false,
            };
        }
        match left {
            Some(left) => {
                let ran = Duration::try_from(self.clock.now().duration_since(left.since))
                    .unwrap_or_default();
                NotReady::Running { command: left.command, ran }
            }
            None => NotReady::Held,
        }
    }

    /// True when the latest settings make the hidden shell forget sudo's credentials
    /// after each call, read at each call so a change reaches the next one.
    fn forgets_credentials(&self) -> bool {
        self.settings.borrow().shell.sudo_cache == SudoCache::PerCall
    }
}

/// True when the record of a shell call with `needs` names the programs of its line: a
/// line that runs outside the sandbox or that may get a login (a mask, a variable, the
/// keyring or an agent's socket) must hold one command, and the reviewer reads where
/// its program leads (efr's r014 plan, 3.5).
fn names_programs(needs: &Needs) -> bool {
    needs.outside
        || needs.keyring
        || !needs.unmask.is_empty()
        || !needs.env.is_empty()
        || !needs.sockets.is_empty()
}

/// What the shell call of `declared` names for its plan (efr's r014 plan, 2.2): the
/// directory where it starts and the paths of its `needs.write`, whose registered
/// projects it may write with `sandbox.write_projects = "named"`, and true when it
/// declares the mount view (`needs.view` with `mounts`). efr reads no path of the line
/// for them. A `$NAME` of a path takes its value from `variables`, the values that the
/// turn judged ([`DaemonToolbox::judged_variables`]): the plan opens what the reviewer
/// saw, and reads no `env` file again.
pub(crate) fn declared_names(
    engine: &Engine,
    declared: &ToolRequirements,
    variables: &[(String, PathBuf)],
) -> (Vec<PathBuf>, bool) {
    let command_dir = declared.command_dir.as_deref();
    let mut named: Vec<PathBuf> = command_dir.map(Path::to_path_buf).into_iter().collect();
    let Some(needs) = declared.needs.as_ref() else { return (named, false) };
    named.extend(efr_permissions::exits::declared_write_paths(
        needs,
        command_dir,
        engine.locations(),
        variables,
    ));
    (named, needs.view.contains(&NeedView::Mounts))
}

/// What the model reads for a `needs.bus session` on a machine with no session bus,
/// before the review ([`unmet_need`]). The note of a call that ran with no bus filter
/// is another text (`sandbox::bus::NO_SESSION_BUS`).
const UNMET_SESSION_BUS: &str = "needs.bus session: this machine has no session bus";

/// Why this machine cannot give a contained call of `conversation` what its `needs`
/// name, as the model reads it: a desktop with no socket that a call may use, or a
/// session bus that the machine lacks. The launch checks the same again (efr's r017
/// plan, A6).
fn unmet_need(
    sandbox: &SandboxService,
    conversation: ConversationId,
    needs: &Needs,
) -> Option<String> {
    for &kind in &needs.desktop {
        if let Err(error) = sandbox.desktop_socket(conversation, kind) {
            return Some(format!("needs.desktop {}: {error}", kind.as_str()));
        }
    }
    (needs.bus == Some(BusKind::Session) && !sandbox.has_session_bus())
        .then(|| UNMET_SESSION_BUS.to_owned())
}

/// True when `call` makes the hidden shell forget sudo's cached credentials before and
/// after its line: a full call, and an `auto` call that runs outside the sandbox.
fn forgets_around(call: &CallContext) -> bool {
    call.is_full() || (call.sandboxed() && matches!(call.launch, Launch::Unsandboxed))
}

impl DaemonToolbox {
    /// The facts that the engine reads in `auto`: about the files and programs of a
    /// shell call, and about the targets of a `write_file`, `apply_patch` or `edit`
    /// call; `None` for another tool or without a sandbox. `Err` is what the model reads
    /// when the call does not run: a line of an `auto` turn that names a loopback port
    /// of a job of the conversation that efrd does not forward, or whose `needs` name a
    /// desktop or a session bus that this machine lacks.
    async fn facts(
        &self,
        call: &ToolCall,
        declared: &ToolRequirements,
    ) -> Result<Option<efr_permissions::CallFacts>, String> {
        let Some((sandbox, engine)) = self.sandbox.as_ref() else { return Ok(None) };
        let writes: Vec<PathBuf> = declared
            .paths
            .iter()
            .filter(|access| !matches!(access.mode, AccessMode::Read | AccessMode::ReadTree))
            .map(|access| access.path.clone())
            .collect();
        let Some(command) = declared.command.as_deref() else {
            if !FILE_WRITERS.contains(&call.name.as_str()) {
                return Ok(None);
            }
            // NOTE: a file tool has no line, only the paths it writes. Their kinds and
            // those of their parents tell a file and a new file from a directory, so a
            // floor file edit can go to the classifier and a directory never does.
            let engine = Arc::clone(&engine.borrow());
            let requirements = permission_requirements(declared.clone());
            let request =
                efr_permissions::exits::tool_fact_requests(&requirements, engine.locations());
            let input = facts::FactInput {
                request: &request,
                writes: &writes,
                command_dir: None,
                shell_path: "",
                turn_start: self.clock.now(),
            };
            let mut facts = facts::collect(&input).await;
            // NOTE: the real file behind a dotfile link is a second write; the link
            // tells the engine to give it the names of the link (`~/.zshrc`).
            facts.links =
                declared.links.iter().filter(|(_, real)| writes.contains(real)).cloned().collect();
            // NOTE: a file tool writes in every registered project, as its check under
            // the lock does.
            let projects = sandbox.projects().await;
            facts.covered = self.cover_facts(&call.context, &request.covers, projects).await;
            return Ok(Some(facts));
        };
        let needs = declared.needs.as_ref();
        // NOTE: a contained call whose desktop or session bus this machine lacks cannot
        // start, so it fails here, before a review spends a request on it (r017 A6).
        if call.context.sandboxed()
            && let Some(reason) =
                needs.and_then(|needs| unmet_need(sandbox, call.context.conversation_id, needs))
        {
            return Err(efr_conversation::unmet_needs(&reason));
        }
        let engine = Arc::clone(&engine.borrow());
        let command_dir = declared.command_dir.as_deref();
        let locations = engine.locations();
        // NOTE: efr reads no line for a need (efr's r014 plan, section 1): the facts
        // come from the declared `needs`, and in full mode from the paths that the tool
        // declares as writes, whose records and home copies full mode keeps (4.3).
        let mut request =
            efr_permissions::FactRequest::default().with_needs(needs, command_dir, locations);
        let writes = if call.context.is_full() {
            request = request.with_writes(&writes, locations);
            writes
        } else {
            Vec::new()
        };
        // NOTE: the record names the programs of a line that runs outside the sandbox or
        // gets a login, which holds one command (3.5).
        if needs.is_some_and(names_programs) {
            request = request.with_programs(command, Some(&call.context.scratch));
        }
        // NOTE: a host of a remote of the turn's project is a fact for the request rule
        // (DP22), read once for a call that names hosts.
        if needs.is_some_and(|needs| !needs.hosts.is_empty())
            && let Scope::Project(id) = &call.context.scope
            && let Some(root) = locations.project_root(id)
        {
            request.remotes.push(root.to_path_buf());
        }
        let turn_began = sandbox.turns().started(call.context.turn_id, self.clock.now());
        let turn_start = match (&self.jobs, request.programs.is_empty()) {
            (Some(jobs), false) => {
                let (conversation, turn) = (call.context.conversation_id, call.context.turn_id);
                jobs.changed_from(conversation, turn, turn_began).await
            }
            _ => turn_began,
        };
        let shell_path = sandbox.shell_path(call.context.conversation_id);
        let input = facts::FactInput {
            request: &request,
            writes: &writes,
            command_dir,
            shell_path: &shell_path,
            turn_start,
        };
        let mut facts = facts::collect(&input).await;
        // NOTE: the remotes and the proxy's refusals are facts for the reviewer (DP22,
        // DP23); a refusal is never a name.
        let conversation = call.context.conversation_id;
        facts.remotes = sandbox.remote_facts(conversation, &request.remotes).await;
        facts.refused_hosts = sandbox.proxy().refused_hosts(conversation, turn_began);
        facts.variables = sandbox.shell_variables(conversation, &request.variables).await;
        // NOTE: a contained call reaches the forwarded ports of its conversation's jobs
        // on loopback (DS43); a line that checks a job that just started waits a moment
        // for its forward (DS44).
        let forward_ports = self.settings.borrow().jobs.forward_ports;
        if let Some(jobs) = &self.jobs
            && forward_ports
        {
            let named = reach::named_ports(command, declared.needs.as_ref());
            let line = reach::fact(jobs.forwards(), &self.clock, conversation, &named).await;
            facts.reach_ports = line.ports;
            // NOTE: a contained call does not reach a job's port that efrd does not
            // forward, and the whole network would reach another program of the machine
            // there, so nobody is asked for it. Only `auto` refuses: a call of full mode
            // runs as the user already.
            if let Some(refusal) = line.refusal
                && call.context.sandboxed()
            {
                return Err(refusal);
            }
        }
        let projects = cover_projects(
            sandbox.projects().await,
            self.settings.borrow().sandbox.write_projects,
            self.home.path(),
        );
        facts.covered = self.cover_facts(&call.context, &request.covers, projects).await;
        Ok(Some(facts))
    }

    /// The answer to each ask of `asks` for the call `call`, which the call keeps until
    /// it runs. A snapshot ask is answered from a snapshot of its root taken now, under
    /// the root's plan lock, so no call writes in between (the turn's `pre` when the
    /// turn has none yet); a home ask outside the roots from its sizes and the masks;
    /// a home ask inside a root gets no answer, since the snapshot covers it, and none
    /// below `$SCRATCH`, which needs no cover. `projects`
    /// are the registered projects besides the turn's own that the call may write: the
    /// same that its check under the lock reads.
    async fn cover_facts(
        &self,
        call: &CallContext,
        asks: &[CoverAsk],
        projects: Vec<PathBuf>,
    ) -> Vec<(CoverAsk, Coverage)> {
        if asks.is_empty() {
            return Vec::new();
        }
        let mut answers: Vec<(CoverAsk, Coverage)> = Vec::new();
        match &self.snapshots {
            Some(snapshots) => {
                let roots = snapshots.cover_roots(call, asks, &projects);
                let guard = match (&self.sandbox, roots.is_empty()) {
                    (Some((sandbox, _)), false) => Some(sandbox.locks().lock(&roots).await),
                    _ => None,
                };
                answers.extend(snapshots.covers(call, asks, &projects).await);
                drop(guard);
            }
            None => answers.extend(
                asks.iter()
                    .filter(|ask| !home_side(ask))
                    .map(|ask| (ask.clone(), Coverage::NoSnapshot)),
            ),
        }
        let mut inside: Vec<PathBuf> = projects;
        inside.push(call.scratch.clone());
        let home_asks: Vec<CoverAsk> = asks
            .iter()
            .filter(|ask| match ask {
                CoverAsk::Home(path) | CoverAsk::HomeDir(path) => {
                    !inside.iter().any(|root| path.starts_with(root))
                }
                _ => false,
            })
            .cloned()
            .collect();
        if !home_asks.is_empty() {
            let asked: Vec<PathBuf> = home_asks
                .iter()
                .filter_map(|ask| match ask {
                    CoverAsk::Home(path) | CoverAsk::HomeDir(path) => Some(path.clone()),
                    _ => None,
                })
                .collect();
            let masks = self.copy_masks(&asked).await;
            let settings = Arc::clone(&self.settings.borrow());
            let kept = self.snapshots.is_some() && settings.snapshot.enabled;
            let limits = HomeLimits::of(&settings);
            let answered = tokio::task::spawn_blocking(move || {
                home_asks
                    .into_iter()
                    .map(|ask| {
                        let coverage = if kept {
                            home::coverage(&ask, &masks, limits)
                        } else {
                            Coverage::NoSnapshot
                        };
                        (ask, coverage)
                    })
                    .collect::<Vec<_>>()
            })
            .await
            .unwrap_or_default();
            answers.extend(answered);
        }
        let mut covered = self.covered.lock().unwrap_or_else(PoisonError::into_inner);
        covered.insert(call.call_id, (call.turn_id, answers.clone()));
        answers
    }

    /// The snapshot asks of the call `call` that its facts said are covered, taken
    /// from the record of [`cover_facts`](Self::cover_facts).
    fn covered_root_asks(&self, call: &CallContext) -> Vec<CoverAsk> {
        let mut covered = self.covered.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((_, answers)) = covered.get_mut(&call.call_id) else { return Vec::new() };
        let (roots, rest): (Vec<_>, Vec<_>) =
            std::mem::take(answers).into_iter().partition(|(ask, _)| !home_side(ask));
        *answers = rest;
        roots
            .into_iter()
            .filter(|(_, coverage)| coverage.is_covered())
            .map(|(ask, _)| ask)
            .collect()
    }

    /// The paths of the snapshot asks of the call `call` that its facts said are
    /// covered, without taking them from the record of
    /// [`cover_facts`](Self::cover_facts).
    fn covered_root_paths(&self, call: &CallContext) -> Vec<PathBuf> {
        let covered = self.covered.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((_, answers)) = covered.get(&call.call_id) else { return Vec::new() };
        answers
            .iter()
            .filter(|(_, coverage)| coverage.is_covered())
            .filter_map(|(ask, _)| match ask {
                CoverAsk::Path(path)
                | CoverAsk::Tracked(path)
                | CoverAsk::Untracked(path)
                | CoverAsk::Refs(path)
                | CoverAsk::Stash(path) => Some(path.clone()),
                _ => None,
            })
            .collect()
    }

    /// Asks again, under the call's plan lock and after its snapshot, each snapshot ask
    /// that the call's facts said is covered (plan PB15). `Some` is what the model reads
    /// when one is no longer covered: the call does not start.
    async fn check_covered(&self, call: &CallContext, projects: &[PathBuf]) -> Option<String> {
        let asks = self.covered_root_asks(call);
        recheck_covered(self.snapshots.as_ref(), call, &asks, projects).await
    }

    /// Takes the plan lock of the projects that a `write_file`, `apply_patch` or `edit`
    /// call writes, for the write; `None` for another tool or without a sandbox.
    async fn lock_write(&self, call: &ToolCall) -> Option<lock::PlanGuard> {
        let (sandbox, _) = self.sandbox.as_ref()?;
        if !FILE_WRITERS.contains(&call.name.as_str()) {
            return None;
        }
        let context = self.context(&call.context);
        let declared = self.registry.requirements(&call.name, &context, &call.input).ok()?;
        let projects = sandbox.projects().await;
        let roots: Vec<PathBuf> = projects
            .into_iter()
            .filter(|root| declared.paths.iter().any(|access| access.path.starts_with(root)))
            .collect();
        Some(sandbox.locks().lock(&roots).await)
    }

    /// The registered projects besides the turn's own that hold a target which the facts
    /// of the full call `call` said a snapshot covers, with their plan lock; none
    /// without a sandbox service or such a target.
    async fn lock_full_projects(
        &self,
        call: &CallContext,
    ) -> (Vec<PathBuf>, Option<lock::PlanGuard>) {
        let Some((sandbox, _)) = &self.sandbox else { return (Vec::new(), None) };
        let named = self.covered_root_paths(call);
        if named.is_empty() {
            return (Vec::new(), None);
        }
        let projects: Vec<PathBuf> = sandbox
            .projects()
            .await
            .into_iter()
            .filter(|root| named.iter().any(|path| path.starts_with(root)))
            .collect();
        let guard = sandbox.locks().lock(&projects).await;
        (projects, Some(guard))
    }

    /// Runs a shell call through the sandbox's launcher: prepares its call dir under the
    /// plan lock, which it releases once the launcher has opened every bind source,
    /// runs the wrapper line, and checks the sandbox again when it could not start.
    async fn invoke_sandboxed(&self, call: ToolCall, out: &mut dyn OutputSink) -> ToolOutcome {
        let Some((sandbox, engine)) = &self.sandbox else {
            return ToolOutcome::error(SANDBOX_NOT_STARTED);
        };
        if call.name != ShellTool::NAME {
            return ToolOutcome::error(SANDBOX_NOT_STARTED);
        }
        let settings = Arc::clone(&self.settings.borrow());
        let engine = Arc::clone(&engine.borrow());
        let context = self.context(&call.context);
        let mut named_paths: Vec<PathBuf> = Vec::new();
        let mut timeout = None;
        let mut mount_view = false;
        let mut probe = ProbeAsk::default();
        if let Ok(declared) = self.registry.requirements(&call.name, &context, &call.input) {
            let variables = self.judged_variables(call.context.call_id);
            (named_paths, mount_view) = declared_names(&engine, &declared, &variables);
            timeout = declared.timeout;
            probe = declared.probe;
        }
        // NOTE: the plan lock blocks every write and every plan in the call's projects,
        // also those of other conversations. A call that queues behind a command still
        // running in this shell (a dev server left at its timeout) waits here, before it
        // takes the lock, so it blocks nobody while it waits.
        let watch = Stopwatch::start();
        let free = match timeout {
            Some(timeout) => self.shells.until_free(call.context.conversation_id, timeout).await,
            None => Ok(()),
        };
        tracing::debug!(phase = "shell_free_wait", elapsed_ms = %watch, "phase=shell_free_wait elapsed_ms={}", watch);
        if let Some(timeout) = timeout
            && let Err(error) = free
        {
            let held = self.not_ready(call.context.conversation_id, &error);
            return ToolOutcome::error(not_ready_text(held, timeout));
        }
        let reach = self.jobs.as_ref().map(JobTable::forwards);
        let input = PrepareInput {
            settings: &settings,
            engine: &engine,
            named_paths,
            mount_view,
            reach,
            probe,
        };
        let watch = Stopwatch::start();
        let prepared = sandbox.prepare(&call.context, &input).await;
        tracing::debug!(phase = "sandbox_prepare", elapsed_ms = %watch, "phase=sandbox_prepare elapsed_ms={}", watch);
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(error) => {
                tracing::warn!(error = %error, call_id = %call.context.call_id, "a sandboxed call could not be prepared");
                if matches!(error, DaemonError::SandboxUnavailable { .. }) {
                    sandbox.reprobe(Arc::clone(&settings));
                }
                let reason = efr_stdx::with_causes(&error);
                let summary = SandboxSummary {
                    setup_error: Some(reason.clone()),
                    ..SandboxSummary::default()
                };
                return ToolOutcome::error(format!(
                    "[the sandbox could not start: {reason}. The command did not run.]"
                ))
                .with_sandbox(Some(summary));
            }
        };
        // NOTE: before the launcher records the surface, so its guard never takes an
        // entry that a running job planted in these roots as its baseline.
        if prepared.contained
            && let Some(jobs) = &self.jobs
        {
            let watch = Stopwatch::start();
            jobs.check_guards(Some(&prepared.guard_roots)).await;
            tracing::debug!(phase = "job_guards", elapsed_ms = %watch, "phase=job_guards elapsed_ms={}", watch);
        }
        // NOTE: a call outside the sandbox runs with the user's rights, and any git
        // command in it can follow a `.git` file, a `commondir` or an `include.path` that
        // points anywhere, so every running contained job's guard runs first, not only
        // the ones of the line's dir (v0.0.4, DV23). efr reads no upload from the line
        // (efr's r014 plan), so this holds for every call outside. The recheck of a line
        // with a git code check below runs it itself.
        if !prepared.contained
            && call.context.mode == efr_protocol::Mode::Auto
            && let Some(jobs) = &self.jobs
        {
            jobs.check_guards(None).await;
        }
        let turn_id = call.context.turn_id;
        let call_reach = snapshot::reach(
            prepared.contained,
            &prepared.write_roots,
            call.context.launch.grants(),
        );
        // NOTE: under the plan lock, so no other call of these projects writes while
        // the snapshot reads them.
        let snapshot = self.snapshot_before(&call.context, &prepared.projects).await;
        if let Some(stop) = self.check_covered(&call.context, &prepared.projects).await {
            if let Some((taken, _)) = snapshot {
                taken.discard();
            }
            prepared.not_started().await;
            return ToolOutcome::error(stop);
        }
        let watch = Stopwatch::start();
        sandbox
            .turns()
            .before_call(
                turn_id,
                self.clock.now(),
                &prepared.projects,
                &settings.sandbox.surface_files,
                sandbox.git(),
                &self.home,
            )
            .await;
        tracing::debug!(phase = "surface_before", elapsed_ms = %watch, "phase=surface_before elapsed_ms={}", watch);
        let context = context.with_sandbox(Some(prepared.run.clone()));
        let started = prepared.started.clone();
        let notes = prepared.notes.clone();
        let proxy = prepared.proxy;
        let bus = prepared.bus;
        let reach = prepared.reach;
        // NOTE: a call that holds the cache layer lock cannot move in v0.0.4 (DS19.7).
        let holds_cache =
            prepared.contained && moves::holds_cache_lock(&settings, self.home.path()).await;
        let kind = moves::RunKind {
            contained: prepared.contained,
            call_dir: Some(prepared.run.dir.clone()),
            holds_cache,
        };
        let registration = self.register_move(&call.context, &call.input, kind);
        let mut sink = CallSink {
            out,
            connections: &self.connections,
            conversation_id: call.context.conversation_id,
        };
        let invoke = self.registry.invoke(&call.name, context, call.input, &mut sink);
        let watch = Stopwatch::start();
        let result = lock::run_holding(prepared.guard, &started, &*self.clock, invoke).await;
        tracing::debug!(phase = "sandboxed_run", elapsed_ms = %watch, "phase=sandboxed_run elapsed_ms={}", watch);
        // NOTE: a call whose command runs on past its timeout keeps its registration
        // for a move of that command (OQS16), with the roots of its job.
        let left = matches!(&result, Ok(result) if result.left_running).then(|| {
            crate::jobs::moves::LeftParts {
                guard_roots: prepared.guard_roots.clone(),
                write_roots: prepared.write_roots.clone(),
            }
        });
        if let Some(adopted) = self.moved_run(registration, left).await {
            let parts = moves::MoveParts {
                proxy,
                bus,
                reach,
                guard_roots: prepared.guard_roots.clone(),
                write_roots: prepared.write_roots.clone(),
            };
            let mut outcome = self.finish_move(adopted, parts).await;
            let snapshot = snapshot.map(|(taken, limits)| (taken.runs_on(true), limits));
            (outcome.changes, outcome.proof) = self.snapshot_after(snapshot, &call_reach).await;
            // NOTE: what the command writes from now on joins the call's turn at the
            // job's end (DS28).
            self.keep_for_job(&call.context, &prepared.projects, outcome.job.as_ref()).await;
            if !notes.is_empty() {
                outcome.output = format!("{}\n{}", outcome.output, notes.join("\n"));
            }
            return outcome;
        }
        // NOTE: a launcher that wrote no result still runs (a call that answered at its
        // timeout) or was lost, so its command can write after the snapshot below; the
        // turn's record of its roots is then not complete (plan PB39).
        let ended = matches!(&result, Ok(result) if launcher_ended(result));
        let unmake = matches!(&result, Ok(result) if unmakes(result));
        let mut outcome = match result {
            Ok(mut result) => {
                if result.sandbox_failed {
                    tracing::info!(call_id = %call.context.call_id, "a sandboxed call could not start; checking the sandbox again");
                    sandbox.reprobe(Arc::clone(&settings));
                }
                if let Some(summary) = &mut result.sandbox {
                    let changes = &mut summary.surface_changes;
                    quarantine::mark_floors(&prepared.run.dir, changes).await;
                    sandbox.turns().changes(turn_id, changes);
                }
                // NOTE: a process that the launcher could not end (one that sudo left
                // running as root), or a call whose launcher was lost after the start,
                // may still hold the shell's terminal, and the next line typed there
                // could be a password. The shell goes: zsh hangs up its jobs, stopped
                // ones too, and the next call starts a new shell on a new terminal.
                if result.shell_tainted {
                    let conversation = call.context.conversation_id;
                    tracing::warn!(%conversation, "a sandboxed call may have left a process on the hidden shell's terminal; closing the shell");
                    if let Err(error) = self.shells.close(conversation).await {
                        tracing::warn!(%conversation, error = %error, "could not close the hidden shell");
                    }
                }
                // NOTE: a call that ended has nothing left in its dir that anyone reads;
                // one that runs on past its timeout still needs it.
                if ended {
                    let watch = Stopwatch::start();
                    crate::sandbox::remove_call_dir(prepared.run.dir.clone()).await;
                    tracing::debug!(phase = "call_dir_remove", elapsed_ms = %watch, "phase=call_dir_remove elapsed_ms={}", watch);
                }
                outcome(result)
            }
            Err(error) => ToolOutcome::error(for_model(&error)),
        };
        if let Some(proxy) = proxy {
            // NOTE: a call that runs on past its timeout keeps its network until its
            // launcher wrote the result (DP14).
            if ended {
                let limit = proxy.max_upload_bytes();
                let report = proxy.close(crate::sandbox::proxy::CLOSE_GRACE).await;
                // NOTE: the refusals reach the record, the client's `network:` line and
                // the model (DP12).
                if let Some(note) = blocked_note(&report.blocked, report.blocked_more, limit) {
                    outcome.output = format!("{}\n{note}", outcome.output);
                }
                if let Some(summary) = &mut outcome.sandbox {
                    summary.proxied = true;
                    summary.blocked = report.blocked;
                    summary.blocked_more = report.blocked_more;
                }
            } else {
                sandbox.proxy().keep_timed_out(proxy, prepared.run.dir.clone());
            }
        }
        if let Some(bus) = bus {
            // NOTE: as the proxy socket: a call that runs on past its timeout keeps its
            // filtered bus until its launcher wrote the result (DE1).
            if ended {
                let report = bus.finish().await;
                // NOTE: the refusals reach the record, the client's `bus:` line and the
                // model (DE11), and a filter that died reaches the model (DE8).
                if let Some(note) = bus_note(&report.refused, report.more, report.stopped) {
                    outcome.output = format!("{}\n{note}", outcome.output);
                }
                if let Some(summary) = &mut outcome.sandbox {
                    summary.bus_refused = report.refused;
                    summary.bus_refused_more = report.more;
                }
            } else {
                sandbox.bus().keep_timed_out(bus, prepared.run.dir.clone());
            }
        }
        // NOTE: as the proxy socket: a call that runs on past its timeout keeps its reach
        // until its launcher wrote the result (DS42); one that ended drops it here.
        if let Some(reach) = reach
            && !ended
        {
            sandbox.keep_reach(reach, prepared.run.dir.clone());
        }
        if unmake {
            let home = self.home.path();
            // NOTE: a directory that efrd made stays after the call. efrd made it before
            // the command ran, so a plain `mkdir` of it fails; the next call can use it.
            let (dirs, files): (Vec<_>, Vec<_>) =
                prepared.made.into_iter().partition(|made| made.dir);
            let removed = crate::sandbox::remove_made(files).await;
            let notes = removed.iter().map(|file| unmade_note(file, home));
            let kept = dirs.iter().map(|dir| made_dir_note(&dir.path, home));
            for note in notes.chain(kept) {
                outcome.output = format!("{}\n{note}", outcome.output);
            }
        }
        let snapshot = snapshot.map(|(taken, limits)| (taken.runs_on(!ended), limits));
        (outcome.changes, outcome.proof) = self.snapshot_after(snapshot, &call_reach).await;
        if !notes.is_empty() {
            outcome.output = format!("{}\n{}", outcome.output, notes.join("\n"));
        }
        outcome
    }
}

impl DaemonToolbox {
    /// Runs a call of any tool, with no proof besides the one of a `shell` call's own
    /// snapshots.
    async fn invoke_tool(&self, call: ToolCall, out: &mut dyn OutputSink) -> ToolOutcome {
        // NOTE: from the first full call on, a command of the turn can write the config
        // file, and so can the settings tool, which asks no question in full mode
        // (efr's r017 plan, 3.4 item 6): a reload holds a change that loosens
        // permissions (DF17).
        if call.context.is_full() {
            self.full.begin_turn(call.context.turn_id);
        }
        if call.name == settings_tool::NAME {
            return self.settings_tool.invoke(call).await;
        }
        if job_tools::is_job_tool(&call.name) {
            return job_tools::invoke(self.jobs.as_ref(), &call).await;
        }
        // NOTE: the one place that copies home files before an approved write (plan
        // PD9, PB13), so `write_file`, `edit`, `apply_patch` and a line in the exit
        // child share it. A copy that fails stops the call.
        let context = call.context.clone();
        if context.predicts() {
            self.mark_auto(context.turn_id, context.is_full());
        }
        let copying = match self.copy_before(&context).await {
            Ok(copying) => copying,
            Err(reason) => {
                self.forget_call(context.call_id);
                return ToolOutcome::error(reason);
            }
        };
        let job = call.name == ShellTool::NAME && is_background(&call.input);
        let outcome = if job { self.start_job(call).await } else { self.run_call(call, out).await };
        self.forget_call(context.call_id);
        let Some(copying) = copying else { return outcome };
        if job {
            // NOTE: a job writes after its call answered, so its home copies get no
            // "after": undo restores their "before" only with --force (plan PC27).
            self.leave_copy(&context, copying);
            return outcome;
        }
        self.finish_copy(&context, copying, outcome).await
    }

    /// `outcome` after the copy after its call: with the backups of the changed home
    /// files, and with each one in its `changes`. The turn keeps what the copies hold of
    /// each file for its own `changes`.
    async fn finish_copy(
        &self,
        call: &CallContext,
        copying: Copying,
        outcome: ToolOutcome,
    ) -> ToolOutcome {
        let (backups, sides) = self.copy_after(call, copying).await;
        // NOTE: a file that the call's own diff lists, such as the target of
        // `write_file`, is not counted again (`with_home_files`).
        let listed: HashSet<&str> = outcome
            .changes
            .iter()
            .flat_map(|changes| changes.files.iter().map(|file| file.path.as_str()))
            .collect();
        let files = self.count_home(&sides, &listed).await;
        self.tally(call.turn_id, |tally| tally.add_files(sides));
        with_home_files(outcome, files).with_backups(backups)
    }

    /// Runs a call of the registry: through the sandbox's launcher, or here.
    async fn run_call(&self, call: ToolCall, out: &mut dyn OutputSink) -> ToolOutcome {
        // NOTE: a call that must run through the sandbox's launcher never falls back to
        // the hidden shell.
        if call.context.launch.uses_launcher() {
            return self.invoke_sandboxed(call, out).await;
        }
        // NOTE: a file write takes the plan lock of its project for its own work, so it
        // never races the plan of a call that is about to start there.
        let _writing = self.lock_write(&call).await;
        let shell = call.name == ShellTool::NAME;
        // NOTE: a full call runs here with no plan, so it names the projects that hold a
        // target which its facts said a snapshot covers, as the plan of `auto` does: it
        // takes their plan lock and their snapshot, and asks again under the lock.
        let (full_projects, _locked) = if shell && call.context.is_full() {
            self.lock_full_projects(&call.context).await
        } else {
            (Vec::new(), None)
        };
        let snapshot =
            if shell { self.snapshot_before(&call.context, &full_projects).await } else { None };
        if shell
            && call.context.is_full()
            && let Some(stop) = self.check_covered(&call.context, &full_projects).await
        {
            if let Some((taken, _)) = snapshot {
                taken.discard();
            }
            return ToolOutcome::error(stop);
        }
        if FILE_WRITERS.contains(&call.name.as_str()) {
            self.snapshot_before_write(&call).await;
            let projects = match &self.sandbox {
                Some((sandbox, _)) => sandbox.projects().await,
                None => Vec::new(),
            };
            if let Some(stop) = self.check_covered(&call.context, &projects).await {
                return ToolOutcome::error(stop);
            }
        }
        let context = self.context(&call.context);
        let call_context = call.context.clone();
        // NOTE: a line typed into the hidden shell, or one of full mode, may move into
        // a job while it runs (DS20).
        let registration = if shell {
            self.register_move(&call.context, &call.input, moves::RunKind::default())
        } else {
            None
        };
        let mut sink = CallSink {
            out,
            connections: &self.connections,
            conversation_id: call.context.conversation_id,
        };
        let invoked = self.registry.invoke(&call.name, context, call.input, &mut sink).await;
        let left = matches!(&invoked, Ok(result) if result.left_running)
            .then(crate::jobs::moves::LeftParts::default);
        if let Some(adopted) = self.moved_run(registration, left).await {
            let mut outcome = self.finish_move(adopted, moves::MoveParts::default()).await;
            // NOTE: the moved command writes on; the job's files join the call's turn
            // at its end (DS28).
            let kept = snapshot.is_some();
            let snapshot = snapshot.map(|(taken, limits)| (taken.runs_on(true), limits));
            (outcome.changes, outcome.proof) =
                self.snapshot_after(snapshot, &Reach::Unconfined).await;
            if kept {
                self.keep_for_job(&call_context, &full_projects, outcome.job.as_ref()).await;
            }
            return outcome;
        }
        let mut outcome = match invoked {
            Ok(result) => {
                let written = result.written.clone();
                let mut outcome = outcome(result);
                if let (false, Some(snapshots)) = (written.is_empty(), &self.snapshots) {
                    let (changes, diff) = snapshots.written(&call_context, &written);
                    outcome = outcome.with_changes(changes).with_diff(diff);
                    // NOTE: what a file tool wrote is the turn's own, so undo takes
                    // it back (plan PB38).
                    let mut paths: Vec<PathBuf> = Vec::new();
                    for file in &written {
                        paths.push(file.path.clone());
                        if let WrittenKind::Moved { from } = &file.kind {
                            paths.push(from.clone());
                        }
                    }
                    snapshots.after_write(&call_context, paths).await;
                }
                outcome
            }
            Err(error) => ToolOutcome::error(for_model(&error)),
        };
        if shell {
            // NOTE: a command still running in the hidden shell past its timeout can
            // write after the snapshot below.
            let busy = match snapshot {
                Some(_) => self
                    .shells
                    .state(call_context.conversation_id)
                    .await
                    .is_ok_and(|state| state.is_busy()),
                None => false,
            };
            let snapshot = snapshot.map(|(taken, limits)| (taken.runs_on(busy), limits));
            // NOTE: a line in the hidden shell runs with the user's rights.
            (outcome.changes, outcome.proof) =
                self.snapshot_after(snapshot, &Reach::Unconfined).await;
        }
        outcome
    }

    /// Copies the targets of the call's approved exits
    /// ([`ExitNeed::copies`](efr_permissions::ExitNeed::copies)) into the home store
    /// before the call; `None` when there is nothing to copy. `Err` is the text that the
    /// model reads: the call does not run.
    async fn copy_before(&self, call: &CallContext) -> Result<Option<Copying>, String> {
        let mut targets = home::targets(&call.exits);
        if targets.is_empty() {
            return Ok(None);
        }
        let floor = targets.iter().any(|target| target.floor);
        let snapshots = match &self.snapshots {
            Some(snapshots) if snapshots.limits().is_some() => snapshots,
            // NOTE: without the store a floor edit runs only with a copy; another write
            // runs, and its exit record says that no copy covers it.
            _ if floor => {
                return Err("efr keeps no snapshot store here, so it did not run a call \
                            that changes a file that runs code later"
                    .to_owned());
            }
            _ => return Ok(None),
        };
        let target_paths: Vec<PathBuf> = targets
            .iter()
            .filter_map(|target| match &target.ask {
                CoverAsk::Home(path) | CoverAsk::HomeDir(path) => Some(path.clone()),
                _ => None,
            })
            .collect();
        let masks = self.copy_masks(&target_paths).await;
        // NOTE: the home store never copies a masked path. For one strictly inside the
        // turn's project, such as a project `.env`, the snapshot of the project holds it
        // (plan PB12), so a home copy would only say "efr undo cannot revert it" while
        // undo does.
        let roots = snapshots.base_roots(call);
        targets.retain(|target| !home::root_holds(&target.ask, &roots, &masks));
        if targets.is_empty() {
            return Ok(None);
        }
        let limits = HomeLimits::of(&self.settings.borrow());
        let (for_prepare, masks_for) = (targets.clone(), masks.clone());
        let prepared =
            tokio::task::spawn_blocking(move || home::prepare(&for_prepare, &masks_for, limits))
                .await
                .unwrap_or_else(|_| {
                    Err("copying the files before the change panicked".to_owned())
                })?;
        let promised: Vec<CoverAsk> = {
            let covered = self.covered.lock().unwrap_or_else(PoisonError::into_inner);
            covered
                .get(&call.call_id)
                .map(|(_, answers)| {
                    answers
                        .iter()
                        .filter(|(_, coverage)| coverage.is_covered())
                        .map(|(ask, _)| ask.clone())
                        .collect()
                })
                .unwrap_or_default()
        };
        if targets
            .iter()
            .any(|target| promised.contains(&target.ask) && !prepared.covers(&target.ask))
        {
            return Err(HOME_COPY_CHANGED.to_owned());
        }
        let watch = Stopwatch::start();
        let reader = home::Reader::new(&prepared);
        let copy = snapshots
            .store()
            .home_before(call.conversation_id, call.turn_id, reader)
            .await
            .map_err(|error| {
                format!(
                    "efr could not copy the files of this call into its snapshot store before \
                     the change, so the call did not run: {}",
                    efr_stdx::with_causes(&error)
                )
            })?;
        let record = SnapshotRecord {
            root: HOME_ROOT.to_owned(),
            phase: SnapshotPhase::Pre,
            commit: copy.before.as_str().to_owned(),
            files: u32::try_from(prepared.entries.len()).unwrap_or(u32::MAX),
            skipped: u32::try_from(prepared.not_covered.len()).unwrap_or(u32::MAX),
            ms: u64::try_from(watch.elapsed().as_millis()).unwrap_or(u64::MAX),
        };
        let names: Vec<String> = targets
            .iter()
            .filter_map(|target| match &target.ask {
                CoverAsk::Home(path) | CoverAsk::HomeDir(path) => {
                    Some(self.shown_home(target.link.as_deref().unwrap_or(path)))
                }
                _ => None,
            })
            .collect();
        self.tally(call.turn_id, |tally| {
            tally.records.push(record);
            tally.start_copy(call.call_id, names);
        });
        Ok(Some(Copying { copy, before: prepared, masks, limits }))
    }

    /// `path` as the end of a turn names a home file: below `~/`, else absolute.
    fn shown_home(&self, path: &Path) -> String {
        match path.strip_prefix(self.home.path()) {
            Ok(below) => format!("~/{}", below.display()),
            Err(_) => path.display().to_string(),
        }
    }

    /// The copy after the call of `copying`, and each changed home file, with what the
    /// copies hold of it. A copy that fails leaves its call unfinished in the store, so
    /// undo leaves its paths alone.
    async fn copy_after(
        &self,
        call: &CallContext,
        copying: Copying,
    ) -> (Vec<FileBackup>, Vec<HomeChange>) {
        let Some(snapshots) = &self.snapshots else { return (Vec::new(), Vec::new()) };
        let Copying { copy, before, masks, limits } = copying;
        let prepared = before.clone();
        let after = tokio::task::spawn_blocking(move || home::after(&prepared, &masks, limits))
            .await
            .unwrap_or_default();
        let deltas = match snapshots.store().home_after(&copy, home::Reader::new(&after)).await {
            Ok(deltas) => deltas,
            Err(error) => {
                // NOTE: the copy stays pending, so the end of the turn names its targets.
                tracing::warn!(error = %efr_stdx::with_causes(&error), call_id = %call.call_id, "the copy of home files after a call failed");
                return (Vec::new(), Vec::new());
            }
        };
        let changed = home::changed(&deltas, &before, &after);
        let shown = |path: &Path| self.shown_home(path);
        self.tally(call.turn_id, |tally| tally.add_after(call.call_id, &changed, shown));
        let sides = home_count::of(&deltas, &changed);
        (changed, sides)
    }

    /// The `changes` entries of the home files `changes`, each shown as the end of a
    /// turn names it, but for those shown as one of `listed`; a state such as the
    /// crontab has none.
    async fn count_home(&self, changes: &[HomeChange], listed: &HashSet<&str>) -> Vec<FileChange> {
        let Some(snapshots) = &self.snapshots else { return Vec::new() };
        let shown: Vec<(&HomeChange, String)> = changes
            .iter()
            .map(|change| (change, self.shown_home(&change.path)))
            .filter(|(_, shown)| !listed.contains(shown.as_str()))
            .collect();
        home_count::count(snapshots.store(), &shown).await
    }

    /// Leaves the home copy of the job call `call` without its "after": the end of the
    /// turn names its files as not covered, because a job wrote them.
    fn leave_copy(&self, call: &CallContext, copying: Copying) {
        drop(copying);
        self.tally(call.turn_id, |tally| tally.end_pending(call.call_id, JOB_WROTE));
    }

    /// The programs of the state copies of cron and linger, with this toolbox's clock.
    fn state_runner(&self) -> state::Runner<'_> {
        state::Runner { programs: &self.programs, clock: &*self.clock }
    }

    /// Notes that the turn `turn` ran in `auto` or `full`, whose calls copy home files
    /// first, so undo covers them outside the roots; the oldest turns go past
    /// [`MAX_AUTO_TURNS`].
    /// `full` is true for a call of full mode; a later mark keeps it.
    fn mark_auto(&self, turn: TurnId, full: bool) {
        let mut auto = self.auto_turns.lock().unwrap_or_else(PoisonError::into_inner);
        *auto.entry(turn).or_insert(full) |= full;
        if auto.len() > MAX_AUTO_TURNS
            && let Some(oldest) = auto.keys().min().copied()
        {
            auto.remove(&oldest);
        }
    }

    /// Drops what the facts of the call `call` said, once it ran or stopped.
    fn forget_call(&self, call: CallId) {
        self.covered.lock().unwrap_or_else(PoisonError::into_inner).remove(&call);
        self.judged.lock().unwrap_or_else(PoisonError::into_inner).remove(&call);
    }

    /// What the turn judged of the call `call`, with its facts, for the job decision of a
    /// move.
    fn judged_requirements(&self, call: CallId) -> Option<Requirements> {
        let judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner);
        judged.get(&call).map(|(_, requirements)| requirements.clone())
    }

    /// The values of the variables of the `needs` paths of the shell call `call`, as its
    /// facts read them for the turn's decision; empty when the turn read no facts, so a
    /// `$NAME` word then opens no project (efr's r017 plan, A8).
    fn judged_variables(&self, call: CallId) -> Vec<(String, PathBuf)> {
        let judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner);
        judged
            .get(&call)
            .and_then(|(_, requirements)| requirements.facts.as_ref())
            .map(|facts| facts.variables.clone())
            .unwrap_or_default()
    }

    /// Changes the home tally of the turn `turn`.
    fn tally(&self, turn: TurnId, change: impl FnOnce(&mut HomeTally)) {
        let mut turns = self.home_turns.lock().unwrap_or_else(PoisonError::into_inner);
        change(turns.entry(turn).or_default());
    }

    /// Copies what `paths` hold into the home store before a cache delete, within the
    /// limits; over them the delete runs with no copy, and the end of the turn says so.
    async fn copy_cache(&self, call: &CallContext, paths: &[PathBuf]) -> Option<Copying> {
        let snapshots = self.snapshots.as_ref()?;
        snapshots.limits()?;
        let targets: Vec<home::Target> = paths
            .iter()
            .map(|path| home::Target {
                ask: CoverAsk::HomeDir(path.clone()),
                floor: false,
                link: None,
            })
            .collect();
        let masks = self.copy_masks(paths).await;
        let limits = HomeLimits::of(&self.settings.borrow());
        let for_prepare = masks.clone();
        let prepared =
            tokio::task::spawn_blocking(move || home::prepare(&targets, &for_prepare, limits))
                .await
                .ok()?;
        let prepared = match prepared {
            Ok(prepared) => prepared,
            Err(reason) => {
                tracing::info!(call_id = %call.call_id, reason, "a cache delete runs with no copy");
                return None;
            }
        };
        let copy = match snapshots
            .store()
            .home_before(call.conversation_id, call.turn_id, home::Reader::new(&prepared))
            .await
        {
            Ok(copy) => copy,
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), "a cache delete runs with no copy");
                return None;
            }
        };
        let names: Vec<String> = paths.iter().map(|path| self.shown_home(path)).collect();
        self.tally(call.turn_id, |tally| tally.start_copy(call.call_id, names));
        Some(Copying { copy, before: prepared, masks, limits })
    }

    /// The masks of a home copy of `paths`, or of an undo that writes them:
    /// [`masks`](Self::masks), and the project `.env` files that the plan of a call
    /// masks in each registered project that holds one of `paths` or lies below one
    /// (plan PB14).
    async fn copy_masks(&self, paths: &[PathBuf]) -> Vec<PathBuf> {
        let mut masks = self.masks();
        let Some((sandbox, _)) = &self.sandbox else { return masks };
        let projects = sandbox.projects().await;
        let globs = self.settings.borrow().sandbox.mask_globs.clone();
        let paths = paths.to_vec();
        let found = tokio::task::spawn_blocking(move || env_masks(&projects, &paths, &globs)).await;
        masks.extend(found.unwrap_or_default());
        masks
    }

    /// The secrets and masks that efrd never deletes or copies: the engine's secrets,
    /// the sandbox-only masks and `sandbox.mask`, from the latest engine and settings.
    fn masks(&self) -> Vec<PathBuf> {
        let home = self.home.path();
        let secrets = match &self.sandbox {
            Some((_, engine)) => engine.borrow().locations().secret_paths(),
            None => efr_permissions::Locations::new(home)
                .map(|locations| locations.secret_paths())
                .unwrap_or_default(),
        };
        let settings = Arc::clone(&self.settings.borrow());
        let mut masks = cache_deletes::masks(home, &settings, secrets);
        // NOTE: the copy's refused list equals the plan's masks (plan PB14).
        if let Some((sandbox, _)) = &self.sandbox {
            masks.extend(sandbox.host_masks());
        }
        masks
    }
}

/// The registered projects `all` that a shell call may write as `write_projects` says,
/// besides the turn's own: none with `turn`, else each one below the home directory.
/// Its covered target names one, so the plan of the call writes it, and the check under
/// the lock finds it again (plan PB15).
fn cover_projects(all: Vec<PathBuf>, write_projects: WriteProjects, home: &Path) -> Vec<PathBuf> {
    if write_projects == WriteProjects::Turn {
        return Vec::new();
    }
    all.into_iter().filter(|project| !efr_sandbox::too_wide(project, home)).collect()
}

/// The project `.env` files of `globs` in each project of `projects` that holds one of
/// `paths` or lies below one, as the plan of a call masks them (plan PB14). It blocks.
fn env_masks(projects: &[PathBuf], paths: &[PathBuf], globs: &[String]) -> Vec<PathBuf> {
    projects
        .iter()
        .filter(|project| {
            paths.iter().any(|path| path.starts_with(project) || project.starts_with(path))
        })
        .flat_map(|project| crate::sandbox::plan::env_files(project, globs))
        .collect()
}

/// True for an ask that the home store answers, not a root's snapshot: a home file or
/// dir.
fn home_side(ask: &CoverAsk) -> bool {
    matches!(ask, CoverAsk::Home(_) | CoverAsk::HomeDir(_))
}

/// What the model reads for a call of the edit tool `name` that its request did not
/// offer: the call did not run, and which tool changes files.
fn not_offered(name: &str, edit: efr_provider::EditTool) -> String {
    format!(
        "This model has no {name} tool, and the call did not run. Use the {} tool to \
         change a file.",
        edit_tool_name(edit)
    )
}

/// The provider's definition of a registered tool: a field-by-field copy, with a
/// freeform tool's grammar.
pub(crate) fn definition(spec: ToolSpec) -> ToolDefinition {
    let mut definition = ToolDefinition::function(spec.name, spec.description, spec.input_schema);
    definition.grammar = spec.grammar.map(|grammar| match grammar {
        efr_tools::ToolGrammar::Lark(definition) => ProviderGrammar::lark(definition),
    });
    definition
}

#[async_trait]
impl Toolbox for DaemonToolbox {
    fn definitions(&self, edit: efr_provider::EditTool) -> Vec<ToolDefinition> {
        let mut definitions: Vec<ToolDefinition> = self
            .registry
            .specs()
            .into_iter()
            .filter(|spec| offered(&spec.name, edit))
            .map(definition)
            .collect();
        definitions.push(SettingsTool::definition());
        definitions.push(job_tools::jobs_definition());
        definitions.push(job_tools::job_stop_definition());
        definitions
    }

    async fn requirements(&self, call: &ToolCall) -> Result<Requirements, String> {
        if call.name == settings_tool::NAME {
            return self.settings_tool.requirements(call).await;
        }
        if job_tools::is_job_tool(&call.name) {
            return job_tools::requirements(call);
        }
        // NOTE: the registry keeps both edit tools, so a model could name the one that
        // its request did not offer, such as `apply_patch` from an earlier model's calls.
        if !offered(&call.name, call.context.edit_tool) {
            return Err(not_offered(&call.name, call.context.edit_tool));
        }
        let context = self.context(&call.context);
        let mut declared = self
            .registry
            .requirements(&call.name, &context, &call.input)
            .map_err(|error| for_model(&error))?;
        // NOTE: a job starts in every mode. In `auto` its line goes through the exits
        // like any line; outside `auto` the engine asks the user before every job, from
        // `Requirements::background`, which is the mark of this call.
        if declared.background {
            if let Some(reason) = self.jobs_refused() {
                return Err(reason.to_owned());
            }
            // NOTE: the question and the record name the limit that the job gets, after
            // the default and the cut of `jobs.max_minutes`, not the one that it asked.
            let jobs = &self.settings.borrow().jobs;
            declared.max_minutes = Some(job_tools::job_minutes(declared.max_minutes, jobs).0);
        }
        // NOTE: a tool declares paths as written. What one reaches through a symbolic
        // link is read from the disk here, on the blocking pool, so the engine judges
        // `cat notes`, where `notes` links into `~/.ssh`, as a read of the key too.
        let home = self.home.clone();
        let watch = Stopwatch::start();
        let resolved = tokio::task::spawn_blocking(move || declared.with_real_paths(&home)).await;
        tracing::debug!(phase = "real_paths", elapsed_ms = %watch, "phase=real_paths elapsed_ms={}", watch);
        match resolved {
            Ok(declared) => {
                // NOTE: only `auto` and `full` read the facts, and collecting them runs
                // git in directories that the model can write, so other modes skip it.
                // Full mode needs no sandbox for them: efrd always builds the service.
                let watch = Stopwatch::start();
                let facts =
                    if call.context.predicts() { self.facts(call, &declared).await? } else { None };
                if facts.is_some() {
                    tracing::debug!(phase = "facts", elapsed_ms = %watch, "phase=facts elapsed_ms={}", watch);
                }
                let requirements = permission_requirements(declared);
                let requirements = match facts {
                    Some(facts) => requirements.with_facts(facts),
                    None => requirements,
                };
                // NOTE: a foreground shell call may move into a job while it runs; the
                // job decision reads what the turn judged (DS19). The plan of every shell
                // call, a job's too, reads the variables that the turn judged (r017 A8).
                if call.name == ShellTool::NAME {
                    let mut judged = self.judged.lock().unwrap_or_else(PoisonError::into_inner);
                    judged
                        .insert(call.context.call_id, (call.context.turn_id, requirements.clone()));
                }
                Ok(requirements)
            }
            Err(error) => {
                tracing::warn!(error = %error, "the paths of a tool call could not be resolved");
                Err("efr could not check where the paths of this call lead on disk, so it did \
                     not run; try again"
                    .to_owned())
            }
        }
    }

    async fn preview(&self, call: &ToolCall) -> Option<String> {
        if call.name == settings_tool::NAME {
            return self.settings_tool.preview(call).await;
        }
        let context = self.context(&call.context);
        let preview = self.registry.preview(&call.name, &context, &call.input).await?;
        // NOTE: the edit tools name absolute paths; the question shows them as the
        // finished call's diff does.
        match (&self.snapshots, EDIT_TOOLS.contains(&call.name.as_str())) {
            (Some(snapshots), true) => Some(snapshots.shown_preview(&call.context, &preview)),
            _ => Some(preview),
        }
    }

    fn takes_manual_input(&self, name: &str, input: &Value) -> bool {
        self.registry.takes_manual_input(name, input)
    }

    async fn invoke(&self, call: ToolCall, out: &mut dyn OutputSink) -> ToolOutcome {
        // NOTE: a `shell` call gets its proof from its own snapshots.
        let shell = call.name == ShellTool::NAME;
        let context = call.context.clone();
        let outcome = Box::pin(self.invoke_tool(call, out)).await;
        if shell {
            return outcome;
        }
        let proof = match &self.snapshots {
            Some(snapshots) => snapshots.tool_proof(&context).await,
            None => None,
        };
        outcome.with_proof(proof)
    }

    async fn shell_cwd(&self, conversation_id: ConversationId) -> Option<PathBuf> {
        // NOTE: no shell is the common answer, and the turn then reads the log.
        self.shells
            .state(conversation_id)
            .await
            .ok()
            .map(|state| state.effective_cwd().to_path_buf())
    }

    async fn shell_children(&self, conversation_id: ConversationId) -> Option<Vec<String>> {
        // NOTE: no shell runs, so none of its children either.
        let Ok(state) = self.shells.state(conversation_id).await else {
            return Some(Vec::new());
        };
        let pid = state.pid;
        tokio::task::spawn_blocking(move || shell_children::of(Path::new("/proc"), pid))
            .await
            .ok()
            .flatten()
    }

    async fn busy_shell(&self, conversation_id: ConversationId) -> Option<efr_protocol::BusyShell> {
        self.shells.busy(conversation_id).and_then(busy_shell)
    }

    async fn take_notes(&self, conversation_id: ConversationId) -> Vec<String> {
        // NOTE: the outcomes of the job port forwards are efr's only notes (v0.0.4 L2).
        self.jobs
            .as_ref()
            .map(|jobs| jobs.forwards().take_notes(conversation_id))
            .unwrap_or_default()
    }

    async fn background_jobs(&self, conversation_id: ConversationId) -> Vec<efr_protocol::JobInfo> {
        let Some(jobs) = &self.jobs else { return Vec::new() };
        match jobs.list(Some(conversation_id)).await {
            Ok(list) => list,
            Err(error) => {
                tracing::warn!(%conversation_id, error = %error, "the jobs of a conversation could not be read");
                Vec::new()
            }
        }
    }

    async fn move_shell(&self, conversation_id: ConversationId, dir: &Path) {
        if let Err(error) = self.shells.move_to(conversation_id, dir).await {
            tracing::info!(%conversation_id, %error, "the hidden shell stays where it is");
        }
    }

    async fn restore_quarantine(
        &self,
        call: &CallContext,
        changes: &[SurfaceChange],
    ) -> Result<(), String> {
        let Some((sandbox, _)) = &self.sandbox else {
            return Err("this efrd keeps no quarantine".to_owned());
        };
        let dir = sandbox.quarantine_dir(call.conversation_id, call.call_id);
        let moved = changes.to_vec();
        let restored = tokio::task::spawn_blocking(move || quarantine::restore(&dir, &moved))
            .await
            .unwrap_or_else(|_| Err("moving the changes back panicked".to_owned()));
        if restored.is_ok() {
            sandbox.turns().kept(call.turn_id, changes);
        }
        restored
    }

    async fn delete_cache_paths(
        &self,
        call: &CallContext,
        paths: &[PathBuf],
    ) -> Result<CacheDeleteOutcome, String> {
        if self.sandbox.is_none() {
            return Err("this efrd runs no sandbox, so the deletes stayed private".to_owned());
        }
        let settings = Arc::clone(&self.settings.borrow());
        let caches = cache_deletes::caches(self.home.path(), &settings);
        let masks = self.masks();
        let checked = match cache_deletes::check(paths, &caches, &masks) {
            Ok(checked) => checked,
            Err(path) => {
                tracing::warn!(call_id = %call.call_id, path = %path.display(), "a cache delete is not in a tool cache or reaches a pin or a mask; nothing is deleted");
                return Err(cache_deletes::REFUSED.to_owned());
            }
        };
        let copying = self.copy_cache(call, paths).await;
        let applied = tokio::task::spawn_blocking(move || cache_deletes::apply(&checked)).await;
        let applied =
            applied.unwrap_or_else(|_| Err("deleting the cache paths panicked".to_owned()));
        if let Some(copying) = copying {
            self.copy_after(call, copying).await;
        } else {
            let over = reason_text(efr_protocol::UndoReason::OverLimit);
            let shown: Vec<String> =
                paths.iter().map(|path| format!("{} ({over})", self.shown_home(path))).collect();
            if self.snapshots.is_some() {
                self.tally(call.turn_id, |tally| tally.extend_not_covered(shown));
            }
        }
        applied
    }

    async fn turn_report(
        &self,
        _conversation_id: ConversationId,
        turn_id: TurnId,
    ) -> Vec<ReportedFile> {
        let Some((sandbox, _)) = &self.sandbox else { return Vec::new() };
        let patterns = self.settings.borrow().sandbox.surface_files.clone();
        sandbox.turns().finish(turn_id, &patterns, sandbox.git(), sandbox.home()).await
    }

    async fn turn_changes(&self, conversation_id: ConversationId, turn_id: TurnId) -> TurnChanges {
        // NOTE: the turn asks for its changes at every ending, also a failed or an
        // interrupted one, so a full turn never stays counted.
        self.full.end_turn(turn_id, self.clock.now());
        self.covered
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, (turn, _)| *turn != turn_id);
        self.judged
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|_, (turn, _)| *turn != turn_id);
        let tally = self.home_turns.lock().unwrap_or_else(PoisonError::into_inner).remove(&turn_id);
        let mut tally = tally.unwrap_or_default();
        let unfinished = reason_text(efr_protocol::UndoReason::CallUnfinished);
        for name in std::mem::take(&mut tally.pending).into_iter().flat_map(|(_, names)| names) {
            tally.add_not_covered(format!("{name} ({unfinished})"));
        }
        let Some(snapshots) = &self.snapshots else { return TurnChanges::default() };
        let mut ended = snapshots.turn_end(turn_id).await;
        if ended.auto {
            self.mark_auto(turn_id, false);
        }
        // NOTE: a turn of `auto` or `full` whose calls wrote only home files snapshotted
        // no root.
        ended.auto |=
            self.auto_turns.lock().unwrap_or_else(PoisonError::into_inner).contains_key(&turn_id);
        let enabled = self.settings.borrow().undo.enabled;
        let home_files = u32::try_from(tally.changed.len()).unwrap_or(u32::MAX);
        let runs = self.call_runs(conversation_id);
        let mut undo = snapshot::undo_info(&ended, home_files, &tally.not_covered, enabled, runs);
        if let (Some(undo), Some(jobs)) = (&mut undo, &self.jobs) {
            let mut running: Vec<u32> = jobs
                .running()
                .into_iter()
                .filter(|job| job.key.conversation == conversation_id && job.turn == turn_id)
                .map(|job| job.key.number)
                .collect();
            running.sort_unstable();
            let wrote: Vec<(String, Vec<u32>)> = ended
                .end
                .jobs
                .iter()
                .map(|(root, jobs)| (ended.shown(root), jobs.clone()))
                .collect();
            name_jobs(undo, &running, &wrote);
        }
        let mut records = snapshot::records(&ended);
        records.extend(std::mem::take(&mut tally.records));
        // NOTE: one place counts the files outside the roots: the copy before the first
        // call that changed a file against the copy after the last one (D42).
        let files: Vec<HomeChange> =
            std::mem::take(&mut tally.files).into_iter().filter(HomeChange::changed).collect();
        let files = self.count_home(&files, &HashSet::new()).await;
        let forced: Vec<FileChange> =
            files.iter().filter(|file| tally.unfinished(&file.path)).cloned().collect();
        let changes = snapshot::with_home(ended.end.changes, files);
        if let Some(undo) = &mut undo {
            undo.forced = snapshot::forced_files(ended.end.forced, forced, changes.as_ref());
        }
        TurnChanges { changes, undo, snapshots: records, stopped: ended.end.stopped }
    }

    async fn undo(&self, request: UndoRequest) -> Result<TurnUndoResult, UndoRefused> {
        self.undo_turn(request).await
    }

    async fn job_blocks_undo(
        &self,
        conversation_id: ConversationId,
        turn_id: Option<TurnId>,
    ) -> Option<efr_conversation::UndoBusyReason> {
        let jobs = self.jobs.as_ref()?;
        crate::jobs::undo::blocker(jobs, self.snapshots.as_ref(), conversation_id, turn_id).await
    }

    fn wake_allowed(&self, conversation_id: ConversationId) -> Result<(), u32> {
        let limit = self.settings.borrow().jobs.max_wakes_per_hour_daemon;
        if self.wakes.take(self.clock.now(), limit) {
            return Ok(());
        }
        tracing::info!(%conversation_id, limit, "the daemon-wide limit of job notice turns holds a notice");
        Err(limit)
    }

    fn call_runs(&self, conversation_id: ConversationId) -> bool {
        // NOTE: a call dir with `started` and no `result.json`: its launcher still runs,
        // also when its tool call answered at the timeout (plan PB39).
        self.sandbox.as_ref().is_some_and(|(sandbox, _)| sandbox.launcher_runs(conversation_id))
    }

    async fn cancel(&self, call: &CallContext) {
        // NOTE: only the shell tool leaves work behind, and Ctrl+C at an idle prompt
        // does nothing, so every interrupted call interrupts the conversation's shell.
        if let Err(error) = self.shells.interrupt(call.conversation_id).await {
            tracing::debug!(error = %error, call_id = %call.call_id, "nothing to interrupt in the hidden shell");
        }
    }
}

/// What the end of a turn says of a home file that a job of the turn wrote.
const JOB_WROTE: &str = "a job wrote it";

/// What the end of a turn says of a root that jobs of the turn wrote in while the turn
/// ran, after `(job j1 ` or `(jobs j1, j2 `.
const JOB_WROTE_IN: &str = "wrote in it";

/// True for the input of a `shell` call with `background: true`.
fn is_background(input: &Value) -> bool {
    input.get("background").and_then(Value::as_bool).unwrap_or(false)
}

/// Says in the end of a turn which jobs left a root not complete, in place of "a call
/// did not finish". While a job of the turn runs (`running`, the sorted numbers), each
/// such root names the running jobs, because their writes reach the roots after the
/// turn's end, and the end names no file of another program. Else a root of `wrote` (the
/// name that a person sees, with the jobs that wrote in it while the turn ran, from
/// `TurnEnd::jobs`) names those jobs. A root where a call ran on is not in `wrote`, so
/// it keeps the generic words. No store is read.
pub(crate) fn name_jobs(
    undo: &mut efr_protocol::TurnUndoInfo,
    running: &[u32],
    wrote: &[(String, Vec<u32>)],
) {
    if !running.is_empty() {
        // NOTE: a job's files join the turn's record only at the job's end, so a file
        // that changed with no call of the turn can still be the job's.
        undo.other_files = None;
    }
    let unfinished = format!(" ({})", efr_snapshot::NOT_COVERED_UNFINISHED);
    for line in &mut undo.not_covered {
        let Some(root) = line.strip_suffix(&unfinished) else { continue };
        let named = if running.is_empty() {
            let Some((_, wrote)) = wrote.iter().find(|(name, _)| name == root) else {
                continue;
            };
            jobs_clause(wrote, JOB_WROTE_IN, JOB_WROTE_IN)
        } else {
            jobs_clause(running, "runs", "run")
        };
        *line = format!("{root} {named}");
    }
}

/// `(job j1 <one>)` for one of the sorted job numbers `numbers`, `(jobs j1, j2 <many>)`
/// for more.
fn jobs_clause(numbers: &[u32], one: &str, many: &str) -> String {
    let names: Vec<String> =
        numbers.iter().map(|number| efr_protocol::JobId::nth(*number).to_string()).collect();
    match names.as_slice() {
        [name] => format!("(job {name} {one})"),
        _ => format!("(jobs {} {many})", names.join(", ")),
    }
}

/// Why no copy covers a home file, in a few words for the end of a turn.
fn reason_text(reason: efr_protocol::UndoReason) -> &'static str {
    use efr_protocol::UndoReason;
    match reason {
        UndoReason::Masked => "masked",
        UndoReason::OverLimit => "over the copy limits",
        UndoReason::CallUnfinished => "the call did not finish",
        _ => "no copy",
    }
}

/// Asks `asks` again, under the call's plan lock and after its snapshot: each snapshot
/// ask that the facts of `call` said is covered (plan PB15). `Some` is what the model
/// reads when one is no longer covered: the call does not start.
pub(crate) async fn recheck_covered(
    snapshots: Option<&CallSnapshots>,
    call: &CallContext,
    asks: &[CoverAsk],
    projects: &[PathBuf],
) -> Option<String> {
    let snapshots = snapshots?;
    if asks.is_empty() {
        return None;
    }
    let answers = snapshots.covers(call, asks, projects).await;
    let lost: Vec<&CoverAsk> =
        answers.iter().filter(|(_, coverage)| !coverage.is_covered()).map(|(ask, _)| ask).collect();
    if lost.is_empty() {
        return None;
    }
    tracing::info!(call_id = %call.call_id, ?lost, "a covered line is no longer covered under the plan lock");
    Some(COVERAGE_CHANGED.to_owned())
}

/// True when the launcher of a call through the sandbox ended: it wrote its result, or
/// the sandbox did not start. A call with no result may still run.
fn launcher_ended(result: &ToolResult) -> bool {
    result.sandbox.is_some() || result.sandbox_failed
}

/// True when efrd removes the files that it made for the call of `result` (efr's r017
/// plan, 5.2): the call ended and failed, its command does not run on, and the
/// launcher could end each of its processes, so none can still hold a target.
fn unmakes(result: &ToolResult) -> bool {
    let failed =
        result.is_error || result.sandbox_failed || result.exit_code.is_some_and(|code| code != 0);
    launcher_ended(result) && failed && !result.left_running && !result.shell_tainted
}

/// What the model reads for the empty file `file` that efrd made for `needs.write` and
/// removed after the call failed.
fn unmade_note(file: &Path, home: &Path) -> String {
    format!(
        "[efr: removed the empty file {} that efr made for needs.write; when the command \
         makes a directory there, end the word with / and use mkdir -p, because efr makes \
         the directory before the command runs.]",
        efr_permissions::tilde(file, home)
    )
}

/// What the model reads for the directory `dir` that efrd made for `needs.write` before
/// a call that failed. The directory stays.
fn made_dir_note(dir: &Path, home: &Path) -> String {
    format!(
        "[efr: made the directory {} for needs.write before the command ran, so a mkdir \
         of it without -p fails; the directory stays.]",
        efr_permissions::tilde(dir, home)
    )
}

/// A call's sink as the tools see it: output and input waits go to the conversation,
/// and whether a person can answer hidden input comes from the live subscriptions.
pub(crate) struct CallSink<'a> {
    pub(crate) out: &'a mut dyn OutputSink,
    pub(crate) connections: &'a Connections,
    pub(crate) conversation_id: ConversationId,
}

impl ToolOutputSink for CallSink<'_> {
    fn update(&mut self, tail: &str, bytes: u64) {
        self.out.update(tail, bytes);
    }

    fn input_changed(&mut self, wait: InputWait, looks_secret: bool) {
        self.out.input_changed(wait, looks_secret);
    }

    fn can_answer_hidden(&mut self) -> bool {
        // NOTE: asked at every look while a command waits for hidden input, so a client
        // that goes away mid-wait stops the command at the next look.
        self.connections.answerers(self.conversation_id) > 0
    }

    fn can_answer(&mut self) -> bool {
        // NOTE: asked once per quiet period past the timeout of a call that may wait, or
        // whose command waits for input, so the call answers the model soon after the
        // last client goes away.
        self.connections.answerers(self.conversation_id) > 0
    }
}

/// `ToolRequirements` as the permission engine reads them.
pub(crate) fn permission_requirements(declared: ToolRequirements) -> Requirements {
    let mut requirements = Requirements::none();
    for access in declared.paths {
        requirements = match access.mode {
            AccessMode::Read => requirements.with_read(access.path),
            AccessMode::ReadTree => requirements.with_read_tree(access.path),
            // NOTE: a mode this build does not know may change the file, so it counts as
            // a write, which the engine judges more strictly.
            _ => requirements.with_write(access.path),
        };
    }
    if let Some(command) = declared.command {
        requirements = requirements.with_command(command);
    }
    if let Some(dir) = declared.command_dir {
        requirements = requirements.with_command_dir(dir);
    }
    if declared.network {
        requirements = requirements.with_network();
    }
    if declared.interactive {
        requirements = requirements.with_interactive();
    }
    if declared.may_prompt {
        requirements = requirements.with_may_prompt();
    }
    if let Some(needs) = declared.needs {
        requirements = requirements.with_needs(needs);
    }
    if declared.nested {
        requirements = requirements.with_nested();
    }
    if declared.destructive {
        requirements = requirements.with_destructive();
    }
    if declared.background {
        requirements = requirements.with_background();
    }
    if let Some(minutes) = declared.max_minutes {
        requirements = requirements.with_max_minutes(minutes);
    }
    if declared.watch {
        requirements = requirements.with_watch();
    }
    requirements
}

/// A command left running in a hidden shell as the wire tells it; `None` for one that
/// no call left, which no client can answer or stop.
pub(crate) fn busy_shell(left: efr_shell::LeftRunning) -> Option<efr_protocol::BusyShell> {
    let efr_shell::LeftRunning {
        call,
        command,
        since,
        contained,
        input,
        looks_secret,
        prompt,
        approved_by,
    } = left;
    Some(efr_protocol::BusyShell {
        call_id: call?,
        command,
        since,
        contained,
        input,
        looks_secret,
        prompt,
        approved_by,
    })
}

/// `outcome` with the home files `files` that its call changed in its `changes`. The
/// caller leaves out a file that the call's own diff lists already, such as the target
/// of `write_file` ([`DaemonToolbox::count_home`]). A call with changes keeps only a proof
/// that holds for the whole turn.
fn with_home_files(mut outcome: ToolOutcome, files: Vec<FileChange>) -> ToolOutcome {
    if files.is_empty() {
        return outcome;
    }
    outcome.changes = snapshot::with_home(outcome.changes.take(), files);
    if !matches!(outcome.proof, Some(CallProof::Off | CallProof::TooLarge)) {
        outcome.proof = None;
    }
    outcome
}

/// A tool result as the conversation records it.
pub(crate) fn outcome(result: ToolResult) -> ToolOutcome {
    let base = if result.is_error {
        ToolOutcome::error(result.output)
    } else {
        ToolOutcome::ok(result.output)
    };
    let media =
        result.media.into_iter().map(|media| ToolImage { path: media.path, bytes: media.bytes });
    base.with_truncated(result.truncated)
        .with_exit_code(result.exit_code)
        .with_sandbox(result.sandbox)
        .with_left_running(result.left_running)
        .with_media(media.collect())
        .with_quiet(result.quiet)
}

/// A tool error with its causes, for the model: the reason a file could not be read
/// is what lets it choose another way.
pub(crate) fn for_model(error: &ToolError) -> String {
    efr_stdx::with_causes(error)
}

/// The write journal until the store keeps one: each original is logged by path and
/// size and then dropped, so `undo` has nothing to restore yet.
#[derive(Debug, Clone, Copy)]
struct LogJournal;

#[async_trait]
impl WriteJournal for LogJournal {
    async fn record(&self, entry: JournalEntry) -> Result<(), ToolError> {
        tracing::debug!(call_id = %entry.ids.call_id, path = %entry.snapshot.path.display(), "a file is about to be written");
        Ok(())
    }
}

#[cfg(test)]
mod tests;
