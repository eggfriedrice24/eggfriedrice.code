//! The wire members of 0.0.17 from efrd to their rows (efr's r017 slice 2 plan, I1):
//! for each member, a `TestDaemon` makes the event in a real scenario, and the built
//! `efr` prints the row that the member feeds, in a pipe or on a pseudo-terminal of a
//! given width.
//!
//! The daemon runs with the shared fake launcher of `efr-test-daemon` (a `/bin/sh`
//! script in place of `efr-sbx`) and a probe that says the sandbox is ready, so a turn
//! in `auto` runs as `auto`. The model is a local Responses server that answers in
//! order. A test whose call runs in the hidden shell drives a real zsh, so it runs only
//! with `EFR_TEST_ZSH=1` (`just test-shell`, CI's shell job).
//!
//! The process of `efr` gets a cleared environment that names only the test daemon's
//! temporary roots (`smoke::efr`), so it never sees the real home, config or runtime
//! directory.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Output;
use std::sync::Arc;
use std::time::Duration;

use efr_protocol::{
    AdminProjectAdd, AdminProjectAddResult, ApprovalDecision, ApprovalRespond,
    ApprovalRespondResult, ConversationId, Event, EventEnvelope, FLOOR_CREATED, Method, Mode,
    PromptSendResult, QuestionReply, QuestionRespondResult, SandboxSurfaceRespond,
    SandboxSurfaceRespondResult, SurfaceChange, TurnInterrupt, TurnInterruptResult, TurnSettings,
};
use efr_test_daemon::{
    Client, FakeLauncher, ResponsesAnswer, ResponsesServer, TTY, TestDaemon, TestDaemonBuilder,
    answer_question, command_id, events_until,
};
use efr_test_support::{TestDirs, Wait};
use serde_json::json;

use crate::picker::{pty_of, screen_of};
use crate::smoke::{efr, ready, run, text};

/// The config of a daemon that allows full mode, also for the CLI's own load.
const ALLOW_FULL: &str = "[permissions]\nallow_full = true\n";

/// The roots of a test, the fake launcher and the model.
struct Setup {
    dirs: Arc<TestDirs>,
    fake: FakeLauncher,
    server: ResponsesServer,
}

impl Setup {
    /// A setup whose model gives `answers` in order.
    async fn new(answers: Vec<ResponsesAnswer>) -> Setup {
        let dirs = Arc::new(TestDirs::new().unwrap());
        let fake = FakeLauncher::write(&dirs.root().join("fake")).unwrap();
        let server = ResponsesServer::start().await;
        for answer in answers {
            server.push(answer);
        }
        Setup { dirs, fake, server }
    }

    /// A daemon on the roots, with the fake launcher, a ready sandbox, a fixed job
    /// environment and full mode allowed.
    fn builder(&self) -> TestDaemonBuilder {
        std::fs::create_dir_all(self.dirs.dirs().config()).unwrap();
        std::fs::write(self.dirs.dirs().config().join("config.toml"), ALLOW_FULL).unwrap();
        let env = BTreeMap::from([
            ("PATH".to_owned(), "/usr/local/bin:/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), self.dirs.home().display().to_string()),
        ]);
        TestDaemon::builder()
            .dirs(Arc::clone(&self.dirs))
            .responses(&self.server)
            .sandbox_launcher(self.fake.path())
            .probe_override(ready())
            .job_env(env)
            .config(|config| config.permissions.allow_full = true)
    }
}

/// True when the tests that drive a real zsh may run (`EFR_TEST_ZSH=1`); otherwise
/// `test` says on stderr that it skips.
#[expect(clippy::print_stderr, reason = "a skipped test says why")]
fn zsh_enabled(test: &str) -> bool {
    let on = efr_stdx::env::flag(efr_stdx::env::Var::TestZsh).unwrap_or(false);
    if !on {
        eprintln!("skipping {test}: set EFR_TEST_ZSH=1 to run the tests that drive a real zsh");
    }
    on
}

/// A call of the tool `name` with `input`.
fn call(id: &str, name: &str, input: &serde_json::Value) -> ResponsesAnswer {
    ResponsesAnswer::tool_call(id, name, input)
}

/// A call of the `shell` tool that runs `command`, in the background when `background`.
fn shell(id: &str, command: &str, background: bool) -> ResponsesAnswer {
    call(id, "shell", &json!({ "command": command, "background": background }))
}

/// A question of the model, which holds the turn until the test answers it.
fn ask(id: &str) -> ResponsesAnswer {
    let options = json!([{ "label": "Yes" }, { "label": "No" }]);
    call(id, "ask_user", &json!({ "question": "Go on?", "options": options }))
}

/// Registers the daemon's working directory as a project, so its calls take snapshots.
async fn register_cwd(daemon: &TestDaemon) {
    let client = daemon.client().await.unwrap();
    let add = Method::AdminProjectAdd(AdminProjectAdd {
        path: daemon.cwd().to_path_buf(),
        name: None,
        git_root: false,
    });
    let _: AdminProjectAddResult = client.call(add).await.unwrap();
}

/// Sends the prompt `text` with the command id `n` in `mode` from the test's terminal,
/// to `conversation` when it is given.
async fn send(
    client: &Client,
    daemon: &TestDaemon,
    conversation: Option<ConversationId>,
    n: u128,
    text: &str,
    mode: Mode,
) -> PromptSendResult {
    let Method::PromptSend(mut params) = daemon.prompt(n, text, TTY) else { unreachable!() };
    params.conversation_id = conversation;
    params.settings = TurnSettings { mode: Some(mode), ..TurnSettings::default() };
    client.call(Method::PromptSend(params)).await.unwrap()
}

/// The turn of the prompt `text` up to its end, followed as a terminal that answers:
/// each approval is allowed, each surface question leaves the change in quarantine,
/// each question of the model gets its first option, and `before_answer` runs with the
/// conversation before each answer.
///
/// NOTE: a question of the model needs a follower that answers when it comes, so a
/// turn that asks one goes to `conversation`, which the test follows before it sends.
async fn turn(
    daemon: &TestDaemon,
    conversation: Option<ConversationId>,
    n: u128,
    text: &str,
    mode: Mode,
    mut before_answer: impl AsyncFnMut(ConversationId),
) -> PromptSendResult {
    let client = daemon.client_for_tty(TTY).await.unwrap();
    let mut follow = match conversation {
        Some(id) => Some(daemon.follow_answering(&client, id).await.unwrap()),
        None => None,
    };
    let sent = send(&client, daemon, conversation, n, text, mode).await;
    let conversation = sent.conversation_id;
    let mut follow = match follow.take() {
        Some(follow) => follow,
        None => daemon.follow_answering(&client, conversation).await.unwrap(),
    };
    let mut answers = n * 100;
    loop {
        let events = events_until(&mut follow, |event| {
            event.turn_id() == Some(sent.turn_id)
                && matches!(
                    event,
                    Event::ApprovalRequested { .. }
                        | Event::SurfaceQuestionRequested { .. }
                        | Event::UserQuestionRequested { .. }
                        | Event::TurnCompleted { .. }
                        | Event::TurnFailed { .. }
                        | Event::TurnInterrupted { .. }
                )
        })
        .await
        .unwrap();
        let last = events.last().unwrap().event.clone();
        answers += 1;
        let command_id = command_id(answers);
        match last {
            Event::ApprovalRequested { call_id, .. } => {
                before_answer(conversation).await;
                let decision = ApprovalDecision::Allow;
                let answer = ApprovalRespond {
                    command_id,
                    conversation_id: conversation,
                    call_id,
                    decision,
                };
                let _: ApprovalRespondResult =
                    client.call(Method::ApprovalRespond(answer)).await.unwrap();
            }
            Event::SurfaceQuestionRequested { question_id, .. } => {
                before_answer(conversation).await;
                let answer = SandboxSurfaceRespond {
                    command_id,
                    conversation_id: conversation,
                    question_id,
                    keep: false,
                };
                let _: SandboxSurfaceRespondResult =
                    client.call(Method::SandboxSurfaceRespond(answer)).await.unwrap();
            }
            Event::UserQuestionRequested { question_id, .. } => {
                before_answer(conversation).await;
                let reply = QuestionReply::Option { index: 0 };
                let answer = answer_question(answers, conversation, question_id, reply);
                let _: QuestionRespondResult = client.call(answer).await.unwrap();
            }
            _ => return sent,
        }
    }
}

/// The events of `conversation` from its start up to the first that `stop` accepts.
async fn until(
    daemon: &TestDaemon,
    conversation: ConversationId,
    stop: impl FnMut(&Event) -> bool,
) -> Vec<EventEnvelope> {
    let client = daemon.client().await.unwrap();
    let mut follow = daemon.follow(&client, conversation).await.unwrap();
    events_until(&mut follow, stop).await.unwrap()
}

/// `efr <args>` in a pipe.
async fn efr_in_pipe(daemon: &TestDaemon, args: &[&str]) -> Output {
    let mut command = efr(daemon);
    command.args(args);
    run(command).await
}

/// The screen of `efr <args>` on a pseudo-terminal of `cols` columns, as the rows of a
/// tall vt100 screen with the trailing blanks left out.
async fn on_screen(daemon: &TestDaemon, args: &[&str], cols: u16) -> String {
    let (master, slave) = pty_of(24, cols);
    let dirs = daemon.dirs().dirs();
    let mut command = efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), daemon.cwd());
    command
        .env_clear()
        .env("HOME", daemon.dirs().home())
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime())
        .args(args)
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap());
    let status = command.status().await.unwrap();
    let bytes = screen_of(&master);
    assert!(status.success(), "{bytes:?}");
    let mut parser = vt100::Parser::new(400, cols, 0);
    parser.process(bytes.as_bytes());
    let rows: Vec<String> =
        parser.screen().contents().lines().map(|row| row.trim_end().to_owned()).collect();
    rows.join("\n").trim_end().to_owned()
}

/// `efr history <conversation>` on a pseudo-terminal of `cols` columns.
async fn history(daemon: &TestDaemon, conversation: ConversationId, cols: u16) -> String {
    on_screen(daemon, &["history", &conversation.to_string()], cols).await
}

/// True when `screen` has the row `row`, whole.
fn has_row(screen: &str, row: &str) -> bool {
    screen.lines().any(|line| line == row)
}

/// A job line that waits until the file `name` of its directory exists, then runs
/// `then`.
fn waits_for(name: &str, then: &str) -> String {
    format!("until [ -e {name} ]; do sleep 0.05; done; {then}")
}

/// Creates the file that [`waits_for`] waits for in `dir`.
fn release(dir: &Path, name: &str) {
    std::fs::write(dir.join(name), b"").unwrap();
}

/// The turn ends of `conversation` up to its `n`th.
async fn until_turn_end(daemon: &TestDaemon, conversation: ConversationId, n: usize) {
    let mut ends = 0;
    until(daemon, conversation, |event| {
        ends += usize::from(matches!(
            event,
            Event::TurnCompleted { .. } | Event::TurnFailed { .. } | Event::TurnInterrupted { .. }
        ));
        ends == n
    })
    .await;
}

/// `job_ended.command`, `job_notice_held.limit` and `limit_of`, and `job_notice.facts`.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_job_end_names_its_command_and_a_held_notice_names_its_limit() {
    let setup = Setup::new(vec![
        shell("call_job_1", &waits_for("go-1", "echo first"), true),
        shell("call_job_2", &waits_for("go-2", "echo second"), true),
        ResponsesAnswer::text("Started."),
        // The one wake turn of the hour.
        ResponsesAnswer::text("The first job ended."),
        // The next prompt's turn, which reads the held notice.
        ResponsesAnswer::text("Both jobs ended."),
    ])
    .await;
    let daemon =
        setup.builder().config(|config| config.jobs.max_wakes_per_hour = 1).start().await.unwrap();
    let sent = turn(&daemon, None, 1, "start two jobs", Mode::Auto, async |_| {}).await;
    let conversation = sent.conversation_id;
    release(daemon.cwd(), "go-1");
    until_turn_end(&daemon, conversation, 2).await;
    // NOTE: a minute later the window still holds the wake turn.
    daemon.clock().advance(Duration::from_secs(60));
    release(daemon.cwd(), "go-2");
    until(&daemon, conversation, |event| matches!(event, Event::JobNoticeHeld { .. })).await;
    turn(&daemon, Some(conversation), 2, "what happened?", Mode::Auto, async |_| {}).await;

    let screen = history(&daemon, conversation, 100).await;
    // `job_ended.command`: the row of each end names its command.
    let first = "  ✓ job j1 ended after 0s · until [ -e go-1 ]; do sleep 0.05; done; echo first";
    let second =
        "  ✓ job j2 ended after 1m 00s · until [ -e go-2 ]; do sleep 0.05; done; echo second";
    assert!(has_row(&screen, first), "{screen}");
    // `job_notice_held.limit` and `limit_of`: the held row names the limit of the
    // conversation and its number.
    let held = "  · job j2 waits for your next prompt · this conversation reached its 1 notice \
                turn this hour";
    assert!(has_row(&screen, held), "{screen}");
    // `job_notice.facts`: the notice that rides in the next prompt's turn is the row of
    // the job at the start of that turn, not the note of 0.0.16.
    let rows: Vec<&str> = screen.lines().collect();
    let prompt = rows.iter().position(|row| row.starts_with("› what happened?")).unwrap();
    let ends: Vec<usize> = (0..rows.len()).filter(|&at| rows[at] == second).collect();
    assert_eq!(ends.len(), 2, "the end, and the notice that the turn reads: {screen}");
    assert!(ends[1] > prompt, "{screen}");
    assert!(!screen.contains("the model also reads a notice"), "{screen}");
    daemon.stop().await.unwrap();
}

/// `UploadInfo.reason` (the chip of `efr send`), `Attachment.reason` (the chip of
/// `efr history`) and `reason_limit` of both.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_attachment_that_goes_as_a_path_says_why_with_its_limit() {
    let setup = Setup::new(vec![ResponsesAnswer::text("Read.")]).await;
    let daemon = setup.builder().start().await.unwrap();
    // A PDF of a browser print with 101 pages, one more than efr sends as content, and
    // a cut PNG.
    let pdf = "%PDF-1.4\n1 0 obj\n<< /Type /Catalog /Pages 2 0 R >>\nendobj\n\
               2 0 obj\n<< /Type /Pages /Kids [] /Count 101 >>\nendobj\n\
               trailer\n<< /Size 3 /Root 1 0 R >>\n%%EOF\n";
    std::fs::write(daemon.cwd().join("manual.pdf"), pdf).unwrap();
    std::fs::write(daemon.cwd().join("shot.png"), b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap();
    let context = json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();
    let prompt = "read @manual.pdf and @shot.png";

    let sent = efr_in_pipe(&daemon, &["send", "--context-json", &context, "--", prompt]).await;

    assert!(sent.status.success(), "{}", text(&sent.stderr));
    let pdf = "@ pdf manual.pdf 152 B as a path - over 100 pages";
    let png = "@ image shot.png 16 B as a path - broken image";
    let chips = text(&sent.stderr);
    assert!(has_row(&chips, pdf) && has_row(&chips, png), "{chips}");
    let screen = on_screen(&daemon, &["history"], 100).await;
    assert!(has_row(&screen, "  @ pdf manual.pdf 152 B as a path · over 100 pages"), "{screen}");
    assert!(has_row(&screen, "  @ image shot.png 16 B as a path · broken image"), "{screen}");
    daemon.stop().await.unwrap();
}

/// `tool_call_completed.refusal_kind`: the rows of a refusal fit its words from the
/// kind at a narrow width.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_line_carries_the_kind_of_its_refusal_to_its_row() {
    let needs = json!({ "env": ["TOOL_TOKEN"], "reason": "the push reads the token" });
    let setup = Setup::new(vec![
        call("call_1", "shell", &json!({ "command": "just check && git push", "needs": needs })),
        shell("call_2", "rm -rf ~", false),
        ResponsesAnswer::text("Both were refused."),
        shell("call_3", "rm -rf \"$BUILD\"/*", false),
        ResponsesAnswer::text("Refused too."),
    ])
    .await;
    let daemon = setup.builder().start().await.unwrap();
    let sent = turn(&daemon, None, 1, "push it and clean up", Mode::Auto, async |_| {}).await;
    let conversation = sent.conversation_id;
    turn(&daemon, Some(conversation), 2, "clean the build", Mode::Full, async |_| {}).await;

    let wide = history(&daemon, conversation, 100).await;
    let login =
        "  ! $ just check && git push  refused · a command that gets a login must run alone";
    assert!(has_row(&wide, login), "{wide}");
    assert!(has_row(&wide, "  ! $ rm -rf ~  refused · deletes ~ (your home directory)"), "{wide}");
    // The kind `one_command` gives the short words; the kind `delete` cuts the command
    // first, then drops the parenthesis, then names no variable.
    let narrow = history(&daemon, conversation, 60).await;
    let one = "  ! $ just check && git push  refused · one command only";
    let cut = "  ! $ rm -rf…LD\"/*  refused · deletes / if $BUILD is empty";
    assert!(has_row(&narrow, one) && has_row(&narrow, cut), "{narrow}");
    let narrowest = history(&daemon, conversation, 40).await;
    let home = "  ! $ rm -rf ~  refused · deletes ~";
    let build = "  ! $ rm…  refused · deletes / if empty";
    assert!(has_row(&narrowest, home) && has_row(&narrowest, build), "{narrowest}");
    daemon.stop().await.unwrap();
}

/// `TurnUndoInfo.forced`: a file that another program changed between two calls of
/// the turn needs `efr undo --force`, and the row under the changes row says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_file_that_another_program_changed_too_names_what_needs_force() {
    if !zsh_enabled("a_file_that_another_program_changed_too_names_what_needs_force") {
        return;
    }
    let setup = Setup::new(vec![
        ResponsesAnswer::text("Hello."),
        shell("call_1", "echo two > a.txt", false),
        ask("call_2"),
        shell("call_3", "echo two > b.txt", false),
        ResponsesAnswer::text("Done."),
    ])
    .await;
    let daemon = setup.builder().local_pty().start().await.unwrap();
    register_cwd(&daemon).await;
    let a = daemon.cwd().join("a.txt");
    std::fs::write(&a, "one\n").unwrap();
    let first = turn(&daemon, None, 1, "hello", Mode::Full, async |_| {}).await;
    let conversation = first.conversation_id;
    turn(&daemon, Some(conversation), 2, "write two files", Mode::Full, async |_| {
        // NOTE: while the question holds the turn, another program changes the file of
        // the first call.
        std::fs::write(&a, "three\n").unwrap();
    })
    .await;

    let screen = history(&daemon, conversation, 100).await;
    // `forced.plain` counts what plain undo reverts, and `count` and `first` name the
    // rest.
    let changes = "  2 files changed  +2 -1  a.txt, b.txt · efr undo reverts 1";
    let force = "  1 also changed by another program · a.txt · efr undo --force reverts it";
    assert!(has_row(&screen, changes) && has_row(&screen, force), "{screen}");
    daemon.stop().await.unwrap();
}

/// `SurfaceChange.does` and `dir`: the question of a new protected folder names the
/// folder and what it does.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_new_protected_folder_says_what_it_does_in_its_question() {
    if !zsh_enabled("a_new_protected_folder_says_what_it_does_in_its_question") {
        return;
    }
    let setup = Setup::new(vec![
        shell("call_1", "mkdir -p ~/.config/autostart", false),
        ResponsesAnswer::text("It stays in quarantine."),
    ])
    .await;
    let change = SurfaceChange {
        path: setup.dirs.home().join(".config/autostart"),
        rule: FLOOR_CREATED.to_owned(),
        key: None,
        quarantined: true,
        does: None,
        dir: true,
    };
    setup.fake.surface(&[change]).unwrap();
    // NOTE: with no reviewer, the user answers the question of the quarantine.
    let builder = setup.builder().local_pty();
    let daemon = builder.config(|config| config.classifier.enabled = false).start().await.unwrap();
    let sent = turn(&daemon, None, 1, "start it at login", Mode::Auto, async |_| {}).await;

    let id = sent.conversation_id.to_string();
    let rows = efr_in_pipe(&daemon, &["history", &id]).await;
    assert!(rows.status.success(), "{}", text(&rows.stderr));
    let rows = text(&rows.stdout);
    // `dir` makes the subject a folder, and `does` says what it does.
    let question = "  question: keep the new folder that the last command made: \
                    ~/.config/autostart (a program in it runs at login); moved to quarantine";
    assert!(has_row(&rows, question), "{rows}");
    assert!(has_row(&rows, "  the new folder stays in quarantine, from the shell"), "{rows}");
    daemon.stop().await.unwrap();
}

/// `ShellStatusResult.call`, `tool_call_completed.interrupted` and
/// `turn_interrupted.stopped_call`: `efr shell` names the call of the turn that the
/// hidden shell runs, and after the interrupt the row of the call stays with what it
/// changed.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn efr_shell_names_the_running_call_and_its_interrupt_keeps_its_row() {
    if !zsh_enabled("efr_shell_names_the_running_call_and_its_interrupt_keeps_its_row") {
        return;
    }
    let setup = Setup::new(vec![shell("call_1", "echo one > a.txt; sleep 30", false)]).await;
    let daemon = setup.builder().local_pty().start().await.unwrap();
    register_cwd(&daemon).await;
    let client = daemon.client_for_tty(TTY).await.unwrap();
    let sent = send(&client, &daemon, None, 1, "write and wait", Mode::Full).await;
    let a = daemon.cwd().join("a.txt");
    Wait::new("the call wrote its file").until(|| a.exists()).await.unwrap();
    let id = sent.conversation_id.to_string();

    let shell = efr_in_pipe(&daemon, &["shell", &id]).await;

    assert!(shell.status.success(), "{}", text(&shell.stderr));
    // NOTE: the time comes from the daemon's test clock, which stands still.
    let line = text(&shell.stdout);
    let call = "the hidden shell runs a call of the turn: echo one > a.txt; sleep 30 (for ";
    assert!(line.starts_with(call), "{line}");
    assert!(line.ends_with("); answer it in its turn view\n"), "{line}");
    let interrupt = Method::TurnInterrupt(TurnInterrupt {
        command_id: command_id(2),
        conversation_id: sent.conversation_id,
        turn_id: Some(sent.turn_id),
        resend_steers: Vec::new(),
        resend_as: None,
        withdraw_steers: Vec::new(),
        withdraw: Vec::new(),
    });
    let _: TurnInterruptResult = client.call(interrupt).await.unwrap();
    until_turn_end(&daemon, sent.conversation_id, 1).await;

    let screen = history(&daemon, sent.conversation_id, 100).await;
    let row = "  ■ $ echo one > a.txt; sleep 30  interrupted · new a.txt +1";
    assert!(has_row(&screen, row), "{screen}");
    assert!(has_row(&screen, "  ■ interrupted  ctx 0%"), "{screen}");
    drop(client);
    daemon.stop().await.unwrap();
}

/// `HeldConfig.loosens` with `projects.toml`: a project added while full work runs is
/// held, and `efr project add` and `efr status` say so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_added_during_full_work_is_held_and_efr_status_names_projects_toml() {
    let setup = Setup::new(vec![
        ResponsesAnswer::text("Hello."),
        call("call_1", "write_file", &json!({ "path": "a.txt", "content": "two\n" })),
        ask("call_2"),
        ResponsesAnswer::text("Done."),
    ])
    .await;
    let daemon = setup.builder().start().await.unwrap();
    let other = setup.dirs.create_dir("home/p/other").unwrap();
    let first = turn(&daemon, None, 1, "hello", Mode::Auto, async |_| {}).await;
    let mut seen = Vec::new();
    turn(&daemon, Some(first.conversation_id), 2, "write a", Mode::Full, async |_| {
        // NOTE: the question holds the full turn, so its work still runs.
        let added = efr_in_pipe(&daemon, &["project", "add", &other.display().to_string()]).await;
        let status = efr_in_pipe(&daemon, &["status"]).await;
        seen.push((added, status));
    })
    .await;
    let [(added, status)] = seen.try_into().unwrap();
    let sentence = "projects.toml changed while a full turn ran, and the change adds a \
                    project. If you did not make this change, take it out of the file. Then \
                    run efr config reload.";
    assert!(added.status.success(), "{}", text(&added.stderr));
    assert_eq!(text(&added.stdout), "added the project other  ~/p/other\n");
    assert!(has_row(&text(&added.stderr), &format!("efr: {sentence}")), "{}", text(&added.stderr));
    let status = text(&status.stdout);
    assert!(has_row(&status, &format!("config held  {sentence}")), "{status}");
    daemon.stop().await.unwrap();
}
