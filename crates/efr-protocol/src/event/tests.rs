use std::str::FromStr;

use jiff::Timestamp;
use pretty_assertions::assert_eq;
use serde::Deserialize as _;
use serde_json::{Map, Value, json};

use crate::{
    AlwaysSaved, ApprovalDecision, ApprovedBy, BlockReason, Blocked, BusKind, BusRefusal, CallId,
    CommandId, Compaction, ConversationId, EffectiveSettings, ErrorBody, ErrorCode, Event,
    EventEnvelope, HeldReason, InputWait, JobId, JobState, Mode, NotSavedReason, NoticeKind,
    Origin, OverriddenSettings, PromptSend, PtyId, RecentCommand, Scope, Seq, ShellCommandEnd,
    ShellContext, SnapshotPhase, StopReason, TurnId, TurnSettings, TurnStop, UndoId, Usage,
};

const TURN: &str = "01928c4e-7a3b-7c1d-8e2f-000000000001";
const CONVERSATION: &str = "01928c4e-7a3b-7c1d-8e2f-000000000002";
const PTY: &str = "01928c4e-7a3b-7c1d-8e2f-000000000003";
const CALL: &str = "01928c4e-7a3b-7c1d-8e2f-000000000004";

fn turn() -> TurnId {
    TurnId::from_str(TURN).unwrap()
}

#[test]
fn a_known_event_is_one_object_tagged_by_kind() {
    let event = Event::TurnStarted {
        turn_id: turn(),
        cwd: "/etc".into(),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    };
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({ "kind": "turn_started", "turn_id": TURN, "cwd": "/etc", "scope": { "kind": "machine" } })
    );
}

/// A `prompt.send` whose last command holds a secret, decoded from the wire the way the
/// daemon receives it, with a copy of the command inside the context as an older client
/// might put it.
fn prompt_with_a_secret() -> PromptSend {
    serde_json::from_value(json!({
        "command_id": "01928c4e-7a3b-7c1d-8e2f-000000000004",
        "text": "why did that fail",
        "context": {
            "pwd": "/srv",
            "tty": "/dev/pts/3",
            "last_status": 1,
            "last_command": "export TOKEN=hunter2",
            "recent_commands": [{ "command": "export KEY=sw0rdfish" }],
        },
        "last_command": "export TOKEN=hunter2",
        "recent_commands": [{ "command": "export KEY=sw0rdfish", "status": 0 }],
    }))
    .unwrap()
}

#[test]
fn a_prompt_queued_event_never_contains_the_last_command() {
    let prompt = prompt_with_a_secret();
    assert_eq!(prompt.last_command.as_deref(), Some("export TOKEN=hunter2"));
    assert_eq!(
        prompt.recent_commands,
        [RecentCommand { status: Some(0), ..RecentCommand::new("export KEY=sw0rdfish") }]
    );
    let event = Event::PromptQueued {
        turn_id: turn(),
        command_id: prompt.command_id,
        text: prompt.text.clone(),
        origin: Origin::Shell,
        context: prompt.context.clone(),
        settings: prompt.settings.clone(),
        steers: Vec::new(),
        attachments: Vec::new(),
    };
    let envelope = EventEnvelope {
        seq: Seq::new(1),
        conversation_id: Some(ConversationId::from_str(CONVERSATION).unwrap()),
        at: Timestamp::UNIX_EPOCH,
        event: event.clone(),
    };
    for text in [
        serde_json::to_string(&event).unwrap(),
        serde_json::to_string(&envelope).unwrap(),
        format!("{event:?}"),
    ] {
        assert!(!text.contains("hunter2"), "{text}");
        assert!(!text.contains("last_command"), "{text}");
        assert!(!text.contains("sw0rdfish"), "{text}");
        assert!(!text.contains("recent_commands"), "{text}");
    }
    assert_eq!(
        serde_json::to_value(&event).unwrap()["context"],
        json!({ "pwd": "/srv", "tty": "/dev/pts/3", "last_status": 1 })
    );
}

#[test]
fn the_debug_output_of_a_prompt_leaves_out_the_last_command() {
    let prompt = prompt_with_a_secret();
    let text = format!("{prompt:?}");
    assert!(!text.contains("hunter2"), "{text}");
    assert!(!text.contains("sw0rdfish"), "{text}");
    assert!(text.contains("why did that fail"), "{text}");
}

#[test]
fn the_last_command_of_a_prompt_is_a_member_of_the_params_not_of_the_context() {
    let prompt = PromptSend {
        command_id: CommandId::from_str("01928c4e-7a3b-7c1d-8e2f-000000000004").unwrap(),
        conversation_id: None,
        new_conversation: false,
        text: "why".to_owned(),
        context: Some(ShellContext::new("/srv")),
        last_command: Some("make".to_owned()),
        recent_commands: vec![RecentCommand::new("make clean")],
        settings: TurnSettings::default(),
        attachments: Vec::new(),
    };
    let value = serde_json::to_value(&prompt).unwrap();
    assert_eq!(value["last_command"], json!("make"));
    assert_eq!(value["recent_commands"], json!([{ "command": "make clean" }]));
    assert_eq!(value["context"], json!({ "pwd": "/srv" }));
    let back: PromptSend = serde_json::from_value(value).unwrap();
    assert_eq!(back, prompt);
}

#[test]
fn a_prompt_queued_event_from_before_turn_settings_still_parses_without_settings() {
    let old = json!({
        "kind": "prompt_queued",
        "turn_id": TURN,
        "command_id": "01928c4e-7a3b-7c1d-8e2f-000000000004",
        "text": "why",
        "origin": "shell",
    });
    let event: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::PromptQueued { settings, steers, attachments, .. } = &event else {
        panic!("{event:?}");
    };
    assert!(settings.is_empty());
    assert!(steers.is_empty());
    assert!(attachments.is_empty());
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        old,
        "no settings, steers or attachments are written"
    );
}

#[test]
fn a_prompt_queued_event_keeps_the_settings_the_prompt_asked_for() {
    let settings = TurnSettings {
        mode: Some(Mode::Auto),
        model: Some("gpt-5.4".to_owned()),
        provider: None,
        effort: Some("high".to_owned()),
        default_mode: false,
    };
    let event = Event::PromptQueued {
        turn_id: turn(),
        command_id: CommandId::from_str("01928c4e-7a3b-7c1d-8e2f-000000000004").unwrap(),
        text: "why".to_owned(),
        origin: Origin::Shell,
        context: None,
        settings: settings.clone(),
        steers: Vec::new(),
        attachments: Vec::new(),
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(value["settings"], json!({ "mode": "auto", "model": "gpt-5.4", "effort": "high" }));
    let back: Event = serde_json::from_value(value).unwrap();
    assert_eq!(back, event);
}

#[test]
fn a_turn_started_event_from_before_turn_settings_parses_without_settings() {
    let old = json!({ "kind": "turn_started", "turn_id": TURN, "cwd": "/etc", "scope": { "kind": "machine" } });
    let event: Event = serde_json::from_value(old.clone()).unwrap();
    assert!(matches!(&event, Event::TurnStarted { settings: None, .. }), "{event:?}");
    assert_eq!(serde_json::to_value(&event).unwrap(), old);
}

#[test]
fn a_turn_started_event_records_the_settings_the_turn_runs_with() {
    let settings = EffectiveSettings {
        mode: Mode::Cautious,
        model: "gpt-5.5".to_owned(),
        effort: Some("medium".to_owned()),
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings { effort: true, ..OverriddenSettings::default() },
        fallback: None,
        default_effort: None,
        mode_pick: None,
    };
    let event = Event::TurnStarted {
        turn_id: turn(),
        cwd: "/etc".into(),
        scope: Scope::Machine,
        settings: Some(settings),
        unread_attachments: Vec::new(),
    };
    let value = serde_json::to_value(&event).unwrap();
    assert_eq!(
        value["settings"],
        json!({
            "mode": "cautious",
            "model": "gpt-5.5",
            "effort": "medium",
            "overridden": { "effort": true },
        })
    );
    let back: Event = serde_json::from_value(value).unwrap();
    assert_eq!(back, event);
}

#[test]
fn a_turn_started_event_with_malformed_settings_is_an_error_not_unknown() {
    let bad = json!({
        "kind": "turn_started",
        "turn_id": TURN,
        "cwd": "/etc",
        "scope": { "kind": "machine" },
        "settings": { "mode": "yolo", "model": "gpt-5.5" },
    });
    assert!(serde_json::from_value::<Event>(bad).is_err());
}

#[test]
fn a_known_event_reads_back_as_itself() {
    let event = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "the provider stream broke"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    let back: Event = serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
    assert_eq!(back, event);
}

#[test]
fn an_unknown_kind_decodes_as_unknown_with_the_other_members() {
    let event: Event =
        serde_json::from_value(json!({ "kind": "device_enrolled", "label": "phone", "n": 1 }))
            .unwrap();
    let mut payload = Map::new();
    payload.insert("label".to_owned(), json!("phone"));
    payload.insert("n".to_owned(), json!(1));
    assert_eq!(event, Event::Unknown { kind: "device_enrolled".to_owned(), payload });
}

#[test]
fn an_unknown_event_encodes_back_to_the_same_bytes() {
    let text = r#"{"kind":"device_enrolled","label":"phone","nested":{"a":[1,2]}}"#;
    let event: Event = serde_json::from_str(text).unwrap();
    assert_eq!(serde_json::to_string(&event).unwrap(), text);
}

#[test]
fn the_literal_kind_unknown_is_not_a_variant_name() {
    let event: Event = serde_json::from_value(json!({ "kind": "unknown" })).unwrap();
    assert_eq!(event, Event::Unknown { kind: "unknown".to_owned(), payload: Map::new() });
}

#[test]
fn a_known_kind_with_a_malformed_body_is_an_error_not_unknown() {
    let missing_field = json!({ "kind": "turn_started", "cwd": "/etc" });
    assert!(serde_json::from_value::<Event>(missing_field).is_err());
    let wrong_type = json!({ "kind": "prompt_held", "turn_id": 7 });
    assert!(serde_json::from_value::<Event>(wrong_type).is_err());
}

#[test]
fn deserializing_through_the_trait_path_keeps_the_passthrough() {
    // A path call such as `Event::deserialize(..)` must reach the same code as
    // `serde_json::from_value`; an inherent `deserialize` would shadow the trait.
    let mut deserializer = serde_json::Deserializer::from_str(r#"{"kind":"device_enrolled"}"#);
    let event = <Event as serde::Deserialize>::deserialize(&mut deserializer).unwrap();
    let mut deserializer = serde_json::Deserializer::from_str(r#"{"kind":"device_enrolled"}"#);
    let by_path = Event::deserialize(&mut deserializer).unwrap();
    assert_eq!(by_path, event);
    assert_eq!(event.kind(), "device_enrolled");
}

#[test]
fn an_event_without_a_string_kind_is_an_error() {
    assert!(serde_json::from_value::<Event>(json!({ "turn_id": TURN })).is_err());
    assert!(serde_json::from_value::<Event>(json!({ "kind": 5 })).is_err());
    assert!(serde_json::from_value::<Event>(json!(["turn_started"])).is_err());
}

#[test]
fn a_hand_built_unknown_payload_never_writes_kind_twice() {
    let mut payload = Map::new();
    payload.insert("kind".to_owned(), json!("other"));
    payload.insert("x".to_owned(), json!(1));
    let event = Event::Unknown { kind: "future".to_owned(), payload };
    assert_eq!(serde_json::to_string(&event).unwrap(), r#"{"kind":"future","x":1}"#);
}

#[test]
fn kind_is_the_wire_tag() {
    let known = Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Phone };
    assert_eq!(known.kind(), "turn_interrupt_requested");
    let tag = serde_json::to_value(&known).unwrap()["kind"].clone();
    assert_eq!(tag, Value::from(known.kind()));

    let unknown = Event::Unknown { kind: "device_enrolled".to_owned(), payload: Map::new() };
    assert_eq!(unknown.kind(), "device_enrolled");
}

#[test]
fn turn_id_names_the_turn_of_turn_events_only() {
    assert_eq!(Event::TurnCancelled { turn_id: turn() }.turn_id(), Some(turn()));
    let shell = Event::ShellExited { pty_id: PtyId::from_str(PTY).unwrap(), exit_code: Some(0) };
    assert_eq!(shell.turn_id(), None);
    assert_eq!(Event::LoginCompleted { provider: "openai".to_owned() }.turn_id(), None);
    assert_eq!(Event::LogoutCompleted { provider: "openai-api".to_owned() }.turn_id(), None);
}

/// An undo runs between turns, so a view that follows a turn never takes it as an
/// event of the undone turn; the snapshot of a turn belongs to that turn.
#[test]
fn undo_applied_has_no_turn_id() {
    let undo = Event::UndoApplied {
        conversation_id: ConversationId::from_str(CONVERSATION).unwrap(),
        undone_turn_id: turn(),
        undo_id: UndoId::from_str(TURN).unwrap(),
        redo: false,
        origin: Origin::Cli,
        restored: 2,
        trashed: 1,
        deleted: 0,
        conflicts: 0,
        not_covered: 0,
        refs: Vec::new(),
        trash: None,
        stopped: false,
    };
    assert_eq!(undo.turn_id(), None);
    let snapshot = Event::SnapshotTaken {
        turn_id: turn(),
        root: "eggfriedrice.code".to_owned(),
        phase: SnapshotPhase::Pre,
        commit: "4b825dc642cb6eb9a060e54bf8d69288fbee4904".to_owned(),
        files: 3,
        skipped: 0,
        ms: 12,
    };
    assert_eq!(snapshot.turn_id(), Some(turn()));
}

#[test]
fn a_thought_has_its_turn_id_and_leaves_out_what_it_has_not() {
    let thought = Event::ThoughtEnded { turn_id: turn(), title: None, words: None, secs: 2 };
    assert_eq!(thought.turn_id(), Some(turn()));
    let json = serde_json::to_value(&thought).unwrap();
    assert_eq!(
        json,
        json!({ "kind": "thought_ended", "turn_id": TURN, "secs": 2 }),
        "a phase with no title and no words carries neither member"
    );
    assert_eq!(serde_json::from_value::<Event>(json).unwrap(), thought);
}

#[test]
fn job_notice_has_its_turn_id() {
    let notice = Event::JobNotice {
        conversation_id: ConversationId::from_str(CONVERSATION).unwrap(),
        turn_id: turn(),
        job_id: JobId::nth(3),
        notice_kind: NoticeKind::Exited,
        woke: true,
        source_seq: Seq::new(40),
        not_user_input: true,
        text: "<job id=\"j3\" state=\"exited\" exit=\"0\" command=\"make\">\n</job>".to_owned(),
        facts: None,
    };
    assert_eq!(notice.turn_id(), Some(turn()));
    assert_eq!(notice.kind(), "job_notice");
    let wire = serde_json::to_value(&notice).unwrap();
    assert_eq!(wire["kind"], json!("job_notice"));
    assert_eq!(wire["notice_kind"], json!("exited"));
    assert_eq!(wire["not_user_input"], json!(true));
}

#[test]
fn job_ended_has_no_turn_id() {
    let ended = Event::JobEnded {
        job_id: JobId::nth(2),
        state: JobState::Exited,
        exit_code: Some(0),
        stopped_by: None,
        output_bytes: 12,
        ran_secs: 3,
        tail: "done\n".to_owned(),
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: Vec::new(),
        quarantined: false,
        survivors: Vec::new(),
        launcher_lost: false,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
        command: None,
    };
    assert_eq!(ended.turn_id(), None);
    assert_eq!(
        serde_json::to_value(&ended).unwrap(),
        json!({
            "kind": "job_ended", "job_id": "j2", "state": "exited", "exit_code": 0,
            "output_bytes": 12, "ran_secs": 3, "tail": "done\n"
        })
    );
    let matched = Event::JobWatchMatched {
        job_id: JobId::nth(2),
        line: "error".to_owned(),
        more: Vec::new(),
        dropped: 0,
        wakes_left: 0,
        no_route: 0,
    };
    assert_eq!(matched.turn_id(), None);
    assert_eq!(
        serde_json::to_value(&matched).unwrap(),
        json!({ "kind": "job_watch_matched", "job_id": "j2", "line": "error", "wakes_left": 0 }),
        "a batch of one line writes no new member"
    );
    let held = Event::JobNoticeHeld {
        job_id: JobId::nth(2),
        source_seq: Seq::new(9),
        reason: HeldReason::NotAuto,
        limit: None,
        limit_of: None,
    };
    assert_eq!(held.turn_id(), None);
    assert_eq!(
        serde_json::to_value(&held).unwrap(),
        json!({ "kind": "job_notice_held", "job_id": "j2", "source_seq": 9, "reason": "not_auto" }),
        "a notice that no limit held writes no new member"
    );
    let refused = Event::JobRefused { job_id: JobId::nth(2), after_secs: 40, no_route: 5 };
    assert_eq!(refused.turn_id(), None);
    assert_eq!(
        serde_json::to_value(&refused).unwrap(),
        json!({ "kind": "job_refused", "job_id": "j2", "after_secs": 40, "no_route": 5 })
    );
    let later = json!({
        "kind": "job_ended", "job_id": "j2", "state": "paused", "output_bytes": 0, "tail": ""
    });
    let read: Event = serde_json::from_value(later).unwrap();
    assert!(matches!(read, Event::JobEnded { state: JobState::Unknown, .. }));
}

#[test]
fn job_ended_without_blocked_reads_empty() {
    let old = json!({
        "kind": "job_ended", "job_id": "j2", "state": "exited", "exit_code": 0,
        "output_bytes": 12, "ran_secs": 3, "tail": "done\n"
    });
    let read: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::JobEnded { blocked, blocked_more, .. } = &read else {
        panic!("not a job end: {read:?}");
    };
    assert!(blocked.is_empty());
    assert_eq!(*blocked_more, 0);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes neither");

    let mut with = old;
    with["blocked"] = json!([{ "host": "a.test", "port": 443, "reason": "upload_limit" }]);
    with["blocked_more"] = json!(2);
    let read: Event = serde_json::from_value(with.clone()).unwrap();
    let Event::JobEnded { blocked, blocked_more, .. } = &read else {
        panic!("not a job end: {read:?}");
    };
    assert_eq!(
        blocked.as_slice(),
        [Blocked {
            host: "a.test".to_owned(),
            port: 443,
            reason: BlockReason::UploadLimit,
            count: 1
        }]
    );
    assert_eq!(*blocked_more, 2);
    assert_eq!(serde_json::to_value(&read).unwrap(), with);
}

#[test]
fn a_logout_is_a_daemon_wide_event_with_the_provider_only() {
    let envelope: EventEnvelope = serde_json::from_value(json!({
        "seq": 3,
        "at": "2026-10-09T12:03:00Z",
        "event": { "kind": "logout_completed", "provider": "anthropic-api" },
    }))
    .unwrap();
    assert_eq!(envelope.conversation_id, None);
    assert_eq!(envelope.event, Event::LogoutCompleted { provider: "anthropic-api".to_owned() });
    assert_eq!(envelope.event.kind(), "logout_completed");
    let extra = json!({ "kind": "logout_completed", "provider": "openai-api", "key": "sk-x" });
    let event: Event = serde_json::from_value(extra).unwrap();
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({ "kind": "logout_completed", "provider": "openai-api" }),
        "the event has no member that could hold a key"
    );
}

#[test]
fn an_envelope_writes_its_time_as_rfc_3339_in_utc() {
    let envelope = EventEnvelope {
        seq: Seq::new(12),
        conversation_id: Some(ConversationId::from_str(CONVERSATION).unwrap()),
        at: Timestamp::from_str("2026-10-03T12:00:00.25Z").unwrap(),
        event: Event::TurnCancelled { turn_id: turn() },
    };
    assert_eq!(
        serde_json::to_value(&envelope).unwrap(),
        json!({
            "seq": 12,
            "conversation_id": CONVERSATION,
            "at": "2026-10-03T12:00:00.25Z",
            "event": { "kind": "turn_cancelled", "turn_id": TURN },
        })
    );
}

#[test]
fn an_envelope_reads_an_offset_time_and_writes_it_in_utc() {
    let envelope: EventEnvelope = serde_json::from_value(json!({
        "seq": 1,
        "at": "2026-10-03T14:00:00+02:00",
        "event": { "kind": "login_completed", "provider": "openai" },
    }))
    .unwrap();
    assert_eq!(envelope.conversation_id, None);
    assert_eq!(serde_json::to_value(&envelope).unwrap()["at"], json!("2026-10-03T12:00:00Z"));
}

fn input_changed(input: InputWait) -> Event {
    Event::ToolCallInputChanged {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        input,
        looks_secret: false,
    }
}

#[test]
fn an_input_change_names_the_call_and_what_it_waits_for() {
    let event = input_changed(InputWait::Hidden);
    assert_eq!(event.kind(), "tool_call_input_changed");
    assert_eq!(event.turn_id(), Some(turn()));
    assert_eq!(
        serde_json::to_value(&event).unwrap(),
        json!({ "kind": "tool_call_input_changed", "turn_id": TURN, "call_id": CALL, "input": "hidden" })
    );
}

#[test]
fn every_input_wait_is_a_snake_case_string_and_reads_back_as_itself() {
    for (input, wire) in
        [(InputWait::None, "none"), (InputWait::Visible, "visible"), (InputWait::Hidden, "hidden")]
    {
        assert_eq!(serde_json::to_value(input).unwrap(), json!(wire));
        let event = input_changed(input);
        let back: Event = serde_json::from_value(serde_json::to_value(&event).unwrap()).unwrap();
        assert_eq!(back, event);
    }
}

#[test]
fn a_wait_that_looks_secret_says_so_and_an_old_one_does_not() {
    let event = Event::ToolCallInputChanged {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        input: InputWait::Visible,
        looks_secret: true,
    };
    let wire = json!({
        "kind": "tool_call_input_changed",
        "turn_id": TURN,
        "call_id": CALL,
        "input": "visible",
        "looks_secret": true,
    });
    assert_eq!(serde_json::to_value(&event).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    // An event from before the flag reads as not secret.
    let old = json!({ "kind": "tool_call_input_changed", "turn_id": TURN, "call_id": CALL, "input": "visible" });
    assert_eq!(serde_json::from_value::<Event>(old).unwrap(), input_changed(InputWait::Visible));
}

#[test]
fn no_input_wait_is_the_default() {
    assert_eq!(InputWait::default(), InputWait::None);
}

#[test]
fn an_input_change_with_an_unknown_wait_is_an_error_not_unknown() {
    let event = json!({ "kind": "tool_call_input_changed", "turn_id": TURN, "call_id": CALL, "input": "loud" });
    assert!(serde_json::from_value::<Event>(event).is_err());
}

#[test]
fn a_call_that_takes_a_manual_input_says_so_and_an_old_one_does_not() {
    let started = |manual_input| Event::ToolCallStarted {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        tool: "shell".to_owned(),
        input: json!({ "command": "./deploy" }),
        manual_input,
        launch: None,
        freeform: false,
    };
    let wire = json!({
        "kind": "tool_call_started",
        "turn_id": TURN,
        "call_id": CALL,
        "tool": "shell",
        "input": { "command": "./deploy" },
        "manual_input": true,
    });
    assert_eq!(serde_json::to_value(started(true)).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), started(true));
    // An event from before the flag reads as a call that takes none, and a call that
    // takes none leaves the flag out.
    let old = json!({
        "kind": "tool_call_started",
        "turn_id": TURN,
        "call_id": CALL,
        "tool": "shell",
        "input": { "command": "./deploy" },
    });
    assert_eq!(serde_json::to_value(started(false)).unwrap(), old);
    assert_eq!(serde_json::from_value::<Event>(old).unwrap(), started(false));
}

#[test]
fn an_approval_of_a_call_that_may_wait_for_input_says_so_and_an_old_one_does_not() {
    let requested = |interactive| Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        summary: "shell: sudo pacman -Syu".to_owned(),
        diff_preview: None,
        interactive,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };
    let wire = json!({
        "kind": "approval_requested",
        "turn_id": TURN,
        "call_id": CALL,
        "summary": "shell: sudo pacman -Syu",
        "interactive": true,
    });
    assert_eq!(serde_json::to_value(requested(true)).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), requested(true));
    // An event from before the flag reads as a call that waits for nothing, and such a
    // call leaves the flag out.
    let old = json!({
        "kind": "approval_requested",
        "turn_id": TURN,
        "call_id": CALL,
        "summary": "shell: sudo pacman -Syu",
    });
    assert_eq!(serde_json::to_value(requested(false)).unwrap(), old);
    assert_eq!(serde_json::from_value::<Event>(old).unwrap(), requested(false));
}

#[test]
fn expires_in_secs_is_left_out_when_absent() {
    let requested = |expires_in_secs| Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        summary: "full mode still asks for this: delete of ~ (your home directory)".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs,
        local_only: false,
        reason: None,
    };
    let old = json!({
        "kind": "approval_requested",
        "turn_id": TURN,
        "call_id": CALL,
        "summary": "full mode still asks for this: delete of ~ (your home directory)",
    });
    assert_eq!(serde_json::to_value(requested(None)).unwrap(), old);
    assert_eq!(serde_json::from_value::<Event>(old.clone()).unwrap(), requested(None));
    let mut limited = old;
    limited["expires_in_secs"] = json!(120);
    assert_eq!(serde_json::to_value(requested(Some(120))).unwrap(), limited);
    assert_eq!(serde_json::from_value::<Event>(limited).unwrap(), requested(Some(120)));
}

#[test]
fn a_usage_says_its_cache_writes_and_an_old_one_reads_as_none() {
    let usage = Usage {
        cached_input_tokens: 9_000,
        cache_write_tokens: 2_500,
        cache_write_1h_tokens: 2_000,
        ..Usage::new(12_000, 300)
    };
    let wire = json!({
        "input_tokens": 12_000,
        "output_tokens": 300,
        "cached_input_tokens": 9_000,
        "cache_write_tokens": 2_500,
        "cache_write_1h_tokens": 2_000,
    });
    assert_eq!(serde_json::to_value(usage).unwrap(), wire);
    assert_eq!(serde_json::from_value::<Usage>(wire).unwrap(), usage);
    // A usage from before the cache writes reads as one without them, and such a usage
    // leaves them out.
    let old = json!({ "input_tokens": 12_000, "output_tokens": 300, "cached_input_tokens": 9_000 });
    let read: Usage = serde_json::from_value(old.clone()).unwrap();
    assert_eq!(read, Usage { cached_input_tokens: 9_000, ..Usage::new(12_000, 300) });
    assert_eq!(serde_json::to_value(read).unwrap(), old);
}

#[test]
fn a_compaction_keeps_its_fresh_block_and_an_old_one_reads_without_it() {
    let old = json!({
        "kind": "conversation_compacted",
        "compaction_id": "019a9b1c-3d00-7a10-8b20-00000000000b",
        "trigger": "manual",
        "model": "gpt-5.5",
        "window": 272_000,
        "limit": 206_720,
        "tokens_before": 231_000,
        "tokens_after": 24_000,
        "through_turn": TURN,
        "kept_turns": 1,
        "summary": "## Task and state\nNone.",
    });
    let Event::ConversationCompacted(read) = serde_json::from_value::<Event>(old.clone()).unwrap()
    else {
        panic!("a compaction");
    };
    assert_eq!(read.fresh, None, "a compaction from before the field has no fresh block");
    let event = Event::ConversationCompacted(read.clone());
    assert_eq!(serde_json::to_value(&event).unwrap(), old, "and writes none");

    let fresh = "<fresh-context>\n</fresh-context>";
    let stored = Event::ConversationCompacted(Compaction { fresh: Some(fresh.to_owned()), ..read });
    let wire = serde_json::to_value(&stored).unwrap();
    assert_eq!(wire["fresh"], fresh);
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), stored);
}

#[test]
fn turn_completed_without_stop_reads_as_before() {
    let old = json!({
        "kind": "turn_completed",
        "turn_id": TURN,
        "usage": { "input_tokens": 1_200, "output_tokens": 340 },
    });
    let read: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::TurnCompleted { stop, .. } = &read else {
        panic!("a completed turn");
    };
    assert_eq!(*stop, None, "a turn from before the field has no stop");
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes none");

    let stopped = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        context: None,
        changes: None,
        stop: Some(TurnStop { reason: StopReason::Refusal, empty: true }),
        undo: None,
    };
    let wire = serde_json::to_value(&stopped).unwrap();
    assert_eq!(wire["stop"], json!({ "reason": "refusal", "empty": true }));
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), stopped);
    let cut = TurnStop { reason: StopReason::MaxTokens, empty: false };
    assert_eq!(serde_json::to_value(cut).unwrap(), json!({ "reason": "max_tokens" }));
}

#[test]
fn home_file_changed_without_real_reads_as_before() {
    let old = json!({
        "kind": "home_file_changed",
        "turn_id": TURN,
        "call_id": CALL,
        "path": "/home/me/.zshrc",
        "floor": true,
    });
    let read: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::HomeFileChanged { real, .. } = &read else {
        panic!("a changed home file");
    };
    assert_eq!(*real, None);
    assert_eq!(serde_json::to_value(&read).unwrap(), old, "and writes none");
}

#[test]
fn every_stop_reason_is_its_wire_name() {
    for reason in [
        StopReason::EndTurn,
        StopReason::MaxTokens,
        StopReason::Refusal,
        StopReason::ContentFilter,
        StopReason::PauseTurn,
    ] {
        let value = serde_json::to_value(reason).unwrap();
        assert_eq!(value, json!(reason.as_str()));
        assert_eq!(serde_json::from_value::<StopReason>(value).unwrap(), reason);
    }
}

#[test]
fn allow_always_is_one_snake_case_word() {
    let wire = serde_json::to_value(ApprovalDecision::AllowAlways).unwrap();
    assert_eq!(wire, json!("allow_always"));
    assert_eq!(
        serde_json::from_value::<ApprovalDecision>(wire).unwrap(),
        ApprovalDecision::AllowAlways
    );
}

#[test]
fn always_rule_saved_belongs_to_its_turn_and_reads_a_later_state_as_unknown() {
    let event = Event::AlwaysRuleSaved {
        turn_id: turn(),
        call_id: CallId::from_str(CALL).unwrap(),
        outcome: AlwaysSaved::NotSaved { reason: NotSavedReason::Changed },
    };
    assert_eq!(event.turn_id(), Some(turn()));
    assert_eq!(event.kind(), "always_rule_saved");
    let wire = serde_json::to_value(&event).unwrap();
    assert_eq!(wire["outcome"], json!({ "kind": "not_saved", "reason": "changed" }));
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), event);
    let later: AlwaysSaved =
        serde_json::from_value(json!({ "kind": "queued", "after": 3 })).unwrap();
    assert_eq!(later, AlwaysSaved::Unknown);
    let reason: AlwaysSaved =
        serde_json::from_value(json!({ "kind": "not_saved", "reason": "disk_full" })).unwrap();
    assert_eq!(reason, AlwaysSaved::NotSaved { reason: NotSavedReason::Unknown });
}

#[test]
fn job_ended_without_bus_refusals_reads_as_before() {
    let old = json!({
        "kind": "job_ended",
        "job_id": "j3",
        "state": "exited",
        "exit_code": 0,
        "output_bytes": 12,
        "ran_secs": 4,
        "tail": "ok\n",
    });
    let event: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::JobEnded { bus_refused, bus_refused_more, .. } = &event else {
        panic!("not a job_ended event: {event:?}");
    };
    assert!(bus_refused.is_empty());
    assert_eq!(*bus_refused_more, 0);
    assert_eq!(serde_json::to_value(&event).unwrap(), old, "empty members stay off the wire");
    let mut with = serde_json::to_value(&event).unwrap();
    with["bus_refused"] = json!([{
        "bus": "system",
        "name": "org.freedesktop.systemd1",
        "member": "org.freedesktop.systemd1.Manager.StartUnit",
        "path": "/org/freedesktop/systemd1",
    }]);
    with["bus_refused_more"] = json!(2);
    let read: Event = serde_json::from_value(with.clone()).unwrap();
    let Event::JobEnded { bus_refused, bus_refused_more, .. } = &read else {
        panic!("not a job_ended event: {read:?}");
    };
    assert_eq!(*bus_refused_more, 2);
    assert_eq!(
        bus_refused,
        &[BusRefusal {
            bus: BusKind::System,
            name: "org.freedesktop.systemd1".into(),
            member: "org.freedesktop.systemd1.Manager.StartUnit".into(),
            path: "/org/freedesktop/systemd1".into(),
            count: 1,
        }]
    );
    assert_eq!(serde_json::to_value(&read).unwrap(), with, "a count of 1 stays off the wire");
}

#[test]
fn a_tool_call_from_before_left_running_reads_as_one_that_ended() {
    let old = json!({
        "kind": "tool_call_completed",
        "turn_id": TURN,
        "call_id": CALL,
        "output": "ok\n",
        "truncated": false,
        "is_error": false,
    });
    let event: Event = serde_json::from_value(old.clone()).unwrap();
    let Event::ToolCallCompleted { left_running, .. } = &event else {
        panic!("not a tool_call_completed event: {event:?}");
    };
    assert!(!left_running);
    assert_eq!(serde_json::to_value(&event).unwrap(), old, "false stays off the wire");
    let mut with = old;
    with["left_running"] = json!(true);
    let read: Event = serde_json::from_value(with.clone()).unwrap();
    assert!(matches!(read, Event::ToolCallCompleted { left_running: true, .. }));
    assert_eq!(serde_json::to_value(&read).unwrap(), with);
}

#[test]
fn a_withheld_set_belongs_to_the_turn_that_recorded_it_or_to_none() {
    let wire =
        json!({ "kind": "attachments_withheld", "attachments": ["a1", "a4"], "reason": "budget" });
    let event: Event = serde_json::from_value(wire.clone()).unwrap();
    assert_eq!(event.turn_id(), None);
    assert_eq!(serde_json::to_value(&event).unwrap(), wire, "no turn stays off the wire");
    let mut with = wire;
    with["turn_id"] = json!(TURN);
    let read: Event = serde_json::from_value(with).unwrap();
    assert_eq!(read.turn_id(), Some(turn()));
}

#[test]
fn a_command_left_in_the_hidden_shell_belongs_to_no_turn() {
    let call = CallId::from_str(CALL).unwrap();
    let detached = Event::ShellCommandDetached {
        call_id: call,
        command: "git pull".to_owned(),
        since: Timestamp::from_str("2026-10-21T10:00:00Z").unwrap(),
        contained: true,
        input: InputWait::None,
        looks_secret: false,
        prompt: String::new(),
        approved_by: None,
    };
    let changed = Event::ShellCommandInputChanged {
        call_id: call,
        input: InputWait::Visible,
        contained: true,
        looks_secret: false,
        prompt: "Continue? [Y/n]".to_owned(),
    };
    let ended =
        Event::ShellCommandEnded { call_id: call, exit_code: None, how: ShellCommandEnd::Ended };
    for event in [&detached, &changed, &ended] {
        assert_eq!(event.turn_id(), None, "{event:?}");
    }
    // Empty members stay off the wire.
    assert_eq!(
        serde_json::to_value(&detached).unwrap(),
        json!({
            "kind": "shell_command_detached", "call_id": CALL, "command": "git pull",
            "since": "2026-10-21T10:00:00Z", "contained": true, "input": "none"
        })
    );
    assert_eq!(
        serde_json::to_value(&ended).unwrap(),
        json!({ "kind": "shell_command_ended", "call_id": CALL, "how": "ended" })
    );
    let wire = serde_json::to_value(&changed).unwrap();
    assert_eq!(serde_json::from_value::<Event>(wire).unwrap(), changed);
}

#[test]
fn a_later_end_or_approver_reads_as_unknown() {
    let ended: Event = serde_json::from_value(json!({
        "kind": "shell_command_ended", "call_id": CALL, "how": "suspended"
    }))
    .unwrap();
    assert!(matches!(ended, Event::ShellCommandEnded { how: ShellCommandEnd::Unknown, .. }));
    let by: ApprovedBy = serde_json::from_value(json!("a_peer")).unwrap();
    assert_eq!(by, ApprovedBy::Unknown);
    assert!(ApprovedBy::You.by_person());
    assert!(ApprovedBy::YourRule.by_person());
    for other in [ApprovedBy::Reviewer, ApprovedBy::FullMode, ApprovedBy::Unknown] {
        assert!(!other.by_person(), "{other:?}");
    }
}
