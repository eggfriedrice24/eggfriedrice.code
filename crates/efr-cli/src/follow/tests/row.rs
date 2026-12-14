//! The input row against a fake daemon: what each key sends, what the view shows, the
//! prompts that the view follows after the turn, and the text that goes back to the
//! shell when `efr` ends.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{
    ApprovalDecision, ApprovalRespondResult, ClientFrame, ConversationHistoryResult, ErrorBody,
    ErrorCode, Event, InputRespondResult, InputWait, JobId, JobState, JobStopBy, JobsListResult,
    JobsStopResult, LateSteer, Method, Mode, Origin, PromptSend, PromptSendResult, PromptWithdraw,
    PromptWithdrawResult, QuestionId, QuestionOption, QuestionReply, QuestionRespondResult,
    RecentCommand, RequestId, ResentSteers, Scope, Seq, ShellContext, TurnId, TurnInterrupt,
    TurnInterruptResult, TurnSettings, TurnSteer, TurnSteerResult, WithdrawTarget, WithdrawnPrompt,
    WithdrawnSteer,
};
use efr_stdx::env::{Env, Var};
use efr_test_support::{TestClock, Wait};
use pretty_assertions::assert_eq;
use tokio::sync::{mpsc, oneshot};

use super::super::{Compose, Row, TurnView, follow};
use super::{
    Stream, completed, input_changed, input_respond, interrupted_end, readable,
    request_after_cancels, shell_completed, shell_output, shell_started, shows_on, started_view,
    subscribed, target, turn_completed, turn_interrupted,
};
use crate::cli::LastCommand;
use crate::context::Context;
use crate::error::CliError;
use crate::keys::{Key, KeyReader, Keys as _, Read};
use crate::testing::{
    Captured, Conn, FakeDaemon, ScriptedKeys, TestEnv, TestInterrupt, bare, call, capture,
    conversation, item, job, now, turn,
};

/// The note when Esc sent the unread steers again as a new prompt.
const RESENT: &str = "your steer";

/// Waits until stdout, without its escape sequences, holds `text`.
async fn shows(seen: &Captured, text: &str) {
    shows_where(seen, |shown| shown.contains(text)).await;
}

/// Waits until stdout, without its escape sequences, passes `test`.
async fn shows_where(seen: &Captured, test: impl Fn(&str) -> bool) {
    shows_on(seen, Stream::Stdout, |out| test(&bare(out))).await;
}

/// The second and the third turn of the conversation: prompts queued from the row.
fn turn_2() -> TurnId {
    "019a9b1c-3d00-7a10-8b20-000000000012".parse().unwrap()
}

fn turn_3() -> TurnId {
    "019a9b1c-3d00-7a10-8b20-000000000013".parse().unwrap()
}

/// What the plugin handed to the command: the row sends with it.
fn compose() -> Compose {
    let mut context = ShellContext::new("/home/user/project");
    context.tty = Some("/dev/pts/7".to_owned());
    Compose {
        context,
        last_command: Some(LastCommand::from("cargo test".to_owned())),
        recent_commands: vec![RecentCommand::new("git pull")],
        settings: TurnSettings { mode: Some(Mode::Auto), ..TurnSettings::default() },
    }
}

/// A test's keys, a context that reads them and a file for the text handed back.
struct Setup {
    env: TestEnv,
    keys: Arc<ScriptedKeys>,
    interrupt: Arc<TestInterrupt>,
    dir: tempfile::TempDir,
}

impl Setup {
    fn new() -> Setup {
        Setup {
            env: TestEnv::new(),
            keys: Arc::new(ScriptedKeys::default()),
            interrupt: Arc::new(TestInterrupt::default()),
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn draft_file(&self) -> PathBuf {
        self.dir.path().join("drafts").join("4242")
    }

    /// The context with the plugin's file for the text, or without it.
    fn context(&self, plugin: bool) -> Context {
        let env = if plugin {
            Env::fixed([(Var::DraftFile, self.draft_file().into_os_string())])
        } else {
            Env::fixed(Vec::<(Var, String)>::new())
        };
        Context {
            keys: self.keys.clone(),
            interrupt: self.interrupt.clone(),
            env,
            ..self.env.context()
        }
    }

    /// What the command handed back to the plugin, if anything.
    fn handed_back(&self) -> Option<String> {
        std::fs::read_to_string(self.draft_file()).ok()
    }
}

/// Runs `follow` with the input row, against the fake daemon, which runs `script`.
async fn run_row<F>(
    setup: &Setup,
    ctx: &Context,
    script: impl FnOnce(Conn, Captured) -> F,
) -> (Result<(), CliError>, String, String)
where
    F: Future<Output = ()>,
{
    run_row_view(setup, ctx, started_view().with_input(), script).await
}

/// Runs `follow` of `view` with the input row, against the fake daemon, which runs
/// `script`.
async fn run_row_view<F>(
    setup: &Setup,
    ctx: &Context,
    mut view: TurnView,
    script: impl FnOnce(Conn, Captured) -> F,
) -> (Result<(), CliError>, String, String)
where
    F: Future<Output = ()>,
{
    let daemon = setup.env.listen();
    let (mut out, captured) = capture();
    let seen = captured.clone();
    let reader = setup.keys.keep().unwrap();
    let client = async {
        let client = ctx.connect(Origin::Shell, None).await.unwrap();
        let row = Row { compose: compose(), reader, origin: Origin::Shell };
        // NOTE: on the heap, so the future of each test stays small.
        Box::pin(follow(ctx, &client, &mut out, &mut view, target(), Some(row))).await
    };
    let daemon = async { script(daemon.accept().await, seen).await };
    let (result, ()) = tokio::join!(client, daemon);
    (result, bare(&captured.stdout()), captured.stdout())
}

/// The next request, which must be `turn.steer`.
async fn steer_request(conn: &mut Conn) -> (RequestId, TurnSteer) {
    let (id, method) = conn.request().await;
    let Method::TurnSteer(params) = method else {
        panic!("expected turn.steer, got {}", method.name());
    };
    (id, params)
}

/// The next request, which must be `prompt.send`.
async fn send_request(conn: &mut Conn) -> (RequestId, PromptSend) {
    let (id, method) = conn.request().await;
    let Method::PromptSend(params) = method else {
        panic!("expected prompt.send, got {}", method.name());
    };
    (id, params)
}

/// The next request, which must be `turn.interrupt`, after the cancel of the
/// subscription that Ctrl+C dropped.
async fn interrupt_request(conn: &mut Conn) -> (RequestId, TurnInterrupt) {
    let (id, method) = request_after_cancels(conn).await;
    let Method::TurnInterrupt(params) = method else {
        panic!("expected turn.interrupt, got {}", method.name());
    };
    (id, params)
}

/// The next request, which must be `prompt.withdraw`.
async fn withdraw_request(conn: &mut Conn) -> (RequestId, PromptWithdraw) {
    let (id, method) = conn.request().await;
    let Method::PromptWithdraw(params) = method else {
        panic!("expected prompt.withdraw, got {}", method.name());
    };
    (id, params)
}

/// Queues `text` with Tab, and the daemon queues it as `turn`.
async fn tab(conn: &mut Conn, keys: &ScriptedKeys, text: &str, turn: TurnId, seq: u64) {
    keys.type_bytes(format!("{text}\t").as_bytes()).await;
    let (id, params) = send_request(conn).await;
    assert_eq!(params.text, text);
    let result = PromptSendResult {
        conversation_id: conversation(),
        turn_id: turn,
        seq: Seq::new(seq),
        queued: true,
        settings: None,
        route: None,
    };
    conn.reply(id, &result).await;
}

/// Steers with `text` and Enter, and the daemon records it as `seq`.
async fn enter(conn: &mut Conn, keys: &ScriptedKeys, text: &str, seq: u64) {
    keys.type_bytes(format!("{text}\r").as_bytes()).await;
    let (id, params) = steer_request(conn).await;
    assert_eq!(params.text, text);
    conn.reply(id, &TurnSteerResult { turn_id: turn(), seq: Seq::new(seq), queued: false }).await;
}

fn started(turn_id: TurnId) -> Event {
    Event::TurnStarted {
        turn_id,
        cwd: PathBuf::from("/home/user/project"),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    }
}

fn answer(turn_id: TurnId, text: &str) -> Event {
    Event::AssistantMessageCompleted { turn_id, index: 0, text: text.to_owned() }
}

fn ended(turn_id: TurnId) -> Event {
    Event::TurnCompleted {
        turn_id,
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    }
}

/// The part of `text` after the last time it showed `marker`.
fn after<'a>(text: &'a str, marker: &str) -> &'a str {
    text.rfind(marker).map_or("", |at| &text[at..])
}

#[tokio::test]
async fn enter_steers_and_the_steer_waits_until_a_model_call_reads_it() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        // The row shows from the first frame, with its hint.
        shows(&seen, "enter steer").await;
        // Enter on an empty row sends nothing.
        keys.press(b'\r').await;
        keys.type_bytes(b"use the release build\r").await;
        let (id, params) = steer_request(&mut conn).await;
        assert_eq!(params.conversation_id, conversation());
        assert_eq!(params.turn_id, Some(turn()));
        assert_eq!(params.text, "use the release build");
        let Some(LateSteer::Queue { context, last_command, recent_commands, settings }) =
            params.if_late
        else {
            panic!("a late steer is queued: {:?}", params.if_late);
        };
        assert_eq!(context.and_then(|context| context.tty).as_deref(), Some("/dev/pts/7"));
        assert_eq!(last_command.as_deref(), Some("cargo test"));
        assert_eq!(recent_commands, [RecentCommand::new("git pull")]);
        assert_eq!(settings.mode, Some(Mode::Auto));
        conn.reply(id, &TurnSteerResult { turn_id: turn(), seq: Seq::new(11), queued: false })
            .await;
        shows(&seen, "\u{21b3} steer  use the release build").await;
        let steered =
            Event::TurnSteered { turn_id: turn(), text: "use the release build".to_owned() };
        conn.item(sub, &item(11, steered)).await;
        let delivered = Event::SteeringDelivered { turn_id: turn(), steers: vec![Seq::new(11)] };
        conn.item(sub, &item(12, delivered)).await;
        shows(&seen, "\u{203a} use the release build").await;
        conn.item(sub, &item(13, completed("Built in release."))).await;
        conn.item(sub, &item(14, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("steered:"), "a steer of this view is no note: {}", readable(&out));
    let tail = after(&out, "\u{203a} use the release build");
    assert!(!tail.contains("\u{21b3} steer"), "a steer that was read leaves the list");
    assert_eq!(setup.handed_back(), None, "nothing was left in the row");
}

#[tokio::test]
async fn tab_queues_a_prompt_and_the_view_follows_it_after_the_turn() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"then update the docs\t").await;
        let (id, params) = send_request(&mut conn).await;
        assert_eq!(params.conversation_id, Some(conversation()));
        assert!(!params.new_conversation);
        assert_eq!(params.text, "then update the docs");
        assert_eq!(params.context.and_then(|context| context.tty).as_deref(), Some("/dev/pts/7"));
        assert_eq!(params.last_command.as_deref(), Some("cargo test"));
        assert_eq!(params.recent_commands, [RecentCommand::new("git pull")]);
        assert_eq!(params.settings.mode, Some(Mode::Auto));
        let queued = PromptSendResult {
            conversation_id: conversation(),
            turn_id: turn_2(),
            seq: Seq::new(11),
            queued: true,
            settings: None,
            route: None,
        };
        conn.reply(id, &queued).await;
        shows(&seen, "\u{21b3} queued  then update the docs").await;
        conn.item(sub, &item(12, completed("First answer."))).await;
        conn.item(sub, &item(13, turn_completed())).await;
        // The command goes on: the queued prompt runs next.
        shows(&seen, "waiting for the running turn").await;
        conn.item(sub, &item(14, started(turn_2()))).await;
        shows(&seen, "\u{203a} then update the docs").await;
        conn.item(sub, &item(15, answer(turn_2(), "Docs updated."))).await;
        conn.item(sub, &item(16, ended(turn_2()))).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    let second = after(&out, "\u{203a} then update the docs");
    assert!(second.contains("Docs updated."), "{}", readable(&out));
}

#[tokio::test]
async fn a_steer_that_comes_too_late_waits_in_the_queue_with_a_note() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"and run it again\r").await;
        let (id, _) = steer_request(&mut conn).await;
        conn.reply(id, &TurnSteerResult { turn_id: turn_2(), seq: Seq::new(12), queued: true })
            .await;
        shows(&seen, "\u{21b3} queued  and run it again \u{b7} too late to steer").await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.item(sub, &item(14, started(turn_2()))).await;
        conn.item(sub, &item(15, ended(turn_2()))).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
}

#[tokio::test]
async fn esc_interrupts_resends_unread_steers_and_pulls_back_queued_prompts() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_started("sleep 60"))).await;
        shows(&seen, "$ sleep 60").await;
        enter(&mut conn, &keys, "look at the logs first", 12).await;
        tab(&mut conn, &keys, "then fix the bug", turn_2(), 13).await;
        keys.type_bytes(b"half typed").await;
        shows(&seen, "half typed").await;
        keys.press_esc().await;
        let (id, params) = interrupt_request(&mut conn).await;
        assert_eq!(params.turn_id, Some(turn()));
        assert_eq!(params.resend_steers, [Seq::new(12)]);
        let compose = compose();
        let resend_as = LateSteer::Queue {
            context: Some(compose.context),
            last_command: Some("cargo test".to_owned()),
            recent_commands: vec![RecentCommand::new("git pull")],
            settings: compose.settings,
        };
        assert_eq!(params.resend_as, Some(Box::new(resend_as)), "this terminal's values");
        assert!(params.withdraw_steers.is_empty(), "Esc takes back no steer");
        assert_eq!(params.withdraw, [turn_2()]);
        let result = TurnInterruptResult {
            turn_id: turn(),
            seq: Seq::new(14),
            resent: Some(ResentSteers {
                turn_id: turn_3(),
                seq: Seq::new(16),
                steers: vec![Seq::new(12)],
            }),
            withdrawn: vec![WithdrawnPrompt {
                turn_id: turn_2(),
                seq: Seq::new(15),
                text: "then fix the bug".to_owned(),
            }],
            withdrawn_steers: Vec::new(),
        };
        conn.reply(id, &result).await;
        shows(&seen, "  then fix the bug").await;
        // The same frame shows the result: the note waits for the stopped call.
        assert!(!bare(&seen.stdout()).contains(RESENT), "{}", bare(&seen.stdout()));
        let requested = Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Shell };
        conn.item(sub, &item(14, requested)).await;
        let withdrawn = Event::PromptWithdrawn { turn_id: turn_2(), origin: Origin::Shell };
        conn.item(sub, &item(15, withdrawn)).await;
        conn.item(sub, &item(17, shell_completed(130))).await;
        conn.item(
            sub,
            &item(
                18,
                Event::TurnInterrupted {
                    turn_id: turn(),
                    usage: None,
                    context: None,
                    changes: None,
                    undo: None,
                    stopped_call: None,
                },
            ),
        )
        .await;
        shows(&seen, RESENT).await;
        // The steer runs as its own prompt now, which the view follows.
        conn.item(sub, &item(19, started(turn_3()))).await;
        shows(&seen, "\u{203a} look at the logs first").await;
        conn.item(sub, &item(20, ended(turn_3()))).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    // In the order that it happened: the stopped call, the end of its turn, the note.
    let call_at = out.rfind("$ sleep 60").unwrap();
    let end_at = out.find("interrupted").unwrap();
    let note_at = out.find(RESENT).unwrap();
    assert!(call_at < end_at && end_at < note_at, "{}", readable(&out));
    assert_eq!(out.matches(RESENT).count(), 1, "{}", readable(&out));
    assert!(
        !after(&out, "\u{203a} look at the logs first").contains("\u{21b3}"),
        "{}",
        readable(&out)
    );
    assert!(!out.contains("interrupt requested"), "its own request needs no note: {out}");
    assert_eq!(setup.handed_back().as_deref(), Some("half typed\nthen fix the bug"));
}

#[tokio::test]
async fn esc_with_nothing_unread_ends_as_ctrl_c_does_and_the_text_shows_without_the_plugin() {
    let setup = Setup::new();
    let ctx = setup.context(false);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"not now").await;
        shows(&seen, "not now").await;
        keys.press_esc().await;
        let (id, params) = interrupt_request(&mut conn).await;
        assert_eq!((params.resend_steers.len(), params.withdraw.len()), (0, 0));
        let result = TurnInterruptResult {
            turn_id: turn(),
            seq: Seq::new(11),
            resent: None,
            withdrawn: vec![],
            withdrawn_steers: Vec::new(),
        };
        conn.reply(id, &result).await;
        conn.item(
            sub,
            &item(
                12,
                Event::TurnInterrupted {
                    turn_id: turn(),
                    usage: None,
                    context: None,
                    changes: None,
                    undo: None,
                    stopped_call: None,
                },
            ),
        )
        .await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Escaped)), "{result:?}");
    assert!(out.contains("not sent: not now"), "{}", readable(&out));
}

#[tokio::test]
async fn alt_up_takes_back_the_newest_queued_prompt() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "first", turn_2(), 11).await;
        tab(&mut conn, &keys, "second", turn_3(), 12).await;
        keys.type_bytes(b"\x1b[1;3A").await;
        let (id, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.conversation_id, conversation());
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn_3() });
        let withdrawn =
            WithdrawnPrompt { turn_id: turn_3(), seq: Seq::new(13), text: "second".to_owned() };
        conn.reply(id, &PromptWithdrawResult { withdrawn }).await;
        shows(&seen, "\u{203a} second").await;
        // The next one already started: the daemon refuses, and the view keeps it, so
        // it follows the prompt that now runs until it ends.
        keys.type_bytes(b"\x1b[1;3A").await;
        let (id, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn_2() });
        conn.fail(id, ErrorBody::new(ErrorCode::Conflict, "the prompt started")).await;
        shows(&seen, "not taken back: the prompt already started").await;
        conn.item(sub, &item(14, turn_completed())).await;
        conn.item(sub, &item(15, started(turn_2()))).await;
        conn.item(sub, &item(16, answer(turn_2(), "First done."))).await;
        shows(&seen, "First done.").await;
        let done = Event::TurnCompleted {
            turn_id: turn_2(),
            usage: None,
            changes: None,
            context: None,
            stop: None,
            undo: None,
        };
        conn.item(sub, &item(17, done)).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert_eq!(setup.handed_back().as_deref(), Some("second"));
}

#[tokio::test]
async fn ctrl_c_clears_the_row_first_then_interrupts_and_takes_back_the_queue() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let _sub = subscribed(&mut conn, 10).await;
        enter(&mut conn, &keys, "a steer nobody reads", 11).await;
        tab(&mut conn, &keys, "queued", turn_2(), 12).await;
        keys.type_bytes(b"throw this away").await;
        shows(&seen, "throw this away").await;
        interrupt.trigger();
        shows_where(&seen, |out| after(out, "throw this away").contains("enter steer")).await;
        interrupt.trigger();
        let (id, params) = interrupt_request(&mut conn).await;
        assert_eq!(params.withdraw, [turn_2()]);
        assert!(params.resend_steers.is_empty(), "Ctrl+C sends nothing again");
        assert_eq!(params.resend_as, None);
        assert_eq!(params.withdraw_steers, [Seq::new(11)], "the daemon takes the steer back");
        let withdrawn =
            WithdrawnPrompt { turn_id: turn_2(), seq: Seq::new(14), text: "queued".to_owned() };
        let steer = WithdrawnSteer { seq: Seq::new(11), text: "a steer nobody reads".to_owned() };
        let result = TurnInterruptResult {
            turn_id: turn(),
            seq: Seq::new(13),
            resent: None,
            withdrawn: vec![withdrawn],
            withdrawn_steers: vec![steer],
        };
        conn.reply(id, &result).await;
        interrupted_end(&mut conn, 15, turn_interrupted()).await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert_eq!(setup.handed_back().as_deref(), Some("a steer nobody reads\nqueued"));
}

/// The review finding: Ctrl+C handed back every steer that the view still listed as
/// unread, also one that a model call had read just before. Only the steers that the
/// daemon took back come back now.
#[tokio::test]
async fn ctrl_c_hands_back_only_the_steers_that_the_daemon_took_back() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, _| async move {
        let _sub = subscribed(&mut conn, 10).await;
        enter(&mut conn, &keys, "use tabs", 11).await;
        enter(&mut conn, &keys, "keep it small", 12).await;
        interrupt.trigger();
        let (id, params) = interrupt_request(&mut conn).await;
        assert_eq!(params.withdraw_steers, [Seq::new(11), Seq::new(12)]);
        // A model call read the first one before the view saw `steering_delivered`.
        let steer = WithdrawnSteer { seq: Seq::new(12), text: "keep it small".to_owned() };
        let result = TurnInterruptResult {
            turn_id: turn(),
            seq: Seq::new(14),
            resent: None,
            withdrawn: Vec::new(),
            withdrawn_steers: vec![steer],
        };
        conn.reply(id, &result).await;
        interrupted_end(&mut conn, 15, turn_interrupted()).await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small"));
}

/// A view whose followed prompt waits behind another terminal's turn.
fn queued_view() -> TurnView {
    let mut view = started_view().with_input();
    view.queue();
    view
}

/// Answers the read of the approvals that a queued prompt waits behind: none.
async fn nothing_blocks(conn: &mut Conn) {
    let (id, method) = conn.request().await;
    let Method::ConversationHistory(_) = method else {
        panic!("expected conversation.history, got {}", method.name());
    };
    conn.reply(id, &ConversationHistoryResult { events: Vec::new(), next_cursor: None }).await;
}

/// The review finding: Esc on a followed prompt that waits sent one withdraw per prompt,
/// the followed one first, and a followed prompt that started in between ran on. Now
/// the newest goes first, so none starts in between, and a followed prompt that
/// started is interrupted.
#[tokio::test]
async fn esc_on_a_waiting_prompt_takes_back_the_newest_first_and_interrupts_one_that_started() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row_view(&setup, &ctx, queued_view(), |mut conn, _| async move {
        nothing_blocks(&mut conn).await;
        let sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then the docs", turn_2(), 11).await;
        keys.press_esc().await;
        let (id, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn_2() }, "newest first");
        let withdrawn =
            WithdrawnPrompt { turn_id: turn_2(), seq: Seq::new(13), text: "then the docs".into() };
        conn.reply(id, &PromptWithdrawResult { withdrawn }).await;
        let (id, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn() });
        conn.fail(id, ErrorBody::new(ErrorCode::Conflict, "the prompt started")).await;
        let (id, params) = interrupt_request(&mut conn).await;
        assert_eq!(params.turn_id, Some(turn()));
        assert!(params.withdraw.is_empty(), "the other prompt is back already");
        let result = TurnInterruptResult {
            turn_id: turn(),
            seq: Seq::new(14),
            resent: None,
            withdrawn: Vec::new(),
            withdrawn_steers: Vec::new(),
        };
        conn.reply(id, &result).await;
        conn.item(sub, &item(12, started(turn()))).await;
        conn.item(
            sub,
            &item(
                15,
                Event::TurnInterrupted {
                    turn_id: turn(),
                    usage: None,
                    context: None,
                    changes: None,
                    undo: None,
                    stopped_call: None,
                },
            ),
        )
        .await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Escaped)), "{result:?}");
    assert_eq!(setup.handed_back().as_deref(), Some("then the docs"));
}

/// The review finding: Ctrl+C on a followed prompt that waits sent `turn.interrupt`
/// for a turn that did not run, took back nothing and left the prompts of this view to
/// run with nobody to follow them. Now it takes them back, as Esc does.
#[tokio::test]
async fn ctrl_c_on_a_waiting_prompt_takes_it_back_with_the_prompts_behind_it() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, out, _) = run_row_view(&setup, &ctx, queued_view(), |mut conn, _| async move {
        nothing_blocks(&mut conn).await;
        let _sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then the docs", turn_2(), 11).await;
        interrupt.trigger();
        let (id, method) = request_after_cancels(&mut conn).await;
        let Method::PromptWithdraw(params) = method else {
            panic!("expected prompt.withdraw, got {}", method.name());
        };
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn_2() });
        let withdrawn =
            WithdrawnPrompt { turn_id: turn_2(), seq: Seq::new(12), text: "then the docs".into() };
        conn.reply(id, &PromptWithdrawResult { withdrawn }).await;
        let (id, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn() });
        let withdrawn =
            WithdrawnPrompt { turn_id: turn(), seq: Seq::new(13), text: "write the code".into() };
        conn.reply(id, &PromptWithdrawResult { withdrawn }).await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert!(out.contains("the prompt was taken back before it ran"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("write the code\nthen the docs"));
}

/// The review finding: when the connection ended before the answer to Ctrl+C, the
/// texts that the daemon may have taken back were lost. Without an answer, what the
/// view sent comes back to the shell with a note.
#[tokio::test]
async fn ctrl_c_without_an_answer_gives_back_the_unread_steers() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, _| async move {
        let _sub = subscribed(&mut conn, 10).await;
        enter(&mut conn, &keys, "keep it small", 11).await;
        interrupt.trigger();
        let (_, params) = interrupt_request(&mut conn).await;
        assert_eq!(params.withdraw_steers, [Seq::new(11)]);
        drop(conn);
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert!(out.contains("the interrupt failed"), "{}", readable(&out));
    assert!(out.contains("goes back to your shell"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small"));
}

/// A clock whose interrupt wait ends at once, as when the daemon answers too late.
#[derive(Debug)]
struct LateClock;

impl efr_stdx::time::Clock for LateClock {
    fn now(&self) -> jiff::Timestamp {
        now()
    }

    fn sleep(&self, duration: std::time::Duration) -> efr_stdx::time::Sleep {
        if duration <= super::super::FRAME || duration == super::super::INTERRUPT_TIMEOUT {
            return Box::pin(std::future::ready(()));
        }
        Box::pin(std::future::pending())
    }
}

/// The review finding: a daemon that took the steers back after the wait for its
/// answer ended kept them from every model call, and the view did not give them back.
/// Without an answer in time, they come back to the shell.
#[tokio::test]
async fn ctrl_c_whose_answer_comes_too_late_gives_back_the_unread_steers() {
    let setup = Setup::new();
    let ctx = Context { clock: Arc::new(LateClock), ..setup.context(true) };
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, _| async move {
        let _sub = subscribed(&mut conn, 10).await;
        enter(&mut conn, &keys, "keep it small", 11).await;
        interrupt.trigger();
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert!(out.contains("did not confirm the interrupt"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small"));
}

/// The review finding: Ctrl+C on a waiting prompt lost the prompts that the daemon took
/// back when the connection ended before the last answer. They come back now.
#[tokio::test]
async fn ctrl_c_on_a_waiting_prompt_keeps_what_was_taken_back_when_the_connection_ends() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let interrupt = Arc::clone(&setup.interrupt);
    let (result, out, _) = run_row_view(&setup, &ctx, queued_view(), |mut conn, _| async move {
        nothing_blocks(&mut conn).await;
        let _sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then the docs", turn_2(), 11).await;
        interrupt.trigger();
        let (id, method) = request_after_cancels(&mut conn).await;
        let Method::PromptWithdraw(_) = method else {
            panic!("expected prompt.withdraw, got {}", method.name());
        };
        let withdrawn =
            WithdrawnPrompt { turn_id: turn_2(), seq: Seq::new(12), text: "then the docs".into() };
        conn.reply(id, &PromptWithdrawResult { withdrawn }).await;
        let (_, params) = withdraw_request(&mut conn).await;
        assert_eq!(params.target, WithdrawTarget::Turn { turn_id: turn() });
        drop(conn);
    })
    .await;
    assert!(matches!(result, Err(CliError::Interrupted)), "{result:?}");
    assert!(out.contains("goes back to your shell"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("then the docs"));
}

#[tokio::test]
async fn a_question_takes_the_keys_and_the_row_keeps_its_text() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "draft").await;
        let request = Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: "run rm -rf build".to_owned(),
            diff_preview: None,
            interactive: false,
            exit: None,
            expires_in_secs: None,
            local_only: false,
            reason: None,
        };
        conn.item(sub, &item(11, request)).await;
        shows(&seen, "y allow").await;
        keys.press(b'y').await;
        let (id, method) = conn.request().await;
        let Method::ApprovalRespond(params) = method else {
            panic!("expected approval.respond, got {}", method.name());
        };
        assert_eq!(params.decision, ApprovalDecision::Allow);
        conn.reply(id, &ApprovalRespondResult { seq: Seq::new(12) }).await;
        keys.type_bytes(b"!").await;
        shows(&seen, "\u{203a} draft!").await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    // While the question waited, the row was not shown.
    let asked = after(&out, "y allow");
    let answer = asked.find("\u{203a} allow\n").unwrap_or(asked.len());
    assert!(!asked[..answer].contains("\u{203a}"), "{asked}");
    assert_eq!(setup.handed_back().as_deref(), Some("draft!"));
}

/// An approval of the followed turn for `call()`.
fn approval() -> Event {
    Event::ApprovalRequested {
        turn_id: turn(),
        call_id: call(),
        summary: "run rm -rf build".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    }
}

/// Reads the answer to the approval and checks that it is `decision`.
async fn approval_answer(conn: &mut Conn, decision: ApprovalDecision) {
    let (id, method) = conn.request().await;
    let Method::ApprovalRespond(params) = method else {
        panic!("expected approval.respond, got {}", method.name());
    };
    assert_eq!(params.decision, decision);
    conn.reply(id, &ApprovalRespondResult { seq: Seq::new(12) }).await;
}

/// The review finding: the keys still on their way when a question appeared answered
/// it. Now the keys typed before it (until the mark) go to the row, and a key that
/// would send stays text there.
#[tokio::test]
async fn keys_typed_before_a_question_go_to_the_row_and_never_answer_it() {
    let mut setup = Setup::new();
    setup.keys = Arc::new(ScriptedKeys::threaded());
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "draft").await;
        conn.item(sub, &item(11, approval())).await;
        shows(&seen, "y allow").await;
        // Typed before the question appeared: the row's.
        keys.type_bytes(b" no\r").await;
        keys.marked().await;
        keys.press(b'y').await;
        approval_answer(&mut conn, ApprovalDecision::Allow).await;
        keys.type_bytes(b"!").await;
        shows(&seen, "\u{203a} draft no!").await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert_eq!(setup.handed_back().as_deref(), Some("draft no!"));
}

/// The same rule for the model's question: a digit typed before its card goes to the
/// row as text and never picks an option.
#[tokio::test]
async fn a_digit_typed_before_the_model_s_question_never_answers_it() {
    let mut setup = Setup::new();
    setup.keys = Arc::new(ScriptedKeys::threaded());
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let question_id: QuestionId = "019a9b1c-3d00-7a10-8b20-0000000000e1".parse().unwrap();
    let option = |label: &str| QuestionOption { label: label.to_owned(), description: None };
    let asked = Event::UserQuestionRequested {
        turn_id: turn(),
        call_id: call(),
        question_id,
        question: "Which database?".to_owned(),
        options: vec![option("Postgres"), option("SQLite")],
    };
    let (result, _, _) = Box::pin(run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "draft").await;
        conn.item(sub, &item(11, asked)).await;
        shows(&seen, "t type an answer").await;
        // Typed before the question appeared: the row's.
        keys.type_bytes(b" 2\r").await;
        keys.marked().await;
        keys.press(b'1').await;
        let (id, method) = conn.request().await;
        let Method::QuestionRespond(params) = method else {
            panic!("expected question.respond, got {}", method.name());
        };
        assert_eq!(params.question_id, question_id);
        assert_eq!(params.answer, QuestionReply::Option { index: 0 }, "the digit typed later");
        conn.reply(id, &QuestionRespondResult { seq: Seq::new(12) }).await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    }))
    .await;
    result.unwrap();
    assert_eq!(setup.handed_back().as_deref(), Some("draft 2"));
}

/// The review finding: a question that came in the middle of a paste took the rest of
/// the paste, and the row stayed in the paste for good. Now the rest of the paste goes
/// to the row, and the question takes the keys after it.
#[tokio::test]
async fn a_paste_that_a_question_cuts_goes_on_into_the_row() {
    let mut setup = Setup::new();
    setup.keys = Arc::new(ScriptedKeys::threaded());
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"\x1b[200~say y").await;
        conn.item(sub, &item(11, approval())).await;
        shows(&seen, "y allow").await;
        keys.marked().await;
        // The rest of the paste: its `n` and its newline deny and send nothing.
        keys.type_bytes(b"es\nor no\x1b[201~").await;
        keys.press(b'y').await;
        approval_answer(&mut conn, ApprovalDecision::Allow).await;
        // Enter steers again once the keys are back: the row left the paste.
        keys.press(b'\r').await;
        let (id, params) = steer_request(&mut conn).await;
        assert_eq!(params.text, "say yes\nor no");
        conn.reply(id, &TurnSteerResult { turn_id: turn(), seq: Seq::new(13), queued: false })
            .await;
        conn.item(sub, &item(14, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
}

#[tokio::test]
async fn after_a_password_the_keys_go_back_to_the_row_without_what_followed_it() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_started("sudo true"))).await;
        conn.item(sub, &item(12, shell_output("[sudo] password for egg: "))).await;
        conn.item(sub, &item(13, input_changed(InputWait::Hidden))).await;
        shows(&seen, "typing is hidden").await;
        keys.type_bytes(b"hunter2\r").await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "hunter2");
        conn.reply(id, &InputRespondResult {}).await;
        conn.item(sub, &item(14, input_changed(InputWait::None))).await;
        // Typed again while sudo checks it: thrown away.
        keys.type_bytes(b"hunter2").await;
        conn.item(sub, &item(15, shell_completed(0))).await;
        // The row comes back once the call ended.
        shows_where(&seen, |out| after(out, "\u{2713}").contains("enter steer")).await;
        keys.type_bytes(b"ok").await;
        shows(&seen, "\u{203a} ok").await;
        conn.item(sub, &item(16, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("hunter"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("ok"));
}

/// The review finding: a password typed for a prompt that the call's output showed,
/// before the daemon reported the wait, landed in the row, and Enter sent it to the
/// model as a steer. Now the keys wait for that prompt while its line shows: never
/// shown, never sent, and thrown away when the prompt goes.
#[tokio::test]
async fn a_password_typed_before_the_wait_is_reported_never_reaches_the_row() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_started("git push"))).await;
        let prompt = shell_output("Password for 'https://u@github.com': ");
        conn.item(sub, &item(12, prompt)).await;
        shows(&seen, "Password for").await;
        keys.type_bytes(b"hunter2\r").await;
        // The prompt goes without a wait: the keys go back to the row, without the
        // password.
        conn.item(sub, &item(13, shell_output("fatal: Authentication failed"))).await;
        shows_where(&seen, |out| after(out, "Authentication failed").contains("enter steer")).await;
        keys.type_bytes(b"ok").await;
        shows(&seen, "\u{203a} ok").await;
        conn.item(sub, &item(14, shell_completed(128))).await;
        conn.item(sub, &item(15, turn_completed())).await;
        let rest = conn.until_closed().await;
        assert!(
            rest.iter().all(|frame| matches!(frame, ClientFrame::Cancel { .. })),
            "no steer went out: {rest:?}"
        );
    })
    .await;
    result.unwrap();
    assert!(!out.contains("hunter"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("ok"));
}

/// The review finding: every line of output that named a password held the keys, so a
/// steer typed while `grep password` ran was thrown away without a note. A line that
/// ends with a line break is not a prompt: the keys stay in the row, and Enter steers.
#[tokio::test]
async fn a_finished_line_that_names_a_password_does_not_hold_the_keys() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_started("grep -rn password config/"))).await;
        let found = shell_output("config/db.yml:3:password: ${DB_PASS}\n");
        conn.item(sub, &item(12, found)).await;
        shows(&seen, "DB_PASS").await;
        enter(&mut conn, &keys, "do not print secrets", 13).await;
        conn.item(sub, &item(14, shell_completed(0))).await;
        conn.item(sub, &item(15, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
}

/// Keys typed while a password prompt shows start its answer when the daemon then
/// reports a visible wait that looks secret, unshown, as for a call allowed here.
#[tokio::test]
async fn keys_held_for_a_password_prompt_start_its_secret_looking_answer() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_started("sudo -k true"))).await;
        conn.item(sub, &item(12, shell_output("[sudo] password for u: "))).await;
        shows(&seen, "[sudo] password").await;
        keys.type_bytes(b"hunter2\r").await;
        let wait = Event::ToolCallInputChanged {
            turn_id: turn(),
            call_id: call(),
            input: InputWait::Visible,
            looks_secret: true,
        };
        conn.item(sub, &item(13, wait)).await;
        shows(&seen, "starts with 7 characters typed ahead").await;
        keys.press(b'\r').await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "hunter2");
        conn.reply(id, &InputRespondResult {}).await;
        conn.item(sub, &item(14, shell_completed(0))).await;
        conn.item(sub, &item(15, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("hunter"), "{}", readable(&out));
    assert_eq!(setup.handed_back(), None);
}

/// The safety finding of the busy shell: a password typed for a command left running
/// in the hidden shell must never go to the model. Its answer line takes the place of
/// the row at once, so Enter there answers the command and sends no steer.
#[tokio::test]
async fn no_steer_while_an_answer_line_shows() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        super::left::leave_waiting(&mut conn, sub, 11).await;
        shows(&seen, "the hidden shell: rsync").await;
        keys.type_bytes(b"hunter2\r").await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "hunter2");
        assert!(params.hidden);
        conn.reply(id, &InputRespondResult {}).await;
        conn.item(sub, &item(15, super::left::wait_changed(InputWait::None))).await;
        let end = Event::ShellCommandEnded {
            call_id: call(),
            exit_code: Some(0),
            how: efr_protocol::ShellCommandEnd::Ended,
        };
        conn.item(sub, &item(16, end)).await;
        // The row comes back once the command no longer waits.
        shows_where(&seen, |out| after(out, "ended in the hidden shell").contains("enter steer"))
            .await;
        conn.item(sub, &item(17, turn_completed())).await;
        let rest = conn.until_closed().await;
        assert!(
            rest.iter().all(|frame| matches!(frame, ClientFrame::Cancel { .. })),
            "no steer went out: {rest:?}"
        );
    })
    .await;
    result.unwrap();
    assert!(!out.contains("hunter"), "{}", readable(&out));
    assert_eq!(setup.handed_back(), None);
}

/// What is typed in the answer line of a command left running never goes back to the
/// shell: only the row's own text does.
#[tokio::test]
async fn answer_line_text_is_not_handed_back() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "\u{203a} draft").await;
        super::left::leave_waiting(&mut conn, sub, 11).await;
        shows(&seen, "the hidden shell: rsync").await;
        keys.type_bytes(b"hunter2").await;
        conn.item(sub, &item(15, turn_completed())).await;
        shows(&seen, "esc leaves it").await;
        keys.press_esc().await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("hunter"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("draft"));
}

#[tokio::test]
async fn the_cursor_shows_in_the_row_and_paste_mode_is_off_on_the_way_out() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, out) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"x").await;
        shows(&seen, "\u{203a} x").await;
        conn.item(sub, &item(11, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(out.starts_with("\x1b[?2004h"), "{}", readable(&out));
    assert!(!out.contains("\x1b[?25l"), "the cursor never hides: {}", readable(&out));
    let off = out.rfind("\x1b[?2004l").unwrap_or_else(|| panic!("{}", readable(&out)));
    assert!(!out[off..].contains("\u{203a}"), "the row is gone after it");
    assert_eq!(setup.handed_back().as_deref(), Some("x"));
}

/// The directory of the plugin's file exists only once a text was handed back.
#[tokio::test]
async fn a_turn_that_ends_with_an_empty_row_writes_no_file() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let (result, _, _) = run_row(&setup, &ctx, |mut conn, _| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!Path::new(&setup.draft_file()).parent().unwrap().exists());
}

/// Runs `follow` with the input row against a fake daemon that the script accepts on
/// itself, so it can drop a connection and accept the next one, as efrd does when it
/// restarts.
async fn run_row_restarting<F>(
    setup: &Setup,
    ctx: &Context,
    script: impl FnOnce(FakeDaemon, Captured) -> F,
) -> (Result<(), CliError>, String)
where
    F: Future<Output = ()>,
{
    let daemon = setup.env.listen();
    let (mut out, captured) = capture();
    let seen = captured.clone();
    let mut view = started_view().with_input();
    let reader = setup.keys.keep().unwrap();
    let client = async {
        let client = ctx.connect(Origin::Shell, None).await.unwrap();
        let row = Row { compose: compose(), reader, origin: Origin::Shell };
        // NOTE: on the heap, so the future of each test stays small.
        Box::pin(follow(ctx, &client, &mut out, &mut view, target(), Some(row))).await
    };
    let daemon = async { script(daemon, seen).await };
    let (result, ()) = tokio::join!(client, daemon);
    (result, bare(&captured.stdout()))
}

/// The review finding: when efrd restarted, only the text of the row went back to the
/// shell. The prompts that the view queued and its unread steers were lost without a
/// word, because the view never saw the `turn_cancelled` of the new efrd. Now the view
/// connects again, and the cancelled turns put their texts back.
#[tokio::test]
async fn after_a_restart_of_efrd_the_cancelled_prompts_and_unread_steers_come_back() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, seen| async move {
        let mut conn = daemon.accept().await;
        let sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then write the tests", turn_2(), 11).await;
        enter(&mut conn, &keys, "keep it small", 12).await;
        // efrd stops: it ends the stream and closes the connection.
        conn.end(sub).await;
        drop(conn);
        let mut conn = daemon.accept().await;
        assert_eq!(conn.hello().tty.as_deref(), Some("/dev/pts/7"), "the same terminal");
        let sub = subscribed(&mut conn, 10).await;
        // The new efrd cancelled the running turn and the queued one.
        conn.item(sub, &item(13, Event::TurnCancelled { turn_id: turn() })).await;
        conn.item(sub, &item(14, Event::TurnCancelled { turn_id: turn_2() })).await;
        conn.until_closed().await;
        shows(&seen, "connecting again").await;
    })
    .await;
    assert!(matches!(result, Err(CliError::TurnCancelled)), "{result:?}");
    assert!(out.contains("the connection to efrd ended; connecting again"), "{out}");
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small\nthen write the tests"));
}

/// The review finding: the end of the stream and the loss of the connection of one
/// restart both counted against the limit, so two restarts before a new event ended
/// the command. Each restart counts once now.
#[tokio::test]
async fn two_restarts_of_efrd_before_a_new_event_keep_the_view() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let (result, _) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        let mut sub = subscribed(&mut conn, 10).await;
        for _ in 0..2 {
            // efrd stops: it ends the stream and closes the connection.
            conn.end(sub).await;
            drop(conn);
            conn = daemon.accept().await;
            sub = subscribed(&mut conn, 10).await;
        }
        conn.item(sub, &item(11, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
}

/// The review finding: after a restart of efrd, the view subscribed again after the
/// last event that it showed, and efrd cut the gap to a snapshot. The newest event was
/// over 1 MiB, so the snapshot held no event, and the events of the gap never showed.
/// Now the view pages them from the snapshot's cursor and shows each one once.
#[tokio::test]
async fn after_a_restart_a_snapshot_without_events_shows_the_gap_and_its_large_event_once() {
    use super::gap::{log, serve_history, shown, snapshot};
    let setup = Setup::new();
    let ctx = setup.context(true);
    let big = format!("big {}end", "word ".repeat(1536 * 1024 / 5));
    let mut log = log(12);
    let large = Event::AssistantMessageCompleted { turn_id: turn(), index: 13, text: big };
    log.push(crate::testing::envelope(13, large));
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &efr_protocol::ConversationSubscribeItem::Event(log[1].clone())).await;
        // efrd stops: it ends the stream and closes the connection.
        conn.end(sub).await;
        drop(conn);
        let mut conn = daemon.accept().await;
        let sub = subscribed(&mut conn, 11).await;
        conn.item(sub, &snapshot(Vec::new(), 14, 13)).await;
        conn.item(sub, &item(14, turn_completed())).await;
        let limits = serve_history(&mut conn, &log, 11, u32::MAX).await;
        assert_eq!(limits, [128]);
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert_eq!(shown(&out), [11, 12]);
    assert_eq!(out.matches("big word").count(), 1, "the large event shows once: {out}");
    assert!(out.find("message 12.").unwrap() < out.find("big word").unwrap());
    assert!(out.contains("word end"), "the large event shows whole");
}

/// The review finding: when efrd ended the subscription for good, the command ended
/// without giving back what the view had sent, which nothing says will run.
#[tokio::test]
async fn when_efrd_ends_the_subscription_for_good_what_the_view_sent_goes_back() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        let mut sub = subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then write the tests", turn_2(), 11).await;
        for _ in 0..3 {
            conn.end(sub).await;
            sub = subscribed(&mut conn, 10).await;
        }
        conn.end(sub).await;
        conn.until_closed().await;
    })
    .await;
    assert!(matches!(result, Err(CliError::SubscriptionEnded)), "{result:?}");
    // NOTE: the note is a row of work, cut at the room of the lane.
    assert!(out.contains("goes back to your"), "{out}");
    assert_eq!(setup.handed_back().as_deref(), Some("then write the tests"));
}

/// The review finding: a daemon of another protocol after an upgrade made the view try
/// to connect again 60 times. It gives up at once, and what the view sent goes back.
#[tokio::test]
async fn a_daemon_of_another_protocol_ends_the_tries_to_connect_again_at_once() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let json = ctx.dirs.daemon_json_path();
    let socket = setup.env.socket();
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then write the tests", turn_2(), 11).await;
        let info = serde_json::json!({
            "pid": 1,
            "socket": socket,
            "protocol": efr_protocol::PROTOCOL_VERSION + 1,
            "daemon_id": "019a9b1c-3d00-7a10-8b20-000000000007",
        });
        std::fs::create_dir_all(json.parent().unwrap()).unwrap();
        std::fs::write(&json, info.to_string()).unwrap();
        drop(conn);
        drop(daemon);
    })
    .await;
    assert!(matches!(result, Err(CliError::Client(_))), "{result:?}");
    assert!(out.contains("efrd did not come back"), "{out}");
    assert_eq!(setup.handed_back().as_deref(), Some("then write the tests"));
}

/// The review finding: a steer whose answer was lost with the connection went back to
/// the shell although efrd had recorded it, so it could go twice. Now the view connects
/// again and sends the same request, and efrd answers from its receipt.
#[tokio::test]
async fn a_steer_whose_answer_was_lost_goes_again_with_the_same_command_id() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        subscribed(&mut conn, 10).await;
        keys.type_bytes(b"use tabs\r").await;
        let (_, first) = steer_request(&mut conn).await;
        // efrd recorded the steer, and the connection broke before the answer.
        drop(conn);
        let mut conn = daemon.accept().await;
        let (id, again) = steer_request(&mut conn).await;
        assert_eq!(again.command_id, first.command_id, "a retry, which the receipt answers");
        assert_eq!(again.text, "use tabs");
        conn.reply(id, &TurnSteerResult { turn_id: turn(), seq: Seq::new(11), queued: false })
            .await;
        let sub = subscribed(&mut conn, 10).await;
        let read = Event::SteeringDelivered { turn_id: turn(), steers: vec![Seq::new(11)] };
        conn.item(sub, &item(12, read)).await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{203a} use tabs"), "{out}");
    assert_eq!(setup.handed_back(), None, "nothing goes back: efrd took the steer");
}

/// A clock whose sleeps never finish, except a frame's and the pause between two tries
/// to connect again, so the tries run at once.
#[derive(Debug)]
struct RetryClock;

impl efr_stdx::time::Clock for RetryClock {
    fn now(&self) -> jiff::Timestamp {
        now()
    }

    fn sleep(&self, duration: std::time::Duration) -> efr_stdx::time::Sleep {
        if duration <= super::super::FRAME || duration == super::super::RECONNECT_PAUSE {
            return Box::pin(std::future::ready(()));
        }
        Box::pin(std::future::pending())
    }
}

/// The review finding: while a steer waited for efrd to come back, SIGTERM and SIGHUP
/// did nothing for up to 15 s. They end the command at once now, and the text of the
/// steer goes back to the shell.
#[tokio::test]
async fn sigterm_while_a_steer_waits_for_efrd_to_come_back_ends_at_once() {
    let setup = Setup::new();
    let terminate = Arc::new(crate::testing::TestTerminate::default());
    let ctx = Context { terminate: terminate.clone(), ..setup.context(true) };
    let keys = Arc::clone(&setup.keys);
    let (result, _) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        subscribed(&mut conn, 10).await;
        keys.type_bytes(b"keep it small\r").await;
        let (_, params) = steer_request(&mut conn).await;
        assert_eq!(params.text, "keep it small");
        drop(conn);
        // NOTE: the listener stays and accepts nothing, so the next connection waits
        // for its hello until the signal ends the command.
        terminate.trigger();
        drop(daemon);
    })
    .await;
    assert!(matches!(result, Err(CliError::Ended { .. })), "{result:?}");
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small"));
}

/// When efrd does not come back, what the view queued and steered goes back to the
/// shell with a note, because nothing says whether it will run.
#[tokio::test]
async fn when_efrd_does_not_come_back_what_the_view_sent_goes_back_to_the_shell() {
    let setup = Setup::new();
    let ctx = Context { clock: Arc::new(RetryClock), ..setup.context(true) };
    let keys = Arc::clone(&setup.keys);
    let (result, out) = run_row_restarting(&setup, &ctx, |daemon, _| async move {
        let mut conn = daemon.accept().await;
        subscribed(&mut conn, 10).await;
        tab(&mut conn, &keys, "then write the tests", turn_2(), 11).await;
        enter(&mut conn, &keys, "keep it small", 12).await;
        drop(daemon);
        drop(conn);
    })
    .await;
    assert!(matches!(result, Err(CliError::Client(_))), "{result:?}");
    assert!(out.contains("efrd did not come back"), "{out}");
    assert_eq!(setup.handed_back().as_deref(), Some("keep it small\nthen write the tests"));
}

/// Ctrl+X in the input row.
const CTRL_X: u8 = 0x18;

/// The next request, which must be `jobs.list` for the followed conversation; the
/// daemon answers with `jobs`.
async fn jobs_listed(conn: &mut Conn, jobs: Vec<efr_protocol::JobInfo>) {
    let (id, method) = conn.request().await;
    let Method::JobsList(params) = method else {
        panic!("expected jobs.list, got {}", method.name());
    };
    assert_eq!(params.conversation_id, Some(conversation()));
    conn.reply(id, &JobsListResult { jobs }).await;
}

#[tokio::test]
async fn view_stop_key_stops_job() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = Box::pin(run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "draft").await;
        keys.press(CTRL_X).await;
        // The newest running job: the list is newest first, and j4 ended.
        let mut ended = job(4, "cargo build");
        ended.state = JobState::Exited;
        jobs_listed(&mut conn, vec![ended, job(3, "npm run dev"), job(2, "sleep 9")]).await;
        shows(&seen, "stop job j3 (npm run dev)").await;
        keys.press(b'y').await;
        let (id, method) = conn.request().await;
        let Method::JobsStop(params) = method else {
            panic!("expected jobs.stop, got {}", method.name());
        };
        assert_eq!((params.conversation_id, params.job_id), (Some(conversation()), JobId::nth(3)));
        // The daemon answers once the job ended; its end comes as an event first.
        let end = Event::JobEnded {
            job_id: JobId::nth(3),
            state: JobState::Stopped,
            exit_code: None,
            stopped_by: Some(JobStopBy::User),
            output_bytes: 10,
            ran_secs: 60,
            tail: String::new(),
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
        conn.item(sub, &item(11, end)).await;
        let mut stopped = job(3, "npm run dev");
        stopped.state = JobState::Stopped;
        conn.reply(id, &JobsStopResult { job: stopped }).await;
        shows(&seen, "job j3 stopped by you").await;
        // The keys are the row's again, and its text stayed.
        keys.type_bytes(b"!").await;
        shows(&seen, "\u{203a} draft!").await;
        conn.item(sub, &item(12, turn_completed())).await;
        let frames = conn.until_closed().await;
        let interrupts = frames.iter().filter(|frame| {
            matches!(frame, ClientFrame::Request { method: Method::TurnInterrupt(_), .. })
        });
        assert_eq!(interrupts.count(), 0, "the stop key never interrupts the turn");
    }))
    .await;
    result.unwrap();
    assert!(out.contains("\u{2713} stopping job j3"), "{}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("draft!"));
}

#[tokio::test]
async fn stop_key_with_no_job_says_so() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.press(CTRL_X).await;
        let mut ended = job(1, "cargo build");
        ended.state = JobState::Exited;
        jobs_listed(&mut conn, vec![ended]).await;
        shows(&seen, "no job runs").await;
        conn.item(sub, &item(11, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("stop job"), "{}", readable(&out));
}

#[tokio::test]
async fn stop_key_question_n_lets_the_job_run() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.press(CTRL_X).await;
        jobs_listed(&mut conn, vec![job(3, "npm run dev")]).await;
        shows(&seen, "stop job j3").await;
        // A key that answers nothing waits; `n` says no.
        keys.press(b'x').await;
        keys.press(b'n').await;
        shows(&seen, "job j3 runs on").await;
        conn.item(sub, &item(11, turn_completed())).await;
        let frames = conn.until_closed().await;
        let stops = frames.iter().filter(|frame| {
            matches!(frame, ClientFrame::Request { method: Method::JobsStop(_), .. })
        });
        assert_eq!(stops.count(), 0, "n stops nothing");
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{2717} job j3 runs on"), "{}", readable(&out));
}

#[tokio::test]
async fn a_prompt_behind_a_turn_that_a_job_notice_started_says_so() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let wake: TurnId = "019a9b1c-3d00-7a10-8b20-0000000000f3".parse().unwrap();
    let notice = Event::JobNotice {
        conversation_id: conversation(),
        turn_id: wake,
        job_id: JobId::nth(1),
        notice_kind: efr_protocol::NoticeKind::Exited,
        woke: true,
        source_seq: Seq::new(3),
        not_user_input: true,
        text: "<job id=\"j1\">".to_owned(),
        facts: None,
    };
    let (result, out, _) =
        Box::pin(run_row_view(&setup, &ctx, queued_view(), |mut conn, seen| async move {
            let (id, method) = conn.request().await;
            let Method::ConversationHistory(_) = method else {
                panic!("expected conversation.history, got {}", method.name());
            };
            let page = ConversationHistoryResult {
                events: vec![crate::testing::envelope(4, notice)],
                next_cursor: None,
            };
            conn.reply(id, &page).await;
            let sub = subscribed(&mut conn, 10).await;
            // NOTE: the head row names the jobs of all notices of the turn, so it waits
            // for the event after them.
            conn.item(sub, &item(11, started(turn()))).await;
            shows(&seen, "a job notice started this turn (not your input)").await;
            conn.item(sub, &item(12, turn_completed())).await;
            conn.until_closed().await;
        }))
        .await;
    result.unwrap();
    assert_eq!(
        out.matches("\u{21aa} job j1: a job notice started this turn (not your input)").count(),
        1,
        "{}",
        readable(&out)
    );
}

#[tokio::test]
async fn a_stop_asked_as_the_turn_ends_still_reaches_efrd() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, _, _) = Box::pin(run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.press(CTRL_X).await;
        jobs_listed(&mut conn, vec![job(3, "npm run dev")]).await;
        shows(&seen, "stop job j3").await;
        keys.press(b'y').await;
        conn.item(sub, &item(11, turn_completed())).await;
        // The command waits for the stop before it ends: a dropped request would be
        // cancelled on the daemon.
        let (id, method) = request_after_cancels(&mut conn).await;
        let Method::JobsStop(params) = method else {
            panic!("expected jobs.stop, got {}", method.name());
        };
        assert_eq!(params.job_id, JobId::nth(3));
        let mut stopped = job(3, "npm run dev");
        stopped.state = JobState::Stopped;
        conn.reply(id, &JobsStopResult { job: stopped }).await;
        conn.until_closed().await;
    }))
    .await;
    result.unwrap();
}

/// Ctrl+B in the input row.
const CTRL_B: u8 = 0x02;

/// The shell call of the followed turn, which runs `command` in the sandbox, or
/// outside it with `contained` false.
fn shell_call(command: &str, contained: bool) -> Event {
    let Event::ToolCallStarted { turn_id, call_id, tool, input, manual_input, freeform, .. } =
        shell_started(command)
    else {
        unreachable!("shell_started makes a tool call start");
    };
    let launch = if contained { Some(efr_protocol::Launch::contained()) } else { None };
    Event::ToolCallStarted { turn_id, call_id, tool, input, manual_input, launch, freeform }
}

/// The next request, which must be `call.background` for the test's call; it sends
/// `confirm`.
async fn background_request(conn: &mut Conn, confirm: Option<u64>) -> RequestId {
    let (id, method) = conn.request().await;
    let Method::CallBackground(params) = method else {
        panic!("expected call.background, got {}", method.name());
    };
    assert_eq!(
        (params.conversation_id, params.call_id, params.confirm),
        (conversation(), call(), confirm)
    );
    id
}

/// What efrd records when it moved the test's call to job `n` after 42 s.
fn moved_job(n: u32, command: &str) -> Event {
    let mut info = job(n, command);
    info.ends_by = info.started_at + jiff::SignedDuration::from_mins(60);
    info.moved_from = Some(efr_protocol::MovedCall {
        call_id: call(),
        turn_id: turn(),
        after_secs: 42,
        exits: Vec::new(),
        launcher: false,
    });
    Event::JobStarted {
        turn_id: turn(),
        call_id: call(),
        job: info,
        launcher_pid: 4242,
        launcher_start: 99,
    }
}

/// The end of the moved call: efrd answers the model with the moved text.
fn moved_call_completed() -> Event {
    Event::ToolCallCompleted {
        turn_id: turn(),
        call_id: call(),
        output: "[the user moved this command to the background after 42s: job j1.]".to_owned(),
        truncated: false,
        is_error: false,
        exit_code: None,
        sandbox: None,
        refusal: None,
        changes: None,
        diff: None,
        proof: None,
        quiet: false,
        left_running: false,
        attachments: Vec::new(),
        refusal_kind: None,
        interrupted: false,
    }
}

/// A preview of efrd for a move of `command` outside the sandbox.
fn preview(token: u64, command: &str, max_minutes: u32) -> efr_protocol::CallBackgroundResult {
    efr_protocol::CallBackgroundResult::Preview {
        token,
        command: command.to_owned(),
        max_minutes,
        exits: Vec::new(),
    }
}

/// Counts the requests of `frames` that `pick` matches.
fn count_requests(frames: &[ClientFrame], pick: impl Fn(&Method) -> bool) -> usize {
    frames
        .iter()
        .filter(|frame| matches!(frame, ClientFrame::Request { method, .. } if pick(method)))
        .count()
}

/// The number of `call.background` requests in `frames`.
fn moves(frames: &[ClientFrame]) -> usize {
    count_requests(frames, |method| matches!(method, Method::CallBackground(_)))
}

#[tokio::test]
async fn ctrl_b_moves_a_contained_call_at_once_whatever_the_row_holds() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("cargo build", true))).await;
        shows(&seen, "$ ").await;
        keys.type_bytes(b"draft").await;
        shows(&seen, "draft").await;
        // NOTE: with text in the row, Ctrl+B still moves the call; the text stays.
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.item(sub, &item(12, moved_job(1, "cargo build"))).await;
        conn.item(sub, &item(13, moved_call_completed())).await;
        let moved = efr_protocol::CallBackgroundResult::Moved { job_id: JobId::nth(1) };
        conn.reply(id, &moved).await;
        shows(&seen, "$ cargo build  moved to job j1").await;
        keys.type_bytes(b"!").await;
        shows(&seen, "\u{203a} draft!").await;
        conn.item(sub, &item(14, turn_completed())).await;
        let frames = conn.until_closed().await;
        let interrupts =
            count_requests(&frames, |method| matches!(method, Method::TurnInterrupt(_)));
        assert_eq!(interrupts, 0, "the background key never interrupts the turn");
    })
    .await;
    result.unwrap();
    // The line of the job, under the call's result; the screen is 80 columns wide.
    let line = "job j1 \u{b7} $SCRATCH/jobs/j1.out";
    assert!(out.contains(line), "{}", readable(&out));
    assert!(!out.contains("this command to the background"), "no question: {}", readable(&out));
    // NOTE: the outcome line of the turn has its own mark.
    let marked =
        out.lines().filter(|line| !line.contains(" done")).any(|line| line.contains('\u{2713}'));
    assert!(!marked, "no check mark for a moved call: {}", readable(&out));
    assert_eq!(setup.handed_back().as_deref(), Some("draft!"));
}

#[tokio::test]
async fn ctrl_b_asks_before_it_moves_a_call_outside_the_sandbox() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("rsync -a src/ host:dst/", false))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.reply(id, &preview(77, "rsync -a src/ host:dst/", 60)).await;
        shows(&seen, "move this command to the background").await;
        shows(&seen, "it keeps running with your full rights after the turn, for up to 60 minutes")
            .await;
        // A key that answers nothing waits; `y` moves with the preview's token.
        keys.press(b'x').await;
        keys.press(b'y').await;
        let id = background_request(&mut conn, Some(77)).await;
        conn.item(sub, &item(12, moved_job(1, "rsync -a src/ host:dst/"))).await;
        conn.item(sub, &item(13, moved_call_completed())).await;
        let moved = efr_protocol::CallBackgroundResult::Moved { job_id: JobId::nth(1) };
        conn.reply(id, &moved).await;
        shows(&seen, "$ rsync -a src/ host:dst/  moved to job j1").await;
        conn.item(sub, &item(14, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{2713} moving the command to the background"), "{}", readable(&out));
}

#[tokio::test]
async fn n_to_the_move_question_sends_nothing_and_the_call_runs_on() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("make deploy", false))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.reply(id, &preview(5, "make deploy", 60)).await;
        shows(&seen, "move this command to the background").await;
        keys.press(b'n').await;
        shows(&seen, "the command runs on here").await;
        conn.item(sub, &item(12, shell_completed(0))).await;
        conn.item(sub, &item(13, turn_completed())).await;
        let frames = conn.until_closed().await;
        assert_eq!(moves(&frames), 0, "n moves nothing");
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{2717} the command runs on here"), "{}", readable(&out));
}

#[tokio::test]
async fn move_question_lists_the_job_exits() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let mut exit =
        crate::testing::exit_info(&[efr_protocol::ExitKind::Write], efr_protocol::Launch::Direct);
    exit.facts = vec!["a job asks in cautious".to_owned()];
    let (result, out, _) = Box::pin(run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("./gen.sh > out.txt", false))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        let preview = efr_protocol::CallBackgroundResult::Preview {
            token: 9,
            command: "./gen.sh > out.txt".to_owned(),
            max_minutes: 30,
            exits: vec![exit],
        };
        conn.reply(id, &preview).await;
        shows(&seen, "as a job: write; efr: a job asks in cautious").await;
        keys.press(b'n').await;
        shows(&seen, "the command runs on here").await;
        conn.item(sub, &item(12, shell_completed(0))).await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    }))
    .await;
    result.unwrap();
    assert!(out.contains("for up to 30 minutes"), "{}", readable(&out));
}

#[tokio::test]
async fn a_refused_move_is_a_note_and_the_call_runs_on() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("read -r x", true))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.fail(id, ErrorBody::new(ErrorCode::Invalid, "the command waits for input")).await;
        shows(&seen, "the command was not moved: the command waits for input").await;
        conn.item(sub, &item(12, shell_completed(0))).await;
        conn.item(sub, &item(13, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{2713}"), "the call ends as usual: {}", readable(&out));
}

#[tokio::test]
async fn ctrl_b_with_no_running_shell_call_says_so_and_sends_nothing() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.press(CTRL_B).await;
        shows(&seen, "no running shell call or command left").await;
        conn.item(sub, &item(11, turn_completed())).await;
        let frames = conn.until_closed().await;
        assert_eq!(moves(&frames), 0);
    })
    .await;
    result.unwrap();
    assert!(out.contains(crate::format::jobs::NO_CALL), "{}", readable(&out));
}

#[tokio::test]
async fn a_call_that_ends_while_its_move_question_waits_closes_the_question() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("make deploy", false))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.reply(id, &preview(5, "make deploy", 60)).await;
        shows(&seen, "move this command to the background").await;
        conn.item(sub, &item(12, shell_completed(0))).await;
        shows(&seen, "the command ended; nothing moved").await;
        // The keys are the row's again: a `y` now is text, not an answer.
        keys.press(b'y').await;
        shows(&seen, "\u{203a} y").await;
        conn.item(sub, &item(13, turn_completed())).await;
        let frames = conn.until_closed().await;
        assert_eq!(moves(&frames), 0, "no confirm after the end");
    })
    .await;
    result.unwrap();
    assert!(out.contains("\u{2717} the command ended; nothing moved"), "{}", readable(&out));
}

#[tokio::test]
async fn ctrl_b_moves_a_call_that_keeps_its_keys_and_n_gives_them_back_to_it() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("rsync -a src/ host:dst/", false))).await;
        shows(&seen, "$ ").await;
        // The call may ask for a password: after the `y`, efr keeps the keys for it.
        let request = Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: "shell: rsync -a src/ host:dst/".to_owned(),
            diff_preview: None,
            interactive: true,
            exit: None,
            expires_in_secs: None,
            local_only: false,
            reason: None,
        };
        conn.item(sub, &item(12, request)).await;
        shows(&seen, "y allow").await;
        keys.press(b'y').await;
        approval_answer(&mut conn, ApprovalDecision::Allow).await;
        let resolved = Event::ApprovalResolved {
            turn_id: turn(),
            call_id: call(),
            decision: ApprovalDecision::Allow,
            origin: Origin::Shell,
        };
        conn.item(sub, &item(13, resolved)).await;
        // The answer's event came first once its output shows.
        conn.item(sub, &item(14, shell_output("receiving file list"))).await;
        shows(&seen, "receiving file list").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.reply(id, &preview(3, "rsync -a src/ host:dst/", 60)).await;
        shows(&seen, "move this command to the background").await;
        keys.press(b'n').await;
        shows(&seen, "the command runs on here").await;
        // The keys are the call's again: typed ahead, they start its visible answer and
        // never reach the row.
        keys.type_bytes(b"Y").await;
        conn.item(sub, &item(15, shell_output("Continue? [Y/n] "))).await;
        conn.item(sub, &item(16, input_changed(InputWait::Visible))).await;
        shows(&seen, "\u{203a} Y").await;
        keys.type_bytes(b"es\r").await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "Yes");
        conn.reply(id, &InputRespondResult {}).await;
        shows(&seen, "answer sent").await;
        conn.item(sub, &item(17, input_changed(InputWait::None))).await;
        conn.item(sub, &item(18, shell_completed(0))).await;
        conn.item(sub, &item(19, turn_completed())).await;
        let frames = conn.until_closed().await;
        let steers = count_requests(&frames, |method| matches!(method, Method::TurnSteer(_)));
        assert_eq!(steers, 0, "nothing typed for the call went as a steer");
        assert_eq!(moves(&frames), 0, "n moves nothing");
    })
    .await;
    result.unwrap();
    // NOTE: the answer line's echo starts with the same mark as the row.
    let asked = out.find("the command waits for input").unwrap_or(out.len());
    let before = bare(&out[..asked]);
    assert!(!before.contains("\u{203a} Y"), "the row never held the answer: {}", readable(&out));
    assert_eq!(setup.handed_back(), None, "no text goes back to the shell");
}

#[tokio::test]
async fn a_wait_while_the_move_question_shows_ends_the_question_and_asks_for_the_answer() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("./deploy.sh", false))).await;
        shows(&seen, "$ ").await;
        keys.press(CTRL_B).await;
        let id = background_request(&mut conn, None).await;
        conn.reply(id, &preview(4, "./deploy.sh", 60)).await;
        shows(&seen, "move this command to the background").await;
        conn.item(sub, &item(12, shell_output("Proceed? [y/N] "))).await;
        conn.item(sub, &item(13, input_changed(InputWait::Visible))).await;
        shows(&seen, "the command waits for input; nothing moved").await;
        // The `y` answers the command now, not the question.
        keys.type_bytes(b"y\r").await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "y");
        conn.reply(id, &InputRespondResult {}).await;
        shows(&seen, "answer sent").await;
        conn.item(sub, &item(14, input_changed(InputWait::None))).await;
        conn.item(sub, &item(15, shell_completed(0))).await;
        conn.item(sub, &item(16, turn_completed())).await;
        let frames = conn.until_closed().await;
        assert_eq!(moves(&frames), 0, "no confirm after the wait");
    })
    .await;
    result.unwrap();
    assert!(
        out.contains("\u{2717} the command waits for input; nothing moved"),
        "{}",
        readable(&out)
    );
}

#[tokio::test]
async fn ctrl_b_at_the_answer_line_says_the_call_waits_and_sends_nothing() {
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, shell_call("printf 'name: '; read -r x", true))).await;
        conn.item(sub, &item(12, shell_output("name: "))).await;
        conn.item(sub, &item(13, input_changed(InputWait::Visible))).await;
        // NOTE: the answer line, not the input row, which starts with the same mark.
        shows(&seen, "enter answers").await;
        keys.type_bytes(b"a").await;
        shows(&seen, "\u{203a} a").await;
        keys.press(CTRL_B).await;
        shows(&seen, "the command was not moved: the command waits for input").await;
        // The key went into no answer: the line holds only what was typed.
        keys.type_bytes(b"b\r").await;
        let (id, params) = input_respond(&mut conn).await;
        assert_eq!(params.text.expose_secret(), "ab");
        conn.reply(id, &InputRespondResult {}).await;
        shows(&seen, "answer sent").await;
        conn.item(sub, &item(14, input_changed(InputWait::None))).await;
        conn.item(sub, &item(15, shell_completed(0))).await;
        conn.item(sub, &item(16, turn_completed())).await;
        let frames = conn.until_closed().await;
        assert_eq!(moves(&frames), 0, "a call that waits for input never moves");
    })
    .await;
    result.unwrap();
    assert!(out.contains("the command waits for input; answer it first"), "{}", readable(&out));
}

/// What the last frame of a turn writes to turn bracketed paste off.
const PASTE_OFF: &str = "\x1b[?2004l";

/// The finding of the streaming plan (slice 1): the end of a turn stopped the key reader
/// first, and its thread saw the stop only after a read timeout of a tenth of a second,
/// so the last frame and the shell's prompt waited 0 to 104 ms. The last frame goes out
/// first now. The clock never moves and the test holds the stop of the reader: only a
/// frame that goes out before the reader stops can show.
#[tokio::test]
async fn the_last_frame_goes_out_before_the_key_reader_stops() {
    let setup = Setup::new();
    let ctx = Context { clock: TestClock::starting_at(now()).shared(), ..setup.context(true) };
    let (keys, queue) = mpsc::channel(4);
    let (restored, done) = oneshot::channel::<()>();
    let reader = KeyReader::held(queue, done);
    let stopping = reader.stop_flag();
    let daemon = setup.env.listen();
    let (mut out, captured) = capture();
    let seen = captured.clone();
    let mut view = started_view().with_input();
    let client = async {
        let client = ctx.connect(Origin::Shell, None).await.unwrap();
        let row = Row { compose: compose(), reader, origin: Origin::Shell };
        follow(&ctx, &client, &mut out, &mut view, target(), Some(row)).await
    };
    let script = async move {
        let mut conn = daemon.accept().await;
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, completed("Done."))).await;
        conn.item(sub, &item(12, turn_completed())).await;
        shows_on(&seen, Stream::Stdout, |out| out.contains(PASTE_OFF)).await;
        assert!(bare(&seen.stdout()).contains("Done."), "{}", readable(&seen.stdout()));
        Wait::new("the stop of the key reader").until(|| stopping()).await.unwrap();
        // A key that the reader read while it stopped still goes into the row, and so
        // back to the shell.
        keys.send(Read::Key(Key::Byte(b'x'))).await.unwrap();
        drop(keys);
        drop(restored);
        conn.until_closed().await;
    };
    let (result, ()) = tokio::join!(client, script);
    result.unwrap();
    assert_eq!(setup.handed_back().as_deref(), Some("x"));
}

/// Tab on a row whose text names a file that cannot attach queues nothing: the note
/// says why, and the text stays in the row and goes back to the shell. Enter steers
/// with the text and says that a steer takes no attachment.
#[tokio::test]
async fn a_file_that_cannot_attach_keeps_the_text_of_tab_in_the_row() {
    let setup = Setup::new();
    let shot = setup.dir.path().join("shot.png");
    std::fs::write(&shot, b"png!").unwrap();
    let text = format!("look at @{}", shot.display());
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let typed = text.clone();
    let (result, out, _) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        keys.type_bytes(format!("{typed}\t").as_bytes()).await;
        shows(&seen, "not attached: efrd does not take attachments").await;
        keys.press(b'\r').await;
        let (id, params) = steer_request(&mut conn).await;
        assert_eq!(params.text, typed);
        conn.reply(id, &TurnSteerResult { turn_id: turn(), seq: Seq::new(11), queued: false })
            .await;
        shows(&seen, "attachments go with a prompt, not with a steer").await;
        keys.type_bytes(format!("{typed}\t").as_bytes()).await;
        shows_where(&seen, |shown| shown.matches("not attached:").count() == 2).await;
        conn.item(sub, &item(12, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    assert!(!out.contains("queued  look at"), "{}", readable(&out));
    // The steer that no model call read goes back too, before the text of the row.
    assert_eq!(setup.handed_back(), Some(format!("{text}\n{text}")));
}

/// The start of the followed turn in `auto` mode, whose reads fold.
fn started_auto() -> Event {
    let settings = efr_protocol::EffectiveSettings {
        mode: Mode::Auto,
        model: "claude-opus-5-5".to_owned(),
        effort: None,
        provider: None,
        many_accounts: false,
        overridden: efr_protocol::OverriddenSettings::default(),
        fallback: None,
        default_effort: None,
        mode_pick: None,
    };
    let mut event = started(turn());
    if let Event::TurnStarted { settings: slot, .. } = &mut event {
        *slot = Some(settings);
    }
    event
}

/// The read of `path` as call `n` of the followed turn, started and ended: a call that
/// folds.
fn read(n: u8, path: &str) -> [Event; 2] {
    let call_id: efr_protocol::CallId =
        format!("019a9b1c-3d00-7a10-8b20-0000000002{n:02x}").parse().unwrap();
    let started = Event::ToolCallStarted {
        turn_id: turn(),
        call_id,
        tool: "read_file".to_owned(),
        input: serde_json::json!({ "path": format!("/home/user/project/{path}") }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    let ended = Event::ToolCallCompleted {
        turn_id: turn(),
        call_id,
        output: String::new(),
        truncated: false,
        is_error: false,
        exit_code: None,
        sandbox: None,
        refusal: None,
        changes: None,
        diff: None,
        proof: None,
        quiet: false,
        left_running: false,
        attachments: Vec::new(),
        refusal_kind: None,
        interrupted: false,
    };
    [started, ended]
}

/// True when the newest frame in `shown` shows the view of Ctrl+O: the newest key of
/// Ctrl+O in the hint is `ctrl+o less`.
fn opened(shown: &str) -> bool {
    shown.rfind("ctrl+o less") > shown.rfind("ctrl+o all")
}

/// Ctrl+O (byte 0x0f) in the input row opens and closes the newest run of folded calls
/// in full in the live zone: a press with no run opens nothing, a second press closes
/// the view, and an open view follows the newest run. While a card holds the keys the
/// view hides and the key goes to the card, which ignores it. The view closes at the
/// end of the turn, and nothing of it stays on the screen.
#[tokio::test]
async fn ctrl_o_toggles_the_newest_fold_and_a_card_keeps_the_key() {
    const HEAD: &str = "ctrl+o \u{b7} the";
    let setup = Setup::new();
    let ctx = setup.context(true);
    let keys = Arc::clone(&setup.keys);
    let (result, out, raw) = run_row(&setup, &ctx, |mut conn, seen| async move {
        let sub = subscribed(&mut conn, 10).await;
        conn.item(sub, &item(11, started_auto())).await;
        shows(&seen, "enter steer").await;
        // No run yet: the key opens nothing, and the row takes the next key.
        keys.press(0x0f).await;
        keys.type_bytes(b"a").await;
        shows(&seen, "\u{203a} a").await;
        keys.press(0x7f).await;
        let [started, ended] = read(1, "src/a.rs");
        conn.item(sub, &item(12, started)).await;
        conn.item(sub, &item(13, ended)).await;
        shows(&seen, "\u{2713} read src/a.rs").await;
        keys.press(0x0f).await;
        shows_where(&seen, |shown| opened(shown) && shown.contains(HEAD)).await;
        keys.press(0x0f).await;
        shows_where(&seen, |shown| !opened(shown) && shown.contains(HEAD)).await;
        // The view opens again and follows the read that joins the run.
        keys.press(0x0f).await;
        shows_where(&seen, opened).await;
        let [started, ended] = read(2, "src/b.rs");
        conn.item(sub, &item(14, started)).await;
        conn.item(sub, &item(15, ended)).await;
        shows_where(&seen, |shown| {
            shown.rfind(HEAD).is_some_and(|at| shown[at..].contains("read src/b.rs"))
        })
        .await;
        // A card: the view hides, and the key goes to the card, which ignores it.
        conn.item(sub, &item(16, approval())).await;
        shows(&seen, "y allow").await;
        keys.press(0x0f).await;
        keys.press(b'y').await;
        approval_answer(&mut conn, ApprovalDecision::Allow).await;
        shows(&seen, "\u{203a} allow").await;
        shows_where(&seen, |shown| after(shown, "\u{203a} allow").contains(HEAD)).await;
        keys.press(0x0f).await;
        shows_where(&seen, |shown| !opened(after(shown, "\u{203a} allow"))).await;
        keys.press(0x0f).await;
        shows_where(&seen, |shown| opened(after(shown, "\u{203a} allow"))).await;
        conn.item(sub, &item(17, turn_completed())).await;
        conn.until_closed().await;
    })
    .await;
    result.unwrap();
    // NOTE: the frame of the card showed no view.
    let card = after(&out, "y allow");
    let answered = card.find("\u{203a} allow").unwrap();
    assert!(!card[..answered].contains(HEAD), "{}", readable(&out));
    // NOTE: the scrollback holds the folded rows and no row of the view.
    let mut screen = crate::testing::Grid::new(80);
    screen.write(&raw);
    let rows = screen.lines();
    assert!(!rows.iter().any(|row| row.contains(HEAD)), "{rows:#?}");
    assert!(rows.iter().any(|row| row.contains("read src/a.rs")), "{rows:#?}");
    assert_eq!(setup.handed_back(), None);
}
