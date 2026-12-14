//! The refusal rows of efr's own rules in the Lanes build (r017 slice 2): a line of
//! several commands outside the sandbox (LN7-Calls 3, D5 and D38) and a refused delete
//! (LN8-Refusals 1 and 2, D23), cell by cell at 100, 60 and 40 columns and without
//! colour.

use efr_render::Glyphs;
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows, assert_text, soft_wrap};

use super::{bare, row_of, screen};
use crate::testing::design_options;

/// LN7-Calls 3 (frames 13, 14, 15, with G1): the refusal of a line of several commands
/// is one row. At 100 columns it keeps the first part of its reason and the label gives
/// the room; at 60 the reason leaves the label under 16 columns, so the short words
/// `one command only` take its place.
#[test]
fn a_one_command_refusal_takes_its_short_words_when_its_reason_does_not_fit() {
    let start = "! enable rex";
    for number in [13, 14, 15] {
        let frame = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (frame.depth, frame.cols);
        let rows = screen(turns::rex_one_command(), design_options(depth, cols), cols);
        let real = format!("{}\n", rows[row_of(&rows, start)]);
        let at = frame.row(start).unwrap();
        assert_rows(&frame, at..=at, &real, depth);
    }
}

/// LN8-Refusals 3 A (frames 24 to 29, D27 of r017 slice 2): the row of the call that an
/// interrupt stopped stays, marked `■ … interrupted`, with its time and what it deleted
/// from the end of the turn; the changes row and the end row follow. At 60 columns the
/// time goes first, then the command is cut in its middle. Cell by cell from the first
/// call to the end row; frame 29 by its text, because the board draws it without colour
/// in a truecolor frame.
#[test]
fn an_interrupted_call_keeps_its_row_with_what_it_changed() {
    for number in 24..=29 {
        let frame = Frame::load("LN8-Refusals", number).unwrap();
        let (depth, cols) = (frame.depth, frame.cols);
        let ascii = frame.caption.as_deref().is_some_and(|caption| caption.contains("ASCII"));
        let mut options = design_options(depth, cols);
        if ascii {
            options = options.with_glyphs(&Glyphs::ASCII);
        }
        let rows = screen(turns::stopped_clean(), options, cols);
        let (first, end) = if ascii {
            ("+ $ du", "# interrupted")
        } else {
            ("\u{2713} $ du", "\u{25a0} interrupted")
        };
        let (from, to) = (row_of(&rows, first), row_of(&rows, end));
        let real: String = rows[from..=to].iter().map(|row| format!("{row}\n")).collect();
        let range = frame.row(first).unwrap()..=frame.row(end).unwrap();
        if number == 29 {
            assert_text(&frame, range, &soft_wrap(&real, cols));
        } else {
            assert_rows(&frame, range, &soft_wrap(&real, cols), depth);
        }
    }
}

/// Each frame of `turns::REFUSED_DELETE_FRAMES` with the index of its first row.
fn delete_frames() -> impl Iterator<Item = (u32, usize)> {
    let frames = turns::REFUSED_DELETE_FRAMES.into_iter();
    frames.flat_map(|(numbers, first)| numbers.iter().map(move |&number| (number, first)))
}

/// LN8-Refusals 1 A and 2 (D23 of r017 slice 2), cell by cell: the row of a refused
/// delete cuts its command in its middle first, then drops the parenthesis, then keeps
/// only the program or `$ …`, and says `if empty` last. A call with a purpose shows the
/// same row, because the words name parts of its command.
#[test]
fn a_refused_delete_cuts_its_command_first() {
    for ((number, first), script) in delete_frames().flat_map(|frame| {
        [(frame, turns::refused_deletes()), (frame, turns::refused_deletes_with_purpose())]
    }) {
        let frame = Frame::load("LN8-Refusals", number).unwrap();
        let (depth, cols) = (frame.depth, frame.cols);
        let rows = screen(script, design_options(depth, cols), cols);
        let refused: Vec<String> = rows
            .iter()
            .filter(|row| bare(row).trim_start().starts_with("! "))
            .map(|row| format!("{row}\n"))
            .collect();
        let drawn = frame.rows.iter().filter(|row| row.text.trim_start().starts_with("! ")).count();
        let real = refused[first..first + drawn].concat();
        let at = frame.row("! ").unwrap();
        assert_rows(&frame, at..at + drawn, &real, depth);
    }
}

/// LN8-Refusals 1 B (frames 12 to 15): the refused delete in its turn, from the first
/// call to the done row, cell by cell.
#[test]
fn a_refused_delete_in_its_turn_is_its_frames() {
    for number in [12, 13, 14, 15] {
        let frame = Frame::load("LN8-Refusals", number).unwrap();
        let (depth, cols) = (frame.depth, frame.cols);
        let rows = screen(turns::rebuild(), design_options(depth, cols), cols);
        // NOTE: without colour efr keeps the backticks of `$BUILD` in the answer, and the
        // board draws none: there the answer compares only in truecolor.
        let parts: &[(&str, &str)] = if depth == Depth::NoColor {
            &[("\u{2713} $ cat Makefile", "\u{2713} $ make"), ("\u{2713} done", "\u{2713} done")]
        } else {
            &[("\u{2713} $ cat Makefile", "\u{2713} done")]
        };
        for &(start, end) in parts {
            let (from, to) = (row_of(&rows, start), row_of(&rows, end));
            let real: String = rows[from..=to].iter().map(|row| format!("{row}\n")).collect();
            let range = frame.row(start).unwrap()..=frame.row(end).unwrap();
            assert_rows(&frame, range, &soft_wrap(&real, cols), depth);
        }
    }
}
