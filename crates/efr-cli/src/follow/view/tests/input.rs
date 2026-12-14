//! The input row on a simulated screen: where it stands in the live zone, where the
//! cursor waits, what waits for the turn above the status row, the steer that a model
//! call read, and the prompt that the view follows after the turn.

use efr_protocol::{Event, EventEnvelope, ResentSteers, Scope, Seq, TurnId, TurnInterruptResult};
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::super::{Look, RESENT, TurnEnd, TurnView};
use super::at;
use crate::keys::Key;
use crate::row::Action;
use crate::terminal::Size;
use crate::testing::{Grid, call, turn};

const SIZE: Size = Size { cols: 50, rows: 20 };

/// No motion and no progress bar, so the screen is the same at every frame.
const LOOK: Look = Look { motion: false, summary: true, progress: false, bell: false, full: false };

fn turn_2() -> TurnId {
    "019a9b1c-3d00-7a10-8b20-000000000012".parse().unwrap()
}

/// A view with the input row that shows, on a screen of [`SIZE`].
fn row_view() -> (TurnView, Grid) {
    let options = RenderOptions::new(SIZE.cols).with_colour(ColourMode::None);
    let mut view = TurnView::new(turn(), options).with_look(LOOK).with_input();
    view.start();
    view.show_row(true);
    (view, Grid::new(SIZE.cols))
}

/// Types `text` into the row of `view`.
fn type_in(view: &mut TurnView, text: &str) {
    for byte in text.bytes() {
        let action = view.row_key(Key::Byte(byte));
        assert!(matches!(action, Action::Edited | Action::None), "{action:?}");
    }
}

/// The screen and the cursor, with the cursor drawn as `▏` in its cell.
fn screen(view: &mut TurnView, grid: &mut Grid, millis: i64) -> String {
    grid.write(&view.frame(SIZE, at(millis)));
    let (row, col) = grid.cursor();
    let mut lines = grid.lines();
    if lines.len() <= row {
        lines.resize(row + 1, String::new());
    }
    let line = &mut lines[row];
    let mut chars: Vec<char> = line.chars().collect();
    if chars.len() < col {
        chars.resize(col, ' ');
    }
    chars.insert(col, '\u{258f}');
    *line = chars.into_iter().collect();
    lines.join("\n")
}

fn event(view: &mut TurnView, seq: u64, millis: i64, event: Event) {
    let envelope =
        EventEnvelope { seq: Seq::new(seq), conversation_id: None, at: at(millis), event };
    view.envelope(&envelope, SIZE, true);
}

#[test]
fn the_row_waits_below_the_status_row_with_what_waits_for_the_turn() {
    let (mut view, mut grid) = row_view();
    let mut shots = vec![format!("[empty]\n{}", screen(&mut view, &mut grid, 0))];
    type_in(&mut view, "check the logs\nand then the config");
    shots.push(format!("[typed]\n{}", screen(&mut view, &mut grid, 100)));
    view.steered(Seq::new(11), "use the release build".to_owned());
    view.queued_prompt(turn_2(), "then update the docs".to_owned(), false);
    type_in(&mut view, "\x15");
    shots.push(format!("[pending]\n{}", screen(&mut view, &mut grid, 200)));
    let reading = Event::SteeringDelivered { turn_id: turn(), steers: vec![Seq::new(11)] };
    event(&mut view, 12, 300, reading);
    let message = Event::AssistantMessageCompleted {
        turn_id: turn(),
        index: 0,
        text: "The release build passes.".to_owned(),
    };
    event(&mut view, 13, 400, message);
    shots.push(format!("[read]\n{}", screen(&mut view, &mut grid, 400)));
    insta::assert_snapshot!(shots.join("\n\n"));
}

#[test]
fn a_question_hides_the_row_and_the_cursor_goes_below_it() {
    let (mut view, mut grid) = row_view();
    type_in(&mut view, "draft");
    screen(&mut view, &mut grid, 0);
    view.show_row(false);
    let shown = screen(&mut view, &mut grid, 100);
    assert!(!shown.contains('\u{203a}'), "{shown}");
    view.show_row(true);
    let shown = screen(&mut view, &mut grid, 200);
    assert!(shown.ends_with("\u{203a} draft\u{258f}"), "{shown}");
}

#[test]
fn the_view_follows_a_prompt_that_it_queued_after_the_turn() {
    let (mut view, mut grid) = row_view();
    view.queued_prompt(turn_2(), "then update the docs".to_owned(), false);
    event(
        &mut view,
        11,
        0,
        Event::TurnStarted {
            turn_id: turn(),
            cwd: "/home/user/project".into(),
            scope: Scope::Machine,
            settings: None,
            unread_attachments: Vec::new(),
        },
    );
    let done = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    let envelope =
        EventEnvelope { seq: Seq::new(12), conversation_id: None, at: at(2000), event: done };
    let step = view.envelope(&envelope, SIZE, true);
    assert_eq!(step.end, None, "the command goes on");
    assert_eq!(view.turn(), turn_2());
    assert!(view.is_queued());
    let waiting = screen(&mut view, &mut grid, 2000);
    event(
        &mut view,
        13,
        2100,
        Event::TurnStarted {
            turn_id: turn_2(),
            cwd: "/home/user/project".into(),
            scope: Scope::Machine,
            settings: None,
            unread_attachments: Vec::new(),
        },
    );
    let running = screen(&mut view, &mut grid, 2100);
    let ended = Event::TurnCompleted {
        turn_id: turn_2(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    let envelope =
        EventEnvelope { seq: Seq::new(14), conversation_id: None, at: at(3000), event: ended };
    let step = view.envelope(&envelope, SIZE, true);
    assert_eq!(step.end, Some(TurnEnd::Completed));
    let last = screen(&mut view, &mut grid, 3000);
    insta::assert_snapshot!(format!(
        "[waiting]\n{waiting}\n\n[running]\n{running}\n\n[end]\n{last}"
    ));
}

#[test]
fn the_note_of_a_resend_comes_after_the_call_that_esc_stopped() {
    let (mut view, mut grid) = row_view();
    let started = Event::TurnStarted {
        turn_id: turn(),
        cwd: "/home/user/project".into(),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    };
    event(&mut view, 10, 0, started);
    view.steered(Seq::new(11), "look at the logs first".to_owned());
    let running = Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(),
        tool: "shell".to_owned(),
        input: serde_json::json!({ "command": "sleep 60" }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    event(&mut view, 12, 100, running);
    screen(&mut view, &mut grid, 100);
    // Esc: the result comes back while the call still runs.
    let result = TurnInterruptResult {
        turn_id: turn(),
        seq: Seq::new(13),
        resent: Some(ResentSteers {
            turn_id: turn_2(),
            seq: Seq::new(14),
            steers: vec![Seq::new(11)],
        }),
        withdrawn: Vec::new(),
        withdrawn_steers: Vec::new(),
    };
    view.interrupt_result(&result, SIZE);
    let waiting = screen(&mut view, &mut grid, 200);
    assert!(!waiting.contains(RESENT), "the stopped call comes first: {waiting}");
    let stopped = Event::ToolCallCompleted {
        turn_id: turn(),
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
    };
    event(&mut view, 15, 300, stopped);
    let envelope = EventEnvelope {
        seq: Seq::new(16),
        conversation_id: None,
        at: at(400),
        event: Event::TurnInterrupted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
    };
    let step = view.envelope(&envelope, SIZE, true);
    assert_eq!(step.end, None, "the steer runs next as a prompt");
    assert_eq!(view.turn(), turn_2());
    let shown = screen(&mut view, &mut grid, 400);
    let call_at = shown.find("$ sleep 60").expect(&shown);
    let end_at = shown.find("\u{25a0} interrupted").expect(&shown);
    let note_at = shown.find(RESENT).expect(&shown);
    assert!(call_at < end_at && end_at < note_at, "{shown}");
    assert_eq!(shown.matches(RESENT).count(), 1, "{shown}");
}

#[test]
fn the_note_of_a_resend_comes_at_once_when_the_turn_already_ended() {
    let (mut view, mut grid) = row_view();
    let started = Event::TurnStarted {
        turn_id: turn(),
        cwd: "/home/user/project".into(),
        scope: Scope::Machine,
        settings: None,
        unread_attachments: Vec::new(),
    };
    event(&mut view, 10, 0, started);
    view.steered(Seq::new(11), "look at the logs first".to_owned());
    let resent = Event::PromptQueued {
        turn_id: turn_2(),
        command_id: "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap(),
        text: "look at the logs first".to_owned(),
        origin: efr_protocol::Origin::Shell,
        context: None,
        settings: efr_protocol::TurnSettings::default(),
        steers: vec![Seq::new(11)],
        attachments: Vec::new(),
    };
    event(&mut view, 13, 0, resent);
    event(
        &mut view,
        14,
        100,
        Event::TurnInterrupted {
            turn_id: turn(),
            usage: None,
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
    );
    assert_eq!(view.turn(), turn_2());
    let result = TurnInterruptResult {
        turn_id: turn(),
        seq: Seq::new(12),
        resent: Some(ResentSteers {
            turn_id: turn_2(),
            seq: Seq::new(13),
            steers: vec![Seq::new(11)],
        }),
        withdrawn: Vec::new(),
        withdrawn_steers: Vec::new(),
    };
    view.interrupt_result(&result, SIZE);
    let shown = screen(&mut view, &mut grid, 200);
    let end_at = shown.find("\u{25a0} interrupted").expect(&shown);
    let note_at = shown.find(RESENT).expect(&shown);
    assert!(end_at < note_at, "{shown}");
}

#[test]
fn esc_puts_the_prompts_it_took_back_into_the_row_after_the_draft() {
    let (mut view, mut grid) = row_view();
    view.queued_prompt(turn_2(), "then update the docs".to_owned(), false);
    type_in(&mut view, "draft");
    let result = TurnInterruptResult {
        turn_id: turn(),
        seq: Seq::new(12),
        resent: None,
        withdrawn: vec![efr_protocol::WithdrawnPrompt {
            turn_id: turn_2(),
            seq: Seq::new(13),
            text: "then update the docs".to_owned(),
        }],
        withdrawn_steers: Vec::new(),
    };
    view.interrupt_result(&result, SIZE);
    assert_eq!(view.row_text(), "draft\nthen update the docs");
    assert_eq!(view.queued_turns(), []);
    let shown = screen(&mut view, &mut grid, 0);
    assert!(!shown.contains('\u{21b3}'), "nothing waits now: {shown}");
}

/// The start of the test's shell call, which runs `command`.
fn shell_started(command: &str, background: bool) -> Event {
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(),
        tool: "shell".to_owned(),
        input: serde_json::json!({ "command": command, "background": background }),
        manual_input: false,
        launch: None,
        freeform: false,
    }
}

#[test]
fn the_row_names_ctrl_b_after_a_shell_call_ran_two_seconds_and_only_while_empty() {
    let (mut view, mut grid) = row_view();
    event(&mut view, 11, 0, shell_started("cargo build --release", false));
    // The call's time counts from the first frame that shows it.
    let early = screen(&mut view, &mut grid, 100);
    assert!(!early.contains("ctrl+b"), "no flash for a short call: {early}");
    let late = screen(&mut view, &mut grid, 2_100);
    // NOTE: the row of 50 columns has no room for Enter, Tab and Esc (r016 D43).
    assert!(late.contains("\u{258f}  ctrl+b background \u{b7} ctrl+o all"), "{late}");
    // With text in the row the hint goes, but the key still moves the call.
    type_in(&mut view, "x");
    let typed = screen(&mut view, &mut grid, 2_200);
    assert!(!typed.contains("ctrl+b"), "{typed}");
    assert_eq!(view.background_call(), Some(call()));

    // A call that starts a job never names the key.
    let (mut view, mut grid) = row_view();
    event(&mut view, 11, 0, shell_started("npm run dev", true));
    screen(&mut view, &mut grid, 100);
    let late = screen(&mut view, &mut grid, 5_000);
    assert!(!late.contains("ctrl+b"), "{late}");
}
