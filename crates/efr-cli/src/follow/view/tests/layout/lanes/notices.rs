//! The rows of job notices in the Lanes build (r017 slice 2, D3 and D25): the notices
//! that ride in the turn of the next prompt open it as rows in the lane (LN7-Notices
//! "At the next prompt"), and the row of a job that the surface guard stopped names
//! what it found (LN8-Floor 2), cell by cell at 100 and 60 columns, without colour and
//! in ASCII.

use efr_render::{Glyphs, RenderOptions};
use efr_test_support::design::turns::{self, FloorKinds};
use efr_test_support::design::{Frame, assert_rows, soft_wrap};

use super::{row_of, screen};
use crate::testing::design_options;

/// The options of `frame`, with the ASCII glyphs of a frame that names them.
fn frame_options(frame: &Frame) -> RenderOptions {
    let options = design_options(frame.depth, frame.cols);
    if frame.caption.as_deref().is_some_and(|caption| caption.contains("ASCII")) {
        options.with_glyphs(&Glyphs::ASCII)
    } else {
        options
    }
}

/// The rows of `script` on the screen of `frame` from the row that starts with
/// `first` to the row that starts with `last`, and the range of those rows in `frame`.
fn rows_between(
    frame: &Frame,
    script: Vec<(i64, efr_protocol::Event)>,
    first: &str,
    last: &str,
) -> (String, std::ops::RangeInclusive<usize>) {
    let rows = screen(script, frame_options(frame), frame.cols);
    let (from, to) = (row_of(&rows, first), row_of(&rows, last));
    let real: String = rows[from..=to].iter().map(|row| format!("{row}\n")).collect();
    let range = frame.row(first).unwrap()..=frame.row(last).unwrap();
    (soft_wrap(&real, frame.cols), range)
}

/// LN7-Notices "At the next prompt" (frames 3 to 7): the notices of five jobs ride in
/// the turn of the prompt, each as the row of its facts. NOTE: the row of the read
/// names its file by the path that the script gives, not `$SCRATCH`, so the check ends
/// at the last job row; the parity case checks that the rows open the turn.
#[test]
fn the_notices_that_ride_in_a_turn_open_it_as_rows() {
    for number in 3..=7 {
        let frame = Frame::load("LN7-Notices", number).unwrap();
        let (first, last) = if number == 7 {
            ("+ job j3", "| job j6")
        } else {
            ("\u{2713} job j3", "\u{21b3} job j6")
        };
        let (real, range) = rows_between(&frame, turns::notices_turn(), first, last);
        assert_rows(&frame, range, &real, frame.depth);
    }
}

/// LN8-Floor 2 (frames 13 to 19): the row of the job that the surface guard stopped
/// names the new protected folder by its path, git settings as before, or both. At 60
/// columns the command goes first, then `(quarantined)`.
#[test]
fn the_row_of_a_stopped_job_names_what_the_guard_found() {
    let frames = [
        (13, FloorKinds::Git),
        (14, FloorKinds::Folder),
        (15, FloorKinds::Folder),
        (16, FloorKinds::Both),
        (17, FloorKinds::Git),
        (18, FloorKinds::Folder),
        (19, FloorKinds::Folder),
    ];
    for (number, kinds) in frames {
        let frame = Frame::load("LN8-Floor", number).unwrap();
        let first = if number == 19 { "# job j3" } else { "\u{25a0} job j3" };
        let (real, range) = rows_between(&frame, turns::floor_turn(kinds), first, first);
        assert_rows(&frame, range, &real, frame.depth);
    }
}
