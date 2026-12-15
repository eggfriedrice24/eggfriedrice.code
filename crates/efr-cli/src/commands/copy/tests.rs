use efr_protocol::{
    Base64Bytes, CommandId, ConversationHistoryResult, Event, EventEnvelope, Method, Origin,
    PageCursor, Scope, TurnSettings,
};
use efr_test_support::design::{Depth, Frame, assert_rows, soft_wrap};
use pretty_assertions::assert_eq;

use super::{NO_ANSWER, NOT_TAKEN, answer_text, copied, osc52, row};
use crate::context::Context;
use crate::error::Exit;
use crate::run;
use crate::terminal::TermFacts;
use crate::testing::{
    CONVERSATION, TestEnv, capture, command, conversation, design_options, envelope,
    terminal_facts, turn,
};

/// The answer of LN7-Copy, "What lands in the clipboard", as the model wrote it, with
/// a citation mark.
const ANSWER: &str = "The CPU reached **86°C** at 14:02, above the 80°C mark of the \
                      monitor [[1]](<https://example.org/cpu>).\n\
                      \n\
                      - it stayed above 80°C for 3 minutes, while `cargo build --release` ran\n\
                      - the fan ran at 2400 rpm, and the CPU did *not* throttle\n\
                      \n\
                      The monitor goes on until 15:00. I tell you again if it passes 90°C.";

/// [`ANSWER`] as the clipboard gets it.
const PLAIN: &str = "The CPU reached 86°C at 14:02, above the 80°C mark of the monitor [1].\n\
                     \n\
                     - it stayed above 80°C for 3 minutes, while cargo build --release ran\n\
                     - the fan ran at 2400 rpm, and the CPU did not throttle\n\
                     \n\
                     The monitor goes on until 15:00. I tell you again if it passes 90°C.";

#[test]
fn the_answer_loses_its_marks_and_its_citation_links() {
    assert_eq!(answer_text(ANSWER), PLAIN);
}

/// LN7-Copy frames 1 to 8, the row under the command: `copied the last answer (1.2 KB)`
/// and the row of a terminal that takes no write, which the terminal wraps at 60.
#[test]
fn the_rows_are_the_design() {
    let size = "x".repeat(1_234);
    for number in 1..=8 {
        let frame = Frame::load("LN7-Copy", number).unwrap();
        let text = if number <= 4 { copied(&size) } else { NOT_TAKEN.to_owned() };
        let last = if frame.cols == 60 && number > 4 { 2 } else { 1 };
        let depths: &[Depth] =
            if frame.depth == Depth::NoColor { &[Depth::NoColor] } else { &Depth::ALL };
        for &depth in depths {
            let out = row(&text, &design_options(depth, frame.cols));
            assert_rows(&frame, 1..=last, &soft_wrap(&out, frame.cols), depth);
        }
    }
}

/// The events of a turn whose last answer is `answers`' last.
fn turn_with(answers: &[&str]) -> Vec<EventEnvelope> {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    let mut events = vec![
        envelope(
            1,
            Event::PromptQueued {
                turn_id: turn(),
                command_id,
                text: "how hot is the CPU?".to_owned(),
                origin: Origin::Shell,
                context: None,
                settings: TurnSettings::default(),
                steers: Vec::new(),
                attachments: Vec::new(),
            },
        ),
        envelope(
            2,
            Event::TurnStarted {
                turn_id: turn(),
                cwd: "/home/user/project".into(),
                scope: Scope::Machine,
                settings: None,
                unread_attachments: Vec::new(),
            },
        ),
    ];
    for (index, text) in answers.iter().enumerate() {
        let seq = 3 + index as u64;
        let index = u32::try_from(index).unwrap();
        let text = (*text).to_owned();
        events
            .push(envelope(seq, Event::AssistantMessageCompleted { turn_id: turn(), index, text }));
    }
    events
}

/// `efr copy <id>` with `term` against a daemon whose conversation has the events
/// `events`: the exit, stdout and stderr.
async fn copy(term: TermFacts, events: Vec<EventEnvelope>) -> (Exit, String, String) {
    copy_pages(term, vec![events]).await
}

/// [`copy`] against a daemon that answers with `pages`, the newest first: each page but
/// the last names a cursor for the next.
async fn copy_pages(term: TermFacts, pages: Vec<Vec<EventEnvelope>>) -> (Exit, String, String) {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = Context { term, ..env.context() };
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let count = pages.len();
        for (at, events) in pages.into_iter().enumerate() {
            let (id, method) = conn.request().await;
            let Method::ConversationHistory(params) = method else { panic!("expected history") };
            assert_eq!(params.conversation_id, conversation());
            assert_eq!(params.cursor.is_some(), at > 0, "page {at}");
            let next_cursor = (at + 1 < count).then(|| PageCursor::new(format!("c{}", at + 1)));
            conn.reply(id, &ConversationHistoryResult { events, next_cursor }).await;
        }
        conn.until_closed().await;
    };
    let line = command(&["copy", CONVERSATION]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    (exit, captured.stdout(), captured.stderr())
}

#[tokio::test]
async fn on_a_terminal_one_osc_52_write_carries_the_plain_text_and_the_row_follows() {
    let events = turn_with(&["I look at the sensors first.", ANSWER]);
    let (exit, stdout, stderr) = copy(terminal_facts(), events).await;
    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout.matches("\x1b]52;").count(), 1, "{stdout:?}");
    let encoded = stdout.strip_prefix("\x1b]52;c;").unwrap().split_once('\x07').unwrap().0;
    assert_eq!(Base64Bytes::decode(encoded).unwrap(), PLAIN.as_bytes());
    assert_eq!(stdout, format!("{}\x1b[2mcopied the last answer (271 B)\x1b[0m\n", osc52(PLAIN)));
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn off_a_terminal_the_text_goes_to_stdout_with_no_osc() {
    let (exit, stdout, stderr) = copy(TermFacts::default(), turn_with(&[ANSWER])).await;
    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, format!("{PLAIN}\n"));
}

#[tokio::test]
async fn a_last_turn_with_no_answer_copies_nothing_and_says_so() {
    let (exit, stdout, stderr) = copy(terminal_facts(), turn_with(&[])).await;
    assert_eq!(exit, Exit::Invalid);
    assert_eq!(stdout, "");
    assert_eq!(stderr, format!("\x1b[2m{NO_ANSWER}\x1b[0m\n"));
    // Off a terminal the row is plain, and stdout stays empty for a script.
    let (exit, stdout, stderr) = copy(TermFacts::default(), turn_with(&[])).await;
    assert_eq!((exit, stdout, stderr), (Exit::Invalid, String::new(), format!("{NO_ANSWER}\n")));
}

/// D17: after a turn that ended before its answer, such as one that Ctrl+C or a restart
/// stopped, `efr copy` copies the answer of the last turn that has one, also when it is
/// on an older page.
#[tokio::test]
async fn a_last_turn_with_no_answer_copies_the_answer_before_it() {
    let newer: efr_protocol::TurnId = "019a9b1c-3d00-7a10-8b20-000000000003".parse().unwrap();
    let stopped = vec![
        envelope(
            10,
            Event::TurnStarted {
                turn_id: newer,
                cwd: "/home/user/project".into(),
                scope: Scope::Machine,
                settings: None,
                unread_attachments: Vec::new(),
            },
        ),
        envelope(11, Event::TurnCancelled { turn_id: newer }),
    ];
    let mut one_page = turn_with(&[ANSWER]);
    one_page.extend(stopped.clone());
    let (exit, stdout, stderr) = copy(TermFacts::default(), one_page).await;
    assert_eq!((exit, stdout), (Exit::Success, format!("{PLAIN}\n")), "{stderr}");
    let pages = vec![stopped, turn_with(&[ANSWER])];
    let (exit, stdout, stderr) = copy_pages(TermFacts::default(), pages).await;
    assert_eq!((exit, stdout), (Exit::Success, format!("{PLAIN}\n")), "{stderr}");
}

#[tokio::test]
async fn gnu_screen_and_the_linux_console_get_the_row_and_no_write() {
    let screen = TermFacts { gnu_screen: true, ..terminal_facts() };
    let console = TermFacts { term: Some("linux".to_owned()), ..terminal_facts() };
    for term in [screen, console] {
        let (exit, stdout, stderr) = copy(term, turn_with(&[ANSWER])).await;
        assert_eq!(exit, Exit::Invalid);
        assert_eq!(stdout, "");
        assert_eq!(stderr, format!("\x1b[2m{NOT_TAKEN}\x1b[0m\n"));
    }
}
