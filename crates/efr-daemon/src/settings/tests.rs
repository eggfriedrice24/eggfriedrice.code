use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use efr_config::Settings;
use efr_conversation::{ConfigSource as _, HostInfo};
use efr_protocol::Mode;
use jiff::tz::TimeZone;
use pretty_assertions::assert_eq;
use tokio::sync::watch;

use crate::settings::{LiveSettings, conversation_config};
use crate::testing::{builtin_catalogs, builtin_models};

#[test]
fn the_conversation_settings_follow_the_config() {
    let mut config = Settings::default();
    config.model.name = Some("gpt-6-sol".to_owned());
    config.model.max_output_tokens = Some(2048);
    config.conversation.max_queued = 3;
    config.conversation.approval_timeout_secs = Some(90);
    config.conversation.update_interval_ms = 50;
    config.conversation.draft_interval_ms = 8;
    config.context.recent_commands = 3;
    config.model.system_prompt = "be brief".to_owned();
    config.permissions.mode = Mode::Auto;
    let host = HostInfo::new(Some("box".to_owned()), Some("Arch Linux".to_owned()));

    let settings = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/scratch"),
        host.clone(),
        TimeZone::UTC,
    );

    assert_eq!(settings.model, "gpt-6-sol");
    assert_eq!(settings.scratch_root, PathBuf::from("/d/scratch"));
    assert_eq!(settings.system_prompt.as_deref(), Some("be brief"));
    assert_eq!(settings.max_output_tokens, Some(2048));
    assert_eq!(settings.max_queued, 3);
    assert_eq!(settings.approval_timeout, Some(Duration::from_secs(90)));
    assert_eq!(settings.update_interval, Duration::from_millis(50));
    assert_eq!(settings.draft_interval, Duration::ZERO, "the key gates remote subscribers");
    assert_eq!(settings.recent_commands, 3);
    assert_eq!(settings.host, host);
    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(settings.effort, None);
}

#[test]
fn the_classifier_switch_and_the_away_wait_reach_the_conversations() {
    let convert = |config: &Settings| {
        conversation_config(
            config,
            &builtin_catalogs(),
            PathBuf::from("/d/s"),
            HostInfo::default(),
            TimeZone::UTC,
        )
    };
    let defaults = convert(&Settings::default());
    assert!(defaults.classifier_enabled);
    assert_eq!(defaults.away_wait, Duration::from_secs(300));
    assert_eq!(defaults.max_wakes_per_hour, 6);
    assert!(defaults.ask_user, "the model's question is on by default");

    let mut config = Settings::default();
    config.classifier.enabled = false;
    config.presence.away_wait_secs = 45;
    config.jobs.max_wakes_per_hour = 0;
    config.conversation.ask_user = false;
    let settings = convert(&config);
    assert!(!settings.ask_user, "conversation.ask_user reaches the conversations");
    assert!(!settings.classifier_enabled);
    assert_eq!(settings.away_wait, Duration::from_secs(45));
    assert_eq!(settings.max_wakes_per_hour, 0, "the wake limit reaches the conversations");
}

#[test]
fn the_turn_defaults_and_the_model_list_follow_the_config() {
    let mut config = Settings::default();
    config.permissions.mode = Mode::Auto;
    config.model.effort = Some("high".to_owned());
    config.openai.models = Some(vec!["gpt-next".into()]);

    let settings = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );

    assert_eq!(settings.mode, Mode::Auto);
    assert_eq!(settings.effort.as_deref(), Some("high"));
    assert_eq!(settings.models, builtin_models().effective(&config));
    assert!(settings.models.iter().any(|model| model.id == "gpt-next"));
}

#[test]
fn the_compaction_settings_reach_the_conversations_with_one_default() {
    assert_eq!(efr_config::DEFAULT_AUTO_AT, efr_conversation::DEFAULT_AUTO_AT);
    let mut config = Settings::default();
    let defaults = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );
    assert_eq!(defaults.compaction, efr_conversation::CompactionConfig::default());

    config.compaction.auto = false;
    config.compaction.auto_at = 60;
    let settings = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );

    assert_eq!(settings.compaction, efr_conversation::CompactionConfig::new(false, 60));
}

#[test]
fn the_conversations_read_the_latest_settings() {
    let (sender, receiver) = watch::channel(Arc::new(Settings::default()));
    let host = HostInfo::new(Some("box".to_owned()), None);
    let live = LiveSettings::new(
        receiver,
        PathBuf::from("/d/scratch"),
        host,
        TimeZone::UTC,
        builtin_catalogs(),
    );

    let before = live.current();
    assert_eq!(before.model, "gpt-6.3-astra");
    assert_eq!(before.system_prompt.as_deref(), Some(efr_config::DEFAULT_SYSTEM_PROMPT));
    let mut changed = Settings::default();
    changed.model.name = Some("gpt-6-sol".to_owned());
    changed.conversation.max_queued = 2;
    changed.permissions.mode = Mode::Manual;
    sender.send_replace(Arc::new(changed));

    let after = live.current();
    assert_eq!(after.model, "gpt-6-sol");
    assert_eq!(after.max_queued, 2);
    assert_eq!(before.mode, Mode::Cautious);
    assert_eq!(after.mode, Mode::Manual);
    assert_eq!(after.scratch_root, PathBuf::from("/d/scratch"));
    assert_eq!(before.model, "gpt-6.3-astra", "a value read stays");
}

#[test]
fn full_status_changes_when_undo_goes_off_at_reload() {
    use efr_protocol::{FullModeStatus, FullRefusal};

    let mut allowed = Settings::default();
    allowed.permissions.allow_full = true;
    let (sender, receiver) = watch::channel(Arc::new(allowed.clone()));
    let live = LiveSettings::new(
        receiver,
        PathBuf::from("/d/scratch"),
        HostInfo::default(),
        TimeZone::UTC,
        builtin_catalogs(),
    );
    let root = LiveSettings::new(
        sender.subscribe(),
        PathBuf::from("/d/scratch"),
        HostInfo::default(),
        TimeZone::UTC,
        builtin_catalogs(),
    )
    .with_root(true);

    let before = live.current().full_mode;
    // NOTE: a reload sends the new settings on this watch.
    let mut undo_off = allowed;
    undo_off.undo.enabled = false;
    sender.send_replace(Arc::new(undo_off));
    let after = live.current().full_mode;

    assert_eq!(before, FullModeStatus { allowed: true, refused: None });
    assert_eq!(after, FullModeStatus { allowed: true, refused: Some(FullRefusal::UndoOff) });
    assert_eq!(root.current().full_mode.refused, Some(FullRefusal::Root));
}

/// A default model of another company than the provider reaches the conversations, so
/// a prompt that queued before the reload fails with the same text as efrd's refusal
/// of a new prompt (v0.0.4, C3.5).
#[test]
fn a_foreign_default_model_reaches_the_conversations_with_efrd_s_text() {
    let mut config = Settings::default();
    config.model.provider = "openai-subscription".to_owned();
    config.model.name = Some("claude-opus-5-5".to_owned());
    let settings = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );

    let foreign = settings.foreign_model.clone().expect("the default is foreign");
    let turn = efr_conversation::ConversationError::ForeignModel {
        name: foreign.name,
        company: foreign.company,
        provider: foreign.provider,
        login: foreign.login,
    };
    let refusal = crate::error::DaemonError::ForeignModel {
        name: "claude-opus-5-5".to_owned(),
        company: efr_config::ModelCompany::Anthropic,
        provider: "openai-subscription".to_owned(),
    };
    assert_eq!(turn.to_string(), refusal.to_string());

    config.model.name = Some("gpt-5.5".to_owned());
    let fits = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );
    assert_eq!(fits.foreign_model, None);
}

#[test]
fn the_effort_of_each_company_reaches_the_conversations_for_its_providers() {
    let mut config = Settings::default();
    config.model.effort = Some("low".to_owned());
    config.openai.effort = Some("high".to_owned());
    config.anthropic.effort = Some("max".to_owned());

    let settings = conversation_config(
        &config,
        &builtin_catalogs(),
        PathBuf::from("/d/s"),
        HostInfo::default(),
        TimeZone::UTC,
    );

    assert_eq!(settings.effort.as_deref(), Some("low"));
    let efforts: Vec<(&str, &str)> = settings
        .provider_efforts
        .iter()
        .map(|(provider, effort)| (provider.as_str(), effort.as_str()))
        .collect();
    assert_eq!(
        efforts,
        [("anthropic-api", "max"), ("openai-api", "high"), ("openai-subscription", "high")]
    );
}

#[test]
fn the_web_settings_reach_the_conversations() {
    let convert = |config: &Settings| {
        conversation_config(
            config,
            &builtin_catalogs(),
            PathBuf::from("/d/s"),
            HostInfo::default(),
            TimeZone::UTC,
        )
        .web
    };
    assert_eq!(convert(&Settings::default()), efr_conversation::WebConfig::default());
    let cases = [
        (efr_config::WebSearch::Mode, efr_conversation::WebSearch::Mode),
        (efr_config::WebSearch::Off, efr_conversation::WebSearch::Off),
        (efr_config::WebSearch::Cached, efr_conversation::WebSearch::Cached),
        (efr_config::WebSearch::Live, efr_conversation::WebSearch::Live),
    ];
    for (setting, value) in cases {
        let mut config = Settings::default();
        config.web.search = setting;
        config.web.max_searches = 7;
        assert_eq!(convert(&config), efr_conversation::WebConfig::new(value, 7));
    }
}
