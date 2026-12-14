use clap::error::ErrorKind;
use clap::{CommandFactory as _, Parser as _};
use pretty_assertions::assert_eq;

use efr_protocol::Mode;

use super::{
    Cli, Command, ConfigCommand, KeyArgs, LastCommand, LoginCommand, PathsArgs, ProjectCommand,
    ProviderName,
};
use crate::testing::{CONVERSATION, command};
use crate::turn_settings::ModeWord;

fn parse_error(args: &[&str]) -> ErrorKind {
    let mut argv = vec!["efr"];
    argv.extend_from_slice(args);
    Cli::try_parse_from(argv).unwrap_err().kind()
}

#[test]
fn the_command_line_is_consistent() {
    Cli::command().debug_assert();
}

#[test]
fn send_takes_the_plugin_context_and_the_prompt_words() {
    let Command::Send(args) =
        command(&["send", "--context-json", r#"{"pwd":"/etc"}"#, "--", "why", "is", "it", "slow"])
    else {
        panic!("not send");
    };
    assert!(!args.steer);
    assert_eq!(args.context_json.as_deref(), Some(r#"{"pwd":"/etc"}"#));
    assert_eq!(args.prompt, ["why", "is", "it", "slow"]);
    assert_eq!(args.last_command, None);
    assert_eq!(args.conversation, None);
}

#[test]
fn send_takes_the_last_command_as_its_own_flag() {
    let Command::Send(args) =
        command(&["send", "--last-command", "make -j8 test", "--", "fix", "it"])
    else {
        panic!("not send");
    };
    assert_eq!(args.last_command.as_ref().map(LastCommand::as_str), Some("make -j8 test"));
    assert_eq!(args.prompt, ["fix", "it"]);
}

#[test]
fn the_plugins_calls_need_no_arguments() {
    // The plugin hands everything over in the environment, so its calls are bare.
    let Command::Send(args) = command(&["send"]) else { panic!("not send") };
    assert_eq!((args.context_json, args.last_command, args.prompt.len()), (None, None, 0));
    let Command::Send(args) = command(&["send", "--steer"]) else { panic!("not send") };
    assert!(args.steer);
    let Command::New(args) = command(&["new"]) else { panic!("not new") };
    assert!(args.prompt.is_empty());
}

#[test]
fn prompt_words_after_the_separator_may_look_like_flags() {
    let Command::Send(args) = command(&["send", "--", "what", "does", "--steer", "do", "-x"])
    else {
        panic!("not send");
    };
    assert!(!args.steer);
    assert_eq!(args.prompt, ["what", "does", "--steer", "do", "-x"]);
}

#[test]
fn steer_is_a_flag_of_send() {
    let Command::Send(args) =
        command(&["send", "--steer", "--context-json", "{}", "--", "use", "the", "other", "file"])
    else {
        panic!("not send");
    };
    assert!(args.steer);
    assert_eq!(args.prompt, ["use", "the", "other", "file"]);
}

#[test]
fn steer_and_a_last_command_do_not_go_together() {
    assert_eq!(
        parse_error(&["send", "--steer", "--last-command", "ls", "--", "x"]),
        ErrorKind::ArgumentConflict
    );
}

/// `--conversation` takes a whole id or the start of one; `efr send` finds it on its
/// connection (`history::resolve`).
#[test]
fn send_takes_a_conversation_id_or_the_start_of_one() {
    for given in [CONVERSATION, "019a9b1c"] {
        let Command::Send(args) = command(&["send", "--conversation", given, "--", "hi"]) else {
            panic!("not send");
        };
        assert_eq!(args.conversation.as_deref(), Some(given));
    }
}

#[test]
fn new_takes_an_optional_prompt() {
    let Command::New(args) = command(&["new", "--context-json", "{}", "--"]) else {
        panic!("not new");
    };
    assert!(args.prompt.is_empty());
    let Command::New(args) = command(&["new", "--last-command", "cd /etc", "--", "start", "over"])
    else {
        panic!("not new");
    };
    assert_eq!(args.prompt, ["start", "over"]);
    assert_eq!(args.last_command.as_ref().map(LastCommand::as_str), Some("cd /etc"));
}

#[test]
fn history_takes_a_conversation_a_limit_and_a_cursor() {
    let Command::History(args) = command(&["history"]) else { panic!("not history") };
    assert_eq!((args.conversation, args.limit, args.cursor), (None, None, None));
    let Command::History(args) =
        command(&["history", "019a9b1c", "--limit", "5", "--cursor", "c1"])
    else {
        panic!("not history");
    };
    assert_eq!(args.conversation.as_deref(), Some("019a9b1c"));
    assert_eq!(args.limit, Some(5));
    assert_eq!(args.cursor.as_deref(), Some("c1"));
}

/// `--json` goes with `--list` and `--last`, and not with `--verbose`: the answer of
/// efrd has no full form.
#[test]
fn history_json_goes_with_list_and_last_and_not_with_verbose() {
    for given in [
        &["history", "--json"][..],
        &["history", "--list", "--json"],
        &["history", "--last", "--json"],
    ] {
        let Command::History(args) = command(given) else { panic!("not history") };
        assert!(args.json, "{given:?}");
    }
    assert_eq!(parse_error(&["history", "--json", "-v"]), ErrorKind::ArgumentConflict);
    assert_eq!(
        parse_error(&["history", "--last", "--json", "--verbose"]),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn history_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let history = cli.find_subcommand_mut("history").unwrap();
    insta::assert_snapshot!(history.render_help().to_string());
}

#[test]
fn diff_takes_a_turn_a_conversation_and_stat() {
    let Command::Diff(args) = command(&["diff"]) else { panic!("not diff") };
    assert_eq!((args.turn, args.conversation, args.stat), (None, None, false));
    let turn = "019a9b1c-3d00-7a10-8b20-000000000002";
    let Command::Diff(args) =
        command(&["diff", "--turn", turn, "--conversation", "019a9b1c", "--stat"])
    else {
        panic!("not diff");
    };
    assert_eq!(args.turn, Some(turn.parse().unwrap()));
    assert_eq!(args.conversation.as_deref(), Some("019a9b1c"));
    assert!(args.stat);
    assert_eq!(parse_error(&["diff", "--turn", "not-a-turn"]), ErrorKind::ValueValidation);
}

#[test]
fn compact_takes_a_conversation_and_the_words_of_a_focus() {
    // The plugin's call is bare: the focus comes in EFR_PROMPT.
    let Command::Compact(args) = command(&["compact"]) else { panic!("not compact") };
    assert_eq!((args.conversation, args.focus.len()), (None, 0));
    let Command::Compact(args) =
        command(&["compact", "--conversation", "019a9b1c", "the", "--failing", "test"])
    else {
        panic!("not compact");
    };
    assert_eq!(args.conversation.as_deref(), Some("019a9b1c"));
    assert_eq!(args.focus, ["the", "--failing", "test"]);
}

#[test]
fn context_takes_a_conversation_a_model_and_json() {
    // The plugin's call is bare, or with the words after `,context`.
    let Command::Context(args) = command(&["context"]) else { panic!("not context") };
    assert_eq!((args.conversation, args.model, args.json), (None, None, false));
    let Command::Context(args) = command(&["context", "019a9b1c", "--model", "gpt-5.4", "--json"])
    else {
        panic!("not context");
    };
    assert_eq!(args.conversation.as_deref(), Some("019a9b1c"));
    assert_eq!(args.model.as_deref(), Some("gpt-5.4"));
    assert!(args.json);
    assert_eq!(parse_error(&["context", "a", "b"]), ErrorKind::UnknownArgument);
}

#[test]
fn search_takes_words_a_limit_and_json() {
    let Command::Search(args) = command(&["search", "rsync", "lap"]) else { panic!("not search") };
    assert_eq!(args.words, ["rsync", "lap"]);
    assert_eq!((args.limit, args.json, args.picker, args.preview), (None, false, false, None));
    let Command::Search(args) = command(&["search", "--limit", "5", "--json", "--", "-x"]) else {
        panic!("not search");
    };
    assert_eq!(
        (args.limit, args.json, args.words.as_slice()),
        (Some(5), true, ["-x".to_owned()].as_slice())
    );
    assert_eq!(parse_error(&["search", "--limit", "0", "x"]), ErrorKind::ValueValidation);
    assert_eq!(parse_error(&["search", "--limit", "201", "x"]), ErrorKind::ValueValidation);
    // No words parse; the command says that it needs them, and names ,resume.
    assert!(matches!(command(&["search"]), Command::Search(_)));
}

#[test]
fn the_hidden_search_forms_take_no_words_and_need_a_terminal() {
    let Command::Search(args) = command(&["search", "--picker", "--tty", "/dev/pts/9"]) else {
        panic!("not search");
    };
    assert!(args.picker && args.is_hidden());
    assert_eq!(args.tty.as_deref(), Some("/dev/pts/9"));
    let Command::Search(args) = command(&["search", "--preview", "", "--tty", "/dev/pts/9"]) else {
        panic!("not search");
    };
    assert_eq!(args.preview.as_deref(), Some(""));
    assert_eq!(parse_error(&["search", "--picker"]), ErrorKind::MissingRequiredArgument);
    assert_eq!(
        parse_error(&["search", "--tty", "/dev/pts/9", "x"]),
        ErrorKind::MissingRequiredArgument
    );
    assert_eq!(
        parse_error(&["search", "--picker", "--tty", "t", "rsync"]),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        parse_error(&["search", "--picker", "--preview", "x", "--tty", "t"]),
        ErrorKind::ArgumentConflict
    );
    assert_eq!(
        parse_error(&["search", "--picker", "--tty", "t", "--json"]),
        ErrorKind::ArgumentConflict
    );
}

#[test]
fn search_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let search = cli.find_subcommand_mut("search").unwrap();
    insta::assert_snapshot!(search.render_help().to_string());
}

#[test]
fn away_takes_a_conversation_and_nothing_else() {
    // The plugin's call is bare.
    let Command::Away(args) = command(&["away"]) else { panic!("not away") };
    assert_eq!(args.conversation, None);
    let Command::Away(args) = command(&["away", "--conversation", "019a9b1c"]) else {
        panic!("not away");
    };
    assert_eq!(args.conversation.as_deref(), Some("019a9b1c"));
    assert_eq!(parse_error(&["away", "now"]), ErrorKind::UnknownArgument);
}

#[test]
fn login_takes_a_known_provider() {
    assert!(matches!(
        command(&["login", "openai"]),
        Command::Login(LoginCommand::Openai(crate::cli::OpenaiArgs { account: None }))
    ));
    let Command::Login(LoginCommand::Openai(args)) =
        command(&["login", "openai", "--account", "b"])
    else {
        panic!("not a login to openai");
    };
    assert_eq!(args.account.as_deref(), Some("b"));
    assert!(matches!(
        command(&["login", "openai-api"]),
        Command::Login(LoginCommand::OpenaiApi(KeyArgs {
            from_env: false,
            no_check: false,
            account: None
        }))
    ));
    for name in ["anthropic", "anthropic-api"] {
        assert!(matches!(
            command(&["login", name, "--from-env", "--no-check"]),
            Command::Login(LoginCommand::Anthropic(KeyArgs {
                from_env: true,
                no_check: true,
                account: None
            }))
        ));
    }
    assert_eq!(parse_error(&["login", "gemini"]), ErrorKind::InvalidSubcommand);
}

#[test]
fn login_and_logout_take_an_account() {
    let Command::Login(LoginCommand::Anthropic(args)) =
        command(&["login", "anthropic", "--account", "work"])
    else {
        panic!("not a login to anthropic");
    };
    assert_eq!(args.account.as_deref(), Some("work"));
    assert_eq!(
        crate::cli::account_id("anthropic-api", args.account.as_deref()),
        "anthropic-api.work"
    );
    let Command::Logout(args) = command(&["logout", "anthropic", "--account", "work"]) else {
        panic!("not a logout");
    };
    assert_eq!(args.account.as_deref(), Some("work"));
    for bad in ["Work", "2nd", "a.b", ""] {
        assert_eq!(
            parse_error(&["login", "anthropic", "--account", bad]),
            ErrorKind::ValueValidation,
            "{bad:?}"
        );
    }
}

#[test]
fn a_key_is_never_an_argument() {
    assert_eq!(parse_error(&["login", "openai-api", "sk-proj-abc"]), ErrorKind::UnknownArgument);
    assert_eq!(
        parse_error(&["login", "anthropic", "--key", "sk-ant-abc"]),
        ErrorKind::UnknownArgument
    );
}

#[test]
fn logout_takes_a_provider_by_its_short_name_or_its_id() {
    let cases = [
        ("openai", ProviderName::OpenAi),
        ("openai-subscription", ProviderName::OpenAi),
        ("openai-api", ProviderName::OpenAiApi),
        ("anthropic", ProviderName::Anthropic),
        ("anthropic-api", ProviderName::Anthropic),
    ];
    for (name, provider) in cases {
        let Command::Logout(args) = command(&["logout", name]) else { panic!("not logout") };
        assert_eq!(args.provider, provider, "{name}");
    }
    assert_eq!(ProviderName::Anthropic.id(), "anthropic-api");
    assert_eq!(parse_error(&["logout", "gemini"]), ErrorKind::InvalidValue);
    assert_eq!(parse_error(&["logout"]), ErrorKind::MissingRequiredArgument);
}

#[test]
fn status_and_config_show_parse() {
    assert!(matches!(command(&["status"]), Command::Status));
    assert!(matches!(command(&["config", "show"]), Command::Config(ConfigCommand::Show)));
}

#[test]
fn the_config_commands_and_paths_parse() {
    assert!(matches!(
        command(&["config", "check"]),
        Command::Config(ConfigCommand::Check { path: None })
    ));
    assert!(matches!(
        command(&["config", "check", "/tmp/x.toml"]),
        Command::Config(ConfigCommand::Check { path: Some(_) })
    ));
    assert!(matches!(command(&["config", "edit"]), Command::Config(ConfigCommand::Edit)));
    assert!(matches!(command(&["config", "schema"]), Command::Config(ConfigCommand::Schema)));
    assert!(matches!(command(&["config", "reload"]), Command::Config(ConfigCommand::Reload)));
    match command(&["config", "set", "conversation.max_queued", "-1"]) {
        Command::Config(ConfigCommand::Set { key, value }) => {
            assert_eq!((key.as_str(), value.as_str()), ("conversation.max_queued", "-1"));
        }
        other => panic!("{other:?}"),
    }
    assert!(matches!(
        command(&["config", "unset", "model.name"]),
        Command::Config(ConfigCommand::Unset { .. })
    ));
    assert!(matches!(command(&["paths", "--json"]), Command::Paths(PathsArgs { json: true })));
    assert_eq!(parse_error(&["config", "set", "model.name"]), ErrorKind::MissingRequiredArgument);
}

#[test]
fn send_and_new_take_the_turn_settings() {
    let Command::Send(args) =
        command(&["send", "--mode", "auto", "--model", "gpt-5.4", "--effort", "high", "--", "x"])
    else {
        panic!("not send");
    };
    assert_eq!(args.settings.mode, Some(ModeWord::Mode(Mode::Auto)));
    assert_eq!(args.settings.model.as_deref(), Some("gpt-5.4"));
    assert_eq!(args.settings.effort.as_deref(), Some("high"));
    let Command::New(args) = command(&["new", "--mode", "manual", "--", "x"]) else {
        panic!("not new");
    };
    assert_eq!(args.settings.mode, Some(ModeWord::Mode(Mode::Manual)));
}

#[test]
fn every_mode_and_default_parse_and_an_unknown_one_is_a_usage_error() {
    for mode in Mode::ALL {
        let Command::Settings(args) = command(&["settings", "--mode", mode.as_str()]) else {
            panic!("not settings");
        };
        assert_eq!(args.mode, Some(ModeWord::Mode(mode)));
    }
    let Command::Send(args) = command(&["send", "--mode", "default", "--", "x"]) else {
        panic!("not send");
    };
    assert_eq!(args.settings.mode, Some(ModeWord::Default));
    assert_eq!(parse_error(&["settings", "--mode", "fast"]), ErrorKind::InvalidValue);
}

#[test]
fn a_value_after_an_equals_sign_may_start_with_a_dash() {
    // The plugin checks a typed value as one `--model=<value>` word, so that a value
    // such as `--help` reaches the check instead of being read as a flag.
    let Command::Settings(args) = command(&["settings", "--model=--help", "--effort=-x"]) else {
        panic!("not settings");
    };
    assert_eq!(args.model.as_deref(), Some("--help"));
    assert_eq!(args.effort.as_deref(), Some("-x"));
}

#[test]
fn models_takes_names() {
    let Command::Models(args) = command(&["models"]) else { panic!("not models") };
    assert!(!args.names);
    let Command::Models(args) = command(&["models", "--names"]) else { panic!("not models") };
    assert!(args.names);
}

#[test]
fn settings_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let settings = cli.find_subcommand_mut("settings").unwrap();
    insta::assert_snapshot!(settings.render_help().to_string());
}

#[test]
fn project_add_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let project = cli.find_subcommand_mut("project").unwrap();
    project.build();
    let add = project.find_subcommand_mut("add").unwrap();
    insta::assert_snapshot!(add.render_help().to_string());
}

#[test]
fn project_rename_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let project = cli.find_subcommand_mut("project").unwrap();
    project.build();
    let rename = project.find_subcommand_mut("rename").unwrap();
    insta::assert_snapshot!(rename.render_help().to_string());
}

#[test]
fn project_rename_needs_a_name_that_is_not_empty() {
    let parse = |args: &[&str]| {
        let mut argv = vec!["efr", "project", "rename"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).map(|cli| cli.command)
    };
    assert!(matches!(
        parse(&["app 🍳"]),
        Ok(Command::Project(ProjectCommand::Rename { name, path: None })) if name == "app 🍳"
    ));
    assert!(matches!(
        parse(&["site", "../site"]),
        Ok(Command::Project(ProjectCommand::Rename { path: Some(_), .. }))
    ));
    assert_eq!(parse(&[]).unwrap_err().kind(), ErrorKind::MissingRequiredArgument);
    let empty = parse(&[" "]).unwrap_err();
    assert_eq!(empty.kind(), ErrorKind::ValueValidation);
    assert!(empty.to_string().contains("the name is empty"), "{empty}");
}

#[test]
fn project_icon_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let project = cli.find_subcommand_mut("project").unwrap();
    project.build();
    let icon = project.find_subcommand_mut("icon").unwrap();
    insta::assert_snapshot!(icon.render_help().to_string());
}

#[test]
fn project_icon_takes_an_icon_or_clear_and_a_path() {
    let parse = |args: &[&str]| {
        let mut argv = vec!["efr", "project", "icon"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).map(|cli| cli.command)
    };
    assert!(matches!(
        parse(&["🍳"]),
        Ok(Command::Project(ProjectCommand::Icon { icon: Some(icon), path: None, clear: false }))
            if icon == "🍳"
    ));
    assert!(matches!(
        parse(&["\u{e7a8}", "../site"]),
        Ok(Command::Project(ProjectCommand::Icon { icon: Some(_), path: Some(_), clear: false }))
    ));
    assert!(matches!(
        parse(&["--clear"]),
        Ok(Command::Project(ProjectCommand::Icon { icon: None, path: None, clear: true }))
    ));
    // NOTE: clap reads the one word after --clear as the ICON; the command takes it as
    // the PATH.
    assert!(matches!(
        parse(&["--clear", "../site"]),
        Ok(Command::Project(ProjectCommand::Icon { icon: Some(_), path: None, clear: true }))
    ));
    assert_eq!(parse(&[]).unwrap_err().kind(), ErrorKind::MissingRequiredArgument);
}

#[test]
fn project_paths_parse_and_remove_needs_one() {
    let parse = |args: &[&str]| {
        let mut argv = vec!["efr", "project"];
        argv.extend_from_slice(args);
        Cli::try_parse_from(argv).map(|cli| cli.command)
    };
    assert!(matches!(
        parse(&["add"]),
        Ok(Command::Project(ProjectCommand::Add { path: None, name: None }))
    ));
    assert!(matches!(
        parse(&["add", "../x", "--name", "x"]),
        Ok(Command::Project(ProjectCommand::Add { path: Some(_), name: Some(_) }))
    ));
    assert!(matches!(parse(&["list"]), Ok(Command::Project(ProjectCommand::List))));
    assert!(parse(&["remove"]).is_err());
}

#[test]
fn an_unknown_or_missing_command_is_a_usage_error() {
    assert_eq!(parse_error(&["frobnicate"]), ErrorKind::InvalidSubcommand);
    assert_eq!(parse_error(&[]), ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand);
}

#[test]
fn help_is_a_snapshot() {
    insta::assert_snapshot!(Cli::command().render_help().to_string());
}

#[test]
fn send_help_is_a_snapshot() {
    let mut cli = Cli::command();
    cli.build();
    let send = cli.find_subcommand_mut("send").unwrap();
    insta::assert_snapshot!(send.render_help().to_string());
}

#[test]
fn the_last_command_never_shows_in_debug_output() {
    let line = command(&["send", "--last-command", "export TOKEN=s3cret", "--", "hi"]);
    let debug = format!("{line:?}");
    assert!(!debug.contains("s3cret"), "{debug}");
    assert!(debug.contains("LastCommand(<19 bytes>)"), "{debug}");
}
