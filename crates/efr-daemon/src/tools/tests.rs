use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use efr_config::{Settings, SudoCache};
use efr_conversation::{CallContext, ToolCall, Toolbox as _};
use efr_permissions::{
    Action, CommandPattern, ConversationPolicy, DecisionInput, Effect, Engine, Locations,
    Requirements, Resource, Rule,
};
use efr_protocol::{
    ApprovedBy, BusyShell, CallId, ChangeKind, ConversationId, InputWait, Launch, Mode, NeedView,
    Needs, Origin, ProjectId, Scope, TurnId,
};
use efr_provider::EditTool;
use efr_scope::Home;
use efr_shell::{ShellConfig, ShellDeps, ShellSessions};
use efr_test_support::{TestClock, TestRng};
use efr_tools::{ToolError, ToolRequirements, ToolResult};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::connections::{Answers, Connections};
use crate::reload::Reloads;
use crate::screens::ScreenBackend;
use crate::testing::NoHolder;
use crate::tools::{
    DaemonToolbox, SettingsTool, busy_shell, declared_names, definition, for_model, made_dir_note,
    outcome, permission_requirements, registry, unmade_note, unmakes,
};

pub(super) fn toolbox(home: &Path) -> DaemonToolbox {
    toolbox_with(home, Settings::default()).0
}

pub(super) fn toolbox_with(
    home: &Path,
    settings: Settings,
) -> (DaemonToolbox, tokio::sync::watch::Sender<Arc<Settings>>) {
    let (sender, receiver) = tokio::sync::watch::channel(Arc::new(settings));
    let clock = TestClock::new();
    let mut config = ShellConfig::new(home.join("zsh"), BTreeMap::new());
    config.program = Some(PathBuf::from("/bin/sh"));
    let deps = ShellDeps::new(
        Arc::new(NoHolder),
        ScreenBackend::Vt100.factory(),
        clock.shared(),
        Arc::new(TestRng::new(1)),
    );
    let shells = ShellSessions::new(config, deps).unwrap();
    let registry = registry(&shells).unwrap();
    let engine = Engine::with_defaults(Locations::new(home).unwrap());
    let (_, engine) = tokio::sync::watch::channel(Arc::new(engine));
    let (reloads, _) = Reloads::new();
    let settings_tool = SettingsTool::new(
        &home.join(".config").join("efr"),
        receiver.clone(),
        engine,
        reloads,
        crate::testing::builtin_catalogs(),
    );
    let toolbox = DaemonToolbox::new(
        registry,
        shells,
        Home::new(home).unwrap(),
        clock.shared(),
        Arc::new(Connections::default()),
        receiver,
        settings_tool,
    );
    (toolbox, sender)
}

#[test]
fn each_call_reads_the_sudo_cache_from_the_latest_settings() {
    let home = tempfile::tempdir().unwrap();
    let (toolbox, settings) = toolbox_with(home.path(), Settings::default());
    let call = call("shell", json!({"command": "sudo true"}), home.path());

    let kept = toolbox.context(&call.context).forget_credentials;
    let mut per_call = Settings::default();
    per_call.shell.sudo_cache = SudoCache::PerCall;
    settings.send_replace(Arc::new(per_call));
    let forgotten = toolbox.context(&call.context).forget_credentials;

    assert!(!kept, "keep leaves the cache to sudo");
    assert!(forgotten, "per_call reaches the next call");
}

#[test]
fn full_forces_sudo_per_call() {
    let home = tempfile::tempdir().unwrap();
    let mut keep = Settings::default();
    keep.shell.sudo_cache = SudoCache::Keep;
    let (toolbox, _settings) = toolbox_with(home.path(), keep);
    let mut call = call("shell", json!({"command": "sudo true"}), home.path());

    let forgets = |toolbox: &DaemonToolbox, call: &ToolCall| {
        let context = toolbox.context(&call.context);
        (context.forget_credentials, context.forget_before)
    };
    let auto = {
        call.context = call.context.clone().with_mode(Mode::Auto);
        forgets(&toolbox, &call)
    };
    let auto_outside = {
        call.context = call.context.clone().with_launch(Launch::Unsandboxed);
        forgets(&toolbox, &call)
    };
    call.context = call.context.clone().with_mode(Mode::Full).with_launch(Launch::Direct);
    let full = forgets(&toolbox, &call);

    assert_eq!(auto, (false, false), "a contained auto call cannot use sudo anyway");
    // NOTE: the password that the user typed for one line outside the sandbox approves
    // that line only.
    assert_eq!(auto_outside, (true, true), "an auto call outside forgets before and after");
    assert_eq!(full, (true, true), "a full call forgets before and after its line");
}

#[test]
fn only_a_call_that_may_wait_gets_the_interactive_limit_of_the_latest_settings() {
    let home = tempfile::tempdir().unwrap();
    let (toolbox, settings) = toolbox_with(home.path(), Settings::default());
    let call = call("shell", json!({"command": "sudo pacman -Syu"}), home.path());
    let approved = call.context.clone().with_may_wait(true);

    assert_eq!(toolbox.context(&call.context).interactive_limit, None);
    assert_eq!(toolbox.context(&approved).interactive_limit, Some(Duration::from_secs(3600)));
    let mut shorter = Settings::default();
    shorter.shell.interactive_timeout_minutes = 5;
    settings.send_replace(Arc::new(shorter));
    assert_eq!(
        toolbox.context(&approved).interactive_limit,
        Some(Duration::from_secs(300)),
        "a change reaches the next call"
    );
}

#[test]
fn every_call_gets_the_input_limit_of_the_latest_settings_and_its_approver() {
    let home = tempfile::tempdir().unwrap();
    let (toolbox, settings) = toolbox_with(home.path(), Settings::default());
    let call = call("shell", json!({"command": "rsync -a src/ h:dst/"}), home.path());
    let approved = call.context.clone().with_approval(true, Some(ApprovedBy::You));

    let plain = toolbox.context(&call.context);
    assert_eq!(
        plain.input_limit,
        Some(Duration::from_secs(3600)),
        "also for a call that may not wait"
    );
    assert_eq!(plain.approved_by, None);
    assert_eq!(toolbox.context(&approved).approved_by, Some(ApprovedBy::You));
    let mut shorter = Settings::default();
    shorter.shell.interactive_timeout_minutes = 5;
    settings.send_replace(Arc::new(shorter));
    assert_eq!(
        toolbox.context(&approved).input_limit,
        Some(Duration::from_secs(300)),
        "a change reaches the next call"
    );
}

/// efrd removes the targets that it made for a call only when the call ended and
/// failed, and no process of it can still hold them (efr's r017 plan, 5.2).
#[test]
fn only_a_failed_call_that_ended_cleanly_removes_the_targets_that_efrd_made() {
    let ran = || Some(efr_protocol::SandboxSummary::default());
    let failed =
        ToolResult::error("mkdir: File exists").with_exit_code(Some(1)).with_sandbox(ran());
    assert!(unmakes(&failed));
    assert!(unmakes(&ToolResult::error("no start").with_sandbox_failed(true)));
    // A good call keeps what it wanted, such as `mkdir -p` on the directory that efrd made.
    assert!(!unmakes(&ToolResult::ok("").with_exit_code(Some(0)).with_sandbox(ran())));
    // A process that the launcher could not end can still hold the file.
    assert!(!unmakes(&failed.clone().with_shell_tainted(true)));
    // A launcher that wrote no result may still run its command.
    assert!(!unmakes(&failed.clone().with_sandbox(None)));
    assert!(!unmakes(&failed.with_sandbox(None).with_left_running(true)));
}

#[test]
fn the_note_of_a_removed_file_names_it_from_the_home_directory() {
    let note = unmade_note(Path::new("/home/u/out"), Path::new("/home/u"));
    assert_eq!(
        note,
        "[efr: removed the empty file ~/out that efr made for needs.write; when the command \
         makes a directory there, end the word with / and use mkdir -p, because efr makes \
         the directory before the command runs.]"
    );
    let note = made_dir_note(Path::new("/home/u/out"), Path::new("/home/u"));
    assert_eq!(
        note,
        "[efr: made the directory ~/out for needs.write before the command ran, so a mkdir \
         of it without -p fails; the directory stays.]"
    );
}

#[test]
fn a_result_whose_command_goes_on_says_so_and_a_command_left_running_has_a_wire_form() {
    let left = ToolResult::error("timed out").with_left_running(true);
    assert!(outcome(left).left_running);
    assert!(!outcome(ToolResult::ok("done")).left_running);

    let call = CallId::from_uuid(uuid::Uuid::from_u128(9));
    let since = jiff::Timestamp::from_second(1_800_000_000).unwrap();
    let running = efr_shell::LeftRunning {
        call: Some(call),
        command: "rsync -a h:src/ dst/".to_owned(),
        since,
        contained: false,
        input: InputWait::Hidden,
        looks_secret: false,
        prompt: "u@h's password: ".to_owned(),
        approved_by: Some(ApprovedBy::You),
    };
    assert_eq!(
        busy_shell(running.clone()),
        Some(BusyShell {
            call_id: call,
            command: "rsync -a h:src/ dst/".to_owned(),
            since,
            contained: false,
            input: InputWait::Hidden,
            looks_secret: false,
            prompt: "u@h's password: ".to_owned(),
            approved_by: Some(ApprovedBy::You),
        })
    );
    // No client can answer or stop a command that no call left.
    assert_eq!(busy_shell(efr_shell::LeftRunning { call: None, ..running }), None);
}

pub(super) fn call(name: &str, input: serde_json::Value, cwd: &Path) -> ToolCall {
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let context = CallContext::new(
        ConversationId::from_uuid(id(1)),
        TurnId::from_uuid(id(2)),
        CallId::from_uuid(id(3)),
        cwd,
        cwd.join("scratch"),
    );
    ToolCall::new(name, input, context)
}

#[test]
fn a_freeform_spec_becomes_a_freeform_definition_with_the_same_function_form() {
    // NOTE: the two crates name the member of the function form each on their own,
    // because neither depends on the other.
    assert_eq!(efr_tools::FREEFORM_INPUT, efr_provider::FREEFORM_INPUT);
    let grammar = efr_tools::ToolGrammar::Lark("start: LF".to_owned());
    let spec = efr_tools::ToolSpec::freeform("apply_patch", "Edits files.", grammar);
    let defined = definition(spec.clone());
    assert_eq!(defined.grammar, Some(efr_provider::ToolGrammar::lark("start: LF")));
    assert_eq!(defined.input_schema, spec.input_schema);
    assert_eq!(
        defined,
        efr_provider::ToolDefinition::freeform(
            "apply_patch",
            "Edits files.",
            efr_provider::ToolGrammar::lark("start: LF"),
        )
    );
}

#[test]
fn the_model_is_offered_the_shell_the_file_tools_and_the_settings() {
    let home = tempfile::tempdir().unwrap();
    let definitions = toolbox(home.path()).definitions(EditTool::ApplyPatch);

    let names: Vec<&str> = definitions.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(
        names,
        ["shell", "read_file", "write_file", "apply_patch", "settings", "jobs", "job_stop"]
    );
    assert!(definitions.iter().all(|tool| tool.input_schema["type"] == "object"));
    let patch = &definitions[3];
    assert_eq!(patch.grammar, Some(efr_provider::ToolGrammar::lark(apply_patch_grammar())));
}

#[test]
fn a_model_that_replaces_text_is_offered_edit_in_place_of_apply_patch() {
    let home = tempfile::tempdir().unwrap();
    let definitions = toolbox(home.path()).definitions(EditTool::Replace);

    let names: Vec<&str> = definitions.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(names, ["shell", "read_file", "write_file", "edit", "settings", "jobs", "job_stop"]);
    let edit = &definitions[3];
    assert_eq!(edit.grammar, None, "edit is a function tool");
    assert_eq!(edit.input_schema["required"], json!(["path", "old_string", "new_string"]));
}

#[tokio::test]
async fn a_call_of_the_edit_tool_that_the_request_did_not_offer_is_refused() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());
    let patch = "*** Begin Patch\n*** Delete File: old.rs\n*** End Patch\n";
    let mut patched = call("apply_patch", json!(patch), home.path());
    patched.context = patched.context.with_edit_tool(EditTool::Replace);
    let edited =
        call("edit", json!({"path": "a.rs", "old_string": "a", "new_string": "b"}), home.path());

    let refused = toolbox.requirements(&patched).await;
    let other = toolbox.requirements(&edited).await;

    assert_eq!(
        refused,
        Err("This model has no apply_patch tool, and the call did not run. Use the edit tool \
             to change a file."
            .to_owned())
    );
    assert_eq!(
        other,
        Err("This model has no edit tool, and the call did not run. Use the apply_patch tool \
             to change a file."
            .to_owned())
    );
}

#[tokio::test]
async fn an_edit_declares_its_path_as_a_write_and_is_never_destructive() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());
    let mut edit =
        call("edit", json!({"path": "a.rs", "old_string": "a", "new_string": "b"}), home.path());
    edit.context = edit.context.with_edit_tool(EditTool::Replace);

    let requirements = toolbox.requirements(&edit).await;

    assert_eq!(requirements, Ok(Requirements::none().with_write(home.path().join("a.rs"))));
}

/// The grammar that `apply_patch` sends, as its spec gives it.
fn apply_patch_grammar() -> String {
    use efr_tools::Tool as _;
    match efr_tools::ApplyPatchTool.spec().grammar {
        Some(efr_tools::ToolGrammar::Lark(grammar)) => grammar,
        None => panic!("apply_patch is a freeform tool"),
    }
}

#[tokio::test]
async fn a_patch_declares_every_path_as_a_write_and_a_delete_as_destructive() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());
    let text = "*** Begin Patch\n*** Delete File: old.rs\n*** End Patch\n";

    let requirements = toolbox.requirements(&call("apply_patch", json!(text), home.path())).await;

    assert_eq!(
        requirements,
        Ok(Requirements::none().with_write(home.path().join("old.rs")).with_destructive())
    );
}

#[tokio::test]
async fn a_read_declares_its_resolved_path_for_reading() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());

    let requirements =
        toolbox.requirements(&call("read_file", json!({"path": "notes.txt"}), home.path())).await;

    assert_eq!(requirements, Ok(Requirements::none().with_read(home.path().join("notes.txt"))));
}

#[tokio::test]
async fn a_shell_call_declares_its_command_line() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());

    let requirements = toolbox
        .requirements(&call("shell", json!({"command": "ls -la"}), home.path()))
        .await
        .unwrap();

    assert_eq!(requirements.command.as_deref(), Some("ls -la"));
}

#[tokio::test]
async fn an_unknown_tool_is_text_for_the_model() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());

    let requirements = toolbox.requirements(&call("rm_rf", json!({}), home.path())).await;

    assert!(requirements.unwrap_err().contains("rm_rf"));
}

#[tokio::test]
async fn a_call_for_the_sandbox_never_runs_in_the_hidden_shell() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());
    for launch in [Launch::contained(), Launch::Unsandboxed] {
        let mut call = call("shell", json!({"command": "touch made"}), home.path());
        call.context = call.context.with_launch(launch);
        let mut sink = |_: &str, _: u64| {};

        let outcome = toolbox.invoke(call, &mut sink).await;

        assert!(outcome.is_error, "{outcome:?}");
        assert_eq!(outcome.output, crate::tools::SANDBOX_NOT_STARTED);
        assert!(!home.path().join("made").exists());
    }
}

#[tokio::test]
async fn a_read_runs_and_answers_with_the_file() {
    let home = tempfile::tempdir().unwrap();
    std::fs::write(home.path().join("notes.txt"), "hello\n").unwrap();
    let toolbox = toolbox(home.path());
    let mut updates = Vec::new();
    let mut sink = |tail: &str, bytes: u64| updates.push((tail.to_owned(), bytes));

    let outcome = toolbox
        .invoke(call("read_file", json!({"path": "notes.txt"}), home.path()), &mut sink)
        .await;

    assert!(!outcome.is_error, "{outcome:?}");
    assert!(outcome.output.contains("hello"), "{outcome:?}");
}

#[tokio::test]
async fn a_write_is_previewed_as_a_diff_of_the_file() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    std::fs::write(home.join(".zshrc"), "alias ll='ls -l'\n").unwrap();
    let toolbox = toolbox(&home);
    let write = call(
        "write_file",
        json!({"path": "~/.zshrc", "content": "alias ll='ls -l'\nalias la='ls -a'\n"}),
        &home,
    );

    let preview = toolbox.preview(&write).await.unwrap();

    let path = home.join(".zshrc");
    assert_eq!(
        preview,
        format!(
            "--- a{0}\n+++ b{0}\n@@ -1,1 +1,2 @@\n alias ll='ls -l'\n+alias la='ls -a'\n",
            path.display()
        )
    );
    let read = call("read_file", json!({"path": "~/.zshrc"}), &home);
    assert_eq!(toolbox.preview(&read).await, None, "only a write has a preview");
}

#[test]
fn every_declared_requirement_is_copied() {
    let declared = ToolRequirements::none()
        .with_read("/etc/hosts")
        .with_read_tree("/var/log")
        .with_write("/tmp/out")
        .with_command("make")
        .with_command_dir("/srv/app")
        .with_network(true)
        .with_interactive(true)
        .with_destructive(true)
        .with_background(true)
        .with_max_minutes(Some(90))
        .with_watch(true);

    assert_eq!(
        permission_requirements(declared),
        Requirements::none()
            .with_read("/etc/hosts")
            .with_read_tree("/var/log")
            .with_write("/tmp/out")
            .with_command("make")
            .with_command_dir("/srv/app")
            .with_network()
            .with_interactive()
            .with_destructive()
            .with_background()
            .with_max_minutes(90)
            .with_watch()
    );
}

/// A job table on a store in memory, for the toolbox's own checks.
async fn job_table(home: &Path) -> (crate::jobs::JobTable, efr_test_support::TestStore) {
    let clock = TestClock::new();
    let store = efr_test_support::TestStore::open(clock.shared()).await.unwrap();
    let dirs = efr_stdx::paths::Dirs::new(
        home.join("config"),
        home.join("data"),
        home.join("state"),
        home.join("runtime"),
    )
    .unwrap();
    let (table, _) = crate::jobs::JobTable::new(crate::jobs::JobParts {
        clock: clock.shared(),
        writer: store.writer().clone(),
        readers: store.readers().clone(),
        dirs,
        launcher: home.join("efr-sbx"),
        spawn_env: crate::jobs::SpawnEnv::default(),
        full: crate::full::FullTurns::default(),
        host_ports: Arc::new(crate::sandbox::seams::TestHostPorts::new()),
        cgroups: crate::jobs::cgroup::Cgroups::off(crate::jobs::cgroup::NOT_A_UNIT),
    });
    (table, store)
}

/// A job starts in every mode: outside `auto` the call reaches the engine with its
/// background mark, and the engine asks the user before the job starts. Only a toolbox
/// with no job table, or `jobs.enabled = false`, refuses it here.
#[tokio::test]
async fn background_outside_auto_reaches_the_engine() {
    let home = tempfile::tempdir().unwrap();
    let job = json!({"command": "npm run dev", "background": true, "max_minutes": 30});

    let without = toolbox(home.path());
    let refused = without.requirements(&call("shell", job.clone(), home.path())).await;
    assert_eq!(refused, Err(super::job_tools::NOT_READY.to_owned()));

    let (table, _store) = job_table(home.path()).await;
    let toolbox = toolbox(home.path()).with_jobs(table.clone(), None);
    let mut cautious = call("shell", job.clone(), home.path());
    cautious.context.mode = Mode::Cautious;
    let requirements = toolbox.requirements(&cautious).await.unwrap();
    assert!(requirements.background, "the engine reads the mark");
    assert_eq!(requirements.max_minutes, Some(30));
    assert_eq!(requirements.command.as_deref(), Some("npm run dev"));

    let mut settings = Settings::default();
    settings.jobs.enabled = false;
    let off = toolbox_with(home.path(), settings).0.with_jobs(table, None);
    let refused = off.requirements(&call("shell", job, home.path())).await.unwrap_err();
    assert_eq!(refused, super::job_tools::JOBS_OFF);

    // NOTE: the rules of the job members refuse first.
    let early = json!({"command": "make", "background": true, "timeout_seconds": 5});
    let rule = toolbox.requirements(&call("shell", early, home.path())).await.unwrap_err();
    assert!(rule.contains("timeout_seconds"), "{rule}");
    let alone = json!({"command": "make", "max_minutes": 5});
    let rule = toolbox.requirements(&call("shell", alone, home.path())).await.unwrap_err();
    assert!(rule.contains("needs background: true"), "{rule}");
    let foreground = json!({"command": "ls", "background": false});
    assert!(toolbox.requirements(&call("shell", foreground, home.path())).await.is_ok());
}

/// The question and the record name the limit that the job gets: the default when the
/// call names none, and `jobs.max_minutes` when it asks for more.
#[tokio::test]
async fn background_requirements_name_the_job_limit() {
    let home = tempfile::tempdir().unwrap();
    let (table, _store) = job_table(home.path()).await;
    let mut settings = Settings::default();
    settings.jobs.default_minutes = 45;
    settings.jobs.max_minutes = 120;
    let toolbox = toolbox_with(home.path(), settings).0.with_jobs(table, None);

    let minutes = |input: serde_json::Value| {
        let call = call("shell", input, home.path());
        let toolbox = &toolbox;
        async move { toolbox.requirements(&call).await.unwrap().max_minutes }
    };
    assert_eq!(minutes(json!({"command": "make", "background": true})).await, Some(45));
    let asked = json!({"command": "make", "background": true, "max_minutes": 30});
    assert_eq!(minutes(asked).await, Some(30));
    let over = json!({"command": "make", "background": true, "max_minutes": 600});
    assert_eq!(minutes(over).await, Some(120));
    assert_eq!(minutes(json!({"command": "make"})).await, None);
}

#[test]
fn job_minutes_take_the_default_and_the_most() {
    let settings = efr_config::JobsSettings::default();
    assert_eq!(super::job_tools::job_minutes(None, &settings), (60, false));
    assert_eq!(super::job_tools::job_minutes(Some(30), &settings), (30, false));
    assert_eq!(super::job_tools::job_minutes(Some(480), &settings), (480, false));
    assert_eq!(super::job_tools::job_minutes(Some(1440), &settings), (480, true));
}

#[tokio::test]
async fn a_shell_call_resolves_relative_paths_where_the_hidden_shell_is() {
    let home = tempfile::tempdir().unwrap();
    let toolbox = toolbox(home.path());
    let mut shell_call = call("shell", json!({"command": "cat notes.txt"}), home.path());
    shell_call.context = shell_call.context.with_shell_cwd(Some(PathBuf::from("/var/log")));

    let requirements = toolbox.requirements(&shell_call).await.unwrap();

    assert_eq!(requirements.paths, Requirements::none().with_read("/var/log/notes.txt").paths);
}

#[tokio::test]
async fn a_shell_call_through_a_link_into_the_secrets_declares_and_meets_the_secret() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    let cwd = home.join("p/app");
    std::fs::create_dir_all(&cwd).unwrap();
    std::fs::create_dir(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "key").unwrap();
    std::os::unix::fs::symlink(home.join(".ssh/id_ed25519"), cwd.join("notes")).unwrap();
    std::os::unix::fs::symlink(home.join(".ssh"), cwd.join("keys")).unwrap();
    let toolbox = toolbox(&home);
    let engine =
        Engine::with_rules(Locations::new(&home).unwrap(), Settings::default().permissions.rules);

    let cat = call("shell", json!({"command": "cat notes"}), &cwd);
    let requirements = toolbox.requirements(&cat).await.unwrap();
    assert_eq!(
        requirements.paths,
        Requirements::none()
            .with_read(cwd.join("notes"))
            .with_read(home.join(".ssh/id_ed25519"))
            .paths
    );

    for (command, expected) in [
        ("cat notes", Effect::Deny),
        ("rg TOKEN keys", Effect::Deny),
        ("ls keys/", Effect::Deny),
        ("cat README.md", Effect::Allow),
    ] {
        let shell_call = call("shell", json!({ "command": command }), &cwd);
        let input = DecisionInput {
            requirements: toolbox.requirements(&shell_call).await.unwrap(),
            scope: Scope::Machine,
            origin: Origin::Shell,
            mode: Mode::Cautious,
            conversation_policy: ConversationPolicy::new(home.join(".local/share/efr/scratch/x")),
        };
        assert_eq!(engine.decide(&input).effect(), expected, "{command:?}");
    }
}

#[tokio::test]
async fn shell_writes_into_efrs_config_are_denied_through_links_too_but_in_full() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    let cwd = home.join("p/app");
    let config = home.join(".config/efr");
    let dotfiles = home.join("dotfiles/efr");
    for dir in [&cwd, &config, &dotfiles] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(dotfiles.join("config.toml"), "").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("config.toml"), config.join("config.toml")).unwrap();
    std::os::unix::fs::symlink(&config, cwd.join("cfg")).unwrap();
    let toolbox = toolbox(&home);
    let engine = crate::engine::build(
        &Home::new(&home).unwrap(),
        &home.join(".local/share/efr/secrets"),
        &crate::engine::protected_config(&config),
        &Settings::default(),
        &efr_scope::Registry::empty(),
        &crate::engine::SandboxFacts::default(),
        crate::engine::Probed::default(),
    )
    .unwrap();

    for (command, expected) in [
        ("cp notes ~/.config/efr/config.toml", Effect::Deny),
        ("ln -sf ~/p/app/x ~/.config/efr/config.toml", Effect::Deny),
        // An option after the destination does not make its value the destination.
        ("cp notes ~/.config/efr/config.toml -S x", Effect::Deny),
        ("cp notes ~/.config/efr/config.toml --suffix x", Effect::Deny),
        ("ln -sf ~/p/app/x ~/.config/efr/config.toml --suffix x", Effect::Deny),
        ("rm ~/dotfiles/efr/config.toml", Effect::Deny),
        ("mv x ~/.config/efr/projects.toml", Effect::Deny),
        ("echo x > ~/.config/efr/config.toml", Effect::Deny),
        // Through the link in the project, and through the link in the config.
        ("echo x > cfg/config.toml", Effect::Deny),
        ("tee cfg/new.toml", Effect::Deny),
        // A hard link writes the same file under a new name.
        ("ln ~/.config/efr/config.toml x", Effect::Deny),
        ("cp -l ~/.config/efr/config.toml x", Effect::Deny),
        // A link that the same line makes cannot be resolved before the line runs.
        ("ln -s ~/.config/efr c && cp notes c/config.toml", Effect::Ask),
        // Reading stays free.
        ("cat ~/.config/efr/config.toml", Effect::Allow),
        ("cat cfg/config.toml", Effect::Allow),
    ] {
        let shell_call = call("shell", json!({ "command": command }), &cwd);
        for mode in Mode::ALL {
            let input = DecisionInput {
                requirements: toolbox.requirements(&shell_call).await.unwrap(),
                scope: Scope::Machine,
                origin: Origin::Shell,
                mode,
                conversation_policy: ConversationPolicy::new(home.join("scratch")),
            };
            let effect = engine.decide(&input).effect();
            let expected = match (expected, mode) {
                (Effect::Allow, Mode::Manual) => Effect::Ask,
                // NOTE: auto runs every line in its sandbox, and reads no write from the
                // line (efr's r014 plan): the sandbox holds the write below the link.
                (Effect::Allow | Effect::Ask, Mode::Auto) => Effect::Contain,
                // NOTE: full mode has no floor on efr's own files (efr's r017 plan, D5);
                // the config hold keeps a change that loosens.
                (_, Mode::Full) => Effect::Allow,
                _ => expected,
            };
            assert_eq!(effect, expected, "{command:?} in {mode}");
        }
    }
}

#[tokio::test]
async fn the_settings_tool_asks_while_write_file_and_the_shell_stay_denied_but_in_full() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    let config = home.join(".config/efr");
    let dotfiles = home.join("dotfiles/efr");
    for dir in [&config, &dotfiles] {
        std::fs::create_dir_all(dir).unwrap();
    }
    std::fs::write(dotfiles.join("config.toml"), "[model]\nname = \"gpt-5.5\"\n").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("config.toml"), config.join("config.toml")).unwrap();
    let toolbox = toolbox(&home);
    // NOTE: a user rule that allows every write changes none of the three answers.
    let mut settings = Settings::default();
    settings.permissions.rules =
        efr_permissions::Policy::new(vec![Rule::new(Action::Write, Resource::Any, Effect::Allow)])
            .unwrap();
    let engine = crate::engine::build(
        &Home::new(&home).unwrap(),
        &home.join(".local/share/efr/secrets"),
        &crate::engine::protected_config(&config),
        &settings,
        &efr_scope::Registry::empty(),
        &crate::engine::SandboxFacts::default(),
        crate::engine::Probed::default(),
    )
    .unwrap();
    let calls = [
        (
            call("write_file", json!({"path": "~/.config/efr/config.toml", "content": "x"}), &home),
            Effect::Deny,
        ),
        (
            call(
                "write_file",
                json!({"path": "~/dotfiles/efr/config.toml", "content": "x"}),
                &home,
            ),
            Effect::Deny,
        ),
        (
            call("shell", json!({"command": "echo x > ~/.config/efr/config.toml"}), &home),
            Effect::Deny,
        ),
        (call("shell", json!({"command": "cp x ~/dotfiles/efr/config.toml"}), &home), Effect::Deny),
        (
            call(
                "settings",
                json!({"operation": "set", "key": "model.name", "value": "gpt-6-sol"}),
                &home,
            ),
            Effect::Ask,
        ),
    ];

    for (tool_call, expected) in &calls {
        let requirements = toolbox.requirements(tool_call).await.unwrap();
        for mode in Mode::ALL {
            let input = DecisionInput {
                requirements: requirements.clone(),
                scope: Scope::Machine,
                origin: Origin::Shell,
                mode,
                conversation_policy: ConversationPolicy::new(home.join("scratch")),
            };
            let effect = engine.decide(&input).effect();
            // NOTE: full mode skips permissions: it denies no write of efr's config and
            // asks about no settings change (efr's r017 plan, 3.4).
            let expected = if mode == Mode::Full { Effect::Allow } else { *expected };
            assert_eq!(effect, expected, "{} {} in {mode}", tool_call.name, tool_call.input);
        }
    }
}

/// The tool declares the destination of a copy or a link wherever its options stand, so
/// in `full` a write to a file that runs code later is an exit that the record keeps;
/// it runs with no question (efr's r017 plan, 3.4). In `auto` the sandbox holds every
/// such line: efr reads no write from it (efr's r014 plan).
#[tokio::test]
async fn a_copy_or_a_link_out_of_the_project_is_an_exit_wherever_its_options_stand() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    let app = home.join("p/app");
    std::fs::create_dir_all(&app).unwrap();
    let id = ProjectId::from_uuid(uuid::Uuid::from_u128(7));
    let mut projects = efr_scope::Registry::empty();
    projects.register(id, &app, None).unwrap();
    let toolbox = toolbox(&home);
    let engine = crate::engine::build(
        &Home::new(&home).unwrap(),
        &home.join(".local/share/efr/secrets"),
        &[],
        &Settings::default(),
        &projects,
        &crate::engine::SandboxFacts::default(),
        crate::engine::Probed::default(),
    )
    .unwrap();

    for (command, exit) in [
        ("cp x y", false),
        ("cp x y -v", false),
        ("cp x ~/.bashrc", true),
        ("cp x ~/.bashrc --suffix y", true),
        ("cp x ~/.bashrc -S y", true),
        ("ln -sf x ~/.zshrc -S y", true),
        ("ln -sf x ~/.zshrc --suffix y", true),
    ] {
        let shell_call = call("shell", json!({ "command": command }), &app);
        for mode in [Mode::Full, Mode::Auto] {
            let input = DecisionInput {
                requirements: toolbox.requirements(&shell_call).await.unwrap(),
                scope: Scope::Project(id),
                origin: Origin::Shell,
                mode,
                conversation_policy: ConversationPolicy::new(home.join("scratch")),
            };
            let decision = engine.decide(&input);
            let (effect, exits) = (decision.effect(), decision.exits().count() > 0);
            let expected =
                if mode == Mode::Auto { (Effect::Contain, false) } else { (Effect::Allow, exit) };
            assert_eq!((effect, exits), expected, "{command:?} in {mode}");
        }
    }
}

/// What the check point decides for a shell call with `command`, from the shell in
/// `~/p/app` (or the hidden shell's `shell_cwd` below the home directory), with the
/// built-in rules followed by `rules`, as the daemon composes them.
async fn shell_decision(
    command: &str,
    shell_cwd: Option<&str>,
    rules: Vec<Rule>,
    origin: Origin,
) -> Effect {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    let cwd = home.join("p/app");
    let toolbox = toolbox(&home);
    let mut shell_call = call("shell", json!({ "command": command }), &cwd);
    shell_call.context = shell_call
        .context
        .with_shell_cwd(shell_cwd.map(|below| home.join(below)))
        .with_origin(origin);
    let requirements = toolbox.requirements(&shell_call).await.unwrap();
    let mut permissions = Settings::default().permissions;
    permissions.rules = efr_permissions::Policy::new(rules).unwrap();
    let engine = Engine::with_rules(Locations::new(&home).unwrap(), permissions.rules);
    let input = DecisionInput {
        requirements,
        scope: Scope::Machine,
        origin,
        mode: Mode::Cautious,
        conversation_policy: ConversationPolicy::new(home.join(".local/share/efr/scratch/x")),
    };
    engine.decide(&input).effect()
}

#[tokio::test]
async fn shell_calls_decide_by_the_command_and_the_paths_it_names() {
    let cases = [
        // Read-only commands run.
        ("ls -la", None, Effect::Allow),
        ("cat README.md", None, Effect::Allow),
        ("git status && git diff --stat", None, Effect::Allow),
        ("rg -n TODO src", None, Effect::Allow),
        ("rg TODO", None, Effect::Allow),
        ("find . -name '*.rs' | wc -l", None, Effect::Allow),
        ("pacman -Qi zsh", None, Effect::Allow),
        ("systemctl status nginx --no-pager", None, Effect::Allow),
        ("journalctl -u nginx -n 20 --no-pager", None, Effect::Allow),
        ("cat /etc/os-release", None, Effect::Allow),
        // Anything else asks.
        ("ls; rm -rf ~", None, Effect::Ask),
        ("cargo test", None, Effect::Ask),
        ("cat $(cat list.txt)", None, Effect::Ask),
        ("sudo cat /etc/hosts", None, Effect::Ask),
        ("pacman -Syu", None, Effect::Ask),
        ("du -sh ~", None, Effect::Ask),
        ("rg TOKEN ~/.aws", None, Effect::Ask),
        ("grep -r token ~/.config", None, Effect::Ask),
        // A secret that the line names is denied, whatever runs.
        ("cat ~/.ssh/id_ed25519", None, Effect::Deny),
        ("head -c 100 ~/.aws/credentials", None, Effect::Deny),
        ("wc -c < ~/.netrc", None, Effect::Deny),
        ("echo $(cat ~/.ssh/id_ed25519)", None, Effect::Deny),
        ("sudo cat /etc/shadow", None, Effect::Deny),
        ("cd ~/.ssh && cat id_ed25519", None, Effect::Deny),
        ("cat /proc/self/environ", None, Effect::Deny),
        ("echo key >> ~/.ssh/authorized_keys", None, Effect::Deny),
        ("cat $HOME/.ssh/id_ed25519", None, Effect::Deny),
        ("git show HEAD:.ssh/id_ed25519", Some(""), Effect::Deny),
        ("sort --files0-from=list.txt", None, Effect::Ask),
        ("systemctl --user show", None, Effect::Ask),
        // Relative paths run from where the hidden shell is.
        ("cat id_ed25519", Some(".ssh"), Effect::Deny),
        ("ls", Some(".ssh"), Effect::Deny),
        ("cat notes.txt", Some("p/app"), Effect::Allow),
    ];
    for (command, shell_cwd, expected) in cases {
        let effect = shell_decision(command, shell_cwd, Vec::new(), Origin::Shell).await;
        assert_eq!(effect, expected, "{command:?} from {shell_cwd:?}");
    }
}

#[tokio::test]
async fn the_users_rules_come_after_the_built_in_ones() {
    let cargo_test = Rule::new(
        Action::Execute,
        Resource::Command(CommandPattern::new("cargo").with_args(["test"])),
        Effect::Allow,
    );
    let deny_cat =
        Rule::new(Action::Execute, Resource::Command(CommandPattern::new("cat")), Effect::Deny);
    let open_ssh_config =
        Rule::new(Action::Read, Resource::Under("~/.ssh/config".into()), Effect::Allow);
    let rules = vec![cargo_test, deny_cat, open_ssh_config];
    let decide = async |line: &str| shell_decision(line, None, rules.clone(), Origin::Shell).await;

    assert_eq!(decide("cargo test --workspace").await, Effect::Allow);
    assert_eq!(decide("cargo build").await, Effect::Ask);
    assert_eq!(decide("cat README.md").await, Effect::Deny);
    assert_eq!(decide("ls ~/.ssh/config").await, Effect::Allow);
    assert_eq!(decide("ls ~/.ssh/id_ed25519").await, Effect::Deny);
    assert_eq!(
        shell_decision("cargo test", None, rules.clone(), Origin::Phone).await,
        Effect::Ask,
        "the phone asks even when a rule allows"
    );
}

#[tokio::test]
async fn a_rule_may_allow_a_command_in_one_project_only() {
    // `shell_decision` runs from `~/p/app` in a home of its own.
    let rule = Rule::new(
        Action::Execute,
        Resource::Command(CommandPattern::new("cargo").with_args(["test"]).with_under("~/p/app")),
        Effect::Allow,
    );
    let decide = async |line: &str, shell_cwd: Option<&str>| {
        shell_decision(line, shell_cwd, vec![rule.clone()], Origin::Shell).await
    };

    assert_eq!(decide("cargo test", None).await, Effect::Allow, "the shell starts in ~/p/app");
    assert_eq!(decide("cargo test", Some("p/app/crates/x")).await, Effect::Allow);
    assert_eq!(decide("cargo test", Some("p/other")).await, Effect::Ask);
    assert_eq!(decide("cd ../other && cargo test", None).await, Effect::Ask);
}

/// The rules of each `toml` example in `docs/permissions.md`, as the config reads them.
fn documented_rules() -> Vec<Vec<Rule>> {
    let doc = include_str!("../../../../docs/permissions.md");
    doc.split("```toml\n")
        .skip(1)
        .map(|block| {
            let text = block.split("```").next().unwrap_or_default();
            let config =
                Settings::parse(Path::new("/home/u/.config/efr/config.toml"), Some(text)).unwrap();
            config.permissions.rules.rules().to_vec()
        })
        .collect()
}

#[tokio::test]
async fn the_examples_in_the_permissions_doc_do_what_it_says() {
    let [cargo_test, restart_nginx] = documented_rules().try_into().unwrap();
    let cargo = async |line: &str, shell_cwd: Option<&str>| {
        shell_decision(line, shell_cwd, cargo_test.clone(), Origin::Shell).await
    };
    assert_eq!(cargo("cargo test", None).await, Effect::Allow);
    assert_eq!(cargo("cargo test --workspace", Some("p/app/crates/x")).await, Effect::Allow);
    assert_eq!(cargo("cargo test", Some("p/other")).await, Effect::Ask);
    assert_eq!(cargo("cd ../other && cargo test", None).await, Effect::Ask);

    let nginx =
        async |line: &str| shell_decision(line, None, restart_nginx.clone(), Origin::Shell).await;
    assert_eq!(nginx("systemctl restart nginx").await, Effect::Allow);
    assert_eq!(nginx("systemctl restart nginx sshd").await, Effect::Ask);
    assert_eq!(nginx("sudo systemctl restart nginx").await, Effect::Ask);
}

#[test]
fn a_tool_result_keeps_its_flags_and_exit_code() {
    let result =
        ToolResult::ok("partial").with_error(true).with_truncated(true).with_exit_code(Some(2));

    let outcome = outcome(result);

    assert_eq!(outcome.output, "partial");
    assert!(outcome.is_error);
    assert!(outcome.truncated);
    assert_eq!(outcome.exit_code, Some(2));
}

#[test]
fn the_model_reads_an_error_with_its_causes() {
    let error = ToolError::Read {
        path: PathBuf::from("/root/x"),
        source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
    };

    let text = for_model(&error);

    assert!(text.starts_with(&error.to_string()), "{text}");
    assert!(text.contains("permission denied"), "{text}");
}

#[test]
fn a_call_s_sink_passes_output_and_waits_on_and_asks_the_live_subscriptions() {
    use efr_protocol::InputWait;
    use efr_tools::ToolOutputSink as _;
    use efr_transport::ConnId;

    use crate::connections::HelloInfo;
    use crate::tools::CallSink;

    struct Seen {
        output: Vec<(String, u64)>,
        inputs: Vec<(InputWait, bool)>,
    }
    impl efr_conversation::OutputSink for Seen {
        fn update(&mut self, tail: &str, bytes: u64) {
            self.output.push((tail.to_owned(), bytes));
        }
        fn input_changed(&mut self, wait: InputWait, looks_secret: bool) {
            self.inputs.push((wait, looks_secret));
        }
    }

    let conversation_id = ConversationId::from_uuid(uuid::Uuid::from_u128(1));
    let connections = Arc::new(Connections::default());
    let mut seen = Seen { output: Vec::new(), inputs: Vec::new() };
    {
        let mut sink = CallSink { out: &mut seen, connections: &connections, conversation_id };
        sink.update("pw: ", 4);
        sink.input_changed(InputWait::Hidden, false);
        sink.input_changed(InputWait::Visible, true);
        assert!(!sink.can_answer_hidden(), "nobody follows the conversation");
        assert!(!sink.can_answer());

        let hello = HelloInfo { surface: Origin::Shell, tty: None, client: None };
        connections.opened(ConnId::new(1), hello);
        let viewer = connections.subscribe(ConnId::new(1), conversation_id, Answers::NONE);
        assert!(!sink.can_answer_hidden(), "a viewer cannot type an answer");
        assert!(!sink.can_answer(), "a viewer keeps no call past its timeout");
        let answerer = connections.subscribe(ConnId::new(1), conversation_id, Answers::INPUT);
        assert!(sink.can_answer_hidden());
        assert!(sink.can_answer());
        drop(answerer);
        assert!(!sink.can_answer_hidden(), "the answering client went away");
        assert!(!sink.can_answer());
        drop(viewer);
    }
    assert_eq!(seen.output, [("pw: ".to_owned(), 4)]);
    assert_eq!(seen.inputs, [(InputWait::Hidden, false), (InputWait::Visible, true)]);
}

#[tokio::test]
async fn file_tool_write_has_target_kind_facts() {
    use efr_permissions::TargetKind;

    let root = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(root.path()).unwrap();
    let home = root.join("home");
    let app = home.join("p/app");
    std::fs::create_dir_all(app.join("sub")).unwrap();
    std::fs::write(app.join("main.rs"), "fn main() {}\n").unwrap();
    std::fs::create_dir_all(home.join("dotfiles/zsh")).unwrap();
    std::fs::write(home.join("dotfiles/zsh/.zshrc"), "# zsh\n").unwrap();
    std::os::unix::fs::symlink(home.join("dotfiles/zsh/.zshrc"), home.join(".zshrc")).unwrap();
    let (sandbox, engine, _clock, _store) = sandbox_in(&root, &root.join("d"), &home).await;
    let toolbox = toolbox(&home).with_sandbox(sandbox, engine.subscribe());
    let facts = async |name: &str, input: serde_json::Value, auto: bool| {
        let mut tool_call = call(name, input, &app);
        tool_call.context = tool_call
            .context
            .with_mode(if auto { Mode::Auto } else { Mode::Cautious })
            .with_edit_tool(if name == "edit" { EditTool::Replace } else { EditTool::default() });
        toolbox.requirements(&tool_call).await.unwrap().facts
    };

    let new_file = facts("write_file", json!({"path": "new.txt", "content": "x"}), true).await;
    let edited =
        facts("edit", json!({"path": "main.rs", "old_string": "main", "new_string": "run"}), true)
            .await;
    let dir = facts("write_file", json!({"path": "sub", "content": "x"}), true).await;
    let cautious = facts("write_file", json!({"path": "new.txt", "content": "x"}), false).await;
    let zshrc = home.join(".zshrc").display().to_string();
    let linked = facts("write_file", json!({"path": zshrc, "content": "x"}), true).await;

    let linked = linked.unwrap();
    let real = home.join("dotfiles/zsh/.zshrc");
    assert_eq!(linked.links, [(home.join(".zshrc"), real.clone())], "the real file of the link");
    assert_eq!(linked.target(&real), Some(Some(TargetKind::File)));
    let new_file = new_file.unwrap();
    assert_eq!(new_file.target(&app.join("new.txt")), Some(None), "a new file is missing");
    assert_eq!(new_file.target(&app), Some(Some(TargetKind::Dir)), "under a directory");
    assert_eq!(edited.unwrap().target(&app.join("main.rs")), Some(Some(TargetKind::File)));
    assert_eq!(dir.unwrap().target(&app.join("sub")), Some(Some(TargetKind::Dir)));
    assert_eq!(cautious, None, "only auto reads the facts");
}

/// efrd reads no line for the facts of a shell call (efr's r014 plan, section 1): the
/// targets come from `needs.write`, the programs only from the one command of a line
/// with `needs.outside` or a login, and the remotes of the turn's project only for a
/// call that names hosts.
#[tokio::test]
async fn shell_facts_come_from_the_declared_needs() {
    use efr_permissions::TargetKind;

    let (_temp, root) = canonical_temp();
    let home = root.join("home");
    let app = home.join("p/app");
    std::fs::create_dir_all(home.join("notes")).unwrap();
    std::fs::create_dir_all(&app).unwrap();
    let git = async |args: &[&str]| {
        let status = efr_stdx::process::command("git", &app)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .await
            .unwrap();
        assert!(status.success(), "git {args:?}");
    };
    git(&["init", "-q"]).await;
    git(&["remote", "add", "origin", "https://gitlab.example/team/app.git"]).await;
    let project: ProjectId = "0192f0c1-7a00-7000-8000-000000000001".parse().unwrap();
    let toolbox = sandboxed(&root, Settings::default()).await;
    let locations = Locations::new(&home).unwrap().with_project(project, &app).unwrap();
    let (_engine, engine) = tokio::sync::watch::channel(Arc::new(Engine::with_defaults(locations)));
    let toolbox = match toolbox.sandbox.clone() {
        Some((sandbox, _)) => toolbox.with_sandbox(sandbox, engine),
        None => unreachable!("the toolbox has a sandbox"),
    };
    let facts = async |input: serde_json::Value| {
        let mut shell = call("shell", input, &app);
        shell.context = shell.context.with_mode(Mode::Auto).with_scope(Scope::Project(project));
        toolbox.requirements(&shell).await.unwrap().facts.unwrap()
    };
    let reason = "the user asked for it";

    let plain = facts(json!({"command": "./tool > ~/notes/a.txt; git push"})).await;
    let wrote = json!({"write": ["~/notes/a.txt"], "reason": reason});
    let declared = facts(json!({"command": "./tool > ~/notes/a.txt", "needs": wrote})).await;
    let outside = json!({"outside": true, "reason": reason});
    let sudo = facts(json!({"command": "sudo ./tool", "needs": outside})).await;
    let hosts = json!({"hosts": ["gitlab.example"], "reason": reason});
    let fetch = facts(json!({"command": "git fetch", "needs": hosts})).await;

    assert!(plain.targets.is_empty() && plain.programs.is_empty(), "{plain:?}");
    assert!(plain.remotes.is_empty(), "no hosts, no remotes: {plain:?}");
    assert_eq!(declared.target(&home.join("notes/a.txt")), Some(None));
    assert_eq!(declared.target(&home.join("notes")), Some(Some(TargetKind::Dir)));
    assert!(declared.programs.is_empty(), "a contained line names no program");
    let words: Vec<&str> = sudo.programs.iter().map(|(word, _, _)| word.as_str()).collect();
    assert_eq!(words, ["sudo", "./tool"]);
    let [(dir, remotes)] = fetch.remotes.as_slice() else { panic!("{:?}", fetch.remotes) };
    assert_eq!(dir, &app, "the turn's project");
    assert!(
        remotes.iter().flat_map(|remote| &remote.fetch).any(|url| url.host == "gitlab.example"),
        "{remotes:?}"
    );
}

/// What a shell call names for its plan (efr's r014 plan, 2.2): where it starts and the
/// paths of its `needs.write`, and the mount view only when it declares it.
#[test]
fn the_plan_names_come_from_the_declared_needs() {
    let (_temp, root) = canonical_temp();
    let home = root.join("home");
    let engine = Engine::with_defaults(Locations::new(&home).unwrap());
    let app = home.join("p/app");
    let declared = |needs: Option<Needs>| {
        let mut declared =
            ToolRequirements::none().with_command("df > ~/p/other/df.txt").with_command_dir(&app);
        declared.needs = needs;
        declared
    };
    let variables = [("WORK".to_owned(), home.join("p/work"))];

    let plain = declared_names(&engine, &declared(None), &variables);
    let needs = Needs {
        write: vec![
            "~/p/other/df.txt".to_owned(),
            "$NO_SUCH_VAR/x".to_owned(),
            "$WORK/out".to_owned(),
        ],
        view: vec![NeedView::Mounts],
        reason: Some("the user asked for it".to_owned()),
        ..Needs::default()
    };
    let named = declared_names(&engine, &declared(Some(needs.clone())), &variables);
    let unjudged = declared_names(&engine, &declared(Some(needs)), &[]);

    assert_eq!(plain, (vec![app.clone()], false), "the line names no path and no view");
    let other = home.join("p/other/df.txt");
    assert_eq!(named, (vec![app.clone(), other.clone(), home.join("p/work/out")], true));
    assert_eq!(unjudged, (vec![app, other], true), "a variable with no judged value opens nothing");
}

/// The plan of a shell call reads the values of its `$NAME` words that the turn judged,
/// not the `env` file of the hidden shell again: a value that changed after the decision
/// opens nothing that the reviewer did not see (efr's r017 plan, A8). A job's call keeps
/// its judged values too.
#[tokio::test]
async fn the_plan_reads_the_variables_that_the_turn_judged() {
    let (_temp, root) = canonical_temp();
    let home = root.join("home");
    let toolbox = sandboxed(&root, Settings::default()).await;
    let (table, _store) = job_table(&home).await;
    let toolbox = toolbox.with_jobs(table, None);
    let Some((sandbox, engine)) = toolbox.sandbox.clone() else { unreachable!() };
    let engine = Arc::clone(&engine.borrow());
    let conversation = ConversationId::from_uuid(uuid::Uuid::from_u128(1));
    let env_file = sandbox.shell_dir(conversation).join(efr_sandbox::ENV_FILE);
    std::fs::create_dir_all(env_file.parent().unwrap()).unwrap();
    let (judged, later) = (home.join("p/judged"), home.join("p/later"));
    let reason = "the user asked for it";

    for (n, background) in [(3_u128, false), (4, true)] {
        std::fs::write(&env_file, format!("WORK={}\0", judged.display())).unwrap();
        let input = json!({
            "command": "./build",
            "background": background,
            "needs": { "write": ["$WORK/out"], "reason": reason },
        });
        let mut shell = call("shell", input, &home);
        shell.context = shell.context.with_mode(Mode::Auto);
        shell.context.call_id = CallId::from_uuid(uuid::Uuid::from_u128(n));
        let requirements = toolbox.requirements(&shell).await.unwrap();
        assert_eq!(requirements.background, background);
        std::fs::write(&env_file, format!("WORK={}\0", later.display())).unwrap();

        let variables = toolbox.judged_variables(shell.context.call_id);
        assert_eq!(variables, [("WORK".to_owned(), judged.clone())], "background {background}");
        let context = toolbox.context(&shell.context);
        let declared = toolbox.registry.requirements("shell", &context, &shell.input).unwrap();
        let (named, _) = declared_names(&engine, &declared, &variables);
        assert!(named.contains(&judged.join("out")), "{named:?}");
        assert!(!named.iter().any(|path| path.starts_with(&later)), "{named:?}");
    }
    let unjudged = CallId::from_uuid(uuid::Uuid::from_u128(9));
    assert!(toolbox.judged_variables(unjudged).is_empty(), "no facts, no values");
}

/// A contained call whose `needs` name a desktop or the session bus that this machine
/// lacks is refused before the review, with the reason of the launch (efr's r017 plan,
/// A6). A desktop with a socket passes, and outside `auto` nothing is checked.
#[tokio::test]
async fn a_desktop_or_a_session_bus_that_the_machine_lacks_is_refused_before_the_review() {
    let (_temp, root) = canonical_temp();
    let home = root.join("home");
    let runtime = root.join("xrt");
    std::fs::create_dir_all(&runtime).unwrap();
    let host = crate::sandbox::HostFacts { user_runtime: runtime.clone(), ..Default::default() };
    let toolbox = sandboxed_on(&root, Settings::default(), host).await;
    let reason = "the user asked for it";
    let requirements = async |needs: serde_json::Value, mode: Mode| {
        let mut needs = needs;
        needs["reason"] = json!(reason);
        let mut shell =
            call("shell", json!({ "command": "hyprctl clients", "needs": needs }), &home);
        shell.context = shell.context.with_mode(mode);
        toolbox.requirements(&shell).await
    };

    let desktop = requirements(json!({ "desktop": ["wayland"] }), Mode::Auto).await;
    assert_eq!(
        desktop.unwrap_err(),
        "the needs of the shell call are not valid: needs.desktop wayland: efr found no Wayland \
         session in the terminal of this prompt"
    );
    let bus = requirements(json!({ "bus": "session" }), Mode::Auto).await;
    assert_eq!(
        bus.unwrap_err(),
        "the needs of the shell call are not valid: needs.bus session: this machine has no \
         session bus"
    );
    for mode in [Mode::Full, Mode::Cautious] {
        assert!(requirements(json!({ "bus": "session" }), mode).await.is_ok(), "{mode:?}");
    }

    let _listener = std::os::unix::net::UnixListener::bind(runtime.join("wayland-1")).unwrap();
    let Some((sandbox, _)) = toolbox.sandbox.as_ref() else { unreachable!() };
    let env = efr_protocol::DesktopEnv {
        wayland_display: Some("wayland-1".to_owned()),
        ..Default::default()
    };
    sandbox.set_desktop(ConversationId::from_uuid(uuid::Uuid::from_u128(1)), Some(&env));
    let found = requirements(json!({ "desktop": ["wayland"] }), Mode::Auto).await;
    assert!(found.unwrap().facts.is_some(), "a desktop with a socket goes on to the review");
}

/// The parts of [`sandbox_in`]: the service, the sender of the default engine of its
/// home, its clock and its store.
type SandboxParts = (
    crate::sandbox::SandboxService,
    tokio::sync::watch::Sender<Arc<Engine>>,
    TestClock,
    efr_test_support::TestStore,
);

/// A sandbox service with its dirs in `root` and efr's data root at `data`, whose home
/// is `home`, with the default engine of that home.
async fn sandbox_in(root: &Path, data: &Path, home: &Path) -> SandboxParts {
    sandbox_on(root, data, home, crate::sandbox::HostFacts::default(), None).await
}

/// [`sandbox_in`] on the machine facts `host`, with the launcher `source` to copy.
async fn sandbox_on(
    root: &Path,
    data: &Path,
    home: &Path,
    host: crate::sandbox::HostFacts,
    source: Option<PathBuf>,
) -> SandboxParts {
    let clock = TestClock::new();
    let store = efr_test_support::TestStore::open(clock.shared()).await.unwrap();
    let dirs =
        efr_stdx::paths::Dirs::new(root.join("c"), data, root.join("s"), root.join("r")).unwrap();
    let sandbox = crate::sandbox::SandboxService::new(crate::sandbox::ServiceParts {
        dirs: dirs.clone(),
        home: Home::new(home).unwrap(),
        host,
        source,
        seams: crate::sandbox::Seams::default(),
        registry: crate::registry::ProjectRegistry::of_file(dirs.config().join("projects.toml")),
        writer: store.writer().clone(),
        clock: clock.shared(),
        rng: Arc::new(TestRng::new(3)),
        git: efr_scope::Git::new(clock.shared()).isolated(),
        programs: Default::default(),
    })
    .await;
    let engine = Engine::with_defaults(Locations::new(home).unwrap());
    (sandbox, tokio::sync::watch::Sender::new(Arc::new(engine)), clock, store)
}

/// A toolbox with a sandbox service in `root`, whose home is `root/home`, and the
/// default engine of that home.
async fn sandboxed(root: &Path, settings: Settings) -> DaemonToolbox {
    sandboxed_on(root, settings, crate::sandbox::HostFacts::default()).await
}

/// [`sandboxed`] on the machine facts `host`.
async fn sandboxed_on(
    root: &Path,
    settings: Settings,
    host: crate::sandbox::HostFacts,
) -> DaemonToolbox {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let (sandbox, engine, _clock, _store) =
        sandbox_on(root, &root.join("d"), &home, host, None).await;
    let (toolbox, _settings) = toolbox_with(&home, settings);
    toolbox.with_sandbox(sandbox, engine.subscribe())
}

/// A fake `efr-sbx` below `root` whose probe finds the sandbox ready; it runs no call.
fn ready_launcher(root: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt as _;

    let report = efr_sandbox::ProbeReport {
        bwrap: Some(PathBuf::from("/usr/bin/bwrap")),
        landlock_abi: Some(10),
        ..efr_sandbox::ProbeReport::default()
    };
    let lib = root.join("lib");
    std::fs::create_dir_all(&lib).unwrap();
    let answer = lib.join("probe.json");
    std::fs::write(&answer, report.to_json().unwrap()).unwrap();
    let launcher = lib.join("efr-sbx");
    // NOTE: the probe runs the launcher with the PATH of the host facts, which is empty.
    std::fs::write(&launcher, format!("#!/bin/sh\nexec /bin/cat '{}'\n", answer.display()))
        .unwrap();
    std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
    launcher
}

/// A temp dir and its path with every link resolved.
pub(super) fn canonical_temp() -> (tempfile::TempDir, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(temp.path()).unwrap();
    (temp, root)
}

#[tokio::test]
async fn delete_cache_paths_frees_real_space() {
    use std::os::unix::fs::PermissionsExt as _;

    let (_temp, root) = canonical_temp();
    let toolbox = sandboxed(&root, Settings::default()).await;
    let cache = root.join("home/.cache");
    let build = cache.join("go-build");
    std::fs::create_dir_all(build.join("aa")).unwrap();
    std::fs::write(build.join("aa/one"), vec![7_u8; 64 * 1024]).unwrap();
    std::fs::write(cache.join("pip-wheel"), vec![7_u8; 64 * 1024]).unwrap();
    // Go's module cache makes its dirs and files read-only.
    let module = root.join("home/go/pkg/mod/example.com/m@v1");
    std::fs::create_dir_all(&module).unwrap();
    std::fs::write(module.join("go.mod"), "module m\n").unwrap();
    for dir in [module.as_path(), module.parent().unwrap()] {
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
    }
    std::fs::write(cache.join("kept"), "x").unwrap();
    let call = call("shell", json!({"command": "go clean -cache"}), &root);
    let paths = [
        build.clone(),
        cache.join("pip-wheel"),
        root.join("home/go/pkg/mod/example.com"),
        cache.join("already-gone"),
    ];

    let outcome = toolbox.delete_cache_paths(&call.context, &paths).await.unwrap();

    assert_eq!(outcome.deleted, paths[..3]);
    assert!(outcome.freed_bytes >= 128 * 1024, "{}", outcome.freed_bytes);
    assert!(!build.exists() && !cache.join("pip-wheel").exists());
    assert!(!root.join("home/go/pkg/mod/example.com").exists());
    assert!(cache.join("kept").exists());
}

#[tokio::test]
async fn cache_delete_never_below_pins() {
    let (_temp, root) = canonical_temp();
    let toolbox = sandboxed(&root, Settings::default()).await;
    let cargo = root.join("home/.cargo");
    std::fs::create_dir_all(cargo.join("bin")).unwrap();
    std::fs::create_dir_all(cargo.join("registry/cache")).unwrap();
    std::fs::write(cargo.join("bin/x"), "#!/bin/sh\n").unwrap();
    std::fs::write(cargo.join("registry/cache/a.crate"), "x").unwrap();
    std::fs::create_dir_all(root.join("home/Documents")).unwrap();
    std::fs::write(root.join("home/Documents/thesis.tex"), "x").unwrap();
    let call = call("shell", json!({"command": "cargo cache --autoclean"}), &root);

    for refused in [
        vec![cargo.join("registry/cache/a.crate"), cargo.join("bin/x")],
        vec![cargo.join("bin")],
        vec![root.join("home/Documents/thesis.tex")],
    ] {
        let result = toolbox.delete_cache_paths(&call.context, &refused).await;
        assert!(result.unwrap_err().contains("stayed private"), "{refused:?}");
    }

    assert!(cargo.join("bin/x").exists());
    assert!(cargo.join("registry/cache/a.crate").exists(), "one bad path refuses the list");
    assert!(root.join("home/Documents/thesis.tex").exists());
}

#[tokio::test]
async fn a_cache_delete_never_follows_a_link_out_of_its_cache() {
    let (_temp, root) = canonical_temp();
    let toolbox = sandboxed(&root, Settings::default()).await;
    let cache = root.join("home/.cache");
    std::fs::create_dir_all(&cache).unwrap();
    let outside = root.join("home/work");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("notes"), "mine").unwrap();
    std::os::unix::fs::symlink(&outside, cache.join("work")).unwrap();
    let call = call("shell", json!({"command": "rm -rf ~/.cache/work/notes"}), &root);

    let through = toolbox.delete_cache_paths(&call.context, &[cache.join("work/notes")]).await;
    let link = toolbox.delete_cache_paths(&call.context, &[cache.join("work")]).await.unwrap();

    assert!(through.is_err(), "{through:?}");
    assert_eq!(link.deleted, [cache.join("work")], "the link itself goes");
    assert_eq!(std::fs::read_to_string(outside.join("notes")).unwrap(), "mine");
}

/// An approved `persistence` exit for `target` whose file efrd copies first.
pub(super) fn floor_edit(target: &Path) -> efr_permissions::ExitNeed {
    let mut need = home_write(target);
    need.kind = efr_protocol::ExitKind::Persistence;
    need.approver = efr_permissions::Approver::ClassifierWhenNamed;
    need
}

/// An approved `write` exit for the home file `target` whose file efrd copies first.
pub(super) fn home_write(target: &Path) -> efr_permissions::ExitNeed {
    efr_permissions::ExitNeed {
        kind: efr_protocol::ExitKind::Write,
        grants: Vec::new(),
        part: format!("write_file {}", target.display()).into(),
        approver: efr_permissions::Approver::Classifier,
        names: Vec::new(),
        hosts: Vec::new(),
        backup_before_write: true,
        source: efr_protocol::ExitSource::Predicted,
        target: Some(target.to_path_buf()),
        bind: None,
        link: None,
        copies: vec![efr_permissions::CoverAsk::Home(target.to_path_buf())],
        covered: Some(true),
        notes: Vec::new(),
        project_env: false,
    }
}

/// The project of a [`Kept`] toolbox, at `home/work/app`.
pub(super) const KEPT_PROJECT: ProjectId =
    ProjectId::from_uuid(uuid::Uuid::from_u128(0x0192_f0c1_7a00_7000_8000_0000_0000_0042));

/// A toolbox with the sandbox service, the snapshot store and the undo trash, all below
/// `root`, whose home is `root/home`, with the project [`KEPT_PROJECT`].
pub(super) struct Kept {
    pub(super) toolbox: DaemonToolbox,
    pub(super) home: PathBuf,
    pub(super) store: efr_snapshot::Snapshots,
    pub(super) settings: tokio::sync::watch::Sender<Arc<Settings>>,
}

pub(super) async fn kept(root: &Path, settings: Settings) -> Kept {
    kept_in(root, &root.join("d"), settings).await
}

/// [`kept`] with efr's data root at `data`.
pub(super) async fn kept_in(root: &Path, data: &Path, settings: Settings) -> Kept {
    kept_with(root, data, settings, None).await
}

/// [`kept`] whose sandbox service copies the launcher `source` and probes it, when
/// given.
async fn kept_with(root: &Path, data: &Path, settings: Settings, source: Option<PathBuf>) -> Kept {
    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let probes = source.is_some();
    let host = crate::sandbox::HostFacts::default();
    let (sandbox, engines, clock, _store) = sandbox_on(root, data, &home, host, source).await;
    if probes {
        sandbox.probe(&settings).await;
    }
    let locations =
        Locations::new(&home).unwrap().with_project(KEPT_PROJECT, home.join("work/app"));
    engines.send_replace(Arc::new(Engine::with_defaults(locations.unwrap())));
    let engine = engines.subscribe();
    let (toolbox, sender) = toolbox_with(&home, settings);
    let snapshots = efr_snapshot::Snapshots::new(efr_snapshot::SnapshotParts {
        dir: data.join("snapshots"),
        git: efr_scope::Git::new(clock.shared()).isolated(),
        home: Home::new(&home).unwrap(),
        clock: clock.shared(),
        excludes_file: None,
        timeout: efr_snapshot::DEFAULT_SNAPSHOT_TIMEOUT,
        scratch: Some(data.join(crate::state::SCRATCH_DIR)),
    });
    let call_snapshots = crate::tools::CallSnapshots::new(
        snapshots.clone(),
        engine.clone(),
        sender.subscribe(),
        Home::new(&home).unwrap(),
    )
    .with_state(root.join("s"));
    let toolbox = toolbox
        .with_sandbox(sandbox, engine)
        .with_snapshots(call_snapshots)
        .with_undo_trash(data.join(crate::home::UNDO_TRASH_DIR))
        .with_efr_roots(vec![root.join("c"), data.to_path_buf(), root.join("s"), root.join("r")]);
    Kept { toolbox, home, store: snapshots, settings: sender }
}

/// A call of the turn `turn` (call `n`) of conversation 1, in `auto`.
pub(super) fn call_of(
    turn: u128,
    n: u128,
    name: &str,
    input: serde_json::Value,
    cwd: &Path,
) -> ToolCall {
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let context = CallContext::new(
        ConversationId::from_uuid(id(1)),
        TurnId::from_uuid(id(turn)),
        CallId::from_uuid(id(turn * 100 + n)),
        cwd,
        cwd.join("scratch"),
    )
    .with_mode(Mode::Auto);
    ToolCall::new(name, input, context)
}

/// The project [`KEPT_PROJECT`] of `kept`, made if it is not there.
pub(super) fn kept_project(kept: &Kept) -> PathBuf {
    let app = kept.home.join("work/app");
    std::fs::create_dir_all(&app).unwrap();
    app
}

/// [`call_of`] from `home/work`, in a turn of the project [`KEPT_PROJECT`].
pub(super) fn kept_call(
    kept: &Kept,
    turn: u128,
    n: u128,
    name: &str,
    input: serde_json::Value,
) -> ToolCall {
    let mut call = call_of(turn, n, name, input, &kept.home.join("work"));
    call.context = call.context.with_scope(Scope::Project(KEPT_PROJECT));
    call
}

/// Runs `write_file` of `content` to `path` with the approved exits `exits`.
async fn write_with(
    toolbox: &DaemonToolbox,
    home: &Path,
    path: &Path,
    content: &str,
    exits: Vec<efr_permissions::ExitNeed>,
) -> efr_conversation::ToolOutcome {
    let mut write = call("write_file", json!({"path": path, "content": content}), home);
    write.context = write.context.with_exits(exits);
    let mut sink = |_: &str, _: u64| {};
    toolbox.invoke(write, &mut sink).await
}

/// The bytes of each home path in the home store from before the turn 2 of
/// conversation 1, as the undo of the turn would write them.
async fn copied(kept: &Kept) -> Vec<(PathBuf, Option<Vec<u8>>)> {
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let plan = kept
        .store
        .plan_undo(
            ConversationId::from_uuid(id(1)),
            TurnId::from_uuid(id(2)),
            &[],
            false,
            "u-0192f8a0-0000-7000-8000-000000000001",
            efr_snapshot::Limits::default(),
        )
        .await
        .unwrap();
    let mut out = Vec::new();
    for step in plan.home.steps {
        let bytes = match &step.blob {
            Some(blob) => Some(kept.store.home_blob(blob).await.unwrap()),
            None => None,
        };
        out.push((step.path, bytes));
    }
    out
}

#[tokio::test]
async fn home_copy_before_write_file_outside_roots() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("Documents/notes.md");
    std::fs::create_dir_all(notes.parent().unwrap()).unwrap();
    std::fs::write(&notes, "old notes\n").unwrap();

    let outcome =
        write_with(&kept.toolbox, &kept.home, &notes, "new notes\n", vec![home_write(&notes)])
            .await;

    assert!(!outcome.is_error, "{outcome:?}");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "new notes\n");
    assert_eq!(copied(&kept).await, [(notes.clone(), Some(b"old notes\n".to_vec()))]);
    assert_eq!(
        outcome.backups,
        [efr_conversation::FileBackup {
            path: notes,
            backup: PathBuf::new(),
            floor: false,
            real: None,
            reason: None
        }]
    );
    assert!(!root.join("d/file-backups").exists(), "the phase A store gets nothing");
}

#[tokio::test]
async fn home_copy_names_the_link_of_a_floor_file() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let home = &kept.home;
    let real = home.join("dotfiles/zsh/.zshrc");
    std::fs::create_dir_all(real.parent().unwrap()).unwrap();
    std::fs::write(&real, "old\n").unwrap();
    let zshrc = home.join(".zshrc");
    std::os::unix::fs::symlink(&real, &zshrc).unwrap();
    let mut need = floor_edit(&real);
    need.link = Some(zshrc.clone());

    // write_file refuses a path through a link, so the model writes the real file.
    let outcome = write_with(&kept.toolbox, home, &real, "new\n", vec![need]).await;

    assert!(!outcome.is_error, "{outcome:?}");
    let [backup] = outcome.backups.try_into().unwrap();
    assert_eq!((backup.path, backup.real, backup.floor), (zshrc.clone(), Some(real.clone()), true));
    assert_eq!(copied(&kept).await, [(real, Some(b"old\n".to_vec()))], "the link did not change");
    assert!(std::fs::symlink_metadata(&zshrc).unwrap().file_type().is_symlink());
}

#[tokio::test]
async fn home_copy_of_a_missing_file_and_an_unchanged_one() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let conf = kept.home.join(".config/hypr/monitors.conf");
    std::fs::create_dir_all(conf.parent().unwrap()).unwrap();
    let gitconfig = kept.home.join(".gitconfig");
    std::fs::write(&gitconfig, "[user]\n").unwrap();

    let made =
        write_with(&kept.toolbox, &kept.home, &conf, "monitor=\n", vec![floor_edit(&conf)]).await;
    let same =
        write_with(&kept.toolbox, &kept.home, &gitconfig, "[user]\n", vec![floor_edit(&gitconfig)])
            .await;

    assert_eq!(made.backups.len(), 1, "{made:?}");
    assert_eq!(made.backups[0].reason, None);
    assert_eq!(same.backups, [], "an unchanged file is no change");
    assert_eq!(copied(&kept).await, [(conf, None)], "missing before, so undo trashes it");
}

#[tokio::test]
async fn home_copy_failure_stops_the_call() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let zshrc = kept.home.join(".zshrc");
    std::fs::write(&zshrc, "old\n").unwrap();
    // Something that is not a directory stands where the store goes.
    std::fs::create_dir_all(root.join("d")).unwrap();
    std::fs::write(root.join("d/snapshots"), "not a dir").unwrap();

    let outcome =
        write_with(&kept.toolbox, &kept.home, &zshrc, "new\n", vec![floor_edit(&zshrc)]).await;
    let without = toolbox(&kept.home);
    let no_store =
        write_with(&without, &kept.home, &zshrc, "new\n", vec![floor_edit(&zshrc)]).await;

    for outcome in [outcome, no_store] {
        assert!(outcome.is_error, "{outcome:?}");
        assert!(outcome.output.contains("did not run"), "{}", outcome.output);
    }
    assert_eq!(std::fs::read_to_string(&zshrc).unwrap(), "old\n", "the edit did not run");
}

#[tokio::test]
async fn home_copy_never_copies_a_masked_floor() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let home = &kept.home;
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::create_dir_all(home.join(".aws")).unwrap();
    std::fs::write(home.join(".ssh/config"), "Host *\n").unwrap();
    std::fs::write(home.join(".aws/config"), "[default]\n").unwrap();

    let secret = home.join(".ssh/config");
    let floor = write_with(&kept.toolbox, home, &secret, "x\n", vec![floor_edit(&secret)]).await;
    let masked = home.join(".aws/config");
    let write = write_with(&kept.toolbox, home, &masked, "y\n", vec![home_write(&masked)]).await;

    assert!(floor.is_error && floor.output.contains("secret or a masked file"), "{floor:?}");
    assert_eq!(std::fs::read_to_string(&secret).unwrap(), "Host *\n");
    assert!(!write.is_error, "a masked write runs with no copy: {write:?}");
    let [backup] = write.backups.try_into().unwrap();
    assert_eq!(backup.reason, Some(efr_protocol::UndoReason::Masked));
}

#[tokio::test]
async fn facts_answer_cover_asks_for_root_and_home() {
    use efr_permissions::{CoverAsk, Coverage};

    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let home = &kept.home;
    let app = kept_project(&kept);
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.txt"), "out\n").unwrap();
    std::fs::write(home.join("notes.md"), "notes\n").unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id"), "KEY\n").unwrap();
    let call = kept_call(&kept, 2, 1, "shell", json!({"command": "rm -r app/build"}));
    let asks = [
        CoverAsk::Path(app.join("build")),
        CoverAsk::Path(app.join("never-made")),
        CoverAsk::Path(app.clone()),
        CoverAsk::Path(home.join("elsewhere")),
        CoverAsk::Home(home.join("notes.md")),
        CoverAsk::Home(home.join(".ssh/id")),
        CoverAsk::Home(call.context.scratch.join("out.txt")),
    ];

    let mut answers = kept.toolbox.cover_facts(&call.context, &asks, Vec::new()).await;
    answers.sort_by_key(|(ask, _)| format!("{ask:?}"));

    let mut expected = vec![
        (asks[0].clone(), Coverage::Covered),
        (asks[1].clone(), Coverage::Covered),
        (asks[2].clone(), Coverage::NotAllowed),
        (asks[3].clone(), Coverage::NotAllowed),
        (asks[4].clone(), Coverage::Covered),
        (asks[5].clone(), Coverage::Masked),
    ];
    expected.sort_by_key(|(ask, _)| format!("{ask:?}"));
    assert_eq!(answers, expected, "a home ask below $SCRATCH gets no answer");
}

#[tokio::test]
async fn covered_line_stops_when_coverage_changes_under_the_lock() {
    use efr_permissions::CoverAsk;

    let (_temp, root) = canonical_temp();
    let mut settings = Settings::default();
    settings.snapshot.max_file_mib = 1;
    let kept = kept(&root, settings).await;
    let app = kept_project(&kept);
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.txt"), "out\n").unwrap();
    let call = kept_call(&kept, 2, 1, "shell", json!({"command": "rm -r app/build"}));
    let ask = CoverAsk::Path(app.join("build"));

    let answers =
        kept.toolbox.cover_facts(&call.context, std::slice::from_ref(&ask), Vec::new()).await;
    assert!(answers[0].1.is_covered(), "{answers:?}");
    std::fs::write(app.join("build/big.bin"), vec![1_u8; 2 * 1024 * 1024]).unwrap();
    let stop = kept.toolbox.check_covered(&call.context, &[]).await;

    assert_eq!(stop.as_deref(), Some(crate::tools::COVERAGE_CHANGED));
    let again = kept.toolbox.check_covered(&call.context, &[]).await;
    assert_eq!(again, None, "the answers go with the check");
}

#[tokio::test]
async fn covered_line_names_the_root_of_its_target_and_keeps_its_answers() {
    use efr_permissions::CoverAsk;

    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let app = kept_project(&kept);
    std::fs::write(app.join("db.sqlite"), "data\n").unwrap();
    let call = kept_call(&kept, 2, 1, "shell", json!({"command": "dd of=app/db.sqlite"}));
    let asks = [CoverAsk::Path(app.join("db.sqlite")), CoverAsk::Home(kept.home.join("work/x"))];

    let answers = kept.toolbox.cover_facts(&call.context, &asks, Vec::new()).await;
    assert!(answers[0].1.is_covered(), "{answers:?}");

    // The plan names the root of a covered target, so it locks and writes it.
    assert_eq!(kept.toolbox.covered_root_paths(&call.context), [app.join("db.sqlite")]);
    let stop = kept.toolbox.check_covered(&call.context, &[]).await;
    assert_eq!(stop, None, "the answers stay for the check under the lock");
}

#[tokio::test]
async fn covered_line_stops_when_the_capture_fails() {
    use efr_permissions::CoverAsk;

    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let app = kept_project(&kept);
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.txt"), "out\n").unwrap();
    let call = kept_call(&kept, 2, 1, "shell", json!({"command": "rm -r app/build"}));
    let ask = CoverAsk::Path(app.join("build"));

    let answers =
        kept.toolbox.cover_facts(&call.context, std::slice::from_ref(&ask), Vec::new()).await;
    assert!(answers[0].1.is_covered(), "{answers:?}");
    std::fs::remove_dir_all(&app).unwrap();
    let stop = kept.toolbox.check_covered(&call.context, &[]).await;

    assert_eq!(stop.as_deref(), Some(crate::tools::COVERAGE_CHANGED));
}

#[tokio::test]
async fn full_covered_line_stops_when_coverage_changes_before_it_runs() {
    use efr_permissions::CoverAsk;

    let (_temp, root) = canonical_temp();
    let mut settings = Settings::default();
    settings.snapshot.max_file_mib = 1;
    let kept = kept(&root, settings).await;
    let app = kept_project(&kept);
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.txt"), "out\n").unwrap();
    let mut call = kept_call(&kept, 2, 1, "shell", json!({"command": "false && rm -r app/build"}));
    call.context = call.context.with_mode(Mode::Full);
    let ask = CoverAsk::Path(app.join("build"));

    let answers =
        kept.toolbox.cover_facts(&call.context, std::slice::from_ref(&ask), Vec::new()).await;
    assert!(answers[0].1.is_covered(), "{answers:?}");
    std::fs::write(app.join("build/big.bin"), vec![1_u8; 2 * 1024 * 1024]).unwrap();
    let mut sink = |_: &str, _: u64| {};
    let outcome = kept.toolbox.invoke(call, &mut sink).await;

    // NOTE: a full call runs with no plan, so the toolbox asks again itself, after the
    // snapshot and before the line reaches the shell.
    assert!(outcome.is_error, "{outcome:?}");
    assert_eq!(outcome.output, crate::tools::COVERAGE_CHANGED);
    assert!(app.join("build/out.txt").exists());
}

/// A2 (efr's r017 slice 1 preview): a contained call whose covered ask is no longer
/// covered under its plan lock does not start, and the target that efrd made for its
/// `needs.write` goes with its call dir.
#[tokio::test]
async fn a_stop_by_the_cover_check_removes_the_target_that_efrd_made() {
    use efr_permissions::CoverAsk;
    use efr_protocol::{Grant, Launch};

    let (_temp, root) = canonical_temp();
    let mut settings = Settings::default();
    settings.snapshot.max_file_mib = 1;
    let launcher = ready_launcher(&root);
    let kept = kept_with(&root, &root.join("d"), settings, Some(launcher)).await;
    let app = kept_project(&kept);
    std::fs::create_dir_all(app.join("build")).unwrap();
    std::fs::write(app.join("build/out.txt"), "out\n").unwrap();
    let target = kept.home.join("out.txt");
    let mut need = home_write(&target);
    need.grants = vec![Grant::Write { path: target.clone() }];
    need.bind = Some(efr_permissions::WriteBind::MakeFile);
    need.copies = Vec::new();
    need.backup_before_write = false;
    need.covered = None;
    let input = json!({"command": "rm -r app/build && echo hi > ~/out.txt"});
    let mut call = kept_call(&kept, 2, 1, "shell", input);
    let grants = vec![Grant::Write { path: target.clone() }];
    call.context = call.context.with_launch(Launch::Contained { grants }).with_exits(vec![need]);
    let ask = CoverAsk::Path(app.join("build"));
    let answers =
        kept.toolbox.cover_facts(&call.context, std::slice::from_ref(&ask), Vec::new()).await;
    assert!(answers[0].1.is_covered(), "{answers:?}");
    std::fs::write(app.join("build/big.bin"), vec![1_u8; 2 * 1024 * 1024]).unwrap();

    let mut sink = |_: &str, _: u64| {};
    let outcome = kept.toolbox.invoke(call, &mut sink).await;

    assert!(outcome.is_error, "{outcome:?}");
    assert_eq!(outcome.output, crate::tools::COVERAGE_CHANGED);
    assert!(!target.exists(), "the target that efrd made goes with the call");
    assert!(app.join("build/out.txt").exists(), "the line did not run");
}

#[tokio::test]
async fn turn_end_counts_home_files() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "old\n").unwrap();
    let masked = kept.home.join(".aws/config");
    std::fs::create_dir_all(masked.parent().unwrap()).unwrap();
    let run = async |path: &Path, n: u128| {
        let mut write =
            call_of(2, n, "write_file", json!({"path": path, "content": "new\n"}), &kept.home);
        write.context = write.context.with_exits(vec![home_write(path)]);
        let mut sink = |_: &str, _: u64| {};
        kept.toolbox.invoke(write, &mut sink).await
    };

    run(&notes, 1).await;
    run(&masked, 2).await;
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let changes =
        kept.toolbox.turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2))).await;

    let undo = changes.undo.unwrap();
    assert_eq!(undo.home_files, 1);
    assert_eq!(undo.not_covered, ["~/.aws/config (masked)"]);
    assert!(
        changes.snapshots.iter().any(|record| record.root == "home"),
        "{:?}",
        changes.snapshots
    );
}

#[tokio::test]
async fn turn_end_not_undoable_while_a_call_runs() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let file = kept_project(&kept).join("a.txt");
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let turn = async |turn: u128| {
        let write =
            kept_call(&kept, turn, 1, "write_file", json!({"path": file, "content": "x\n"}));
        let mut sink = |_: &str, _: u64| {};
        kept.toolbox.invoke(write, &mut sink).await;
        kept.toolbox
            .turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(turn)))
            .await
    };

    let idle = turn(2).await.undo.unwrap();
    let call_dir = root.join("r/sbx").join(ConversationId::from_uuid(id(1)).to_string()).join("c1");
    std::fs::create_dir_all(&call_dir).unwrap();
    std::fs::write(call_dir.join(efr_sandbox::STARTED_FILE), "").unwrap();
    let busy = turn(3).await.undo.unwrap();

    assert!(idle.undoable, "{idle:?}");
    assert_eq!(idle.roots, [efr_protocol::RootFiles::new("app", 1)]);
    assert!(!busy.undoable, "{busy:?}");
    assert_eq!(busy.not_covered, ["app (a call still runs)"]);
    assert!(kept.toolbox.call_runs(ConversationId::from_uuid(id(1))));
}

#[tokio::test]
async fn cache_delete_is_copied_under_the_limits() {
    let (_temp, root) = canonical_temp();
    let mut settings = Settings::default();
    settings.snapshot.home_max_files = 3;
    let kept = kept(&root, settings).await;
    let cache = kept.home.join(".cache");
    std::fs::create_dir_all(cache.join("small")).unwrap();
    std::fs::write(cache.join("small/a"), "a\n").unwrap();
    std::fs::create_dir_all(cache.join("big")).unwrap();
    for n in 0..5 {
        std::fs::write(cache.join(format!("big/{n}")), "x\n").unwrap();
    }
    let call = call_of(2, 1, "shell", json!({"command": "rm -rf ~/.cache/small"}), &kept.home);

    let small =
        kept.toolbox.delete_cache_paths(&call.context, &[cache.join("small")]).await.unwrap();
    let big = kept.toolbox.delete_cache_paths(&call.context, &[cache.join("big")]).await.unwrap();

    assert_eq!(small.deleted, [cache.join("small")]);
    assert_eq!(big.deleted, [cache.join("big")]);
    let copies = copied(&kept).await;
    assert!(copies.contains(&(cache.join("small/a"), Some(b"a\n".to_vec()))), "{copies:?}");
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let changes =
        kept.toolbox.turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2))).await;
    let undo = changes.undo.unwrap();
    assert_eq!(undo.home_files, 1, "{undo:?}");
    assert!(
        undo.not_covered.contains(&"~/.cache/big (over the copy limits)".to_owned()),
        "{undo:?}"
    );
}

#[test]
fn cover_facts_read_the_projects_that_the_plan_writes() {
    use efr_config::WriteProjects;

    let home = Path::new("/home/u");
    let app = PathBuf::from("/home/u/p/app");
    let all = vec![app.clone(), PathBuf::from("/home/u")];
    // NOTE: with `turn` no other project is a write root, so a target there is never
    // covered: its line goes to the reviewer at once, not into a refusal loop.
    let turn = crate::tools::cover_projects(all.clone(), WriteProjects::Turn, home);
    assert_eq!(turn, Vec::<PathBuf>::new());
    let named = crate::tools::cover_projects(all.clone(), WriteProjects::Named, home);
    assert_eq!(
        named,
        std::slice::from_ref(&app),
        "a project at the home directory is never a root"
    );
    assert_eq!(crate::tools::cover_projects(all, WriteProjects::All, home), [app]);
}

#[tokio::test]
async fn turn_end_names_a_home_copy_whose_call_did_not_finish() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "old\n").unwrap();
    let mut write =
        call_of(2, 1, "write_file", json!({"path": notes, "content": "new\n"}), &kept.home);
    write.context = write.context.with_exits(vec![home_write(&notes)]);

    // NOTE: the copy before the call, then an interrupt drops the call before its copy
    // after.
    let copying = kept.toolbox.copy_before(&write.context).await.unwrap();
    assert!(copying.is_some());
    drop(copying);
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let changes =
        kept.toolbox.turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2))).await;

    let undo = changes.undo.unwrap();
    assert_eq!(undo.not_covered, ["~/notes.md (the call did not finish)"]);
}

/// E4: the end of a turn names the jobs that left a root not complete: the running jobs
/// of the turn by `runs`, else the jobs that wrote in a root while the turn ran by
/// `wrote in it`; a root that no job alone left not complete keeps the generic words.
#[test]
fn turn_end_names_the_jobs_that_left_a_root_not_complete() {
    let lines = [
        "app (a call did not finish)",
        "lib (a call did not finish)",
        "web (a call did not finish)",
        "doc (a snapshot failed)",
    ];
    let undo = || efr_protocol::TurnUndoInfo {
        not_covered: lines.map(str::to_owned).to_vec(),
        other_files: Some(efr_protocol::OtherFiles { files: 1, first: "x".to_owned() }),
        ..efr_protocol::TurnUndoInfo::default()
    };
    let wrote = [("app".to_owned(), vec![1]), ("lib".to_owned(), vec![2, 3])];

    let mut ended = undo();
    crate::tools::name_jobs(&mut ended, &[], &wrote);
    assert_eq!(
        ended.not_covered,
        [
            "app (job j1 wrote in it)",
            "lib (jobs j2, j3 wrote in it)",
            "web (a call did not finish)",
            "doc (a snapshot failed)",
        ]
    );
    assert!(ended.other_files.is_some(), "no job runs");

    let mut running = undo();
    crate::tools::name_jobs(&mut running, &[4, 5], &wrote);
    assert_eq!(
        running.not_covered,
        [
            "app (jobs j4, j5 run)",
            "lib (jobs j4, j5 run)",
            "web (jobs j4, j5 run)",
            "doc (a snapshot failed)",
        ]
    );
    assert_eq!(running.other_files, None, "a running job's files join later");
    let mut one = undo();
    crate::tools::name_jobs(&mut one, &[4], &[]);
    assert_eq!(one.not_covered[0], "app (job j4 runs)");
}

/// D22: a home file of the changes row needs `--force` when the newest copy that holds
/// it got no "after", as the home plan of an undo decides: a copy of an interrupted call
/// after the write counts, one before it does not.
#[tokio::test]
async fn turn_end_counts_a_home_file_whose_newest_copy_did_not_finish_as_forced() {
    for interrupted_last in [true, false] {
        let (_temp, root) = canonical_temp();
        let kept = kept(&root, Settings::default()).await;
        let notes = kept.home.join("notes.md");
        let todo = kept.home.join("todo.md");
        std::fs::write(&notes, "old\n").unwrap();
        std::fs::write(&todo, "old\n").unwrap();
        let write = |path: &Path, n: u128| {
            let input = json!({"path": path, "content": "new\n"});
            let mut write = call_of(2, n, "write_file", input, &kept.home);
            write.context = write.context.with_exits(vec![home_write(path)]);
            write
        };
        // NOTE: the copy before a call of `notes.md`, then an interrupt drops the call
        // before its copy after.
        let interrupt = async |n: u128| {
            let copying = kept.toolbox.copy_before(&write(&notes, n).context).await.unwrap();
            assert!(copying.is_some());
        };
        let mut sink = |_: &str, _: u64| {};
        if !interrupted_last {
            interrupt(1).await;
        }
        kept.toolbox.invoke(write(&notes, 2), &mut sink).await;
        kept.toolbox.invoke(write(&todo, 3), &mut sink).await;
        if interrupted_last {
            interrupt(4).await;
        }
        let id = |n: u128| uuid::Uuid::from_u128(n);
        let conversation = ConversationId::from_uuid(id(1));
        let changes = kept.toolbox.turn_changes(conversation, TurnId::from_uuid(id(2))).await;

        assert_eq!(changes.changes.unwrap().count(), 2, "interrupted last: {interrupted_last}");
        let forced = changes.undo.unwrap().forced;
        let expected =
            efr_protocol::ForcedFiles { count: 1, first: "~/notes.md".to_owned(), plain: 1 };
        let expected = interrupted_last.then_some(expected);
        assert_eq!(forced.as_deref(), expected.as_ref(), "interrupted last: {interrupted_last}");
    }
}

#[tokio::test]
async fn turn_end_reports_what_a_stopped_call_changed() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let app = kept_project(&kept);
    std::fs::write(app.join("a.txt"), "old\n").unwrap();
    std::fs::write(app.join("b.txt"), "old\n").unwrap();
    let call = kept_call(&kept, 2, 1, "shell", json!({"command": "rm a.txt"}));

    // NOTE: the snapshot before the call, then the call deletes a file and an interrupt
    // drops the call before its snapshot after.
    let before = kept.toolbox.snapshot_before(&call.context, &[]).await;
    assert!(before.as_ref().is_some_and(|(taken, _)| !taken.is_empty()));
    std::fs::remove_file(app.join("a.txt")).unwrap();
    drop(before);
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let changes =
        kept.toolbox.turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2))).await;

    let stopped = changes.stopped.expect("what the stopped call changed");
    let files: Vec<(&str, ChangeKind)> =
        stopped.files.iter().map(|file| (file.path.as_str(), file.kind)).collect();
    assert_eq!(files, [("a.txt", ChangeKind::Deleted)]);
    assert_eq!(changes.changes, Some(stopped), "the turn's changes hold the call's window");
}

#[test]
fn home_copy_masks_the_env_files_of_a_project_it_reaches() {
    let (_temp, root) = canonical_temp();
    let app = root.join("p/app");
    let other = root.join("p/other");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(app.join(".env"), "TOKEN=1\n").unwrap();
    std::fs::write(other.join(".env"), "TOKEN=2\n").unwrap();
    let globs = Settings::default().sandbox.mask_globs;
    let projects = [app.clone(), other.clone()];

    // A write exit into the other project, as with `sandbox.write_projects = "turn"`.
    let into = crate::tools::env_masks(&projects, &[app.join("notes.md")], &globs);
    assert_eq!(into, [app.join(".env")]);
    // A walk of a dir above both projects reaches both.
    let above = crate::tools::env_masks(&projects, &[root.join("p")], &globs);
    assert_eq!(above, [app.join(".env"), other.join(".env")]);
    assert!(crate::tools::env_masks(&projects, &[root.join("elsewhere")], &globs).is_empty());
}

#[tokio::test]
async fn full_call_collects_facts_without_an_available_sandbox() {
    let (_temp, root) = canonical_temp();
    let toolbox = sandboxed(&root, Settings::default()).await;
    let (sandbox, _) = toolbox.sandbox.as_ref().unwrap();
    assert!(!sandbox.current().available, "no probe ran, so the sandbox is not available");
    let app = root.join("home/p/app");
    std::fs::create_dir_all(&app).unwrap();
    let facts = async |mode: Mode, name: &str, input: serde_json::Value| {
        let mut tool_call = call(name, input, &app);
        tool_call.context = tool_call.context.with_mode(mode);
        toolbox.requirements(&tool_call).await.unwrap().facts
    };

    let shell = facts(Mode::Full, "shell", json!({"command": "cat notes.txt"})).await;
    let file = facts(Mode::Full, "write_file", json!({"path": "new.txt", "content": "x"})).await;
    let cautious = facts(Mode::Cautious, "shell", json!({"command": "cat notes.txt"})).await;

    assert!(shell.is_some(), "a full shell call gets the facts of its line");
    let file = file.unwrap();
    assert_eq!(file.target(&app.join("new.txt")), Some(None), "a new file is missing");
    assert_eq!(cautious, None, "cautious reads no facts");
}

#[tokio::test]
async fn a_full_call_counts_its_turn_as_full_work_until_the_turn_ends() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let scratch = kept.home.join("work/scratch");
    std::fs::create_dir_all(&scratch).unwrap();
    let write = |turn: u128, mode: Mode| {
        let input = json!({"path": scratch.join(format!("{turn}.txt")), "content": "x\n"});
        let mut call = call_of(turn, 1, "write_file", input, &kept.home.join("work"));
        call.context = call.context.with_mode(mode);
        call
    };
    let mut sink = |_: &str, _: u64| {};
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let conversation = ConversationId::from_uuid(id(1));

    assert!(!kept.toolbox.invoke(write(2, Mode::Auto), &mut sink).await.is_error);
    let after_auto = kept.toolbox.full.running();
    assert!(!kept.toolbox.invoke(write(3, Mode::Full), &mut sink).await.is_error);
    let after_full = kept.toolbox.full.running();
    kept.toolbox.turn_changes(conversation, TurnId::from_uuid(id(2))).await;
    let other_ended = kept.toolbox.full.running();
    kept.toolbox.turn_changes(conversation, TurnId::from_uuid(id(3))).await;

    assert!(!after_auto, "an auto call is no full work");
    assert!(after_full && other_ended, "the full turn counts until its own end");
    assert!(!kept.toolbox.full.running(), "the end of the full turn drops it");
}

#[tokio::test]
async fn full_call_marks_the_turn_undoable_outside_its_roots() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "old\n").unwrap();
    let mut write =
        call_of(2, 1, "write_file", json!({"path": notes, "content": "new\n"}), &kept.home);
    write.context = write.context.with_mode(Mode::Full).with_exits(vec![home_write(&notes)]);
    let mut sink = |_: &str, _: u64| {};

    let outcome = kept.toolbox.invoke(write, &mut sink).await;
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let changes =
        kept.toolbox.turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2))).await;

    assert!(!outcome.is_error, "{outcome:?}");
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "new\n");
    let undo = changes.undo.unwrap();
    assert_eq!(undo.home_files, 1, "the copy before the write covers the home file");
    assert!(undo.undoable, "a full turn is undoable outside its roots: {undo:?}");
}

/// The old tally of a copy after its call, with a linear search of each list: the
/// reference of the order and of the first-wins rule.
fn old_add_after(
    tally: &mut crate::tools::HomeTally,
    call: CallId,
    changed: &[efr_conversation::FileBackup],
) {
    tally.pending.retain(|(pending, _)| *pending != call);
    for backup in changed {
        match backup.reason {
            None => {
                if !tally.changed.contains(&backup.path) {
                    tally.changed.push(backup.path.clone());
                }
            }
            Some(reason) => {
                let line =
                    format!("{} ({})", backup.path.display(), crate::tools::reason_text(reason));
                if !tally.not_covered.contains(&line) {
                    tally.not_covered.push(line);
                }
            }
        }
    }
}

/// The old end of the copies of a call that wait.
fn old_end_pending(tally: &mut crate::tools::HomeTally, call: CallId, why: &str) {
    let names: Vec<String> = tally
        .pending
        .iter()
        .filter(|(pending, _)| *pending == call)
        .flat_map(|(_, names)| names.clone())
        .collect();
    tally.pending.retain(|(pending, _)| *pending != call);
    for name in names {
        let line = format!("{name} ({why})");
        if !tally.not_covered.contains(&line) {
            tally.not_covered.push(line);
        }
    }
}

/// The home file `n` of the tally tests, with no copy for `reason`.
fn backup_of(n: usize, reason: Option<efr_protocol::UndoReason>) -> efr_conversation::FileBackup {
    efr_conversation::FileBackup {
        path: PathBuf::from(format!("/home/u/d{}/f{n}.txt", n % 7)),
        backup: PathBuf::new(),
        floor: false,
        real: None,
        reason,
    }
}

mod home_tally {
    use efr_protocol::{CallId, UndoReason};
    use proptest::prelude::*;

    use super::{backup_of, old_add_after, old_end_pending};
    use crate::tools::HomeTally;

    /// One step of the home copies of a turn.
    #[derive(Debug, Clone)]
    enum Step {
        /// The copy before the call `call`, which names the targets `names`.
        Before(u8, Vec<u8>),
        /// The copy after the call, with each file `(n, why it has no copy)`.
        After(u8, Vec<(u8, Option<u8>)>),
        /// A job call leaves its copy.
        Leave(u8),
        /// A cache delete with no copy names each of its paths.
        Extend(Vec<u8>),
    }

    fn reason(n: u8) -> UndoReason {
        [UndoReason::Masked, UndoReason::OverLimit, UndoReason::Unknown][usize::from(n % 3)]
    }

    fn step() -> impl Strategy<Value = Step> {
        let call = 0_u8..4;
        prop_oneof![
            (call.clone(), prop::collection::vec(0_u8..12, 0..5))
                .prop_map(|(call, names)| Step::Before(call, names)),
            (call.clone(), prop::collection::vec((0_u8..40, prop::option::of(0_u8..3)), 0..30))
                .prop_map(|(call, files)| Step::After(call, files)),
            call.prop_map(Step::Leave),
            prop::collection::vec(0_u8..12, 0..4).prop_map(Step::Extend),
        ]
    }

    fn call(n: u8) -> CallId {
        CallId::from_uuid(uuid::Uuid::from_u128(u128::from(n) + 1))
    }

    fn name(n: u8) -> String {
        format!("~/t{n}")
    }

    proptest! {
        #[test]
        fn the_sets_keep_the_lists_that_the_linear_search_kept(
            steps in prop::collection::vec(step(), 0..40),
        ) {
            let (mut new, mut old) = (HomeTally::default(), HomeTally::default());
            for step in steps {
                match step {
                    Step::Before(n, names) => {
                        let names: Vec<String> = names.into_iter().map(name).collect();
                        new.pending.push((call(n), names.clone()));
                        old.pending.push((call(n), names));
                    }
                    Step::After(n, files) => {
                        let changed: Vec<_> = files
                            .into_iter()
                            .map(|(file, why)| backup_of(usize::from(file), why.map(reason)))
                            .collect();
                        new.add_after(call(n), &changed, |path| path.display().to_string());
                        old_add_after(&mut old, call(n), &changed);
                    }
                    Step::Leave(n) => {
                        new.end_pending(call(n), "a job wrote it");
                        old_end_pending(&mut old, call(n), "a job wrote it");
                    }
                    Step::Extend(names) => {
                        let lines: Vec<String> =
                            names.into_iter().map(|n| format!("{} (over)", name(n))).collect();
                        new.extend_not_covered(lines.clone());
                        old.not_covered.extend(lines);
                    }
                }
            }
            prop_assert_eq!(&new.changed, &old.changed);
            prop_assert_eq!(&new.not_covered, &old.not_covered);
            prop_assert_eq!(&new.pending, &old.pending);
        }
    }
}

/// The tally of the home copies of one turn whose cache delete removes a directory of
/// 200, 2,000 and 20,000 files: the delete with its copy before and after
/// (`copy_after` adds each removed file to the tally) and the end of the turn, which
/// counts them. Then the tally alone, with as many files that no copy covers and as
/// many targets of a job call that left its copy (`leave_copy`). The limit of the
/// test config is raised above the largest size. Its budget: both grow with a slope
/// below 1.3, the tally of 20,000 files takes less than 1 s, and the delete and the
/// turn end of 20,000 files less than [`HOME_TALLY_DELETE`].
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "bench: run by just bench-perf"]
async fn bench_perf_home_tally() {
    use efr_test_support::bench::Report;
    let mut report = Report::new("bench_perf_home_tally");
    let exe = std::env::current_exe().unwrap();
    let parent = exe.ancestors().nth(3).unwrap_or(Path::new(".")).join("tmp/efr-daemon-bench");
    std::fs::create_dir_all(&parent).unwrap();
    let id = |n: u128| uuid::Uuid::from_u128(n);
    let (mut delete_points, mut tally_points) = (Vec::new(), Vec::new());
    for files in [200_usize, 2_000, 20_000] {
        let label = format!("{files} files");
        let temp = tempfile::tempdir_in(&parent).unwrap();
        let root = std::fs::canonicalize(temp.path()).unwrap();
        let mut settings = Settings::default();
        settings.snapshot.home_max_files = 100_000;
        let kept = kept(&root, settings).await;
        let big = kept.home.join(".cache/big");
        for n in 0..files {
            let dir = big.join(format!("d{}", n / 100));
            std::fs::create_dir_all(&dir).unwrap();
            std::fs::write(dir.join(format!("f{n}.txt")), format!("line {n}\n")).unwrap();
        }
        let call = call_of(2, 1, "shell", json!({"command": "rm -rf ~/.cache/big"}), &kept.home);
        let start = std::time::Instant::now();
        let deleted =
            kept.toolbox.delete_cache_paths(&call.context, std::slice::from_ref(&big)).await;
        let delete_time = start.elapsed();
        assert_eq!(deleted.unwrap().deleted, std::slice::from_ref(&big), "{label}");
        let start = std::time::Instant::now();
        let changes = kept
            .toolbox
            .turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2)))
            .await;
        let end_time = start.elapsed();
        let undo = changes.undo.unwrap();
        assert_eq!(undo.home_files as usize, files, "{label}: {:?}", undo.not_covered);

        let masked: Vec<_> =
            (0..files).map(|n| backup_of(n, Some(efr_protocol::UndoReason::Masked))).collect();
        let names: Vec<String> = (0..files).map(|n| format!("~/job/f{n}.txt")).collect();
        let start = std::time::Instant::now();
        let mut tally = crate::tools::HomeTally::default();
        tally.add_after(CallId::from_uuid(id(7)), &masked, |path| path.display().to_string());
        tally.pending.push((CallId::from_uuid(id(8)), names));
        tally.end_pending(CallId::from_uuid(id(8)), "a job wrote it");
        let tally_time = start.elapsed();
        assert_eq!(tally.not_covered.len(), 2 * files, "{label}");

        report.time(&format!("{label} cache delete with its copies"), &[delete_time]);
        report.time(&format!("{label} turn end"), &[end_time]);
        report.time(&format!("{label} tally of not covered and left files"), &[tally_time]);
        report.count(&format!("{label} home files of the turn"), u64::from(undo.home_files));
        report.count(&format!("{label} not covered lines"), tally.not_covered.len() as u64);
        delete_points.push((files as u64, delete_time + end_time));
        tally_points.push((files as u64, tally_time));
        if [delete_time, end_time, tally_time].iter().any(|time| *time > Duration::from_secs(10)) {
            report.count("stopped_at_n", files as u64);
            break;
        }
    }
    let delete_slope = report.slope("cache delete and turn end slope", &delete_points);
    let tally_slope = report.slope("tally slope", &tally_points);
    report.finish();
    // The budget (wave 2): with a set beside each list of the tally, a copy that
    // changes n files adds them in O(n). The linear search of each list made both
    // quadratic.
    assert_eq!(tally_points.len(), 3, "the ladder stopped early: {tally_points:?}");
    assert!(delete_slope < 1.3, "the cache delete grows faster than linear: {delete_slope:.2}");
    assert!(tally_slope < 1.3, "the tally grows faster than linear: {tally_slope:.2}");
    let (most, time) = tally_points[tally_points.len() - 1];
    assert!(time < Duration::from_secs(1), "the tally of {most} files took {time:?}");
    let (most, time) = delete_points[delete_points.len() - 1];
    assert!(time < HOME_TALLY_DELETE, "the cache delete of {most} files took {time:?}");
}

/// The budget of the cache delete and the turn end of 20,000 files: about 1 s on a
/// busy machine; the linear search of the tally took 7 s.
const HOME_TALLY_DELETE: Duration = Duration::from_millis(3_500);
