use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_permissions::{
    AllowFloor, AllowRule, AutoSupport, ConversationPolicy, DecisionInput, Effect, Engine,
    Locations, Requirements,
};
use efr_protocol::{
    AdminConfigReload, AdminConfigReloadResult, AdminStatus, AdminStatusResult, CacheMode,
    CommandId, ConfigFileError, HELD_PROJECTS, HeldConfig, Method, Mode, NetworkMode, Origin,
    ProjectId, PromptSend, PromptSendResult, RootSource, SandboxStatus, Scope, ShellContext,
    TurnId, TurnSettings,
};
use efr_scope::Registry;
use efr_stdx::time::Clock;
use efr_test_support::{TestClock, TestDirs};
use pretty_assertions::assert_eq;
use tokio::sync::watch;

use super::{
    FILE_DURING_FULL, Hold, Outcome, Reloads, Request, follow_probes, hold, notice, probes_again,
};
use crate::full::FullTurns;
use crate::testing::{RawClient, Running, deps, logged, serve_with};
use crate::{ScreenChoice, Settings};

const TTY: &str = "/dev/pts/9";

fn config_file(dirs: &TestDirs) -> PathBuf {
    dirs.dirs().config().join("config.toml")
}

async fn start(dirs: &TestDirs, clock: &TestClock) -> Running {
    serve_with(Settings::default(), deps(dirs, clock)).await
}

async fn reload(socket: &Path) -> AdminConfigReloadResult {
    let (mut client, _) = RawClient::hello(socket, None).await;
    client.call(Method::AdminConfigReload(AdminConfigReload {})).await.unwrap()
}

async fn status(socket: &Path) -> AdminStatusResult {
    let (mut client, _) = RawClient::hello(socket, None).await;
    client.call(Method::AdminStatus(AdminStatus {})).await.unwrap()
}

fn error(message: &str) -> ConfigFileError {
    ConfigFileError { message: message.to_owned(), line: Some(2), column: Some(1), key: None }
}

#[test]
fn a_new_error_is_told_once() {
    let none = Outcome::default();
    let broken = Outcome { error: Some(error("bad")), ..Outcome::default() };
    let keyed = Outcome {
        error: Some(ConfigFileError { key: Some("shell.login".to_owned()), ..error("worse") }),
        ..Outcome::default()
    };

    assert_eq!(
        notice(&none, &broken).as_deref(),
        Some("efr: config.toml has an error; the old settings stay: bad (line 2)")
    );
    assert_eq!(notice(&broken, &broken), None);
    assert_eq!(
        notice(&broken, &keyed).as_deref(),
        Some("efr: config.toml has an error; the old settings stay: worse (shell.login, line 2)")
    );
    assert_eq!(notice(&broken, &none), None, "a fixed file needs no notice");
}

#[test]
fn new_keys_that_wait_for_a_restart_are_told_once() {
    let none = Outcome::default();
    let screen = Outcome { restart_needed: vec!["screen".to_owned()], ..Outcome::default() };
    let both = Outcome {
        restart_needed: vec!["screen".to_owned(), "anthropic.cache_ttl".to_owned()],
        ..Outcome::default()
    };

    assert_eq!(notice(&none, &screen).as_deref(), Some("efr: restart efrd to apply: screen"));
    assert_eq!(notice(&screen, &screen), None);
    assert_eq!(
        notice(&screen, &both).as_deref(),
        Some("efr: restart efrd to apply: screen, anthropic.cache_ttl")
    );
    assert_eq!(notice(&both, &none), None);
}

#[tokio::test]
async fn a_reloaded_model_name_of_another_company_is_warned_about() {
    let warning = "model.name is a model of another company than model.provider";
    assert!(!logged().contains(warning));
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;

    std::fs::write(config_file(&dirs), "[model]\nname = \"gpt-5.4\"\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    assert!(!logged().contains(warning), "gpt-5.4 is a model of the running provider");

    std::fs::write(config_file(&dirs), "[model]\nname = \"claude-opus-5-5\"\n").unwrap();
    let result = reload(&daemon.socket).await;

    assert!(result.applied, "the file is valid; only its turns fail");
    let log = logged();
    let line = log.lines().find(|line| line.contains(warning)).unwrap_or_else(|| panic!("{log}"));
    assert!(line.contains("model=claude-opus-5-5"), "{line}");
    assert!(line.contains("provider=openai-subscription"), "{line}");
    assert!(line.contains("set [model] name to a model of openai-subscription"), "{line}");
}

/// The warning of `[model] name = "claude-opus-5-5"` under the default provider.
const FOREIGN: &str = "[model] name claude-opus-5-5 is a model of Anthropic, but [model] \
                       provider is openai-subscription, so a turn that does not name its own \
                       model fails without a login to Anthropic; log in to Anthropic with efr \
                       login anthropic, set [model] name to a model of openai-subscription, or \
                       remove it";

#[tokio::test]
async fn reload_reply_carries_the_foreign_model_warning() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;

    std::fs::write(config_file(&dirs), "[model]\nname = \"claude-opus-5-5\"\n").unwrap();
    let result = reload(&daemon.socket).await;

    assert!(result.applied, "the file is valid; only its turns fail");
    assert_eq!(result.warnings, [FOREIGN]);
    daemon.stop().await;
}

#[tokio::test]
async fn unchanged_foreign_model_warns_once() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let foreign = "[model]\nname = \"claude-opus-5-5\"\n";
    std::fs::write(config_file(&dirs), foreign).unwrap();

    // The watcher can see one save twice, and a later save can change another key: only
    // the reload that changed the name warns.
    let mut warned = 0;
    for text in [foreign, foreign, &format!("{foreign}effort = \"high\"\n")] {
        std::fs::write(config_file(&dirs), text).unwrap();
        let result = reload(&daemon.socket).await;
        assert!(result.applied, "{result:?}");
        warned += result.warnings.iter().filter(|warning| *warning == FOREIGN).count();
    }
    assert_eq!(warned, 1);

    // A fixed name warns no more, and the same foreign name again warns once more.
    std::fs::write(config_file(&dirs), "[model]\nname = \"gpt-5.4\"\n").unwrap();
    assert_eq!(reload(&daemon.socket).await.warnings, Vec::<String>::new());
    std::fs::write(config_file(&dirs), foreign).unwrap();
    assert_eq!(reload(&daemon.socket).await.warnings, [FOREIGN]);
    daemon.stop().await;
}

#[tokio::test]
async fn reload_that_turns_the_bus_filter_off_warns_once() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let off = "efr's bus filter is off: dbus.proxy is false; read-only system queries such as \
               hostnamectl go to the reviewer";

    std::fs::write(config_file(&dirs), "[dbus]\nproxy = false\n").unwrap();
    assert_eq!(reload(&daemon.socket).await.warnings, [off]);
    assert_eq!(reload(&daemon.socket).await.warnings, Vec::<String>::new(), "it stays off");
    daemon.stop().await;
}

#[tokio::test]
async fn a_valid_file_applies_to_the_settings_and_the_engine_follows_the_rules() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let engine_before = Arc::clone(&daemon.engine.borrow());

    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 5\n[model]\nname = \"gpt-5.4\"\n")
        .unwrap();
    let result = reload(&daemon.socket).await;

    assert_eq!(
        result,
        AdminConfigReloadResult {
            applied: true,
            error: None,
            restart_needed: vec![],
            warnings: Vec::new()
        }
    );
    let settings = Arc::clone(&daemon.settings.borrow());
    assert_eq!(settings.shell.idle_minutes, 5);
    assert_eq!(settings.model.name.as_deref(), Some("gpt-5.4"));
    assert!(Arc::ptr_eq(&engine_before, &daemon.engine.borrow()), "no rule changed");

    let rule = "[[permissions.rules]]\naction = \"execute\"\nresource = { command = { program = \"cargo\" } }\neffect = \"allow\"\n";
    std::fs::write(config_file(&dirs), rule).unwrap();
    let result = reload(&daemon.socket).await;

    assert!(result.applied);
    assert!(!Arc::ptr_eq(&engine_before, &daemon.engine.borrow()), "a new engine was sent");
    assert_eq!(daemon.settings.borrow().permissions.rules.rules().len(), 1);
    assert_eq!(daemon.settings.borrow().shell.idle_minutes, 60, "a removed key is its default");
    daemon.stop().await;
}

#[tokio::test]
async fn a_reload_of_undo_sends_an_engine_with_the_new_support_and_warns() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    assert!(daemon.engine.borrow().support().undo, "undo is on by default");

    std::fs::write(config_file(&dirs), "[undo]\nenabled = false\n").unwrap();
    let result = reload(&daemon.socket).await;
    assert!(result.applied);
    assert!(result.warnings.contains(&crate::engine::UNDO_OFF.to_owned()), "{result:?}");
    let off = *daemon.engine.borrow().support();
    // NOTE: `sandbox.ask_destructive` has no effect since 0.0.15 (efr's r014 plan, 5.5):
    // the reload warns, and undo works again.
    std::fs::write(config_file(&dirs), "[sandbox]\nask_destructive = \"always\"\n").unwrap();
    let result = reload(&daemon.socket).await;
    assert!(result.applied);
    let ignored = crate::engine::ASK_DESTRUCTIVE_IGNORED.to_owned();
    assert!(result.warnings.contains(&ignored), "{result:?}");
    let always = *daemon.engine.borrow().support();

    assert!(!off.undo && off.floor_backup, "{off:?}");
    assert!(always.undo && always.floor_backup, "{always:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn a_rules_change_reaches_the_trusted_programs_and_a_shell_change_how_shells_start() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = crate::start(Settings::default(), deps(&dirs, &clock)).await.unwrap();
    let shells = daemon.shells();
    let socket = daemon.socket_path().to_path_buf();
    let shutdown = tokio_util::sync::CancellationToken::new();
    let served = tokio::spawn(daemon.serve(shutdown.clone()));
    assert!(!format!("{shells:?}").contains("\"frobnicate\""), "{shells:?}");
    // The read-only commands of cautious are trusted from the start, in every mode.
    assert!(format!("{shells:?}").contains("\"cat\""), "{shells:?}");

    let file = "[shell]\nprogram = \"/usr/bin/zsh-test\"\nlogin = false\n[[permissions.rules]]\naction = \"execute\"\nresource = { command = { program = \"frobnicate\" } }\neffect = \"allow\"\n";
    std::fs::write(config_file(&dirs), file).unwrap();
    assert!(reload(&socket).await.applied);

    let shown = format!("{shells:?}");
    assert!(shown.contains("\"frobnicate\""), "{shown}");
    assert!(shown.contains("program: \"/usr/bin/zsh-test\""), "{shown}");
    assert!(shown.contains("login: false"), "{shown}");
    // The drain waits for the last handle of the shells.
    drop(shells);
    shutdown.cancel();
    served.await.unwrap().unwrap();
}

#[tokio::test]
async fn a_broken_file_keeps_the_old_settings_and_the_status_says_why_until_it_is_fixed() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 5\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let before = Arc::clone(&daemon.settings.borrow());

    std::fs::write(config_file(&dirs), "[shell]\nidle_minuets = 6\n").unwrap();
    let result = reload(&daemon.socket).await;

    assert!(!result.applied);
    let error = result.error.unwrap();
    assert_eq!((error.line, error.column), (Some(2), Some(1)));
    assert_eq!(error.key.as_deref(), Some("shell.idle_minuets"));
    assert!(error.message.contains("unknown field `idle_minuets`"), "{}", error.message);
    assert!(Arc::ptr_eq(&before, &daemon.settings.borrow()), "the old settings stay");
    let config = status(&daemon.socket).await.config.unwrap();
    assert_eq!(config.reload_error, Some(error));
    assert!(config.exists);

    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 7\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    assert_eq!(status(&daemon.socket).await.config.unwrap().reload_error, None);
    assert_eq!(daemon.settings.borrow().shell.idle_minutes, 7);
    daemon.stop().await;
}

#[tokio::test]
async fn a_restart_key_keeps_its_value_and_is_listed_until_it_is_set_back() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;

    std::fs::write(config_file(&dirs), "screen = \"ghostty\"\n[shell]\nlogin = false\n").unwrap();
    let result = reload(&daemon.socket).await;

    assert!(result.applied);
    assert_eq!(result.restart_needed, ["screen"]);
    assert_eq!(daemon.settings.borrow().screen, ScreenChoice::Auto);
    assert!(!daemon.settings.borrow().shell.login, "the live key applies");
    assert_eq!(status(&daemon.socket).await.config.unwrap().restart_needed, ["screen"]);

    std::fs::write(config_file(&dirs), "[shell]\nlogin = false\n").unwrap();
    assert_eq!(reload(&daemon.socket).await.restart_needed, Vec::<String>::new());
    daemon.stop().await;
}

#[tokio::test]
async fn an_invalid_log_filter_is_refused_with_its_key() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;

    std::fs::write(config_file(&dirs), "log = \"info,efr_=[\"\n").unwrap();
    let result = reload(&daemon.socket).await;

    assert!(!result.applied);
    assert_eq!(result.error.unwrap().key.as_deref(), Some("log"));
    assert_eq!(daemon.settings.borrow().log, "info");
    daemon.stop().await;
}

#[tokio::test]
async fn a_removed_file_reloads_as_no_file() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    std::fs::write(config_file(&dirs), "[conversation]\nmax_queued = 3\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);

    std::fs::remove_file(config_file(&dirs)).unwrap();
    assert!(reload(&daemon.socket).await.applied);

    assert_eq!(daemon.settings.borrow().conversation.max_queued, 16);
    assert!(!status(&daemon.socket).await.config.unwrap().exists);
    daemon.stop().await;
}

#[tokio::test]
async fn a_terminal_with_a_recent_conversation_hears_of_a_broken_file() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let (mut terminal, _) = RawClient::hello(&daemon.socket, Some(TTY)).await;
    let mut context = ShellContext::new(dirs.home().to_path_buf());
    context.tty = Some(TTY.to_owned());
    let _: PromptSendResult = terminal
        .call(Method::PromptSend(PromptSend {
            command_id: CommandId::from_uuid(uuid::Uuid::from_u128(1)),
            conversation_id: None,
            new_conversation: false,
            text: "hi".to_owned(),
            context: Some(context),
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
            attachments: Vec::new(),
        }))
        .await
        .unwrap();

    std::fs::write(config_file(&dirs), "[shell\n").unwrap();
    assert!(!reload(&daemon.socket).await.applied);

    let text = std::fs::read_to_string(dirs.dirs().runtime().join("notices/pts-9")).unwrap();
    assert!(
        text.lines().any(|line| line
            .starts_with("efr: config.toml has an error; the old settings stay: the config file")),
        "{text}"
    );
    let told = text.lines().filter(|line| line.contains("config.toml has an error")).count();
    assert!(!reload(&daemon.socket).await.applied);
    let again = std::fs::read_to_string(dirs.dirs().runtime().join("notices/pts-9")).unwrap();
    assert_eq!(
        again.lines().filter(|line| line.contains("config.toml has an error")).count(),
        told,
        "the same error is told once"
    );
    drop(terminal);
    daemon.stop().await;
}

#[tokio::test]
async fn the_status_reports_the_roots_and_a_symlinked_config_file() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let dotfiles = dirs.root().join("dotfiles");
    std::fs::create_dir(&dotfiles).unwrap();
    std::fs::write(dotfiles.join("efr.toml"), "").unwrap();
    std::os::unix::fs::symlink(dotfiles.join("efr.toml"), config_file(&dirs)).unwrap();
    let daemon = start(&dirs, &clock).await;

    let status = status(&daemon.socket).await;

    let roots = status.roots.unwrap();
    assert_eq!(roots.data.path, dirs.dirs().data());
    assert_eq!(roots.runtime.path, dirs.dirs().runtime());
    assert_eq!(roots.config.source, RootSource::DirVariable);
    let config = status.config.unwrap();
    assert_eq!(config.path, config_file(&dirs));
    assert!(config.exists);
    assert_eq!(config.symlink_target, Some(dotfiles.join("efr.toml")));
    assert_eq!((config.reload_error, config.restart_needed), (None, vec![]));
    daemon.stop().await;
}

#[tokio::test]
async fn sighup_reloads() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = serve_with(Settings::default(), deps(&dirs, &clock).with_reload_on_hangup()).await;
    let mut settings = daemon.settings.subscribe();
    std::fs::write(config_file(&dirs), "[conversation]\ntty_idle_hours = 2\n").unwrap();

    nix::sys::signal::raise(nix::sys::signal::Signal::SIGHUP).unwrap();
    settings.changed().await.unwrap();

    assert_eq!(settings.borrow().conversation.tty_idle_hours, 2);
    daemon.stop().await;
}

/// What `engine` decides for `requirements` in `mode`, for a turn on this machine.
fn decide(engine: &Engine, dirs: &TestDirs, mode: Mode, requirements: Requirements) -> Effect {
    let input = DecisionInput {
        requirements,
        scope: Scope::Machine,
        origin: Origin::Shell,
        mode,
        conversation_policy: ConversationPolicy::new(dirs.home().join("scratch")),
    };
    engine.decide(&input).effect()
}

#[tokio::test]
async fn a_reload_reaches_the_rules_of_every_mode_at_the_next_tool_call() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let rm = || Requirements::none().with_command("rm build.log");
    let effects = |daemon: &Running| {
        let engine = Arc::clone(&daemon.engine.borrow());
        Mode::ALL.map(|mode| decide(&engine, &dirs, mode, rm()))
    };
    // Manual asks for everything; cautious asks for a writer program; auto runs it in
    // its sandbox; full runs it as the user with no question.
    assert_eq!(effects(&daemon), [Effect::Ask, Effect::Ask, Effect::Contain, Effect::Allow]);

    let rule = "[[permissions.rules]]\naction = \"execute\"\nresource = { command = { program = \"rm\" } }\neffect = \"deny\"\n";
    std::fs::write(config_file(&dirs), rule).unwrap();
    assert!(reload(&daemon.socket).await.applied);

    assert_eq!(effects(&daemon), [Effect::Deny; 4], "the user's rule follows every mode");
    daemon.stop().await;
}

#[tokio::test]
async fn a_retargeted_config_link_is_write_sealed_after_the_reload() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let dotfiles = dirs.home().join("dotfiles");
    let (old, new) = (dotfiles.join("a/config.toml"), dotfiles.join("b/config.toml"));
    for file in [&old, &new] {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, "[shell]\nidle_minutes = 5\n").unwrap();
    }
    std::fs::create_dir_all(dirs.dirs().config()).unwrap();
    std::os::unix::fs::symlink(&old, config_file(&dirs)).unwrap();
    let daemon = start(&dirs, &clock).await;
    let write = |daemon: &Running, path: &Path| {
        let engine = Arc::clone(&daemon.engine.borrow());
        decide(&engine, &dirs, Mode::Auto, Requirements::none().with_write(path))
    };
    assert_eq!(write(&daemon, &old), Effect::Deny);
    assert_ne!(write(&daemon, &new), Effect::Deny);
    let engine_before = Arc::clone(&daemon.engine.borrow());

    std::fs::remove_file(config_file(&dirs)).unwrap();
    std::os::unix::fs::symlink(&new, config_file(&dirs)).unwrap();
    assert!(reload(&daemon.socket).await.applied);

    assert!(!Arc::ptr_eq(&engine_before, &daemon.engine.borrow()), "a new engine was sent");
    assert_eq!(write(&daemon, &new), Effect::Deny, "the new target is sealed");
    assert_ne!(write(&daemon, &old), Effect::Deny, "the old target is a file like any other");
    daemon.stop().await;
}

#[tokio::test]
async fn a_prompt_gets_the_reloaded_mode_unless_it_names_its_own() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let (mut terminal, _) = RawClient::hello(&daemon.socket, Some(TTY)).await;
    let mut context = ShellContext::new(dirs.home().to_path_buf());
    context.tty = Some(TTY.to_owned());
    let mut next = 0;
    let mut send = async |mode: Option<Mode>| -> PromptSendResult {
        next += 1;
        let settings = TurnSettings { mode, ..TurnSettings::default() };
        terminal
            .call(Method::PromptSend(PromptSend {
                command_id: CommandId::from_uuid(uuid::Uuid::from_u128(next)),
                conversation_id: None,
                new_conversation: false,
                text: "hi".to_owned(),
                context: Some(context.clone()),
                last_command: None,
                recent_commands: Vec::new(),
                settings,
                attachments: Vec::new(),
            }))
            .await
            .unwrap()
    };

    std::fs::write(config_file(&dirs), "[permissions]\nmode = \"auto\"\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let reloaded = send(None).await.settings.unwrap();
    let own = send(Some(Mode::Manual)).await.settings.unwrap();

    // NOTE: the test daemon finds no sandbox launcher, so `auto` runs as `cautious` and
    // the fallback keeps the mode that the reload set.
    let asked = reloaded.fallback.as_ref().map(|fallback| fallback.asked);
    assert_eq!(
        (reloaded.mode, asked, reloaded.overridden.mode),
        (Mode::Cautious, Some(Mode::Auto), false)
    );
    assert_eq!((own.mode, own.overridden.mode), (Mode::Manual, true));
    drop(terminal);
    daemon.stop().await;
}

#[tokio::test]
async fn a_reload_of_full_as_the_default_needs_the_gate_key() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;

    std::fs::write(config_file(&dirs), "[permissions]\nmode = \"full\"\n").unwrap();
    let refused = reload(&daemon.socket).await;

    assert!(!refused.applied);
    let error = refused.error.unwrap();
    assert!(error.message.contains("permissions.allow_full = true"), "{}", error.message);
    assert_eq!(daemon.settings.borrow().permissions.mode, Mode::Cautious, "nothing changed");
    daemon.stop().await;
}

#[tokio::test]
async fn a_reloaded_default_of_full_warns_and_falls_back_when_efrd_runs_as_root() {
    let line = "permissions.mode is full, but full mode cannot run: efrd runs as root";
    assert!(!logged().contains(line));
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = serve_with(Settings::default(), deps(&dirs, &clock).with_runs_as_root(true)).await;
    let (mut terminal, _) = RawClient::hello(&daemon.socket, Some(TTY)).await;
    let mut context = ShellContext::new(dirs.home().to_path_buf());
    context.tty = Some(TTY.to_owned());

    let gated = "[permissions]\nallow_full = true\nmode = \"full\"\n";
    std::fs::write(config_file(&dirs), gated).unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let sent: PromptSendResult = terminal
        .call(Method::PromptSend(PromptSend {
            command_id: CommandId::from_uuid(uuid::Uuid::from_u128(1)),
            conversation_id: None,
            new_conversation: false,
            text: "hi".to_owned(),
            context: Some(context),
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
            attachments: Vec::new(),
        }))
        .await
        .unwrap();

    assert_eq!(daemon.settings.borrow().permissions.mode, Mode::Full);
    let log = logged();
    assert!(log.lines().any(|logged| logged.contains(line) && logged.contains("WARN")), "{log}");
    // NOTE: the test daemon finds no sandbox launcher, so `auto` falls further, to
    // `cautious`, and the reason names both.
    let settings = sent.settings.unwrap();
    let fallback = settings.fallback.unwrap();
    assert_eq!((settings.mode, fallback.asked), (Mode::Cautious, Mode::Full));
    assert!(
        fallback.reason.starts_with("full mode cannot run: efrd runs as root; "),
        "{fallback:?}"
    );
    drop(terminal);
    daemon.stop().await;
}

/// A probe's status of a ready sandbox whose network view self-test gave `netview`.
fn probed(netview: bool) -> SandboxStatus {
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
        netview,
        netview_off: false,
        proxy: false,
        bus_proxy: false,
        bus_proxy_off: None,
    }
}

#[tokio::test]
async fn reload_of_another_key_keeps_netview() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let deps = deps(&dirs, &clock).with_probe_override(probed(true));
    let daemon = serve_with(Settings::default(), deps).await;
    assert!(daemon.engine.borrow().support().netview, "the start follows the first probe");

    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 5\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    assert!(daemon.engine.borrow().support().netview, "a reload keeps the probe's view");

    let rule = "[[permissions.rules]]\naction = \"execute\"\nresource = { command = { program = \"cargo\" } }\neffect = \"allow\"\n";
    std::fs::write(config_file(&dirs), rule).unwrap();
    let before = Arc::clone(&daemon.engine.borrow());
    assert!(reload(&daemon.socket).await.applied);
    assert!(!Arc::ptr_eq(&before, &daemon.engine.borrow()), "a new engine was sent");
    assert!(daemon.engine.borrow().support().netview, "the new engine keeps the view");

    let sandbox = status(&daemon.socket).await.sandbox.unwrap();
    assert!(sandbox.netview && !sandbox.netview_off);

    std::fs::write(config_file(&dirs), "[network]\nnetview = false\n").unwrap();
    assert!(reload(&daemon.socket).await.applied);
    assert!(!daemon.engine.borrow().support().netview, "the key turns it off");
    // `efr status` shows the key, not only the probe's result.
    let sandbox = status(&daemon.socket).await.sandbox.unwrap();
    assert!(sandbox.netview, "the probe's result stays");
    assert!(sandbox.netview_off, "the status says the key turned the view off");
    daemon.stop().await;
}

#[tokio::test]
async fn rebuild_request_never_reprobes() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let deps = deps(&dirs, &clock).with_probe_override(probed(true));
    let daemon = crate::start(Settings::default(), deps).await.unwrap();
    let (reloads, engine) = (daemon.reloads(), daemon.engine());
    let status = daemon.sandbox_status();
    let shutdown = tokio_util::sync::CancellationToken::new();
    let served = tokio::spawn(daemon.serve(shutdown.clone()));
    assert!(engine.borrow().support().netview);

    // NOTE: a file that turns the view off; a rebuild must not read it.
    std::fs::write(config_file(&dirs), "[network]\nnetview = false\n").unwrap();
    assert!(!reloads.rebuild().await.unwrap(), "nothing changed, so nothing is sent");
    let before = Arc::clone(&engine.borrow());
    let without = (*before).clone();
    let support = AutoSupport { netview: false, ..*without.support() };
    engine.send_replace(Arc::new(without.with_support(support)));
    assert!(reloads.rebuild().await.unwrap(), "the engine follows the probe again");

    assert!(engine.borrow().support().netview, "the running settings, not the file");
    assert!(!status.has_changed().unwrap(), "no rebuild started a probe");
    shutdown.cancel();
    served.await.unwrap().unwrap();
}

#[tokio::test]
async fn status_watch_task_asks_a_rebuild_on_change() {
    let (reloads, mut requests) = Reloads::new();
    let (status, status_receiver) = watch::channel(probed(false));
    let (_settings, settings) = watch::channel(Arc::new(Settings::default()));
    let locations = Locations::new("/home/u").unwrap();
    let engine_of = |netview: bool| {
        let support = AutoSupport { netview, ..AutoSupport::default() };
        Arc::new(Engine::with_defaults(locations.clone()).with_support(support))
    };
    let (engine, engine_receiver) = watch::channel(engine_of(false));
    let stop = tokio_util::sync::CancellationToken::new();
    let task = tokio::spawn(follow_probes(
        reloads,
        status_receiver,
        settings,
        engine_receiver,
        stop.clone(),
    ));
    let mut rebuilds = 0;
    // The reload task's part: each rebuild sends the engine of the last status.
    let mut answer = async |rebuilds: &mut usize| {
        let Some(Request::Rebuild { reply }) = requests.recv().await else {
            panic!("a rebuild request")
        };
        *rebuilds += 1;
        engine.send_replace(engine_of(status.borrow().netview));
        reply.send(true).unwrap();
    };

    status.send_replace(probed(true));
    answer(&mut rebuilds).await;
    // The same view again, as a reprobe gives it: the engine already follows it.
    status.send_replace(SandboxStatus { warnings: vec!["slow".to_owned()], ..probed(true) });
    status.send_replace(probed(false));
    answer(&mut rebuilds).await;
    status.send_replace(probed(false));
    stop.cancel();
    task.await.unwrap();

    assert_eq!(rebuilds, 2);
    assert!(requests.try_recv().is_err(), "no request for a status that changed nothing");
}

fn write_rule(under: &str) -> AllowRule {
    AllowRule::Write { under: under.to_owned(), project: None }
}

/// A `[[sandbox.allow]]` table of a write rule under `under`.
fn allow_table(under: &str) -> String {
    format!("[[sandbox.allow]]\nkind = \"write\"\nunder = \"{under}\"\n")
}

#[tokio::test]
async fn allow_change_sends_the_engine_and_starts_no_probe() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let before = Arc::clone(&daemon.engine.borrow());

    std::fs::write(config_file(&dirs), allow_table("~/notes")).unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let after = Arc::clone(&daemon.engine.borrow());
    assert!(!Arc::ptr_eq(&before, &after), "a new engine was sent for the rule alone");
    assert_eq!(after.allow_rules(), [(write_rule("~/notes"), None)]);

    // Only the rules changed: no probe. The other keys of `[sandbox]`, the projects and
    // what the sandbox supports still run one.
    let running = Settings::default();
    let mut ruled = running.clone();
    ruled.sandbox.allow = vec![write_rule("~/notes")];
    assert!(!probes_again(&running, &ruled, &before, Some(&after)));
    assert!(!probes_again(&running, &ruled, &before, None));
    let mut rebuildable = ruled.clone();
    rebuildable.sandbox.rebuildable.push("out".to_owned());
    assert!(probes_again(&ruled, &rebuildable, &after, None));
    let home = dirs.home();
    let project = "0192f0c1-7a00-7000-8000-000000000009".parse().unwrap();
    let moved = Engine::with_defaults(
        Locations::new(home).unwrap().with_project(project, home.join("p")).unwrap(),
    );
    assert!(probes_again(&running, &running, &before, Some(&moved)));
    let undo = (*before).clone();
    let undo = undo.with_support(AutoSupport { undo: !before.support().undo, ..*before.support() });
    assert!(probes_again(&running, &running, &before, Some(&undo)));
    daemon.stop().await;
}

#[tokio::test]
async fn bad_allow_rule_shape_refused_on_reload() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let before = Arc::clone(&daemon.engine.borrow());

    // A relative dir is a shape error: the file is refused, and nothing changes.
    let text = format!("{}{}", allow_table("~/notes"), allow_table("notes"));
    std::fs::write(config_file(&dirs), text).unwrap();
    let result = reload(&daemon.socket).await;
    assert!(!result.applied, "{result:?}");
    let error = result.error.unwrap();
    assert!(error.message.contains("sandbox.allow[1]"), "{error:?}");
    assert!(Arc::ptr_eq(&before, &daemon.engine.borrow()), "the old engine stays");
    assert!(daemon.settings.borrow().sandbox.allow.is_empty());
    assert!(status(&daemon.socket).await.config.unwrap().reload_error.is_some());
    daemon.stop().await;
}

#[tokio::test]
async fn always_allow_rejects_floor_path() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    // efrd starts with a rule that names a floor: the rule is disabled, never fatal.
    let mut settings = Settings::default();
    settings.sandbox.allow = vec![write_rule("~/.zshrc"), write_rule("~/notes")];
    let daemon = serve_with(settings, deps(&dirs, &clock)).await;
    let engine = Arc::clone(&daemon.engine.borrow());
    let marks: Vec<bool> = engine.allow_rules().iter().map(|(_, off)| off.is_some()).collect();
    assert_eq!(marks, [true, false]);
    let sandbox = status(&daemon.socket).await.sandbox.unwrap();
    let disabled: Vec<&String> =
        sandbox.warnings.iter().filter(|warning| warning.contains("sandbox.allow")).collect();
    assert_eq!(disabled.len(), 1, "{:?}", sandbox.warnings);
    assert!(disabled[0].starts_with("sandbox.allow[0] is disabled: "), "{}", disabled[0]);

    // A reload that adds a floor rule applies, with the rule disabled.
    let text = format!("{}{}", allow_table("~/notes"), allow_table("~/.config/systemd/user"));
    std::fs::write(config_file(&dirs), text).unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let engine = Arc::clone(&daemon.engine.borrow());
    assert_eq!(
        engine.allow_rules()[1].1,
        Some(AllowFloor::UnderFloor { floor: dirs.home().join(".config/systemd") })
    );
    let sandbox = status(&daemon.socket).await.sandbox.unwrap();
    assert!(
        sandbox.warnings.iter().any(|warning| warning.starts_with("sandbox.allow[1] is disabled")),
        "{:?}",
        sandbox.warnings
    );
    daemon.stop().await;
}

#[tokio::test]
async fn stale_allow_rule_is_disabled_not_fatal() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let daemon = start(&dirs, &clock).await;
    let text = format!("{}{}", allow_table("~/code"), allow_table("~/notes"));
    std::fs::write(config_file(&dirs), text).unwrap();
    assert!(reload(&daemon.socket).await.applied);
    let marks = |engine: &Engine| -> Vec<Option<AllowFloor>> {
        engine.allow_rules().iter().map(|(_, off)| off.clone()).collect()
    };
    assert_eq!(marks(&daemon.engine.borrow()), [None, None]);

    // Projects appear below the rule's dir after it was saved, each a write root of
    // every call: the next reload disables the rule, sends the engine, and the other
    // rule still works.
    let home = dirs.home();
    let mut registry = Registry::empty();
    for (n, name) in [(1_u128, "site"), (2, "blog")] {
        std::fs::create_dir_all(home.join("code").join(name)).unwrap();
        let id = ProjectId::from_uuid(uuid::Uuid::from_u128(n));
        registry.register(id, home.join("code").join(name), None).unwrap();
    }
    registry.save(&Registry::path_in(dirs.dirs().config())).unwrap();
    let result = reload(&daemon.socket).await;
    assert!(result.applied);
    let stale = Some(AllowFloor::WriteRoot { root: home.join("code/site") });
    assert_eq!(marks(&daemon.engine.borrow()), [stale, None]);
    assert!(
        matches!(result.warnings.as_slice(), [only] if only.starts_with("sandbox.allow[0] is disabled")),
        "the reply names the rule: {:?}",
        result.warnings
    );
    assert_eq!(reload(&daemon.socket).await.warnings, Vec::<String>::new(), "it warns once");
    let sandbox = status(&daemon.socket).await.sandbox.unwrap();
    assert!(
        sandbox.warnings.iter().any(|warning| warning.starts_with("sandbox.allow[0] is disabled")),
        "{:?}",
        sandbox.warnings
    );
    daemon.stop().await;

    // efrd starts again with the disabled rule in the file.
    let daemon = start(&dirs, &clock).await;
    assert!(reload(&daemon.socket).await.applied);
    let stale = Some(AllowFloor::WriteRoot { root: home.join("code/site") });
    assert_eq!(marks(&daemon.engine.borrow()), [stale, None]);
    daemon.stop().await;
}

/// A file with one allow rule: a change that loosens permissions.
const ALLOW_RULE: &str = "[[permissions.rules]]\naction = \"execute\"\nresource = { command = { \
                          program = \"cargo\" } }\neffect = \"allow\"\n";

/// A daemon that serves, with the way to its reload task and its count of full work.
async fn holding(dirs: &TestDirs, clock: &TestClock) -> (Running, Reloads, FullTurns) {
    let daemon = crate::start(Settings::default(), deps(dirs, clock)).await.unwrap();
    let (reloads, full) = (daemon.reloads(), daemon.full_turns());
    let socket = daemon.socket_path().to_path_buf();
    let connections = daemon.connections();
    let (settings, engine) = (daemon.settings(), daemon.engine());
    let shutdown = tokio_util::sync::CancellationToken::new();
    let served = tokio::spawn(daemon.serve(shutdown.clone()));
    (Running { socket, shutdown, served, connections, settings, engine }, reloads, full)
}

fn turn(n: u128) -> TurnId {
    TurnId::from_uuid(uuid::Uuid::from_u128(n))
}

/// The held change of the last reload, as `admin.status` reports it.
async fn held(socket: &Path) -> Option<HeldConfig> {
    status(socket).await.config.unwrap().held
}

fn held_of(keys: &[&str]) -> Option<HeldConfig> {
    Some(HeldConfig { loosens: keys.iter().map(|key| (*key).to_owned()).collect() })
}

#[test]
fn hold_decides_by_the_trigger_the_work_and_the_held_change() {
    let rules = || vec!["permissions.rules"];
    let held = Hold::Keep(rules());
    for trigger in [
        "file",
        "SIGHUP",
        "admin.project_add",
        "admin.project_remove",
        "admin.project_rename",
        "admin.project_icon",
    ] {
        assert_eq!(hold(trigger, rules(), true, false), held, "{trigger} while full work runs");
        assert_eq!(hold(trigger, rules(), false, true), held, "{trigger} with a held change");
        assert_eq!(hold(trigger, rules(), false, false), Hold::Apply, "{trigger}");
        assert_eq!(hold(trigger, Vec::new(), true, true), Hold::Apply, "{trigger}: nothing");
    }
    // NOTE: these read the whole file too, so they never apply a held change.
    for trigger in ["settings tool", "always rule"] {
        assert_eq!(hold(trigger, rules(), true, false), held, "{trigger}");
        assert_eq!(hold(trigger, rules(), false, true), held, "{trigger}");
    }
    assert_eq!(hold("admin.config_reload", rules(), true, true), Hold::Refuse(rules()));
    assert_eq!(hold("admin.config_reload", rules(), false, true), Hold::Apply);
    // NOTE: the watcher saw the change while full work ran, so the end of the work
    // never loads it (efr's r017 plan, 10.3 answer 2).
    assert_eq!(hold(FILE_DURING_FULL, rules(), false, false), held, "after the full work");
    assert_eq!(hold(FILE_DURING_FULL, Vec::new(), false, false), Hold::Apply, "nothing");
}

#[tokio::test]
async fn a_change_seen_during_full_work_stays_held_after_it_ends() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, _) = holding(&dirs, &clock).await;

    // The full work ended before the watcher's quiet time did: no full work runs at
    // the reload, and no change was held before it.
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    let result = reloads.request(FILE_DURING_FULL).await.unwrap();

    assert!(!result.applied);
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty(), "the old rules stay");
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    // Only the user's own reload loads it.
    assert!(!reloads.request("file").await.unwrap().applied, "the hold is sticky");
    assert!(reload(&daemon.socket).await.applied);
    assert_eq!(daemon.settings.borrow().permissions.rules.rules().len(), 1);
    assert_eq!(held(&daemon.socket).await, None);
    daemon.stop().await;
}

#[tokio::test]
async fn reload_held_while_a_full_turn_runs() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));

    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    let result = reloads.request("file").await.unwrap();

    assert!(!result.applied);
    let message = result.error.unwrap().message;
    assert!(message.starts_with("config.toml changed while a full turn ran"), "{message}");
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty(), "the old rules stay");
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    assert_eq!(status(&daemon.socket).await.config.unwrap().reload_error, None, "it loads");
    daemon.stop().await;
}

#[tokio::test]
async fn reload_held_while_a_full_job_runs() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    let job = crate::jobs::JobKey {
        conversation: efr_protocol::ConversationId::from_uuid(uuid::Uuid::from_u128(1)),
        number: 1,
    };
    full.begin_job(job);

    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    let held_result = reloads.request("SIGHUP").await.unwrap();
    full.end_job(job, clock.now());
    let user = reload(&daemon.socket).await;

    assert!(!held_result.applied, "the job of a full turn counts as full work");
    assert!(user.applied, "efr config reload applies it once the job ended");
    assert_eq!(daemon.settings.borrow().permissions.rules.rules().len(), 1);
    assert_eq!(held(&daemon.socket).await, None);
    daemon.stop().await;
}

#[tokio::test]
async fn held_reload_stays_held_after_the_turn_ends() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);

    full.end_turn(turn(2), clock.now());
    let file = reloads.request("file").await.unwrap();
    let hangup = reloads.request("SIGHUP").await.unwrap();
    let tool = reloads.request("settings tool").await.unwrap();

    assert!(!file.applied && !hangup.applied && !tool.applied, "the hold is sticky");
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty());
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    daemon.stop().await;
}

#[tokio::test]
async fn project_add_does_not_apply_a_held_change() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    full.end_turn(turn(2), clock.now());
    let project = dirs.home().join("code/app");
    std::fs::create_dir_all(&project).unwrap();

    let (mut client, _) = RawClient::hello(&daemon.socket, None).await;
    let added: efr_protocol::AdminProjectAddResult = client
        .call(Method::AdminProjectAdd(efr_protocol::AdminProjectAdd {
            path: project,
            name: None,
            git_root: false,
        }))
        .await
        .unwrap();

    assert!(!added.reload.applied, "{:?}", added.reload);
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty());
    // NOTE: the new project adds a root while a change is held, so it is held too (D26).
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules", HELD_PROJECTS]));
    drop(client);
    daemon.stop().await;
}

#[tokio::test]
async fn admin_config_reload_refuses_a_loosening_change_during_full_work() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, _reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));

    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    let result = reload(&daemon.socket).await;

    assert!(!result.applied);
    assert_eq!(result.error.unwrap().message, super::HELD_WHILE_FULL);
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty());
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    daemon.stop().await;
}

#[tokio::test]
async fn admin_config_reload_applies_a_held_change_after_full_work() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    full.end_turn(turn(2), clock.now());

    let result = reload(&daemon.socket).await;

    assert!(result.applied, "{result:?}");
    assert_eq!(daemon.settings.borrow().permissions.rules.rules().len(), 1);
    assert_eq!(held(&daemon.socket).await, None, "the applied file ends the hold");
    daemon.stop().await;
}

#[tokio::test]
async fn reload_that_does_not_loosen_applies_during_a_full_turn() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));

    let file = "[shell]\nidle_minutes = 5\n[undo]\nenabled = false\n";
    std::fs::write(config_file(&dirs), file).unwrap();
    let result = reloads.request("file").await.unwrap();

    assert!(result.applied, "{result:?}");
    assert_eq!(daemon.settings.borrow().shell.idle_minutes, 5);
    assert!(!daemon.settings.borrow().undo.enabled, "a change that asks more applies");
    assert_eq!(held(&daemon.socket).await, None);
    daemon.stop().await;
}

#[tokio::test]
async fn held_names_the_loosening_keys() {
    // NOTE: the first call sets up the log that the test reads at its end.
    assert!(!logged().contains("config.toml changed while a full turn ran"));
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));

    let file =
        format!("[permissions]\nallow_full = true\n\n{ALLOW_RULE}\n[jobs]\nmax_minutes = 600\n");
    std::fs::write(config_file(&dirs), file).unwrap();
    let result = reloads.request("file").await.unwrap();

    let keys = ["permissions.rules", "permissions.allow_full", "jobs.max_minutes"];
    assert_eq!(held(&daemon.socket).await, held_of(&keys));
    let text = "config.toml changed while a full turn ran, and the change loosens \
                permissions.rules, permissions.allow_full, jobs.max_minutes. If you did not \
                make this change, take it out of the file. Then run efr config reload.";
    assert_eq!(result.error.unwrap().message, text);
    let log = logged();
    assert!(log.lines().any(|line| line.contains("WARN") && line.contains(text)), "{log}");
    daemon.stop().await;
}

#[tokio::test]
async fn gate_off_applies_while_a_change_is_held() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    let gated = "[permissions]\nallow_full = true\nmode = \"full\"\n";
    std::fs::write(config_file(&dirs), gated).unwrap();
    assert!(reloads.request("file").await.unwrap().applied, "no full work runs yet");
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), format!("{gated}\n{ALLOW_RULE}")).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied, "a full turn's rule is held");

    // The user turns full mode off in the editor, while the rule is still in the file.
    let off = format!(
        "[permissions]\nallow_full = false\nmode = \"auto\"\n\n{ALLOW_RULE}\n[undo]\n\
         enabled = false\n[snapshot]\nenabled = false\n"
    );
    std::fs::write(config_file(&dirs), off).unwrap();
    let file = reloads.request("file").await.unwrap();
    let user = reload(&daemon.socket).await;

    assert!(!file.applied, "{file:?}");
    assert_eq!(user.error.unwrap().message, super::HELD_WHILE_FULL);
    let settings = Arc::clone(&daemon.settings.borrow());
    assert!(!settings.permissions.allow_full, "the gate goes off at once");
    assert_eq!(settings.permissions.mode, Mode::Auto);
    assert!(!settings.undo.enabled && !settings.snapshot.enabled);
    assert!(settings.permissions.rules.rules().is_empty(), "the rule stays held");
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    let status = status(&daemon.socket).await;
    assert!(!status.full_mode.unwrap().allowed, "{status:?}");
    daemon.stop().await;
}

#[tokio::test]
async fn held_clears_when_the_file_no_longer_loosens() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    assert!(held(&daemon.socket).await.is_some());

    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 5\n").unwrap();
    let result = reloads.request("file").await.unwrap();

    assert!(result.applied, "{result:?}");
    assert_eq!(held(&daemon.socket).await, None);
    assert_eq!(daemon.settings.borrow().shell.idle_minutes, 5);
    daemon.stop().await;
}

#[test]
fn a_held_change_is_told_once() {
    let none = Outcome::default();
    let held = Outcome { held: held_of(&["permissions.rules"]), ..Outcome::default() };

    let told = notice(&none, &held);

    assert_eq!(
        told.as_deref(),
        Some(
            "efr: config.toml changed while a full turn ran, and the change loosens \
             permissions.rules. If you did not make this change, take it out of the file. \
             Then run efr config reload."
        )
    );
    assert_eq!(notice(&held, &held), None);
}

/// A daemon started on `dirs` as `efrd` starts: with the settings of the file as it is.
async fn restarted(dirs: &TestDirs, clock: &TestClock) -> (Running, Reloads, FullTurns) {
    let file = Settings::load(dirs.dirs().config()).unwrap();
    let daemon = crate::start(file, deps(dirs, clock)).await.unwrap();
    let (reloads, full) = (daemon.reloads(), daemon.full_turns());
    let socket = daemon.socket_path().to_path_buf();
    let connections = daemon.connections();
    let (settings, engine) = (daemon.settings(), daemon.engine());
    let shutdown = tokio_util::sync::CancellationToken::new();
    let served = tokio::spawn(daemon.serve(shutdown.clone()));
    (Running { socket, shutdown, served, connections, settings, engine }, reloads, full)
}

#[tokio::test]
async fn held_change_stays_held_after_a_restart() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    let kept = dirs.dirs().state().join(super::kept::KEPT_FILE);
    assert!(kept.is_file(), "the running settings are kept while the change is held");
    daemon.stop().await;

    let (daemon, _reloads, _full) = restarted(&dirs, &clock).await;
    assert!(daemon.settings.borrow().permissions.rules.rules().is_empty(), "still held");
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));

    let result = reload(&daemon.socket).await;
    assert!(result.applied, "efr config reload applies it: {result:?}");
    assert_eq!(daemon.settings.borrow().permissions.rules.rules().len(), 1);
    assert_eq!(held(&daemon.socket).await, None);
    assert!(!kept.exists(), "no change is held, so nothing is kept");
    daemon.stop().await;
}

#[tokio::test]
async fn restart_with_the_change_taken_out_ends_the_hold() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    daemon.stop().await;

    std::fs::write(config_file(&dirs), "[shell]\nidle_minutes = 5\n").unwrap();
    let (daemon, _reloads, _full) = restarted(&dirs, &clock).await;

    assert_eq!(held(&daemon.socket).await, None);
    assert_eq!(daemon.settings.borrow().shell.idle_minutes, 5);
    assert!(!dirs.dirs().state().join(super::kept::KEPT_FILE).exists());
    daemon.stop().await;
}

#[tokio::test]
async fn restart_keeps_the_gate_off_that_applied_while_held() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    let gated = "[permissions]\nallow_full = true\n";
    std::fs::write(config_file(&dirs), gated).unwrap();
    assert!(reloads.request("file").await.unwrap().applied);
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), format!("{gated}\n{ALLOW_RULE}")).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    let off = format!("[permissions]\nallow_full = false\n\n{ALLOW_RULE}");
    std::fs::write(config_file(&dirs), off).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied);
    assert!(!daemon.settings.borrow().permissions.allow_full);
    daemon.stop().await;

    // A script turns the gate on again while efrd is down.
    std::fs::write(config_file(&dirs), format!("{gated}\n{ALLOW_RULE}")).unwrap();
    let (daemon, _reloads, _full) = restarted(&dirs, &clock).await;

    assert!(!daemon.settings.borrow().permissions.allow_full, "the gate stays off");
    assert_eq!(
        held(&daemon.socket).await,
        held_of(&["permissions.rules", "permissions.allow_full"])
    );
    daemon.stop().await;
}

#[tokio::test]
async fn reload_steps_install_before_full_off() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    let gated = "[permissions]\nallow_full = true\n";
    std::fs::write(config_file(&dirs), gated).unwrap();
    assert!(reloads.request("file").await.unwrap().applied);
    assert!(!full.is_off(), "full mode is allowed");

    // The gate goes off: the step after install reads the installed settings.
    std::fs::write(config_file(&dirs), "[permissions]\nallow_full = false\n").unwrap();
    assert!(reloads.request("file").await.unwrap().applied);
    assert!(!daemon.settings.borrow().permissions.allow_full);
    assert!(full.is_off(), "full mode is off once the new gate is installed");
    assert!(super::full_refused(&daemon.settings.borrow(), false));

    // Allowed again, then undo off while a full turn runs and a loosening rule waits:
    // the hold keeps the rule, but installs undo off, and full mode goes off after it.
    std::fs::write(config_file(&dirs), gated).unwrap();
    assert!(reloads.request("file").await.unwrap().applied);
    assert!(!full.is_off());
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), format!("{gated}\n{ALLOW_RULE}\n[undo]\nenabled = false\n"))
        .unwrap();
    assert!(!reloads.request("file").await.unwrap().applied, "the rule is held");
    assert!(!daemon.settings.borrow().undo.enabled, "undo off is installed");
    assert!(full.is_off(), "and full mode goes off after it");
    daemon.stop().await;
}

/// The id of the project of `dir`, a directory below the home of the registry tests.
fn project(dir: &str) -> ProjectId {
    let n = match dir {
        "p/app" => 1,
        "p/new" => 2,
        _ => 3,
    };
    ProjectId::from_uuid(uuid::Uuid::from_u128(n))
}

/// Writes `projects.toml` of `dirs` with a project for each directory of `dirs_below`,
/// named as its last part, and makes the directories.
fn register(dirs: &TestDirs, dirs_below: &[&str]) {
    let mut registry = Registry::empty();
    for dir in dirs_below {
        let root = dirs.home().join(dir);
        std::fs::create_dir_all(&root).unwrap();
        let name = root.file_name().unwrap().to_str().unwrap().to_owned();
        registry.register(project(dir), root, Some(name)).unwrap();
    }
    registry.save(&Registry::path_in(dirs.dirs().config())).unwrap();
}

/// The root of `id` in the engine that runs.
fn engine_root(daemon: &Running, id: ProjectId) -> Option<PathBuf> {
    daemon.engine.borrow().locations().project_root(&id).map(Path::to_path_buf)
}

/// The names of `projects.list` and the text of `projects.tsv`.
async fn listed(daemon: &Running, dirs: &TestDirs) -> (Vec<String>, String) {
    let (mut client, _) = RawClient::hello(&daemon.socket, None).await;
    let list: efr_protocol::ProjectsListResult =
        client.call(Method::ProjectsList(efr_protocol::ProjectsList {})).await.unwrap();
    let names = list.projects.into_iter().filter_map(|project| project.name).collect();
    let tsv = crate::projects_file::path(dirs.dirs().runtime());
    (names, std::fs::read_to_string(tsv).unwrap_or_default())
}

/// The name of the project that a prompt from `dir` below the home goes to.
async fn routed_name(daemon: &Running, dirs: &TestDirs, dir: &str, n: u128) -> Option<String> {
    let (mut terminal, _) = RawClient::hello(&daemon.socket, Some(TTY)).await;
    let mut context = ShellContext::new(dirs.home().join(dir));
    context.tty = Some(TTY.to_owned());
    let sent: PromptSendResult = terminal
        .call(Method::PromptSend(PromptSend {
            command_id: CommandId::from_uuid(uuid::Uuid::from_u128(n)),
            conversation_id: None,
            new_conversation: false,
            text: "hi".to_owned(),
            context: Some(context),
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
            attachments: Vec::new(),
        }))
        .await
        .unwrap();
    sent.route.and_then(|route| route.scope.name)
}

#[tokio::test]
async fn a_project_added_during_full_work_is_held_for_every_reader() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    register(&dirs, &["p/app"]);
    assert!(reloads.request("file").await.unwrap().applied, "no full work runs yet");
    full.begin_turn(turn(2));

    register(&dirs, &["p/app", "p/new"]);
    let result = reloads.request("file").await.unwrap();

    assert!(!result.applied);
    let sentence = HeldConfig { loosens: vec![HELD_PROJECTS.to_owned()] }.sentence();
    assert_eq!(result.error.unwrap().message, sentence);
    assert_eq!(held(&daemon.socket).await, held_of(&[HELD_PROJECTS]));
    assert!(engine_root(&daemon, project("p/app")).is_some());
    assert_eq!(engine_root(&daemon, project("p/new")), None, "the engine keeps its locations");
    let (names, tsv) = listed(&daemon, &dirs).await;
    assert_eq!(names, ["app"]);
    assert!(tsv.contains("p/app\tapp") && !tsv.contains("p/new"), "{tsv}");
    assert_eq!(routed_name(&daemon, &dirs, "p/new", 1).await, None, "routing keeps the old list");
    assert_eq!(routed_name(&daemon, &dirs, "p/app", 2).await.as_deref(), Some("app"));
    daemon.stop().await;
}

#[tokio::test]
async fn a_held_project_applies_with_efr_config_reload_after_the_work() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    register(&dirs, &["p/new"]);
    assert!(!reloads.request("file").await.unwrap().applied);

    let refused = reload(&daemon.socket).await;
    full.end_turn(turn(2), clock.now());
    let sticky = reloads.request("SIGHUP").await.unwrap();
    let applied = reload(&daemon.socket).await;

    assert_eq!(refused.error.unwrap().message, super::HELD_WHILE_FULL);
    assert!(!sticky.applied, "the hold is sticky");
    assert!(applied.applied, "{applied:?}");
    assert_eq!(held(&daemon.socket).await, None);
    assert!(engine_root(&daemon, project("p/new")).is_some());
    assert_eq!(listed(&daemon, &dirs).await.0, ["new"]);
    daemon.stop().await;
}

#[tokio::test]
async fn a_removed_or_renamed_project_applies_during_full_work_and_while_held() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    register(&dirs, &["p/app", "p/lib"]);
    assert!(reloads.request("file").await.unwrap().applied);
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    assert!(!reloads.request("file").await.unwrap().applied, "a rule is held");

    let mut registry = Registry::empty();
    registry.register(project("p/app"), dirs.home().join("p/app"), Some("web".into())).unwrap();
    registry.save(&Registry::path_in(dirs.dirs().config())).unwrap();
    let result = reloads.request("file").await.unwrap();

    assert!(!result.applied, "the rule stays held");
    assert_eq!(held(&daemon.socket).await, held_of(&["permissions.rules"]));
    assert_eq!(engine_root(&daemon, project("p/lib")), None, "the removed project is gone");
    assert_eq!(listed(&daemon, &dirs).await.0, ["web"]);
    daemon.stop().await;
}

#[tokio::test]
async fn both_files_are_named_when_both_loosen() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    std::fs::write(config_file(&dirs), ALLOW_RULE).unwrap();
    register(&dirs, &["p/new"]);

    let result = reloads.request("file").await.unwrap();

    let both = held_of(&["permissions.rules", HELD_PROJECTS]);
    assert_eq!(held(&daemon.socket).await, both);
    let message = result.error.unwrap().message;
    assert_eq!(message, both.unwrap().sentence());
    assert!(message.starts_with("config.toml and projects.toml changed"), "{message}");
    daemon.stop().await;
}

#[tokio::test]
async fn project_add_during_full_work_is_held_and_its_answer_says_so() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, _reloads, full) = holding(&dirs, &clock).await;
    full.begin_turn(turn(2));
    let root = dirs.home().join("p/new");
    std::fs::create_dir_all(&root).unwrap();

    let (mut client, _) = RawClient::hello(&daemon.socket, None).await;
    let added: efr_protocol::AdminProjectAddResult = client
        .call(Method::AdminProjectAdd(efr_protocol::AdminProjectAdd {
            path: root,
            name: None,
            git_root: false,
        }))
        .await
        .unwrap();

    assert!(!added.reload.applied, "{:?}", added.reload);
    let sentence = HeldConfig { loosens: vec![HELD_PROJECTS.to_owned()] }.sentence();
    assert_eq!(added.reload.error.unwrap().message, sentence);
    assert_eq!(engine_root(&daemon, added.project.id), None);
    assert_eq!(listed(&daemon, &dirs).await.0, Vec::<String>::new());
    drop(client);
    daemon.stop().await;
}

#[tokio::test]
async fn a_held_project_stays_held_after_a_restart() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    register(&dirs, &["p/app"]);
    assert!(reloads.request("file").await.unwrap().applied);
    full.begin_turn(turn(2));
    register(&dirs, &["p/app", "p/new"]);
    assert!(!reloads.request("file").await.unwrap().applied);
    let kept = dirs.dirs().state().join(super::kept::KEPT_PROJECTS);
    assert!(kept.is_file(), "the running projects are kept while the change is held");
    daemon.stop().await;

    let (daemon, _reloads, _full) = restarted(&dirs, &clock).await;
    assert_eq!(held(&daemon.socket).await, held_of(&[HELD_PROJECTS]));
    assert_eq!(engine_root(&daemon, project("p/new")), None, "still held");
    let (names, tsv) = listed(&daemon, &dirs).await;
    assert_eq!(names, ["app"]);
    assert!(!tsv.contains("p/new"), "{tsv}");

    assert!(reload(&daemon.socket).await.applied);
    assert!(engine_root(&daemon, project("p/new")).is_some());
    assert!(!kept.exists(), "no change is held, so nothing is kept");
    daemon.stop().await;
}

#[tokio::test]
async fn a_restart_with_the_project_taken_out_ends_the_hold() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let (daemon, reloads, full) = holding(&dirs, &clock).await;
    register(&dirs, &["p/app"]);
    assert!(reloads.request("file").await.unwrap().applied);
    full.begin_turn(turn(2));
    register(&dirs, &["p/app", "p/new"]);
    assert!(!reloads.request("file").await.unwrap().applied);
    daemon.stop().await;

    register(&dirs, &["p/app"]);
    let (daemon, _reloads, _full) = restarted(&dirs, &clock).await;

    assert_eq!(held(&daemon.socket).await, None);
    assert!(!dirs.dirs().state().join(super::kept::KEPT_PROJECTS).exists());
    daemon.stop().await;
}
