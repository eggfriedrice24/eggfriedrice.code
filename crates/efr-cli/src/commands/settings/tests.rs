use std::path::{Path, PathBuf};

use efr_protocol::{
    AdminStatusResult, ErrorBody, ErrorCode, FullModeStatus, FullRefusal, Method, Mode, Origin,
    SandboxStatus,
};
use efr_stdx::env::{Env, Var};
use pretty_assertions::assert_eq;

use super::{Line, resolve, show};
use crate::context::Context;
use crate::error::{CliError, Exit};
use crate::run;
use crate::settings::{Settings, TurnDefaults};
use crate::testing::{TestEnv, capture, command, design_options, models, now};
use crate::turn_settings::{Asked, Given, SettingSource};
use efr_test_support::design::{Depth, Frame, assert_rows};

const PATH: &str = "/home/user/.config/efr/config.toml";

fn file() -> SettingSource {
    SettingSource::File(PathBuf::from(PATH))
}

fn defaults(mode: Option<Mode>, model: Option<&str>, effort: Option<&str>) -> TurnDefaults {
    TurnDefaults {
        path: Some(PathBuf::from(PATH)),
        mode,
        model: model.map(str::to_owned),
        effort: effort.map(str::to_owned),
        allow_full: false,
        ..TurnDefaults::default()
    }
}

fn given(value: &str, source: SettingSource) -> Option<Given<String>> {
    Some(Given { value: value.to_owned(), source })
}

/// The value and the source of each line.
fn values(lines: &[Line]) -> Vec<(&'static str, Option<String>, SettingSource)> {
    lines.iter().map(|line| (line.key, line.value.clone(), line.source.clone())).collect()
}

#[test]
fn without_a_config_the_defaults_and_the_daemons_model_apply() {
    let lines = resolve(&Asked::default(), &TurnDefaults::default(), &models().models).unwrap();
    assert_eq!(
        values(&lines),
        [
            ("mode", Some("cautious".to_owned()), SettingSource::Default),
            ("model", Some("gpt-5.5".to_owned()), SettingSource::DaemonDefault),
            (
                "effort",
                Some("medium".to_owned()),
                SettingSource::ModelDefault { model: "gpt-5.5".to_owned() }
            ),
        ]
    );
    assert_eq!(lines[0].choices, ["manual", "cautious", "auto", "full"]);
    assert_eq!(lines[1].choices, ["gpt-5.5", "gpt-5.4", "my-model"]);
    assert_eq!(lines[2].choices, ["low", "medium", "high", "xhigh"]);
}

#[test]
fn the_config_file_gives_the_defaults_it_sets() {
    let defaults = defaults(Some(Mode::Manual), Some("gpt-5.5"), Some("high"));
    let lines = resolve(&Asked::default(), &defaults, &models().models).unwrap();
    assert_eq!(
        values(&lines),
        [
            ("mode", Some("manual".to_owned()), file()),
            ("model", Some("gpt-5.5".to_owned()), file()),
            ("effort", Some("high".to_owned()), file()),
        ]
    );
}

#[test]
fn what_a_prompt_asks_for_wins_over_the_config() {
    let asked = Asked {
        mode: Some(Given { value: Mode::Auto, source: SettingSource::Var(Var::Mode) }),
        default_mode: false,
        model: given("gpt-5.4", SettingSource::Flag("--model")),
        effort: given("low", SettingSource::Var(Var::Effort)),
    };
    let defaults = defaults(Some(Mode::Manual), Some("gpt-5.5"), Some("high"));
    let lines = resolve(&asked, &defaults, &models().models).unwrap();
    assert_eq!(
        values(&lines),
        [
            ("mode", Some("auto".to_owned()), SettingSource::Var(Var::Mode)),
            ("model", Some("gpt-5.4".to_owned()), SettingSource::Flag("--model")),
            ("effort", Some("low".to_owned()), SettingSource::Var(Var::Effort)),
        ]
    );
    assert_eq!(lines[2].choices, ["low", "medium", "high"], "the efforts of the asked model");
}

#[test]
fn the_default_mode_shows_the_mode_of_the_config() {
    let asked = Asked { default_mode: true, ..Asked::default() };
    let defaults = defaults(Some(Mode::Manual), None, None);
    let lines = resolve(&asked, &defaults, &models().models).unwrap();
    assert_eq!(values(&lines)[0], ("mode", Some("manual".to_owned()), file()));
}

#[test]
fn a_model_without_a_default_effort_sends_none() {
    let asked =
        Asked { model: given("gpt-5.4", SettingSource::Flag("--model")), ..Asked::default() };
    let lines = resolve(&asked, &TurnDefaults::default(), &models().models).unwrap();
    assert_eq!(lines[2].value, None);
    assert_eq!(lines[2].source, SettingSource::Backend { model: "gpt-5.4".to_owned() });
}

#[test]
fn an_unknown_model_is_an_error_with_the_choices() {
    let asked = Asked { model: given("gpt-9", SettingSource::Var(Var::Model)), ..Asked::default() };
    let error = resolve(&asked, &TurnDefaults::default(), &models().models).unwrap_err();
    assert_eq!(error.exit(), Exit::Usage);
    assert_eq!(
        run::message(&error),
        "efr: the daemon has no model \"gpt-9\" (EFR_MODEL); choose one of: gpt-5.5, gpt-5.4, \
         my-model\n"
    );
}

#[test]
fn a_model_of_two_accounts_shows_once_in_the_choices() {
    let mut list = models().models;
    let mut other = list[0].clone();
    other.provider = Some("openai-subscription.b".to_owned());
    other.default = false;
    list.push(other);
    let asked = Asked { model: given("gpt-9", SettingSource::Var(Var::Model)), ..Asked::default() };
    let error = resolve(&asked, &TurnDefaults::default(), &list).unwrap_err();
    assert_eq!(
        run::message(&error),
        "efr: the daemon has no model \"gpt-9\" (EFR_MODEL); choose one of: gpt-5.5, gpt-5.4, \
         my-model\n"
    );
}

#[test]
fn an_effort_the_model_does_not_take_is_an_error_with_its_efforts() {
    let asked = Asked {
        model: given("gpt-5.4", SettingSource::Flag("--model")),
        effort: given("xhigh", SettingSource::Flag("--effort")),
        ..Asked::default()
    };
    let error = resolve(&asked, &TurnDefaults::default(), &models().models).unwrap_err();
    assert_eq!(error.exit(), Exit::Usage);
    assert_eq!(
        run::message(&error),
        "efr: gpt-5.4 does not take the effort \"xhigh\" (--effort); choose one of: low, \
         medium, high\n"
    );
}

#[test]
fn the_configs_effort_gives_way_to_the_default_of_a_model_that_does_not_take_it() {
    // A running terminal may switch to a model that the config's effort does not fit.
    let asked =
        Asked { model: given("gpt-5.4", SettingSource::Flag("--model")), ..Asked::default() };
    let lines = resolve(&asked, &defaults(None, None, Some("xhigh")), &models().models).unwrap();
    // NOTE: gpt-5.4 names no default effort of its own, so the backend decides.
    assert_eq!(lines[2].value, None);
    assert!(
        matches!(&lines[2].source, SettingSource::Backend { model } if model == "gpt-5.4"),
        "{:?}",
        lines[2].source
    );
}

#[test]
fn the_effort_of_the_models_company_wins_over_the_default_effort() {
    let mut list = models().models;
    for model in &mut list {
        model.provider = Some("anthropic-api".to_owned());
    }
    let defaults = TurnDefaults {
        anthropic_effort: Some("high".to_owned()),
        openai_effort: Some("low".to_owned()),
        ..defaults(None, None, Some("medium"))
    };
    let lines = resolve(&Asked::default(), &defaults, &list).unwrap();
    assert_eq!(lines[2].value.as_deref(), Some("high"));
    assert_eq!(lines[2].source, file());
}

#[test]
fn a_model_whose_efforts_are_unknown_takes_any_effort() {
    let asked = Asked {
        model: given("my-model", SettingSource::Flag("--model")),
        effort: given("turbo", SettingSource::Flag("--effort")),
        ..Asked::default()
    };
    let lines = resolve(&asked, &TurnDefaults::default(), &models().models).unwrap();
    assert_eq!(lines[2].value.as_deref(), Some("turbo"));
    assert!(lines[2].choices.is_empty());
}

#[test]
fn without_a_default_model_and_without_a_model_asked_for_it_fails() {
    let mut list = models().models;
    for model in &mut list {
        model.default = false;
    }
    let error = resolve(&Asked::default(), &TurnDefaults::default(), &list).unwrap_err();
    assert!(matches!(error, CliError::NoDefaultModel), "{error:?}");
}

#[test]
fn an_empty_model_list_takes_any_model_as_the_daemon_does() {
    // The daemon's list is empty for `openai-api` without `[openai] models`.
    let bare = resolve(&Asked::default(), &TurnDefaults::default(), &[]).unwrap();
    assert_eq!(
        values(&bare),
        [
            ("mode", Some("cautious".to_owned()), SettingSource::Default),
            ("model", None, SettingSource::DaemonDefault),
            (
                "effort",
                None,
                SettingSource::Backend { model: "the daemon's default model".to_owned() }
            ),
        ]
    );
    assert!(show(&bare).contains("model = (the daemon's default)  # the daemon's default\n"));

    let from_file = resolve(
        &Asked { effort: given("high", SettingSource::Flag("--effort")), ..Asked::default() },
        &defaults(Some(Mode::Auto), Some("gpt-7"), None),
        &[],
    )
    .unwrap();
    assert_eq!(
        values(&from_file),
        [
            ("mode", Some("auto".to_owned()), file()),
            ("model", Some("gpt-7".to_owned()), file()),
            ("effort", Some("high".to_owned()), SettingSource::Flag("--effort")),
        ]
    );
    assert!(from_file.iter().all(|line| line.key == "mode" || line.choices.is_empty()));

    let asked = Asked { model: given("o9", SettingSource::Flag("--model")), ..Asked::default() };
    let lines = resolve(&asked, &TurnDefaults::default(), &[]).unwrap();
    assert_eq!(lines[1].value.as_deref(), Some("o9"));
    let blank = Asked { model: given(" ", SettingSource::Flag("--model")), ..Asked::default() };
    assert!(matches!(
        resolve(&blank, &TurnDefaults::default(), &[]),
        Err(CliError::UnknownModel { .. })
    ));
}

#[test]
fn a_model_whose_efforts_are_unknown_takes_only_an_effort_word_as_the_daemon_does() {
    // `my-model` comes from `[openai] models`, so its efforts are not known.
    let asked = |effort: &str| Asked {
        model: given("my-model", SettingSource::Flag("--model")),
        effort: given(effort, SettingSource::Flag("--effort")),
        ..Asked::default()
    };
    let lines = resolve(&asked("x-high"), &TurnDefaults::default(), &models().models).unwrap();
    assert_eq!(lines[2].value.as_deref(), Some("x-high"));
    for effort in ["High", "very high", &"a".repeat(33)] {
        let error =
            resolve(&asked(effort), &TurnDefaults::default(), &models().models).unwrap_err();
        assert!(matches!(error, CliError::EffortNotAWord { .. }), "{effort:?}: {error:?}");
        assert_eq!(error.exit(), Exit::Usage);
    }
    // No list at all: the same rule.
    let none = Asked { effort: given("High", SettingSource::Flag("--effort")), ..Asked::default() };
    assert!(matches!(
        resolve(&none, &TurnDefaults::default(), &[]),
        Err(CliError::EffortNotAWord { .. })
    ));
}

#[test]
fn each_setting_is_one_line_with_its_source_and_choices() {
    let lines = resolve(
        &Asked { model: given("gpt-5.4", SettingSource::Flag("--model")), ..Asked::default() },
        &TurnDefaults::default(),
        &models().models,
    )
    .unwrap();
    insta::assert_snapshot!(show(&lines));
}

#[test]
fn text_from_the_daemon_cannot_drive_the_terminal() {
    let line = Line {
        key: "model",
        value: Some("evil\x1b[2J".to_owned()),
        source: SettingSource::DaemonDefault,
        choices: vec!["evil\x1b[2J".to_owned()],
    };
    assert!(!show(&[line]).contains('\x1b'));
}

/// A context with `vars` and the client settings of a `config.toml` holding `text`.
fn context(env: &TestEnv, vars: &[(Var, &str)], config: Option<&str>) -> Context {
    let settings = match config {
        Some(text) => Settings::parse(&env.dirs.config().join("config.toml"), text),
        None => Settings::default(),
    };
    Context { env: Env::fixed(vars.iter().copied()), settings, ..env.context() }
}

#[tokio::test]
async fn efr_settings_asks_the_daemon_for_its_models_and_prints_the_settings() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = context(
        &env,
        &[(Var::Mode, "auto"), (Var::Model, "gpt-5.4")],
        Some("[model]\neffort = \"high\"\n"),
    );
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        assert_eq!(conn.hello().origin, Origin::Cli);
        conn.answer_models(&models()).await;
        conn.until_closed().await;
    };
    let line = command(&["settings", "--model", "gpt-5.5"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success, "{}", captured.stderr());
    let config = env.dirs.config().join("config.toml");
    assert_eq!(
        captured.stdout(),
        format!(
            "mode = auto  # EFR_MODE; choices: manual, cautious, auto, full\n\
             model = gpt-5.5  # --model; choices: gpt-5.5, gpt-5.4, my-model\n\
             effort = high  # {}; choices: low, medium, high, xhigh\n",
            config.display()
        )
    );
    assert_eq!(captured.stderr(), "");
}

/// The daemon's status with the sandbox `sandbox`, and nothing about full mode.
fn status(sandbox: Option<SandboxStatus>) -> AdminStatusResult {
    AdminStatusResult {
        daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
        version: "0.1.0".to_owned(),
        protocol: efr_protocol::PROTOCOL_VERSION,
        pid: 777,
        started_at: now(),
        screen_backend: "vt100".to_owned(),
        conversations: 0,
        shells: 0,
        providers: Vec::new(),
        catalog: None,
        roots: None,
        config: None,
        sandbox,
        sandbox_paths: None,
        full_mode: None,
        scratch: None,
    }
}

/// What `efr settings --mode auto` writes on stderr when the daemon's sandbox is
/// `sandbox`.
async fn choose_auto(sandbox: Option<SandboxStatus>) -> String {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = context(&env, &[], None);
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        conn.answer_models(&models()).await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::AdminStatus(_)), "{}", method.name());
        conn.reply(id, &status(sandbox)).await;
        conn.until_closed().await;
    };
    let line = command(&["settings", "--mode", "auto"]);
    let (exit, ()) = tokio::join!(Box::pin(run::run(&line, &ctx, &mut out)), script);
    assert_eq!(exit, Exit::Success, "{}", captured.stderr());
    assert!(captured.stdout().starts_with("mode = auto  # --mode;"), "{}", captured.stdout());
    captured.stderr()
}

#[tokio::test]
async fn choosing_auto_says_at_once_when_turns_run_as_cautious() {
    let down = SandboxStatus::unavailable("Landlock ABI 6 found; auto needs 9 (Linux 7.1)");
    assert_eq!(
        choose_auto(Some(down)).await,
        "efr: auto needs the sandbox; turns run as cautious: Landlock ABI 6 found; auto needs 9 (Linux 7.1). efr sandbox check shows more.\n"
    );
    let ready = SandboxStatus { available: true, reason: None, ..SandboxStatus::unavailable("") };
    assert_eq!(choose_auto(Some(ready)).await, "");
    // A daemon from before the sandbox says nothing about it.
    assert_eq!(choose_auto(None).await, "");
}

/// What `efr settings --mode full` gives, as its exit, stdout and stderr, when the
/// daemon's status says `full_mode` (`None`: the status says nothing of it; `Err`: the
/// daemon refuses the status) and the client's `config.toml` holds `config`.
async fn choose_full(
    full_mode: Result<Option<FullModeStatus>, ()>,
    config: Option<&str>,
) -> (Exit, String, String) {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = context(&env, &[], config);
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        conn.answer_models(&models()).await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::AdminStatus(_)), "{}", method.name());
        match full_mode {
            Ok(full_mode) => {
                let status = AdminStatusResult { full_mode, ..status(None) };
                conn.reply(id, &status).await;
            }
            Err(()) => {
                let body = ErrorBody {
                    code: ErrorCode::Forbidden,
                    message: "admin.status needs the admin scope".to_owned(),
                    data: None,
                };
                conn.fail(id, body).await;
            }
        }
        conn.until_closed().await;
    };
    let line = command(&["settings", "--mode=full"]);
    let (exit, ()) = tokio::join!(Box::pin(run::run(&line, &ctx, &mut out)), script);
    (exit, captured.stdout(), captured.stderr())
}

#[tokio::test]
async fn mode_full_says_what_it_does_once() {
    let allowed = FullModeStatus { allowed: true, refused: None };
    let (exit, stdout, stderr) = choose_full(Ok(Some(allowed)), None).await;
    assert_eq!(exit, Exit::Success, "{stderr}");
    assert!(stdout.starts_with("mode = full  # --mode;"), "{stdout}");
    // The test's stderr is no terminal, and its locale is not UTF-8: the lines are
    // plain, and the separator is `-`.
    assert_eq!(
        stderr,
        "full mode for this terminal: no sandbox, no questions\n\
         efr undo reverts the project and the files efr saw - ,mode default goes back\n"
    );
}

/// TM-Endings 8, rows 2 and 3: what `,mode full` says, in each depth.
#[test]
fn the_lines_of_full_mode_are_the_design() {
    let frame = Frame::load("Endings", 8).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, 1..=2, &super::full_lines(&options), depth);
    }
}

#[tokio::test]
async fn mode_full_without_the_gate_is_an_error_with_the_hint() {
    let off = FullModeStatus { allowed: false, refused: None };
    let (exit, stdout, stderr) = choose_full(Ok(Some(off)), None).await;
    // Exit 2 and nothing on stdout: the plugin keeps the terminal's old mode.
    assert_eq!(exit, Exit::Usage);
    assert_eq!(stdout, "");
    assert_eq!(
        stderr,
        "efr: full mode is off; to turn it on, run efr config set permissions.allow_full true \
         (docs/permissions.md, \"Full mode\")\n"
    );
}

#[tokio::test]
async fn mode_full_that_the_daemon_cannot_run_is_an_error_with_the_reason() {
    let root = FullModeStatus { allowed: true, refused: Some(FullRefusal::Root) };
    let (exit, stdout, stderr) = choose_full(Ok(Some(root)), None).await;
    assert_eq!(exit, Exit::Usage);
    assert_eq!(stdout, "");
    assert_eq!(stderr, "efr: full mode cannot run: efrd runs as root\n");
}

#[tokio::test]
async fn mode_full_reads_the_config_file_when_the_daemon_does_not_say() {
    const ALLOWED: &str = "[permissions]\nallow_full = true\n";
    // A status without full mode, or no status at all: the file decides.
    let (exit, _, stderr) = choose_full(Ok(None), Some(ALLOWED)).await;
    assert_eq!(exit, Exit::Success, "{stderr}");
    assert!(stderr.starts_with("full mode for this terminal: no sandbox"), "{stderr}");
    let (exit, _, stderr) = choose_full(Err(()), Some(ALLOWED)).await;
    assert_eq!(exit, Exit::Success, "{stderr}");
    let (exit, stdout, stderr) = choose_full(Ok(None), None).await;
    assert_eq!(exit, Exit::Usage);
    assert_eq!(stdout, "");
    assert!(stderr.starts_with("efr: full mode is off;"), "{stderr}");
}

#[tokio::test]
async fn full_mode_from_a_variable_or_the_file_asks_nothing_and_warns_nothing() {
    // `,model` and `,effort` hand the terminal's mode over as EFR_MODE: only `,mode full`
    // (the flag) checks the gate and warns, once per choice.
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = context(&env, &[(Var::Mode, "full")], None);
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        conn.answer_models(&models()).await;
        conn.until_closed().await;
    };
    let line = command(&["settings", "--model=gpt-5.4"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success, "{}", captured.stderr());
    assert!(captured.stdout().starts_with("mode = full  # EFR_MODE;"), "{}", captured.stdout());
    assert_eq!(captured.stderr(), "");
}

#[tokio::test]
async fn a_value_the_daemon_would_refuse_exits_with_two_and_prints_nothing() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = context(&env, &[(Var::Effort, "max")], None);
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        conn.answer_models(&models()).await;
        conn.until_closed().await;
    };
    let line = command(&["settings"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Usage);
    assert_eq!(captured.stdout(), "");
    assert_eq!(
        captured.stderr(),
        "efr: gpt-5.5 does not take the effort \"max\" (EFR_EFFORT); choose one of: low, \
         medium, high, xhigh\n"
    );
}

#[tokio::test]
async fn an_unknown_mode_fails_before_any_connection() {
    let env = TestEnv::new();
    // No daemon listens: the mode is checked first.
    let ctx = context(&env, &[(Var::Mode, "fast")], None);
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["settings"]), &ctx, &mut out).await;
    assert_eq!(exit, Exit::Usage);
    assert!(captured.stderr().contains("choose one of: manual, cautious, auto, full"));
}

#[tokio::test]
async fn a_daemon_that_cannot_list_models_fails_the_command() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::ModelsList(_)));
        let body = ErrorBody {
            code: ErrorCode::Internal,
            message: "models.list is not wired yet".to_owned(),
            data: None,
        };
        conn.fail(id, body).await;
        conn.until_closed().await;
    };
    let line = command(&["settings"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::DaemonError);
    assert!(captured.stderr().contains("models.list is not wired yet"), "{}", captured.stderr());
}

#[tokio::test]
async fn without_a_daemon_settings_exits_with_three() {
    let env = TestEnv::new();
    let (mut out, _captured) = capture();
    let exit = run::run(&command(&["settings"]), &env.context(), &mut out).await;
    assert_eq!(exit, Exit::NotRunning);
}

#[test]
fn the_client_config_keeps_the_turn_defaults_it_sets() {
    let path = Path::new(PATH);
    let settings =
        Settings::parse(path, "[permissions]\nmode = \"auto\"\n[model]\nname = \"gpt-5.4\"\n");
    assert_eq!(settings.turn, defaults(Some(Mode::Auto), Some("gpt-5.4"), None));
    let settings = Settings::parse(path, "");
    assert_eq!(settings.turn, defaults(None, None, None), "a mode left out is no file value");
}

#[test]
fn a_model_of_one_account_is_checked_in_the_list_of_that_account() {
    let mut list = models().models;
    for model in &mut list {
        model.provider = Some("openai-subscription".to_owned());
    }
    let mut other = list[0].clone();
    other.provider = Some("openai-subscription.b".to_owned());
    list.push(other);
    let ask = |value: &str| Asked {
        model: given(value, SettingSource::Flag("--model")),
        ..Asked::default()
    };

    let lines = resolve(&ask("b/gpt-5.5"), &TurnDefaults::default(), &list).unwrap();
    assert_eq!(lines[1].value.as_deref(), Some("b/gpt-5.5"));
    assert!(
        resolve(&ask("b/gpt-5.4"), &TurnDefaults::default(), &list).is_err(),
        "b lists no gpt-5.4"
    );
    assert!(resolve(&ask("home/gpt-5.5"), &TurnDefaults::default(), &list).is_err());
}
