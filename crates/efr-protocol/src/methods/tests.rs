use pretty_assertions::assert_eq;
use rstest::rstest;
use serde_json::json;

use crate::{
    AdminConfigReloadResult, AdminLogoutResult, AdminProjectAdd, AdminProjectIcon,
    AdminProjectRemove, AdminProjectRename, AdminStatusResult, ApprovedBy, Base64Bytes, BusyShell,
    CallBackgroundResult, CatalogOrigin, CatalogStatus, ConfigFileError, ConfigStatus,
    ConversationId, ConversationSearchResult, ConversationSubscribe, ConversationSubscribeItem,
    ConversationsSearchResult, DevicePushSet, Draft, DraftPart, EffectiveSettings, FullModeStatus,
    HELD_PROJECTS, HeldConfig, InputRespond, InputWait, JobId, LateSteer, LoginKind, Mode,
    ModelInfo, ModelSource, ModelsListResult, OverriddenSettings, PageCursor, ProjectInfo,
    PromptSend, PromptSendResult, PromptWithdraw, ProviderStatus, PushTestResult, QuestionReply,
    RecentCommand, RootSource, SCRATCH_WARNING_BYTES, ScratchUsage, SearchKind, SearchPartial,
    SecretText, Seq, ShellContext, ShellStatusResult, TextRange, TurnInterrupt,
    TurnInterruptResult, TurnSettings, TurnSteer, TurnSteerResult, UploadId, WithdrawTarget,
    is_expo_push_token,
};

const CONVERSATION: &str = "019a9b1c-3d00-7a10-8b20-000000000001";
const TURN: &str = "019a9b1c-3d00-7a10-8b20-000000000002";
const COMMAND: &str = "019a9b1c-3d00-7a10-8b20-000000000003";

#[test]
fn bytes_are_written_as_standard_base64_with_padding() {
    let bytes = Base64Bytes::new(b"ls\r".to_vec());
    assert_eq!(serde_json::to_value(&bytes).unwrap(), json!("bHMN"));
    assert_eq!(serde_json::to_value(Base64Bytes::new(b"a".to_vec())).unwrap(), json!("YQ=="));
}

#[test]
fn bytes_that_are_not_utf8_survive_a_round_trip() {
    let bytes = Base64Bytes::new(vec![0x1b, 0xff, 0x00, 0xe2, 0x82]);
    let back: Base64Bytes = serde_json::from_value(serde_json::to_value(&bytes).unwrap()).unwrap();
    assert_eq!(back.as_bytes(), [0x1b, 0xff, 0x00, 0xe2, 0x82]);
    assert_eq!(back.into_bytes(), vec![0x1b, 0xff, 0x00, 0xe2, 0x82]);
}

#[test]
fn empty_bytes_are_an_empty_string() {
    assert_eq!(serde_json::to_value(Base64Bytes::default()).unwrap(), json!(""));
}

#[test]
fn invalid_base64_is_rejected() {
    assert!(serde_json::from_value::<Base64Bytes>(json!("not base64!")).is_err());
    assert!(serde_json::from_value::<Base64Bytes>(json!([1, 2])).is_err());
    assert_eq!(Base64Bytes::decode("not base64!"), None);
}

#[test]
fn encode_and_decode_are_the_text_of_the_wire() {
    let bytes = [0x1b, 0xff, 0x00, 0xe2];
    let text = Base64Bytes::encode(&bytes);
    assert_eq!(serde_json::to_value(Base64Bytes::new(bytes)).unwrap(), json!(text));
    assert_eq!(Base64Bytes::decode(&text).as_deref(), Some(bytes.as_slice()));
}

#[test]
fn debug_shows_the_length_and_not_the_bytes() {
    let text = format!("{:?}", Base64Bytes::new(b"hunter2\r".to_vec()));
    assert_eq!(text, "Base64Bytes(<8 bytes>)");
}

#[test]
fn a_page_cursor_is_a_plain_string() {
    let cursor = PageCursor::new("c:41");
    assert_eq!(serde_json::to_value(&cursor).unwrap(), json!("c:41"));
    assert_eq!(cursor.as_str(), "c:41");
    let back: PageCursor = serde_json::from_value(json!("c:41")).unwrap();
    assert_eq!(back, cursor);
}

#[test]
fn a_subscribe_from_before_answers_input_still_parses_as_one_that_cannot_answer() {
    // The params of conversation.subscribe as clients sent them before answers_input.
    let old = r#"{"conversation_id":"019a9b1c-3d00-7a10-8b20-000000000001","after_seq":40}"#;
    let params: ConversationSubscribe = serde_json::from_str(old).unwrap();
    assert_eq!(params.conversation_id, CONVERSATION.parse::<ConversationId>().unwrap());
    assert_eq!(params.after_seq, Some(Seq::new(40)));
    assert!(!params.answers_input);
}

#[test]
fn answers_input_is_written_only_when_true() {
    let mut params = ConversationSubscribe {
        conversation_id: CONVERSATION.parse().unwrap(),
        after_seq: None,
        answers_input: false,
        answers_questions: false,
        drafts: false,
    };
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "conversation_id": CONVERSATION }));
    params.answers_input = true;
    let value = serde_json::to_value(&params).unwrap();
    assert_eq!(value, json!({ "conversation_id": CONVERSATION, "answers_input": true }));
    let back: ConversationSubscribe = serde_json::from_value(value).unwrap();
    assert_eq!(back, params);
}

#[test]
fn drafts_are_off_when_absent_and_written_only_when_on() {
    let old = json!({ "conversation_id": CONVERSATION, "answers_input": true });
    let params: ConversationSubscribe = serde_json::from_value(old).unwrap();
    assert!(!params.drafts, "an older client gets no drafts");

    let mut params = ConversationSubscribe {
        conversation_id: CONVERSATION.parse().unwrap(),
        after_seq: None,
        answers_input: false,
        answers_questions: false,
        drafts: false,
    };
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "conversation_id": CONVERSATION }));
    params.drafts = true;
    let value = serde_json::to_value(&params).unwrap();
    assert_eq!(value, json!({ "conversation_id": CONVERSATION, "drafts": true }));
    let back: ConversationSubscribe = serde_json::from_value(value).unwrap();
    assert_eq!(back, params);
}

#[test]
fn a_draft_item_has_the_wire_form_of_the_spec() {
    let item = ConversationSubscribeItem::Draft(Draft {
        turn_id: TURN.parse().unwrap(),
        after_seq: Seq::new(1234),
        draft: DraftPart::Text { index: 0, offset: 12, delta: "takes 3.1 GiB".to_owned() },
    });
    let value = serde_json::to_value(&item).unwrap();
    assert_eq!(
        value,
        json!({
            "kind": "draft",
            "turn_id": TURN,
            "after_seq": 1234,
            "draft": { "kind": "text", "index": 0, "offset": 12, "delta": "takes 3.1 GiB" },
        })
    );
    let back: ConversationSubscribeItem = serde_json::from_value(value).unwrap();
    assert_eq!(back, item);
}

#[test]
fn a_reasoning_draft_without_a_title_leaves_it_out() {
    let part = DraftPart::Reasoning { offset: 0, delta: "Look".to_owned(), title: None };
    let value = serde_json::to_value(&part).unwrap();
    assert_eq!(value, json!({ "kind": "reasoning", "offset": 0, "delta": "Look" }));
    assert_eq!(serde_json::from_value::<DraftPart>(value).unwrap(), part);
}

#[test]
fn a_subscribe_from_before_answers_questions_parses_as_one_that_cannot_answer() {
    // The params of conversation.subscribe as the 0.0.11 clients send them.
    let old = json!({ "conversation_id": CONVERSATION, "answers_input": true, "drafts": true });
    let params: ConversationSubscribe = serde_json::from_value(old).unwrap();
    assert!(params.answers_input && params.drafts);
    assert!(!params.answers_questions);
}

#[test]
fn answers_questions_is_written_only_when_true() {
    let mut params = ConversationSubscribe {
        conversation_id: CONVERSATION.parse().unwrap(),
        after_seq: None,
        answers_input: false,
        answers_questions: false,
        drafts: false,
    };
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "conversation_id": CONVERSATION }));
    params.answers_questions = true;
    let value = serde_json::to_value(&params).unwrap();
    assert_eq!(value, json!({ "conversation_id": CONVERSATION, "answers_questions": true }));
    let back: ConversationSubscribe = serde_json::from_value(value).unwrap();
    assert_eq!(back, params);
}

#[test]
fn a_reply_to_the_question_has_the_wire_form_of_the_spec() {
    let cases = [
        (QuestionReply::Option { index: 1 }, json!({ "kind": "option", "index": 1 })),
        (QuestionReply::Text { text: "ok".to_owned() }, json!({ "kind": "text", "text": "ok" })),
        (QuestionReply::Skipped, json!({ "kind": "skipped" })),
    ];
    for (reply, wire) in cases {
        assert_eq!(serde_json::to_value(&reply).unwrap(), wire);
        assert_eq!(serde_json::from_value::<QuestionReply>(wire).unwrap(), reply);
    }
    assert_eq!(QuestionReply::MAX_TEXT_BYTES, InputRespond::MAX_TEXT_BYTES);
    // NOTE: an index past a u8 is no reply that efrd can take, so it does not decode.
    assert!(
        serde_json::from_value::<QuestionReply>(json!({ "kind": "option", "index": 300 })).is_err()
    );
}

#[test]
fn answers_input_must_be_a_boolean() {
    let params = json!({ "conversation_id": CONVERSATION, "answers_input": "yes" });
    assert!(serde_json::from_value::<ConversationSubscribe>(params).is_err());
}

#[test]
fn the_longest_answer_is_frozen_with_the_wire_contract() {
    // Clients cap the line they read at this length, so a change is a protocol change.
    assert_eq!(InputRespond::MAX_TEXT_BYTES, 1024);
}

#[test]
fn a_prompt_from_before_turn_settings_parses_as_one_that_asks_for_none() {
    let old = json!({ "command_id": COMMAND, "text": "why" });
    let params: PromptSend = serde_json::from_value(old.clone()).unwrap();
    assert!(params.settings.is_empty());
    assert_eq!(serde_json::to_value(&params).unwrap(), old, "no settings are written");
}

#[test]
fn a_prompt_carries_the_settings_it_asks_for() {
    let mut params: PromptSend =
        serde_json::from_value(json!({ "command_id": COMMAND, "text": "why" })).unwrap();
    params.settings = TurnSettings { mode: Some(Mode::Manual), ..TurnSettings::default() };
    let value = serde_json::to_value(&params).unwrap();
    assert_eq!(value["settings"], json!({ "mode": "manual" }));
    let back: PromptSend = serde_json::from_value(value).unwrap();
    assert_eq!(back, params);
    assert!(format!("{params:?}").contains("Manual"), "{params:?}");
}

#[test]
fn a_prompt_with_an_unknown_mode_is_rejected() {
    let params = json!({ "command_id": COMMAND, "text": "why", "settings": { "mode": "yolo" } });
    assert!(serde_json::from_value::<PromptSend>(params).is_err());
}

#[test]
fn a_prompt_send_result_from_before_turn_settings_parses_without_settings() {
    let old = json!({ "conversation_id": CONVERSATION, "turn_id": TURN, "seq": 3, "queued": true });
    let result: PromptSendResult = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(result.settings, None);
    assert_eq!(serde_json::to_value(&result).unwrap(), old);
}

#[test]
fn a_prompt_send_result_reports_the_settings_of_its_turn() {
    let result = PromptSendResult {
        conversation_id: CONVERSATION.parse().unwrap(),
        turn_id: TURN.parse().unwrap(),
        seq: Seq::new(3),
        queued: false,
        settings: Some(EffectiveSettings {
            mode: Mode::Auto,
            model: "gpt-5.4".to_owned(),
            effort: None,
            provider: None,
            many_accounts: false,
            overridden: OverriddenSettings { model: true, ..OverriddenSettings::default() },
            fallback: None,
            default_effort: None,
            mode_pick: None,
        }),
        route: None,
    };
    let value = serde_json::to_value(&result).unwrap();
    assert_eq!(
        value["settings"],
        json!({ "mode": "auto", "model": "gpt-5.4", "overridden": { "model": true } })
    );
    let back: PromptSendResult = serde_json::from_value(value).unwrap();
    assert_eq!(back, result);
}

#[test]
fn a_model_without_efforts_or_default_is_its_id_and_source() {
    let model = ModelInfo {
        id: "gpt-5.5-preview".to_owned(),
        provider: None,
        efforts: Vec::new(),
        default_effort: None,
        default: false,
        source: ModelSource::Config,
        context_window: None,
        max_context_window: None,
        prefer_websockets: false,
        legacy: false,
    };
    let value = serde_json::to_value(&model).unwrap();
    assert_eq!(value, json!({ "id": "gpt-5.5-preview", "source": "config" }));
    let back: ModelInfo = serde_json::from_value(value).unwrap();
    assert_eq!(back, model);
}

#[test]
fn the_default_model_and_its_efforts_are_written() {
    let result = ModelsListResult {
        models: vec![ModelInfo {
            id: "gpt-5.5".to_owned(),
            provider: None,
            efforts: vec!["low".to_owned(), "high".to_owned()],
            default_effort: Some("low".to_owned()),
            default: true,
            source: ModelSource::Builtin,
            context_window: None,
            max_context_window: None,
            prefer_websockets: false,
            legacy: false,
        }],
        catalog: None,
        catalogs: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({ "models": [{
            "id": "gpt-5.5",
            "efforts": ["low", "high"],
            "default_effort": "low",
            "default": true,
            "source": "builtin",
        }] })
    );
}

#[test]
fn a_model_needs_an_id_and_a_known_source() {
    assert!(serde_json::from_value::<ModelInfo>(json!({ "source": "builtin" })).is_err());
    assert!(serde_json::from_value::<ModelInfo>(json!({ "id": "x" })).is_err());
    let unknown = json!({ "id": "x", "source": "remote" });
    assert!(serde_json::from_value::<ModelInfo>(unknown).is_err());
}

#[test]
fn a_reload_that_applied_is_one_flag() {
    let result = AdminConfigReloadResult {
        applied: true,
        error: None,
        restart_needed: Vec::new(),
        warnings: Vec::new(),
    };
    let value = serde_json::to_value(&result).unwrap();
    assert_eq!(value, json!({ "applied": true }));
    let back: AdminConfigReloadResult = serde_json::from_value(value).unwrap();
    assert_eq!(back, result);
}

#[test]
fn a_reload_names_the_keys_that_wait_for_a_restart() {
    let result = AdminConfigReloadResult {
        applied: true,
        error: None,
        restart_needed: vec!["screen".to_owned(), "model.provider".to_owned()],
        warnings: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&result).unwrap(),
        json!({ "applied": true, "restart_needed": ["screen", "model.provider"] })
    );
}

#[test]
fn a_config_error_without_a_place_is_only_its_message() {
    let error = ConfigFileError {
        message: "config.toml is not readable".to_owned(),
        line: None,
        column: None,
        key: None,
    };
    let value = serde_json::to_value(&error).unwrap();
    assert_eq!(value, json!({ "message": "config.toml is not readable" }));
    let back: ConfigFileError = serde_json::from_value(value).unwrap();
    assert_eq!(back, error);
}

#[test]
fn a_reload_result_needs_its_applied_flag() {
    assert!(serde_json::from_value::<AdminConfigReloadResult>(json!({})).is_err());
}

#[test]
fn a_status_from_before_roots_and_config_parses_without_them() {
    let old = json!({
        "daemon_id": "019a9b1c-3d00-7a10-8b20-000000000007",
        "version": "0.1.0",
        "protocol": 1,
        "pid": 1234,
        "started_at": "2026-10-03T08:00:00Z",
        "screen_backend": "vt100",
        "conversations": 2,
        "shells": 1,
        "providers": [],
    });
    let status: AdminStatusResult = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(status.roots, None);
    assert_eq!(status.config, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
}

#[test]
fn an_older_admin_status_without_full_mode_parses() {
    let old = json!({
        "daemon_id": "019a9b1c-3d00-7a10-8b20-000000000007",
        "version": "0.1.0",
        "protocol": 1,
        "pid": 1234,
        "started_at": "2026-10-03T08:00:00Z",
        "screen_backend": "vt100",
        "conversations": 2,
        "shells": 1,
        "providers": [],
    });
    let mut status: AdminStatusResult = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(status.full_mode, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
    status.full_mode = Some(FullModeStatus { allowed: true, refused: None });
    let mut allowed = old;
    allowed["full_mode"] = json!({ "allowed": true });
    assert_eq!(serde_json::to_value(&status).unwrap(), allowed, "no refusal is left out");
}

#[test]
fn a_status_without_scratch_parses_and_the_scratch_limit_is_5_gib() {
    let old = json!({
        "daemon_id": "019a9b1c-3d00-7a10-8b20-000000000007",
        "version": "0.1.0",
        "protocol": 1,
        "pid": 1234,
        "started_at": "2026-10-03T08:00:00Z",
        "screen_backend": "vt100",
        "conversations": 2,
        "shells": 1,
        "providers": [],
    });
    let mut status: AdminStatusResult = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(status.scratch, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
    let usage = |total_bytes| ScratchUsage { total_bytes, dirs: 0, biggest: None };
    status.scratch = Some(usage(0));
    let mut empty = old;
    empty["scratch"] = json!({ "total_bytes": 0, "dirs": 0 });
    assert_eq!(serde_json::to_value(&status).unwrap(), empty, "no biggest dir is left out");

    assert_eq!(SCRATCH_WARNING_BYTES, 5_368_709_120);
    assert!(!usage(SCRATCH_WARNING_BYTES - 1).over_limit());
    assert!(!usage(SCRATCH_WARNING_BYTES).over_limit());
    assert!(usage(SCRATCH_WARNING_BYTES + 1).over_limit());
}

#[test]
fn a_config_status_without_held_parses() {
    let old = json!({ "path": "/home/u/.config/efr/config.toml", "exists": true });
    let mut status: ConfigStatus = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(status.held, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
    status.held = Some(HeldConfig { loosens: vec!["permissions.rules".to_owned()] });
    let mut held = old;
    held["held"] = json!({ "loosens": ["permissions.rules"] });
    assert_eq!(serde_json::to_value(&status).unwrap(), held);
}

#[rstest]
#[case::config_keys(
    &["permissions.rules", "permissions.allow_full"],
    "config.toml changed while a full turn ran, and the change loosens permissions.rules, \
     permissions.allow_full. If you did not make this change, take it out of the file. Then run \
     efr config reload."
)]
#[case::the_registry(
    &[HELD_PROJECTS],
    "projects.toml changed while a full turn ran, and the change adds a project. If you did not \
     make this change, take it out of the file. Then run efr config reload."
)]
#[case::both_files(
    &["permissions.rules", HELD_PROJECTS],
    "config.toml and projects.toml changed while a full turn ran: the change of config.toml \
     loosens permissions.rules, and the change of projects.toml adds a project. If you did not \
     make these changes, take them out of the files. Then run efr config reload."
)]
fn the_sentence_of_a_hold_names_the_file_that_changed(
    #[case] loosens: &[&str],
    #[case] want: &str,
) {
    let held = HeldConfig { loosens: loosens.iter().map(|key| (*key).to_owned()).collect() };
    assert_eq!(held.sentence(), want);
}

#[test]
fn a_provider_from_before_logins_by_key_is_inactive_with_no_login_kind() {
    let old = json!({ "provider": "openai", "logged_in": true });
    let status: ProviderStatus = serde_json::from_value(old.clone()).unwrap();
    assert!(!status.active);
    assert_eq!(status.login, None);
    assert_eq!(status.key_hint, None);
    assert_eq!(status.key_refused_at, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
}

#[test]
fn a_refused_key_is_the_time_of_the_refusal_and_a_working_key_writes_none() {
    let refused = json!({
        "provider": "anthropic-api",
        "logged_in": true,
        "login": "api_key",
        "key_hint": "sk-ant-...a1b2",
        "key_refused_at": "2026-10-09T12:03:00Z",
    });
    let status: ProviderStatus = serde_json::from_value(refused.clone()).unwrap();
    assert_eq!(status.key_refused_at, Some("2026-10-09T12:03:00Z".parse().unwrap()));
    assert_eq!(serde_json::to_value(&status).unwrap(), refused);

    let working = ProviderStatus { key_refused_at: None, ..status };
    let value = serde_json::to_value(&working).unwrap();
    assert_eq!(value.get("key_refused_at"), None, "a key that works writes no member");
}

#[test]
fn a_logout_answer_from_before_the_active_flag_is_not_active() {
    let old = json!({ "provider": "openai-api", "logged_out": true });
    let result: AdminLogoutResult = serde_json::from_value(old.clone()).unwrap();
    assert!(!result.active);
    assert_eq!(serde_json::to_value(&result).unwrap(), old, "nothing new is written");
    let active = AdminLogoutResult { active: true, ..result };
    assert_eq!(
        serde_json::to_value(&active).unwrap(),
        json!({ "provider": "openai-api", "logged_out": true, "active": true })
    );
}

#[test]
fn catalog_origins_are_snake_case_names_on_the_wire() {
    let names: Vec<_> = [
        CatalogOrigin::Backend,
        CatalogOrigin::Cache,
        CatalogOrigin::Builtin,
        CatalogOrigin::Missing,
    ]
    .iter()
    .map(|origin| serde_json::to_value(origin).unwrap())
    .collect();
    assert_eq!(names, [json!("backend"), json!("cache"), json!("builtin"), json!("missing")]);
}

#[test]
fn a_catalog_status_from_before_the_provider_parses_without_it() {
    let old = json!({ "origin": "builtin" });
    let status: CatalogStatus = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(status.provider, None);
    assert_eq!(serde_json::to_value(&status).unwrap(), old, "nothing new is written");
}

#[test]
fn login_kinds_are_snake_case_names_on_the_wire() {
    let names: Vec<_> = [LoginKind::Subscription, LoginKind::ApiKey]
        .iter()
        .map(|kind| serde_json::to_value(kind).unwrap())
        .collect();
    assert_eq!(names, [json!("subscription"), json!("api_key")]);
}

#[test]
fn root_sources_are_snake_case_names_on_the_wire() {
    let names: Vec<_> =
        [RootSource::DirVariable, RootSource::EfrHome, RootSource::Xdg, RootSource::RunUser]
            .iter()
            .map(|source| serde_json::to_value(source).unwrap())
            .collect();
    assert_eq!(names, [json!("dir_variable"), json!("efr_home"), json!("xdg"), json!("run_user")]);
}

#[test]
fn a_missing_plain_config_file_is_its_path_and_a_false_exists() {
    let config = ConfigStatus {
        path: "/home/me/.config/efr/config.toml".into(),
        exists: false,
        symlink_target: None,
        reload_error: None,
        restart_needed: Vec::new(),
        held: None,
    };
    let value = serde_json::to_value(&config).unwrap();
    assert_eq!(value, json!({ "path": "/home/me/.config/efr/config.toml", "exists": false }));
    let back: ConfigStatus = serde_json::from_value(value).unwrap();
    assert_eq!(back, config);
}

#[test]
fn a_config_status_needs_its_path_and_exists_flag() {
    assert!(serde_json::from_value::<ConfigStatus>(json!({ "exists": true })).is_err());
    assert!(serde_json::from_value::<ConfigStatus>(json!({ "path": "/c/config.toml" })).is_err());
}

#[test]
fn a_project_add_without_a_name_registers_the_path_itself() {
    let params: AdminProjectAdd = serde_json::from_value(json!({ "path": "/p/app" })).unwrap();
    assert_eq!(params, AdminProjectAdd { path: "/p/app".into(), name: None, git_root: false });
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "path": "/p/app" }));
}

#[test]
fn a_project_add_and_remove_need_a_path() {
    assert!(serde_json::from_value::<AdminProjectAdd>(json!({ "git_root": true })).is_err());
    assert!(serde_json::from_value::<AdminProjectRemove>(json!({})).is_err());
}

#[test]
fn a_project_rename_needs_a_path_and_a_name_and_finds_the_path_itself_by_default() {
    let params: AdminProjectRename =
        serde_json::from_value(json!({ "path": "/p/app", "name": "app" })).unwrap();
    let expected =
        AdminProjectRename { path: "/p/app".into(), name: "app".into(), git_root: false };
    assert_eq!(params, expected);
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "path": "/p/app", "name": "app" }));
    assert!(serde_json::from_value::<AdminProjectRename>(json!({ "path": "/p/app" })).is_err());
    assert!(serde_json::from_value::<AdminProjectRename>(json!({ "name": "app" })).is_err());
}

#[test]
fn a_project_without_a_name_is_its_id_and_root() {
    let project = ProjectInfo {
        id: "019a9b1c-3d00-7a10-8b20-000000000008".parse().unwrap(),
        root: "/etc/nixos".into(),
        name: None,
        icon: None,
    };
    let value = serde_json::to_value(&project).unwrap();
    assert_eq!(
        value,
        json!({ "id": "019a9b1c-3d00-7a10-8b20-000000000008", "root": "/etc/nixos" })
    );
    assert_eq!(serde_json::from_value::<ProjectInfo>(value).unwrap(), project);
}

#[test]
fn a_project_icon_needs_a_path_and_an_icon_of_none_takes_it_away() {
    let params: AdminProjectIcon =
        serde_json::from_value(json!({ "path": "/p/app", "icon": "🍳" })).unwrap();
    let expected =
        AdminProjectIcon { path: "/p/app".into(), icon: Some("🍳".into()), git_root: false };
    assert_eq!(params, expected);
    assert_eq!(serde_json::to_value(&params).unwrap(), json!({ "path": "/p/app", "icon": "🍳" }));
    let clear: AdminProjectIcon = serde_json::from_value(json!({ "path": "/p/app" })).unwrap();
    assert_eq!(clear.icon, None);
    assert_eq!(serde_json::to_value(&clear).unwrap(), json!({ "path": "/p/app" }));
    assert!(serde_json::from_value::<AdminProjectIcon>(json!({ "icon": "🍳" })).is_err());
}

#[test]
fn a_steer_from_before_if_late_parses_as_one_that_is_refused_when_late() {
    let old = json!({ "command_id": COMMAND, "conversation_id": CONVERSATION, "text": "also" });
    let steer: TurnSteer = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(steer.if_late, None);
    assert_eq!(serde_json::to_value(&steer).unwrap(), old, "no if_late is written");
}

#[test]
fn a_late_steer_that_queues_carries_what_a_prompt_carries() {
    let value = json!({
        "command_id": COMMAND,
        "conversation_id": CONVERSATION,
        "text": "also",
        "if_late": { "kind": "queue", "context": { "pwd": "/tmp" }, "settings": { "mode": "auto" } },
    });
    let steer: TurnSteer = serde_json::from_value(value.clone()).unwrap();
    let Some(LateSteer::Queue { context, last_command, recent_commands, settings }) =
        &steer.if_late
    else {
        panic!("{steer:?}");
    };
    assert_eq!(context.as_ref().map(|context| context.pwd.as_path()), Some("/tmp".as_ref()));
    assert_eq!(*last_command, None);
    assert!(recent_commands.is_empty());
    assert_eq!(settings.mode, Some(Mode::Auto));
    assert_eq!(serde_json::to_value(&steer).unwrap(), value);
    let bare: LateSteer = serde_json::from_value(json!({ "kind": "queue" })).unwrap();
    assert_eq!(
        bare,
        LateSteer::Queue {
            context: None,
            last_command: None,
            recent_commands: Vec::new(),
            settings: TurnSettings::default(),
        }
    );
}

#[test]
fn a_late_steer_hides_the_last_command_from_debug() {
    let late = LateSteer::Queue {
        context: Some(ShellContext::new("/tmp")),
        last_command: Some("export TOKEN=hunter2".to_owned()),
        recent_commands: vec![RecentCommand::new("export KEY=sw0rdfish")],
        settings: TurnSettings::default(),
    };
    let text = format!("{late:?}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!text.contains("sw0rdfish"), "{text}");
    assert!(text.contains("/tmp"), "{text}");
}

#[test]
fn a_steer_result_says_queued_only_when_the_steer_became_a_prompt() {
    let old = json!({ "turn_id": TURN, "seq": 45 });
    let result: TurnSteerResult = serde_json::from_value(old.clone()).unwrap();
    assert!(!result.queued);
    assert_eq!(serde_json::to_value(&result).unwrap(), old, "no queued flag is written");
    let queued = TurnSteerResult { queued: true, ..result };
    assert_eq!(serde_json::to_value(&queued).unwrap()["queued"], json!(true));
}

#[test]
fn an_interrupt_from_before_esc_resends_and_withdraws_nothing() {
    let old = json!({ "command_id": COMMAND, "conversation_id": CONVERSATION, "turn_id": TURN });
    let interrupt: TurnInterrupt = serde_json::from_value(old.clone()).unwrap();
    assert!(interrupt.resend_steers.is_empty());
    assert_eq!(interrupt.resend_as, None);
    assert!(interrupt.withdraw_steers.is_empty());
    assert!(interrupt.withdraw.is_empty());
    assert_eq!(serde_json::to_value(&interrupt).unwrap(), old, "no empty lists are written");
    let old_result = json!({ "turn_id": TURN, "seq": 44 });
    let result: TurnInterruptResult = serde_json::from_value(old_result.clone()).unwrap();
    assert_eq!(result.resent, None);
    assert!(result.withdrawn.is_empty());
    assert!(result.withdrawn_steers.is_empty());
    assert_eq!(serde_json::to_value(&result).unwrap(), old_result);
}

#[test]
fn a_withdraw_names_its_target_by_kind() {
    let by_tty = json!({
        "command_id": COMMAND,
        "conversation_id": CONVERSATION,
        "target": { "kind": "newest_from_tty", "tty": "/dev/pts/3" },
    });
    let withdraw: PromptWithdraw = serde_json::from_value(by_tty.clone()).unwrap();
    assert_eq!(withdraw.target, WithdrawTarget::NewestFromTty { tty: "/dev/pts/3".to_owned() });
    assert_eq!(serde_json::to_value(&withdraw).unwrap(), by_tty);
    let no_target = json!({ "command_id": COMMAND, "conversation_id": CONVERSATION });
    assert!(serde_json::from_value::<PromptWithdraw>(no_target).is_err());
    let unknown = json!({
        "command_id": COMMAND,
        "conversation_id": CONVERSATION,
        "target": { "kind": "oldest" },
    });
    assert!(serde_json::from_value::<PromptWithdraw>(unknown).is_err());
}

#[test]
fn a_prompt_from_a_client_older_than_recent_commands_has_none() {
    let value = json!({ "command_id": COMMAND, "text": "why", "last_command": "make" });
    let prompt: PromptSend = serde_json::from_value(value.clone()).unwrap();
    assert!(prompt.recent_commands.is_empty());
    assert_eq!(serde_json::to_value(&prompt).unwrap(), value);
}

#[test]
fn a_recent_command_reads_with_only_its_command_and_shows_it_in_debug_by_length() {
    let recent: RecentCommand =
        serde_json::from_value(json!({ "command": "export TOKEN=hunter2" })).unwrap();
    assert_eq!(recent, RecentCommand::new("export TOKEN=hunter2"));
    let full: RecentCommand = serde_json::from_value(json!({
        "command": "make",
        "status": 2,
        "cwd": "/src",
        "ended_at": "2026-10-20T10:00:00Z",
        "duration_ms": 1500,
    }))
    .unwrap();
    assert_eq!((full.status, full.duration_ms), (Some(2), Some(1500)));
    let text = format!("{recent:?}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(text.contains("<20 bytes>"), "{text}");
}

#[test]
fn a_free_hidden_shell_is_an_empty_status_and_a_busy_one_round_trips() {
    let free: ShellStatusResult = serde_json::from_value(json!({})).unwrap();
    assert_eq!(free, ShellStatusResult { busy: None, call: None });
    assert_eq!(serde_json::to_value(&free).unwrap(), json!({}));
    let busy = json!({
        "busy": {
            "call_id": TURN,
            "command": "make",
            "since": "2026-10-21T10:00:00Z",
            "contained": true,
            "input": "none",
        }
    });
    let read: ShellStatusResult = serde_json::from_value(busy.clone()).unwrap();
    let shell: BusyShell = read.busy.clone().unwrap();
    assert!(!shell.looks_secret);
    assert_eq!(shell.prompt, "");
    assert_eq!(shell.approved_by, None);
    assert_eq!(serde_json::to_value(&read).unwrap(), busy, "empty members stay off the wire");
    let mut with = busy;
    with["busy"]["approved_by"] = json!("reviewer");
    with["busy"]["input"] = json!("visible");
    with["busy"]["prompt"] = json!("Continue? [Y/n]");
    let read: ShellStatusResult = serde_json::from_value(with.clone()).unwrap();
    let shell = read.busy.clone().unwrap();
    assert_eq!(shell.approved_by, Some(ApprovedBy::Reviewer));
    assert_eq!(shell.input, InputWait::Visible);
    assert_eq!(serde_json::to_value(&read).unwrap(), with);
}

#[test]
fn a_call_of_the_turn_in_the_hidden_shell_round_trips() {
    let wire = json!({
        "call": { "call_id": TURN, "command": "read -r name", "since": "2026-10-21T10:00:00Z" }
    });
    let read: ShellStatusResult = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(read.busy, None);
    assert_eq!(read.call.as_ref().map(|call| call.command.as_str()), Some("read -r name"));
    assert_eq!(serde_json::to_value(&read).unwrap(), wire);
}

#[test]
fn a_move_answers_moved_or_a_preview_and_reads_a_newer_kind_as_unknown() {
    let moved = json!({ "kind": "moved", "job_id": "j3" });
    let read: CallBackgroundResult = serde_json::from_value(moved.clone()).unwrap();
    assert_eq!(read, CallBackgroundResult::Moved { job_id: JobId::nth(3) });
    assert_eq!(serde_json::to_value(&read).unwrap(), moved);
    let preview = json!({
        "kind": "preview",
        "token": 7,
        "command": "rsync -a src/ host:dst/",
        "max_minutes": 60,
    });
    let read: CallBackgroundResult = serde_json::from_value(preview.clone()).unwrap();
    let CallBackgroundResult::Preview { token, max_minutes, exits, .. } = &read else {
        panic!("a preview: {read:?}");
    };
    assert_eq!((*token, *max_minutes), (7, 60));
    assert!(exits.is_empty());
    assert_eq!(serde_json::to_value(&read).unwrap(), preview, "no exits stay off the wire");
    let later: CallBackgroundResult =
        serde_json::from_value(json!({ "kind": "queued", "after": 3 })).unwrap();
    assert_eq!(later, CallBackgroundResult::Unknown);
}

#[test]
fn a_search_kind_or_partial_reason_unknown_to_an_old_client_reads_as_unknown() {
    let kind: SearchKind = serde_json::from_value(json!("file")).unwrap();
    assert_eq!(kind, SearchKind::Unknown);
    let partial: SearchPartial = serde_json::from_value(json!("memory_cap")).unwrap();
    assert_eq!(partial, SearchPartial::Unknown);
    let result = json!({
        "rows": [],
        "hits": [{
            "kind": "summary",
            "seq": 7,
            "at": "2026-10-21T10:00:00Z",
            "history_cursor": "s:8",
            "lines": [{ "text": "a line" }]
        }],
        "partial": "lane_cap"
    });
    let read: ConversationSearchResult = serde_json::from_value(result).unwrap();
    assert_eq!(read.partial, Some(SearchPartial::Unknown));
    assert_eq!(read.hits[0].kind, SearchKind::Unknown);
    assert_eq!(read.hits[0].turn_id, None);
    assert_eq!(read.hits[0].lines[0].ranges, Vec::<TextRange>::new());
}

#[test]
fn a_search_result_with_only_its_rows_reads_and_writes_back_the_same() {
    let empty = json!({ "rows": [] });
    let read: ConversationsSearchResult = serde_json::from_value(empty.clone()).unwrap();
    assert_eq!(read, ConversationsSearchResult::default());
    assert_eq!(serde_json::to_value(&read).unwrap(), empty, "empty members stay off the wire");
    let one = json!({ "hits": [] });
    let read: ConversationSearchResult = serde_json::from_value(one.clone()).unwrap();
    assert_eq!(read, ConversationSearchResult::default());
    assert_eq!(serde_json::to_value(&read).unwrap(), one);
    let range: TextRange = serde_json::from_value(json!({ "start": 3, "end": 9 })).unwrap();
    assert_eq!(range, TextRange { start: 3, end: 9 });
}

#[rstest]
#[case::the_form_of_the_docs("ExponentPushToken[xxxxxxxxxxxxxxxxxxxxxx]", true)]
#[case::one_character("ExponentPushToken[a]", true)]
#[case::the_longest_inside(&format!("ExponentPushToken[{}]", "x".repeat(128)), true)]
#[case::no_prefix("xxxxxxxxxxxxxxxxxxxxxx", false)]
#[case::no_closing_bracket("ExponentPushToken[xxxxxxxx", false)]
#[case::an_empty_inside("ExponentPushToken[]", false)]
#[case::one_character_too_many(&format!("ExponentPushToken[{}]", "x".repeat(129)), false)]
#[case::a_blank("ExponentPushToken[xx xx]", false)]
#[case::a_bracket_inside("ExponentPushToken[x]x]", false)]
#[case::a_raw_apns_token(&"a1".repeat(32), false)]
#[case::not_ascii("ExponentPushToken[é]", false)]
fn a_push_token_must_have_the_form_of_expo(#[case] token: &str, #[case] want: bool) {
    assert_eq!(is_expo_push_token(token), want, "{token}");
}

#[test]
fn a_push_token_never_shows_in_debug_output_and_its_absence_turns_push_off() {
    let set = DevicePushSet { token: Some(SecretText::new("ExponentPushToken[s3cr3t]")) };
    assert!(!format!("{set:?}").contains("s3cr3t"));
    assert_eq!(serde_json::to_value(DevicePushSet::default()).unwrap(), json!({}));
}

#[test]
fn a_push_test_result_that_this_build_does_not_know_reads_as_unknown() {
    let result: PushTestResult = serde_json::from_value(json!("queued")).unwrap();
    assert_eq!(result, PushTestResult::Unknown);
}

#[test]
fn a_prompt_with_uploads_names_them_and_a_prompt_without_writes_no_member() {
    let upload: UploadId =
        serde_json::from_value(json!("019a9b1c-3d00-7a10-8b20-00000000000a")).unwrap();
    let wire = json!({ "command_id": COMMAND, "text": "what is this", "attachments": [upload] });
    let prompt: PromptSend = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(prompt.attachments, [upload]);
    assert_eq!(serde_json::to_value(&prompt).unwrap(), wire);
    let old: PromptSend =
        serde_json::from_value(json!({ "command_id": COMMAND, "text": "why" })).unwrap();
    assert!(old.attachments.is_empty());
    assert!(serde_json::to_value(&old).unwrap().get("attachments").is_none());
}
