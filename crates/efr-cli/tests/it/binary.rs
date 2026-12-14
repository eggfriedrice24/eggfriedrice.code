//! The built `efr` binary: exit codes, the environment it reads, and a whole prompt
//! against a fake daemon on a socket in a temporary directory. The clipboard fixtures
//! (`tests/fixtures/clip/`) replay to `efr clip` on a pseudo-terminal.
//!
//! The process gets a cleared environment with every efr root in a temporary
//! directory, so it never sees the real home, config or runtime directory. The fake
//! daemon speaks `efr_protocol::framing` on a plain thread; `efr-cli` may not use
//! `efr-transport`, not even here.

use std::io::{Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::os::unix::net::UnixListener;
use std::os::unix::process::ExitStatusExt as _;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use assert_cmd::Command;
use efr_protocol::{
    AdminLoginApiKey, AdminLoginApiKeyResult, AdminStatusResult, Capabilities,
    ConversationSubscribeItem, DaemonPaths, EffectiveSettings, ErrorBody, ErrorCode, Event,
    EventEnvelope, HelloResult, Method, Mode, ModelInfo, ModelSource, ModelsListResult,
    OverriddenSettings, PROTOCOL_VERSION, PromptSendResult, Seq, TurnSettings,
};

use crate::fake_daemon::Conn;

const CONVERSATION: &str = "019a9b1c-3d00-7a10-8b20-000000000001";
const TURN: &str = "019a9b1c-3d00-7a10-8b20-000000000002";

/// Temporary efr roots.
struct Roots {
    dir: tempfile::TempDir,
}

impl Roots {
    fn new() -> Roots {
        let dir = tempfile::tempdir().unwrap();
        for name in ["home", "config", "data", "state", "runtime"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        Roots { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    fn socket(&self) -> PathBuf {
        self.path("runtime").join("daemon.sock")
    }

    /// `efr` with only the variables a test gives it.
    fn efr(&self) -> Command {
        Command::from_std(self.std_efr())
    }

    /// [`Roots::efr`] as a standard command, which a test can start and signal.
    fn std_efr(&self) -> std::process::Command {
        let mut command =
            efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), self.dir.path()).into_std();
        command
            .env_clear()
            .env("HOME", self.path("home"))
            .env("EFR_CONFIG_DIR", self.path("config"))
            .env("EFR_DATA_DIR", self.path("data"))
            .env("EFR_STATE_DIR", self.path("state"))
            .env("EFR_RUNTIME_DIR", self.path("runtime"));
        command
    }

    /// A fake daemon that accepts one connection, answers its hello and runs `script`.
    fn serve(&self, script: impl FnOnce(&mut Conn) + Send + 'static) -> JoinHandle<()> {
        let listener = UnixListener::bind(self.socket()).unwrap();
        std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut conn = Conn::new(stream);
            conn.hello(&hello_result());
            script(&mut conn);
        })
    }
}

fn hello_result() -> HelloResult {
    HelloResult {
        daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
        protocol: PROTOCOL_VERSION,
        version: "0.1.0".to_owned(),
        capabilities: Capabilities::default(),
        paths: DaemonPaths::default(),
        challenge: "AAAA".to_owned(),
        prove: None,
    }
}

fn event(seq: u64, event: Event) -> ConversationSubscribeItem {
    ConversationSubscribeItem::Event(EventEnvelope {
        seq: Seq::new(seq),
        conversation_id: Some(CONVERSATION.parse().unwrap()),
        at: "2026-10-04T12:00:00Z".parse().unwrap(),
        event,
    })
}

fn stdout_of(output: &std::process::Output) -> String {
    String::from_utf8(output.stdout.clone()).unwrap()
}

fn stderr_of(output: &std::process::Output) -> String {
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn help_exits_zero_on_stdout() {
    let roots = Roots::new();
    let output = roots.efr().arg("--help").output().unwrap();
    assert_eq!(output.status.code(), Some(0));
    assert!(stdout_of(&output).contains("Usage: efr <COMMAND>"));
}

#[test]
fn an_unknown_command_exits_two_on_stderr() {
    let roots = Roots::new();
    let output = roots.efr().arg("frobnicate").output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(stderr_of(&output).contains("unrecognized subcommand 'frobnicate'"));
    assert_eq!(stdout_of(&output), "");
}

#[test]
fn an_empty_prompt_exits_two() {
    let roots = Roots::new();
    let output = roots.efr().args(["send", "--"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stderr_of(&output), "efr: the prompt is empty\n");
}

#[test]
fn without_a_daemon_status_exits_three_with_the_hint() {
    let roots = Roots::new();
    let output = roots.efr().arg("status").output().unwrap();
    assert_eq!(output.status.code(), Some(3));
    let stderr = stderr_of(&output);
    assert!(stderr.contains("no daemon listens on"), "{stderr}");
    assert!(stderr.ends_with("\n  systemctl --user start efrd\n"), "{stderr}");
}

#[test]
fn status_prints_the_daemons_health() {
    let roots = Roots::new();
    let daemon = roots.serve(|conn| {
        let (id, method) = conn.request();
        assert!(matches!(method, Method::AdminStatus(_)));
        conn.reply(
            id,
            &AdminStatusResult {
                daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
                version: "0.1.0".to_owned(),
                protocol: PROTOCOL_VERSION,
                pid: 4242,
                started_at: "2026-10-04T11:00:00Z".parse().unwrap(),
                screen_backend: "vt100".to_owned(),
                conversations: 1,
                shells: 1,
                providers: Vec::new(),
                catalog: None,
                roots: None,
                config: None,
                sandbox: None,
                sandbox_paths: None,
                full_mode: None,
                scratch: None,
            },
        );
        // NOTE: the `models` row asks for the list of each account.
        let (id, method) = conn.request();
        assert!(matches!(method, Method::ModelsList(_)));
        conn.reply(
            id,
            &ModelsListResult { models: Vec::new(), catalog: None, catalogs: Vec::new() },
        );
        conn.drain();
    });
    let output = roots.efr().arg("status").output().unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let stdout = stdout_of(&output);
    let first = format!("efrd        0.1.0 - protocol {PROTOCOL_VERSION} - up ");
    assert!(stdout.starts_with(&first), "{stdout}");
    assert!(stdout.contains(&format!(" - {}\n", roots.socket().display())), "{stdout}");
}

/// A daemon that takes one `admin.login_api_key`, answers that the key is stored and
/// hands the request to the test.
fn storing_a_key(roots: &Roots) -> (JoinHandle<()>, mpsc::Receiver<AdminLoginApiKey>) {
    let (sender, received) = mpsc::channel();
    let daemon = roots.serve(move |conn| {
        let (id, method) = conn.request();
        let Method::AdminLoginApiKey(params) = method else { panic!("{}", method.name()) };
        let result = AdminLoginApiKeyResult {
            provider: params.provider.clone(),
            key_hint: "sk-...9f3c".to_owned(),
            checked: params.check,
            active: true,
        };
        conn.reply(id, &result);
        sender.send(params).unwrap();
        conn.drain();
    });
    (daemon, received)
}

/// A key as a test spells it; it must never show in what efr prints.
const KEY: &str = "sk-proj-efr-binary-test-key-9f3c";

#[test]
fn a_key_piped_to_stdin_reaches_the_daemon_and_not_the_output() {
    let roots = Roots::new();
    let (daemon, received) = storing_a_key(&roots);
    let output = roots.efr().args(["login", "openai-api"]).write_stdin(format!("{KEY}\n")).output();
    let output = output.unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let params = received.recv().unwrap();
    assert_eq!(params.provider, "openai-api");
    assert_eq!(params.key.expose_secret(), KEY);
    assert!(params.check);
    assert_eq!(
        stdout_of(&output),
        "logged in to openai-api with key sk-...9f3c\n\
         note: OpenAI bills the API key per token; a ChatGPT plan does not cover it\n"
    );
    assert_eq!(stderr_of(&output), "checking the key...\n");
}

#[test]
fn from_env_reads_the_key_variable_of_the_cli_process() {
    let roots = Roots::new();
    let (daemon, received) = storing_a_key(&roots);
    let output = roots
        .efr()
        .args(["login", "anthropic", "--from-env", "--no-check"])
        .env("ANTHROPIC_API_KEY", KEY)
        .write_stdin("sk-ant-not-this-one\n")
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let params = received.recv().unwrap();
    assert_eq!(params.provider, "anthropic-api");
    assert_eq!(params.key.expose_secret(), KEY);
    assert!(!params.check);
    assert!(!stdout_of(&output).contains(KEY));
    assert!(!stderr_of(&output).contains(KEY));
}

#[test]
fn a_key_variable_that_is_not_set_exits_two_before_any_connection() {
    let roots = Roots::new();
    // No daemon listens: a connection would exit with three.
    let output = roots.efr().args(["login", "openai-api", "--from-env"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert!(
        stderr_of(&output).starts_with("efr: OPENAI_API_KEY is not set in this shell\n"),
        "{}",
        stderr_of(&output)
    );
}

/// A daemon that takes one prompt and answers it with `reply` or fails the turn.
fn answering(roots: &Roots, outcome: Result<&'static str, &'static str>) -> JoinHandle<()> {
    roots.serve(move |conn| {
        let (id, method) = conn.request();
        let Method::PromptSend(params) = method else { panic!("expected prompt.send") };
        assert_eq!(params.text, "why so slow?");
        assert_eq!(params.last_command.as_deref(), Some("cargo build"));
        let turn_id = TURN.parse().unwrap();
        conn.reply(
            id,
            &PromptSendResult {
                conversation_id: CONVERSATION.parse().unwrap(),
                turn_id,
                seq: Seq::new(3),
                queued: false,
                settings: None,
                route: None,
            },
        );
        let (sub, _) = conn.request();
        match outcome {
            Ok(reply) => {
                let text = reply.to_owned();
                conn.item(
                    sub,
                    &event(4, Event::AssistantMessageCompleted { turn_id, index: 0, text }),
                );
                conn.item(
                    sub,
                    &event(
                        5,
                        Event::TurnCompleted {
                            turn_id,
                            usage: None,
                            changes: None,
                            context: None,
                            stop: None,
                            undo: None,
                        },
                    ),
                );
            }
            Err(message) => {
                let error = ErrorBody::new(ErrorCode::Internal, message);
                conn.item(
                    sub,
                    &event(
                        4,
                        Event::TurnFailed {
                            turn_id,
                            error,
                            usage: None,
                            context: None,
                            changes: None,
                            undo: None,
                            account_out: None,
                        },
                    ),
                );
            }
        }
        conn.drain();
    })
}

#[test]
fn a_piped_reply_is_raw_markdown() {
    let roots = Roots::new();
    let daemon = answering(&roots, Ok("Use **sccache**."));
    let output = roots
        .efr()
        .args(["send", "--context-json", r#"{"pwd":"/srv"}"#, "--last-command", "cargo build"])
        .args(["--", "why", "so", "slow?"])
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "Use **sccache**.\n");
}

#[test]
fn the_plugins_variables_carry_the_prompt_without_arguments() {
    let roots = Roots::new();
    let daemon = answering(&roots, Ok("Use **sccache**."));
    let output = roots
        .efr()
        .arg("send")
        .env("EFR_CONTEXT", r#"{"pwd":"/srv","tty":"/dev/pts/4"}"#)
        .env("EFR_LAST_COMMAND", "cargo build")
        .env("EFR_PROMPT", "why so slow?")
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "Use **sccache**.\n");
}

#[test]
fn the_terminals_settings_reach_the_prompt_and_the_reply_has_no_first_line() {
    let roots = Roots::new();
    let daemon = roots.serve(|conn| {
        let (id, method) = conn.request();
        let Method::PromptSend(params) = method else { panic!("expected prompt.send") };
        assert_eq!(
            params.settings,
            TurnSettings {
                mode: Some(Mode::Auto),
                model: Some("gpt-5.4".to_owned()),
                provider: None,
                effort: Some("high".to_owned()),
                default_mode: false,
            }
        );
        let turn_id = TURN.parse().unwrap();
        let settings = EffectiveSettings {
            mode: Mode::Auto,
            model: "gpt-5.4".to_owned(),
            effort: Some("high".to_owned()),
            provider: None,
            many_accounts: false,
            overridden: OverriddenSettings { mode: true, model: true, effort: false },
            fallback: None,
            default_effort: None,
            mode_pick: None,
        };
        conn.reply(
            id,
            &PromptSendResult {
                conversation_id: CONVERSATION.parse().unwrap(),
                turn_id,
                seq: Seq::new(3),
                queued: false,
                settings: Some(settings),
                route: None,
            },
        );
        let (sub, _) = conn.request();
        let text = "Done.".to_owned();
        conn.item(sub, &event(4, Event::AssistantMessageCompleted { turn_id, index: 0, text }));
        conn.item(
            sub,
            &event(
                5,
                Event::TurnCompleted {
                    turn_id,
                    usage: None,
                    changes: None,
                    context: None,
                    stop: None,
                    undo: None,
                },
            ),
        );
        conn.drain();
    });
    let output = roots
        .efr()
        .arg("send")
        .env("EFR_PROMPT", "tidy up")
        .env("EFR_MODE", "auto")
        .env("EFR_MODEL", "gpt-5.4")
        .args(["--effort", "high"])
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "Done.\n");
    // A reply has no first line for its settings: the prompt corner and the status row
    // show them (DECISIONS.md, "The frame of a turn").
    assert_eq!(stderr_of(&output), "");
}

#[test]
fn an_unknown_mode_in_the_variable_exits_two_before_any_connection() {
    let roots = Roots::new();
    // No daemon listens: a connection would exit with three.
    let output = roots.efr().arg("send").env("EFR_PROMPT", "hi").env("EFR_MODE", "yolo").output();
    let output = output.unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(
        stderr_of(&output),
        "efr: EFR_MODE names the mode \"yolo\", which does not exist; choose one of: manual, \
         cautious, auto, full, default\n"
    );
}

/// A daemon that answers `models.list` with a default model and one other.
fn listing_models(roots: &Roots) -> JoinHandle<()> {
    roots.serve(|conn| {
        let (id, method) = conn.request();
        assert!(matches!(method, Method::ModelsList(_)), "{}", method.name());
        let model = |id: &str, default| ModelInfo {
            id: id.to_owned(),
            provider: None,
            efforts: vec!["low".to_owned(), "medium".to_owned(), "high".to_owned()],
            default_effort: Some("medium".to_owned()),
            default,
            source: ModelSource::Builtin,
            context_window: None,
            max_context_window: None,
            prefer_websockets: false,
            legacy: false,
        };
        conn.reply(
            id,
            &ModelsListResult {
                models: vec![model("gpt-5.5", true), model("gpt-5.4", false)],
                catalog: None,
                catalogs: Vec::new(),
            },
        );
        conn.drain();
    })
}

#[test]
fn settings_reads_the_config_file_and_the_variables() {
    let roots = Roots::new();
    let config = roots.path("config").join("config.toml");
    std::fs::write(&config, "[permissions]\nmode = \"manual\"\n[model]\neffort = \"low\"\n")
        .unwrap();
    let daemon = listing_models(&roots);
    let output = roots.efr().arg("settings").env("EFR_MODEL", "gpt-5.4").output().unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(
        stdout_of(&output),
        format!(
            "mode = manual  # {path}; choices: manual, cautious, auto, full\n\
             model = gpt-5.4  # EFR_MODEL; choices: gpt-5.5, gpt-5.4\n\
             effort = low  # {path}; choices: low, medium, high\n",
            path = config.display()
        )
    );
}

#[test]
fn settings_refuses_an_effort_the_model_does_not_take_with_two() {
    let roots = Roots::new();
    let daemon = listing_models(&roots);
    let output = roots.efr().args(["settings", "--effort=max"]).output().unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(2));
    assert_eq!(stdout_of(&output), "");
    assert_eq!(
        stderr_of(&output),
        "efr: gpt-5.5 does not take the effort \"max\" (--effort); choose one of: low, medium, \
         high\n"
    );
}

#[test]
fn a_failed_turn_exits_one_with_the_reason() {
    let roots = Roots::new();
    let daemon = answering(&roots, Err("the provider is down"));
    let output = roots
        .efr()
        .args(["send", "--last-command", "cargo build", "--", "why", "so", "slow?"])
        .output()
        .unwrap();
    daemon.join().unwrap();
    assert_eq!(output.status.code(), Some(1));
    // The view ends the turn with the failure and its reason; the command adds no
    // message (TM-Endings 21). The locale of the test is not UTF-8: the ASCII mark.
    assert_eq!(stderr_of(&output), "x failed\n  the provider is down\n");
}

#[test]
fn sigterm_while_a_turn_runs_ends_efr_by_the_signal() {
    let roots = Roots::new();
    let (subscribed, waits) = mpsc::channel();
    let daemon = roots.serve(move |conn| {
        let (id, _) = conn.request();
        let turn_id = TURN.parse().unwrap();
        conn.reply(
            id,
            &PromptSendResult {
                conversation_id: CONVERSATION.parse().unwrap(),
                turn_id,
                seq: Seq::new(3),
                queued: false,
                settings: None,
                route: None,
            },
        );
        let (sub, _) = conn.request();
        conn.item(
            sub,
            &event(
                4,
                Event::TurnStarted {
                    turn_id,
                    cwd: PathBuf::from("/srv"),
                    scope: efr_protocol::Scope::Machine,
                    settings: None,
                    unread_attachments: Vec::new(),
                },
            ),
        );
        subscribed.send(()).unwrap();
        conn.drain();
    });
    let child = roots
        .std_efr()
        .args(["send", "--", "why", "so", "slow?"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    waits.recv().unwrap();
    let pid = rustix::process::Pid::from_child(&child);
    rustix::process::kill_process(pid, rustix::process::Signal::TERM).unwrap();
    let output = child.wait_with_output().unwrap();
    daemon.join().unwrap();
    // The follow loop took the signal, wrote its last frame, and then let the signal
    // take its default action, so the shell sees SIGTERM and no message.
    assert_eq!(output.status.signal(), Some(15), "{:?}", output.status);
    assert_eq!(stderr_of(&output), "");
}

#[test]
fn sandbox_allow_lists_the_rules_and_removes_none_without_a_terminal() {
    let roots = Roots::new();
    let file = roots.path("config").join("config.toml");
    let text = "# mine\n[[sandbox.allow]]\nkind = \"write\"\nunder = \"~/notes\"\n";
    std::fs::write(&file, text).unwrap();
    let output = roots.efr().args(["sandbox", "allow"]).env("NO_COLOR", "1").output().unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    assert_eq!(stdout_of(&output), "sandbox.allow[0]  write under ~/notes\n");
    assert_eq!(
        stderr_of(&output),
        "the daemon is not running, so efr cannot say which rules are disabled\n"
    );
    let output = roots.efr().args(["sandbox", "allow", "remove", "0"]).output().unwrap();
    assert_eq!(output.status.code(), Some(2), "{}", stderr_of(&output));
    assert!(stderr_of(&output).contains("needs a terminal"), "{}", stderr_of(&output));
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
}

#[test]
fn config_show_reads_the_environment_and_the_config_file() {
    let roots = Roots::new();
    std::fs::write(roots.path("config").join("config.toml"), "[render]\ntheme = \"nord\"\n")
        .unwrap();
    let output = roots
        .efr()
        .args(["config", "show"])
        .env("NO_COLOR", "1")
        .env("EFR_OPEN_BROWSER", "on")
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let stdout = stdout_of(&output);
    let config_file = Path::new(&roots.path("config")).join("config.toml");
    assert!(
        stdout.contains(&format!("theme = \"nord\"  # {}\n", config_file.display())),
        "{stdout}"
    );
    assert!(stdout.contains("colour = \"none\"  # NO_COLOR is set\n"), "{stdout}");
    assert!(stdout.contains("formatted = false  # stdout is not a terminal; raw markdown\n"));
    assert!(stdout.contains("open_browser = true  # EFR_OPEN_BROWSER\n"));
    assert!(stdout.contains("runtime = "), "{stdout}");
    assert!(stdout.contains("  # EFR_RUNTIME_DIR\n"), "{stdout}");
}

/// A pseudo-terminal for `efr clip`: the master plays Ghostty, and `efr clip` opens the
/// slave by its path itself. The test keeps the slave open as the shell does, with no
/// echo and no line editing, as zle sets it while a widget runs; so a reply that comes
/// between two runs of `efr clip` waits in the terminal.
struct Pty {
    master: OwnedFd,
    _slave: OwnedFd,
    path: PathBuf,
}

impl Pty {
    fn new() -> Pty {
        use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
        use rustix::termios::{OptionalActions, tcgetattr, tcsetattr};
        let master =
            openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC).unwrap();
        grantpt(&master).unwrap();
        unlockpt(&master).unwrap();
        let path = PathBuf::from(ptsname(&master, Vec::new()).unwrap().to_str().unwrap());
        let flags = rustix::fs::OFlags::RDWR | rustix::fs::OFlags::NOCTTY;
        let slave = rustix::fs::open(&path, flags, rustix::fs::Mode::empty()).unwrap();
        let mut modes = tcgetattr(&slave).unwrap();
        modes.make_raw();
        tcsetattr(&slave, OptionalActions::Now, &modes).unwrap();
        Pty { master, _slave: slave, path }
    }

    fn tty(&self) -> &str {
        self.path.to_str().unwrap()
    }

    /// Plays Ghostty: it reads the read of `efr clip` to its end when `asked` (the run
    /// with no `--wait` sends one), then writes each piece of `reply` after its gap. The
    /// thread gives the read back.
    fn ghostty(&self, asked: bool, reply: Vec<(Duration, Vec<u8>)>) -> JoinHandle<Vec<u8>> {
        let mut terminal = std::fs::File::from(self.master.try_clone().unwrap());
        std::thread::spawn(move || {
            let mut request = Vec::new();
            let mut byte = [0_u8; 1];
            while asked && !request.ends_with(b"\x1b\\") {
                terminal.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            for (gap, piece) in reply {
                std::thread::sleep(gap);
                terminal.write_all(&piece).unwrap();
            }
            request
        })
    }

    /// The bytes that a program wrote to the terminal and that Ghostty did not read.
    fn unread(&self) -> Vec<u8> {
        use rustix::event::{PollFd, PollFlags, Timespec, poll};
        let mut unread = Vec::new();
        let mut chunk = [0_u8; 4096];
        loop {
            let mut fds = [PollFd::new(&self.master, PollFlags::IN)];
            if poll(&mut fds, Some(&Timespec::default())).unwrap() == 0 {
                return unread;
            }
            let read = rustix::io::read(&self.master, &mut chunk).unwrap();
            unread.extend_from_slice(&chunk[..read]);
        }
    }
}

/// One exchange of `efr clip` with Ghostty, from `tests/fixtures/clip/` (its README
/// has the format).
struct Exchange {
    /// The paste event, which the plugin gives `efr clip` in `EFR_CLIP_EVENT`.
    event: String,
    /// The exact read that `efr clip` sends.
    request: Vec<u8>,
    /// The reply of Ghostty: each piece with the gap before it.
    reply: Vec<(Duration, Vec<u8>)>,
}

impl Exchange {
    fn load(name: &str) -> Exchange {
        let bytes = std::fs::read(clip_fixture(name)).unwrap();
        let mut fields = bytes.split(|&byte| byte == 0).map(<[u8]>::to_vec);
        let event = String::from_utf8(fields.next().unwrap()).unwrap();
        let request = fields.next().unwrap();
        let mut reply = vec![(Duration::ZERO, fields.next().unwrap())];
        while let Some(gap) = fields.next() {
            let millis = String::from_utf8(gap).unwrap().parse().unwrap();
            reply.push((Duration::from_millis(millis), fields.next().unwrap()));
        }
        Exchange { event, request, reply }
    }

    /// The whole reply in writes of at most `size` bytes, `gap` apart, as a slow link
    /// splits it. The gaps of the fixture go.
    fn in_writes_of(self, size: usize, gap: Duration) -> Exchange {
        let whole =
            self.reply.iter().flat_map(|(_, piece)| piece.iter().copied()).collect::<Vec<_>>();
        let gaps = std::iter::once(Duration::ZERO).chain(std::iter::repeat(gap));
        let reply = gaps.zip(whole.chunks(size).map(<[u8]>::to_vec)).collect();
        Exchange { reply, ..self }
    }
}

/// The path of the clipboard fixture `name`.
fn clip_fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/clip").join(name)
}

impl Roots {
    /// `efr clip` with `args` on the terminal `pty` of the shell 42, for the paste
    /// `event`.
    fn clip(&self, pty: &Pty, event: &str, args: &[&str]) -> std::process::Output {
        self.clip_with(pty, event, args, |_| {})
    }

    /// [`Roots::clip`] with the command changed by `more` first.
    fn clip_with(
        &self,
        pty: &Pty,
        event: &str,
        args: &[&str],
        more: impl FnOnce(&mut std::process::Command),
    ) -> std::process::Output {
        let mut command = self.std_efr();
        more(&mut command);
        command.env("EFR_CLIP_EVENT", event).arg("clip").args(args);
        command.args(["--tty", pty.tty(), "--shell", "42"]).output().unwrap()
    }

    /// The clip file `name` of the shell 42.
    fn clip_file(&self, name: &str) -> PathBuf {
        std::fs::canonicalize(self.path("state")).unwrap().join("clips").join(name)
    }
}

#[test]
fn efr_clip_reads_a_pasted_image_on_its_terminal_into_a_clip_file() {
    let roots = Roots::new();
    let pty = Pty::new();
    let mut exchange = Exchange::load("image.bin");
    // A key typed during the read comes back after the answer.
    exchange.reply.push((Duration::ZERO, b"k".to_vec()));
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    assert_eq!(ghostty.join().unwrap(), exchange.request, "the read with the password");
    let clip = roots.clip_file("42.1.png");
    let expected = format!("file\0{}\0k", clip.display());
    assert_eq!(stdout_of(&output), expected, "{}", stderr_of(&output));
    assert_eq!(std::fs::read(&clip).unwrap(), std::fs::read(clip_fixture("image.png")).unwrap());
}

#[test]
fn efr_clip_reads_a_reply_in_small_writes_whole() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("image.bin").in_writes_of(97, Duration::from_millis(1));
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    ghostty.join().unwrap();
    let clip = roots.clip_file("42.1.png");
    assert_eq!(stdout_of(&output), format!("file\0{}\0", clip.display()));
    assert_eq!(std::fs::read(&clip).unwrap(), std::fs::read(clip_fixture("image.png")).unwrap());
}

/// Over SSH a reply comes in the pieces of the link, with gaps: every gap under the one
/// that ends a read (1 s) keeps the read going.
#[test]
fn efr_clip_reads_a_reply_that_a_slow_link_splits_with_gaps_under_a_second_whole() {
    let roots = Roots::new();
    let pty = Pty::new();
    let mut exchange = Exchange::load("image.bin").in_writes_of(512, Duration::from_millis(40));
    let middle = exchange.reply.len() / 2;
    // NOTE: 300 ms under the gap that ends a read, so a busy machine cannot end it.
    exchange.reply[middle].0 = Duration::from_millis(700);
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    ghostty.join().unwrap();
    let clip = roots.clip_file("42.1.png");
    assert_eq!(stdout_of(&output), format!("file\0{}\0", clip.display()), "{}", stderr_of(&output));
    assert_eq!(std::fs::read(&clip).unwrap(), std::fs::read(clip_fixture("image.png")).unwrap());
}

#[test]
fn efr_clip_puts_a_pasted_text_into_the_line() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("text.bin");
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    assert_eq!(ghostty.join().unwrap(), exchange.request);
    let text = std::fs::read_to_string(clip_fixture("text.txt")).unwrap();
    assert_eq!(stdout_of(&output), format!("text\0{text}\0"), "{}", stderr_of(&output));
}

#[test]
fn efr_clip_turns_the_paste_off_when_the_terminal_denies_the_read_at_once() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("denied.bin");
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    ghostty.join().unwrap();
    let message = "efr: the terminal does not allow clipboard reads (clipboard-read). \
                   Pastes on , lines are text again in this shell.";
    assert_eq!(stdout_of(&output), format!("off\0{message}\0"), "{}", stderr_of(&output));
}

/// The row while Ghostty asks for the read (LN7-Attach), in a UTF-8 locale.
const WAITING: &str =
    "efr: waiting for Ghostty: allow the clipboard read in its dialog \u{b7} esc gives up";

#[test]
fn efr_clip_answers_wait_with_no_reply_in_3_s_and_the_wait_gets_the_reply_with_no_read() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("dialog_allow.bin");
    let ghostty = pty.ghostty(true, exchange.reply);
    let utf8 = |command: &mut std::process::Command| {
        command.env("LANG", "C.UTF-8");
    };

    let first = roots.clip_with(&pty, &exchange.event, &["--can-wait"], utf8);
    assert_eq!(stdout_of(&first), format!("wait\0{WAITING}\0"), "{}", stderr_of(&first));
    let second = roots.clip(&pty, &exchange.event, &["--wait"]);

    assert_eq!(ghostty.join().unwrap(), exchange.request, "the first run sends the read");
    assert_eq!(pty.unread(), b"", "the wait sends no second read");
    let clip = roots.clip_file("42.1.png");
    assert_eq!(stdout_of(&second), format!("file\0{}\0", clip.display()));
    assert_eq!(std::fs::read(&clip).unwrap(), std::fs::read(clip_fixture("image.png")).unwrap());
}

#[test]
fn esc_gives_up_the_wait_and_a_packet_that_a_slow_link_split_after_its_esc_does_not() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("image.bin");
    let esc = vec![(Duration::from_millis(100), b"x\x1b".to_vec())];
    let ghostty = pty.ghostty(false, esc);

    let output = roots.clip(&pty, &exchange.event, &["--wait"]);

    ghostty.join().unwrap();
    assert_eq!(stdout_of(&output), "none\0\0x", "{}", stderr_of(&output));
    assert_eq!(pty.unread(), b"", "the wait sends nothing");

    let reply: Vec<u8> = exchange.reply.into_iter().flat_map(|(_, piece)| piece).collect();
    let split = vec![
        (Duration::from_millis(100), reply[..1].to_vec()),
        (Duration::from_millis(20), reply[1..].to_vec()),
    ];
    let ghostty = pty.ghostty(false, split);
    let output = roots.clip(&pty, &exchange.event, &["--wait"]);
    ghostty.join().unwrap();
    assert!(stdout_of(&output).starts_with("file\0"), "{}", stderr_of(&output));
}

/// The text of a click on Deny in the dialog of Ghostty (LN7-Attach).
const DENIED_IN_DIALOG: &str = "efr: Ghostty denied the clipboard read. Nothing was added. \
                                To allow it for good: clipboard-read = allow in the Ghostty \
                                config.";

#[test]
fn a_deny_in_the_dialog_after_a_wait_says_how_to_allow_it_and_keeps_the_paste_on() {
    let roots = Roots::new();
    let pty = Pty::new();
    let mut exchange = Exchange::load("dialog_deny.bin");
    // The click comes after the 3 s of the first byte, so the first run waits.
    exchange.reply[1].0 = Duration::from_secs(4);
    let ghostty = pty.ghostty(true, exchange.reply);

    let first = roots.clip(&pty, &exchange.event, &["--can-wait"]);
    assert!(stdout_of(&first).starts_with("wait\0"), "{}", stderr_of(&first));
    let second = roots.clip(&pty, &exchange.event, &["--wait"]);

    ghostty.join().unwrap();
    assert_eq!(stdout_of(&second), format!("error\0{DENIED_IN_DIALOG}\0"));
    assert_eq!(pty.unread(), b"");
}

#[test]
fn a_deny_that_comes_later_than_the_policy_is_a_click_in_the_dialog() {
    let roots = Roots::new();
    let pty = Pty::new();
    // The click of the capture, 1.5 s after the read: before the wait starts.
    let exchange = Exchange::load("dialog_deny.bin");
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    ghostty.join().unwrap();
    assert_eq!(stdout_of(&output), format!("error\0{DENIED_IN_DIALOG}\0"));
}

#[test]
fn a_listed_image_that_ghostty_serves_no_data_for_says_so() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("image_no_data.bin");
    let ghostty = pty.ghostty(true, exchange.reply);

    let output = roots.clip(&pty, &exchange.event, &[]);

    ghostty.join().unwrap();
    let message = "efr: Ghostty sent no data for the image on the clipboard. Nothing was added.";
    assert_eq!(stdout_of(&output), format!("error\0{message}\0"), "{}", stderr_of(&output));
}

#[test]
fn ctrl_c_gives_up_the_wait() {
    let roots = Roots::new();
    let pty = Pty::new();
    let exchange = Exchange::load("image.bin");
    let ghostty = pty.ghostty(false, vec![(Duration::from_millis(100), b"\x03".to_vec())]);

    let output = roots.clip(&pty, &exchange.event, &["--wait"]);

    ghostty.join().unwrap();
    assert_eq!(stdout_of(&output), "none\0\0", "{}", stderr_of(&output));
}

#[test]
fn efr_clip_drain_drops_a_late_reply_and_gives_the_typed_keys_back() {
    let roots = Roots::new();
    let pty = Pty::new();
    let (_, late) = Exchange::load("text.bin").reply.remove(0);
    let mut terminal = std::fs::File::from(pty.master.try_clone().unwrap());
    terminal.write_all(&[late.as_slice(), b"x"].concat()).unwrap();
    let output = roots.efr().args(["clip", "--drain", "--tty", pty.tty()]).output().unwrap();
    assert_eq!(stdout_of(&output), "\0\0x", "{}", stderr_of(&output));
    assert!(output.status.success());
}

/// `efr copy` in tmux, with its stdout on the terminal `pty` and only a fake `tmux` on
/// `PATH`, which names `set-clipboard` as `value` when efr asks for it as it must. A
/// daemon answers with a last turn whose answer is `Use **sccache**.`.
fn copy_in_tmux(roots: &Roots, pty: &Pty, value: &str) -> std::process::Output {
    use std::os::unix::fs::PermissionsExt as _;
    let bin = roots.path("bin");
    std::fs::create_dir(&bin).unwrap();
    let tmux = bin.join("tmux");
    let script = format!(
        "#!/bin/sh\n[ \"$*\" = 'show-options -gqv set-clipboard' ] || exit 1\necho {value}\n"
    );
    std::fs::write(&tmux, script).unwrap();
    std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
    let daemon = roots.serve(|conn| {
        let (id, method) = conn.request();
        let Method::ConversationHistory(_) = method else { panic!("expected history") };
        let turn_id = TURN.parse().unwrap();
        let envelope = |seq, event| EventEnvelope {
            seq: Seq::new(seq),
            conversation_id: Some(CONVERSATION.parse().unwrap()),
            at: "2026-10-04T12:00:00Z".parse().unwrap(),
            event,
        };
        let events = vec![
            envelope(
                1,
                Event::TurnStarted {
                    turn_id,
                    cwd: "/srv".into(),
                    scope: efr_protocol::Scope::Machine,
                    settings: None,
                    unread_attachments: Vec::new(),
                },
            ),
            envelope(
                2,
                Event::AssistantMessageCompleted {
                    turn_id,
                    index: 0,
                    text: "Use **sccache**.".to_owned(),
                },
            ),
        ];
        conn.reply(id, &efr_protocol::ConversationHistoryResult { events, next_cursor: None });
        conn.drain();
    });
    let terminal = std::fs::OpenOptions::new().write(true).open(pty.tty()).unwrap();
    let output = roots
        .std_efr()
        .env("PATH", &bin)
        .env("TMUX", "/tmp/tmux-1000/default,1,0")
        .args(["copy", CONVERSATION])
        .stdout(terminal)
        .output()
        .unwrap();
    daemon.join().unwrap();
    output
}

#[test]
fn efr_copy_in_tmux_without_set_clipboard_on_says_how_to_allow_it_and_writes_nothing() {
    let roots = Roots::new();
    let pty = Pty::new();
    let output = copy_in_tmux(&roots, &pty, "external");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        stderr_of(&output),
        "efr: this terminal does not take clipboard writes (OSC 52); in tmux: set -g \
         set-clipboard on\n"
    );
    assert_eq!(pty.unread(), b"", "no OSC 52 reached the terminal");
}

#[test]
fn efr_copy_in_tmux_with_set_clipboard_on_writes_the_plain_text() {
    let roots = Roots::new();
    let pty = Pty::new();
    let output = copy_in_tmux(&roots, &pty, "on");
    assert_eq!(output.status.code(), Some(0), "{}", stderr_of(&output));
    let written = String::from_utf8(pty.unread()).unwrap();
    // `Use sccache.` in base64, then the row; NO_COLOR is not set, and TERM is not, so
    // the row has the 16 colours of the terminal.
    assert_eq!(
        written,
        "\x1b]52;c;VXNlIHNjY2FjaGUu\x07\x1b[2mcopied the last answer (12 B)\x1b[0m\n"
    );
}
