use std::sync::Arc;

use efr_protocol::{
    CommandId, ConversationHistoryResult, ConversationsListResult, Event, Method, Origin,
    PageCursor, RequestId, Scope, TurnId, TurnSettings,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::context::Context;
use crate::error::Exit;
use crate::run;
use crate::terminal::Size;
use crate::testing::{
    CONVERSATION, Conn, FixedScreen, TestEnv, capture, command, envelope, terminal_facts,
};

/// A turn of the conversation, as efrd sends it: its prompt, its start, an answer that
/// holds the bytes of a colour, and its end.
fn turn_events(turn: u8, first_seq: u64) -> Vec<Value> {
    let turn_id: TurnId = format!("019a9b1c-3d00-7a10-8b20-0000000001{turn:02x}").parse().unwrap();
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let events = [
        Event::PromptQueued {
            turn_id,
            command_id,
            text: format!("prompt {turn}"),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        },
        Event::TurnStarted {
            turn_id,
            cwd: "/home/u".into(),
            scope: Scope::Machine,
            settings: None,
            unread_attachments: Vec::new(),
        },
        Event::AssistantMessageCompleted {
            turn_id,
            index: 0,
            text: format!("\u{1b}[31manswer {turn}\u{1b}[0m"),
        },
        Event::TurnCompleted {
            turn_id,
            usage: None,
            changes: None,
            context: None,
            stop: None,
            undo: None,
        },
    ];
    events
        .into_iter()
        .zip(first_seq..)
        .map(|(event, seq)| with_later(&envelope(seq, event)))
        .collect()
}

/// `value` as JSON with a member that a newer efrd adds, in the envelope and in its
/// event.
fn with_later(value: &impl serde::Serialize) -> Value {
    let mut value = serde_json::to_value(value).unwrap();
    value["later"] = json!({ "added": true });
    if let Some(event) = value.get_mut("event") {
        event["later"] = json!(1);
    }
    value
}

/// A context on a terminal of 100 columns, where `efr history` paints its rows.
fn terminal(env: &TestEnv) -> Context {
    let mut ctx = env.context();
    ctx.term = terminal_facts();
    ctx.screen = Arc::new(FixedScreen(Size { cols: 100, rows: 30 }));
    ctx
}

/// The next request, which must be `conversation.history` with `cursor`.
async fn history_request(conn: &mut Conn, cursor: Option<&str>) -> RequestId {
    let (id, method) = conn.request().await;
    let Method::ConversationHistory(params) = method else { panic!("expected history") };
    assert_eq!(params.conversation_id.to_string(), CONVERSATION);
    assert_eq!(params.cursor, cursor.map(PageCursor::new));
    id
}

/// The JSON on stdout, which holds no byte of a colour.
fn printed(stdout: &str) -> Value {
    assert!(!stdout.contains('\u{1b}'), "{stdout:?}");
    assert!(stdout.ends_with("}\n"), "{stdout:?}");
    serde_json::from_str(stdout).unwrap()
}

#[tokio::test]
async fn json_prints_the_page_as_it_came_with_a_member_of_a_newer_efrd() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = terminal(&env);
    let (mut out, captured) = capture();
    let page = json!({
        "events": turn_events(1, 1),
        "next_cursor": "c-2",
        "later": "kept",
    });
    let script = async {
        let mut conn = daemon.accept().await;
        let id = history_request(&mut conn, Some("c-1")).await;
        conn.reply(id, &page).await;
        // NOTE: no read of conversations.recent: JSON has no head.
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", CONVERSATION, "--cursor", "c-1", "--json"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    assert_eq!(printed(&captured.stdout()), page);
    assert_eq!(captured.stderr(), "");
}

#[tokio::test]
async fn list_json_prints_the_list_as_it_came() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = terminal(&env);
    let (mut out, captured) = capture();
    let mut list = with_later(&ConversationsListResult::default());
    list["conversations"] = json!([{ "id": CONVERSATION, "later": 2 }]);
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        let Method::ConversationsList(params) = method else { panic!("expected a list") };
        assert_eq!((params.limit, params.cursor), (Some(5), Some(PageCursor::new("c-1"))));
        conn.reply(id, &list).await;
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", "--list", "--json", "--limit", "5", "--cursor", "c-1"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    assert_eq!(printed(&captured.stdout()), list);
}

/// `--last --json` reads pages back as `--last` does and prints the events of the last
/// turn alone, each as efrd sent it, with no cursor.
#[tokio::test]
async fn last_json_prints_the_events_of_the_last_turn_as_they_came() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = terminal(&env);
    let (mut out, captured) = capture();
    let mut events = turn_events(1, 1);
    events.extend(turn_events(2, 5));
    // NOTE: the newest page starts with the start of the last turn; its prompt is on the
    // page before it.
    let newest = events.split_off(5);
    let last: Vec<Value> = events[4..].iter().chain(&newest).cloned().collect();
    let script = async {
        let mut conn = daemon.accept().await;
        let id = history_request(&mut conn, None).await;
        conn.reply(id, &json!({ "events": newest, "next_cursor": "c-1" })).await;
        let id = history_request(&mut conn, Some("c-1")).await;
        conn.reply(id, &json!({ "events": events })).await;
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", CONVERSATION, "--last", "--json"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    assert_eq!(printed(&captured.stdout()), json!({ "events": last }));
}

/// Without a conversation `--json` picks the one that `efr history` shows; the line
/// that names the pick goes to stderr, so stdout stays JSON.
#[tokio::test]
async fn json_of_the_newest_conversation_names_it_on_stderr() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::ConversationsList(_)), "{}", method.name());
        let list = json!({ "conversations": [{
            "id": CONVERSATION,
            "status": "idle",
            "created_at": "2026-01-01T00:00:00Z",
            "updated_at": "2026-01-01T00:00:00Z",
            "last_seq": 9,
        }] });
        conn.reply(id, &list).await;
        let id = history_request(&mut conn, None).await;
        conn.reply(id, &ConversationHistoryResult::default()).await;
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", "--json"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    assert_eq!(printed(&captured.stdout()), json!({ "events": [] }));
    assert_eq!(
        captured.stderr(),
        "the newest conversation; efr history --list --json lists them all\n"
    );
}

#[tokio::test]
async fn json_with_no_conversation_is_an_empty_page() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, _) = conn.request().await;
        conn.reply(id, &ConversationsListResult::default()).await;
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", "--json"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    assert_eq!(printed(&captured.stdout()), json!({ "events": [] }));
}
