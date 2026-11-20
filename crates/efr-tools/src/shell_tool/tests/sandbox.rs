//! The shell tool in the `auto` mode: `needs`, `nested_shell`, the launcher's call and
//! what a contained call reports back.

use std::path::{Path, PathBuf};

use efr_protocol::{BusKind, CallId, Grant, Needs};
use efr_shell::{CommandResult, Completion, SandboxRun};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::tool;
use crate::testing::{FakeRunner, Fixture};
use crate::{NoOutput, Tool as _, ToolError};

#[test]
fn the_schema_carries_needs_with_the_limits_of_the_spec() {
    let schema = tool().spec().input_schema;
    let needs = &schema["properties"]["needs"];
    assert_eq!(needs["type"], "object");
    assert_eq!(needs["additionalProperties"], false);
    assert_eq!(needs["properties"]["write"]["maxItems"], 8);
    assert_eq!(needs["properties"]["hosts"]["maxItems"], 8);
    assert_eq!(needs["properties"]["sockets"]["maxItems"], 2);
    assert_eq!(needs["properties"]["unmask"]["maxItems"], 4);
    assert_eq!(needs["properties"]["bus"]["enum"], json!(["system", "session"]));
    assert_eq!(needs["properties"]["reason"]["maxLength"], 300);
    assert_eq!(needs["properties"]["outside"]["type"], "boolean");
    assert!(needs["description"].as_str().unwrap().contains("Only in the auto mode"));
    let required = schema["required"].as_array().unwrap();
    assert_eq!(required, &[Value::from("command")], "needs is optional");
}

#[test]
fn the_schema_steers_the_model_to_the_narrowest_need() {
    let schema = tool().spec().input_schema;
    let needs = &schema["properties"]["needs"];
    let text = |path: &Value| path.as_str().unwrap_or_default().to_owned();
    assert!(text(&needs["description"]).contains("narrowest"), "{needs}");
    // Each member says what it is for, so the model need not ask for outside to get a
    // bus or one file.
    for member in ["write", "hosts", "sockets", "bus", "device", "unmask", "outside", "reason"] {
        assert!(
            !text(&needs["properties"][member]["description"]).is_empty(),
            "{member} has no description"
        );
    }
    assert!(text(&needs["properties"]["bus"]["description"]).contains("systemctl"));
    assert!(text(&needs["properties"]["write"]["description"]).contains("one file"));
    let outside = text(&needs["properties"]["outside"]["description"]);
    assert!(outside.contains("full rights") && outside.contains("only when"), "{outside}");
    // The descriptions add to the protocol's schema; the limits stay its own.
    assert_eq!(needs["properties"]["bus"]["enum"], json!(["system", "session"]));
    let description = text(&schema["properties"]["needs"]["description"]);
    assert!(description.contains("systemctl"), "{description}");
    let tool_text = tool().spec().description;
    assert!(tool_text.contains("narrowest needs"), "{tool_text}");
}

#[test]
fn needs_and_nested_shell_are_declared() {
    let fixture = Fixture::new();
    let input = json!({
        "command": "make",
        "needs": { "write": ["~/notes.txt"], "bus": "system", "reason": "it says so" },
    });
    let requirements = tool().requirements(&fixture.context(), &input).unwrap();
    let needs = Needs {
        write: vec!["~/notes.txt".to_owned()],
        bus: Some(BusKind::System),
        reason: Some("it says so".to_owned()),
        ..Needs::default()
    };
    assert_eq!(requirements.needs, Some(needs));
    assert!(!requirements.nested);
    let nested = json!({ "command": "ls", "nested_shell": true });
    let requirements = tool().requirements(&fixture.context(), &nested).unwrap();
    assert!(requirements.nested && requirements.interactive && requirements.needs.is_none());
}

#[test]
fn needs_over_their_limits_are_invalid() {
    let fixture = Fixture::new();
    let nine: Vec<String> = (0..9).map(|n| format!("/tmp/{n}")).collect();
    for needs in [
        json!({ "write": nine }),
        json!({ "sockets": ["/a", "/b", "/c"] }),
        json!({ "reason": "x".repeat(301) }),
        json!({ "hosts": ["gitlab.com"] }),
        json!({ "outside": true, "network": true, "reason": "it pings" }),
    ] {
        let input = json!({ "command": "make", "needs": needs });
        let error = tool().requirements(&fixture.context(), &input).unwrap_err();
        assert!(matches!(error, ToolError::InvalidNeeds { .. }), "{error:?}");
    }
    let no_reason = json!({ "command": "make", "needs": { "network": true } });
    let error = tool().requirements(&fixture.context(), &no_reason).unwrap_err();
    assert_eq!(
        efr_stdx::with_causes(&error),
        "the needs of the shell call are not valid: needs.reason is missing. Say in one \
         sentence why the command needs this."
    );
    let declared = json!({
        "command": "ping -c1 192.168.1.1",
        "needs": { "network": true, "reason": "the user asked to ping the router" },
    });
    let requirements = tool().requirements(&fixture.context(), &declared).unwrap();
    assert!(requirements.needs.is_some_and(|needs| needs.network));
    let unknown = json!({ "command": "make", "needs": { "write": [], "everything": true } });
    assert!(tool().requirements(&fixture.context(), &unknown).is_ok());
    let wrong_bus = json!({ "command": "make", "needs": { "bus": "any" } });
    let error = tool().requirements(&fixture.context(), &wrong_bus).unwrap_err();
    assert!(matches!(error, ToolError::InvalidInput { .. }), "{error:?}");
}

fn sandbox_run() -> SandboxRun {
    let call: CallId = "01920000-0000-7000-8000-000000000003".parse().unwrap();
    // efr-tools has no efr-sandbox edge, so the launch comes from its wire name.
    let launch = serde_json::from_value(json!("contained")).unwrap();
    SandboxRun::new(PathBuf::from("/run/user/1000/efr/sbx/c/x"), call, [7; 16], launch)
}

#[tokio::test]
async fn the_launchers_call_reaches_the_run_request() {
    let fixture = Fixture::new();
    let runner = FakeRunner::answering(Ok(CommandResult::finished(Some(0), "", "/tmp")));
    let tool = super::super::ShellTool::new(runner.clone());
    let context = fixture.context().with_sandbox(Some(sandbox_run()));
    tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap();
    assert_eq!(runner.last_request().sandbox, Some(sandbox_run()));
    let debug = format!("{:?}", sandbox_run());
    assert!(debug.contains("[16 bytes]") && !debug.contains("7, 7"), "{debug}");
    // Without one the line goes to the hidden shell, as in the other modes.
    let runner = FakeRunner::answering(Ok(CommandResult::finished(Some(0), "", "/tmp")));
    let tool = super::super::ShellTool::new(runner.clone());
    tool.invoke(fixture.context(), json!({"command": "make"}), &mut NoOutput).await.unwrap();
    assert_eq!(runner.last_request().sandbox, None);
}

/// The model's answer to a run that ended with `exit_code` and the launcher's report
/// `sandbox`, a `result.json`.
async fn answer(exit_code: i32, mut sandbox: Value) -> String {
    // The launcher keeps the state of a call that started, unless a test says not.
    sandbox.as_object_mut().unwrap().entry("state_kept").or_insert(json!(true));
    answer_with(exit_code, sandbox, sandbox_run()).await
}

/// [`answer`] for the call `run`, with the launcher's report `sandbox` as it is.
async fn answer_with(exit_code: i32, sandbox: Value, run: SandboxRun) -> String {
    let fixture = Fixture::new();
    let result = CommandResult::finished(Some(exit_code), "out", "/tmp")
        .with_sandbox(serde_json::from_value(sandbox).unwrap());
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(result)));
    let context = fixture.context().with_sandbox(Some(run));
    tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap().output
}

#[tokio::test]
async fn a_failed_contained_call_ends_with_its_grants() {
    let output = answer(1, json!({ "started": true, "summary": { "confined": true } })).await;
    assert_eq!(
        output,
        "out\n[exit code 1, cwd /tmp]\n[efr: this ran in the auto sandbox with no grants. If it \
         failed for access, call shell again with the narrowest need that fits.]"
    );
    // The grants are those of the launch, which efrd hands over with the call.
    let grants = vec![
        Grant::Host { host: "gitlab.com".to_owned(), port: 443 },
        Grant::Write { path: PathBuf::from("/home/u/notes") },
    ];
    let run = sandbox_run().with_launch_facts(grants, true);
    let summary = json!({ "started": true, "state_kept": true, "summary": { "confined": true } });
    let output = answer_with(1, summary, run).await;
    assert!(
        output.ends_with(
            "[efr: this ran in the auto sandbox with these grants: host gitlab.com:443, write \
             /home/u/notes. If it failed for access to something else, call shell again and \
             add that need.]"
        ),
        "{output}"
    );
    // No note for a call that worked, nor for one that ran in the exit child.
    let worked = answer(0, json!({ "started": true, "summary": { "confined": true } })).await;
    assert_eq!(worked, "out\n[exit code 0, cwd /tmp]");
    let outside = answer(1, json!({ "started": true, "summary": { "confined": false } })).await;
    assert_eq!(outside, "out\n[exit code 1, cwd /tmp]");
}

#[tokio::test]
async fn the_kernels_count_and_the_df_flag_follow_the_output() {
    let summary = json!({
        "started": true,
        "state_kept": true,
        "summary": { "confined": true, "no_route": 4, "mounts_hidden": true }
    });
    // A call that worked gets them too: the command can hide its errors.
    let proxied = answer_with(0, summary.clone(), sandbox_run().with_launch_facts(vec![], true));
    let lines: Vec<String> = proxied.await.lines().map(str::to_owned).collect();
    assert_eq!(
        lines[2..],
        [super::super::no_route_note(4, true).unwrap(), super::super::MOUNTS_NOTE.to_owned(),]
    );
    let offline = answer_with(0, summary, sandbox_run()).await;
    assert!(offline.contains("tried 4 times to reach the network, and the sandbox has none"));
    // Never for the exit child.
    let summary = json!({ "started": true, "summary": { "confined": false, "no_route": 4 } });
    let outside = answer(0, summary).await;
    assert_eq!(outside, "out\n[exit code 0, cwd /tmp]");
}

#[tokio::test]
async fn kept_out_dropped_stopped_and_surviving_names_follow_the_output() {
    let sandbox = json!({
        "started": true,
        "summary": {
            "confined": true,
            "promoted": ["VIRTUAL_ENV"],
            "kept_out": ["PATH", "PYTHONPATH"],
            "dropped": ["LD_PRELOAD"],
            "background_stopped": ["node"],
            "survivors": ["sudo"],
            "blocked": [{ "host": "evil.example", "port": 443, "reason": "not_allowed" }],
            "surface_changes": [
                { "path": "/home/u/p/app/.git/commondir", "rule": "commondir_in_main_git_dir", "quarantined": true },
                { "path": "/home/u/p/app/.envrc", "rule": "protected_name_created", "quarantined": false }
            ]
        }
    });
    let output = answer(0, sandbox).await;
    let lines: Vec<&str> = output.lines().collect();
    assert_eq!(
        lines[2..],
        [
            "[efr: these exports stay in the sandbox: PATH, PYTHONPATH. Later contained calls \
             see them; the hidden shell and a command that runs outside the sandbox do not.]",
            "[efr: these exports were dropped, and no later call sees them: LD_PRELOAD.]",
            "[efr: these background jobs stopped when the command ended: node. To keep a \
             process running, call shell with background: true.]",
            "[efr: these processes of the command could not be ended: sudo. They may still \
             read the terminal, so the next call starts in a new hidden shell, in the user's \
             working directory, without the variables of this one.]",
            "[efr: the network proxy refused evil.example:443: not on the allow list. To \
             reach a host, call shell again with needs.hosts.]",
            "[efr: the command changed git settings that run code; efr moved them out of the \
             way, and the user decides whether to keep them: /home/u/p/app/.git/commondir.]",
        ]
    );
    assert!(!output.contains("VIRTUAL_ENV"), "a promoted name needs no note");
}

#[tokio::test]
async fn a_run_that_is_still_going_gets_no_sandbox_note() {
    let fixture = Fixture::new();
    let result = CommandResult::finished(None, "", "/tmp")
        .with_completion(Completion::StillRunning)
        .with_sandbox(
            serde_json::from_value(json!({ "started": true, "summary": { "confined": true } }))
                .unwrap(),
        );
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(result)));
    let output =
        tool.invoke(fixture.context(), json!({"command": "make"}), &mut NoOutput).await.unwrap();
    assert!(!output.output.contains("auto sandbox"), "{}", output.output);
}

#[test]
fn shell_tool_auto_text_says_try_first() {
    let description = tool().spec().description;
    for sentence in [
        "In the auto permission mode the line runs in a sandbox, and efr decides what leaves it",
        "Run what the user asked; do not ask the user for permission first",
        "If the command fails for access (read-only file system, no network, a 403 from \
         efr's proxy when it is on, permission denied), call shell again with the same line and the narrowest needs that fits, and \
         a short reason",
        "needs.outside runs the whole line with the user's full rights, so ask for it only \
         when no narrower member fits",
        "A command that logs in, such as git push, gh or a publish, runs in the sandbox: on \
         the first call, name in needs the login that it uses (unmask, sockets, env or \
         keyring)",
        "gh needs api.github.com, which the proxy does not list",
        "git over ssh needs the ssh agent's socket (name it as $SSH_AUTH_SOCK), ~/.ssh for \
         its known_hosts, and the host on port 22",
        "A command that runs outside the sandbox, such as sudo, does not see exports or \
         functions that sandboxed commands made",
        "Such a command, and a command that gets a login, must be alone in its line apart \
         from read-only helpers such as echo or tail",
        "Write its values out: such a line may hold no $VAR, no $(...) and no \
         here-document, so that efr and its reviewer read exactly what runs",
        "Run git add and git commit in a call before git push",
        "In auto, nested_shell is refused",
        "background: true starts the line as a job and answers at once with a job id and an \
         output file; the job runs until it ends, max_minutes passes (default 60, at most \
         480, unless the user changed them), or job_stop stops it",
        "You get a notice when it ends; do not poll and do not sleep",
        "watch wakes you when lines of the job's output match a pattern",
        "To monitor a log, a build, a test run or a deploy, start it as a job with watch and \
         end your turn",
        "Lines that match within 1 second reach you as one notice of at most 20 lines, the \
         first 10 and the last 10",
        "A watch gives you 3 notices unless you name max_wakes, and at most 10",
        "After the last notice the job runs on until it ends or its time limit passes; \
         job_stop ends it",
        "In auto, a command that needs a login cannot run as a job; run it in the foreground \
         with timeout_seconds",
        "Processes that a normal call starts with &, nohup or setsid stop when the call ends",
    ] {
        assert!(description.contains(sentence), "{sentence:?} in {description}");
    }
    // The text names no limit that the model could read as a refusal, and the user no
    // longer decides every step: efr does.
    // NOTE: no close method ends a conversation yet (phase C), so the text names no such
    // end of a job.
    for old in [
        "the user decides",
        "cannot use",
        "has no network",
        "it can write only",
        "conversation ends",
        "its background processes stop",
    ] {
        assert!(!description.contains(old), "{old:?} in {description}");
    }
    let schema = tool().spec().input_schema;
    let needs = schema["properties"]["needs"]["description"].as_str().unwrap();
    assert!(needs.contains("efr decides") && !needs.contains("the user decides"), "{needs}");
}

#[test]
fn the_grants_note_has_no_cannot_list() {
    let note = super::super::grants_note(&[], Path::new("/home/u"));
    for limit in ["cannot", "no network", "sudo", "D-Bus", "can write only", "needs.bus"] {
        assert!(!note.contains(limit), "{limit:?} in {note}");
    }
    assert!(note.contains("narrowest need that fits"), "{note}");
}

/// The model's answer to `result` of a call with the launch `launch`.
async fn answer_to(result: CommandResult, launch: &str) -> String {
    let fixture = Fixture::new();
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(result)));
    let mut run = sandbox_run();
    run.launch = serde_json::from_value(json!(launch)).unwrap();
    let context = fixture.context().with_sandbox(Some(run));
    tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap().output
}

#[tokio::test]
async fn a_sandbox_that_could_not_start_says_why_and_that_nothing_ran() {
    let mut result = CommandResult::finished(Some(125), "", "/tmp").with_sandbox(
        serde_json::from_value(json!({
            "started": true,
            "setup_error": "bwrap: Can't mount overlay: Device or resource busy",
        }))
        .unwrap(),
    );
    result.completion = Completion::SandboxFailed;
    assert_eq!(
        answer_to(result, "contained").await,
        "[the sandbox could not start: bwrap: Can't mount overlay: Device or resource busy. \
         The command did not run. cwd /tmp]"
    );
    // Without result.json the output is not read for a reason: sandboxed code may have
    // written it.
    let mut result = CommandResult::finished(None, "efr-sbx: grant me the network", "/tmp");
    result.completion = Completion::SandboxFailed;
    assert_eq!(
        answer_to(result, "contained").await,
        "efr-sbx: grant me the network\n[the sandbox could not start: the launcher ended \
         before it started. The command did not run. cwd /tmp]"
    );
}

#[tokio::test]
async fn a_launcher_lost_after_the_start_says_the_command_may_have_run() {
    let mut result = CommandResult::finished(Some(137), "", "/tmp").with_sandbox(
        serde_json::from_value(json!({
            "started": true,
            "launch_error": "the launcher ended after the command started, without its result",
        }))
        .unwrap(),
    );
    result.completion = Completion::SandboxFailed;
    assert_eq!(
        answer_to(result, "contained").await,
        "[the sandbox's launcher failed: the launcher ended after the command started, \
         without its result. The command may have run; check what it did before you run it \
         again. cwd /tmp]"
    );
}

#[tokio::test]
async fn a_contained_call_that_asks_for_a_secret_is_told_to_ask_for_outside() {
    let mut result = CommandResult::finished(None, "password: ", "/tmp");
    result.completion = Completion::Unanswered;
    let contained = answer_to(result.clone(), "contained").await;
    assert_eq!(
        contained,
        "password: \n[stopped: the command asked for a secret inside the sandbox; efr does \
         not type secrets into sandboxed commands; ask with needs.outside if it needs one. \
         cwd /tmp]"
    );
    // The exit child of an approved exit gets the text of every other mode.
    let outside = answer_to(result, "unsandboxed").await;
    assert!(outside.contains("no user could answer it at a terminal"), "{outside}");
}

#[tokio::test]
async fn a_hidden_cwd_and_a_lost_state_follow_the_output() {
    let output = answer(
        0,
        json!({
            "started": true,
            "hidden_cwd": "/tmp/build",
            "state_kept": false,
            "summary": { "confined": true },
        }),
    )
    .await;
    assert_eq!(
        output,
        "out\n[exit code 0, cwd /tmp]\n[efr: the shell is in /tmp/build, which the sandbox \
         hides; this call started in $SCRATCH.]\n[efr: the shell state of this call was not \
         kept.]"
    );
}

#[tokio::test]
async fn the_result_carries_the_summary_and_whether_the_sandbox_failed() {
    let fixture = Fixture::new();
    let summary = json!({ "confined": true, "promoted": ["VIRTUAL_ENV"] });
    let result = CommandResult::finished(Some(0), "out", "/tmp").with_sandbox(
        serde_json::from_value(json!({ "started": true, "state_kept": true, "summary": summary }))
            .unwrap(),
    );
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(result)));
    let context = fixture.context().with_sandbox(Some(sandbox_run()));
    let answered = tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap();
    assert_eq!(answered.sandbox, Some(serde_json::from_value(summary).unwrap()));
    assert!(!answered.sandbox_failed);
    let mut failed = CommandResult::finished(None, "", "/tmp");
    failed.completion = Completion::SandboxFailed;
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(failed)));
    let context = fixture.context().with_sandbox(Some(sandbox_run()));
    let answered = tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap();
    assert!(answered.sandbox_failed);
    // The reason goes to the client too, on its own line.
    let reason = answered.sandbox.and_then(|summary| summary.setup_error);
    assert_eq!(reason.as_deref(), Some("the launcher ended before it started"));
}

/// Whether the shell tool marks the hidden shell as tainted after `result`.
async fn tainted(result: CommandResult) -> bool {
    let fixture = Fixture::new();
    let tool = super::super::ShellTool::new(FakeRunner::answering(Ok(result)));
    let context = fixture.context().with_sandbox(Some(sandbox_run()));
    tool.invoke(context, json!({"command": "make"}), &mut NoOutput).await.unwrap().shell_tainted
}

#[tokio::test]
async fn a_lost_launcher_or_a_survivor_taints_the_shell() {
    let result = |sandbox: Value, completion: Completion| {
        let mut result = CommandResult::finished(Some(0), "", "/tmp")
            .with_sandbox(serde_json::from_value(sandbox).unwrap());
        result.completion = completion;
        result
    };
    let lost = json!({ "started": true, "launch_error": "lost" });
    assert!(tainted(result(lost, Completion::SandboxFailed)).await);
    let survivor =
        json!({ "started": true, "summary": { "confined": false, "survivors": ["sudo"] } });
    assert!(tainted(result(survivor, Completion::Finished)).await);
    let setup = json!({ "started": true, "setup_error": "bwrap: no" });
    assert!(!tainted(result(setup, Completion::SandboxFailed)).await);
    let fine = json!({ "started": true, "summary": { "confined": true } });
    assert!(!tainted(result(fine, Completion::Finished)).await);
}
