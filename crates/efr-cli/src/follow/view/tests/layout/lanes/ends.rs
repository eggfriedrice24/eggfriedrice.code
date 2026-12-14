//! The end rows of a turn whose files another program also changed (LN8-Ends, B; plan
//! r017 slice 2, R2): the changes row, then the muted `--force` row, at 100 and 60
//! columns, in truecolor and in `NO_COLOR`, cell by cell from the first row of a call
//! to the done row. Also the end rows of LN7-Ends: the refs row, the changes row of a
//! turn that wrote to scratch, and the row of another program.

use efr_protocol::Event;
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows, soft_wrap};

use super::{row_of, screen};
use crate::testing::design_options;

/// Checks the rows of `script` from its first call to its done row against frame
/// `number` of LN8-Ends, at the width and in the depth of the frame.
fn assert_ends(script: fn() -> Vec<(i64, Event)>, number: u32) {
    let frame = Frame::load("LN8-Ends", number).unwrap();
    let (depth, cols) = (frame.depth, frame.cols);
    let rows = screen(script(), design_options(depth, cols), cols);
    // The rows from the row that starts with `first` up to the row before the one that
    // starts with `end`, in the frame and on the screen, where the terminal wraps a long
    // answer.
    let check = |first: &str, end: &str| {
        let (from, to) = (frame.row(first).unwrap(), frame.row(end).unwrap());
        let real: String = rows[row_of(&rows, first)..row_of(&rows, end)]
            .iter()
            .map(|row| format!("{row}\n"))
            .collect();
        assert_rows(&frame, from..to, &soft_wrap(&real, cols), depth);
    };
    let (first, answer, done) = ("\u{2713} edit", "\u{25cf}", "\u{2713} done");
    if depth == Depth::NoColor {
        // NOTE: the `NO_COLOR` frames draw the inline code of the answer without its
        // backticks, but without colour efr-render keeps them (its README, "Markdown").
        // The answer is no row of the end, so this check leaves it out.
        check(first, answer);
        let changed = frame.rows.iter().position(|row| row.text.contains(" changed  +"));
        check(frame.rows[changed.unwrap()].text.trim(), done);
    } else {
        check(first, done);
    }
    let at = frame.row(done).unwrap();
    assert_rows(&frame, at..=at, &format!("{}\n", rows[row_of(&rows, done)]), depth);
}

/// LN8-Ends 1 B (frames 2, 3, 5, 6): the one file of the turn needs `--force`, so the
/// changes row has no hint, and the muted row says so; at 60 without `reverts it`.
#[test]
fn a_turn_whose_only_file_needs_force_says_so_below_its_changes_row() {
    for number in [2, 3, 5, 6] {
        assert_ends(turns::ends_forced, number);
    }
}

/// LN8-Ends 2 B (frames 9, 10, 12, 13): 1 of 3 files needs `--force`, so the changes
/// row says `efr undo reverts 2` with no shell call, and the muted row names the file;
/// at 60 the changes row keeps its first name, `main.rs (+2)`, and the muted row loses
/// the path and `reverts it`.
#[test]
fn a_turn_with_one_file_of_three_that_needs_force_counts_the_others() {
    for number in [9, 10, 12, 13] {
        assert_ends(turns::ends_some_forced, number);
    }
}

/// Checks the end rows of `script`, from its row that starts with `first` to its done
/// row, against frame `number` of LN7-Ends, cell by cell at the width and in the depth
/// of the frame: one rule of `end_rows` for the refs row, the changes row and the row
/// of another program (R1 and R3 of the slice 2 review).
fn assert_ln7_ends(script: fn() -> Vec<(i64, Event)>, number: u32, first: &str) {
    let frame = Frame::load("LN7-Ends", number).unwrap();
    let (depth, cols) = (frame.depth, frame.cols);
    let rows = screen(script(), design_options(depth, cols), cols);
    let done = "\u{2713} done";
    let (from, to) = (frame.row(first).unwrap(), frame.row(done).unwrap());
    let real: String = rows[row_of(&rows, first)..=row_of(&rows, done)]
        .iter()
        .map(|row| format!("{row}\n"))
        .collect();
    assert_rows(&frame, from..=to, &real, depth);
}

/// LN7-Ends "Refs only" (frames 2 to 5): the count in text, the refs by name and the
/// hint muted; at 60 a tag has no word `tag`.
#[test]
fn the_end_of_a_turn_that_only_moved_refs_is_the_one_of_the_board() {
    for number in 2..=5 {
        assert_ln7_ends(turns::ends_refs, number, "2 refs moved");
    }
}

/// LN7-Ends "Scratch" A (frames 6, 7 and 10): a write to scratch adds nothing to the
/// changes row.
#[test]
fn the_end_of_a_turn_that_wrote_to_scratch_names_only_its_own_file() {
    for number in [6, 7, 10] {
        assert_ln7_ends(turns::ends_scratch, number, "1 file changed");
    }
}

/// LN7-Ends "Another program" A (frames 11 to 13): the muted row of the files of
/// another program, at 60 with no path.
#[test]
fn the_end_of_a_turn_names_the_file_of_another_program() {
    for number in 11..=13 {
        assert_ln7_ends(turns::ends_other_program, number, "1 file changed by another program");
    }
}
