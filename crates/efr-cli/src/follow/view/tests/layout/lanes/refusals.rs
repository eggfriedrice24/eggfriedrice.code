//! The refusal rows of efr's own rules in the Lanes build (r017 slice 2): a line of
//! several commands outside the sandbox (LN7-Calls 3, D5 and D38), cell by cell at 100
//! and 60 columns and without colour.

use efr_test_support::design::turns;
use efr_test_support::design::{Frame, assert_rows};

use super::{row_of, screen};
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
