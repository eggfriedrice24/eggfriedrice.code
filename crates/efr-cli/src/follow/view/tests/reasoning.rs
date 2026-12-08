//! The reasoning of the model on a simulated screen (T9 of r016): the thought row at
//! column 2 above the status row while the model thinks, with the title in bold or the
//! newest words in italic, the mark alone in the first second, nothing in the
//! scrollback when the phase ends, a narrow screen, `NO_COLOR` and a pipe.

use efr_protocol::{DraftPart, Event};
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::super::{Look, TurnView};
use super::{at, completed, draft, sent, turn_completed, turn_started};
use crate::terminal::Size;
use crate::testing::{Grid, readable, turn};

/// No motion and no progress bar, so the screen is the same at every frame.
const LOOK: Look =
    Look { motion: false, summary: false, progress: false, bell: false, full: false };

/// A started view on a screen `cols` wide, with `colour`, and the screen it draws on.
fn view_of(cols: u16, colour: ColourMode) -> (TurnView, Grid, Size) {
    let options = RenderOptions::new(cols).with_colour(colour);
    let mut view = TurnView::new(turn(), options).with_look(LOOK);
    view.start();
    view.envelope(&sent(11, 0, turn_started()), Size { cols, rows: 20 }, false);
    (view, Grid::new(cols), Size { cols, rows: 20 })
}

/// The reasoning `delta` at byte `offset` of the turn's reasoning, under `title`.
fn reasoning(offset: usize, delta: &str, title: Option<&str>) -> DraftPart {
    DraftPart::Reasoning {
        offset: offset as u64,
        delta: delta.to_owned(),
        title: title.map(str::to_owned),
    }
}

fn text(index: u32, delta: &str) -> DraftPart {
    DraftPart::Text { index, offset: 0, delta: delta.to_owned() }
}

/// What the screen shows under the blank row under the prompt line after the frame at
/// `millis`, and what that frame wrote.
fn frame(view: &mut TurnView, grid: &mut Grid, size: Size, millis: i64) -> (Vec<String>, String) {
    let written = view.frame(size, at(millis));
    grid.write(&written);
    (super::under_the_prompt(grid.lines()), written)
}

/// Feeds `parts` as drafts made after event 11, one frame after each, `step` ms apart
/// from `from` on.
fn think(
    view: &mut TurnView,
    grid: &mut Grid,
    size: Size,
    parts: &[DraftPart],
    from: i64,
    step: i64,
) -> Vec<String> {
    let mut lines = Vec::new();
    for (n, part) in parts.iter().enumerate() {
        view.draft(&draft(11, part.clone()), size);
        lines = frame(view, grid, size, from + step * n as i64).0;
    }
    lines
}

/// True when a row of `lines` holds the mark of a thought.
fn thought_shows(lines: &[String]) -> bool {
    lines.iter().any(|line| line.contains('\u{25b8}'))
}

#[test]
fn a_titled_reasoning_shows_its_title_above_the_status_row_and_leaves_nothing() {
    let (mut view, mut grid, size) = view_of(60, ColourMode::Ansi16);
    let title = "**Planning the answer**\n\n";
    let parts = [
        reasoning(0, title, Some("Planning the answer")),
        reasoning(title.len(), "The user asks", Some("Planning the answer")),
        reasoning(title.len() + 13, " about the log size", Some("Planning the answer")),
    ];
    let lines = think(&mut view, &mut grid, size, &parts, 100, 1_000);
    // The title stands on its own row, and the status row holds no words of it.
    assert_eq!(lines, ["  \u{25b8} Planning the answer", "  \u{2022} thinking   2s"]);
    // A draft that repeats text that the view holds adds only the rest.
    let repeated =
        reasoning(title.len() + 13, " about the log size, in GiB", Some("Planning the answer"));
    view.draft(&draft(11, repeated), size);
    let (lines, written) = frame(&mut view, &mut grid, size, 3_100);
    assert_eq!(lines, ["  \u{25b8} Planning the answer", "  \u{2022} thinking   3s"]);
    assert!(
        written.contains("\x1b[33m\u{25b8}\x1b[0m \x1b[1mPlanning the answer\x1b[0m\n"),
        "{}",
        readable(&written)
    );
    // The text ends the phase: the row goes, and nothing of it is written.
    view.draft(&draft(11, text(0, "It takes 3.1 GiB.\n\n")), size);
    let (lines, _) = frame(&mut view, &mut grid, size, 3_200);
    assert_eq!(lines, ["\u{25cf} It takes 3.1 GiB.", "", "  \u{2022} writing   3s"]);
}

#[test]
fn a_reasoning_without_a_title_shows_its_newest_words_in_italic_after_a_second() {
    // The summary of a short phase comes in one piece just before the tool call or the
    // text that follows it. Its words would show for a moment and go: the mark stands
    // alone in the first second.
    let (mut view, mut grid, size) = view_of(60, ColourMode::Ansi16);
    view.draft(&draft(11, reasoning(0, "I check the client file first.", None)), size);
    for millis in [100, 400, 900] {
        let (lines, _) = frame(&mut view, &mut grid, size, millis);
        assert_eq!(lines, ["  \u{25b8}", "  \u{2022} thinking"], "at {millis} ms");
    }
    let (lines, written) = frame(&mut view, &mut grid, size, 1_200);
    assert_eq!(lines, ["  \u{25b8} I check the client file first.", "  \u{2022} thinking   1s"]);
    assert!(
        written.contains("\x1b[3mI check the client file first.\x1b[0m"),
        "{}",
        readable(&written)
    );
    view.draft(&draft(11, text(0, "Done.\n\n")), size);
    let (lines, _) = frame(&mut view, &mut grid, size, 1_300);
    assert_eq!(lines, ["\u{25cf} Done.", "", "  \u{2022} writing   1s"]);
}

/// The words of the thought row `line`: its end, after the mark.
fn words_of(line: &str) -> &str {
    line.trim_start().strip_prefix("\u{25b8} ").unwrap_or_default()
}

#[test]
fn the_newest_words_are_whole_words_and_their_start_moves_in_steps() {
    let (mut view, mut grid, size) = view_of(100, ColourMode::Ansi16);
    let words: Vec<String> = (0..40).map(|n| format!("word{n:02}")).collect();
    let mut sent = 0;
    let mut starts = Vec::new();
    for (n, word) in words.iter().enumerate() {
        let delta = if n == 0 { word.clone() } else { format!(" {word}") };
        view.draft(&draft(11, reasoning(sent, &delta, None)), size);
        sent += delta.len();
        let (lines, _) = frame(&mut view, &mut grid, size, 100 + 100 * n as i64);
        if n < 10 {
            continue;
        }
        assert_eq!(lines.len(), 2, "{lines:?}");
        let shown = words_of(&lines[0]);
        // At most 50 columns of whole words, and the newest word is the last one.
        assert!(shown.chars().count() <= 50, "{shown}");
        assert!(shown.ends_with(word.as_str()), "{shown}");
        let rest = shown.strip_prefix("\u{2026} ").unwrap_or_else(|| panic!("{shown}"));
        starts.push(rest[..6].to_owned());
    }
    // The start stands for some words and then jumps on by 4 words. It never moves
    // with each word.
    starts.dedup();
    let steps: Vec<String> = (1..10).map(|n| format!("word{:02}", n * 4)).collect();
    assert_eq!(starts, steps);
}

#[test]
fn a_wide_screen_keeps_the_words_to_50_columns() {
    let (mut view, mut grid, size) = view_of(232, ColourMode::Ansi16);
    let long: String = (0..80).map(|n| format!("word{n:02} ")).collect();
    view.draft(&draft(11, reasoning(0, long.trim_end(), None)), size);
    frame(&mut view, &mut grid, size, 100);
    let (lines, _) = frame(&mut view, &mut grid, size, 1_200);
    assert_eq!(lines.len(), 2, "{lines:?}");
    let shown = words_of(&lines[0]);
    assert!(shown.chars().count() <= 50, "{shown}");
    assert!(shown.starts_with("\u{2026} word"), "{shown}");
    assert!(shown.ends_with("word79"), "{shown}");
}

#[test]
fn a_narrow_screen_cuts_the_thought_row_and_the_status_row_to_one_row_each() {
    let (mut view, mut grid, size) = view_of(24, ColourMode::Ansi16);
    let parts = [
        reasoning(0, "**Planning the long answer**\n\n", Some("Planning the long answer")),
        reasoning(30, "one two three four five six seven", Some("Planning the long answer")),
    ];
    let lines = think(&mut view, &mut grid, size, &parts, 100, 2_900);
    // NOTE: the rows stand in the lane, so they have 2 columns less.
    assert_eq!(lines, ["  \u{25b8} Planning the long a\u{2026}", "  \u{2022} thinking   2s"]);
    for line in &lines {
        assert!(line.chars().count() <= 24, "{line}");
    }
}

#[test]
fn no_color_keeps_the_bold_and_the_italic() {
    let (mut view, mut grid, size) = view_of(60, ColourMode::None);
    let parts = [reasoning(0, "**Planning**\n\nThe user asks", Some("Planning"))];
    think(&mut view, &mut grid, size, &parts, 100, 0);
    let (lines, written) = frame(&mut view, &mut grid, size, 2_550);
    assert_eq!(lines[0], "  \u{25b8} Planning");
    assert!(written.contains("\x1b[1mPlanning\x1b[0m"), "{}", readable(&written));
    // Without a title, the newest words are in italic.
    let (mut view, mut grid, size) = view_of(60, ColourMode::None);
    think(&mut view, &mut grid, size, &[reasoning(0, "The user asks more", None)], 100, 0);
    let (lines, written) = frame(&mut view, &mut grid, size, 2_550);
    assert_eq!(lines[0], "  \u{25b8} The user asks more");
    assert!(written.contains("\x1b[3mThe user asks more\x1b[0m"), "{}", readable(&written));
}

#[test]
fn a_pipe_shows_nothing_of_the_reasoning() {
    let mut view = TurnView::new(turn(), RenderOptions::new(60).with_terminal(false));
    let size = Size { cols: 60, rows: 20 };
    view.envelope(&sent(11, 0, turn_started()), size, false);
    let step = view.draft(&draft(11, reasoning(0, "**Planning**\n\nThe user asks", None)), size);
    assert_eq!(step.out, "");
    assert_eq!(step.err, "");
    assert_eq!(view.frame(size, at(3_000)), "");
    let step = view.envelope(&sent(12, 3_000, completed(0, "Done.")), size, false);
    assert_eq!(step.out, "Done.\n");
    assert_eq!(step.err, "");
}

#[test]
fn the_end_of_the_turn_leaves_nothing_of_a_long_phase() {
    let options = RenderOptions::new(60).with_colour(ColourMode::Ansi16);
    let mut view = TurnView::new(turn(), options).with_look(Look { summary: true, ..LOOK });
    view.start();
    let size = Size { cols: 60, rows: 20 };
    view.envelope(&sent(11, 0, turn_started()), size, false);
    let mut grid = Grid::new(60);
    let parts = [reasoning(0, "**Plan it**\n\nFirst the tests", Some("Plan it"))];
    let lines = think(&mut view, &mut grid, size, &parts, 100, 0);
    assert!(thought_shows(&lines), "{lines:?}");
    frame(&mut view, &mut grid, size, 12_600);
    let step = view.envelope(&sent(12, 13_500, turn_completed()), size, false);
    grid.write(&step.out);
    grid.write(&step.err);
    let (lines, _) = frame(&mut view, &mut grid, size, 13_500);
    assert!(!thought_shows(&lines), "{lines:?}");
    // A call after a phase leaves nothing of the phase either.
    let (mut view, mut grid, size) = view_of(60, ColourMode::Ansi16);
    think(&mut view, &mut grid, size, &parts, 100, 0);
    let started = Event::ToolCallStarted {
        turn_id: turn(),
        call_id: crate::testing::call(),
        tool: "shell".to_owned(),
        input: serde_json::json!({ "command": "ls" }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    grid.write(&view.envelope(&sent(12, 5_000, started), size, false).out);
    let (lines, _) = frame(&mut view, &mut grid, size, 5_000);
    assert!(!thought_shows(&lines), "{lines:?}");
}
