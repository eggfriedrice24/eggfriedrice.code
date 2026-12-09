//! The reasoning of the model on a simulated screen: the status row says `thinking`, no
//! row shows the title or the words of the reasoning, the live zone keeps its height
//! when a phase starts and ends, nothing goes to the scrollback, and a pipe shows
//! nothing of it.

use efr_protocol::DraftPart;
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::super::{Look, TurnView};
use super::{at, completed, draft, sent, turn_started};
use crate::terminal::Size;
use crate::testing::{Grid, turn};

/// No motion and no progress bar, so the screen is the same at every frame.
const LOOK: Look =
    Look { motion: false, summary: false, progress: false, bell: false, full: false };

const SIZE: Size = Size { cols: 60, rows: 20 };

/// A started view on a screen of [`SIZE`] with colour, and the screen it draws on.
fn view() -> (TurnView, Grid) {
    let options = RenderOptions::new(SIZE.cols).with_colour(ColourMode::Ansi16);
    let mut view = TurnView::new(turn(), options).with_look(LOOK);
    view.start();
    view.envelope(&sent(11, 0, turn_started()), SIZE, false);
    (view, Grid::new(SIZE.cols))
}

/// The reasoning `delta` at byte `offset` of the turn's reasoning, under `title`.
fn reasoning(offset: usize, delta: &str, title: Option<&str>) -> DraftPart {
    DraftPart::Reasoning {
        offset: offset as u64,
        delta: delta.to_owned(),
        title: title.map(str::to_owned),
    }
}

/// Takes `part` as a draft made after event 11, then draws the frame at `millis`: what
/// the screen shows under the blank row under the prompt line, and what the frame wrote.
fn after(
    view: &mut TurnView,
    grid: &mut Grid,
    part: DraftPart,
    millis: i64,
) -> (Vec<String>, String) {
    view.draft(&draft(11, part), SIZE);
    let written = view.frame(SIZE, at(millis));
    grid.write(&written);
    (super::under_the_prompt(grid.lines()), written)
}

#[test]
fn a_reasoning_shows_only_the_status_row_and_leaves_nothing() {
    let (mut view, mut grid) = view();
    let title = "**Planning the answer**\n\n";
    let parts = [
        reasoning(0, title, Some("Planning the answer")),
        reasoning(title.len(), "The user asks about the log size", Some("Planning the answer")),
        reasoning(0, "I check the client file first.", None),
    ];
    for (n, part) in parts.into_iter().enumerate() {
        let millis = 100 + 1_000 * n as i64;
        let (lines, written) = after(&mut view, &mut grid, part, millis);
        let secs = if n == 0 { String::new() } else { format!("   {n}s") };
        assert_eq!(lines, [format!("  \u{2022} thinking{secs}")], "at {millis} ms");
        for words in ["Planning", "log size", "client file"] {
            assert!(!written.contains(words), "{written:?}");
        }
    }
    // The text ends the phase: nothing of it is written.
    let text = DraftPart::Text { index: 0, offset: 0, delta: "It takes 3.1 GiB.\n\n".to_owned() };
    let (lines, _) = after(&mut view, &mut grid, text, 3_200);
    assert_eq!(lines, ["\u{25cf} It takes 3.1 GiB.", "", "  \u{2022} writing   3s"]);
}

#[test]
fn the_live_zone_keeps_its_height_when_a_thought_starts_and_ends() {
    let (mut view, mut grid) = view();
    grid.write(&view.frame(SIZE, at(0)));
    let height = |grid: &Grid| super::under_the_prompt(grid.lines()).len();
    let before = height(&grid);
    let thinking = reasoning(0, "**Reading the logs**\n\nThe log", Some("Reading the logs"));
    after(&mut view, &mut grid, thinking, 1_500);
    assert_eq!(height(&grid), before);
    let input = DraftPart::ToolInput { call: 0, tool: "shell".to_owned(), bytes: 40, tail: None };
    after(&mut view, &mut grid, input, 1_600);
    assert_eq!(height(&grid), before);
}

#[test]
fn a_pipe_shows_nothing_of_the_reasoning() {
    let mut view = TurnView::new(turn(), RenderOptions::new(60).with_terminal(false));
    view.envelope(&sent(11, 0, turn_started()), SIZE, false);
    let step = view.draft(&draft(11, reasoning(0, "**Planning**\n\nThe user asks", None)), SIZE);
    assert_eq!(step.out, "");
    assert_eq!(step.err, "");
    assert_eq!(view.frame(SIZE, at(3_000)), "");
    let step = view.envelope(&sent(12, 3_000, completed(0, "Done.")), SIZE, false);
    assert_eq!(step.out, "Done.\n");
    assert_eq!(step.err, "");
}
