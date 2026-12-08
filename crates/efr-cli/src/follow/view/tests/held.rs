//! A text of the model that waits for its form (T8 of r016, `format::fold::Talk`) on a
//! simulated screen: past its room it is an answer and the call after it adds no note;
//! at its room it stays held and becomes a note; a screen that gets fewer rows makes
//! it an answer; an interrupt and every way out of the follow write it as an answer;
//! the note form shows from the first draft of the input of a work tool, and the
//! scrollback gets nothing before the call starts.

use efr_protocol::{DraftPart, Event, Origin};
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::super::{Look, TurnView};
use super::{at, completed, draft, sent, tool_started, turn_started};
use crate::terminal::Size;
use crate::testing::{Grid, turn};

/// No motion and no progress bar, so the screen is the same at every frame.
const LOOK: Look =
    Look { motion: false, summary: false, progress: false, bell: false, full: false };

/// 20 rows: the room of a held text is 6 rows, a third of the screen.
const SIZE: Size = Size { cols: 40, rows: 20 };

/// A started view of a turn on a screen of 40 columns, and the screen it draws on.
fn view() -> (TurnView, Grid) {
    let options = RenderOptions::new(40).with_colour(ColourMode::Ansi16);
    let mut view = TurnView::new(turn(), options).with_look(LOOK);
    view.start();
    view.envelope(&sent(11, 0, turn_started()), SIZE, false);
    (view, Grid::new(40))
}

/// Gives `event` to the view on a screen of `size` and gives the screen after the frame.
fn shown(view: &mut TurnView, grid: &mut Grid, event: &Event, size: Size) -> Vec<String> {
    grid.write(&view.event(event, size, false).out);
    grid.write(&view.frame(size, at(0)));
    grid.lines()
}

/// The rows of `lines` that are not blank.
fn texts(lines: &[String]) -> Vec<&str> {
    lines.iter().map(String::as_str).filter(|line| !line.trim().is_empty()).collect()
}

/// Seven rows, past the room of 6.
const PAST: &str = "one\n\ntwo\n\nthree\n\nfour";

/// Six rows, the room exactly.
const AT_ROOM: &str = "- one\n- two\n- three\n- four\n- five\n- six";

#[test]
fn a_text_past_its_room_is_an_answer_and_the_call_after_it_adds_no_note() {
    let (mut view, mut grid) = view();
    let lines = shown(&mut view, &mut grid, &completed(0, PAST), SIZE);
    assert_eq!(texts(&lines)[0], "\u{25cf} one", "{lines:#?}");
    let lines = shown(&mut view, &mut grid, &tool_started("df -h"), SIZE);
    assert_eq!(texts(&lines), ["\u{25cf} one", "two", "three", "four", "  \u{2022} $ df -h"]);
}

#[test]
fn a_text_at_its_room_stays_held_and_becomes_a_note() {
    let (mut view, mut grid) = view();
    let lines = shown(&mut view, &mut grid, &completed(0, AT_ROOM), SIZE);
    // Held: the live zone shows it with the mark.
    assert_eq!(texts(&lines)[0], "\u{25cf} - one", "{lines:#?}");
    let lines = shown(&mut view, &mut grid, &tool_started("df -h"), SIZE);
    assert_eq!(texts(&lines)[..2], ["  one two three four five six", "  \u{2022} $ df -h"]);
    assert!(!lines.iter().any(|line| line.contains('\u{25cf}')), "{lines:#?}");
}

#[test]
fn a_screen_with_fewer_rows_makes_a_held_text_an_answer() {
    let (mut view, mut grid) = view();
    let text = "one\n\ntwo\n\nthree";
    shown(&mut view, &mut grid, &completed(0, text), SIZE);
    // 12 rows give a room of 4, and the text has 5.
    let small = Size { cols: 40, rows: 12 };
    grid.write(&view.frame(small, at(0)));
    let lines = shown(&mut view, &mut grid, &tool_started("df -h"), small);
    assert_eq!(texts(&lines)[..4], ["\u{25cf} one", "two", "three", "  \u{2022} $ df -h"]);
}

#[test]
fn an_interrupt_makes_a_held_text_an_answer() {
    let (mut view, mut grid) = view();
    shown(&mut view, &mut grid, &completed(0, "Let me check"), SIZE);
    let interrupt = Event::TurnInterruptRequested { turn_id: turn(), origin: Origin::Shell };
    let lines = shown(&mut view, &mut grid, &interrupt, SIZE);
    assert_eq!(texts(&lines)[0], "\u{25cf} Let me check", "{lines:#?}");
    let lines = shown(&mut view, &mut grid, &tool_started("df -h"), SIZE);
    assert!(!lines.iter().any(|line| line == "  Let me check"), "{lines:#?}");
}

/// A detach, a lost connection and a Ctrl+C all end the follow with `close`.
#[test]
fn every_way_out_of_the_follow_writes_a_held_text_as_an_answer() {
    let (mut view, mut grid) = view();
    shown(&mut view, &mut grid, &completed(0, "Let me check"), SIZE);
    grid.write(&view.close().out);
    grid.write(&view.frame(SIZE, at(0)));
    assert_eq!(texts(&grid.lines()), ["\u{25cf} Let me check"]);
}

#[test]
fn the_note_form_shows_from_the_first_input_draft_and_the_scrollback_waits_for_the_call() {
    let (mut view, mut grid) = view();
    shown(&mut view, &mut grid, &completed(0, "Let me check"), SIZE);
    let part = DraftPart::ToolInput { call: 0, tool: "shell".to_owned(), bytes: 10, tail: None };
    grid.write(&view.draft(&draft(12, part), SIZE).out);
    grid.write(&view.frame(SIZE, at(0)));
    assert_eq!(texts(&grid.lines())[0], "  Let me check", "{:#?}", grid.lines());
    // The turn ends with no call: the live zone held the note form only, and the text
    // is an answer.
    let end = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    let lines = shown(&mut view, &mut grid, &end, SIZE);
    assert_eq!(texts(&lines)[0], "\u{25cf} Let me check", "{lines:#?}");
    assert!(!lines.iter().any(|line| line.trim() == "Let me check"), "{lines:#?}");
}
