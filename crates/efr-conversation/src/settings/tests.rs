use std::path::Path;

use efr_protocol::{
    CacheMode, EffectiveSettings, ErrorCode, FullModeStatus, FullRefusal, Mode, ModeFallback,
    ModelInfo, ModelSource, NetworkMode, Origin, OverriddenSettings, SandboxStatus, TurnSettings,
};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Place, failure, resolve};
use crate::{ConversationConfig, ConversationError};

const HOME: &str = "/home/u";

/// A sandbox that the probe found ready.
fn ready() -> SandboxStatus {
    SandboxStatus {
        available: true,
        reason: None,
        fix: None,
        landlock_abi: Some(10),
        errata: Some(0xf),
        bwrap: Some("/usr/bin/bwrap".into()),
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

/// A turn outside any registered project, with `sandbox`.
fn place(sandbox: &SandboxStatus) -> Place<'_> {
    Place { sandbox, project_root: None, home: Path::new(HOME), wake: false, pick: None }
}

/// A turn outside any registered project, with a ready sandbox, of a conversation
/// whose mode pick is `pick`.
fn picked(sandbox: &SandboxStatus, pick: Mode) -> Place<'_> {
    Place { pick: Some(pick), ..place(sandbox) }
}

/// A wake turn outside any registered project, with `sandbox`.
fn woke(sandbox: &SandboxStatus) -> Place<'_> {
    Place { wake: true, ..place(sandbox) }
}

fn model(id: &str, efforts: &[&str], default_effort: &str) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        provider: None,
        efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
        default_effort: Some(default_effort.to_owned()),
        default: id == "gpt-5.5",
        source: ModelSource::Builtin,
        context_window: None,
        max_context_window: None,
        prefer_websockets: false,
        legacy: false,
    }
}

fn config() -> ConversationConfig {
    let mut config = ConversationConfig::new("gpt-5.5", "/scratch");
    config.models = vec![
        model("gpt-6-sol", &["low", "medium", "high", "xhigh", "max", "ultra"], "medium"),
        model("gpt-5.5", &["low", "medium", "high", "xhigh"], "medium"),
    ];
    config
}

fn asked(mode: Option<Mode>, model: Option<&str>, effort: Option<&str>) -> TurnSettings {
    TurnSettings {
        mode,
        model: model.map(str::to_owned),
        provider: None,
        effort: effort.map(str::to_owned),
        default_mode: false,
    }
}

/// A prompt that asks for the config's mode: `,mode default` or `--mode default`.
fn default_mode() -> TurnSettings {
    TurnSettings { default_mode: true, ..TurnSettings::default() }
}

#[test]
fn a_prompt_without_settings_runs_with_the_config_defaults() {
    let mut config = config();
    config.effort = Some("high".to_owned());
    config.mode = Mode::Manual;

    let settings =
        resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready())).unwrap();

    assert_eq!(
        settings,
        EffectiveSettings {
            mode: Mode::Manual,
            model: "gpt-5.5".to_owned(),
            effort: Some("high".to_owned()),
            provider: None,
            many_accounts: false,
            overridden: OverriddenSettings::default(),
            fallback: None,
            default_effort: None,
            mode_pick: None,
        }
    );
}

#[test]
fn a_prompts_own_values_win_and_are_marked() {
    let settings = resolve(
        &asked(Some(Mode::Auto), Some("gpt-6-sol"), Some("ultra")),
        &config(),
        Origin::Cli,
        place(&ready()),
    )
    .unwrap();

    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(settings.model, "gpt-6-sol");
    assert_eq!(settings.effort.as_deref(), Some("ultra"));
    assert_eq!(settings.overridden, OverriddenSettings { mode: true, model: true, effort: true });
}

#[test]
fn no_effort_leaves_it_to_the_backend() {
    let settings =
        resolve(&asked(None, Some("gpt-6-sol"), None), &config(), Origin::Shell, place(&ready()))
            .unwrap();
    assert_eq!(settings.effort, None);
    assert_eq!(settings.overridden, OverriddenSettings { model: true, ..Default::default() });
    // NOTE: for display only: the model's default from the list, which `,model` names.
    let listed = config().models.iter().find(|info| info.id == "gpt-6-sol").cloned().unwrap();
    assert_eq!(settings.default_effort, listed.default_effort);
}

#[test]
fn a_remote_turn_runs_in_auto_only_when_its_prompt_asks_for_auto() {
    let mut config = config();
    config.mode = Mode::Auto;
    let on_phone = |mode: Option<Mode>| {
        resolve(&asked(mode, None, None), &config, Origin::Phone, place(&ready())).unwrap()
    };
    let local = resolve(&TurnSettings::default(), &config, Origin::Proxy, place(&ready())).unwrap();

    assert_eq!(on_phone(None).mode, Mode::Cautious, "an auto default never reaches the phone");
    assert_eq!(on_phone(Some(Mode::Auto)).mode, Mode::Auto);
    assert!(on_phone(Some(Mode::Auto)).overridden.mode);
    assert_eq!(on_phone(Some(Mode::Full)).mode, Mode::Auto, "never full from the phone");
    assert_eq!(on_phone(Some(Mode::Manual)).mode, Mode::Manual, "a stricter mode stays");
    assert_eq!(local.mode, Mode::Auto);

    config.mode = Mode::Manual;
    let manual = resolve(&TurnSettings::default(), &config, Origin::Phone, place(&ready()));
    assert_eq!(manual.unwrap().mode, Mode::Manual, "a stricter default stays");
}

#[test]
fn a_model_outside_the_list_fails_with_the_choices() {
    let error =
        resolve(&asked(None, Some("gpt-4o"), None), &config(), Origin::Shell, place(&ready()))
            .unwrap_err();

    assert!(
        matches!(
            &error,
            ConversationError::InvalidSetting { setting: "model", value, model: None, choices, from_config: false }
                if value == "gpt-4o" && *choices == ["gpt-6-sol", "gpt-5.5"]
        ),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "the model gpt-4o is not in the model list; choose one of: gpt-6-sol, gpt-5.5"
    );
}

#[test]
fn an_effort_the_model_does_not_take_fails_with_its_efforts() {
    let error =
        resolve(&asked(None, None, Some("ultra")), &config(), Origin::Shell, place(&ready()))
            .unwrap_err();

    assert_eq!(
        error.to_string(),
        "the effort ultra is not an effort of gpt-5.5; choose one of: low, medium, high, xhigh"
    );
    let body = failure(&error);
    assert_eq!(body.code, ErrorCode::Invalid);
    assert_eq!(
        body.data,
        Some(json!({
            "setting": "effort",
            "value": "ultra",
            "model": "gpt-5.5",
            "choices": ["low", "medium", "high", "xhigh"],
        }))
    );
}

#[test]
fn a_config_effort_that_the_model_does_not_take_gives_way_to_the_models_default() {
    let mut config = config();
    config.effort = Some("ultra".to_owned());
    let fits =
        resolve(&asked(None, Some("gpt-6-sol"), None), &config, Origin::Shell, place(&ready()));
    let other = resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready()));

    assert_eq!(fits.unwrap().effort.as_deref(), Some("ultra"));
    let other = other.unwrap();
    assert_eq!(other.effort.as_deref(), Some("medium"), "the default effort of gpt-5.5");
    assert!(!other.overridden.effort);
    // The prompt's own effort still fails with the choices.
    let error = resolve(&asked(None, None, Some("ultra")), &config, Origin::Shell, place(&ready()))
        .unwrap_err();
    assert!(matches!(error, ConversationError::InvalidSetting { from_config: false, .. }));
}

#[test]
fn the_effort_of_a_models_provider_wins_over_the_default_effort() {
    let mut config = config();
    config.models[0].provider = Some("anthropic-api".to_owned());
    config.models[1].provider = Some("openai-api".to_owned());
    config.effort = Some("low".to_owned());
    config.provider_efforts.insert("anthropic-api".to_owned(), "max".to_owned());

    let claude =
        resolve(&asked(None, Some("gpt-6-sol"), None), &config, Origin::Shell, place(&ready()));
    let gpt = resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready()));

    assert_eq!(claude.unwrap().effort.as_deref(), Some("max"));
    assert_eq!(gpt.unwrap().effort.as_deref(), Some("low"));
}

#[test]
fn without_a_model_list_any_model_and_any_effort_word_pass() {
    let config = ConversationConfig::new("gpt-4.1", "/scratch");

    let settings = resolve(
        &asked(None, Some("o3-mini"), Some("minimal")),
        &config,
        Origin::Shell,
        place(&ready()),
    )
    .unwrap();
    let empty = resolve(&asked(None, Some(" "), None), &config, Origin::Shell, place(&ready()));
    let odd =
        resolve(&asked(None, None, Some("High Effort")), &config, Origin::Shell, place(&ready()));

    assert_eq!(settings.model, "o3-mini");
    assert_eq!(settings.effort.as_deref(), Some("minimal"));
    assert!(matches!(empty, Err(ConversationError::InvalidSetting { setting: "model", .. })));
    assert!(matches!(
        odd,
        Err(ConversationError::InvalidSetting { setting: "effort", ref choices, .. }) if choices.is_empty()
    ));
}

#[test]
fn a_model_whose_efforts_are_not_known_takes_any_effort_word() {
    let mut config = config();
    config.models.push(ModelInfo {
        id: "gpt-next".to_owned(),
        provider: None,
        efforts: Vec::new(),
        default_effort: None,
        default: false,
        source: ModelSource::Config,
        context_window: None,
        max_context_window: None,
        prefer_websockets: false,
        legacy: false,
    });

    let settings = resolve(
        &asked(None, Some("gpt-next"), Some("turbo")),
        &config,
        Origin::Shell,
        place(&ready()),
    )
    .unwrap();

    assert_eq!(settings.effort.as_deref(), Some("turbo"));
}

#[test]
fn auto_falls_back_to_cautious_with_the_probes_reason() {
    let unavailable = SandboxStatus::unavailable("Landlock ABI 6 found; auto needs 9 (Linux 7.1)");

    let settings = resolve(
        &asked(Some(Mode::Auto), None, None),
        &config(),
        Origin::Shell,
        place(&unavailable),
    )
    .unwrap();

    assert_eq!(settings.mode, Mode::Cautious);
    assert!(settings.overridden.mode, "the prompt still asked for a mode");
    assert_eq!(
        settings.fallback,
        Some(ModeFallback {
            asked: Mode::Auto,
            reason: "Landlock ABI 6 found; auto needs 9 (Linux 7.1)".to_owned(),
        })
    );
}

#[test]
fn an_unavailable_sandbox_without_a_reason_still_names_one() {
    let mut unavailable = SandboxStatus::unavailable("");
    unavailable.reason = None;
    let mut config = config();
    config.mode = Mode::Auto;

    let settings =
        resolve(&TurnSettings::default(), &config, Origin::Shell, place(&unavailable)).unwrap();

    assert_eq!(settings.mode, Mode::Cautious);
    assert_eq!(
        settings.fallback.map(|fallback| fallback.reason),
        Some(ModeFallback::UNAVAILABLE_REASON.to_owned())
    );
}

#[test]
fn a_project_at_home_or_above_runs_auto_as_cautious() {
    let ready = ready();
    for root in [HOME, "/home", "/"] {
        let place = Place { project_root: Some(Path::new(root)), ..place(&ready) };
        let settings =
            resolve(&asked(Some(Mode::Auto), None, None), &config(), Origin::Shell, place).unwrap();
        assert_eq!(settings.mode, Mode::Cautious, "{root}");
        assert_eq!(
            settings.fallback.map(|fallback| fallback.reason),
            Some(ModeFallback::HOME_PROJECT_REASON.to_owned()),
            "{root}"
        );
    }
    let project = Place { project_root: Some(Path::new("/home/u/dotfiles")), ..place(&ready) };
    let settings =
        resolve(&asked(Some(Mode::Auto), None, None), &config(), Origin::Shell, project).unwrap();
    assert_eq!((settings.mode, settings.fallback), (Mode::Auto, None));
}

#[test]
fn only_auto_needs_the_sandbox() {
    let unavailable = SandboxStatus::unavailable("bubblewrap is not installed");
    for mode in [Mode::Manual, Mode::Cautious] {
        let settings =
            resolve(&asked(Some(mode), None, None), &config(), Origin::Shell, place(&unavailable))
                .unwrap();
        assert_eq!((settings.mode, settings.fallback), (mode, None));
    }
    // A phone turn in auto falls back as a local one.
    let auto = asked(Some(Mode::Auto), None, None);
    let phone = resolve(&auto, &config(), Origin::Phone, place(&unavailable)).unwrap();
    let local = resolve(&auto, &config(), Origin::Shell, place(&unavailable)).unwrap();
    assert_eq!(phone.mode, Mode::Cautious);
    assert!(phone.fallback.is_some());
    assert_eq!(phone.fallback, local.fallback);
}

/// `config` with full mode allowed by `permissions.allow_full`, and `refused` as the
/// daemon's refusal.
fn allowing_full(refused: Option<FullRefusal>) -> ConversationConfig {
    let mut config = config();
    config.full_mode = FullModeStatus { allowed: true, refused };
    config
}

#[test]
fn resolve_refuses_full_while_the_daemon_does_not_allow_it() {
    let full = asked(Some(Mode::Full), None, None);
    let error = resolve(&full, &config(), Origin::Shell, place(&ready())).unwrap_err();
    assert!(matches!(error, ConversationError::FullModeOff), "{error:?}");
    assert_eq!(
        error.to_string(),
        "full mode is off; to turn it on, run efr config set permissions.allow_full true \
         (docs/permissions.md, \"Full mode\")"
    );
    let body = failure(&error);
    assert_eq!(body.code, ErrorCode::Invalid);
    assert_eq!(
        body.data,
        Some(
            json!({ "setting": "mode", "value": "full", "choices": ["manual", "cautious", "auto"] })
        )
    );

    // A config default of full needs the same gate.
    let mut config = config();
    config.mode = Mode::Full;
    let error = resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready()));
    assert!(matches!(error, Err(ConversationError::FullModeOff)), "{error:?}");

    // Allowed, with no refusal, the turn runs in full mode with no fallback, also with
    // no sandbox.
    let unavailable = SandboxStatus::unavailable("bubblewrap is not installed");
    let settings =
        resolve(&full, &allowing_full(None), Origin::Shell, place(&unavailable)).unwrap();
    assert_eq!((settings.mode, settings.fallback), (Mode::Full, None));
    assert!(settings.overridden.mode);
}

#[test]
fn resolve_refuses_full_with_each_refusal() {
    let full = asked(Some(Mode::Full), None, None);
    for refusal in FullRefusal::ALL {
        let error = resolve(&full, &allowing_full(Some(refusal)), Origin::Shell, place(&ready()))
            .unwrap_err();
        assert!(
            matches!(error, ConversationError::FullModeRefused { refusal: got } if got == refusal),
            "{error:?}"
        );
        assert_eq!(error.to_string(), format!("full mode cannot run: {}", refusal.describe()));
        assert_eq!(failure(&error).code, ErrorCode::Invalid);
    }
    // A refusal holds only for full mode.
    let auto = asked(Some(Mode::Auto), None, None);
    let settings =
        resolve(&auto, &allowing_full(Some(FullRefusal::Root)), Origin::Shell, place(&ready()))
            .unwrap();
    assert_eq!(settings.mode, Mode::Auto);
}

#[test]
fn a_refused_config_default_of_full_runs_as_auto_with_the_reason() {
    let mut config = allowing_full(Some(FullRefusal::Root));
    config.mode = Mode::Full;

    let settings = resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready()));
    let unavailable = SandboxStatus::unavailable("bubblewrap is not installed");
    let no_sandbox =
        resolve(&TurnSettings::default(), &config, Origin::Shell, place(&unavailable)).unwrap();
    let named =
        resolve(&asked(Some(Mode::Full), None, None), &config, Origin::Shell, place(&ready()));

    let settings = settings.unwrap();
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(
        settings.fallback,
        Some(ModeFallback {
            asked: Mode::Full,
            reason: "full mode cannot run: efrd runs as root".to_owned()
        })
    );
    assert!(!settings.overridden.mode);
    assert_eq!(no_sandbox.mode, Mode::Cautious, "auto falls back further without a sandbox");
    assert_eq!(
        no_sandbox.fallback,
        Some(ModeFallback {
            asked: Mode::Full,
            reason: "full mode cannot run: efrd runs as root; bubblewrap is not installed"
                .to_owned()
        })
    );
    assert!(
        matches!(named, Err(ConversationError::FullModeRefused { refusal: FullRefusal::Root })),
        "a prompt that names full still fails: {named:?}"
    );

    // A config default of full that the daemon allows runs as full.
    let mut allowed = allowing_full(None);
    allowed.mode = Mode::Full;
    let full = resolve(&TurnSettings::default(), &allowed, Origin::Shell, place(&ready())).unwrap();
    assert_eq!((full.mode, full.fallback), (Mode::Full, None));
}

#[test]
fn a_phone_full_prompt_is_capped_before_the_gate() {
    let full = asked(Some(Mode::Full), None, None);
    let phone = resolve(&full, &config(), Origin::Phone, place(&ready())).unwrap();
    assert_eq!((phone.mode, phone.fallback), (Mode::Auto, None), "no error, no fallback");
    let refused = allowing_full(Some(FullRefusal::Root));
    let phone = resolve(&full, &refused, Origin::Phone, place(&ready())).unwrap();
    assert_eq!(phone.mode, Mode::Auto);
}

#[test]
fn full_refused_without_allow_full() {
    let full = asked(Some(Mode::Full), None, None);
    let mut config = config();
    config.full_mode = FullModeStatus { allowed: false, refused: None };
    let error = resolve(&full, &config, Origin::Shell, place(&ready())).unwrap_err();
    assert!(matches!(error, ConversationError::FullModeOff), "{error:?}");
    // The gate holds also when the daemon would refuse full mode for another reason.
    config.full_mode = FullModeStatus { allowed: false, refused: Some(FullRefusal::Root) };
    let error = resolve(&full, &config, Origin::Shell, place(&ready())).unwrap_err();
    assert!(matches!(error, ConversationError::FullModeOff), "{error:?}");
}

#[test]
fn full_refused_as_root() {
    let full = asked(Some(Mode::Full), None, None);
    let config = allowing_full(Some(FullRefusal::Root));
    let error = resolve(&full, &config, Origin::Shell, place(&ready())).unwrap_err();
    assert!(
        matches!(error, ConversationError::FullModeRefused { refusal: FullRefusal::Root }),
        "{error:?}"
    );
    assert_eq!(error.to_string(), "full mode cannot run: efrd runs as root");
}

#[test]
fn full_refused_with_undo_off() {
    let full = asked(Some(Mode::Full), None, None);
    for refusal in [FullRefusal::UndoOff, FullRefusal::SnapshotOff] {
        let config = allowing_full(Some(refusal));
        let error = resolve(&full, &config, Origin::Shell, place(&ready())).unwrap_err();
        assert!(
            matches!(error, ConversationError::FullModeRefused { refusal: got } if got == refusal),
            "{error:?}"
        );
    }
}

#[test]
fn wake_turn_of_full_runs_as_auto() {
    let full = asked(Some(Mode::Full), None, None);
    let settings = resolve(&full, &allowing_full(None), Origin::Shell, woke(&ready())).unwrap();
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(
        settings.fallback,
        Some(ModeFallback {
            asked: Mode::Full,
            reason: "a turn that a job notice starts runs with at most auto".to_owned()
        })
    );
    // The cap holds for a config default of full too.
    let mut config = allowing_full(None);
    config.mode = Mode::Full;
    let default = resolve(&TurnSettings::default(), &config, Origin::Shell, woke(&ready()));
    assert_eq!(default.unwrap().mode, Mode::Auto);
    // A wake turn of another mode keeps its mode and records nothing.
    let cautious = asked(Some(Mode::Cautious), None, None);
    let settings = resolve(&cautious, &allowing_full(None), Origin::Shell, woke(&ready()));
    assert_eq!(settings.map(|s| (s.mode, s.fallback)).unwrap(), (Mode::Cautious, None));
}

#[test]
fn wake_turn_of_full_without_sandbox_runs_as_cautious() {
    let full = asked(Some(Mode::Full), None, None);
    let unavailable = SandboxStatus::unavailable("bubblewrap is not installed");
    let settings = resolve(&full, &allowing_full(None), Origin::Shell, woke(&unavailable)).unwrap();
    assert_eq!(settings.mode, Mode::Cautious);
    assert_eq!(
        settings.fallback,
        Some(ModeFallback {
            asked: Mode::Full,
            reason: "a turn that a job notice starts runs with at most auto; bubblewrap is not \
                     installed"
                .to_owned()
        })
    );
}

#[test]
fn wake_turn_of_full_with_the_gate_off_runs_as_auto() {
    let full = asked(Some(Mode::Full), None, None);
    let settings = resolve(&full, &config(), Origin::Shell, woke(&ready())).unwrap();
    assert_eq!(settings.mode, Mode::Auto, "the cap comes before the gate");
    assert_eq!(settings.fallback.map(|f| f.asked), Some(Mode::Full));
    // So does a refusal of the daemon: the wake turn runs as auto with no error.
    let refused = allowing_full(Some(FullRefusal::Root));
    let settings = resolve(&full, &refused, Origin::Shell, woke(&ready())).unwrap();
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(
        settings.fallback.map(|f| f.reason),
        Some(ModeFallback::WAKE_REASON.to_owned()),
        "only the reason of the wake cap"
    );
}

#[test]
fn a_phone_wake_turn_of_full_runs_as_auto_with_no_fallback() {
    let full = asked(Some(Mode::Full), None, None);
    let settings = resolve(&full, &allowing_full(None), Origin::Phone, woke(&ready())).unwrap();
    assert_eq!((settings.mode, settings.fallback), (Mode::Auto, None));
}

#[test]
fn a_local_prompt_with_no_mode_runs_in_the_pick() {
    let config = allowing_full(None);
    for origin in [Origin::Shell, Origin::Cli, Origin::Proxy] {
        for pick in [Mode::Manual, Mode::Cautious, Mode::Auto] {
            let settings =
                resolve(&TurnSettings::default(), &config, origin, picked(&ready(), pick)).unwrap();
            assert_eq!(settings.mode, pick, "{origin:?}");
            assert_eq!(settings.mode_pick, Some(pick), "{origin:?}: the pick goes on");
            assert!(!settings.overridden.mode, "the prompt named no mode");
            assert_eq!(settings.fallback, None);
        }
    }
}

#[test]
fn a_pick_of_full_runs_a_prompt_with_no_mode_as_auto() {
    // NOTE: also with the gate on (it went off and on again): only a prompt that names
    // full runs in full mode.
    for config in [allowing_full(None), config()] {
        for origin in [Origin::Shell, Origin::Cli] {
            let settings =
                resolve(&TurnSettings::default(), &config, origin, picked(&ready(), Mode::Full))
                    .unwrap();
            assert_eq!(settings.mode, Mode::Auto, "{origin:?}");
            let reason = ModeFallback::CARRIED_FULL_REASON.to_owned();
            let fallback = ModeFallback { asked: Mode::Full, reason };
            assert_eq!(settings.fallback, Some(fallback), "the row says why (T7)");
            assert_eq!(settings.mode_pick, Some(Mode::Full), "the pick goes on");
        }
    }
    // And further down, when auto cannot run either.
    let unavailable = SandboxStatus::unavailable("bubblewrap is not installed");
    let settings = resolve(
        &TurnSettings::default(),
        &config(),
        Origin::Shell,
        picked(&unavailable, Mode::Full),
    )
    .unwrap();
    assert_eq!(settings.mode, Mode::Cautious);
    assert_eq!(
        settings.fallback.map(|fallback| fallback.reason),
        Some(format!("{}; bubblewrap is not installed", ModeFallback::CARRIED_FULL_REASON))
    );
    // A pick below full takes no fallback.
    let settings =
        resolve(&TurnSettings::default(), &config(), Origin::Shell, picked(&ready(), Mode::Auto));
    assert_eq!(settings.unwrap().fallback, None);
    let mut config = allowing_full(None);
    config.mode = Mode::Full;
    let settings =
        resolve(&TurnSettings::default(), &config, Origin::Shell, picked(&ready(), Mode::Auto));
    assert_eq!(settings.unwrap().mode, Mode::Auto, "a pick wins over a config default of full");
    let none = resolve(&TurnSettings::default(), &config, Origin::Shell, place(&ready()));
    assert_eq!(none.unwrap().mode, Mode::Full, "a config default of full with no pick stays");
}

#[test]
fn a_named_mode_runs_and_only_the_plugin_picks_it() {
    let allowed = allowing_full(None);
    let shell = resolve(
        &asked(Some(Mode::Full), None, None),
        &allowed,
        Origin::Shell,
        picked(&ready(), Mode::Auto),
    )
    .unwrap();
    assert_eq!((shell.mode, shell.mode_pick), (Mode::Full, Some(Mode::Full)));
    // `efr send --mode full` runs full for this prompt and leaves the pick.
    let cli = resolve(
        &asked(Some(Mode::Full), None, None),
        &allowed,
        Origin::Cli,
        picked(&ready(), Mode::Manual),
    )
    .unwrap();
    assert_eq!((cli.mode, cli.mode_pick), (Mode::Full, Some(Mode::Manual)));
    let first =
        resolve(&asked(Some(Mode::Full), None, None), &allowed, Origin::Cli, place(&ready()));
    assert_eq!(first.unwrap().mode_pick, None, "a cli prompt sets no pick");
    // A named full with the gate off still fails.
    let off = resolve(
        &asked(Some(Mode::Full), None, None),
        &config(),
        Origin::Shell,
        picked(&ready(), Mode::Full),
    );
    assert!(matches!(off, Err(ConversationError::FullModeOff)), "{off:?}");
}

#[test]
fn a_prompt_that_asks_for_the_default_mode_runs_the_config_default() {
    let mut config = allowing_full(None);
    config.mode = Mode::Auto;
    let shell =
        resolve(&default_mode(), &config, Origin::Shell, picked(&ready(), Mode::Full)).unwrap();
    assert_eq!((shell.mode, shell.mode_pick), (Mode::Auto, None), ",mode default ends the pick");
    assert!(!shell.overridden.mode);
    let cli =
        resolve(&default_mode(), &config, Origin::Cli, picked(&ready(), Mode::Manual)).unwrap();
    assert_eq!(
        (cli.mode, cli.mode_pick),
        (Mode::Auto, Some(Mode::Manual)),
        "--mode default is for one prompt"
    );
}

#[test]
fn a_phone_prompt_keeps_its_own_rule_and_passes_the_pick_on() {
    let config = allowing_full(None);
    let on_phone = |settings: TurnSettings, pick: Mode| {
        let settings = resolve(&settings, &config, Origin::Phone, picked(&ready(), pick)).unwrap();
        (settings.mode, settings.mode_pick)
    };
    let full = Some(Mode::Full);
    assert_eq!(on_phone(TurnSettings::default(), Mode::Full), (Mode::Cautious, full));
    assert_eq!(on_phone(asked(Some(Mode::Auto), None, None), Mode::Full), (Mode::Auto, full));
    assert_eq!(on_phone(asked(Some(Mode::Full), None, None), Mode::Full), (Mode::Auto, full));
    assert_eq!(on_phone(default_mode(), Mode::Full), (Mode::Cautious, full), "ignored");
    let manual = Some(Mode::Manual);
    assert_eq!(on_phone(default_mode(), Mode::Manual), (Mode::Cautious, manual));
    assert_eq!(on_phone(TurnSettings::default(), Mode::Manual), (Mode::Cautious, manual));
}

#[test]
fn a_wake_turn_of_a_full_pick_runs_as_auto_and_passes_the_pick_on() {
    let ready = ready();
    let full = asked(Some(Mode::Full), None, None);
    let place = Place { pick: Some(Mode::Full), ..woke(&ready) };
    let settings = resolve(&full, &allowing_full(None), Origin::Shell, place).unwrap();
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(settings.fallback.map(|f| f.reason), Some(ModeFallback::WAKE_REASON.to_owned()));
    assert_eq!(settings.mode_pick, Some(Mode::Full), "a wake turn never changes the pick");
    let auto = asked(Some(Mode::Auto), None, None);
    let place = Place { pick: Some(Mode::Manual), ..woke(&ready) };
    let settings = resolve(&auto, &allowing_full(None), Origin::Shell, place).unwrap();
    assert_eq!((settings.mode, settings.mode_pick), (Mode::Auto, Some(Mode::Manual)));
}

#[test]
fn a_prompt_names_one_of_two_accounts_that_list_its_model() {
    let mut config = config();
    let mut work = config.models[1].clone();
    work.provider = Some("anthropic-api.work".to_owned());
    config.models[1].provider = Some("anthropic-api".to_owned());
    config.models[0].provider = Some("anthropic-api".to_owned());
    config.models.push(work);
    let named = |provider: &str| TurnSettings {
        model: Some("gpt-5.5".to_owned()),
        provider: Some(provider.to_owned()),
        ..TurnSettings::default()
    };

    let work = resolve(&named("work"), &config, Origin::Shell, place(&ready())).unwrap();
    assert_eq!(work.provider.as_deref(), Some("anthropic-api.work"));
    let plain =
        resolve(&asked(None, Some("gpt-5.5"), None), &config, Origin::Shell, place(&ready()));
    assert_eq!(plain.unwrap().provider, None, "the router picks the first one");

    let unknown = resolve(&named("home"), &config, Origin::Shell, place(&ready())).unwrap_err();
    assert_eq!(
        unknown.to_string(),
        "the provider home is no provider with a login; choose one of: anthropic-api, anthropic-api.work"
    );
    let mut only = named("work");
    only.model = Some("gpt-6-sol".to_owned());
    let missing = resolve(&only, &config, Origin::Shell, place(&ready())).unwrap_err();
    assert_eq!(
        missing.to_string(),
        "the provider work does not list gpt-6-sol; choose one of: anthropic-api"
    );
}

#[test]
fn the_settings_tell_when_two_accounts_list_the_model() {
    let mut config = config();
    config.models[0].provider = Some("openai-subscription".to_owned());
    config.models[1].provider = Some("openai-subscription".to_owned());
    let mut b = config.models[1].clone();
    b.provider = Some("openai-subscription.b".to_owned());
    config.models.push(b);
    let run = |model: &str| {
        resolve(&asked(None, Some(model), None), &config, Origin::Shell, place(&ready())).unwrap()
    };

    assert!(run("gpt-5.5").many_accounts, "the plan and b list gpt-5.5");
    assert!(!run("gpt-6-sol").many_accounts, "only the plan lists gpt-6-sol");
    let mut one = ConversationConfig::new("gpt-5.5", "/scratch");
    one.models = vec![model("gpt-5.5", &["low"], "low")];
    let alone = resolve(&TurnSettings::default(), &one, Origin::Shell, place(&ready())).unwrap();
    assert!(!alone.many_accounts, "one account");
}
