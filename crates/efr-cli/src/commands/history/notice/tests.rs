//! `efr notice` against LN7-Wake 4 to 15 cell by cell (T9 of r017 slice 2), its reads
//! of the history, and its faults: it writes all rows or none.

use std::cell::RefCell;
use std::path::Path;
use std::sync::Arc;

use efr_protocol::{
    ConversationHistoryResult, ConversationId, ConversationsRecentResult, Event, EventEnvelope,
    Method, PageCursor, Seq,
};
use efr_test_support::design::{Depth, Frame, check_rows_where, soft_wrap, turns};
use jiff::tz::TimeZone;
use serde_json::json;

use super::{Mark, range_events};
use crate::commands::history::{Head, Shown, notice_rows};
use crate::context::Context;
use crate::error::{CliError, Exit};
use crate::format::fold::Talk;
use crate::run;
use crate::terminal::Size;
use crate::testing::{
    FixedScreen, InstantClock, TestEnv, bare, capture, command, design_options, terminal_facts,
};

/// The time zone of the tests.
static UTC: TimeZone = TimeZone::UTC;

/// The conversation of the frames.
const CONVERSATION: &str = "019a9b11-3d00-7a10-8b20-000000000001";

fn conversation() -> ConversationId {
    CONVERSATION.parse().unwrap()
}

/// The events of `script` from seq `first` on, at 14:02 on the daemon's clock.
fn envelopes(script: Vec<(i64, Event)>, first: u64) -> Vec<EventEnvelope> {
    let start: jiff::Timestamp = "2026-12-14T14:02:00Z".parse().unwrap();
    script
        .into_iter()
        .zip(first..)
        .map(|((millis, event), seq)| EventEnvelope {
            seq: Seq::new(seq),
            conversation_id: None,
            at: start + jiff::SignedDuration::from_millis(millis),
            event,
        })
        .collect()
}

/// The turn of LN7-Wake with `answer`, or the failed one with none, as `efr notice`
/// writes it at `cols` columns on `rows` rows in `depth`.
fn notice(answer: Option<&str>, depth: Depth, cols: u16, rows: u16) -> String {
    let options = design_options(depth, cols);
    let head =
        Head { title: Some(turns::WAKE_TITLE.to_owned()), place: "app".to_owned(), turns: 2 };
    let shown = Shown {
        options: &options,
        verbose: false,
        last: false,
        home: Some(Path::new(turns::HOME)),
        scratch_root: Some(Path::new(turns::SCRATCH_ROOT)),
        zone: &UTC,
        head: Some(&head),
        file_links: true,
        links: None,
        last_undone: false,
    };
    let page = ConversationHistoryResult {
        events: envelopes(turns::wake(conversation(), answer), 1),
        next_cursor: None,
    };
    notice_rows(conversation(), &page, &shown, Talk::room(rows))
}

/// The rows of LN7-Wake 4 to 15 that `efr notice` writes, cell by cell: from the head
/// row of the turn to the blank row above the next prompt. The screen of a frame at
/// 100 columns has 30 rows, at 60 columns 24 rows. With `NO_COLOR` the board draws
/// inline code without its backticks, which efr keeps when it shows no colour: the
/// answer compares without them, and the rows of that code by their text. The board
/// draws the word `failed` in the text colour, the reason under it muted and the fix
/// in the text colour, where the end row of a failed turn is bold in the colour of a
/// failure, its reason in the text colour and the command of the fix in the colour of
/// code, as TM-Endings 21 draws them: those cells compare by their text.
#[test]
fn the_turn_of_a_job_notice_is_ln7_wake() {
    for number in 4..=15 {
        let board = Frame::load("LN7-Wake", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let rows = if cols == 100 { 30 } else { 24 };
        let answer = match board.caption.as_deref().unwrap_or_default() {
            caption if caption.starts_with("Finished") => Some(turns::WAKE_FINISHED),
            caption if caption.starts_with("Longer") => Some(turns::WAKE_LONGER),
            _ => None,
        };
        let mut real = notice(answer, depth, cols, rows);
        let range = 1..board.rows.len() - 1;
        let shown = &board.rows[range.clone()];
        let code = shown
            .iter()
            .position(|row| depth == Depth::NoColor && row.text.contains("cargo build"));
        if code.is_some() {
            real = real.replace('`', "");
        }
        let failed = shown.iter().position(|row| row.text.contains("\u{2717} failed"));
        let text_only = |row: usize, col: usize| {
            code.is_some_and(|code| row == code || row == code + 1)
                || failed.is_some_and(|failed| (failed..=failed + 2).contains(&row) && col >= 4)
        };
        check_rows_where(&board, range, &soft_wrap(&real, cols), depth, text_only)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
}

/// The end of a job: a row of its own, of no turn.
fn job_ended() -> Event {
    serde_json::from_value(json!({
        "kind": "job_ended",
        "job_id": "j2",
        "state": "exited",
        "exit_code": 0,
        "output_bytes": 0,
        "tail": "",
    }))
    .unwrap()
}

/// The page of `events`, newest last, with a cursor when `more`.
fn page(events: Vec<EventEnvelope>, more: bool) -> ConversationHistoryResult {
    ConversationHistoryResult { events, next_cursor: more.then(|| PageCursor::new("older")) }
}

/// The cursor and the limit of a read.
type Asked = (Option<PageCursor>, u32);

/// The reads of `mark` against `pages`: each read gives the next page. Gives the events
/// of the range and what each read asked for.
fn reads(
    mark: &Mark,
    pages: Vec<ConversationHistoryResult>,
) -> (Result<Vec<EventEnvelope>, CliError>, Vec<Asked>) {
    let asked = RefCell::new(Vec::new());
    let mut pages = pages.into_iter();
    let read = |cursor, limit| {
        asked.borrow_mut().push((cursor, limit));
        let page = pages.next().expect("one read too many");
        async move { Ok(page) }
    };
    let events = futures::executor::block_on(range_events(mark, read));
    (events, asked.into_inner())
}

fn mark(first: u64, last: u64) -> Mark {
    Mark { conversation: conversation(), first: Seq::new(first), last: Seq::new(last) }
}

/// A job row is one read of 21 events, the range of a turn asks for its events and 20
/// more. A page that does not reach the first event of the range reads on from its
/// cursor, for the events that can stand between; three reads at most.
#[test]
fn a_mark_reads_its_range_and_twenty_events_more() {
    let row = envelopes(vec![(0, job_ended())], 40);
    let (events, asked) = reads(&mark(40, 40), vec![page(row, true)]);
    assert_eq!(events.unwrap().len(), 1);
    assert_eq!(asked, [(None, 21)]);
    // The turn of a job notice at 12 to 17, and 30 job rows after it: the first read
    // gives 22 to 47, the second the 10 events from 12.
    let mut all = envelopes(turns::wake(conversation(), Some("ok")), 12);
    all.extend(envelopes((0..30).map(|_| (0, job_ended())).collect(), 18));
    let newer = all.split_off(all.len() - 26);
    let (events, asked) = reads(&mark(12, 17), vec![page(newer, true), page(all, true)]);
    assert_eq!(asked, [(None, 26), (Some(PageCursor::new("older")), 10)]);
    let events = events.unwrap();
    let seqs: Vec<u64> = events.iter().map(|envelope| envelope.seq.get()).collect();
    assert_eq!(seqs, [12, 13, 14, 15, 16, 17]);
    // Three pages that never reach the first event: no rows.
    let short = || page(envelopes(vec![(0, job_ended())], 900), true);
    let (events, asked) = reads(&mark(12, 17), vec![short(), short(), short()]);
    assert!(matches!(events, Err(CliError::NoticeNotShown)));
    assert_eq!(asked.len(), 3);
    // No cursor: the history holds no older event.
    let (events, asked) = reads(&mark(12, 17), vec![page(Vec::new(), false)]);
    assert!(matches!(events, Err(CliError::NoticeNotShown)));
    assert_eq!(asked.len(), 1);
}

/// The range of a turn keeps only the events of that turn: a job row in it has a line
/// of its own. A range that starts at an event of a turn other than a woke
/// `job_notice` gives no rows.
#[test]
fn a_turn_range_holds_only_its_turn() {
    let mut script = turns::wake(conversation(), Some("ok"));
    script.insert(3, (0, job_ended()));
    let events = envelopes(script, 12);
    let (kept, _) = reads(&mark(12, 18), vec![page(events.clone(), false)]);
    let seqs: Vec<u64> = kept.unwrap().iter().map(|envelope| envelope.seq.get()).collect();
    assert_eq!(seqs, [12, 13, 14, 16, 17, 18]);
    let (kept, _) = reads(&mark(13, 18), vec![page(events, false)]);
    assert!(matches!(kept, Err(CliError::NoticeNotShown)));
}

#[test]
fn a_mark_is_a_conversation_and_a_range() {
    assert_eq!(Mark::parse(&format!("{CONVERSATION}:12-40")), Some(mark(12, 40)));
    assert_eq!(Mark::parse(&format!("{CONVERSATION}:7-7")), Some(mark(7, 7)));
    for text in [
        format!("{CONVERSATION}:40-12"),
        format!("{CONVERSATION}:+1-2"),
        format!("{CONVERSATION}:1-"),
        format!("{CONVERSATION}:1"),
        "019a9b11:1-2".to_owned(),
        String::new(),
    ] {
        assert_eq!(Mark::parse(&text), None, "{text}");
    }
}

/// A context of a terminal at 60 columns on 24 rows.
fn terminal(env: &TestEnv) -> Context {
    Context {
        term: terminal_facts(),
        screen: Arc::new(FixedScreen(Size { cols: 60, rows: 24 })),
        ..env.context()
    }
}

/// On a terminal `efr notice` reads the range, asks for the title of a turn, and writes
/// the rows of the turn: the answer rendered, never its Markdown, cut to the room of 24
/// rows.
#[tokio::test]
async fn notice_writes_the_rows_of_a_turn() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = terminal(&env);
    let (mut out, captured) = capture();
    let events = envelopes(turns::wake(conversation(), Some(turns::WAKE_FINISHED)), 12);
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        let Method::ConversationHistory(params) = method else { panic!("expected history") };
        assert_eq!((params.cursor, params.limit), (None, Some(26)));
        conn.reply(id, &page(events, true)).await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::ConversationsRecent(_)), "{}", method.name());
        conn.reply(id, &ConversationsRecentResult::default()).await;
        conn.until_closed().await;
    };
    let line = command(&["notice", &format!("{CONVERSATION}:12-17")]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    let written = captured.stdout();
    let plain = bare(&written);
    assert!(plain.starts_with("  \u{21aa} job j1: a job notice started this turn"), "{plain}");
    assert!(written.contains("\x1b[1m86\u{b0}C"), "{written:?}");
    assert!(!written.contains("**"), "{written}");
    assert!(plain.contains("\n  \u{2026} 3 more rows \u{b7} ,last shows all\n"), "{plain}");
    assert!(plain.ends_with("done  9s \u{b7} ctx 12%\n\n"), "{plain}");
    assert_eq!(captured.stderr(), "");
}

/// Off a terminal, with a mark that is not one, or past the deadline, `efr notice`
/// writes nothing and exits 1: the plugin then prints the plain text of its lines.
#[tokio::test]
async fn notice_writes_nothing_on_a_fault() {
    let env = TestEnv::new();
    let mark = format!("{CONVERSATION}:12-17");
    let nothing = (Exit::DaemonError, String::new(), String::new());
    // Not a terminal: no connection either.
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["notice", &mark]), &env.context(), &mut out).await;
    assert_eq!((exit, captured.stdout(), captured.stderr()), nothing);
    // A mark that is not one.
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["notice", "view:x:1-2"]), &terminal(&env), &mut out).await;
    assert_eq!((exit, captured.stdout(), captured.stderr()), nothing);
    // The deadline passes before the daemon answers: it never accepts.
    let _daemon = env.listen();
    let ctx = Context { clock: Arc::new(InstantClock), ..terminal(&env) };
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["notice", &mark]), &ctx, &mut out).await;
    assert_eq!((exit, captured.stdout(), captured.stderr()), nothing);
}
