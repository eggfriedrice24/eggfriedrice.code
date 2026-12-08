use std::path::{Path, PathBuf};

use efr_permissions::{Action, CommandPattern, Effect, PermissionsError, Policy, Resource, Rule};
use efr_protocol::Mode;
use efr_stdx::env::Var;
use pretty_assertions::assert_eq;

use crate::{
    AutoOnOff, CacheTtlChoice, CallsView, CompactionSettings, ConfigError, Location, ModelEntry,
    ModelLimits, ResumePicker, ScreenChoice, Settings, Source, SudoCache, WebSocketChoice,
};

const PATH: &str = "/home/u/.config/efr/config.toml";

fn path() -> &'static Path {
    Path::new(PATH)
}

fn parse(text: &str) -> Result<Settings, ConfigError> {
    Settings::parse(path(), Some(text))
}

#[test]
fn without_a_file_every_value_is_the_default() {
    let settings = Settings::parse(path(), None).unwrap();

    assert_eq!(settings.log, "info");
    assert_eq!(settings.screen, ScreenChoice::Auto);
    assert_eq!(settings.model.provider, "openai-subscription");
    assert_eq!(settings.model.name, None);
    assert_eq!(settings.model.effort, None);
    assert_eq!(settings.permissions.mode, Mode::Cautious);
    assert!(settings.shell.login);
    assert_eq!(settings.shell.idle_minutes, 60);
    assert_eq!(settings.shell.sudo_cache, SudoCache::Keep);
    assert_eq!(settings.shell.interactive_timeout_minutes, 60);
    assert_eq!(settings.conversation.max_queued, 16);
    assert_eq!(settings.conversation.update_interval_ms, 200, "drafts keep the log at 200 ms");
    assert_eq!(settings.conversation.draft_interval_ms, 16);
    assert_eq!(settings.source("log"), Source::Default);
    assert_eq!(settings.path, PathBuf::from(PATH));
    assert_eq!(settings, Settings { path: PathBuf::from(PATH), ..Settings::default() });
}

#[test]
fn an_empty_file_is_the_defaults_too() {
    assert_eq!(parse("").unwrap(), Settings::parse(path(), None).unwrap());
}

#[test]
fn the_file_sets_what_it_names() {
    let text = r#"
        log = "warn"
        screen = "vt100"

        [model]
        provider = "openai-api"
        name = "gpt-6-sol"
        effort = "high"
        max_output_tokens = 4096

        [openai]
        originator = "efr-dev"
        models = ["gpt-6-sol", "gpt-5.5"]
        organization = "org-AbC"
        project = "proj_AbC"
        websocket = "off"

        [anthropic]
        base_url = "http://127.0.0.1:4000/v1"
        models = ["claude-opus-5-5", { id = "claude-haiku-5-5", context_window = 100000 }]
        cache_ttl = "5m"
        workspace_id = "wrkspc_01AbC"

        [permissions]
        mode = "auto"
        secret_paths = ["~/.config/rclone/rclone.conf", "/srv/vault"]

        [shell]
        program = "/usr/bin/zsh"
        login = false
        idle_minutes = 0
        sudo_cache = "per_call"
        interactive_timeout_minutes = 15

        [conversation]
        max_queued = 4
        approval_timeout_secs = 600
        update_interval_ms = 50
        draft_interval_ms = 8
        tty_idle_hours = 0

        [render]
        theme = "ansi"
    "#;

    let settings = parse(text).unwrap();

    assert_eq!(settings.log, "warn");
    assert_eq!(settings.screen, ScreenChoice::Vt100);
    assert_eq!(settings.model.provider, "openai-api");
    assert_eq!(settings.model.name.as_deref(), Some("gpt-6-sol"));
    assert_eq!(settings.model.effort.as_deref(), Some("high"));
    assert_eq!(settings.model.max_output_tokens, Some(4096));
    assert_eq!(settings.openai.originator, "efr-dev");
    assert_eq!(settings.openai.websocket, WebSocketChoice::Off);
    assert_eq!(settings.openai.organization.as_deref(), Some("org-AbC"));
    assert_eq!(settings.openai.project.as_deref(), Some("proj_AbC"));
    assert_eq!(
        settings.openai.models.as_deref(),
        Some(&["gpt-6-sol".into(), "gpt-5.5".into()][..])
    );
    assert_eq!(settings.anthropic.base_url.as_deref(), Some("http://127.0.0.1:4000/v1"));
    assert_eq!(
        settings.anthropic.models.as_deref(),
        Some(
            &[
                "claude-opus-5-5".into(),
                ModelLimits {
                    context_window: Some(100_000),
                    ..ModelLimits::new("claude-haiku-5-5")
                }
                .into(),
            ][..]
        )
    );
    assert_eq!(settings.anthropic.cache_ttl, CacheTtlChoice::FiveMinutes);
    assert_eq!(settings.anthropic.workspace_id.as_deref(), Some("wrkspc_01AbC"));
    assert_eq!(settings.permissions.mode, Mode::Auto);
    assert_eq!(
        settings.permissions.secret_paths,
        [PathBuf::from("~/.config/rclone/rclone.conf"), PathBuf::from("/srv/vault")]
    );
    assert_eq!(settings.shell.program.as_deref(), Some(Path::new("/usr/bin/zsh")));
    assert!(!settings.shell.login);
    assert_eq!(settings.shell.idle_minutes, 0);
    assert_eq!(settings.shell.sudo_cache, SudoCache::PerCall);
    assert_eq!(settings.shell.interactive_timeout_minutes, 15);
    assert_eq!(settings.conversation.max_queued, 4);
    assert_eq!(settings.conversation.approval_timeout_secs, Some(600));
    assert_eq!(settings.conversation.update_interval_ms, 50);
    assert_eq!(settings.conversation.draft_interval_ms, 8);
    assert_eq!(settings.conversation.tty_idle_hours, 0);
    assert_eq!(settings.render.theme.as_deref(), Some("ansi"));
    assert_eq!(settings.source("model.name"), Source::File);
    assert_eq!(settings.source("permissions.mode"), Source::File);
    assert_eq!(settings.source("model.system_prompt"), Source::Default);
}

#[test]
fn an_unknown_key_is_an_error_with_its_place_and_key() {
    let error = parse("[shell]\nlogin = true\nidle_minuets = 5\n").unwrap_err();

    match &error {
        ConfigError::Parse { path: at, location, key, source } => {
            assert_eq!(at, &PathBuf::from(PATH));
            assert_eq!(*location, Some(Location { line: 3, column: 1 }));
            assert_eq!(key.as_deref(), Some("shell.idle_minuets"));
            assert!(source.message().contains("idle_minuets"), "{source}");
        }
        other => panic!("{other:?}"),
    }
    let reported = error.file_error();
    assert_eq!(reported.line, Some(3));
    assert_eq!(reported.column, Some(1));
    assert_eq!(reported.key.as_deref(), Some("shell.idle_minuets"));
    assert!(reported.message.starts_with(&format!("the config file {PATH} is not valid: ")));
    assert!(!reported.message.contains('\n'), "{}", reported.message);
}

#[test]
fn an_unknown_table_and_the_removed_reasoning_effort_are_errors() {
    for (text, key) in [
        ("[mcp]\nservers = []\n", "mcp"),
        ("[openai]\nreasoning_effort = \"high\"\n", "openai.reasoning_effort"),
        ("[render]\ntheme = \"nord\"\ncolour = \"16\"\n", "render.colour"),
    ] {
        let error = parse(text).unwrap_err();
        assert!(matches!(error, ConfigError::Parse { .. }), "{text}: {error:?}");
        assert_eq!(error.key().as_deref(), Some(key), "{text}");
    }
}

#[test]
fn a_value_of_the_wrong_type_or_name_is_an_error_with_its_key() {
    for (text, key) in [
        ("screen = \"kitty\"\n", "screen"),
        ("[permissions]\nmode = \"yolo\"\n", "permissions.mode"),
        ("[shell]\nsudo_cache = \"never\"\n", "shell.sudo_cache"),
        ("[shell]\nidle_minutes = \"soon\"\n", "shell.idle_minutes"),
        ("[conversation]\nmax_queued = -1\n", "conversation.max_queued"),
        ("[model]\nmax_output_tokens = 5000000000\n", "model.max_output_tokens"),
    ] {
        let error = parse(text).unwrap_err();
        assert!(matches!(error, ConfigError::Parse { .. }), "{text}: {error:?}");
        assert_eq!(error.key().as_deref(), Some(key), "{text}");
        assert!(error.location().is_some(), "{text}");
    }
}

#[test]
fn text_that_is_not_toml_is_an_error_with_its_place() {
    let error = parse("log = \"info\"\n[shell\n").unwrap_err();

    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
    assert_eq!(error.location().map(|at| at.line), Some(2));
}

#[test]
fn values_outside_their_set_or_range_are_refused_with_the_key_and_place() {
    let cases = [
        ("log = \" \"\n", "log"),
        ("[model]\nprovider = \"anthropic\"\n", "model.provider"),
        ("[model]\nprovider = \"anthropic-api.Work\"\n", "model.provider"),
        ("[model]\nprovider = \"anthropic.work\"\n", "model.provider"),
        ("[model]\nname = \"\"\n", "model.name"),
        ("[model]\neffort = \"Very High\"\n", "model.effort"),
        ("[model]\nmax_output_tokens = 0\n", "model.max_output_tokens"),
        ("[openai]\noriginator = \"\"\n", "openai.originator"),
        ("[openai]\nmodels = [\"gpt-5.5\", \" \"]\n", "openai.models"),
        ("[openai]\nsubscription_base_url = \"chatgpt.com\"\n", "openai.subscription_base_url"),
        ("[openai]\napi_base_url = \"ftp://x\"\n", "openai.api_base_url"),
        ("[openai]\norganization = \"my org\"\n", "openai.organization"),
        ("[openai]\nproject = \"\"\n", "openai.project"),
        ("[anthropic]\nbase_url = \"api.anthropic.com\"\n", "anthropic.base_url"),
        ("[anthropic]\nmodels = [{ id = \"m\", context_window = 999 }]\n", "anthropic.models"),
        ("[anthropic]\nworkspace_id = \"my workspace\"\n", "anthropic.workspace_id"),
        ("[anthropic]\nworkspace_id = \"\"\n", "anthropic.workspace_id"),
        ("[permissions]\nsecret_paths = [\"vault\"]\n", "permissions.secret_paths"),
        ("[shell]\nprogram = \"zsh\"\n", "shell.program"),
        ("[shell]\nidle_minutes = 600000\n", "shell.idle_minutes"),
        ("[conversation]\nmax_queued = 0\n", "conversation.max_queued"),
        ("[conversation]\napproval_timeout_secs = 0\n", "conversation.approval_timeout_secs"),
        ("[conversation]\nupdate_interval_ms = 60001\n", "conversation.update_interval_ms"),
        ("[conversation]\ndraft_interval_ms = 1001\n", "conversation.draft_interval_ms"),
        ("[conversation]\ntty_idle_hours = 9000\n", "conversation.tty_idle_hours"),
        ("[compaction]\nauto_at = 0\n", "compaction.auto_at"),
        ("[compaction]\nauto_at = 100\n", "compaction.auto_at"),
        ("[openai]\nmodels = [{ id = \"m\", context_window = 999 }]\n", "openai.models"),
        ("[openai]\nmodels = [{ id = \"m\", max_output_tokens = 0 }]\n", "openai.models"),
        (
            "[openai]\nmodels = [{ id = \"m\", context_window = 8000, max_output_tokens = 8000 }]\n",
            "openai.models",
        ),
        ("[openai]\nmodels = [{ id = \" \" }]\n", "openai.models"),
        ("[render]\ntheme = \"\"\n", "render.theme"),
        ("[render]\npalette = \"themes/efr.toml\"\n", "render.palette"),
        ("[render.colors]\naccent = \"gold\"\n", "render.colors.accent"),
        ("[render.colors]\nmuted = 16\n", "render.colors.muted"),
        ("[render.colors]\nlink = \"#12345\"\n", "render.colors.link"),
        ("[render.colors]\ndiff.add = \"bright-teal\"\n", "render.colors.diff.add"),
        ("[render.colors.diff]\nhunk = -2\n", "render.colors.diff.hunk"),
        ("[render]\ncolors = { quote = \"none\" }\n", "render.colors.quote"),
    ];
    for (text, key) in cases {
        let error = parse(text).unwrap_err();
        assert!(
            matches!(&error, ConfigError::Invalid { key: found, .. } if *found == key),
            "{text}: {error:?}"
        );
        assert_eq!(error.key().as_deref(), Some(key));
        let line = text.lines().count();
        assert_eq!(error.location().map(|at| at.line), Some(u32::try_from(line).unwrap()));
    }
}

#[test]
fn colours_of_every_form_are_read_and_their_keys_come_from_the_file() {
    let text = "[render]\npalette = \"~/theme.toml\"\n\n[render.colors]\ntext = \"#e8e2d4\"\n\
                muted = 8\naccent = \"yellow\"\ndiff.add = \"bright-green\"\n\
                diff.hunk = \"6\"\n";
    let settings = parse(text).unwrap();
    let colors = settings.render.colors.colors();
    assert_eq!(colors.len(), 5);
    assert_eq!(settings.render.palette.as_deref(), Some(Path::new("~/theme.toml")));
    for key in [
        "render.palette",
        "render.colors.text",
        "render.colors.muted",
        "render.colors.accent",
        "render.colors.diff.add",
        "render.colors.diff.hunk",
    ] {
        assert_eq!(settings.source(key), Source::File, "{key}");
    }
    assert_eq!(settings.source("render.colors.code"), Source::Default);
    assert_eq!(settings.source("render.colors"), Source::Default);
}

#[test]
fn motion_the_turn_summary_and_the_progress_bar_are_on_or_auto_until_the_file_says_otherwise() {
    let settings = parse("").unwrap();
    assert!(settings.render.motion);
    assert!(settings.render.turn_summary);
    assert_eq!(settings.render.progress, AutoOnOff::Auto);
    let text = "[render]\nmotion = false\nturn_summary = false\nprogress = \"off\"\n";
    let settings = parse(text).unwrap();
    assert!(!settings.render.motion);
    assert!(!settings.render.turn_summary);
    assert_eq!(settings.render.progress, AutoOnOff::Off);
    assert_eq!(settings.source("render.progress"), Source::File);
    let error = parse("[render]\nprogress = \"sometimes\"\n").unwrap_err();
    assert_eq!(error.key().as_deref(), Some("render.progress"));
    // NOTE: the shared choice keeps the wire names of the old `Progress`.
    for (name, choice) in
        [("auto", AutoOnOff::Auto), ("on", AutoOnOff::On), ("off", AutoOnOff::Off)]
    {
        let text = format!("[render]\nprogress = \"{name}\"\n");
        assert_eq!(parse(&text).unwrap().render.progress, choice);
        assert_eq!(choice.as_str(), name);
    }
}

#[test]
fn the_resume_picker_is_auto_until_the_file_says_list() {
    let settings = parse("").unwrap();
    assert_eq!(settings.resume.picker, ResumePicker::Auto);
    assert_eq!(settings.source("resume.picker"), Source::Default);
    let settings = parse("[resume]\npicker = \"list\"\n").unwrap();
    assert_eq!(settings.resume.picker, ResumePicker::List);
    assert_eq!(settings.source("resume.picker"), Source::File);
    let error = parse("[resume]\npicker = \"fzf\"\n").unwrap_err();
    assert_eq!(error.key().as_deref(), Some("resume.picker"));
    let shown = error.file_error();
    assert_eq!(shown.key.as_deref(), Some("resume.picker"));
    assert_eq!((shown.line, shown.column), (Some(2), Some(10)));
    assert!(shown.message.contains("auto") && shown.message.contains("list"), "{shown:?}");
    let error = parse("[resume]\npick = \"list\"\n").unwrap_err();
    assert_eq!(error.key().as_deref(), Some("resume.pick"));
    assert_eq!(
        crate::kind("resume.picker"),
        Some(crate::Kind::Choice(ResumePicker::ALL.map(|c| c.as_str().to_owned()).to_vec()))
    );
    assert_eq!(crate::Applies::of("resume.picker"), crate::Applies::Client);
}

#[test]
fn the_calls_of_a_turn_fold_until_the_file_says_full() {
    let settings = parse("").unwrap();
    assert_eq!(settings.render.calls, CallsView::Folded);
    assert_eq!(settings.source("render.calls"), Source::Default);
    for (name, choice) in [("folded", CallsView::Folded), ("full", CallsView::Full)] {
        let settings = parse(&format!("[render]\ncalls = \"{name}\"\n")).unwrap();
        assert_eq!(settings.render.calls, choice);
        assert_eq!(settings.source("render.calls"), Source::File);
        assert_eq!(choice.as_str(), name);
    }
    for bad in ["\"all\"", "\"Full\"", "true", "1"] {
        let error = parse(&format!("[render]\ncalls = {bad}\n")).unwrap_err();
        assert_eq!(error.key().as_deref(), Some("render.calls"), "{bad}");
    }
    assert_eq!(
        crate::kind("render.calls"),
        Some(crate::Kind::Choice(CallsView::ALL.map(|c| c.as_str().to_owned()).to_vec()))
    );
    assert_eq!(crate::Applies::of("render.calls"), crate::Applies::Client);
}

#[test]
fn the_input_row_of_a_turn_is_on_until_the_file_turns_it_off() {
    let settings = parse("").unwrap();
    assert!(settings.render.turn_input);
    assert_eq!(settings.source("render.turn_input"), Source::Default);
    let settings = parse("[render]\nturn_input = false\n").unwrap();
    assert!(!settings.render.turn_input);
    assert_eq!(settings.source("render.turn_input"), Source::File);
    let error = parse("[render]\nturn_input = \"yes\"\n").unwrap_err();
    assert_eq!(error.key().as_deref(), Some("render.turn_input"));
}

#[test]
fn auto_picks_from_a_dark_and_a_light_theme_that_have_defaults() {
    let settings = parse("").unwrap();
    assert_eq!(settings.render.theme, None);
    assert_eq!(settings.render.theme_dark, "catppuccin-mocha");
    assert_eq!(settings.render.theme_light, "catppuccin-latte");
    let text = "[render]\ntheme = \"auto\"\ntheme_dark = \"nord\"\ntheme_light = \"github\"\n";
    let settings = parse(text).unwrap();
    assert_eq!(settings.render.theme.as_deref(), Some(crate::AUTO_THEME));
    assert_eq!(settings.render.theme_dark, "nord");
    assert_eq!(settings.render.theme_light, "github");
    assert_eq!(settings.source("render.theme_light"), Source::File);
    let error = parse("[render]\ntheme_light = \"\"\n").unwrap_err();
    assert_eq!(error.key().as_deref(), Some("render.theme_light"));
}

#[test]
fn a_colour_can_be_set_by_an_override_and_is_checked_like_the_file() {
    let mut settings = parse("").unwrap();
    let from = Source::Flag("--test");
    settings.apply_override("render.colors.diff.add", "#00ff00", from.clone()).unwrap();
    assert_eq!(settings.source("render.colors.diff.add"), from);
    assert_eq!(settings.render.colors.colors(), [("diff.add", crate::RoleColor::Rgb(0, 255, 0))]);
    let error = settings.apply_override("render.colors.accent", "gold", from).unwrap_err();
    assert!(matches!(error, ConfigError::InvalidOverride { .. }), "{error:?}");
}

#[test]
fn the_message_of_a_value_out_of_range_says_what_is_allowed() {
    let error = parse("[conversation]\nmax_queued = 0\n").unwrap_err();

    assert_eq!(
        error.to_string(),
        format!("the config value conversation.max_queued = 0 in {PATH} is not between 1 and 1024")
    );
}

#[test]
fn the_edges_of_each_range_are_allowed() {
    let text = "[model]\nmax_output_tokens = 1\n[shell]\nidle_minutes = 0\n\
                [conversation]\nmax_queued = 1024\napproval_timeout_secs = 1\n\
                update_interval_ms = 0\ndraft_interval_ms = 1000\ntty_idle_hours = 8760\n";

    let settings = parse(text).unwrap();

    assert_eq!(settings.conversation.max_queued, 1024);
}

#[test]
fn permission_rules_come_from_the_file_in_order() {
    let text = r#"
        [[permissions.rules]]
        action = "execute"
        resource = { command = { program = "cargo", args = ["test"] } }
        effect = "allow"

        [[permissions.rules]]
        action = "execute"
        resource = { command = { program = "systemctl", args = ["restart", "nginx"] } }
        effect = "allow"

        [[permissions.rules]]
        action = "read"
        resource = { under = "~/.ssh/config" }
        effect = "allow"
    "#;

    let settings = parse(text).unwrap();

    let expected = Policy::new(vec![
        Rule::new(
            Action::Execute,
            Resource::Command(CommandPattern::new("cargo").with_args(["test"])),
            Effect::Allow,
        ),
        Rule::new(
            Action::Execute,
            Resource::Command(CommandPattern::new("systemctl").with_args(["restart", "nginx"])),
            Effect::Allow,
        ),
        Rule::new(Action::Read, Resource::Under("~/.ssh/config".into()), Effect::Allow),
    ])
    .unwrap();
    assert_eq!(settings.permissions.rules, expected);
    assert_eq!(settings.source("permissions.rules"), Source::File);
    let policy = settings.permissions.policy(Mode::Cautious);
    let defaults = Policy::defaults();
    assert_eq!(&policy.rules()[..defaults.rules().len()], defaults.rules());
    assert_eq!(&policy.rules()[defaults.rules().len()..], expected.rules());
}

#[test]
fn rules_may_also_be_one_inline_array() {
    let text =
        "[permissions]\nrules = [{ action = \"read\", resource = \"any\", effect = \"deny\" }]\n";

    let settings = parse(text).unwrap();

    assert_eq!(settings.permissions.rules.rules().len(), 1);
}

#[test]
fn without_permission_rules_the_policy_is_the_built_in_one() {
    let settings = Settings::parse(path(), None).unwrap();

    assert_eq!(settings.permissions.rules, Policy::empty());
    assert_eq!(settings.permissions.policy(Mode::Cautious), Policy::defaults());
    assert_eq!(settings.permissions.policy(Mode::Auto), Policy::base(Mode::Auto));
    assert_eq!(settings.permissions.policy(Mode::Manual), Policy::base(Mode::Manual));
}

#[test]
fn an_invalid_permission_rule_is_named_by_its_place() {
    let text = "\
[[permissions.rules]]
action = \"execute\"
resource = { command = { program = \"cargo\", args = [\"test\"] } }
effect = \"allow\"

[[permissions.rules]]
action = \"execute\"
resource = { class = \"system\" }
effect = \"allow\"
";

    let error = parse(text).unwrap_err();

    assert_eq!(error.to_string(), format!("permissions.rules[1] in {PATH} is invalid"));
    assert_eq!(error.key().as_deref(), Some("permissions.rules[1]"));
    assert_eq!(error.location().map(|at| at.line), Some(6));
    match error {
        ConfigError::InvalidRule { path: at, index, source, .. } => {
            assert_eq!(at, PathBuf::from(PATH));
            assert_eq!(index, 1);
            assert_eq!(
                source,
                PermissionsError::RuleNeverMatches { index: 1, action: Action::Execute }
            );
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_permission_rule_of_the_wrong_shape_is_named_by_its_place() {
    let text = r#"
        [[permissions.rules]]
        action = "read"
        resource = "any"
        effect = "allow"

        [[permissions.rules]]
        action = "read"
        resource = "any"
        effect = "allow"

        [[permissions.rules]]
        action = "execute"
        resource = { command = { program = "ls" } }
        effect = "allow"
        why = "typo"
    "#;

    let error = parse(text).unwrap_err();

    assert_eq!(error.to_string(), format!("permissions.rules[2] in {PATH} is not a rule"));
    match error {
        ConfigError::ParseRule { index, source, .. } => {
            assert_eq!(index, 2);
            assert!(source.to_string().contains("why"), "{source}");
        }
        other => panic!("{other:?}"),
    }
    let relative = "[[permissions.rules]]\naction = \"write\"\nresource = { under = \"p\" }\neffect = \"allow\"\n";
    let error = parse(relative).unwrap_err();
    assert!(matches!(error, ConfigError::InvalidRule { index: 0, .. }), "{error:?}");
}

#[test]
fn a_missing_file_loads_as_the_defaults() {
    let dir = tempfile::tempdir().unwrap();

    let settings = Settings::load(dir.path()).unwrap();

    assert_eq!(settings, Settings { path: dir.path().join("config.toml"), ..Settings::default() });
}

#[test]
fn load_reads_config_toml_in_the_config_root() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("config.toml"), "[shell]\nidle_minutes = 5\n").unwrap();

    let settings = Settings::load(dir.path()).unwrap();

    assert_eq!(settings.shell.idle_minutes, 5);
    assert_eq!(settings.path, dir.path().join("config.toml"));
}

#[test]
fn a_file_that_cannot_be_read_is_an_error() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("config.toml")).unwrap();

    let error = Settings::load(dir.path()).unwrap_err();

    assert!(matches!(error, ConfigError::Read { .. }), "{error:?}");
}

#[test]
fn an_override_replaces_the_value_and_names_its_source() {
    let mut settings = parse("log = \"warn\"\nscreen = \"ghostty\"\n").unwrap();

    settings.apply_override("log", "debug", Source::Env(Var::Log)).unwrap();
    settings.apply_override("screen", "vt100", Source::Flag("--screen")).unwrap();

    assert_eq!(settings.log, "debug");
    assert_eq!(settings.screen, ScreenChoice::Vt100);
    assert_eq!(settings.source("log"), Source::Env(Var::Log));
    assert_eq!(settings.source("screen"), Source::Flag("--screen"));
}

#[test]
fn an_override_keeps_the_rules_and_the_other_values() {
    let text = "[shell]\nidle_minutes = 5\n[[permissions.rules]]\naction = \"read\"\n\
                resource = \"any\"\neffect = \"deny\"\n";
    let mut settings = parse(text).unwrap();
    let before = settings.clone();

    settings.apply_override("conversation.max_queued", "3", Source::Flag("--max-queued")).unwrap();

    assert_eq!(settings.conversation.max_queued, 3);
    assert_eq!(settings.permissions.rules, before.permissions.rules);
    assert_eq!(settings.shell.idle_minutes, 5);
    assert_eq!(settings.source("shell.idle_minutes"), Source::File);
    assert_eq!(settings.path, before.path);
}

#[test]
fn an_override_of_each_kind_is_read_as_the_file_would_read_it() {
    let mut settings = Settings::default();
    let from = Source::Flag("--x");

    settings.apply_override("shell.login", "false", from.clone()).unwrap();
    settings.apply_override("openai.models", "gpt-5.5, gpt-5.4", from.clone()).unwrap();
    settings.apply_override("permissions.mode", "manual", from.clone()).unwrap();
    settings.apply_override("model.max_output_tokens", "100", from).unwrap();

    assert!(!settings.shell.login);
    assert_eq!(settings.openai.models, Some(vec!["gpt-5.5".into(), "gpt-5.4".into()]));
    assert_eq!(settings.permissions.mode, Mode::Manual);
    assert_eq!(settings.model.max_output_tokens, Some(100));
}

#[test]
fn a_bad_override_is_refused_and_changes_nothing() {
    let mut settings = Settings::default();

    let error = settings.apply_override("screen", "kitty", Source::Env(Var::Screen)).unwrap_err();
    assert_eq!(
        error.to_string(),
        "screen = \"kitty\" from env EFR_SCREEN is not auto, vt100 or ghostty"
    );
    let error =
        settings.apply_override("conversation.max_queued", "0", Source::Flag("--q")).unwrap_err();
    assert!(error.to_string().ends_with("is not between 1 and 1024"), "{error}");
    let error = settings.apply_override("shell.login", "maybe", Source::Flag("--l")).unwrap_err();
    assert!(error.to_string().ends_with("is not true or false"), "{error}");
    let error = settings.apply_override("shell.colour", "red", Source::Flag("--c")).unwrap_err();
    assert!(matches!(error, ConfigError::UnknownKey { .. }), "{error:?}");

    assert_eq!(settings, Settings::default());
}

#[test]
fn a_field_changed_in_code_keeps_the_source_it_had() {
    let mut settings = Settings::default();
    settings.shell.idle_minutes = 0;

    assert_eq!(settings.source("shell.idle_minutes"), Source::Default);
    settings.set_source("shell.idle_minutes", Source::Flag("--idle"));
    assert_eq!(settings.source("shell.idle_minutes"), Source::Flag("--idle"));
}

#[test]
fn an_unknown_default_model_is_named() {
    let settings = parse("[model]\nname = \"gpt-9\"\n").unwrap();

    assert_eq!(settings.unknown_model(&["gpt-5.5", "gpt-5.4"]), Some("gpt-9"));
    assert_eq!(settings.unknown_model(&["gpt-9"]), None);
    assert_eq!(Settings::default().unknown_model(&[]), None);
}

#[test]
fn a_sandbox_key_takes_an_override_and_applies_live() {
    let mut settings = Settings::default();
    settings.apply_override("sandbox.cache_mode", "tmp", Source::Flag("--x")).unwrap();
    settings
        .apply_override("sandbox.write_roots", "~/notes, /srv/data", Source::Flag("--x"))
        .unwrap();
    assert_eq!(settings.sandbox.cache_mode, efr_protocol::CacheMode::Tmp);
    assert_eq!(
        settings.sandbox.write_roots,
        [PathBuf::from("~/notes"), PathBuf::from("/srv/data")]
    );
    assert!(settings.apply_override("sandbox.cache_mode", "fast", Source::Flag("--x")).is_err());
    assert!(settings.apply_override("sandbox.write_roots", "~", Source::Flag("--x")).is_err());
    for key in crate::keys().iter().filter(|key| key.starts_with("sandbox.")) {
        assert_eq!(crate::Applies::of(key), crate::Applies::Live, "{key}");
    }
    assert_eq!(
        crate::kind("sandbox.write_projects"),
        Some(crate::Kind::Choice(vec!["turn".to_owned(), "named".to_owned(), "all".to_owned()]))
    );
}

#[test]
fn a_model_entry_is_an_id_or_a_table_with_its_limits() {
    let text = r#"
        [openai]
        models = ["gpt-5.4", { id = "gpt-next", context_window = 400000, max_output_tokens = 128000 }]
    "#;

    let settings = parse(text).unwrap();

    let models = settings.openai.models.unwrap();
    assert_eq!(models[0], ModelEntry::from("gpt-5.4"));
    assert_eq!(models[0].context_window(), None);
    assert_eq!(models[1].id(), "gpt-next");
    assert_eq!(models[1].context_window(), Some(400_000));
    assert_eq!(models[1].max_output_tokens(), Some(128_000));
}

#[test]
fn compaction_is_on_at_76_percent_unless_the_file_says_otherwise() {
    assert_eq!(parse("").unwrap().compaction, CompactionSettings::default());
    assert!(CompactionSettings::default().auto);
    assert_eq!(CompactionSettings::default().auto_at, 76);

    let settings = parse("[compaction]\nauto = false\nauto_at = 60\n").unwrap();

    assert!(!settings.compaction.auto);
    assert_eq!(settings.compaction.auto_at, 60);
}

#[test]
fn network_netview_defaults_to_true() {
    assert!(Settings::default().network.netview);
    assert!(Settings::parse(path(), None).unwrap().network.netview);
    let off = parse("[network]\nnetview = false\n").unwrap();
    assert!(!off.network.netview);
    assert_eq!(off.source("network.netview"), Source::File);
}

#[test]
fn network_table_refuses_unknown_keys() {
    let error = parse("[network]\nnetview = true\nlisten = true\n").unwrap_err();
    match &error {
        ConfigError::Parse { key, location, .. } => {
            assert_eq!(key.as_deref(), Some("network.listen"));
            assert_eq!(*location, Some(Location { line: 3, column: 1 }));
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn network_netview_is_a_live_key() {
    assert!(crate::keys().iter().any(|key| key == "network.netview"));
    assert_eq!(crate::Applies::of("network.netview"), crate::Applies::Live);
    assert!(!crate::RESTART_KEYS.contains(&"network.netview"));
}

/// The key and the value of the error that `text` gives at load.
fn refused(text: &str) -> (&'static str, String) {
    match parse(text).unwrap_err() {
        ConfigError::Invalid { key, value, .. } => (key, value),
        other => panic!("{other:?}"),
    }
}

#[test]
fn network_proxy_keys_default_to_the_proxy_and_the_presets() {
    use efr_permissions::Preset;
    use efr_protocol::NetworkMode;

    let settings = Settings::parse(path(), None).unwrap();
    let network = &settings.network;

    assert_eq!(network.mode, NetworkMode::Proxy, "the proxy is on from the end of phase D2");
    let presets: Vec<String> = Preset::ALL.iter().map(|preset| preset.name().to_owned()).collect();
    assert_eq!(network.allow, presets);
    assert!(network.deny.is_empty());
    assert!(network.hosts.is_empty());
    assert_eq!(network.max_upload_bytes, 4_194_304);
    let list = network.host_list(&[]).unwrap();
    assert!(list.allows("index.crates.io", 443));
    assert!(!list.allows("index.crates.io", 80));
    assert!(!list.allows("example.com", 443));
}

#[test]
fn network_proxy_keys_read_from_the_file() {
    use efr_protocol::NetworkMode;

    let settings = parse(
        "[network]\nmode = \"proxy\"\nallow = [\"@crates\", \"*.example.com\"]\n\
         deny = [\"bad.example.com\"]\nmax_upload_bytes = 65536\n\n\
         [[network.hosts]]\nhost = \"mirror.example.org\"\nhttp = true\n\n\
         [[network.hosts]]\nhost = \"192.168.1.5\"\nport = 8080\nprivate = true\n",
    )
    .unwrap();
    let network = &settings.network;

    assert_eq!(network.mode, NetworkMode::Proxy);
    assert_eq!(network.hosts.len(), 2);
    assert_eq!(network.hosts[1].port, Some(8080));
    assert!(network.hosts[1].private);
    assert_eq!(settings.source("network.hosts"), Source::File);
    assert_eq!(settings.source("network.mode"), Source::File);
    let list = network.host_list(&[]).unwrap();
    assert!(list.allows("a.example.com", 443));
    assert!(!list.allows("bad.example.com", 443), "deny wins over a suffix");
    assert!(list.allows("mirror.example.org", 80), "an http entry allows port 80");
    assert!(list.allows("192.168.1.5", 8080));
    assert!(!list.allows("192.168.1.5", 443), "an entry with a port allows only that port");
}

#[test]
fn proxy_refuses_bare_star_at_load() {
    for entry in ["*", "*.com", "*."] {
        let text = format!("[network]\nallow = [\"{entry}\"]\n");
        assert_eq!(refused(&text), ("network.allow", format!("\"{entry}\"")), "{entry}");
    }
    let deny = refused("[network]\ndeny = [\"*\"]\n");
    assert_eq!(deny.0, "network.deny");
    let hosts = refused("[[network.hosts]]\nhost = \"*.com\"\n");
    assert_eq!(hosts, ("network.hosts", "\"*.com\"".to_owned()));

    let accepted = parse("[network]\nallow = [\"*.example.com\"]\n").unwrap();
    assert_eq!(accepted.network.allow, ["*.example.com"]);
}

#[test]
fn network_host_entries_are_checked_at_load() {
    let error = parse("[network]\nallow = [\"b\u{fc}cher.example\"]\n").unwrap_err();
    assert!(error.to_string().contains("xn--"), "{error}");
    assert_eq!(refused("[network]\nallow = [\"@crate\"]\n").0, "network.allow");
    let ip = parse("[network]\nallow = [\"192.168.1.5\"]\n").unwrap_err();
    assert!(ip.to_string().contains("[[network.hosts]]"), "{ip}");
    assert_eq!(refused("[network]\ndeny = [\"bad host\"]\n").0, "network.deny");
    assert_eq!(
        refused("[[network.hosts]]\nhost = \"mirror.example.org\"\nport = 0\n"),
        ("network.hosts", "\"mirror.example.org\"".to_owned())
    );
    let error = parse("[[network.hosts]]\nhost = \"a.example\"\nproxy = true\n").unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
    parse("[[network.hosts]]\nhost = \"[fd00::5]\"\nprivate = true\n").unwrap();
}

#[test]
fn network_hosts_is_rules_kind() {
    assert_eq!(crate::kind("network.hosts"), Some(crate::Kind::Rules));
    assert_eq!(crate::kind("network.allow"), Some(crate::Kind::List));
    assert_eq!(crate::kind("network.deny"), Some(crate::Kind::List));
    assert_eq!(
        crate::kind("network.mode"),
        Some(crate::Kind::Choice(vec!["none".to_owned(), "proxy".to_owned()]))
    );
    assert_eq!(crate::kind("network.max_upload_bytes"), Some(crate::Kind::Integer));

    // Only an editor writes the tables: a variable or a flag cannot set them.
    let mut settings = Settings::default();
    let from = Source::Env(Var::Log);
    let error =
        settings.apply_override("network.hosts", "[{ host = \"a.example\" }]", from).unwrap_err();
    assert!(matches!(error, ConfigError::InvalidOverride { .. }), "{error:?}");
    assert!(settings.network.hosts.is_empty());
}

#[test]
fn max_upload_bytes_range() {
    for (bytes, valid) in [
        (65_535_u64, false),
        (65_536, true),
        (4_194_304, true),
        (1_073_741_824, true),
        (1_073_741_825, false),
    ] {
        let text = format!("[network]\nmax_upload_bytes = {bytes}\n");
        match parse(&text) {
            Ok(settings) => {
                assert!(valid, "{bytes} must be refused");
                assert_eq!(settings.network.max_upload_bytes, bytes);
            }
            Err(ConfigError::Invalid { key, .. }) => {
                assert!(!valid, "{bytes} must be read");
                assert_eq!(key, "network.max_upload_bytes");
            }
            Err(other) => panic!("{other:?}"),
        }
    }
}

#[test]
fn allow_full_defaults_to_false_and_is_live() {
    let settings = Settings::parse(path(), None).unwrap();
    assert!(!settings.permissions.allow_full);
    assert!(crate::keys().iter().any(|known| known == "permissions.allow_full"));
    assert_eq!(crate::Applies::of("permissions.allow_full"), crate::Applies::Live);
    assert!(!crate::RESTART_KEYS.contains(&"permissions.allow_full"));
    assert_eq!(crate::kind("permissions.allow_full"), Some(crate::Kind::Boolean));

    let on = parse("[permissions]\nallow_full = true\n").unwrap();
    assert!(on.permissions.allow_full);
    assert_eq!(on.permissions.mode, Mode::Cautious, "the gate alone changes no mode");
    assert_eq!(on.source("permissions.allow_full"), Source::File);
}

/// Full as the default of the file needs the gate key next to it; without it the file
/// does not load, and the error says how to allow it.
#[test]
fn config_mode_full_needs_the_gate_key() {
    for text in
        ["[permissions]\nmode = \"full\"\n", "[permissions]\nmode = \"full\"\nallow_full = false\n"]
    {
        let error = parse(text).unwrap_err();
        let ConfigError::Invalid { key, value, .. } = &error else {
            panic!("{text}: {error:?}");
        };
        assert_eq!((*key, value.as_str()), ("permissions.mode", "\"full\""), "{text}");
        assert_eq!(error.location().map(|at| at.line), Some(2), "{text}");
        assert_eq!(
            error.to_string(),
            format!(
                "the config value permissions.mode = \"full\" in {PATH} is not valid without \
                 permissions.allow_full = true; set permissions.allow_full = true in \
                 [permissions] to allow full mode, or set permissions.mode to manual, \
                 cautious or auto"
            ),
            "{text}"
        );
    }

    let full = parse("[permissions]\nmode = \"full\"\nallow_full = true\n").unwrap();
    assert_eq!(full.permissions.mode, Mode::Full);
    assert!(full.permissions.allow_full);

    // An override is checked like the file: full needs the gate there too.
    let mut settings = Settings::default();
    let error =
        settings.apply_override("permissions.mode", "full", Source::Flag("--x")).unwrap_err();
    assert!(error.to_string().contains("set permissions.allow_full = true"), "{error}");
    assert_eq!(settings.permissions.mode, Mode::Cautious, "a refused override changes nothing");
    settings.apply_override("permissions.allow_full", "true", Source::Flag("--x")).unwrap();
    settings.apply_override("permissions.mode", "full", Source::Flag("--x")).unwrap();
    assert_eq!(settings.permissions.mode, Mode::Full);
    // The gate cannot go while full is the default.
    let error = settings
        .apply_override("permissions.allow_full", "false", Source::Flag("--x"))
        .unwrap_err();
    assert!(error.to_string().contains("set permissions.allow_full = true"), "{error}");
    assert!(settings.permissions.allow_full);
}

#[test]
fn network_mode_is_a_live_key() {
    for key in ["network.mode", "network.allow", "network.deny", "network.hosts"] {
        assert!(crate::keys().iter().any(|known| known == key), "{key}");
        assert_eq!(crate::Applies::of(key), crate::Applies::Live, "{key}");
    }
    assert_eq!(crate::Applies::of("network.max_upload_bytes"), crate::Applies::Live);
    assert!(!crate::RESTART_KEYS.iter().any(|key| key.starts_with("network.")));
}

#[test]
fn dbus_table_defaults_to_the_proxy_and_no_entries() {
    let settings = Settings::parse(path(), None).unwrap();
    assert!(settings.dbus.proxy);
    assert!(settings.dbus.allow.is_empty());
    assert!(settings.sandbox.allow.is_empty());
    for key in ["dbus.proxy", "dbus.allow", "sandbox.allow"] {
        assert!(crate::keys().iter().any(|known| known == key), "{key}");
        assert_eq!(crate::Applies::of(key), crate::Applies::Live, "{key}");
        assert!(!crate::RESTART_KEYS.contains(&key), "{key}");
    }
    assert_eq!(crate::kind("dbus.proxy"), Some(crate::Kind::Boolean));
    assert_eq!(crate::kind("dbus.allow"), Some(crate::Kind::Rules));
    assert_eq!(crate::kind("sandbox.allow"), Some(crate::Kind::Rules));
}

#[test]
fn dbus_table_reads_the_proxy_and_the_entries() {
    use efr_permissions::BusRule;
    use efr_protocol::BusKind;

    let text = "\
[dbus]
proxy = true

[[dbus.allow]]
bus = \"system\"
name = \"org.freedesktop.timedate1\"
call = [\"org.freedesktop.DBus.Properties.GetAll\"]

[[dbus.allow]]
bus = \"session\"
name = \"org.freedesktop.Notifications\"
call = [\"org.freedesktop.Notifications.GetServerInformation\", \"org.freedesktop.Notifications.GetCapabilities@/org/freedesktop/Notifications\"]
";
    let settings = parse(text).unwrap();
    assert!(settings.dbus.proxy);
    assert_eq!(
        settings.dbus.allow,
        [
            BusRule {
                bus: BusKind::System,
                name: "org.freedesktop.timedate1".to_owned(),
                call: vec!["org.freedesktop.DBus.Properties.GetAll".to_owned()],
            },
            BusRule {
                bus: BusKind::Session,
                name: "org.freedesktop.Notifications".to_owned(),
                call: vec![
                    "org.freedesktop.Notifications.GetServerInformation".to_owned(),
                    "org.freedesktop.Notifications.GetCapabilities@/org/freedesktop/Notifications"
                        .to_owned(),
                ],
            },
        ]
    );
    assert_eq!(settings.source("dbus.proxy"), Source::File);
    assert_eq!(settings.source("dbus.allow"), Source::File);
}

#[test]
fn a_refused_dbus_entry_is_named_by_its_place_and_reason() {
    let text = "\
[[dbus.allow]]
bus = \"system\"
name = \"org.freedesktop.timedate1\"
call = [\"org.freedesktop.DBus.Properties.GetAll\"]

[[dbus.allow]]
bus = \"system\"
name = \"org.freedesktop.systemd1\"
call = [\"org.freedesktop.systemd1.Manager.StartUnit\"]
";
    let error = parse(text).unwrap_err();
    assert_eq!(error.to_string(), format!("dbus.allow[1] in {PATH} is invalid"));
    assert_eq!(error.key().as_deref(), Some("dbus.allow[1]"));
    assert_eq!(error.location().map(|at| at.line), Some(6));
    let message = error.file_error().message;
    assert!(
        message.contains("org.freedesktop.systemd1.Manager.StartUnit is not a read method"),
        "{message}"
    );

    for (entry, word) in [
        ("bus = \"session\"\nname = \"org.example.Foo\"\ncall = [\"*\"]", "`*`"),
        (
            "bus = \"session\"\nname = \"org.freedesktop.secrets\"\ncall = [\"org.freedesktop.Secret.Service.GetSecrets\"]",
            "protected",
        ),
        ("bus = \"session\"\nname = \"org.example.Foo\"\ncall = []", "empty"),
        (
            "bus = \"system\"\nname = \"org.example.Power\"\ncall = [\"org.example.Power.kexec\"]",
            "change the machine",
        ),
    ] {
        let error = parse(&format!("[[dbus.allow]]\n{entry}\n")).unwrap_err();
        assert!(
            matches!(error, ConfigError::InvalidEntry { key: "dbus.allow", index: 0, .. }),
            "{error:?}"
        );
        let message = error.file_error().message;
        assert!(message.contains(word), "{word}: {message}");
    }
    // An unknown key or bus is a parse error at its place.
    let error = parse(
        "[[dbus.allow]]\nbus = \"system\"\nname = \"a.b\"\ncall = [\"a.b.Get\"]\ntalk = true\n",
    )
    .unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
    let error = parse("[[dbus.allow]]\nbus = \"user\"\nname = \"a.b\"\ncall = [\"a.b.Get\"]\n")
        .unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}

#[test]
fn sandbox_allow_reads_each_kind() {
    use efr_permissions::AllowRule;

    let text = "\
[sandbox]
cache_days = 7

[[sandbox.allow]]
kind = \"host\"
host = \"download.example.org\"

[[sandbox.allow]]
kind = \"write\"
under = \"~/notes\"
project = \"~/p/app\"

[[sandbox.allow]]
kind = \"socket\"
path = \"/run/user/1000/mpd/socket\"
";
    let settings = parse(text).unwrap();
    assert_eq!(
        settings.sandbox.allow,
        [
            AllowRule::Host { host: "download.example.org".to_owned(), port: 443 },
            AllowRule::Write { under: "~/notes".to_owned(), project: Some("~/p/app".to_owned()) },
            AllowRule::Socket { path: "/run/user/1000/mpd/socket".to_owned() },
        ]
    );
    assert_eq!(settings.source("sandbox.allow"), Source::File);
    assert_eq!(settings.sandbox.cache_days, 7);
}

#[test]
fn a_refused_sandbox_allow_rule_is_named_by_its_place_and_reason() {
    let text = "\
[[sandbox.allow]]
kind = \"write\"
under = \"~/notes\"

[[sandbox.allow]]
kind = \"host\"
host = \"*.example.org\"
";
    let error = parse(text).unwrap_err();
    assert_eq!(error.to_string(), format!("sandbox.allow[1] in {PATH} is invalid"));
    assert_eq!(error.key().as_deref(), Some("sandbox.allow[1]"));
    assert_eq!(error.location().map(|at| at.line), Some(5));
    let message = error.file_error().message;
    assert!(message.contains("is a pattern"), "{message}");

    let inline = "[sandbox]\nallow = [{ kind = \"socket\", path = \"run/x.sock\" }]\n";
    let error = parse(inline).unwrap_err();
    assert!(
        matches!(error, ConfigError::InvalidEntry { key: "sandbox.allow", index: 0, .. }),
        "{error:?}"
    );
    assert_eq!(error.location().map(|at| at.line), Some(2));

    for text in [
        "[[sandbox.allow]]\nkind = \"dbus\"\nbus = \"system\"\n",
        "[[sandbox.allow]]\nkind = \"write\"\nunder = \"~/notes\"\nhost = \"a.example.org\"\n",
        "[[sandbox.allow]]\nunder = \"~/notes\"\n",
    ] {
        let error = parse(text).unwrap_err();
        assert!(matches!(error, ConfigError::Parse { .. }), "{text}: {error:?}");
    }
}

#[test]
fn type_error_in_the_third_rule_names_entry_2() {
    let text = "\
[sandbox]
cache_days = 7

[[sandbox.allow]]
kind = \"write\"
under = \"~/notes\"

[[sandbox.allow]]
kind = \"host\"
host = \"download.example.org\"

[[sandbox.allow]]
kind = \"host\"
host = \"mirror.example.org\"
port = \"https\"
";
    let error = parse(text).unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
    assert_eq!(error.key().as_deref(), Some("sandbox.allow[2]"));
    assert_eq!(error.location(), Some(Location { line: 12, column: 1 }));
    let reported = error.file_error();
    assert_eq!(reported.key.as_deref(), Some("sandbox.allow[2]"));
    assert_eq!(reported.line, Some(12));
    assert!(reported.message.contains("expected u16"), "{}", reported.message);

    // The same in an inline array, and an entry with an unknown kind.
    let inline = "\
[sandbox]
allow = [
  { kind = \"write\", under = \"~/notes\" },
  { kind = \"socket\", path = \"/run/x.sock\" },
  { kind = \"socket\", path = 7 },
]
";
    let error = parse(inline).unwrap_err();
    assert_eq!(error.key().as_deref(), Some("sandbox.allow[2]"));
    assert_eq!(error.location().map(|at| at.line), Some(5));
    let unknown = "\
[[sandbox.allow]]
kind = \"write\"
under = \"~/notes\"

[[sandbox.allow]]
kind = \"dbus\"
bus = \"system\"
";
    let error = parse(unknown).unwrap_err();
    assert_eq!(error.key().as_deref(), Some("sandbox.allow[1]"));
    assert_eq!(error.location().map(|at| at.line), Some(5));

    // An error outside the entries keeps its own key and place.
    let elsewhere = format!("{text}\n[shell]\nidle_minutes = \"soon\"\n");
    let error = parse(&elsewhere).unwrap_err();
    assert_eq!(error.key().as_deref(), Some("sandbox.allow[2]"), "the first error in the file");
    let elsewhere = "[[sandbox.allow]]\nkind = \"write\"\nunder = \"~/a\"\n\n[shell]\nidle_minutes = \"soon\"\n";
    let error = parse(elsewhere).unwrap_err();
    assert_eq!(error.key().as_deref(), Some("shell.idle_minutes"));
}

#[test]
fn diff_groups_keep_the_order_of_the_file() {
    let text = "[diff.groups]\nzeta = [\"z/\"]\nalpha = [\"a/\", \"*.a\"]\nmid = [\"m/\"]\n";
    let names = |settings: &Settings| -> Vec<String> {
        settings.diff.groups.iter().map(|(name, _)| name.to_owned()).collect()
    };
    let mut settings = parse(text).unwrap();

    assert_eq!(names(&settings), ["zeta", "alpha", "mid"]);
    assert_eq!(settings.source("diff.groups"), Source::File);
    assert_eq!(settings.diff.groups.group_of("x/y.a"), Some("alpha"));
    let inline = parse("[diff]\ngroups = { zeta = [\"z/\"], alpha = [\"a/\"] }\n").unwrap();
    assert_eq!(names(&inline), ["zeta", "alpha"]);

    // An override of another key and a reload read the settings again; the order stays.
    settings.apply_override("log", "debug", Source::Env(Var::Log)).unwrap();
    assert_eq!(names(&settings), ["zeta", "alpha", "mid"]);
    let reloaded = settings.reloaded(parse(text).unwrap()).unwrap().settings;
    assert_eq!(names(&reloaded), ["zeta", "alpha", "mid"]);

    assert_eq!(crate::kind("diff.groups"), Some(crate::Kind::Groups));
    assert_eq!(crate::Applies::of("diff.groups"), crate::Applies::Client);
    assert!(settings.apply_override("diff.groups", "x", Source::Env(Var::Log)).is_err());
}

#[test]
fn diff_groups_with_a_bad_name_or_glob_are_refused_with_the_key_and_place() {
    let cases = [
        ("[diff.groups]\n\"has space\" = [\"a/\"]\n", "\"has space\""),
        ("[diff.groups]\ntotal = [\"a/\"]\n", "\"total\""),
        ("[diff.groups]\nevals = []\n", "\"evals\""),
        ("[diff.groups]\nevals = [\"evals/\", \"a//b\"]\n", "\"a//b\""),
        ("[diff.groups]\nevals = [\"../evals/\"]\n", "\"../evals/\""),
        ("[diff.groups]\nevals = [\"\"]\n", "\"\""),
    ];
    for (text, value) in cases {
        let error = parse(text).unwrap_err();
        assert!(
            matches!(
                &error,
                ConfigError::Invalid { key: "diff.groups", value: found, .. } if found == value
            ),
            "{text}: {error:?}"
        );
        assert_eq!(error.location().map(|at| at.line), Some(1), "{text}");
    }
    let error = parse("[diff.groups]\nevals = \"evals/\"\n").unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}

#[test]
fn an_account_of_a_provider_is_a_provider_of_the_config() {
    let settings = parse("[model]\nprovider = \"anthropic-api.work\"\n").unwrap();
    assert_eq!(settings.model.provider, "anthropic-api.work");
    assert_eq!(efr_protocol::provider_kind(&settings.model.provider), "anthropic-api");
    assert_eq!(
        crate::ModelCompany::of_provider("anthropic-api.work"),
        Some(crate::ModelCompany::Anthropic)
    );
}

#[test]
fn account_labels_name_accounts_by_their_provider_id_and_apply_at_once() {
    let text = "[accounts.labels]\n\"anthropic-api.work\" = \"Work\"\nopenai-subscription = \"Home plan\"\n";
    let settings = parse(text).unwrap();

    assert_eq!(settings.accounts.label("anthropic-api.work"), Some("Work"));
    assert_eq!(settings.accounts.label("openai-subscription"), Some("Home plan"));
    assert_eq!(settings.accounts.label("openai-api"), None);
    let named: Vec<&str> = settings.accounts.named().collect();
    assert_eq!(named, ["anthropic-api.work", "openai-subscription"]);
    assert_eq!(settings.source("accounts.labels"), Source::File);
    assert_eq!(crate::kind("accounts.labels"), Some(crate::Kind::Names));
    assert_eq!(crate::Kind::Names.to_string(), "a table of names, each with a string");
    assert_eq!(crate::Applies::of("accounts.labels"), crate::Applies::Live);
    let inline = parse("[accounts]\nlabels = { \"openai-api.b\" = \"Side key\" }\n").unwrap();
    assert_eq!(inline.accounts.label("openai-api.b"), Some("Side key"));
    assert!(Settings::default().accounts.labels.is_empty());
}

#[test]
fn an_account_label_of_no_provider_or_of_a_bad_form_is_refused_with_the_key() {
    let long = "x".repeat(41);
    let cases = [
        ("[accounts.labels]\nopenai = \"Home\"\n".to_owned(), "\"openai\"".to_owned()),
        (
            "[accounts.labels]\n\"anthropic-api.Work\" = \"Work\"\n".to_owned(),
            "\"anthropic-api.Work\"".to_owned(),
        ),
        ("[accounts.labels]\nopenai-api = \"\"\n".to_owned(), "\"\"".to_owned()),
        ("[accounts.labels]\nopenai-api = \"   \"\n".to_owned(), "\"   \"".to_owned()),
        ("[accounts.labels]\nopenai-api = \"a\\tb\"\n".to_owned(), "\"a\\tb\"".to_owned()),
        (format!("[accounts.labels]\nopenai-api = \"{long}\"\n"), format!("\"{long}\"")),
    ];
    for (text, value) in &cases {
        let error = parse(text).unwrap_err();
        assert!(
            matches!(
                &error,
                ConfigError::Invalid { key: "accounts.labels", value: found, .. } if found == value
            ),
            "{text}: {error:?}"
        );
    }
    let fits = parse(&format!("[accounts.labels]\nopenai-api = \"{}\"\n", "é".repeat(40))).unwrap();
    assert_eq!(fits.accounts.labels.len(), 1, "40 characters fit, whatever their bytes");
    let error = parse("[accounts]\nlabel = { openai-api = \"Key\" }\n").unwrap_err();
    assert!(matches!(error, ConfigError::Parse { .. }), "{error:?}");
}
