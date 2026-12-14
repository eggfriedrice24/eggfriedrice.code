//! Fakes and a harness for the tests of this crate.
//!
//! The harness runs a real actor against the real store (in memory), a [`TestClock`],
//! a seeded generator, a [`ReplayProvider`] that checks every request, the
//! [`FakeToolbox`] and the [`FakeScope`]. A test builds its expected requests with the
//! same types the turn uses, so a request that differs in any message fails the replay.
//! The review of an exit has its own fakes ([`FakeJudge`], [`FakePresence`]) and a
//! model that follows a script of calls ([`Script`]).

mod always;
mod log;
mod review;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use efr_permissions::{Engine, Locations, Requirements};
use efr_protocol::{
    ApprovalDecision, ApprovalRespond, ApprovalRespondResult, CacheMode, CallId, ChangeKind,
    CommandId, Compaction, ConversationId, EffectiveSettings, Event, EventEnvelope, FileChange,
    FileChanges, InputWait, JobId, JobInfo, JobState, LateSteer, Launch, Mode, ModelInfo,
    ModelSource, Needs, NetworkMode, Origin, OverriddenSettings, ProjectId, PromptSend,
    PromptSendResult, PromptWithdraw, QuestionId, QuestionReply, QuestionRespond,
    QuestionRespondResult, ReportedFile, SandboxStatus, SandboxSummary, SandboxSurfaceRespond, Seq,
    ShellContext, SurfaceChange, TurnId, TurnInterrupt, TurnSettings, TurnSteer, TurnUndoInfo,
    TurnUndoResult, UndoRefused, WithdrawTarget,
};
use efr_provider::{
    ContentBlock, EditTool, Message, Provider, ProviderError, ProviderEvent, ProviderId,
    ProviderStream, Request, Role, StopReason, ToolDefinition, ToolGrammar,
};
use efr_scope::{Derivation, Home};
use efr_stdx::id::uuid_v7;
use efr_stdx::time::Clock as _;
use efr_store::Committed;
use efr_test_support::{
    Inbound, Outbound, Record, ReplayProvider, TestClock, TestDirs, TestRng, TestStore, Transcript,
};
use jiff::civil::date;
use serde_json::{Map, Value, json};
use tokio::sync::{Notify, broadcast, watch};

pub(crate) use self::always::FakeAllowWriter;
pub(crate) use self::log::LogText;
pub(crate) use self::review::{
    DONE, FakeJudge, FakePresence, Script, allows, denies, judged, unanswered,
};
use crate::compaction::{LeftOut, summary_request};
use crate::fresh::FreshFacts;
use crate::preamble::LiveState;
use crate::resolver::machine;
use crate::scratch;
use crate::{
    CacheDeleteOutcome, CallContext, ConversationActor, ConversationConfig, ConversationDeps,
    ConversationDraft, ConversationError, ConversationHandle, ConversationStart, HistoryLimits,
    HostInfo, OutputSink, ProviderRouter, ScopeResolver, SnapshotRecord, ToolCall, ToolOutcome,
    Toolbox, TurnChanges, UndoBusyReason, UndoRequest, draft_channel,
};

pub(crate) const MODEL: &str = "test-model";
pub(crate) const SYSTEM: &str = "You are the efr test model.";
pub(crate) const HOST: &str = "testhost";
pub(crate) const OS: &str = "TestOS";

/// Tools that declare what their input names and answer with fixed text.
///
/// - `read_file {path}` reads a path and answers `contents of <path>`, or the bytes of
///   a file named `big-<bytes>`;
/// - `write_file {path, content}` writes a path and answers `written <path>`;
/// - `shell {command}` runs a command, reports `partial` as output, yields, then
///   answers `done` with exit code 0; the command `ask-password` instead prints a
///   prompt, waits for hidden input, takes an answer and prints `ok`, yielding between
///   the steps, and `relay-password` does the same with a visible wait that looks
///   secret; a command that starts with `sudo ` may wait for input at the terminal;
/// - `hang {}` declares nothing, signals [`FakeToolbox::hang_started`] and never ends;
/// - `apply_patch`, a freeform tool, declares the path of each `*** Add File:`,
///   `*** Update File:`, `*** Delete File:` and `*** Move to:` line of its text as a
///   write, marks a delete or a move as destructive, as the real tool does, and
///   answers `patched`;
/// - `edit {path, old_string, new_string}` writes a path and answers `edited <path>`.
///
/// The definitions offer `apply_patch` or `edit`, the one that the request's model
/// knows, in the same place of the list; a call of either one runs.
///
/// A `shell` input may also declare `reads` and `writes` (lists of paths), `network`,
/// `nested_shell`, `needs`, and `background` with `max_minutes` and `watch`, as the real
/// shell tool does. A call with `background: true` answers at once that it started the
/// job `j<n>` and names it in [`ToolOutcome::job`], as efrd does. The command `plant-hook`
/// reports a git change that the launcher moved to quarantine ([`planted`]). A
/// `read_file` of a file named `big-<bytes>` reads that many bytes ([`big_text`]), past
/// the cap of the real tools, so a test fills the context fast.
#[derive(Debug, Default)]
pub(crate) struct FakeToolbox {
    invoked: Mutex<Vec<(String, Value)>>,
    cancelled: Mutex<Vec<CallId>>,
    pub(crate) hang_started: Notify,
    /// What [`Toolbox::shell_cwd`] answers.
    pub(crate) shell_cwd: Mutex<Option<PathBuf>>,
    /// Every directory that [`Toolbox::move_shell`] moved the shell to. A move also sets
    /// [`shell_cwd`](Self::shell_cwd), except when [`stuck`](Self::stuck) is set.
    pub(crate) moved: Mutex<Vec<PathBuf>>,
    /// When set, the shell cannot move, as when a command still runs in it.
    pub(crate) stuck: AtomicBool,
    /// The context of every call that `requirements` was asked about.
    judged: Mutex<Vec<CallContext>>,
    /// The context of every call that reached `invoke`.
    ran: Mutex<Vec<CallContext>>,
    /// The changes that `restore_quarantine` moved back.
    restored: Mutex<Vec<SurfaceChange>>,
    /// What `turn_report` answers.
    pub(crate) report: Mutex<Vec<ReportedFile>>,
    /// What `turn_changes` answers, and how often it was asked.
    pub(crate) turn_changes: Mutex<(Option<FileChanges>, usize)>,
    /// What `turn_changes` says that `efr undo` can take back.
    pub(crate) turn_undo: Mutex<Option<TurnUndoInfo>>,
    /// The snapshots that `turn_changes` reports.
    pub(crate) snapshots: Mutex<Vec<SnapshotRecord>>,
    /// What `turn_changes` says that the stopped call changed.
    pub(crate) turn_stopped: Mutex<Option<FileChanges>>,
    /// When set, `turn_changes` signals [`end_reached`](Self::end_reached) and waits
    /// for [`end_released`](Self::end_released): the turn has decided how it ends and
    /// has not ended yet.
    pub(crate) hold_end: AtomicBool,
    pub(crate) end_reached: Notify,
    pub(crate) end_released: Notify,
    /// What `requirements` answers for a call whose command (a shell call), path (a
    /// file tool) or text (a freeform call) is a key here, in place of what the input
    /// declares: the facts that the daemon would collect.
    pub(crate) declared: Mutex<HashMap<String, Requirements>>,
    /// What `invoke` answers for a call whose command or path is a key here.
    pub(crate) outcomes: Mutex<HashMap<String, ToolOutcome>>,
    /// Every list of paths that `delete_cache_paths` deleted, in order. Each path frees
    /// 1000 bytes.
    pub(crate) deleted: Mutex<Vec<Vec<PathBuf>>>,
    /// Every request that `undo` got, in order.
    pub(crate) undos: Mutex<Vec<UndoRequest>>,
    /// What `undo` answers: this result with the request's conversation and undo id,
    /// `applied` only for a request that is no dry run and no list. `None` refuses
    /// each request with `off`, as the default does.
    pub(crate) undo_result: Mutex<Option<TurnUndoResult>>,
    /// When set, `undo` signals [`undo_reached`](Self::undo_reached) and waits for
    /// [`undo_released`](Self::undo_released).
    pub(crate) hold_undo: AtomicBool,
    pub(crate) undo_reached: Notify,
    pub(crate) undo_released: Notify,
    /// What `call_runs` answers.
    pub(crate) call_runs: AtomicBool,
    /// How many background jobs `invoke` started.
    jobs_started: Mutex<u32>,
    /// What `background_jobs` answers.
    pub(crate) background: Mutex<Vec<JobInfo>>,
    /// What `job_blocks_undo` answers.
    pub(crate) blocks_undo: Mutex<Option<UndoBusyReason>>,
    /// The daemon-wide limit of notice turns that `wake_allowed` answers with a no when
    /// it is set, and every ask of it.
    pub(crate) daemon_wakes: Mutex<(Option<u32>, usize)>,
    /// What `busy_shell` answers.
    pub(crate) busy: Mutex<Option<efr_protocol::BusyShell>>,
    /// The notes that `take_notes` gives once, and every ask of it.
    pub(crate) notes: Mutex<(Vec<String>, usize)>,
    /// The notes that come when `invoke` starts a background job, as a port forward
    /// does right after a job starts.
    pub(crate) notes_after_job: Mutex<Vec<String>>,
}

/// The job `j<number>` of the conversation, started by the call `call_id` of the turn
/// `turn_id` with `command`, as efrd names it in its `job_started`.
pub(crate) fn job_info(
    conversation_id: ConversationId,
    turn_id: TurnId,
    call_id: CallId,
    number: u32,
    command: &str,
) -> JobInfo {
    let started_at = jiff::Timestamp::from_second(1_791_000_000).expect("a time");
    JobInfo {
        id: JobId::nth(number),
        conversation_id,
        turn_id,
        call_id,
        command: command.to_owned(),
        launch: Launch::Contained { grants: Vec::new() },
        state: JobState::Running,
        started_at,
        ends_by: started_at + jiff::SignedDuration::from_mins(60),
        ended_at: None,
        exit_code: None,
        stopped_by: None,
        output: PathBuf::from(format!("/scratch/jobs/j{number}.out")),
        output_bytes: 0,
        watch: None,
        wakes: 0,
        forwards: Vec::new(),
        moved_from: None,
        waits_input: false,
        cgroup: None,
    }
}

/// The changes that the command `edit-files` reports: one modified file.
pub(crate) fn edited() -> FileChanges {
    FileChanges::from_files(vec![FileChange {
        path: "src/a.rs".to_owned(),
        kind: ChangeKind::Modified,
        from: None,
        added: 3,
        removed: 1,
        binary: false,
        uncounted: false,
    }])
}

impl FakeToolbox {
    /// The definitions for a model that changes files with `apply_patch`.
    pub(crate) fn tools() -> Vec<ToolDefinition> {
        FakeToolbox::tools_for(EditTool::ApplyPatch)
    }

    /// The definitions for a model that changes files with `edit`.
    pub(crate) fn tools_for(edit: EditTool) -> Vec<ToolDefinition> {
        let tool = |name: &str, description: &str, properties: Value| {
            ToolDefinition::function(
                name,
                description,
                json!({"type": "object", "properties": properties}),
            )
        };
        vec![
            tool("read_file", "Reads a file.", json!({"path": {"type": "string"}})),
            tool(
                "write_file",
                "Writes a file.",
                json!({"path": {"type": "string"}, "content": {"type": "string"}}),
            ),
            tool("shell", "Runs a command.", json!({"command": {"type": "string"}})),
            tool("hang", "Never ends.", json!({})),
            ToolDefinition::freeform("note", "Takes a note.", ToolGrammar::lark("start: /.+/")),
            match edit {
                EditTool::Replace => tool(
                    "edit",
                    "Replaces text in a file.",
                    json!({
                        "path": {"type": "string"},
                        "old_string": {"type": "string"},
                        "new_string": {"type": "string"},
                    }),
                ),
                _ => ToolDefinition::freeform(
                    "apply_patch",
                    "Edits files.",
                    ToolGrammar::lark("start: /(.|\\n)+/"),
                ),
            },
        ]
    }

    /// The name and input of every call that reached `invoke`, in order.
    pub(crate) fn invoked(&self) -> Vec<(String, Value)> {
        self.invoked.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The calls whose work `cancel` was asked to stop.
    pub(crate) fn cancelled(&self) -> Vec<CallId> {
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The context of every call that the check point judged, in order.
    pub(crate) fn judged(&self) -> Vec<CallContext> {
        self.judged.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The context of every call that ran, in order.
    pub(crate) fn ran(&self) -> Vec<CallContext> {
        self.ran.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The changes that came back from quarantine, in order.
    pub(crate) fn restored(&self) -> Vec<SurfaceChange> {
        self.restored.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

/// The git change that the command `plant-hook` reports, moved to quarantine.
pub(crate) fn planted() -> SurfaceChange {
    SurfaceChange {
        path: PathBuf::from("/home/u/p/app/.git/commondir"),
        rule: "commondir_in_main_git_dir".to_owned(),
        key: Some("core.fsmonitor".to_owned()),
        quarantined: true,
        does: None,
        dir: false,
    }
}

/// The size of the file `big-<bytes>` that `read_file` reads, or `None` for another
/// path.
fn big_output(path: &str) -> Option<usize> {
    Path::new(path).file_name()?.to_str()?.strip_prefix("big-")?.parse().ok()
}

/// What `read_file` reads from a file named `big-<bytes>`: that many bytes.
pub(crate) fn big_text(bytes: usize) -> String {
    "x".repeat(bytes)
}

/// The paths of the list `key` of a shell input.
fn path_list(input: &Value, key: &str) -> Vec<String> {
    input
        .get(key)
        .and_then(Value::as_array)
        .map(|paths| paths.iter().filter_map(Value::as_str).map(str::to_owned).collect())
        .unwrap_or_default()
}

/// The key of a call in [`FakeToolbox::declared`] and [`FakeToolbox::outcomes`]: its
/// command, its path, or the text of a freeform call.
fn key(input: &Value) -> Option<String> {
    if let Value::String(text) = input {
        return Some(text.clone());
    }
    ["command", "path"]
        .iter()
        .find_map(|key| input.get(key).and_then(Value::as_str))
        .map(str::to_owned)
}

fn text_input(input: &Value, key: &str) -> Result<String, String> {
    input
        .get(key)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("the input has no {key}"))
}

#[async_trait]
impl Toolbox for FakeToolbox {
    fn definitions(&self, edit: EditTool) -> Vec<ToolDefinition> {
        FakeToolbox::tools_for(edit)
    }

    async fn requirements(&self, call: &ToolCall) -> Result<Requirements, String> {
        self.judged.lock().unwrap_or_else(PoisonError::into_inner).push(call.context.clone());
        if let Some(declared) =
            key(&call.input).and_then(|key| self.declared.lock().ok()?.get(&key).cloned())
        {
            return Ok(declared);
        }
        match call.name.as_str() {
            "read_file" => Ok(Requirements::none().with_read(text_input(&call.input, "path")?)),
            "write_file" | "edit" => {
                Ok(Requirements::none().with_write(text_input(&call.input, "path")?))
            }
            "shell" => {
                let command = text_input(&call.input, "command")?;
                let interactive = command.starts_with("sudo ");
                let mut requirements = Requirements::none().with_command(command);
                for path in path_list(&call.input, "reads") {
                    requirements = requirements.with_read(path);
                }
                for path in path_list(&call.input, "writes") {
                    requirements = requirements.with_write(path);
                }
                if interactive {
                    requirements = requirements.with_interactive();
                }
                if call.input["may_prompt"] == true {
                    requirements = requirements.with_may_prompt();
                }
                if call.input["network"] == true {
                    requirements = requirements.with_network();
                }
                if call.input["nested_shell"] == true {
                    requirements = requirements.with_nested();
                }
                if let Some(needs) = call.input.get("needs") {
                    let needs: Needs = serde_json::from_value(needs.clone())
                        .map_err(|error| format!("needs: {error}"))?;
                    requirements = requirements.with_needs(needs);
                }
                if call.input["background"] == true {
                    requirements = requirements.with_background();
                }
                if let Some(minutes) = call.input["max_minutes"].as_u64() {
                    requirements =
                        requirements.with_max_minutes(u32::try_from(minutes).unwrap_or(u32::MAX));
                }
                if call.input.get("watch").is_some() {
                    requirements = requirements.with_watch();
                }
                Ok(requirements)
            }
            "hang" | "note" => Ok(Requirements::none()),
            "apply_patch" => {
                let text = call.input.as_str().ok_or("the input is not a patch")?;
                let mut requirements = Requirements::none();
                for line in text.lines() {
                    let marks = [
                        ("*** Add File: ", false),
                        ("*** Update File: ", false),
                        ("*** Delete File: ", true),
                        ("*** Move to: ", true),
                    ];
                    for (mark, destructive) in marks {
                        if let Some(path) = line.strip_prefix(mark) {
                            requirements = requirements.with_write(path);
                            if destructive {
                                requirements = requirements.with_destructive();
                            }
                        }
                    }
                }
                Ok(requirements)
            }
            other => Err(format!("no tool is named {other:?}")),
        }
    }

    fn takes_manual_input(&self, name: &str, _input: &Value) -> bool {
        name == "shell"
    }

    async fn preview(&self, call: &ToolCall) -> Option<String> {
        (call.name == "write_file").then(|| format!("+{}", call.input["content"]))
    }

    async fn shell_cwd(&self, _conversation_id: ConversationId) -> Option<PathBuf> {
        self.shell_cwd.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    async fn busy_shell(
        &self,
        _conversation_id: ConversationId,
    ) -> Option<efr_protocol::BusyShell> {
        self.busy.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    async fn move_shell(&self, _conversation_id: ConversationId, dir: &Path) {
        self.moved.lock().unwrap_or_else(PoisonError::into_inner).push(dir.to_path_buf());
        if !self.stuck.load(Ordering::SeqCst) {
            *self.shell_cwd.lock().unwrap_or_else(PoisonError::into_inner) =
                Some(dir.to_path_buf());
        }
    }

    async fn invoke(&self, call: ToolCall, out: &mut dyn OutputSink) -> ToolOutcome {
        self.invoked
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push((call.name.clone(), call.input.clone()));
        self.ran.lock().unwrap_or_else(PoisonError::into_inner).push(call.context.clone());
        if let Some(outcome) =
            key(&call.input).and_then(|key| self.outcomes.lock().ok()?.get(&key).cloned())
        {
            return outcome;
        }
        let path = call.input.get("path").and_then(Value::as_str).unwrap_or_default();
        match call.name.as_str() {
            "read_file" => match big_output(path) {
                Some(bytes) => ToolOutcome::ok(big_text(bytes)),
                None => ToolOutcome::ok(format!("contents of {path}")),
            },
            "note" => ToolOutcome::ok(format!("noted {}", call.input.as_str().unwrap_or("?"))),
            "apply_patch" => ToolOutcome::ok("patched"),
            "edit" => ToolOutcome::ok(format!("edited {path}")),
            "write_file" => ToolOutcome::ok(format!("written {path}")),
            "shell" if call.input["background"] == true => {
                let after = std::mem::take(
                    &mut *self.notes_after_job.lock().unwrap_or_else(PoisonError::into_inner),
                );
                self.notes.lock().unwrap_or_else(PoisonError::into_inner).0.extend(after);
                let number = {
                    let mut started =
                        self.jobs_started.lock().unwrap_or_else(PoisonError::into_inner);
                    *started += 1;
                    *started
                };
                let command = call.input["command"].as_str().unwrap_or_default();
                let context = &call.context;
                let mut job = job_info(
                    context.conversation_id,
                    context.turn_id,
                    context.call_id,
                    number,
                    command,
                );
                job.launch = context.launch.clone();
                ToolOutcome::ok(format!("job j{number} started: {command}")).with_job(job)
            }
            "shell" if call.input["command"] == "ask-password" => {
                out.update("pw: ", 4);
                tokio::task::yield_now().await;
                out.input_changed(InputWait::Hidden, false);
                tokio::task::yield_now().await;
                out.update("pw: \nok\n", 8);
                out.input_changed(InputWait::None, false);
                ToolOutcome::ok("pw: \nok\n").with_exit_code(Some(0))
            }
            "shell" if call.input["command"] == "plant-hook" => {
                let summary = SandboxSummary {
                    confined: true,
                    surface_changes: vec![planted()],
                    ..SandboxSummary::default()
                };
                ToolOutcome::ok("done").with_exit_code(Some(0)).with_sandbox(Some(summary))
            }
            "shell" if call.input["command"] == "edit-files" => {
                ToolOutcome::ok("edited").with_exit_code(Some(0)).with_changes(Some(edited()))
            }
            "shell" if call.input["command"] == "relay-password" => {
                out.input_changed(InputWait::Visible, true);
                tokio::task::yield_now().await;
                out.input_changed(InputWait::None, false);
                ToolOutcome::ok("ok\n").with_exit_code(Some(0))
            }
            "shell" => {
                out.update("partial", 7);
                // NOTE: a real command takes time; yielding lets the turn see the update
                // before the outcome, as it would.
                tokio::task::yield_now().await;
                ToolOutcome::ok("done").with_exit_code(Some(0))
            }
            "hang" => {
                self.hang_started.notify_one();
                std::future::pending().await
            }
            other => ToolOutcome::error(format!("no tool is named {other:?}")),
        }
    }

    async fn cancel(&self, call: &CallContext) {
        self.cancelled.lock().unwrap_or_else(PoisonError::into_inner).push(call.call_id);
    }

    async fn restore_quarantine(
        &self,
        _call: &CallContext,
        changes: &[SurfaceChange],
    ) -> Result<(), String> {
        self.restored.lock().unwrap_or_else(PoisonError::into_inner).extend_from_slice(changes);
        Ok(())
    }

    async fn delete_cache_paths(
        &self,
        _call: &CallContext,
        paths: &[PathBuf],
    ) -> Result<CacheDeleteOutcome, String> {
        self.deleted.lock().unwrap_or_else(PoisonError::into_inner).push(paths.to_vec());
        let freed = u64::try_from(paths.len()).unwrap_or(u64::MAX).saturating_mul(1000);
        Ok(CacheDeleteOutcome { deleted: paths.to_vec(), freed_bytes: freed })
    }

    async fn turn_report(
        &self,
        _conversation_id: ConversationId,
        _turn_id: TurnId,
    ) -> Vec<ReportedFile> {
        self.report.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    async fn turn_changes(
        &self,
        _conversation_id: ConversationId,
        _turn_id: TurnId,
    ) -> TurnChanges {
        if self.hold_end.load(Ordering::SeqCst) {
            self.end_reached.notify_one();
            self.end_released.notified().await;
        }
        let mut answer = self.turn_changes.lock().unwrap_or_else(PoisonError::into_inner);
        answer.1 += 1;
        TurnChanges {
            changes: answer.0.clone(),
            undo: self.turn_undo.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            snapshots: self.snapshots.lock().unwrap_or_else(PoisonError::into_inner).clone(),
            stopped: self.turn_stopped.lock().unwrap_or_else(PoisonError::into_inner).clone(),
        }
    }

    async fn undo(&self, request: UndoRequest) -> Result<TurnUndoResult, UndoRefused> {
        self.undos.lock().unwrap_or_else(PoisonError::into_inner).push(request.clone());
        if self.hold_undo.load(Ordering::SeqCst) {
            self.undo_reached.notify_one();
            self.undo_released.notified().await;
        }
        let answer = self.undo_result.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut result = answer.ok_or(UndoRefused::Off)?;
        let applies = !request.params.dry_run && !request.params.list;
        result.conversation_id = request.conversation_id;
        result.stopped &= applies;
        result.applied = applies && !result.stopped;
        result.undo_id = applies.then_some(request.undo_id);
        Ok(result)
    }

    fn call_runs(&self, _conversation_id: ConversationId) -> bool {
        self.call_runs.load(Ordering::SeqCst)
    }

    async fn background_jobs(&self, _conversation_id: ConversationId) -> Vec<JobInfo> {
        self.background.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    async fn job_blocks_undo(
        &self,
        _conversation_id: ConversationId,
        _turn_id: Option<TurnId>,
    ) -> Option<UndoBusyReason> {
        *self.blocks_undo.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn wake_allowed(&self, _conversation_id: ConversationId) -> Result<(), u32> {
        let mut wakes = self.daemon_wakes.lock().unwrap_or_else(PoisonError::into_inner);
        wakes.1 += 1;
        wakes.0.map_or(Ok(()), Err)
    }

    async fn take_notes(&self, _conversation_id: ConversationId) -> Vec<String> {
        let mut notes = self.notes.lock().unwrap_or_else(PoisonError::into_inner);
        notes.1 += 1;
        std::mem::take(&mut notes.0)
    }
}

/// A sandbox that the probe found ready.
pub(crate) fn ready() -> SandboxStatus {
    SandboxStatus {
        available: true,
        reason: None,
        fix: None,
        landlock_abi: Some(10),
        errata: Some(0xf),
        bwrap: Some(PathBuf::from("/usr/bin/bwrap")),
        bwrap_version: Some("0.13.0".to_owned()),
        cache_mode: CacheMode::Tmp,
        network_mode: NetworkMode::None,
        warnings: Vec::new(),
        netview: false,
        netview_off: false,
        proxy: false,
        bus_proxy: false,
        bus_proxy_off: None,
    }
}

/// A resolver that answers from a table and gives `Machine` for any other directory.
#[derive(Debug, Default)]
pub(crate) struct FakeScope {
    scopes: HashMap<PathBuf, Derivation>,
}

impl FakeScope {
    pub(crate) fn with(mut self, cwd: impl Into<PathBuf>, derivation: Derivation) -> Self {
        self.scopes.insert(cwd.into(), derivation);
        self
    }
}

#[async_trait]
impl ScopeResolver for FakeScope {
    async fn resolve(&self, cwd: &Path) -> Derivation {
        self.scopes.get(cwd).cloned().unwrap_or_else(machine)
    }
}

/// The paths and ids of a test, known before the actor runs, so the test can build
/// its expected requests.
#[derive(Debug)]
pub(crate) struct Setup {
    pub(crate) dirs: TestDirs,
    pub(crate) clock: TestClock,
    pub(crate) conversation_id: ConversationId,
    pub(crate) cwd: PathBuf,
    pub(crate) config: ConversationConfig,
    pub(crate) scope: FakeScope,
    /// A registered project the engine knows, with its root.
    pub(crate) project: Option<(ProjectId, PathBuf)>,
    /// What the sandbox probe says; ready unless a test says otherwise.
    pub(crate) sandbox: SandboxStatus,
    /// The channel of the turns' drafts; a test subscribes to it to see them.
    pub(crate) drafts: broadcast::Sender<ConversationDraft>,
    /// The count of the actor's idle trims, as the daemon watches it.
    pub(crate) idle_trims: watch::Sender<u64>,
    /// The judge of an exit before the user; none unless a test gives one.
    pub(crate) judge: Option<Arc<FakeJudge>>,
    /// Where an `a` answer saves its rule; none unless a test gives one, so a question
    /// offers no rule.
    pub(crate) allow_writer: Option<Arc<FakeAllowWriter>>,
    /// Whether the user is there; present unless a test says otherwise.
    pub(crate) presence: Arc<FakePresence>,
    /// The permission engine, when a test needs another machine than the plain one of
    /// the home directory and [`project`](Self::project).
    pub(crate) engine: Option<Engine>,
    /// The store of the attachments; one that takes none unless a test gives one.
    pub(crate) attachments: Arc<dyn crate::Attachments>,
    /// The seed of the actor's generator. A restarted actor needs another one, or it
    /// would make the ids of the first actor again.
    rng_seed: u64,
}

impl Setup {
    pub(crate) fn new() -> Self {
        let dirs = TestDirs::new().expect("temporary directories");
        let clock = TestClock::new();
        let conversation_id = conversation_id();
        let cwd = dirs.create_dir("home/project").expect("working directory");
        let mut config = ConversationConfig::new(MODEL, dirs.dirs().data().join("scratch"))
            .with_system_prompt(SYSTEM)
            .with_host(HostInfo::new(Some(HOST.to_owned()), Some(OS.to_owned())));
        // NOTE: every update is sent at once unless a test asks for coalescing, so the
        // expected events do not depend on how the clock moves.
        config.update_interval = Duration::ZERO;
        Setup {
            dirs,
            clock,
            conversation_id,
            cwd,
            config,
            scope: FakeScope::default(),
            project: None,
            sandbox: ready(),
            drafts: draft_channel(),
            idle_trims: watch::channel(0).0,
            judge: None,
            allow_writer: None,
            presence: Arc::default(),
            engine: None,
            attachments: Arc::new(crate::NoAttachments),
            rng_seed: 7,
        }
    }

    pub(crate) fn home(&self) -> &Path {
        self.dirs.home()
    }

    /// The scratch directory the conversation claims, when its first prompt is
    /// `title`.
    pub(crate) fn scratch(&self, title: &str) -> PathBuf {
        let names = scratch::names(date(2026, 10, 4), &scratch::slug(title), self.conversation_id);
        self.config.scratch_root.join(&names[0])
    }

    /// The live state of a turn in `cwd` that has nothing else to say.
    pub(crate) fn live_state(&self, cwd: &Path, title: &str) -> LiveState {
        LiveState {
            cwd: cwd.to_path_buf(),
            oldpwd: None,
            last_command: None,
            last_status: None,
            recent_commands: Vec::new(),
            now: self.clock.now(),
            repo: None,
            home: self.home().to_path_buf(),
            host: Some(HOST.to_owned()),
            os: Some(OS.to_owned()),
            ssh: false,
            scratch: self.scratch(title),
            agent_cwd: None,
            moved_from: None,
            busy_shell: None,
            mode: Mode::Cautious,
            fallback: None,
            model: MODEL.to_owned(),
            effort: None,
            egress: efr_permissions::Egress::None,
            full_allowed: self.config.full_mode.allowed,
            wake: false,
            last_wake: false,
            switched_from: None,
            web: crate::web::WebPlan::Off(crate::web::WhyOff::NoSupport),
            web_fetch_limited: false,
        }
    }

    /// The newest prompt as the request carries it: the preamble, then the text.
    pub(crate) fn prompt(&self, state: &LiveState, text: &str) -> Message {
        user_prompt(state, text)
    }

    pub(crate) async fn start(self, records: Vec<Record>) -> Harness {
        self.start_with(
            records,
            ConversationStart::New { origin: Origin::Shell, tty: None, route: None },
            None,
        )
        .await
    }

    /// Starts the actor over the transcript `records`, with a store that holds the
    /// events of an earlier actor when `store` is given.
    pub(crate) async fn start_with(
        self,
        records: Vec<Record>,
        start: ConversationStart,
        store: Option<TestStore>,
    ) -> Harness {
        let transcript = Transcript::from_records(records);
        let provider = Arc::new(ReplayProvider::new(&transcript).expect("transcript").paced());
        self.start_provider(provider, start, store).await
    }

    pub(crate) async fn start_provider(
        self,
        provider: Arc<ReplayProvider>,
        start: ConversationStart,
        store: Option<TestStore>,
    ) -> Harness {
        let router = Arc::new(crate::OneProvider::new(Arc::clone(&provider) as Arc<dyn Provider>));
        self.launch(provider, router, start, store).await
    }

    /// Starts a new conversation whose model calls go to `model`, a provider that the
    /// test wrote, for requests too many to write out. The harness's replay provider has
    /// no exchanges.
    pub(crate) async fn start_model(self, model: Arc<dyn Provider>) -> Harness {
        self.start_router(Arc::new(crate::OneProvider::new(model))).await
    }

    /// Starts a new conversation whose model calls go to the providers of `router`,
    /// such as two accounts of one kind. The harness's replay provider has no
    /// exchanges.
    pub(crate) async fn start_router(self, router: Arc<dyn ProviderRouter>) -> Harness {
        let replay = ReplayProvider::new(&Transcript::from_records(Vec::new())).expect("replay");
        let start = ConversationStart::New { origin: Origin::Shell, tty: None, route: None };
        self.launch(Arc::new(replay), router, start, None).await
    }

    /// Starts the actor with the providers of `router` answering its model calls, and
    /// `replay` as the harness's provider.
    async fn launch(
        self,
        replay: Arc<ReplayProvider>,
        router: Arc<dyn ProviderRouter>,
        start: ConversationStart,
        store: Option<TestStore>,
    ) -> Harness {
        let store = match store {
            Some(store) => store,
            None => TestStore::open(self.clock.shared()).await.expect("store"),
        };
        let events = store.writer().subscribe();
        let toolbox = Arc::new(FakeToolbox::default());
        let home = Home::new(self.home()).expect("home");
        let mut locations = Locations::new(self.home()).expect("locations");
        if let Some((id, root)) = &self.project {
            locations = locations.with_project(*id, root).expect("project root");
        }
        let engine = self.engine.unwrap_or_else(|| Engine::with_defaults(locations));
        let engine = watch::channel(Arc::new(engine)).1;
        let (sandbox, sandbox_receiver) = watch::channel(self.sandbox);
        let deps = ConversationDeps {
            providers: router,
            toolbox: toolbox.clone(),
            attachments: Arc::clone(&self.attachments),
            engine,
            scope: Arc::new(self.scope),
            writer: store.writer().clone(),
            readers: store.readers().clone(),
            clock: self.clock.shared(),
            rng: Arc::new(TestRng::new(self.rng_seed)),
            home,
            sandbox: sandbox_receiver,
            judge: self.judge.clone().map(|judge| judge as Arc<dyn crate::ExitJudge>),
            presence: Arc::clone(&self.presence) as Arc<dyn crate::PresenceReader>,
            drafts: self.drafts.clone(),
            allow_writer: self
                .allow_writer
                .clone()
                .map(|writer| writer as Arc<dyn crate::AllowWriter>),
            idle_trims: self.idle_trims.clone(),
        };
        let (settings, receiver) = watch::channel(Arc::new(self.config.clone()));
        let handle =
            ConversationActor::spawn(self.conversation_id, start, Arc::new(receiver), deps);
        Harness {
            config: self.config,
            settings,
            dirs: self.dirs,
            clock: self.clock,
            store,
            toolbox,
            provider: replay,
            handle,
            events,
            conversation_id: self.conversation_id,
            cwd: self.cwd,
            next_command: 100,
            sandbox,
            judge: self.judge,
            presence: self.presence,
            idle_trims: self.idle_trims,
            attachments: self.attachments,
        }
    }
}

/// A running actor and everything around it.
#[derive(Debug)]
pub(crate) struct Harness {
    pub(crate) dirs: TestDirs,
    pub(crate) clock: TestClock,
    pub(crate) store: TestStore,
    pub(crate) toolbox: Arc<FakeToolbox>,
    pub(crate) provider: Arc<ReplayProvider>,
    pub(crate) handle: ConversationHandle,
    events: broadcast::Receiver<Committed>,
    pub(crate) conversation_id: ConversationId,
    pub(crate) cwd: PathBuf,
    config: ConversationConfig,
    /// Sends new settings, as the daemon does after a reload.
    pub(crate) settings: watch::Sender<Arc<ConversationConfig>>,
    next_command: u64,
    /// Sends a new probe result, as the daemon does after a probe.
    pub(crate) sandbox: watch::Sender<SandboxStatus>,
    /// The judge of the setup, if it had one.
    pub(crate) judge: Option<Arc<FakeJudge>>,
    /// The presence that the turns read.
    pub(crate) presence: Arc<FakePresence>,
    /// The count of the actor's idle trims.
    pub(crate) idle_trims: watch::Sender<u64>,
    /// The store of the attachments of the setup.
    attachments: Arc<dyn crate::Attachments>,
}

impl Harness {
    /// Stops this actor and starts a new one for the same conversation over the same
    /// store, as the daemon does after a restart, with a provider named `provider_id`
    /// that answers from `records`.
    pub(crate) async fn restart(self, records: Vec<Record>, provider_id: &str) -> Harness {
        let transcript = Transcript::from_records(records);
        let provider = ReplayProvider::new(&transcript)
            .expect("transcript")
            .with_id(ProviderId::new(provider_id).expect("provider id"))
            .paced();
        let provider = Arc::new(provider);
        self.restart_on(Arc::clone(&provider), provider).await
    }

    /// Stops this actor and starts a new one for the same conversation over the same
    /// store, as the daemon does after a restart, with `model` answering its model
    /// calls; see [`Setup::start_model`].
    pub(crate) async fn restart_model(self, model: Arc<dyn Provider>) -> Harness {
        let replay = ReplayProvider::new(&Transcript::from_records(Vec::new())).expect("replay");
        self.restart_on(Arc::new(replay), model).await
    }

    async fn restart_on(self, replay: Arc<ReplayProvider>, model: Arc<dyn Provider>) -> Harness {
        self.handle.shutdown().await.expect("the actor stops");
        let setup = Setup {
            dirs: self.dirs,
            clock: self.clock,
            conversation_id: self.conversation_id,
            cwd: self.cwd,
            config: self.config,
            scope: FakeScope::default(),
            project: None,
            sandbox: self.sandbox.borrow().clone(),
            drafts: draft_channel(),
            idle_trims: self.idle_trims,
            judge: self.judge,
            allow_writer: None,
            presence: self.presence,
            engine: None,
            attachments: self.attachments,
            rng_seed: 8,
        };
        let router = Arc::new(crate::OneProvider::new(model));
        let mut harness =
            setup.launch(replay, router, ConversationStart::Existing, Some(self.store)).await;
        harness.next_command = self.next_command;
        harness
    }

    /// The handle, the store, the provider and the directories, with the rest
    /// dropped.
    pub(crate) fn into_parts(
        self,
    ) -> (ConversationHandle, TestStore, Arc<ReplayProvider>, TestDirs) {
        (self.handle, self.store, self.provider, self.dirs)
    }

    /// A command id no other command of the test has.
    pub(crate) fn command_id(&mut self) -> CommandId {
        self.next_command += 1;
        CommandId::from_uuid(uuid_v7(&self.clock, &TestRng::new(self.next_command)))
    }

    /// Sends `text` from the shell in `cwd`.
    pub(crate) async fn prompt_in(&mut self, cwd: &Path, text: &str) -> PromptSendResult {
        let params = self.prompt_params(cwd, text);
        self.handle.send_prompt(params, Origin::Shell).await.expect("prompt accepted")
    }

    /// Sends `text` from the shell in the test's working directory.
    pub(crate) async fn prompt(&mut self, text: &str) -> PromptSendResult {
        let cwd = self.cwd.clone();
        self.prompt_in(&cwd, text).await
    }

    pub(crate) fn prompt_params(&mut self, cwd: &Path, text: &str) -> PromptSend {
        PromptSend {
            command_id: self.command_id(),
            conversation_id: None,
            new_conversation: false,
            text: text.to_owned(),
            context: Some(ShellContext::new(cwd)),
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
            attachments: Vec::new(),
        }
    }

    /// Sends `text` from the shell of the terminal `tty` in the test's working
    /// directory.
    pub(crate) async fn prompt_from(&mut self, tty: &str, text: &str) -> PromptSendResult {
        let cwd = self.cwd.clone();
        let mut params = self.prompt_params(&cwd, text);
        if let Some(context) = params.context.as_mut() {
            context.tty = Some(tty.to_owned());
        }
        self.handle.send_prompt(params, Origin::Shell).await.expect("prompt accepted")
    }

    /// A steer of `text` for `turn_id`. With `queue`, a late steer becomes a prompt from
    /// the shell in the test's working directory, as Enter in the input row sends it.
    pub(crate) fn steer_params(
        &mut self,
        turn_id: Option<TurnId>,
        text: &str,
        queue: bool,
    ) -> TurnSteer {
        let if_late = queue.then(|| LateSteer::Queue {
            context: Some(ShellContext::new(&self.cwd)),
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
        });
        TurnSteer {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            turn_id,
            text: text.to_owned(),
            if_late,
        }
    }

    /// An interrupt of `turn_id` that sends the steers `resend` again and withdraws the
    /// prompts of `withdraw`, as Esc in the input row sends it.
    pub(crate) fn interrupt_params(
        &mut self,
        turn_id: Option<TurnId>,
        resend: Vec<Seq>,
        withdraw: Vec<TurnId>,
    ) -> TurnInterrupt {
        TurnInterrupt {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            turn_id,
            resend_steers: resend,
            resend_as: None,
            withdraw_steers: Vec::new(),
            withdraw,
        }
    }

    /// A withdraw of the queued prompt that `target` names.
    pub(crate) fn withdraw_params(&mut self, target: WithdrawTarget) -> PromptWithdraw {
        PromptWithdraw {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            target,
        }
    }

    /// Waits until an event that `wanted` accepts is committed, and returns it.
    pub(crate) async fn wait_for(&mut self, wanted: impl Fn(&Event) -> bool) -> Event {
        loop {
            let committed = self.events.recv().await.expect("the store broadcasts");
            if let Some(envelope) = committed.events().iter().find(|e| wanted(&e.event)) {
                return envelope.event.clone();
            }
        }
    }

    /// True when the store has already sent the terminal event of `turn_id`; never
    /// waits. It takes every event that was sent so far.
    pub(crate) fn has_ended(&mut self, turn_id: TurnId) -> bool {
        let mut ended = false;
        while let Ok(committed) = self.events.try_recv() {
            ended |= committed.events().iter().any(|e| is_end(&e.event, turn_id));
        }
        ended
    }

    /// Waits until the turn `turn_id` has its terminal event.
    pub(crate) async fn wait_end(&mut self, turn_id: TurnId) -> Event {
        self.wait_for(|event| is_end(event, turn_id)).await
    }

    /// Waits until a tool call asks for approval, and returns its call id.
    pub(crate) async fn wait_approval(&mut self) -> CallId {
        match self.wait_for(|event| matches!(event, Event::ApprovalRequested { .. })).await {
            Event::ApprovalRequested { call_id, .. } => call_id,
            _ => unreachable!("wait_for returns an event it accepted"),
        }
    }

    pub(crate) async fn answer(&mut self, call_id: CallId, decision: ApprovalDecision) -> Seq {
        self.answer_from(call_id, decision, Origin::Shell).await.expect("answer accepted").seq
    }

    /// Answers `call_id` with `decision` from `origin`.
    pub(crate) async fn answer_from(
        &mut self,
        call_id: CallId,
        decision: ApprovalDecision,
        origin: Origin,
    ) -> Result<ApprovalRespondResult, ConversationError> {
        let params = ApprovalRespond {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            call_id,
            decision,
        };
        self.handle.respond_approval(params, origin).await
    }

    /// Waits until a quarantine question is asked, and returns its id.
    pub(crate) async fn wait_question(&mut self) -> QuestionId {
        match self.wait_for(|event| matches!(event, Event::SurfaceQuestionRequested { .. })).await {
            Event::SurfaceQuestionRequested { question_id, .. } => question_id,
            _ => unreachable!("wait_for returns an event it accepted"),
        }
    }

    /// Answers the quarantine question `question_id` from the shell.
    pub(crate) async fn keep(&mut self, question_id: QuestionId, keep: bool) -> Seq {
        let params = SandboxSurfaceRespond {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            question_id,
            keep,
        };
        self.handle.respond_surface(params, Origin::Shell).await.expect("answer accepted").seq
    }

    /// Waits until the model asks the user a question, and returns its id.
    pub(crate) async fn wait_user_question(&mut self) -> QuestionId {
        match self.wait_for(|event| matches!(event, Event::UserQuestionRequested { .. })).await {
            Event::UserQuestionRequested { question_id, .. } => question_id,
            _ => unreachable!("wait_for returns an event it accepted"),
        }
    }

    /// Answers the model's question `question_id` with `answer` from `origin`.
    pub(crate) async fn reply_from(
        &mut self,
        question_id: QuestionId,
        answer: QuestionReply,
        origin: Origin,
    ) -> Result<QuestionRespondResult, ConversationError> {
        let params = QuestionRespond {
            command_id: self.command_id(),
            conversation_id: self.conversation_id,
            question_id,
            answer,
        };
        self.handle.respond_question(params, origin).await
    }

    /// Answers the model's question `question_id` with `answer` from the shell.
    pub(crate) async fn reply(&mut self, question_id: QuestionId, answer: QuestionReply) -> Seq {
        self.reply_from(question_id, answer, Origin::Shell).await.expect("answer accepted").seq
    }

    /// Waits until the actor has started its idle period `count` times in all, so a move
    /// of the clock after it ends the period.
    pub(crate) async fn armed(&self, count: usize) {
        let started = || {
            let sleeps = self.clock.requested_sleeps();
            sleeps.iter().filter(|sleep| **sleep == crate::actor::IDLE_TRIM).count()
        };
        while started() < count {
            tokio::task::yield_now().await;
        }
    }

    /// Every event in the log.
    pub(crate) async fn envelopes(&self) -> Vec<EventEnvelope> {
        self.store.events().await.expect("events")
    }

    /// Every event in the log, without its envelope.
    pub(crate) async fn events(&self) -> Vec<Event> {
        self.envelopes().await.into_iter().map(|envelope| envelope.event).collect()
    }

    /// The kinds of every event in the log, in order.
    pub(crate) async fn kinds(&self) -> Vec<String> {
        self.events().await.iter().map(|event| event.kind().to_owned()).collect()
    }

    /// The call ids of the `tool_call_started` events, in order.
    pub(crate) async fn call_ids(&self) -> Vec<CallId> {
        self.events()
            .await
            .into_iter()
            .filter_map(|event| match event {
                Event::ToolCallStarted { call_id, .. } => Some(call_id),
                _ => None,
            })
            .collect()
    }

    /// Checks that the replay served every exchange and every request matched.
    pub(crate) fn finish(&self) {
        if let Err(error) = self.provider.finish() {
            panic!("the replay did not go as the transcript says: {error}");
        }
    }
}

/// True for the terminal event of `turn_id`.
fn is_end(event: &Event, turn_id: TurnId) -> bool {
    event.turn_id() == Some(turn_id)
        && matches!(
            event,
            Event::TurnCompleted { .. } | Event::TurnFailed { .. } | Event::TurnInterrupted { .. }
        )
}

/// The newest prompt as the request carries it: the preamble, then the text.
pub(crate) fn user_prompt(state: &LiveState, text: &str) -> Message {
    Message::new(
        Role::User,
        vec![
            ContentBlock::Text { text: state.render() },
            ContentBlock::Text { text: text.to_owned() },
        ],
    )
}

/// The settings of a turn whose prompt asked for none, under the harness's config.
pub(crate) fn default_settings() -> Option<EffectiveSettings> {
    Some(EffectiveSettings {
        mode: Mode::Cautious,
        model: MODEL.to_owned(),
        effort: None,
        // NOTE: the id of the harness's ReplayProvider.
        provider: Some("replay".to_owned()),
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        default_effort: None,
        mode_pick: None,
    })
}

/// The transcript record of a request.
pub(crate) fn expect_request(request: Request) -> Record {
    Record::ExpectOutbound(Outbound::ProviderRequest(
        serde_json::to_value(request).expect("a request serializes"),
    ))
}

/// The id of the conversation of every [`Setup`]: its clock starts at the same time and
/// its generator from the same seed.
pub(crate) fn conversation_id() -> ConversationId {
    ConversationId::from_uuid(uuid_v7(&TestClock::new(), &TestRng::new(1)))
}

/// `event` as the log of the conversation [`conversation_id`] holds it at `seq`.
pub(crate) fn envelope(seq: u64, event: Event) -> EventEnvelope {
    EventEnvelope {
        seq: Seq::new(seq),
        conversation_id: Some(conversation_id()),
        at: TestClock::new().now(),
        event,
    }
}

/// The tools of a request of the default config: `tools`, then `ask_user`.
pub(crate) fn offered(mut tools: Vec<ToolDefinition>) -> Vec<ToolDefinition> {
    tools.push(crate::ask::definition());
    tools
}

/// The request a turn sends with `messages`: the conversation id is its prompt cache
/// key.
pub(crate) fn request(messages: Vec<Message>) -> Request {
    let mut provider_options = Map::new();
    provider_options.insert(
        crate::turn::PROMPT_CACHE_KEY.to_owned(),
        Value::String(conversation_id().to_string()),
    );
    Request {
        model: MODEL.to_owned(),
        system: Some(SYSTEM.to_owned()),
        messages,
        tools: offered(FakeToolbox::tools()),
        hosted: Vec::new(),
        max_output_tokens: None,
        effort: None,
        side_call: false,
        output: None,
        one_shot: false,
        provider_options,
    }
}

/// The transcript record of an answer made of `events`.
pub(crate) fn answer(events: &[ProviderEvent]) -> Record {
    let body: String = events
        .iter()
        .map(|event| format!("data: {}\n\n", serde_json::to_string(event).expect("serializes")))
        .collect();
    Record::EmitInbound(Inbound::ProviderSse(body))
}

/// The transcript record of an answer that fails with the replay error `error`, such
/// as `{"kind": "unauthorized"}`.
pub(crate) fn failure(error: Value) -> Record {
    Record::EmitInbound(Inbound::ProviderSse(format!("event: error\ndata: {error}\n\n")))
}

/// A record that holds the next answer of a paced provider until the test releases it
/// with `handled_through` and the record's line.
pub(crate) fn hold() -> Record {
    Record::ClockAdvance(Duration::ZERO)
}

/// A complete text answer.
pub(crate) fn text_answer(text: &str) -> Vec<ProviderEvent> {
    vec![ProviderEvent::TextDelta { text: text.to_owned() }, done(StopReason::EndTurn, None)]
}

/// An answer that calls one tool.
pub(crate) fn tool_answer(call_id: &str, name: &str, input: &Value) -> Vec<ProviderEvent> {
    vec![
        ProviderEvent::ToolCallStart {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            freeform: false,
        },
        ProviderEvent::ToolCallEnd { call_id: call_id.to_owned(), arguments: input.to_string() },
        done(StopReason::ToolUse, None),
    ]
}

pub(crate) fn done(stop_reason: StopReason, raw: Option<Value>) -> ProviderEvent {
    ProviderEvent::Done { stop_reason, provider_raw: raw }
}

/// An answer that calls the freeform tool `name` with `text`.
pub(crate) fn freeform_answer(call_id: &str, name: &str, text: &str) -> Vec<ProviderEvent> {
    vec![
        ProviderEvent::ToolCallStart {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            freeform: true,
        },
        ProviderEvent::ToolCallEnd { call_id: call_id.to_owned(), arguments: text.to_owned() },
        done(StopReason::ToolUse, None),
    ]
}

/// The assistant message of [`freeform_answer`].
pub(crate) fn freeform_message(call_id: &str, name: &str, text: &str) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolCall {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            input: json!(text),
            freeform: true,
        }],
    )
}

/// The assistant message of [`tool_answer`].
pub(crate) fn tool_message(call_id: &str, name: &str, input: &Value) -> Message {
    Message::new(
        Role::Assistant,
        vec![ContentBlock::ToolCall {
            call_id: call_id.to_owned(),
            name: name.to_owned(),
            input: input.clone(),
            freeform: false,
        }],
    )
}

/// The user message that answers one tool call.
pub(crate) fn result_message(call_id: &str, output: &str, is_error: bool) -> Message {
    Message::new(
        Role::User,
        vec![ContentBlock::ToolResult {
            call_id: call_id.to_owned(),
            output: output.to_owned(),
            is_error,
            attachments: Vec::new(),
        }],
    )
}

/// The event of `events` that `wanted` accepts.
pub(crate) fn find(events: &[Event], wanted: impl Fn(&Event) -> bool) -> Event {
    events.iter().find(|event| wanted(event)).cloned().expect("the event is in the log")
}

/// A model that answers every request at once and keeps it, for a test whose requests
/// are too many to write out. A summary request (a side call) gets [`SUMMARY`]. A prompt
/// whose text starts with `read ` gets one `read_file` call of the rest first. Every
/// other request gets `words` text deltas, each one event in the log, and a `done` with
/// provider items that name the answer, so a request that sends them back sends them
/// as they came.
#[derive(Debug)]
pub(crate) struct Recorder {
    id: ProviderId,
    words: usize,
    requests: Mutex<Vec<Request>>,
}

impl Recorder {
    pub(crate) fn new(words: usize) -> Arc<Self> {
        let id = ProviderId::new("replay").expect("provider id");
        Arc::new(Recorder { id, words, requests: Mutex::new(Vec::new()) })
    }

    /// Every request so far, in order.
    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// The answer to `request`, the `number`th one.
    fn answer(&self, request: &Request, number: usize) -> Vec<ProviderEvent> {
        if request.side_call {
            return text_answer(SUMMARY);
        }
        let asked = request.messages.last().and_then(|message| match message.content.last() {
            Some(ContentBlock::Text { text }) if message.role == Role::User => {
                text.strip_prefix("read ").map(str::to_owned)
            }
            _ => None,
        });
        if let Some(path) = asked {
            return tool_answer(&format!("call_{number}"), "read_file", &json!({ "path": path }));
        }
        let mut events: Vec<ProviderEvent> = (0..self.words)
            .map(|word| ProviderEvent::TextDelta { text: format!("w{word} ") })
            .collect();
        events.push(done(StopReason::EndTurn, Some(json!([{ "id": format!("msg_{number}") }]))));
        events
    }
}

#[async_trait]
impl Provider for Recorder {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    async fn stream(&self, request: Request) -> Result<ProviderStream, ProviderError> {
        let mut requests = self.requests.lock().unwrap_or_else(PoisonError::into_inner);
        let events = self.answer(&request, requests.len());
        requests.push(request);
        Ok(Box::pin(futures::stream::iter(events.into_iter().map(Ok))))
    }
}

// Compaction: a model with a small window, big prompts and big reads.

/// The window of the test model: the trigger is at 76000 tokens, the hard cap at 95000.
pub(crate) const WINDOW: u64 = 100_000;
pub(crate) const TRIGGER: u64 = 76_000;
pub(crate) const HARD_CAP: u64 = 95_000;

/// The bytes of a big prompt: about 28000 tokens, so two of them stay below the
/// trigger and pass the tail's budget.
pub(crate) const PROMPT_BYTES: usize = 112_000;

pub(crate) const SUMMARY: &str = "## Task and state\nRead the big files.\n\n## Decisions\nNone.";
pub(crate) const SUMMARY_2: &str =
    "## Task and state\nRead the big files again.\n\n## Decisions\nNone.";
pub(crate) const AGENTS: &str = "Keep answers short.\n";

/// A setup whose model has a window of [`WINDOW`] tokens, with a history that holds
/// every turn and an `AGENTS.md` in the working directory.
pub(crate) fn compacting() -> Setup {
    let mut setup = Setup::new();
    setup.config.models = vec![ModelInfo {
        id: MODEL.to_owned(),
        provider: None,
        efforts: Vec::new(),
        default_effort: None,
        default: true,
        source: ModelSource::Builtin,
        context_window: Some(WINDOW),
        max_context_window: None,
        prefer_websockets: false,
        legacy: false,
    }];
    setup.config.history = HistoryLimits::new(4096, 64 * 1024 * 1024);
    std::fs::write(setup.cwd.join("AGENTS.md"), AGENTS).expect("AGENTS.md");
    setup
}

/// A prompt of [`PROMPT_BYTES`] bytes whose first line is `title`.
pub(crate) fn big_prompt(title: &str) -> String {
    format!("{title}\n{}", big_text(PROMPT_BYTES))
}

/// The fresh context block that a compaction in the test's working directory reads.
pub(crate) fn fresh(setup: &Setup) -> Message {
    let facts = FreshFacts {
        cwd: setup.cwd.clone(),
        agents: vec![(setup.cwd.join("AGENTS.md"), AGENTS.to_owned())],
        ..FreshFacts::default()
    };
    Message::user(facts.render())
}

/// The input of a `read_file` call of a file of `bytes` bytes.
pub(crate) fn big_file(setup: &Setup, bytes: usize) -> Value {
    json!({ "path": setup.home().join(format!("big-{bytes}")) })
}

/// The summary request after `messages`, as the turn sends it.
pub(crate) fn summary(messages: Vec<Message>) -> Request {
    summary_request(&request(Vec::new()), messages, None, LeftOut::default())
}

/// The summary request after `messages`, which leave out `dropped` of the oldest
/// messages and `turns` earlier turns of the history, as the turn sends it.
pub(crate) fn summary_without(messages: Vec<Message>, turns: u32, dropped: u32) -> Request {
    summary_request(&request(Vec::new()), messages, None, LeftOut { turns, messages: dropped })
}

/// The two big turns that every test starts with, and the messages that later
/// requests carry for them.
pub(crate) fn two_big_turns(setup: &Setup) -> (Vec<Record>, Vec<Message>) {
    let state = setup.live_state(&setup.cwd, "one");
    let (one, two) = (big_prompt("one"), big_prompt("two"));
    let records = vec![
        expect_request(request(vec![setup.prompt(&state, &one)])),
        answer(&text_answer("ok 1")),
        expect_request(request(vec![
            setup.prompt(&state, &one),
            Message::assistant("ok 1"),
            setup.prompt(&state, &two),
        ])),
        answer(&text_answer("ok 2")),
    ];
    let history = vec![
        setup.prompt(&state, &one),
        Message::assistant("ok 1"),
        setup.prompt(&state, &two),
        Message::assistant("ok 2"),
    ];
    (records, history)
}

pub(crate) async fn run_two_big_turns(h: &mut Harness) -> (TurnId, TurnId) {
    let one = h.prompt(&big_prompt("one")).await.turn_id;
    h.wait_end(one).await;
    let two = h.prompt(&big_prompt("two")).await.turn_id;
    h.wait_end(two).await;
    (one, two)
}

/// The compactions in the log, oldest first.
pub(crate) async fn compactions(h: &Harness) -> Vec<Compaction> {
    h.events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ConversationCompacted(compaction) => Some(compaction),
            _ => None,
        })
        .collect()
}
