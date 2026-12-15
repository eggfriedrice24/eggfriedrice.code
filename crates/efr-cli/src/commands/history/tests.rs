use std::path::{Path, PathBuf};

use efr_protocol::{
    ApprovalDecision, BlockReason, Blocked, ChainStep, CommandId, CompactionTrigger,
    ConversationHistoryResult, ConversationStatus, ConversationSummary, ConversationsListResult,
    EffectiveSettings, ErrorBody, ErrorCode, Event, EventEnvelope, ExitFacts, ExitInfo, ExitKind,
    ExitSource, JudgeKind, Launch, Method, Mode, ModeFallback, Origin, OverriddenSettings,
    PageCursor, PauseReason, Presence, PresenceSource, QuestionId, ReportedFile, Risk,
    SandboxSummary, Scope, Seq, SurfaceChange, TurnSettings, Verdict,
};
use efr_render::RenderOptions;
use jiff::tz::TimeZone;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{Shown, transcript};
use crate::error::Exit;
use crate::run;
use crate::testing::{
    CONVERSATION, FAILED_UNITS, FROM_SRC, TestEnv, call, capture, command, compaction,
    conversation, envelope, exit_info, exit_record, now, program_fact, readable, turn,
};

/// The time zone of the tests.
static UTC: TimeZone = TimeZone::UTC;

/// A transcript in `options`: not verbose, no home, in UTC, no head, with file links.
fn shown_in(options: &RenderOptions) -> Shown<'_> {
    Shown {
        options,
        verbose: false,
        last: false,
        home: None,
        scratch_root: None,
        zone: &UTC,
        head: None,
        file_links: true,
        links: None,
        last_undone: false,
    }
}

/// The transcript of `page`, not verbose.
fn show(page: &ConversationHistoryResult, options: &RenderOptions) -> String {
    transcript(conversation(), page, &shown_in(options))
}

fn summary(id: &str) -> ConversationSummary {
    ConversationSummary {
        id: id.parse().unwrap(),
        title: Some("check nginx".to_owned()),
        status: ConversationStatus::Idle,
        attention: None,
        created_at: now(),
        updated_at: now(),
        last_seq: Seq::new(9),
        cwd: None,
        scope: None,
        tty: None,
    }
}

fn events() -> Vec<EventEnvelope> {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    vec![
        envelope(
            1,
            Event::PromptQueued {
                turn_id: turn(),
                command_id,
                text: "is nginx\nhealthy?".to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        ),
        envelope(
            2,
            Event::ToolCallStarted {
                turn_id: turn(),
                call_id: call(),
                tool: "shell".to_owned(),
                input: json!({ "command": "systemctl status nginx" }),
                manual_input: true,
                launch: None,
                freeform: false,
            },
        ),
        envelope(
            3,
            Event::ApprovalRequested {
                turn_id: turn(),
                call_id: call(),
                summary: "run systemctl restart nginx".to_owned(),
                diff_preview: None,
                interactive: false,
                exit: None,
                expires_in_secs: None,
                local_only: false,
                reason: None,
            },
        ),
        envelope(
            4,
            Event::ApprovalResolved {
                turn_id: turn(),
                call_id: call(),
                decision: ApprovalDecision::Allow,
                origin: Origin::Phone,
            },
        ),
        envelope(
            5,
            Event::AssistantMessageUpdated {
                turn_id: turn(),
                index: 0,
                offset: 0,
                delta: "It is".to_owned(),
            },
        ),
        envelope(
            6,
            Event::AssistantMessageCompleted {
                turn_id: turn(),
                index: 0,
                text: "It is **running** again.".to_owned(),
            },
        ),
        envelope(
            7,
            Event::AssistantMessageUpdated {
                turn_id: turn(),
                index: 1,
                offset: 0,
                delta: "Cut off".to_owned(),
            },
        ),
        envelope(
            8,
            Event::AssistantMessageUpdated {
                turn_id: turn(),
                index: 1,
                offset: 7,
                delta: " mid".to_owned(),
            },
        ),
        envelope(
            9,
            Event::TurnInterrupted {
                turn_id: turn(),
                usage: None,
                context: None,
                changes: None,
                undo: None,
                stopped_call: None,
            },
        ),
    ]
}

#[test]
fn a_transcript_on_a_terminal() {
    let page = ConversationHistoryResult { events: events(), next_cursor: None };
    insta::assert_snapshot!(readable(&show(&page, &RenderOptions::new(60))));
}

#[test]
fn a_raw_transcript_with_an_earlier_page() {
    let page =
        ConversationHistoryResult { events: events(), next_cursor: Some(PageCursor::new("c-1")) };
    let options = RenderOptions::new(60).with_terminal(false);
    insta::assert_snapshot!(show(&page, &options));
}

#[test]
fn a_failed_turn_shows_its_message_safely() {
    let page = ConversationHistoryResult {
        events: vec![envelope(
            1,
            Event::TurnFailed {
                turn_id: turn(),
                error: ErrorBody::new(ErrorCode::Internal, "boom\u{1b}[2J"),
                usage: None,
                context: None,
                changes: None,
                undo: None,
                account_out: None,
            },
        )],
        next_cursor: None,
    };
    let text = show(&page, &RenderOptions::new(60).with_terminal(false));
    // NOTE: the reason stands under the outcome, as in the view (TM-Endings 21).
    assert!(text.ends_with("\u{2717} failed\n    boom\u{241b}[2J\n"), "{text}");
}

#[test]
fn a_raw_transcript_writes_a_citation_mark_as_its_number() {
    let page = ConversationHistoryResult {
        events: vec![envelope(
            1,
            Event::AssistantMessageCompleted {
                turn_id: turn(),
                index: 0,
                text: "It runs [[1]](<https://a.org/>).".to_owned(),
            },
        )],
        next_cursor: None,
    };
    let text = show(&page, &RenderOptions::new(60).with_terminal(false));
    assert!(text.ends_with("  It runs [1].\n"), "{text}");
}

/// TM-Accounts 7: the reason of an account that was out stays on the row of the
/// outcome, muted; the offer is not repeated.
#[test]
fn a_turn_whose_account_was_out_keeps_its_reason_and_not_the_offer() {
    let out = efr_protocol::AccountOut {
        provider: "openai-subscription".to_owned(),
        label: None,
        model: "gpt-6.1-sol".to_owned(),
        reached: efr_protocol::LimitReached {
            kind: efr_protocol::LimitKind::Usage,
            resets_at: Some(now() + jiff::SignedDuration::from_mins(140)),
        },
        others: vec![efr_protocol::OtherAccount {
            provider: "openai-subscription.b".to_owned(),
            label: None,
            state: efr_protocol::AccountState::Ready,
            resets_at: None,
        }],
        others_full: None,
    };
    let page = ConversationHistoryResult {
        events: vec![envelope(
            1,
            Event::TurnFailed {
                turn_id: turn(),
                error: ErrorBody::new(ErrorCode::Busy, "the account reached the usage limit"),
                usage: None,
                context: None,
                changes: None,
                undo: None,
                account_out: Some(out),
            },
        )],
        next_cursor: None,
    };
    let piped = show(&page, &RenderOptions::new(100).with_terminal(false));
    assert!(
        piped.ends_with(
            "\u{2717} failed  the ChatGPT plan reached its usage limit (resets 14:20)\n"
        ),
        "{piped}"
    );
    assert!(!piped.contains(",model"), "{piped}");
    insta::assert_snapshot!(readable(&show(&page, &RenderOptions::new(100))), @r"
    \e[1m(no title)\e[0m \e[2m· 019a9b1c · 0 turns\e[0m

      \e[1;31m✗\e[0m \e[1;31mfailed\e[0m  \e[2mthe ChatGPT plan reached its usage limit (resets 14:20)\e[0m
    ");
}

#[tokio::test]
async fn history_without_a_conversation_lists_them() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        let Method::ConversationsList(params) = method else { panic!("expected a list") };
        assert_eq!(params.limit, Some(5));
        let list = ConversationsListResult {
            conversations: vec![summary(CONVERSATION)],
            next_cursor: None,
        };
        conn.reply(id, &list).await;
        conn.until_closed().await;
    };
    let line = command(&["history", "--list", "--limit", "5"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    // An idle conversation has no word in the column of the row states.
    let expected = format!("{CONVERSATION}  {:<22}  {:>11}  check nginx\n", "", "just now");
    assert_eq!(captured.stdout(), expected);
}

/// Answers the next request, which must be `conversations.recent`, with no row: the
/// head of the transcript then says what its page knows.
async fn answer_recent(conn: &mut crate::testing::Conn) {
    let (id, method) = conn.request().await;
    assert!(matches!(method, Method::ConversationsRecent(_)), "{}", method.name());
    conn.reply(id, &efr_protocol::ConversationsRecentResult::default()).await;
}

#[tokio::test]
async fn history_of_a_whole_id_asks_for_its_events() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        let Method::ConversationHistory(params) = method else { panic!("expected history") };
        assert_eq!(params.conversation_id, conversation());
        assert_eq!(params.cursor, Some(PageCursor::new("c-1")));
        conn.reply(id, &ConversationHistoryResult::default()).await;
        answer_recent(&mut conn).await;
        conn.until_closed().await;
    };
    let line = command(&["history", CONVERSATION, "--cursor", "c-1"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    // NOTE: efrd names the conversation in no recent row, and the page has no turn.
    assert_eq!(captured.stdout(), "(no title) - 019a9b1c - 0 turns\n\n");
}

#[tokio::test]
async fn history_matches_the_start_of_an_id() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, _captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, _) = conn.request().await;
        let list = ConversationsListResult {
            conversations: vec![
                summary("019a9b1c-3d00-7a10-8b20-000000000001"),
                summary("029a9b1c-3d00-7a10-8b20-000000000002"),
            ],
            next_cursor: None,
        };
        conn.reply(id, &list).await;
        let (id, method) = conn.request().await;
        assert!(
            matches!(method, Method::ConversationHistory(ref p) if p.conversation_id == conversation())
        );
        conn.reply(id, &ConversationHistoryResult::default()).await;
        answer_recent(&mut conn).await;
        conn.until_closed().await;
    };
    let line = command(&["history", "019A9B"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
}

#[tokio::test]
async fn an_ambiguous_start_of_an_id_is_a_usage_error() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, _) = conn.request().await;
        let list = ConversationsListResult {
            conversations: vec![
                summary("019a9b1c-3d00-7a10-8b20-000000000001"),
                summary("019a9b1c-3d00-7a10-8b20-000000000002"),
            ],
            next_cursor: None,
        };
        conn.reply(id, &list).await;
        conn.until_closed().await;
    };
    let line = command(&["history", "019a9b1c"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Usage);
    assert_eq!(
        captured.stderr(),
        "efr: \"019a9b1c\" matches 2 conversations; type more of the id\n"
    );
}

#[tokio::test]
async fn a_start_of_an_id_that_matches_nothing_fails() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, _) = conn.request().await;
        conn.reply(id, &ConversationsListResult::default()).await;
        conn.until_closed().await;
    };
    let line = command(&["history", "beef"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(captured.stderr(), "efr: no conversation matches \"beef\"\n");
}

#[tokio::test]
async fn a_very_short_start_of_an_id_matches_nothing_without_asking() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, _captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        assert_eq!(conn.until_closed().await, []);
    };
    let line = command(&["history", "01"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::DaemonError);
}

#[test]
fn each_turn_shows_its_mode_model_and_effort_after_its_prompt() {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let prompt = |seq: u64, text: &str| {
        envelope(
            seq,
            Event::PromptQueued {
                turn_id: turn(),
                command_id,
                text: text.to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        )
    };
    let started = |seq: u64, settings: Option<EffectiveSettings>| {
        envelope(
            seq,
            Event::TurnStarted {
                turn_id: turn(),
                cwd: "/home/user".into(),
                scope: Scope::Machine,
                settings,
                unread_attachments: Vec::new(),
            },
        )
    };
    let auto = EffectiveSettings {
        mode: Mode::Auto,
        model: "gpt-5.4".to_owned(),
        effort: Some("high".to_owned()),
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings { mode: true, ..OverriddenSettings::default() },
        fallback: None,
        default_effort: None,
        mode_pick: None,
    };
    let cautious = EffectiveSettings {
        mode: Mode::Cautious,
        model: "gpt-5.5".to_owned(),
        effort: None,
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        // NOTE: no effort sent: the line names the model's default (TM-Commands 4).
        default_effort: Some("medium".to_owned()),
        mode_pick: None,
    };
    // NOTE: TM-Accounts 7 (D1): the default ChatGPT plan has a name only while another
    // account lists the model too.
    let plan = |many_accounts: bool| EffectiveSettings {
        mode: Mode::Cautious,
        model: "gpt-6.1-sol".to_owned(),
        effort: Some("medium".to_owned()),
        provider: Some("openai-subscription".to_owned()),
        many_accounts,
        overridden: OverriddenSettings::default(),
        fallback: None,
        default_effort: None,
        mode_pick: None,
    };
    let page = ConversationHistoryResult {
        events: vec![
            prompt(1, "an old turn"),
            started(2, None),
            prompt(3, "build it"),
            started(4, Some(auto)),
            prompt(5, "and check"),
            started(6, Some(cautious)),
            prompt(7, "while b runs the model too"),
            started(8, Some(plan(true))),
            prompt(9, "on the plan alone"),
            started(10, Some(plan(false))),
        ],
        next_cursor: None,
    };

    let text = show(&page, &RenderOptions::new(60).with_terminal(false));

    insta::assert_snapshot!(text);
}

/// A turn in `auto` that fell back, then the sandbox's events of one call.
fn sandbox_events() -> Vec<EventEnvelope> {
    let question: QuestionId = "019a9b1c-3d00-7a10-8b20-0000000000d1".parse().unwrap();
    let settings = EffectiveSettings {
        mode: Mode::Cautious,
        model: "gpt-5.5".to_owned(),
        effort: None,
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: Some(ModeFallback { asked: Mode::Auto, reason: "Landlock ABI 6".to_owned() }),
        default_effort: None,
        mode_pick: None,
    };
    let facts = ExitFacts {
        programs: vec![program_fact("sudo", "/usr/bin/sudo")],
        refusals_in_a_row: 1,
        ..ExitFacts::default()
    };
    let record = exit_record("sudo pacman -Syu", facts);
    let change = |path: &str| SurfaceChange {
        path: PathBuf::from(path),
        rule: "commondir_in_main_git_dir".to_owned(),
        key: Some("core.fsmonitor".to_owned()),
        quarantined: true,
        does: None,
        dir: false,
    };
    let events = vec![
        Event::TurnStarted {
            turn_id: turn(),
            cwd: "/home/user/project".into(),
            scope: Scope::Machine,
            settings: Some(settings),
            unread_attachments: Vec::new(),
        },
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "cargo add serde" }),
            manual_input: true,
            launch: Some(Launch::contained()),
            freeform: false,
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: String::new(),
            truncated: false,
            is_error: false,
            exit_code: Some(101),
            sandbox: Some(SandboxSummary {
                confined: true,
                blocked: vec![Blocked {
                    host: "index.crates.io".to_owned(),
                    port: 443,
                    reason: BlockReason::NotAllowed,
                    count: 1,
                }],
                ..SandboxSummary::default()
            }),
            refusal: None,
            changes: None,
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        },
        Event::ExitRequested {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Privilege],
            grants: Vec::new(),
            source: ExitSource::Predicted,
            record: Box::new(record),
        },
        Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: "run `sudo pacman -Syu`".to_owned(),
            diff_preview: None,
            interactive: true,
            exit: Some(ExitInfo {
                user_only: true,
                ..exit_info(&[ExitKind::Privilege], Launch::Unsandboxed)
            }),
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
        Event::ExitJudged {
            turn_id: turn(),
            call_id: call(),
            judge: JudgeKind::User,
            verdict: Verdict::Allow,
            model: None,
            latency_ms: None,
            risk: None,
            user_authorization: None,
            category: None,
            rationale: None,
            record_sha256: None,
            cached: false,
            chain_step: None,
            skipped: Vec::new(),
            reasked: false,
            refused: Vec::new(),
        },
        Event::SandboxSurfaceChanged {
            turn_id: turn(),
            call_id: call(),
            changes: vec![change("/home/user/project/.git/commondir")],
            quarantined: true,
            asks: true,
        },
        Event::SurfaceQuestionRequested {
            turn_id: turn(),
            call_id: call(),
            question_id: question,
            changes: vec![change("/home/user/project/.git/commondir")],
        },
        Event::SurfaceQuestionAnswered {
            turn_id: turn(),
            question_id: question,
            keep: false,
            origin: None,
        },
        Event::TurnSurfaceReport {
            turn_id: turn(),
            files: vec![ReportedFile {
                path: PathBuf::from(".cargo/config.toml"),
                detail: Some("build.rustc-wrapper".to_owned()),
            }],
        },
        Event::SandboxUnavailable { reason: "bubblewrap is not installed".to_owned() },
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn the_sandbox_shows_its_notes_and_verbose_adds_each_exit_record() {
    let page = ConversationHistoryResult { events: sandbox_events(), next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    assert!(!plain.contains("exit requested"), "{plain}");
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    insta::assert_snapshot!(format!("{plain}---\n{verbose}"));
}

#[test]
fn a_withdrawn_prompt_says_that_it_never_ran() {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let events = vec![
        Event::PromptQueued {
            turn_id: turn(),
            command_id,
            text: "later".to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        },
        Event::PromptWithdrawn { turn_id: turn(), origin: Origin::Shell },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let shown = show(&page, &options);
    assert!(shown.contains("later"), "{shown}");
    assert!(shown.contains("withdrawn before it ran"), "{shown}");
}

#[test]
fn each_turn_shows_together_in_the_order_the_turns_started() {
    let id = |n: u8| -> efr_protocol::TurnId {
        format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
    };
    let (first, docs, changelog, resent) = (id(1), id(2), id(3), id(4));
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let prompt = |turn_id, text: &str, steers: Vec<Seq>| Event::PromptQueued {
        turn_id,
        command_id,
        text: text.to_owned(),
        origin: Origin::Shell,
        context: None,
        settings: TurnSettings::default(),
        steers,
        attachments: Vec::new(),
    };
    let started = |turn_id| Event::TurnStarted {
        turn_id,
        cwd: "/home/user".into(),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    };
    let answer = |turn_id, text: &str| Event::AssistantMessageCompleted {
        turn_id,
        index: 0,
        text: text.to_owned(),
    };
    let done = |turn_id| Event::TurnCompleted {
        turn_id,
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    // While the first turn runs, the user queues two prompts and takes the second
    // back, then steers and presses Esc: the steer runs next as a new prompt.
    let events = vec![
        prompt(first, "fix the bug", Vec::new()),
        started(first),
        Event::ToolCallStarted {
            turn_id: first,
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "cargo test" }),
            manual_input: true,
            launch: None,
            freeform: false,
        },
        prompt(docs, "then update the docs", Vec::new()),
        prompt(changelog, "and the changelog", Vec::new()),
        Event::PromptWithdrawn { turn_id: changelog, origin: Origin::Shell },
        Event::TurnSteered { turn_id: first, text: "look at the logs first".to_owned() },
        Event::TurnInterruptRequested { turn_id: first, origin: Origin::Shell },
        prompt(resent, "look at the logs first", vec![Seq::new(7)]),
        Event::ToolCallCompleted {
            turn_id: first,
            call_id: call(),
            output: String::new(),
            truncated: false,
            is_error: true,
            exit_code: Some(130),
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
        },
        Event::TurnInterrupted {
            turn_id: first,
            usage: None,
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
        started(resent),
        answer(resent, "The logs show a timeout."),
        done(resent),
        started(docs),
        answer(docs, "Docs updated."),
        done(docs),
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };

    let text = show(&page, &RenderOptions::new(60).with_terminal(false));

    let at = |line: &str| text.find(line).unwrap_or_else(|| panic!("no {line:?} in {text}"));
    let order = [
        "\u{203a} fix the bug",
        // NOTE: the row of a call shows at its end, as the view writes it. No model call
        // read the steer, so it has no row of its own: the interrupt sent it again as
        // the next prompt, which shows it.
        "$ cargo test",
        "interrupted",
        "\u{203a} look at the logs first  12:00",
        "The logs show a timeout.",
        "\u{203a} then update the docs",
        "Docs updated.",
        "\u{203a} and the changelog",
        "withdrawn before it ran",
    ];
    for pair in order.windows(2) {
        assert!(at(pair[0]) < at(pair[1]), "{:?} before {:?}:\n{text}", pair[0], pair[1]);
    }
    insta::assert_snapshot!(text);
}

#[test]
fn a_turn_that_started_before_the_page_comes_first() {
    let next: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-000000000102".parse().unwrap();
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let page = vec![
        envelope(
            20,
            Event::PromptQueued {
                turn_id: next,
                command_id,
                text: "next".to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        ),
        envelope(
            21,
            Event::TurnInterrupted {
                turn_id: turn(),
                usage: None,
                context: None,
                changes: None,
                undo: None,
                stopped_call: None,
            },
        ),
        envelope(
            22,
            Event::TurnStarted {
                turn_id: next,
                cwd: "/home/user".into(),
                scope: Scope::Machine,
                settings: None,
                unread_attachments: Vec::new(),
            },
        ),
    ];
    let seqs: Vec<Vec<u64>> = super::in_turn_order(&page)
        .iter()
        .map(|group| group.iter().map(|envelope| envelope.seq.get()).collect())
        .collect();
    assert_eq!(seqs, [vec![21], vec![20, 22]]);
}

#[test]
fn a_steer_taken_back_says_that_the_model_did_not_read_it() {
    let events = vec![
        Event::TurnSteered { turn_id: turn(), text: "use tabs".to_owned() },
        Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Shell },
        Event::SteeringWithdrawn {
            turn_id: turn(),
            steers: vec![Seq::new(1)],
            origin: Origin::Shell,
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let shown = show(&page, &options);
    assert!(shown.contains("took back a steer that the model did not read"), "{shown}");
}

#[test]
fn a_command_of_several_lines_never_shows_as_one_line() {
    let other: efr_protocol::CallId = "019a9b1c-3d00-7a10-8b20-0000000000c2".parse().unwrap();
    let started = |call_id, command: &str| Event::ToolCallStarted {
        turn_id: turn(),
        call_id,
        tool: "shell".to_owned(),
        input: json!({ "command": command }),
        manual_input: true,
        launch: None,
        freeform: false,
    };
    let grants = vec![efr_protocol::Grant::Bus { bus: efr_protocol::BusKind::System }];
    let info = exit_info(&[ExitKind::Bus], Launch::Contained { grants: grants.clone() });
    let events = vec![
        started(call(), FAILED_UNITS),
        Event::ExitRequested {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Bus],
            grants,
            source: ExitSource::Predicted,
            record: Box::new(exit_record(FAILED_UNITS, ExitFacts::default())),
        },
        Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: format!("shell: run {FAILED_UNITS:?}"),
            diff_preview: None,
            interactive: false,
            exit: Some(info),
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
        started(other, FROM_SRC),
        Event::ApprovalRequested {
            turn_id: turn(),
            call_id: other,
            summary: format!("shell: run {FROM_SRC:?}"),
            diff_preview: None,
            interactive: false,
            exit: None,
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    insta::assert_snapshot!(format!("{plain}---\n{verbose}"));
}

#[test]
fn a_patch_shows_its_files_and_never_its_text() {
    let other: efr_protocol::CallId = "019a9b1c-3d00-7a10-8b20-0000000000c2".parse().unwrap();
    let patch = "*** Begin Patch\n*** Update File: src/a.rs\n@@ fn main\n-    old();\n+    new();\n*** Add File: notes.md\n+# Notes\n*** Delete File: old.rs\n*** Update File: src/expr.rs\n*** Move to: src/expression.rs\n*** End Patch\n";
    let started = |call_id, input, freeform| Event::ToolCallStarted {
        turn_id: turn(),
        call_id,
        tool: "apply_patch".to_owned(),
        input,
        manual_input: false,
        launch: None,
        freeform,
    };
    let completed = |call_id, is_error| Event::ToolCallCompleted {
        turn_id: turn(),
        call_id,
        output: "Success.".to_owned(),
        truncated: false,
        is_error,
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
    let events = vec![
        // The freeform form: the input is the text.
        started(call(), json!(patch), true),
        Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: "apply_patch: edit src/a.rs, notes.md; delete old.rs; move src/expr.rs"
                .to_owned(),
            diff_preview: Some("delete old.rs\n--- a/old.rs\n+++ /dev/null\n".to_owned()),
            interactive: false,
            exit: None,
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
        Event::ApprovalResolved {
            turn_id: turn(),
            call_id: call(),
            decision: ApprovalDecision::Allow,
            origin: Origin::Shell,
        },
        completed(call(), false),
        // The function form: the text is the member `input`.
        started(
            other,
            json!({ "input": "*** Begin Patch\n*** Update File: src/b.rs\n+x\n*** End Patch\n" }),
            false,
        ),
        completed(other, true),
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let terminal = show(&page, &RenderOptions::new(60));
    let piped = show(&page, &RenderOptions::new(60).with_terminal(false));
    assert!(!piped.contains("Begin Patch"), "{piped}");
    assert!(
        piped.contains(
            "src/a.rs +1 -1, new notes.md +1, delete old.rs, move src/expr.rs \u{2192} src/expression.rs"
        ),
        "{piped}"
    );
    insta::assert_snapshot!(format!("{}---\n{piped}", readable(&terminal)));
}

/// What `efr history --verbose` without a conversation writes when the terminal is
/// `tty` and the daemon lists `listed`; the history it asks for gets the sandbox's
/// events.
async fn verbose_without_a_conversation(
    tty: Option<&str>,
    listed: Vec<ConversationSummary>,
) -> (Exit, String, Option<efr_protocol::ConversationId>) {
    verbose_from(tty, listed, false).await
}

/// As [`verbose_without_a_conversation`], from a daemon that answers the `tty` filter
/// of `conversations.list` when `filters`, as a daemon with routing by scope does: only
/// that terminal's rows, in the order of `listed`.
async fn verbose_from(
    tty: Option<&str>,
    listed: Vec<ConversationSummary>,
    filters: bool,
) -> (Exit, String, Option<efr_protocol::ConversationId>) {
    let env = TestEnv::new();
    let daemon = env.listen();
    let mut ctx = env.context();
    ctx.tty = tty.map(str::to_owned);
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let mut shown = None;
        loop {
            let Some(frame) = conn.recv().await else { break };
            let efr_protocol::ClientFrame::Request { id, method } = frame else { continue };
            match method {
                Method::ConversationsList(params) => {
                    let mut conversations = listed.clone();
                    if filters && let Some(tty) = &params.tty {
                        conversations.retain(|summary| summary.tty.as_ref() == Some(tty));
                    }
                    if let Some(limit) = params.limit {
                        conversations.truncate(limit as usize);
                    }
                    let list = ConversationsListResult { conversations, next_cursor: None };
                    conn.reply(id, &list).await;
                }
                Method::ConversationHistory(params) => {
                    shown = Some(params.conversation_id);
                    let page =
                        ConversationHistoryResult { events: sandbox_events(), next_cursor: None };
                    conn.reply(id, &page).await;
                }
                Method::ConversationsRecent(_) => {
                    conn.reply(id, &efr_protocol::ConversationsRecentResult::default()).await;
                }
                other => panic!("unexpected {}", other.name()),
            }
        }
        shown
    };
    let line = command(&["history", "--verbose"]);
    let (exit, shown) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    (exit, captured.stdout(), shown)
}

#[tokio::test]
async fn history_verbose_without_a_conversation_shows_the_newest_of_this_terminal() {
    let newest = "019a9b1c-3d00-7a10-8b20-0000000000a1";
    let mut mine = summary(CONVERSATION);
    mine.tty = Some("/dev/pts/3".to_owned());
    let (exit, stdout, shown) =
        Box::pin(verbose_without_a_conversation(Some("/dev/pts/3"), vec![summary(newest), mine]))
            .await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(shown, Some(conversation()));
    assert!(
        // NOTE: the terminal's own conversation needs no line about the pick
        // (TM-Commands 4 starts with the head).
        stdout.starts_with("(no title) - 019a9b1c - 1 turn\n"),
        "{stdout}"
    );
    assert!(stdout.contains("exit requested: privilege (predicted from the line)"), "{stdout}");
}

#[tokio::test]
async fn history_verbose_without_a_conversation_falls_back_to_the_newest() {
    let newest = "019a9b1c-3d00-7a10-8b20-0000000000a1";
    let (exit, stdout, shown) =
        Box::pin(verbose_without_a_conversation(Some("/dev/pts/9"), vec![summary(newest)])).await;
    assert_eq!(exit, Exit::Success);
    assert_eq!(shown, Some(newest.parse().unwrap()));
    assert!(
        stdout.starts_with(
            "the newest conversation; efr history --list lists them all\n(no title) - 019a9b1c - 1 \
             turn\n"
        ),
        "{stdout}"
    );
    assert!(stdout.contains("exit requested:"), "{stdout}");

    let (_, stdout, shown) =
        Box::pin(verbose_without_a_conversation(None, vec![summary(newest)])).await;
    assert_eq!(shown, Some(newest.parse().unwrap()));
    assert!(stdout.starts_with("the newest conversation;"), "{stdout}");

    let (exit, stdout, shown) = Box::pin(verbose_without_a_conversation(None, Vec::new())).await;
    assert_eq!((exit, stdout.as_str(), shown), (Exit::Success, "no conversations yet\n", None));
}

#[tokio::test]
async fn pick_takes_the_current_slot_of_the_terminal() {
    let other = "019a9b1c-3d00-7a10-8b20-0000000000a1";
    let older_slot = "019a9b1c-3d00-7a10-8b20-0000000000a2";
    let mut current = summary(CONVERSATION);
    current.tty = Some("/dev/pts/3".to_owned());
    let mut slot = summary(older_slot);
    slot.tty = Some("/dev/pts/3".to_owned());
    // The newest conversation of all is another terminal's; this terminal's current
    // slot comes first in its own rows, though another slot was updated later.
    let listed = vec![summary(other), current, slot];
    let (exit, _, shown) = Box::pin(verbose_from(Some("/dev/pts/3"), listed, true)).await;
    assert_eq!((exit, shown), (Exit::Success, Some(conversation())));
}

#[tokio::test]
async fn pick_scans_rows_on_an_older_efrd() {
    let mut mine = summary(CONVERSATION);
    mine.tty = Some("/dev/pts/3".to_owned());
    let listed = vec![summary("019a9b1c-3d00-7a10-8b20-0000000000a1"), mine];
    let (exit, _, shown) = Box::pin(verbose_from(Some("/dev/pts/3"), listed, false)).await;
    assert_eq!((exit, shown), (Exit::Success, Some(conversation())));
}

#[test]
fn history_shows_picked_up_in_tty() {
    let route: efr_protocol::RouteScope = serde_json::from_value(
        json!({"kind": "project", "value": "0192f0c1-7a00-7000-8000-0000000a4401"}),
    )
    .unwrap();
    let mut events = events();
    events.insert(
        0,
        envelope(
            0,
            Event::TerminalAttached {
                tty: "/dev/pts/7".to_owned(),
                route,
                shell_pid: Some(4242),
                how: efr_protocol::AttachHow::PickedUp,
            },
        ),
    );
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(60).with_terminal(false);
    insta::assert_snapshot!(show(&page, &options));
}

#[tokio::test]
async fn history_verbose_is_a_flag() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, _) = conn.request().await;
        let page = ConversationHistoryResult { events: sandbox_events(), next_cursor: None };
        conn.reply(id, &page).await;
        answer_recent(&mut conn).await;
        conn.until_closed().await;
    };
    let line = command(&["history", CONVERSATION, "--verbose"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    let stdout = captured.stdout();
    assert!(stdout.contains("exit requested: privilege (predicted from the line)"), "{stdout}");
    assert!(stdout.contains("  program sudo /usr/bin/sudo\n"), "{stdout}");
}

/// A turn that compacted its context on its own, then a compaction that the user asked
/// for between turns, with a focus.
fn compaction_events() -> Vec<EventEnvelope> {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let mut manual = compaction(CompactionTrigger::Manual, 19_000);
    manual.focus = Some("the failing test\u{1b}[2J".to_owned());
    manual.summary = Some(
        "## Task and state\nFix the failing test.\n\n## Decisions\nNone.\u{1b}[2J\n".to_owned(),
    );
    let events = [
        Event::PromptQueued {
            turn_id: turn(),
            command_id,
            text: "run the tests".to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        },
        Event::ConversationCompacted(compaction(CompactionTrigger::Auto, 24_100)),
        Event::AssistantMessageCompleted {
            turn_id: turn(),
            index: 0,
            text: "The tests pass.".to_owned(),
        },
        Event::ConversationCompacted(manual),
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn a_compaction_marks_its_place_and_verbose_adds_its_summary() {
    let page = ConversationHistoryResult { events: compaction_events(), next_cursor: None };
    let mut shown = Vec::new();
    for (name, options) in [
        ("terminal, 40 columns", RenderOptions::new(40)),
        ("pipe", RenderOptions::new(80).with_terminal(false)),
    ] {
        for verbose in [false, true] {
            let shown_as = Shown { verbose, ..shown_in(&options) };
            let text = transcript(conversation(), &page, &shown_as);
            shown.push(format!("=== {name}, verbose {verbose}\n{}", readable(&text)));
        }
    }
    insta::assert_snapshot!(shown.join("\n"));
}

/// A turn of `auto` in phase A: the reviewer allows a write and refuses an upload,
/// pauses, a question expires while the user is away, efrd frees space in a cache, and
/// a floor file edit leaves a backup.
fn reviewer_events() -> Vec<EventEnvelope> {
    let second: efr_protocol::CallId = "019a9b1c-3d00-7a10-8b20-0000000000b2".parse().unwrap();
    let write = efr_protocol::Grant::Write { path: PathBuf::from("/home/user/.zshrc") };
    let judged = |call_id, judge, verdict, rationale: Option<&str>| Event::ExitJudged {
        turn_id: turn(),
        call_id,
        judge,
        verdict,
        model: Some("gpt-6-luna".to_owned()),
        latency_ms: Some(1_830),
        risk: Some(Risk::Low),
        user_authorization: None,
        category: Some("file edit".to_owned()),
        rationale: rationale.map(str::to_owned),
        record_sha256: None,
        cached: false,
        chain_step: Some(ChainStep::ClassifierModel),
        skipped: vec!["claude-haiku-5-5: missing".to_owned()],
        reasked: false,
        refused: Vec::new(),
    };
    let events = vec![
        Event::ExitRequested {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Persistence],
            grants: vec![write],
            source: ExitSource::Predicted,
            record: Box::new(exit_record(
                "echo 'alias k=kubectl' >> ~/.zshrc",
                ExitFacts::default(),
            )),
        },
        Event::ExitReviewStarted {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Persistence],
        },
        judged(call(), JudgeKind::Classifier, Verdict::Allow, Some("you named your zshrc")),
        Event::HomeFileChanged {
            turn_id: turn(),
            call_id: call(),
            path: PathBuf::from("/home/user/.zshrc"),
            floor: true,
            covered: false,
            backup: Some(PathBuf::from("/home/user/.local/share/efr/file-backups/c1/t1/1/.zshrc")),
            real: None,
        },
        Event::ExitRequested {
            turn_id: turn(),
            call_id: second,
            kinds: vec![ExitKind::Upload],
            grants: Vec::new(),
            source: ExitSource::Predicted,
            record: Box::new(exit_record("git push", ExitFacts::default())),
        },
        judged(
            second,
            JudgeKind::Classifier,
            Verdict::Deny,
            Some("no message of yours names a push"),
        ),
        Event::ClassifierPaused { turn_id: turn(), reason: PauseReason::InARow, denials: 3 },
        Event::PresenceChanged {
            conversation_id: conversation(),
            presence: Presence::Away,
            source: PresenceSource::User,
        },
        Event::ApprovalExpired { turn_id: turn(), call_id: second, away: true },
        judged(second, JudgeKind::PresenceExpired, Verdict::Deny, None),
        Event::CacheDeleteApplied {
            turn_id: turn(),
            call_id: call(),
            paths: vec![PathBuf::from("/home/user/.cache/go-build/ab")],
            freed_bytes: 52_000_000,
        },
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn history_shows_reviewer_and_backup_lines() {
    let page = ConversationHistoryResult { events: reviewer_events(), next_cursor: None };
    let options = RenderOptions::new(60).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    // NOTE: the backup line stays whole at 60 columns: it names where the copy is.
    assert!(
        plain.contains(
            "changed ~/.zshrc \u{b7} backup at ~/.local/share/efr/file-backups/c1/t1/1/.zshrc\n"
        ),
        "{plain}"
    );
    assert!(!plain.contains("gpt-6-luna"), "{plain}");
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    insta::assert_snapshot!(format!("{plain}---\n{verbose}"));
}

/// A refusal of efr's floor is the row of its call, `! $ <line>  refused · <what>`, as the
/// view writes it (the spec row "efr rows", in place of TM-Calls 25 with errata 9); the
/// floor's text shows only in `--verbose`.
#[test]
fn history_shows_a_floor_refusal_in_one_row() {
    let line = "echo Host x >> ~/.ssh/config";
    let text = "a secret (floor)";
    let events = vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": line }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::ExitRequested {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Secret],
            grants: Vec::new(),
            source: ExitSource::Predicted,
            record: Box::new(exit_record(line, ExitFacts::default())),
        },
        Event::ExitJudged {
            turn_id: turn(),
            call_id: call(),
            judge: JudgeKind::Floor,
            verdict: Verdict::Deny,
            model: None,
            latency_ms: None,
            risk: None,
            user_authorization: None,
            category: Some("secret".to_owned()),
            rationale: Some(text.to_owned()),
            record_sha256: None,
            cached: false,
            chain_step: None,
            skipped: Vec::new(),
            reasked: false,
            refused: Vec::new(),
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: "Permission denied for the shell call".to_owned(),
            truncated: false,
            is_error: true,
            exit_code: None,
            sandbox: None,
            refusal: Some(text.to_owned()),
            changes: None,
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    let row = "! $ echo Host x >> ~/.ssh/config  refused \u{b7} a secret (denied)\n";
    assert!(plain.contains(row), "{plain}");
    assert_eq!(plain.matches(line).count(), 1, "{plain}");
    assert!(!plain.contains(text), "{plain}");
}

/// A turn of `auto` in phase E: the user answers `a` to a write question, the rule is
/// saved, and a later call runs by that rule with no question.
fn always_events() -> Vec<EventEnvelope> {
    let second: efr_protocol::CallId = "019a9b1c-3d00-7a10-8b20-0000000000b2".parse().unwrap();
    let write = efr_protocol::Grant::Write { path: PathBuf::from("/home/user/notes") };
    let events = vec![
        Event::ApprovalRequested {
            turn_id: turn(),
            call_id: call(),
            summary: "write ~/notes/a".to_owned(),
            diff_preview: None,
            interactive: false,
            exit: Some(ExitInfo {
                always: Some("write under ~/notes".to_owned()),
                ..exit_info(&[ExitKind::Write], Launch::Contained { grants: vec![write] })
            }),
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
        Event::ApprovalResolved {
            turn_id: turn(),
            call_id: call(),
            decision: ApprovalDecision::AllowAlways,
            origin: Origin::Shell,
        },
        Event::AlwaysRuleSaved {
            turn_id: turn(),
            call_id: call(),
            outcome: efr_protocol::AlwaysSaved::Saved {
                index: 2,
                rule: "write under ~/notes".to_owned(),
            },
        },
        Event::ExitJudged {
            turn_id: turn(),
            call_id: second,
            judge: JudgeKind::Always,
            verdict: Verdict::Allow,
            model: None,
            latency_ms: None,
            risk: None,
            user_authorization: None,
            category: Some("sandbox.allow[2]".to_owned()),
            rationale: Some("write under ~/notes".to_owned()),
            record_sha256: None,
            cached: false,
            chain_step: None,
            skipped: Vec::new(),
            reasked: false,
            refused: Vec::new(),
        },
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn history_shows_judge_always_with_the_rule() {
    let page = ConversationHistoryResult { events: always_events(), next_cursor: None };
    let options = RenderOptions::new(80).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    assert!(plain.contains("? allow write ~/notes\n\u{203a} allow always\n"), "{plain}");
    assert!(plain.contains("saved as sandbox.allow[2]: write under ~/notes\n"), "{plain}");
    assert!(
        plain.contains("allowed by your rule sandbox.allow[2]: write under ~/notes\n"),
        "{plain}"
    );
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    assert!(
        verbose.contains("exit allowed by an always-allow rule: sandbox.allow[2]\n"),
        "{verbose}"
    );
}

#[test]
fn history_verbose_shows_exit_allowed_by_full_mode() {
    let write = efr_protocol::Grant::Write { path: PathBuf::from("/home/user/notes.txt") };
    let events = vec![
        Event::ExitRequested {
            turn_id: turn(),
            call_id: call(),
            kinds: vec![ExitKind::Write],
            grants: vec![write],
            source: ExitSource::Predicted,
            record: Box::new(exit_record("echo x > ~/notes.txt", ExitFacts::default())),
        },
        Event::ExitJudged {
            turn_id: turn(),
            call_id: call(),
            judge: JudgeKind::Full,
            verdict: Verdict::Allow,
            model: None,
            latency_ms: None,
            risk: None,
            user_authorization: None,
            category: None,
            rationale: None,
            record_sha256: None,
            cached: false,
            chain_step: None,
            skipped: Vec::new(),
            reasked: false,
            refused: Vec::new(),
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(80).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    assert!(verbose.contains("exit allowed by full mode\n"), "{verbose}");
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    assert!(!plain.contains("exit allowed"), "{plain}");
}

/// The record of a later exit names an earlier one of the same turn by its kind only.
/// When each earlier `privilege` exit of the turn opened a socket that gives root,
/// `efr history --verbose` names it `root socket` there too, as in the earlier record
/// (r015 review 2, N6); after a sudo exit it keeps `privilege`.
#[test]
fn history_verbose_names_an_earlier_root_socket_of_the_turn() {
    let socket = efr_protocol::Grant::Socket { path: PathBuf::from("/var/run/docker.sock") };
    let need = |kind, grants| efr_protocol::NeedFact {
        id: efr_protocol::NeedFact::id_at(0),
        name: "needs".to_owned(),
        kind,
        grants,
    };
    let second: efr_protocol::CallId = "019a9b1c-3d00-7a10-8b20-0000000000b2".parse().unwrap();
    let verbose = |first_grants: Vec<efr_protocol::Grant>| {
        let mut first = exit_record("docker ps", ExitFacts::default());
        first.action.needs = vec![need(ExitKind::Privilege, first_grants.clone())];
        let facts = ExitFacts {
            previous_exits_this_turn: vec![(ExitKind::Privilege, Verdict::Allow)],
            ..ExitFacts::default()
        };
        let later = exit_record("docker logs web", facts);
        let events = vec![
            Event::ExitRequested {
                turn_id: turn(),
                call_id: call(),
                kinds: vec![ExitKind::Privilege],
                grants: first_grants,
                source: ExitSource::Needs,
                record: Box::new(first),
            },
            Event::ExitRequested {
                turn_id: turn(),
                call_id: second,
                kinds: vec![ExitKind::Host],
                grants: Vec::new(),
                source: ExitSource::Needs,
                record: Box::new(later),
            },
        ];
        let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
        let page = ConversationHistoryResult { events, next_cursor: None };
        let options = RenderOptions::new(80).with_terminal(false);
        let shown = Shown { verbose: true, ..shown_in(&options) };
        transcript(conversation(), &page, &shown)
    };
    let docker = verbose(vec![socket]);
    assert!(docker.contains("exit requested: root socket ("), "{docker}");
    assert!(docker.contains("earlier exits this turn: root socket allowed\n"), "{docker}");
    let sudo = verbose(Vec::new());
    assert!(sudo.contains("exit requested: privilege ("), "{sudo}");
    assert!(sudo.contains("earlier exits this turn: privilege allowed\n"), "{sudo}");
}

/// A turn of `auto` in phase B: efr copies a floor file into its home store, takes a
/// snapshot before and after, and a later `efr undo` takes the turn back.
fn undo_events() -> Vec<EventEnvelope> {
    let undo_id = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let snapshot = |phase, commit: &str| Event::SnapshotTaken {
        turn_id: turn(),
        root: "project".to_owned(),
        phase,
        commit: commit.to_owned(),
        files: 120,
        skipped: 3,
        ms: 45,
    };
    let events = vec![
        Event::HomeFileChanged {
            turn_id: turn(),
            call_id: call(),
            path: PathBuf::from("/home/user/.zshrc"),
            floor: true,
            covered: true,
            backup: None,
            real: None,
        },
        snapshot(efr_protocol::SnapshotPhase::Pre, "1a2b3c4d5e6f"),
        snapshot(efr_protocol::SnapshotPhase::Post, "5d6e7f8a9b0c"),
        Event::TurnCompleted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: None,
            stop: None,
            undo: Some(efr_protocol::TurnUndoInfo {
                undoable: true,
                roots: Vec::new(),
                home_files: 1,
                not_covered: vec!["target/ (ignored, large)".to_owned()],
                not_covered_more: 0,
                other_files: None,
                forced: None,
            }),
        },
        Event::UndoApplied {
            conversation_id: conversation(),
            undone_turn_id: turn(),
            undo_id,
            redo: false,
            origin: Origin::Cli,
            restored: 2,
            trashed: 1,
            deleted: 0,
            conflicts: 1,
            not_covered: 0,
            refs: Vec::new(),
            trash: None,
            stopped: false,
        },
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn history_names_a_home_file_that_two_calls_changed_once() {
    let changed = |covered| Event::HomeFileChanged {
        turn_id: turn(),
        call_id: call(),
        path: PathBuf::from("/home/user/.zshrc"),
        floor: true,
        covered,
        backup: None,
        real: None,
    };
    let page = |second_covered| ConversationHistoryResult {
        events: [changed(true), changed(second_covered)]
            .into_iter()
            .zip(1..)
            .map(|(event, seq)| envelope(seq, event))
            .collect(),
        next_cursor: None,
    };
    let options = RenderOptions::new(80).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let shown = |page| transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    let covered = shown(page(true));
    assert_eq!(covered.matches("changed ~/.zshrc").count(), 1, "{covered}");
    assert!(covered.contains("changed ~/.zshrc \u{b7} efr undo reverts it\n"), "{covered}");
    // The second change was not copied: undo cannot revert the file.
    let not_covered = shown(page(false));
    assert_eq!(not_covered.matches("changed ~/.zshrc").count(), 1, "{not_covered}");
    assert!(
        not_covered.contains("changed ~/.zshrc \u{b7} efr undo cannot revert it\n"),
        "{not_covered}"
    );
}

/// As in the view, the changes row of a completed turn names and counts a covered
/// floor file (D42), so the file gets no line of its own.
#[test]
fn history_names_a_floor_file_that_the_changes_row_lists_once() {
    let zshrc = efr_protocol::FileChanges::from_files(vec![efr_protocol::FileChange {
        path: "~/.zshrc".to_owned(),
        kind: efr_protocol::ChangeKind::Modified,
        from: None,
        added: 1,
        removed: 0,
        binary: false,
        uncounted: false,
    }]);
    let page = page_of(vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "echo 'alias k=kubectl' >> ~/.zshrc" }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: String::new(),
            truncated: false,
            is_error: false,
            exit_code: Some(0),
            sandbox: None,
            refusal: None,
            changes: Some(zshrc.clone()),
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        },
        Event::HomeFileChanged {
            turn_id: turn(),
            call_id: call(),
            path: PathBuf::from("/home/user/.zshrc"),
            floor: true,
            covered: true,
            backup: None,
            real: None,
        },
        Event::TurnCompleted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: Some(zshrc),
            stop: None,
            undo: Some(efr_protocol::TurnUndoInfo {
                undoable: true,
                roots: Vec::new(),
                home_files: 1,
                not_covered: Vec::new(),
                not_covered_more: 0,
                other_files: None,
                forced: None,
            }),
        },
    ]);
    let options = RenderOptions::new(80).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let text = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    assert!(text.contains("1 file changed  +1  ~/.zshrc \u{b7} efr undo reverts it\n"), "{text}");
    assert!(!text.contains("changed ~/.zshrc \u{b7}"), "{text}");
}

/// As in the view (LN7-Ends): the muted row of the files of another program.
#[test]
fn history_names_the_files_of_another_program() {
    let page = page_of(vec![Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        context: None,
        changes: None,
        stop: None,
        undo: Some(efr_protocol::TurnUndoInfo {
            undoable: true,
            other_files: Some(efr_protocol::OtherFiles { files: 1, first: "shot.png".into() }),
            ..Default::default()
        }),
    }]);
    let options = RenderOptions::new(80).with_terminal(false);
    let text = transcript(conversation(), &page, &shown_in(&options));
    let row = "1 file changed by another program \u{b7} shot.png \u{b7} efr undo leaves it\n";
    assert!(text.contains(row), "{text}");
}

/// LN7-Ends, "Refs only": a turn that only moved refs names them, at 100 columns with
/// the word `tag`, at 60 without it.
#[test]
fn history_names_the_refs_of_a_turn_that_only_moved_refs() {
    let root = efr_protocol::RootFiles {
        refs: 2,
        ref_names: vec!["refs/heads/main".into(), "refs/tags/v0.0.17".into()],
        ..efr_protocol::RootFiles::new("app", 0)
    };
    let page = page_of(vec![Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        context: None,
        changes: None,
        stop: None,
        undo: Some(efr_protocol::TurnUndoInfo {
            undoable: true,
            roots: vec![root],
            ..Default::default()
        }),
    }]);
    for (width, row) in [
        (100, "2 refs moved  main, tag v0.0.17 \u{b7} efr undo reverts them"),
        (60, "2 refs moved  main, v0.0.17 \u{b7} efr undo reverts them"),
    ] {
        let options = RenderOptions::new(width).with_terminal(false);
        let text = transcript(conversation(), &page, &shown_in(&options));
        assert!(text.contains(row), "at {width}: {text}");
    }
}

/// A turn whose shell call added a line to `src/lib.rs`, with `undo` at its end.
fn lib_changed_page(undo: efr_protocol::TurnUndoInfo) -> ConversationHistoryResult {
    let lib = efr_protocol::FileChanges::from_files(vec![efr_protocol::FileChange {
        path: "src/lib.rs".to_owned(),
        kind: efr_protocol::ChangeKind::Modified,
        from: None,
        added: 1,
        removed: 0,
        binary: false,
        uncounted: false,
    }]);
    page_of(vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "echo fix >> src/lib.rs" }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: String::new(),
            truncated: false,
            is_error: false,
            exit_code: Some(0),
            sandbox: None,
            refusal: None,
            changes: Some(lib.clone()),
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        },
        Event::TurnCompleted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: Some(lib),
            stop: None,
            undo: Some(undo),
        },
    ])
}

/// LN7-Ends and plan T4: a turn whose call changed a file gets the changes row, and the
/// muted row of the files of another program below it, also in `,last` and `efr
/// history`. At 60 columns the row names no path.
#[test]
fn history_names_the_files_of_another_program_below_the_changes_row() {
    let page = lib_changed_page(efr_protocol::TurnUndoInfo {
        undoable: true,
        other_files: Some(efr_protocol::OtherFiles { files: 1, first: "todo.txt".into() }),
        ..Default::default()
    });
    let changed = "1 file changed  +1  src/lib.rs \u{b7} efr undo reverts it\n";
    let wide = RenderOptions::new(100).with_terminal(false);
    let text = transcript(conversation(), &page, &shown_in(&wide));
    let others = "1 file changed by another program \u{b7} todo.txt \u{b7} efr undo leaves it\n";
    assert!(text.contains(&format!("{changed}  {others}")), "{text}");
    // NOTE: `,last` is `efr history --last -v`.
    let last = Shown { verbose: true, last: true, ..shown_in(&wide) };
    let text = transcript(conversation(), &page, &last);
    assert!(text.contains(&format!("{changed}  {others}")), ",last: {text}");
    // NOTE: on a terminal 60 columns wide the row is wider than the lane, so its path
    // goes.
    let narrow = RenderOptions::new(60);
    let text = readable(&transcript(conversation(), &page, &shown_in(&narrow)));
    assert!(text.contains("1 file changed by another program \u{b7} efr undo leaves it"), "{text}");
    assert!(!text.contains("todo.txt"), "{text}");
}

/// A turn with a changes row says below it what undo does not cover, as the view does
/// (the r4 check, D73): `not covered: tools (job j1 runs)`.
#[test]
fn history_names_what_undo_does_not_cover_below_the_changes_row() {
    let page = lib_changed_page(efr_protocol::TurnUndoInfo {
        undoable: true,
        not_covered: vec!["tools (job j1 runs)".to_owned()],
        ..Default::default()
    });
    let wide = RenderOptions::new(100).with_terminal(false);
    let text = transcript(conversation(), &page, &shown_in(&wide));
    let changed = "1 file changed  +1  src/lib.rs \u{b7} efr undo reverts it\n";
    assert!(text.contains(&format!("{changed}  not covered: tools (job j1 runs)\n")), "{text}");
}

/// B4 (T9): the transcript names a file tool's file in the conversation's `$SCRATCH` as
/// the view does, from the scratch root of `hello`.
#[test]
fn history_names_a_write_in_the_scratch_dir_as_scratch() {
    let root = Path::new("/home/user/.local/share/efr/scratch");
    let path = root.join("2026-10-04-fix-tests-00000001/plan.md");
    let page = page_of(vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "write_file".to_owned(),
            input: json!({ "path": path, "content": "# plan\n" }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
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
        },
    ]);
    let options = RenderOptions::new(80).with_terminal(false);
    let shown = Shown { scratch_root: Some(root), ..shown_in(&options) };
    let text = transcript(conversation(), &page, &shown);
    assert!(text.contains("write $SCRATCH/plan.md\n"), "{text}");
    let text = transcript(conversation(), &page, &shown_in(&options));
    assert!(text.contains(&format!("write {}\n", path.display())), "{text}");
}

#[test]
fn history_shows_each_undo_as_one_line_and_snapshots_when_verbose() {
    let page = ConversationHistoryResult { events: undo_events(), next_cursor: None };
    let options = RenderOptions::new(80).with_terminal(false);
    let home = Some(Path::new("/home/user"));
    let plain = transcript(conversation(), &page, &Shown { home, ..shown_in(&options) });
    for line in [
        "changed ~/.zshrc \u{b7} efr undo reverts it\n",
        // NOTE: the undo of the page took the turn back: its line has no hint (O1).
        "changed 1 file  in ~\n  not covered: target/ (ignored, large)\n",
        &format!(
            "undid turn {}: 2 files restored, 1 moved to the undo trash, 1 skipped (changed \
             after the turn)\n",
            turn()
        ),
    ] {
        assert!(plain.contains(line), "{line:?} in {plain}");
    }
    assert!(!plain.contains("snapshot"), "{plain}");
    let verbose =
        transcript(conversation(), &page, &Shown { verbose: true, home, ..shown_in(&options) });
    assert!(
        verbose.contains(
            "snapshot before the turn of project: 120 files, 3 left out, 45 ms (1a2b3c4)\n"
        ),
        "{verbose}"
    );
    assert!(verbose.contains("snapshot after the turn of project: "), "{verbose}");
}

/// O1 of plan r017 slice 2: a turn whose newest `undo_applied` is an undo has no undo
/// hint; after a redo the hint is back. `--last` drops the `undo_applied` from its page,
/// so `Shown::last_undone` says it.
#[test]
fn history_shows_no_undo_hint_for_a_turn_that_undo_took_back() {
    let options = RenderOptions::new(80).with_terminal(false);
    let shown = |page: Vec<EventEnvelope>, last_undone| {
        let page = ConversationHistoryResult { events: page, next_cursor: None };
        transcript(conversation(), &page, &Shown { last_undone, ..shown_in(&options) })
    };
    let hinted = "changed 1 file  in ~ \u{b7} efr undo reverts this turn\n";
    let undone = shown(undo_events(), false);
    assert!(undone.contains("changed 1 file  in ~\n") && !undone.contains(hinted), "{undone}");
    let mut redone = undo_events();
    let mut redo = redone.last().unwrap().clone();
    if let Event::UndoApplied { redo: slot, .. } = &mut redo.event {
        *slot = true;
    }
    redo.seq = Seq::new(redo.seq.get() + 1);
    redone.push(redo);
    assert!(shown(redone, false).contains(hinted));
    // NOTE: the page of `--last`: the events of the turn, with its start.
    let started = Event::TurnStarted {
        turn_id: turn(),
        cwd: "/home/user".into(),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    };
    let mut last = vec![envelope(0, started)];
    last.extend(undo_events().into_iter().filter(|envelope| envelope.event.turn_id().is_some()));
    assert!(shown(last.clone(), false).contains(hinted));
    let shown_last = shown(last, true);
    assert!(
        shown_last.contains("changed 1 file  in ~\n") && !shown_last.contains(hinted),
        "{shown_last}"
    );
}

/// A turn that started job j1, the job's end, and a turn that its notice started.
fn job_events() -> Vec<EventEnvelope> {
    let wake: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-0000000000f2".parse().unwrap();
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c9".parse().unwrap();
    let notice = |n: u64| {
        Event::JobNotice {
        conversation_id: conversation(),
        turn_id: wake,
        job_id: efr_protocol::JobId::nth(1),
        notice_kind: efr_protocol::NoticeKind::Exited,
        woke: true,
        source_seq: Seq::new(n),
        not_user_input: true,
        text: "<job id=\"j1\" state=\"exited\" exit=\"2\">\nefr: this is a job notice\n\u{1b}[2Jfail \u{202e}x\n</job>".to_owned(),
        facts: None,
    }
    };
    let events = vec![
        Event::PromptQueued {
            turn_id: turn(),
            command_id,
            text: "start the build in the background".to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        },
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "cargo build", "background": true }),
            manual_input: false,
            launch: Some(Launch::contained()),
            freeform: false,
        },
        Event::JobStarted {
            turn_id: turn(),
            call_id: call(),
            job: crate::testing::job(1, "cargo build"),
            launcher_pid: 4242,
            launcher_start: 99,
        },
        Event::JobEnded {
            job_id: efr_protocol::JobId::nth(1),
            state: efr_protocol::JobState::Exited,
            exit_code: Some(2),
            stopped_by: None,
            output_bytes: 2_000,
            ran_secs: 61,
            tail: "error[E0308]: mismatched types\n\u{1b}]0;title\u{7}\u{202e}evil".to_owned(),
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
        },
        notice(4),
        notice(4),
        Event::TurnStarted {
            turn_id: wake,
            cwd: PathBuf::from("/home/user/project"),
            scope: Scope::Machine,
            settings: None,
            unread_attachments: Vec::new(),
        },
    ];
    events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect()
}

#[test]
fn wake_turn_marked_in_history() {
    let page = ConversationHistoryResult { events: job_events(), next_cursor: None };
    let options = RenderOptions::new(80).with_terminal(false);
    let plain = show(&page, &options);
    // NOTE: the page holds no end of the call: its row names it, with no mark of how it
    // ended.
    assert!(plain.contains("\u{b7} $ cargo build\n"), "{plain}");
    assert!(
        plain
            .contains("job j1 started \u{b7} output $SCRATCH/jobs/j1.out \u{b7} ends in 180 min\n"),
        "{plain}"
    );
    assert!(
        plain.contains("  \u{2717} job j1 ended after 1m 01s  exit 2 \u{b7} efr jobs\n"),
        "{plain}"
    );
    assert_eq!(
        plain
            .matches("  \u{21aa} job j1: a job notice started this turn (not your input)\n")
            .count(),
        1,
        "one head row for the turn, however many notices it took: {plain}"
    );
    // NOTE: the head row names the title of the conversation when efrd named it
    // (LN7-Wake).
    let head =
        super::Head { title: Some("CPU monitor".to_owned()), place: "app".to_owned(), turns: 2 };
    let titled =
        transcript(conversation(), &page, &Shown { head: Some(&head), ..shown_in(&options) });
    assert!(
        titled.contains("  \u{21aa} job j1 (CPU monitor): a job notice started this turn"),
        "{titled}"
    );
    assert!(!plain.contains("mismatched"), "the tail shows only with --verbose: {plain}");

    let verbose = transcript(conversation(), &page, &Shown { verbose: true, ..shown_in(&options) });
    assert!(verbose.contains("    error[E0308]: mismatched types\n"), "{verbose}");
    assert!(verbose.contains("    efr: this is a job notice\n"), "{verbose}");
    // NOTE: the tail and the notice come from a program: no escape or format character
    // reaches the terminal.
    assert!(!verbose.contains('\u{1b}') && !verbose.contains('\u{202e}'), "{verbose:?}");
    assert!(verbose.contains("\u{241b}]0;title\u{2407}\u{fffd}evil"), "{verbose}");
}

#[test]
fn history_shows_job_port_forwards() {
    let port = |port: u16, outcome: efr_protocol::ForwardOutcome| Event::JobPortForwarded {
        job_id: efr_protocol::JobId::nth(1),
        listen: "::1".to_owned(),
        port,
        outcome,
        by_job: None,
        reason: None,
    };
    let page = ConversationHistoryResult {
        events: vec![
            envelope(1, port(5173, efr_protocol::ForwardOutcome::Forwarded)),
            envelope(2, port(5174, efr_protocol::ForwardOutcome::InUse)),
        ],
        next_cursor: None,
    };
    let plain = show(&page, &RenderOptions::new(80).with_terminal(false));
    assert!(plain.contains("job j1 listens on [::1]:5173 -> http://localhost:5173\n"), "{plain}");
    assert!(
        plain.contains(
            "job j1 listens on [::1]:5174; not forwarded: 127.0.0.1:5174 is in use on this \
             machine\n"
        ),
        "{plain}"
    );
    assert!(!plain.contains('\u{1b}'), "{plain:?}");

    let terminal = show(&page, &RenderOptions::new(80));
    assert_eq!(
        terminal.matches("\u{1b}]8;;http://localhost:5173\u{1b}\\").count(),
        1,
        "{terminal:?}"
    );
    assert!(!terminal.contains("\u{1b}]8;;http://localhost:5174"), "{terminal:?}");
}

/// M2 of the real run of slice 1: a completed turn whose calls are not on the page gets
/// the changes row of the view, with the names of its files. A failed turn that undo
/// cannot take back counts its files: the rows of its calls name them (TM-Commands 4).
#[test]
fn a_turn_that_undo_cannot_take_back_shows_the_changes_row_or_the_count_of_its_files() {
    let file = |path: &str, added: u32, removed: u32| efr_protocol::FileChange {
        path: path.to_owned(),
        kind: efr_protocol::ChangeKind::Modified,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    };
    let changes = efr_protocol::FileChanges::from_files(vec![
        file("src/a.rs", 3, 1),
        file("tests/steer.rs", 7, 0),
    ]);
    let completed = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        context: None,
        changes: Some(changes.clone()),
        stop: None,
        undo: None,
    };
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "the provider went away"),
        usage: None,
        context: None,
        changes: Some(changes.clone()),
        undo: None,
        account_out: None,
    };
    let options = RenderOptions::new(80).with_terminal(false);

    let text = show(&page_of(vec![completed]), &options);
    assert!(text.contains("2 files changed  +10 -1  a.rs, steer.rs\n"), "{text}");
    let text = show(&page_of(vec![failed]), &options);
    assert!(text.contains("2 files changed  +10 -1\n"), "{text}");
    // A turn that changed no file shows no line.
    let none = ConversationHistoryResult {
        events: vec![envelope(
            1,
            Event::TurnCompleted {
                turn_id: turn(),
                usage: None,
                context: None,
                changes: None,
                stop: None,
                undo: None,
            },
        )],
        next_cursor: None,
    };
    assert!(!show(&none, &options).contains("changed"));
}

/// The transcript of `page` without colour, verbose or not.
fn plain(page: &ConversationHistoryResult, verbose: bool) -> String {
    let options = RenderOptions::new(80).with_terminal(false);
    transcript(conversation(), page, &Shown { verbose, ..shown_in(&options) })
}

/// A page of `events`, numbered from 1.
fn page_of(events: Vec<Event>) -> ConversationHistoryResult {
    ConversationHistoryResult {
        events: events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect(),
        next_cursor: None,
    }
}

#[test]
fn interrupted_partial_prints_once() {
    // The live order of an interrupt: the update, the request that flushes it, then the
    // completion of the same text and the end.
    let page = page_of(vec![
        Event::AssistantMessageUpdated {
            turn_id: turn(),
            index: 0,
            offset: 0,
            delta: "Once upon a time".to_owned(),
        },
        Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Shell },
        Event::AssistantMessageCompleted {
            turn_id: turn(),
            index: 0,
            text: "Once upon a time".to_owned(),
        },
        Event::TurnInterrupted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
    ]);

    let text = plain(&page, false);

    assert_eq!(text.matches("Once upon a time").count(), 1, "{text}");
    assert!(text.ends_with("Once upon a time\n\n  \u{25a0} interrupted\n"), "{text}");
}

#[test]
fn a_completion_with_more_text_than_the_flush_still_prints() {
    let page = page_of(vec![
        Event::AssistantMessageUpdated {
            turn_id: turn(),
            index: 0,
            offset: 0,
            delta: "Once".to_owned(),
        },
        Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Shell },
        Event::AssistantMessageCompleted {
            turn_id: turn(),
            index: 0,
            text: "Once upon a time".to_owned(),
        },
    ]);

    let text = plain(&page, false);

    assert!(text.contains("Once upon a time\n"), "the whole text is never lost: {text}");
}

#[test]
fn history_verbose_shows_the_reask() {
    let judged = |reasked| Event::ExitJudged {
        turn_id: turn(),
        call_id: call(),
        judge: JudgeKind::Classifier,
        verdict: Verdict::Allow,
        model: Some("gpt-6-luna".to_owned()),
        latency_ms: Some(2_410),
        risk: Some(Risk::Low),
        user_authorization: None,
        category: Some("file edit".to_owned()),
        rationale: Some("you asked to add the alias".to_owned()),
        record_sha256: None,
        cached: false,
        chain_step: Some(ChainStep::ClassifierModel),
        skipped: Vec::new(),
        reasked,
        refused: Vec::new(),
    };

    let verbose = plain(&page_of(vec![judged(true)]), true);
    assert!(
        verbose.contains(
            "  model gpt-6-luna; the reviewer model; 2410 ms; asked again for a real reason\n"
        ),
        "{verbose}"
    );
    assert!(!plain(&page_of(vec![judged(true)]), false).contains("asked again"), "--verbose only");
    assert!(!plain(&page_of(vec![judged(false)]), true).contains("asked again"));
}

#[test]
fn history_verbose_shows_usage_per_turn() {
    let second: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-0000000000f2".parse().unwrap();
    let usage = efr_protocol::Usage {
        cached_input_tokens: 16_600,
        cache_write_tokens: 1_200,
        cache_write_1h_tokens: 1_200,
        ..efr_protocol::Usage::new(18_200, 1_100)
    };
    let page = page_of(vec![
        Event::TurnCompleted {
            turn_id: turn(),
            usage: Some(usage),
            context: None,
            changes: None,
            stop: None,
            undo: None,
        },
        Event::TurnInterrupted {
            turn_id: second,
            usage: Some(efr_protocol::Usage::new(900, 12)),
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
    ]);

    let verbose = plain(&page, true);
    // NOTE: the tokens of a done turn stand on its done row.
    assert!(verbose.contains("done  18.2k in \u{b7} 1.1k out \u{b7} cache 91%\n"), "{verbose}");
    assert!(verbose.contains("interrupted\n  900 in, 12 out\n"), "interrupted too: {verbose}");
    let quiet = plain(&page, false);
    assert!(!quiet.contains(" in, "), "only --verbose shows the tokens: {quiet}");
}

#[test]
fn history_says_who_moved_a_call_to_a_job_and_what_the_move_covered() {
    let mut job = crate::testing::job(3, "make deploy");
    job.ends_by = job.started_at + jiff::SignedDuration::from_mins(60);
    let mut exit = exit_info(&[ExitKind::Write], Launch::Direct);
    exit.facts = vec!["a job asks in cautious".to_owned()];
    job.moved_from = Some(efr_protocol::MovedCall {
        call_id: call(),
        turn_id: turn(),
        after_secs: 42,
        exits: vec![exit],
        launcher: false,
    });
    let events = vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "make deploy" }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::JobStarted {
            turn_id: turn(),
            call_id: call(),
            job,
            launcher_pid: 4242,
            launcher_start: 99,
        },
    ];
    let page = ConversationHistoryResult {
        events: events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect(),
        next_cursor: None,
    };
    let plain = show(&page, &RenderOptions::new(100).with_terminal(false));
    assert!(plain.contains("job j3 \u{b7} $SCRATCH/jobs/j3.out\n"), "{plain}");
    assert!(plain.contains("your move covered: write; efr: a job asks in cautious\n"), "{plain}");
}

/// Two turns of TM-Commands frame 4: the prompts at 14:31 and 14:40, on the work account
/// of `anthropic-api` and then on the ChatGPT account `b`, in cautious mode.
fn two_turns() -> ConversationHistoryResult {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let at = |time: &str| format!("2026-10-04T{time}:00Z").parse::<jiff::Timestamp>().unwrap();
    let mut events = Vec::new();
    let turns = [
        (
            "a steer sometimes lands after the turn ended. find the race",
            "14:31",
            "anthropic-api.work",
            "claude-opus-5-5",
            "high",
            2,
        ),
        (
            "review the fix as a second pair of eyes",
            "14:40",
            "openai-subscription.b",
            "gpt-5.5",
            "medium",
            3,
        ),
    ];
    for (text, time, provider, model, effort, n) in turns {
        let turn_id: efr_protocol::TurnId =
            format!("019a9b1c-3d00-7a10-8b20-00000000000{n}").parse().unwrap();
        let queued = Event::PromptQueued {
            turn_id,
            command_id,
            text: text.to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        };
        let settings = EffectiveSettings {
            mode: Mode::Cautious,
            model: model.to_owned(),
            effort: Some(effort.to_owned()),
            provider: Some(provider.to_owned()),
            many_accounts: false,
            overridden: OverriddenSettings::default(),
            fallback: None,
            default_effort: None,
            mode_pick: None,
        };
        let started = Event::TurnStarted {
            turn_id,
            cwd: "/home/u/p/app".into(),
            scope: Scope::Machine,
            settings: Some(settings),
            unread_attachments: Vec::new(),
        };
        for event in [queued, started] {
            let seq = u64::try_from(events.len()).unwrap() + 1;
            events.push(EventEnvelope { at: at(time), ..envelope(seq, event) });
        }
    }
    ConversationHistoryResult { events, next_cursor: None }
}

/// The transcript of [`two_turns`] with `head`, in `depth`.
fn design_transcript(
    head: &super::Head,
    id: &str,
    depth: efr_test_support::design::Depth,
) -> String {
    let options = crate::testing::design_options(depth, 100);
    let shown = Shown { head: Some(head), ..shown_in(&options) };
    transcript(id.parse().unwrap(), &two_turns(), &shown)
}

/// TM-Commands frame 4: the head, the prompt line with its time, the model line under it
/// and the last line, in the three depths. The rows of the calls and the end lines come
/// from the calls and the turn slices, the `⇄` line from `format::route::model_line`.
#[test]
fn the_head_the_prompts_and_the_model_lines_of_a_transcript_are_the_design() {
    use efr_test_support::design::{Depth, Frame, assert_rows};

    let frame = Frame::load("TM-Commands", 4).unwrap();
    let head = super::Head {
        title: Some("fix steer race in turn loop".to_owned()),
        place: "app".to_owned(),
        turns: 3,
    };
    for depth in Depth::ALL {
        let text = design_transcript(&head, "019a9b11-3d00-7a10-8b20-000000000001", depth);
        let rows: Vec<&str> = text.lines().collect();
        let row = |at: usize| format!("{}\n", rows[at]);
        assert_eq!(crate::testing::bare(rows[1]), "", "a blank row after the head");
        assert_rows(&frame, 1..=1, &row(0), depth);
        assert_rows(&frame, 3..=4, &format!("{}{}", row(2), row(3)), depth);
        assert_rows(&frame, 15..=16, &format!("{}{}", row(5), row(6)), depth);
        crate::testing::assert_tm(&frame, 22..=22, &row(rows.len() - 1), depth);
    }
}

/// TM-Scope frame 11, row 7: the head of the home conversation.
#[test]
fn the_head_of_the_home_conversation_is_the_design() {
    use efr_test_support::design::{Depth, Frame, assert_rows};

    let frame = Frame::load("TM-Scope", 11).unwrap();
    let head = super::Head {
        title: Some("nftables rules".to_owned()),
        place: format!("{} home", efr_render::Glyphs::UNICODE.home),
        turns: 5,
    };
    for depth in Depth::ALL {
        let text = design_transcript(&head, "019a7c02-3d00-7a10-8b20-000000000001", depth);
        let first = text.lines().next().unwrap();
        assert_rows(&frame, 7..=7, &format!("{first}\n"), depth);
    }
}

/// The first turn of TM-Commands frame 4 with its calls, its answer and its end: the
/// rows of the calls are the view's (`follow::Call`), the end lines the turn's.
fn first_turn_with_calls() -> ConversationHistoryResult {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let turn_id: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-000000000002".parse().unwrap();
    let at = |time: &str| format!("2026-10-04T{time}Z").parse::<jiff::Timestamp>().unwrap();
    let call = |n: u8| -> efr_protocol::CallId {
        format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
    };
    let started = |n: u8, tool: &str, input: serde_json::Value| Event::ToolCallStarted {
        turn_id,
        call_id: call(n),
        tool: tool.to_owned(),
        input,
        manual_input: false,
        launch: None,
        freeform: false,
    };
    let ended = |n: u8, code: Option<i32>, changes: Option<efr_protocol::FileChanges>| {
        Event::ToolCallCompleted {
            turn_id,
            call_id: call(n),
            output: String::new(),
            truncated: false,
            is_error: code.is_some_and(|code| code != 0),
            exit_code: code,
            sandbox: None,
            refusal: None,
            changes,
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        }
    };
    let turn_rs = efr_protocol::FileChange {
        path: "crates/efr-daemon/src/turn.rs".to_owned(),
        kind: efr_protocol::ChangeKind::Modified,
        from: None,
        added: 5,
        removed: 3,
        binary: false,
        uncounted: false,
    };
    let changes = efr_protocol::FileChanges { files: vec![turn_rs], more: 0, added: 5, removed: 3 };
    let mut usage = efr_protocol::Usage::new(100_000, 4_200);
    usage.cached_input_tokens = 91_000;
    let push = "git push -u origin fix/steer-race";
    let events = [
        (
            "14:31:00",
            Event::PromptQueued {
                turn_id,
                command_id,
                text: "a steer sometimes lands after the turn ended. find the race".to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        ),
        (
            "14:31:00",
            Event::TurnStarted {
                turn_id,
                cwd: "/home/u/p/app".into(),
                scope: Scope::Machine,
                settings: Some(EffectiveSettings {
                    mode: Mode::Cautious,
                    model: "claude-opus-5-5".to_owned(),
                    effort: Some("high".to_owned()),
                    provider: Some("anthropic-api.work".to_owned()),
                    many_accounts: false,
                    overridden: OverriddenSettings::default(),
                    fallback: None,
                    default_effort: None,
                    mode_pick: None,
                }),
                unread_attachments: Vec::new(),
            },
        ),
        ("14:31:05", started(1, "shell", json!({ "command": "cargo test -p efr-daemon steer" }))),
        ("14:31:43", ended(1, Some(0), None)),
        (
            "14:31:44",
            started(2, "shell", json!({ "command": "cargo clippy -p efr-daemon -- -D warnings" })),
        ),
        ("14:31:53", ended(2, Some(101), None)),
        (
            "14:31:54",
            started(
                3,
                "edit",
                json!({ "path": "crates/efr-daemon/src/turn.rs", "old_string": "a", "new_string": "b" }),
            ),
        ),
        ("14:31:54.5", ended(3, None, Some(changes.clone()))),
        ("14:31:56", started(4, "shell", json!({ "command": push }))),
        (
            "14:31:56",
            Event::ApprovalRequested {
                turn_id,
                call_id: call(4),
                summary: format!("shell: network (github.com); run {push:?}"),
                diff_preview: None,
                interactive: false,
                exit: None,
                expires_in_secs: None,
                local_only: false,
                reason: None,
            },
        ),
        (
            "14:31:56",
            Event::ApprovalResolved {
                turn_id,
                call_id: call(4),
                decision: ApprovalDecision::Allow,
                origin: Origin::Shell,
            },
        ),
        ("14:31:59.1", ended(4, Some(0), None)),
        (
            "14:32:42",
            Event::TurnCompleted {
                turn_id,
                usage: Some(usage),
                changes: Some(changes),
                context: Some(efr_protocol::ContextUse {
                    tokens: 43_000,
                    limit: 100_000,
                    window: 272_000,
                }),
                stop: None,
                undo: None,
            },
        ),
    ];
    let events = events
        .into_iter()
        .zip(1..)
        .map(|((time, event), seq)| EventEnvelope { at: at(time), ..envelope(seq, event) })
        .collect();
    ConversationHistoryResult { events, next_cursor: None }
}

/// TM-Commands frame 4, rows 5 to 11: the rows of the calls, the answer line and the end
/// lines of a turn, at 2 columns under its prompt, in the three depths.
#[test]
fn the_calls_and_the_end_lines_of_a_transcript_are_the_design() {
    use efr_test_support::design::{Depth, Frame};

    use crate::testing::{check_tm, tm_form};

    let frame = Frame::load("TM-Commands", 4).unwrap();
    let head = super::Head {
        title: Some("fix steer race in turn loop".to_owned()),
        place: "app".to_owned(),
        turns: 1,
    };
    for depth in Depth::ALL {
        let options = crate::testing::design_options(depth, 100);
        let shown = Shown { head: Some(&head), ..shown_in(&options) };
        let id = "019a9b11-3d00-7a10-8b20-000000000001".parse().unwrap();
        // NOTE: the label of a long shell command and its command row (the spec row
        // "Naming") replace the TM row of the command; the tests of naming own them.
        let text = tm_form(&transcript(id, &first_turn_with_calls(), &shown));
        let rows: Vec<String> = text.lines().map(|row| format!("{row}\n")).collect();
        let done =
            rows.iter().position(|row| crate::testing::bare(row).contains(" done ")).unwrap();
        check_tm(&frame, 3..=11, &rows[2..=done].concat(), depth, |_, _| false).unwrap();
    }
}

/// TM-Commands frame 4 whole: [`first_turn_with_calls`], then a turn on another model
/// that sent no effort, whose start compacted the context, and three reads.
fn commands_4() -> ConversationHistoryResult {
    let mut page = first_turn_with_calls();
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c2".parse().unwrap();
    let turn_id: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-000000000003".parse().unwrap();
    let at = |time: &str| format!("2026-10-04T{time}Z").parse::<jiff::Timestamp>().unwrap();
    let call = |n: u8| -> efr_protocol::CallId {
        format!("019a9b1c-3d00-7a10-8b20-0000000002{n:02x}").parse().unwrap()
    };
    let read = |n: u8, path: &str| Event::ToolCallStarted {
        turn_id,
        call_id: call(n),
        tool: "read_file".to_owned(),
        input: json!({ "path": path }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    let ended = |n: u8| Event::ToolCallCompleted {
        turn_id,
        call_id: call(n),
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
    let side = |provider: &str, model: &str, effort: Option<&str>, default: Option<&str>| {
        efr_protocol::SwitchedModel {
            provider: Some(provider.to_owned()),
            model: model.to_owned(),
            effort: effort.map(str::to_owned),
            default_effort: default.map(str::to_owned),
        }
    };
    let mut compacted = compaction(CompactionTrigger::Auto, 6_050);
    compacted.tokens_before = 86_400;
    compacted.turn_id = Some(turn_id);
    let events = [
        (
            "14:40:00",
            Event::PromptQueued {
                turn_id,
                command_id,
                text: "review the fix as a second pair of eyes".to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        ),
        (
            "14:40:00",
            Event::TurnStarted {
                turn_id,
                cwd: "/home/u/p/app".into(),
                scope: Scope::Machine,
                settings: Some(EffectiveSettings {
                    mode: Mode::Cautious,
                    model: "gpt-5.5".to_owned(),
                    effort: None,
                    default_effort: Some("medium".to_owned()),
                    provider: Some("openai-subscription.b".to_owned()),
                    many_accounts: false,
                    overridden: OverriddenSettings::default(),
                    fallback: None,
                    mode_pick: None,
                }),
                unread_attachments: Vec::new(),
            },
        ),
        (
            "14:40:00",
            Event::ModelSwitched {
                turn_id,
                from: side("anthropic-api.work", "claude-opus-5-5", Some("high"), None),
                to: side("openai-subscription.b", "gpt-5.5", None, Some("medium")),
            },
        ),
        ("14:40:01", Event::ConversationCompacted(compacted)),
        ("14:40:02", read(1, "/home/u/p/app/crates/efr-daemon/src/turn.rs")),
        ("14:40:03", ended(1)),
        ("14:40:04", read(2, "crates/efr-daemon/src/rpc.rs")),
        ("14:40:05", ended(2)),
        ("14:40:06", read(3, "crates/efr-daemon/tests/steer.rs")),
        ("14:40:07", ended(3)),
        (
            "14:40:22",
            Event::TurnCompleted {
                turn_id,
                // NOTE: an input below 2,048 tokens shows no cache share (TM-Endings note);
                // the board's line has none.
                usage: Some(efr_protocol::Usage::new(1_900, 1_400)),
                changes: None,
                context: Some(efr_protocol::ContextUse {
                    tokens: 6_000,
                    limit: 100_000,
                    window: 272_000,
                }),
                stop: None,
                undo: None,
            },
        ),
    ];
    let first = page.events.len() as u64 + 1;
    page.events.extend(
        events
            .into_iter()
            .zip(first..)
            .map(|((time, event), seq)| EventEnvelope { at: at(time), ..envelope(seq, event) }),
    );
    page
}

/// TM-Commands frame 4, every row from the head to the last line, in the three depths:
/// the `⇄` line stands between the turns, before the prompt of its turn, with the
/// compaction that came with the switch; the changes line counts the files that the
/// rows above name; each read is a row of its own (DECISIONS.md).
#[test]
fn a_transcript_of_two_turns_is_the_design() {
    use efr_test_support::design::{Depth, Frame};

    use crate::testing::{check_tm, tm_form};

    let frame = Frame::load("TM-Commands", 4).unwrap();
    let head = super::Head {
        title: Some("fix steer race in turn loop".to_owned()),
        place: "app".to_owned(),
        turns: 3,
    };
    for depth in Depth::ALL {
        let options = crate::testing::design_options(depth, 100);
        let shown =
            Shown { home: Some(Path::new("/home/u")), head: Some(&head), ..shown_in(&options) };
        let id = "019a9b11-3d00-7a10-8b20-000000000001".parse().unwrap();
        // NOTE: the label of a long shell command and its command row are the tests of
        // naming's (see above).
        let text = tm_form(&transcript(id, &commands_4(), &shown));
        check_tm(&frame, 1..=22, &text, depth, |_, _| false).unwrap();
    }
}

/// The spec row "Questions" (it replaces TM-Questions 0.0.12, frame 8): the question of
/// the model that was answered is two rows at column 0, `? <question>` and `› <answer>`,
/// with no option rows and no row of its call.
#[test]
fn the_question_of_the_model_shows_its_answer_under_it() {
    let question_id: QuestionId = "019a9b1c-3d00-7a10-8b20-0000000000e1".parse().unwrap();
    let option = |label: &str, description: &str| efr_protocol::QuestionOption {
        label: label.to_owned(),
        description: Some(description.to_owned()),
    };
    let events = vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "ask_user".to_owned(),
            input: json!({ "question": "Which database should the tests use?" }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::UserQuestionRequested {
            turn_id: turn(),
            call_id: call(),
            question_id,
            question: "Which database should the tests use?".to_owned(),
            options: vec![
                option("Postgres 16", "the same as production; I recommend it"),
                option("SQLite", "fast and needs no server, but it has no JSONB"),
            ],
        },
        Event::UserQuestionAnswered {
            turn_id: turn(),
            question_id,
            answer: efr_protocol::UserAnswer::Replied {
                reply: efr_protocol::QuestionReply::Option { index: 0 },
            },
            origin: Some(Origin::Shell),
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: "The user chose option 1: \"Postgres 16\".".to_owned(),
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
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let shown = show(&page, &RenderOptions::new(100).with_terminal(false));
    let (_, body) = shown.split_once("\n\n").unwrap();
    assert_eq!(
        body,
        "? Which database should the tests use?
\u{203a} Postgres 16
"
    );
}

/// `--verbose` names the needs that each shell call declared under its row, also a
/// view, which has no record; a call whose needs break a rule reads as refused with
/// the rule (efr's r015 fix plan, C7).
#[test]
fn history_verbose_names_the_declared_needs_and_the_refusal_of_invalid_ones() {
    let needs = json!({
        "network": true,
        "view": ["network"],
        "hosts": ["github.com:22"],
        "reason": "the user asked for the ports",
    });
    let events = vec![
        Event::ToolCallStarted {
            turn_id: turn(),
            call_id: call(),
            tool: "shell".to_owned(),
            input: json!({ "command": "ss -tlnp", "needs": needs }),
            manual_input: false,
            launch: None,
            freeform: false,
        },
        Event::ToolCallCompleted {
            turn_id: turn(),
            call_id: call(),
            output: String::new(),
            truncated: false,
            is_error: true,
            exit_code: None,
            sandbox: None,
            refusal: Some("needs.reason is missing".to_owned()),
            changes: None,
            diff: None,
            proof: None,
            quiet: false,
            left_running: false,
            attachments: Vec::new(),
            refusal_kind: None,
            interrupted: false,
        },
    ];
    let events = events.into_iter().zip(1..).map(|(event, seq)| envelope(seq, event)).collect();
    let page = ConversationHistoryResult { events, next_cursor: None };
    let options = RenderOptions::new(100).with_terminal(false);
    let plain = show(&page, &options);
    assert!(plain.contains("$ ss -tlnp  refused \u{b7} needs.reason is missing\n"), "{plain}");
    assert!(!plain.contains("needs: "), "only with --verbose: {plain}");
    let verbose = transcript(conversation(), &page, &Shown { verbose: true, ..shown_in(&options) });
    assert!(
        verbose.contains(
            "refused \u{b7} needs.reason is missing\n    needs: hosts github.com:22, network, \
             view network\n"
        ),
        "{verbose}"
    );
    assert!(!verbose.contains("the user asked for the ports"), "no reason: {verbose}");
}

/// The pages come back newest first and join oldest first; each read gets the cursor of
/// the page before and the ask that `more` gave, and the reads stop when `more` says so,
/// when no page is before, or at the most reads.
#[test]
fn the_pages_read_back_join_oldest_first_and_stop_as_asked() {
    // NOTE: page `n` holds the numbers 10n to 10n + 2, and page 0 is the oldest.
    let pages_of = |reads: usize, stop_at: u32| {
        let mut asked = Vec::new();
        let read = |cursor: Option<PageCursor>, ask: u32| {
            asked.push((cursor.as_ref().map(|cursor| cursor.as_str().to_owned()), ask));
            let n = 4 - u32::try_from(asked.len()).unwrap();
            let page: Vec<u32> = (0..3).map(|i| 10 * n + i).collect();
            let next = (n > 0).then(|| PageCursor::new(format!("c{}", n - 1)));
            std::future::ready(Ok((page, next)))
        };
        let more = |page: &[u32]| (page[0] > stop_at).then(|| page[0]);
        let events = futures::executor::block_on(super::pages_back(reads, 7, read, more));
        (events.unwrap(), asked)
    };
    let (events, asked) = pages_of(10, 0);
    assert_eq!(events, [0, 1, 2, 10, 11, 12, 20, 21, 22, 30, 31, 32]);
    assert_eq!(
        asked,
        [
            (None, 7),
            (Some("c2".to_owned()), 30),
            (Some("c1".to_owned()), 20),
            (Some("c0".to_owned()), 10)
        ]
    );
    let (events, asked) = pages_of(10, 20);
    assert_eq!(events, [20, 21, 22, 30, 31, 32]);
    assert_eq!(asked.len(), 2);
    let (events, _) = pages_of(1, 0);
    assert_eq!(events, [30, 31, 32]);
}

mod attach;
mod fold;
mod lanes;
mod web;
