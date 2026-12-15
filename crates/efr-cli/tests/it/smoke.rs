//! The built `efr` binary against a real daemon: `efr --help`, `efr status`, an
//! `efr send` round trip, the model list and turn settings as `efr models`,
//! `efr settings`, `efr send` and `efr config reload` meet them, `efr undo` of a turn
//! that wrote a file, off a terminal and on one, and `efr send --mode full` with the
//! undo of its write outside the project, with a `TestDaemon` serving in this process.
//!
//! The process gets a cleared environment that names only the test daemon's temporary
//! roots, so it never sees the real home, config or runtime directory. The daemon's
//! model is the real OpenAI provider against a local Responses server, which answers
//! whatever the prompt is.

use std::process::Output;

use assert_cmd::Command;
use efr_protocol::{
    AdminProjectAdd, AdminProjectAddResult, ApprovalDecision, ApprovalRespond,
    ApprovalRespondResult, ConversationsList, ConversationsListResult, Event, Method, Mode,
    ModelsList, ModelsListResult, PromptSendResult, TurnId, TurnSettings,
};
use efr_test_daemon::{
    ResponsesAnswer, ResponsesServer, TTY, TestDaemon, command_id, events_until,
};
use pretty_assertions::assert_eq;

/// `efr` with only the variables that point it at `daemon`.
pub(crate) fn efr(daemon: &TestDaemon) -> Command {
    let dirs = daemon.dirs().dirs();
    let mut command = Command::new(env!("CARGO_BIN_EXE_efr"));
    command
        .env_clear()
        .current_dir(daemon.cwd())
        .env("HOME", daemon.dirs().home())
        .env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime());
    command
}

/// Runs `command` off the runtime's workers, which must keep serving the daemon.
pub(crate) async fn run(mut command: Command) -> Output {
    tokio::task::spawn_blocking(move || command.output().unwrap()).await.unwrap()
}

pub(crate) fn text(bytes: &[u8]) -> String {
    String::from_utf8(bytes.to_vec()).unwrap()
}

#[test]
fn help_is_a_snapshot() {
    let output = Command::new(env!("CARGO_BIN_EXE_efr")).env_clear().arg("--help").output();
    let output = output.unwrap();

    assert!(output.status.success());
    insta::assert_snapshot!(text(&output.stdout));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn status_reports_the_running_daemon() {
    let daemon = TestDaemon::start().await.unwrap();

    let output = run({
        let mut command = efr(&daemon);
        command.arg("status");
        command
    })
    .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    let stdout = text(&output.stdout);
    assert!(stdout.starts_with("efrd "), "{stdout}");
    assert!(stdout.contains("\naccounts "), "{stdout}");
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_prints_the_models_answer_and_exits_when_the_turn_ends() {
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("Hello from **efr**."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let context = serde_json::json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();

    let output = run({
        let mut command = efr(&daemon);
        command.args(["send", "--context-json", &context, "--", "say hello"]);
        command
    })
    .await;

    assert!(output.status.success(), "{}", text(&output.stderr));
    assert_eq!(text(&output.stdout).trim_end(), "Hello from **efr**.", "raw markdown off a tty");
    let [request] = server.received().try_into().unwrap();
    let input = request.body["input"].to_string();
    assert!(input.contains("say hello"), "{input}");
    daemon.stop().await.unwrap();
}

/// A pseudo-terminal pair: the master, which plays the person and the screen, and the
/// slave, which `efr` gets as stdin, stdout and stderr.
fn pty() -> (std::os::fd::OwnedFd, std::os::fd::OwnedFd) {
    super::picker::pty_of(24, 80)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_a_terminal_keys_typed_ahead_go_to_the_input_row_and_back_to_the_shell() {
    use rustix::termios::{InputModes, LocalModes, tcgetattr};
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("Hello from **efr**."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let context = serde_json::json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();
    let drafts = tempfile::tempdir().unwrap();
    let draft = drafts.path().join("drafts").join("4242");
    let (master, slave) = pty();
    // Typed while the shell starts efr, before any line was read: the line discipline
    // keeps them.
    rustix::io::write(&master, b"and the docs").unwrap();
    let mut command = efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), daemon.cwd());
    let dirs = daemon.dirs().dirs();
    command
        .env_clear()
        .env("HOME", daemon.dirs().home())
        .env("TERM", "xterm-256color")
        // NOTE: a UTF-8 locale, so the row's mark is `›`; without one it is `>`.
        .env("LANG", "C.UTF-8")
        .env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime())
        .env("EFR_DRAFT_FILE", &draft)
        .args(["send", "--context-json", &context, "--", "say hello"])
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave.try_clone().unwrap());

    let status = command.status().await.unwrap();

    let mut screen = Vec::new();
    rustix::io::ioctl_fionbio(&master, true).unwrap();
    let mut buffer = [0_u8; 4096];
    while let Ok(read) = rustix::io::read(&master, &mut buffer) {
        if read == 0 {
            break;
        }
        screen.extend_from_slice(&buffer[..read]);
    }
    let screen = String::from_utf8_lossy(&screen).into_owned();
    assert!(status.success(), "{screen}");
    assert!(screen.contains("\u{203a}"), "the input row showed: {screen:?}");
    assert!(screen.contains("\x1b[?2004h") && screen.contains("\x1b[?2004l"), "{screen:?}");
    assert_eq!(std::fs::read_to_string(&draft).unwrap(), "and the docs");
    // The terminal is back in its mode for the shell.
    let mode = tcgetattr(&slave).unwrap();
    assert!(mode.local_modes.contains(LocalModes::ICANON | LocalModes::ECHO));
    assert!(mode.input_modes.contains(InputModes::ICRNL));
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn new_starts_a_conversation_only_with_a_first_prompt() {
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("A fresh start."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let context = serde_json::json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();
    let new = |words: &[&str]| {
        let mut command = efr(&daemon);
        command.args(["new", "--context-json", &context, "--"]).args(words);
        command
    };

    let bare = run(new(&[])).await;
    assert_eq!(bare.status.code(), Some(2), "{}", text(&bare.stderr));
    let client = daemon.client().await.unwrap();
    let list = || async {
        let method =
            Method::ConversationsList(ConversationsList { cursor: None, limit: None, tty: None });
        client.call::<ConversationsListResult>(method).await.unwrap().conversations
    };
    assert!(list().await.is_empty(), "a bare new records nothing");

    let started = run(new(&["start", "over"])).await;
    assert!(started.status.success(), "{}", text(&started.stderr));
    assert_eq!(text(&started.stdout).trim_end(), "A fresh start.");
    let conversations = list().await;
    assert_eq!(conversations.len(), 1);
    assert_eq!(conversations[0].tty.as_deref(), Some(TTY));
    drop(client);
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn models_and_settings_read_the_model_list_as_the_daemon_writes_it() {
    let daemon = TestDaemon::start().await.unwrap();
    let client = daemon.client().await.unwrap();
    let list: ModelsListResult =
        client.call(Method::ModelsList(ModelsList::default())).await.unwrap();
    drop(client);
    let efr_with = |args: &[&str]| {
        let mut command = efr(&daemon);
        command.args(args);
        command
    };

    let names = run(efr_with(&["models", "--names"])).await;
    assert!(names.status.success(), "{}", text(&names.stderr));
    let ids: Vec<&str> = list.models.iter().map(|model| model.id.as_str()).collect();
    assert_eq!(text(&names.stdout).lines().collect::<Vec<_>>(), ids);

    // A model other than the default, and the last effort it takes.
    let other = list.models.iter().find(|model| !model.default && !model.efforts.is_empty());
    let other = other.expect("the built-in list holds more than the default");
    let effort = other.efforts.last().unwrap();
    let accepted = run(efr_with(&["settings", "--model", &other.id, "--effort", effort])).await;
    assert!(accepted.status.success(), "{}", text(&accepted.stderr));
    let shown = text(&accepted.stdout);
    assert!(shown.contains(&format!("model = {}", other.id)), "{shown}");
    assert!(shown.contains(&format!("effort = {effort}")), "{shown}");

    let unknown = run(efr_with(&["settings", "--model", &other.id, "--effort", "nonesuch"])).await;
    assert_eq!(unknown.status.code(), Some(2), "{}", text(&unknown.stderr));
    assert!(text(&unknown.stderr).contains(effort.as_str()), "the choices are named");
    let model = run(efr_with(&["settings", "--model", "no-such-model"])).await;
    assert_eq!(model.status.code(), Some(2), "{}", text(&model.stderr));
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_turn_uses_its_prompts_settings_and_after_a_reload_the_new_defaults() {
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("First."));
    server.push(ResponsesAnswer::text("Second."));
    let daemon = TestDaemon::builder().subscription(&server).start().await.unwrap();
    let client = daemon.client().await.unwrap();
    let list: ModelsListResult =
        client.call(Method::ModelsList(ModelsList::default())).await.unwrap();
    drop(client);
    let default = list.models.iter().find(|model| model.default).unwrap();
    let other = list.models.iter().find(|model| !model.default && model.efforts.len() > 1);
    let other = other.expect("a second model with efforts");
    let (asked, reloaded) = (&other.efforts[1], &default.efforts[0]);
    let context = serde_json::json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();
    let send = |words: &[&str]| {
        let mut command = efr(&daemon);
        command.args(["send", "--context-json", &context]).args(words);
        command
    };

    let first =
        run(send(&["--mode", "manual", "--model", &other.id, "--effort", asked, "--", "one"]))
            .await;
    assert!(first.status.success(), "{}", text(&first.stderr));
    // A reply has no first line for its settings: the prompt corner and the status row
    // show them.
    assert!(!text(&first.stderr).contains("mode manual"), "{}", text(&first.stderr));

    let file = daemon.dirs().dirs().config().join("config.toml");
    // NOTE: the provider stays in the file, or the reload goes back to the default.
    let config = format!("[model]\nprovider = \"openai-subscription\"\neffort = \"{reloaded}\"\n");
    std::fs::write(&file, config).unwrap();
    let reload = run({
        let mut command = efr(&daemon);
        command.args(["config", "reload"]);
        command
    })
    .await;
    assert!(reload.status.success(), "{}", text(&reload.stderr));
    // NOTE: a new conversation, since one keeps the model that its prompt picked.
    let second = run({
        let mut command = efr(&daemon);
        command.args(["new", "--context-json", &context, "--", "two"]);
        command
    })
    .await;
    assert!(second.status.success(), "{}", text(&second.stderr));

    let [one, two] = server.received().try_into().unwrap();
    assert_eq!(one.body["model"], other.id.as_str());
    assert_eq!(one.body["reasoning"]["effort"], asked.as_str());
    assert_eq!(two.body["model"], default.id.as_str(), "the config's model in a new conversation");
    assert_eq!(two.body["reasoning"]["effort"], reloaded.as_str(), "the reloaded effort");
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn project_add_list_rename_icon_and_remove_change_the_registry_through_the_daemon() {
    let daemon = TestDaemon::start().await.unwrap();
    let app = daemon.dirs().home().join("app");
    std::fs::create_dir_all(&app).unwrap();
    let real = std::fs::canonicalize(&app).unwrap();
    let registry = daemon.dirs().dirs().config().join("projects.toml");
    let efr_with = |args: &[&str]| {
        let mut command = efr(&daemon);
        command.args(args);
        command
    };
    let app_arg = app.to_str().unwrap();

    let added = run(efr_with(&["project", "add", app_arg])).await;
    assert!(added.status.success(), "{}", text(&added.stderr));
    // The root with `~` for the HOME that efr runs with, as TM-Scope 21 writes it.
    let shown = match real.strip_prefix(daemon.dirs().home()) {
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => real.display().to_string(),
    };
    assert_eq!(text(&added.stdout), format!("added the project app  {shown}\n"));
    let file = std::fs::read_to_string(&registry).unwrap();
    assert!(file.contains(&format!("root = \"{}\"", real.display())), "{file}");

    let listed = run(efr_with(&["project", "list"])).await;
    assert!(listed.status.success(), "{}", text(&listed.stderr));
    assert_eq!(text(&listed.stdout), format!("app  {}\n", real.display()));

    let again = run(efr_with(&["project", "add", app_arg])).await;
    assert_eq!(again.status.code(), Some(1));
    assert!(text(&again.stderr).contains("registered twice"), "{}", text(&again.stderr));

    let renamed = run(efr_with(&["project", "rename", "app 🍳", app_arg])).await;
    assert!(renamed.status.success(), "{}", text(&renamed.stderr));
    assert_eq!(text(&renamed.stdout), format!("renamed the project app 🍳  {shown}\n"));
    let listed = run(efr_with(&["project", "list"])).await;
    assert_eq!(text(&listed.stdout), format!("app 🍳  {}\n", real.display()));
    let corner = daemon.dirs().dirs().runtime().join("projects.tsv");
    assert_eq!(std::fs::read_to_string(corner).unwrap(), format!("{}\tapp 🍳\n", real.display()));
    let elsewhere = daemon.dirs().home().join("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let unknown = run(efr_with(&["project", "rename", "x", elsewhere.to_str().unwrap()])).await;
    assert_eq!(unknown.status.code(), Some(1));
    assert!(
        text(&unknown.stderr).contains("efr project list shows the roots"),
        "{}",
        text(&unknown.stderr)
    );

    let icon = run(efr_with(&["project", "icon", "🍳", app_arg])).await;
    assert!(icon.status.success(), "{}", text(&icon.stderr));
    assert_eq!(text(&icon.stdout), format!("set the icon of the project app 🍳 to 🍳  {shown}\n"));
    let listed = run(efr_with(&["project", "list"])).await;
    assert_eq!(text(&listed.stdout), format!("🍳 app 🍳  {}\n", real.display()));
    let corner = daemon.dirs().dirs().runtime().join("projects.tsv");
    assert_eq!(
        std::fs::read_to_string(&corner).unwrap(),
        format!("{}\tapp 🍳\t🍳\n", real.display())
    );
    let file = std::fs::read_to_string(&registry).unwrap();
    assert!(file.ends_with("name = \"app 🍳\"\nicon = \"🍳\"\n"), "{file}");
    let joined = run(efr_with(&["project", "icon", "👩\u{200d}💻", app_arg])).await;
    assert_eq!(joined.status.code(), Some(1));
    assert_eq!(
        text(&joined.stderr),
        "efr: 👩\u{200d}💻 joins 2 emoji. zsh and the terminal count its width differently. Use one emoji or symbol.\n"
    );
    let cleared = run(efr_with(&["project", "icon", "--clear", app_arg])).await;
    assert!(cleared.status.success(), "{}", text(&cleared.stderr));
    assert_eq!(text(&cleared.stdout), format!("removed the icon of the project app 🍳  {shown}\n"));
    assert_eq!(std::fs::read_to_string(&corner).unwrap(), format!("{}\tapp 🍳\n", real.display()));
    assert_eq!(std::fs::read_to_string(&registry).unwrap(), file.replace("icon = \"🍳\"\n", ""));

    let removed = run(efr_with(&["project", "remove", app_arg])).await;
    assert!(removed.status.success(), "{}", text(&removed.stderr));
    assert_eq!(text(&removed.stdout), format!("removed the project app 🍳  {shown}\n"));
    let empty = run(efr_with(&["project", "list"])).await;
    assert!(text(&empty.stdout).starts_with("no project is registered"), "{}", text(&empty.stdout));
    daemon.stop().await.unwrap();
}

/// A daemon whose working directory is a registered project with `a.txt` (`one`), after
/// one turn in `cautious` whose model wrote `two` into it with `write_file`; the server,
/// the daemon and the turn.
async fn after_a_turn_that_wrote_a_file() -> (ResponsesServer, TestDaemon, TurnId) {
    let server = ResponsesServer::start().await;
    let input = serde_json::json!({ "path": "a.txt", "content": "two\n" });
    server.push(ResponsesAnswer::tool_call("call_write_1", "write_file", &input));
    server.push(ResponsesAnswer::text("Done."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let client = daemon.client().await.unwrap();
    let add = Method::AdminProjectAdd(AdminProjectAdd {
        path: daemon.cwd().to_path_buf(),
        name: None,
        git_root: false,
    });
    let _: AdminProjectAddResult = client.call(add).await.unwrap();
    std::fs::write(daemon.cwd().join("a.txt"), "one\n").unwrap();
    let client = daemon.client_for_tty(TTY).await.unwrap();
    let Method::PromptSend(mut params) = daemon.prompt(1, "set a to two", TTY) else {
        unreachable!()
    };
    params.settings = TurnSettings { mode: Some(Mode::Cautious), ..TurnSettings::default() };
    let sent: PromptSendResult = client.call(Method::PromptSend(params)).await.unwrap();
    let mut follow = daemon.follow(&client, sent.conversation_id).await.unwrap();
    let mut answers = 100;
    loop {
        let events = events_until(&mut follow, |event| {
            matches!(event, Event::ApprovalRequested { .. } | Event::TurnCompleted { .. })
        })
        .await
        .unwrap();
        let Event::ApprovalRequested { call_id, .. } = events.last().unwrap().event.clone() else {
            break;
        };
        answers += 1;
        let answer = Method::ApprovalRespond(ApprovalRespond {
            command_id: command_id(answers),
            conversation_id: sent.conversation_id,
            call_id,
            decision: ApprovalDecision::Allow,
        });
        let _: ApprovalRespondResult = client.call(answer).await.unwrap();
    }
    assert_eq!(std::fs::read_to_string(daemon.cwd().join("a.txt")).unwrap(), "two\n");
    (server, daemon, sent.turn_id)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn undo_previews_lists_applies_and_redoes_a_turn() {
    let (_server, daemon, turn_id) = after_a_turn_that_wrote_a_file().await;
    let a = daemon.cwd().join("a.txt");
    let undo = |args: &[&str]| {
        let mut command = efr(&daemon);
        command.arg("undo").args(args);
        command
    };
    let read = || std::fs::read_to_string(&a).unwrap();
    let head = format!("undo turn {turn_id}: set a to two\n");
    let which = "the newest conversation; efr undo --conversation <id> undoes in another\n";

    let listed = run(undo(&["--list"])).await;
    assert!(listed.status.success(), "{}", text(&listed.stderr));
    let row = text(&listed.stdout);
    assert!(row.starts_with(&turn_id.to_string()) && row.trim_end().ends_with("set a to two"));
    assert!(!row.contains("undone"), "{row}");

    let preview = run(undo(&["--dry-run"])).await;
    assert!(preview.status.success(), "{}", text(&preview.stderr));
    assert_eq!(
        text(&preview.stdout),
        format!(
            "{head}restore     a.txt\nwrites outside the project are not covered in a manual \
             turn\nempty directories and special files do not come back\n"
        ),
        "a cautious turn says what no copy covers"
    );
    assert_eq!(text(&preview.stderr), which, "a muted line says which conversation");
    assert_eq!(read(), "two\n", "a dry run changes nothing");

    let asked = run(undo(&[])).await;
    assert_eq!(asked.status.code(), Some(2), "{}", text(&asked.stderr));
    assert!(text(&asked.stdout).starts_with(&head), "the preview shows first");
    assert!(
        text(&asked.stderr).ends_with("efr: efr undo needs a terminal or --yes; nothing changed\n"),
        "{}",
        text(&asked.stderr)
    );
    assert_eq!(read(), "two\n");

    let applied = run(undo(&["--yes"])).await;
    assert!(applied.status.success(), "{}", text(&applied.stderr));
    assert!(
        text(&applied.stdout).contains("undone: 1 file restored\n"),
        "{}",
        text(&applied.stdout)
    );
    let note = "empty directories and special files do not come back";
    assert_eq!(text(&applied.stdout).matches(note).count(), 1, "the preview's notes show once");
    assert_eq!(read(), "one\n");
    let listed = run(undo(&["--list"])).await;
    assert!(text(&listed.stdout).contains("  undone  "), "{}", text(&listed.stdout));

    let redone = run(undo(&["--redo", "--yes"])).await;
    assert!(redone.status.success(), "{}", text(&redone.stderr));
    let report = text(&redone.stdout);
    assert!(report.starts_with(&format!("redo the undo of turn {turn_id}: set a to two\n")));
    assert!(report.contains("redone: 1 file restored\n"), "{report}");
    assert_eq!(read(), "two\n");
    let again = run(undo(&["--redo", "--yes"])).await;
    assert_eq!(again.status.code(), Some(1), "{}", text(&again.stderr));
    assert!(text(&again.stderr).contains("efr undo changed nothing"), "{}", text(&again.stderr));
    daemon.stop().await.unwrap();
}

/// Runs `efr undo` on a terminal against `daemon` and types `key` once it asks; what
/// the terminal showed and how `efr` ended.
async fn undo_on_a_terminal(daemon: &TestDaemon, key: u8) -> (String, std::process::ExitStatus) {
    let (master, slave) = pty();
    let mode = slave.try_clone().unwrap();
    let mut command =
        efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), daemon.cwd()).into_std();
    let dirs = daemon.dirs().dirs();
    command
        .env_clear()
        .env("HOME", daemon.dirs().home())
        .env("TERM", "xterm-256color")
        .env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime())
        .arg("undo")
        .stdin(slave.try_clone().unwrap())
        .stdout(slave.try_clone().unwrap())
        .stderr(slave);
    let mut child = command.spawn().unwrap();
    drop(command);
    let (screen, status) = tokio::task::spawn_blocking(move || {
        rustix::io::ioctl_fionbio(&master, true).unwrap();
        let mut screen = Vec::new();
        let mut buffer = [0_u8; 4096];
        let mut drain = |screen: &mut Vec<u8>| {
            while let Ok(read) = rustix::io::read(&master, &mut buffer) {
                if read == 0 {
                    break;
                }
                screen.extend_from_slice(&buffer[..read]);
            }
        };
        let mut answered = false;
        // NOTE: the key thread drops keys typed before it reads (a key typed ahead must
        // not answer a question), so the key goes only once the terminal is out of
        // canonical mode.
        let reads_keys = || {
            !rustix::termios::tcgetattr(&mode)
                .unwrap()
                .local_modes
                .contains(rustix::termios::LocalModes::ICANON)
        };
        // NOTE: at most 10 s; the key goes only once the question shows.
        for _ in 0..1000 {
            drain(&mut screen);
            if !answered
                && String::from_utf8_lossy(&screen).contains("undo? y = yes, n = no")
                && reads_keys()
            {
                rustix::io::write(&master, &[key]).unwrap();
                answered = true;
            }
            if let Some(status) = child.try_wait().unwrap() {
                drain(&mut screen);
                return (String::from_utf8_lossy(&screen).into_owned(), Some(status));
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let _ = child.kill();
        (String::from_utf8_lossy(&screen).into_owned(), None)
    })
    .await
    .unwrap();
    let status = status.unwrap_or_else(|| panic!("efr undo did not end: {screen:?}"));
    (screen, status)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn on_a_terminal_undo_asks_and_takes_the_turn_back_only_on_y() {
    let (_server, daemon, _) = after_a_turn_that_wrote_a_file().await;
    let a = daemon.cwd().join("a.txt");

    let (screen, status) = undo_on_a_terminal(&daemon, b'n').await;
    assert!(status.success(), "{screen}");
    assert!(screen.contains("restore     a.txt"), "the preview: {screen:?}");
    assert!(screen.contains("nothing changed"), "{screen:?}");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "two\n", "{screen:?}");

    let (screen, status) = undo_on_a_terminal(&daemon, b'y').await;
    assert!(status.success(), "{screen}");
    let asked = screen.find("undo? y = yes, n = no").unwrap();
    let done = screen.find("undone: 1 file restored").unwrap();
    assert!(asked < done, "{screen:?}");
    assert_eq!(std::fs::read_to_string(&a).unwrap(), "one\n", "{screen:?}");
    daemon.stop().await.unwrap();
}

/// A sandbox that the probe found ready, so a turn in `auto` runs as `auto`.
pub(crate) fn ready() -> efr_protocol::SandboxStatus {
    efr_protocol::SandboxStatus {
        available: true,
        reason: None,
        fix: None,
        landlock_abi: Some(10),
        errata: Some(0xf),
        bwrap: Some(std::path::PathBuf::from("/usr/bin/bwrap")),
        bwrap_version: Some("0.13.0".to_owned()),
        cache_mode: efr_protocol::CacheMode::Tmp,
        network_mode: efr_protocol::NetworkMode::None,
        warnings: Vec::new(),
        netview: false,
        netview_off: false,
        proxy: false,
        bus_proxy: false,
        bus_proxy_off: None,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn efr_jobs_stop_works() {
    let server = ResponsesServer::start().await;
    // NOTE: a short sleep, so a failed test leaves no long process; the stop ends it.
    let input = serde_json::json!({ "command": "echo job-out; sleep 20", "background": true });
    server.push(ResponsesAnswer::tool_call("call_job_1", "shell", &input));
    server.push(ResponsesAnswer::text("Started."));
    let dirs = std::sync::Arc::new(efr_test_support::TestDirs::new().unwrap());
    let fake = efr_test_daemon::FakeLauncher::write(&dirs.root().join("fake")).unwrap();
    let env = std::collections::BTreeMap::from([
        ("PATH".to_owned(), "/usr/local/bin:/usr/bin:/bin".to_owned()),
        ("HOME".to_owned(), dirs.home().display().to_string()),
    ]);
    let daemon = TestDaemon::builder()
        .dirs(std::sync::Arc::clone(&dirs))
        .responses(&server)
        .sandbox_launcher(fake.path())
        .probe_override(ready())
        .job_env(env)
        .start()
        .await
        .unwrap();
    let client = daemon.client_for_tty(TTY).await.unwrap();
    let Method::PromptSend(mut params) = daemon.prompt(1, "start the job", TTY) else {
        unreachable!()
    };
    params.settings = TurnSettings { mode: Some(Mode::Auto), ..TurnSettings::default() };
    let sent: PromptSendResult = client.call(Method::PromptSend(params)).await.unwrap();
    let mut follow = daemon.follow(&client, sent.conversation_id).await.unwrap();
    let events = events_until(&mut follow, |event| matches!(event, Event::TurnCompleted { .. }))
        .await
        .unwrap();
    let output = events
        .iter()
        .find_map(|envelope| match &envelope.event {
            Event::JobStarted { job, .. } => Some(job.output.clone()),
            _ => None,
        })
        .expect("the call started a job");
    efr_test_support::Wait::new("the job wrote its first line")
        .until(|| std::fs::read_to_string(&output).is_ok_and(|text| text.contains("job-out")))
        .await
        .unwrap();
    let jobs = |args: &[&str]| {
        let mut command = efr(&daemon);
        command.arg("jobs").args(args);
        command
    };

    let listed = run(jobs(&[])).await;
    assert!(listed.status.success(), "{}", text(&listed.stderr));
    let row = text(&listed.stdout);
    let row = row.lines().nth(1).unwrap_or_default();
    // NOTE: the test daemon's clock stands still in the past, so the time limit may
    // read as passed.
    assert!(row.starts_with("j1   running  ends "), "{row}");
    // NOTE: a test daemon never moves itself into a cgroup, so the job says why it has
    // none (ADR 0021).
    assert!(
        row.trim_end().ends_with(
            "echo job-out; sleep 20  (no cgroup: efrd does not run as its systemd unit)"
        ),
        "{row}"
    );

    let stopped = run(jobs(&["stop", "j1"])).await;
    assert!(stopped.status.success(), "{}", text(&stopped.stderr));
    let report = text(&stopped.stdout);
    // NOTE: the mark of the row and its dot follow the locale of the test (`■` or `#`,
    // `·` or `-`); the row ends with the command of the job's end.
    let first = report.lines().next().unwrap_or_default();
    assert!(first.contains(" job j1 stopped by you "), "{report}");
    assert!(first.ends_with(" echo job-out; sleep 20"), "{report}");
    assert!(report.contains("\n  \u{2502} job-out\n"), "the tail shows: {report}");

    let listed = run(jobs(&["list"])).await;
    assert!(
        text(&listed.stdout)
            .lines()
            .nth(1)
            .unwrap_or_default()
            .starts_with("j1   stopped by you  ended "),
        "{}",
        text(&listed.stdout)
    );

    let unknown = run(jobs(&["stop", "j9"])).await;
    assert_eq!(unknown.status.code(), Some(1), "{}", text(&unknown.stderr));
    drop(follow);
    drop(client);
    daemon.stop().await.unwrap();
}

/// `efr jobs stop` at a prompt of the conversation's terminal shows the row of the
/// job's end, and that terminal gets no notice line of the end: the user sees the row
/// once. The built `efr` runs with stdin on a pty, as at a prompt, so its hello names
/// that terminal. The stop wakes the model, and the line of that turn's end shows that
/// efrd decided the notice of the job's end before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn efr_jobs_stop_at_a_prompt_leaves_no_notice_of_the_end() {
    let (_master, slave) = crate::picker::pty_of(24, 100);
    let tty = rustix::termios::ttyname(&slave, Vec::new()).unwrap();
    let tty = tty.to_str().unwrap().to_owned();
    let server = ResponsesServer::start().await;
    let input = serde_json::json!({ "command": "echo job-out; sleep 20", "background": true });
    server.push(ResponsesAnswer::tool_call("call_job_1", "shell", &input));
    server.push(ResponsesAnswer::text("Started."));
    server.push(ResponsesAnswer::text("The job stopped."));
    let dirs = std::sync::Arc::new(efr_test_support::TestDirs::new().unwrap());
    let fake = efr_test_daemon::FakeLauncher::write(&dirs.root().join("fake")).unwrap();
    let env = std::collections::BTreeMap::from([
        ("PATH".to_owned(), "/usr/local/bin:/usr/bin:/bin".to_owned()),
        ("HOME".to_owned(), dirs.home().display().to_string()),
    ]);
    let daemon = TestDaemon::builder()
        .dirs(std::sync::Arc::clone(&dirs))
        .responses(&server)
        .sandbox_launcher(fake.path())
        .probe_override(ready())
        .job_env(env)
        .start()
        .await
        .unwrap();
    let client = daemon.client_for_tty(&tty).await.unwrap();
    let Method::PromptSend(mut params) = daemon.prompt(1, "start the job", &tty) else {
        unreachable!()
    };
    params.settings = TurnSettings { mode: Some(Mode::Auto), ..TurnSettings::default() };
    let sent: PromptSendResult = client.call(Method::PromptSend(params)).await.unwrap();
    let mut follow = daemon.follow(&client, sent.conversation_id).await.unwrap();
    let events = events_until(&mut follow, |event| matches!(event, Event::TurnCompleted { .. }))
        .await
        .unwrap();
    let output = events
        .iter()
        .find_map(|envelope| match &envelope.event {
            Event::JobStarted { job, .. } => Some(job.output.clone()),
            _ => None,
        })
        .expect("the call started a job");
    efr_test_support::Wait::new("the job wrote its first line")
        .until(|| std::fs::read_to_string(&output).is_ok_and(|text| text.contains("job-out")))
        .await
        .unwrap();
    // NOTE: the view of the prompt has ended, as at a waiting prompt.
    drop((follow, client));

    // NOTE: assert_cmd takes no fd for stdin, so this is `efr` of [`efr`] as a std
    // command.
    let roots = dirs.dirs();
    let mut stop = std::process::Command::new(env!("CARGO_BIN_EXE_efr"));
    stop.env_clear()
        .current_dir(daemon.cwd())
        .env("HOME", dirs.home())
        .env("EFR_CONFIG_DIR", roots.config())
        .env("EFR_DATA_DIR", roots.data())
        .env("EFR_STATE_DIR", roots.state())
        .env("EFR_RUNTIME_DIR", roots.runtime())
        .args(["jobs", "stop", "j1"])
        .stdin(slave);
    let stopped = tokio::task::spawn_blocking(move || stop.output().unwrap()).await.unwrap();
    assert!(stopped.status.success(), "{}", text(&stopped.stderr));
    assert!(text(&stopped.stdout).contains(" job j1 stopped by you "), "{}", text(&stopped.stdout));

    let name = tty.trim_start_matches("/dev/").replace('/', "-");
    let notices = dirs.dirs().runtime().join("notices").join(name);
    efr_test_support::Wait::new("the line of the end of the job notice turn")
        .until(|| {
            std::fs::read_to_string(&notices)
                .is_ok_and(|text| text.contains("job notice turn finished"))
        })
        .await
        .unwrap();
    let lines = std::fs::read_to_string(&notices).unwrap();
    assert!(!lines.contains("stopped by you"), "one row of the end, not two: {lines:?}");
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn send_in_full_mode_then_undo_takes_back_a_write_outside_the_project() {
    let dirs = std::sync::Arc::new(efr_test_support::TestDirs::new().unwrap());
    let notes = dirs.home().join("notes.txt");
    std::fs::write(&notes, "old\n").unwrap();
    let server = ResponsesServer::start().await;
    let input = serde_json::json!({ "path": notes, "content": "new\n" });
    server.push(ResponsesAnswer::tool_call("call_write_1", "write_file", &input));
    server.push(ResponsesAnswer::text("Done."));
    // NOTE: the gate key in the file too, so the CLI's own config load sees it.
    std::fs::create_dir_all(dirs.dirs().config()).unwrap();
    std::fs::write(dirs.dirs().config().join("config.toml"), "[permissions]\nallow_full = true\n")
        .unwrap();
    let daemon = TestDaemon::builder()
        .dirs(std::sync::Arc::clone(&dirs))
        .responses(&server)
        .config(|config| config.permissions.allow_full = true)
        .start()
        .await
        .unwrap();
    let context = serde_json::json!({ "pwd": daemon.cwd(), "tty": TTY }).to_string();

    let sent = run({
        let mut command = efr(&daemon);
        command.args(["send", "--mode", "full", "--context-json", &context, "--", "new notes"]);
        command
    })
    .await;

    assert!(sent.status.success(), "{}", text(&sent.stderr));
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "new\n", "it ran with no question");
    let undone = run({
        let mut command = efr(&daemon);
        command.args(["undo", "--yes"]);
        command
    })
    .await;
    assert!(undone.status.success(), "{}", text(&undone.stderr));
    assert!(text(&undone.stdout).contains("undone: "), "{}", text(&undone.stdout));
    assert_eq!(std::fs::read_to_string(&notes).unwrap(), "old\n");
    daemon.stop().await.unwrap();
}
