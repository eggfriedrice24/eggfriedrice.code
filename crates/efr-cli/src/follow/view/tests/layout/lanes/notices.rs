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

/// The rows of `script` on a screen of 100 columns without colour, from the row of the
/// call on, each without its spaces at the end.
fn plain_rows(script: Vec<(i64, efr_protocol::Event)>) -> Vec<String> {
    let options = design_options(efr_test_support::design::Depth::NoColor, 100);
    let rows = screen(script, options, 100);
    let at = row_of(&rows, "\u{2713} $ sleep 4");
    rows[at..].iter().map(|row| super::bare(row).trim_end().to_owned()).collect()
}

/// The row of the end of job j1 in `rows` and the rows around it.
fn around_job(rows: &[String]) -> [&str; 5] {
    let job = row_of(rows, "\u{2713} job j1");
    [&rows[job - 2], &rows[job - 1], &rows[job], &rows[job + 1], &rows[job + 2]].map(String::as_str)
}

/// M3 of the real run of slice 1 (the b1 turn): the row of a job stands before or
/// after an answer, never inside it, with one blank row between. A job that ends before
/// any text of the answer stands before it, right under the rows of the call; one that
/// ends while the answer shows, held or streaming, stands after it.
#[test]
fn a_job_row_stands_before_or_after_an_answer_never_inside_it() {
    let job = "  \u{2713} job j1 ended after 4s";
    let answer = format!("\u{25cf} {}", turns::BACKGROUND_ANSWER);
    let rows = plain_rows(turns::background_job(turns::BACKGROUND_ANSWER, 0));
    let started = "    job j1 started \u{b7} output $SCRATCH/jobs/j1.out \u{b7} ends in 60 min";
    let call = "  \u{2713} $ sleep 4; echo done > job.txt  2.1s  (background)";
    assert_eq!(around_job(&rows), [call, started, job, "", &answer], "{rows:#?}");

    let rows = plain_rows(turns::background_job(turns::BACKGROUND_ANSWER, 11));
    assert_eq!(around_job(&rows), [&answer, "", job, "", "  \u{2713} done  7s \u{b7} ctx 5%"]);

    // NOTE: an answer taller than the room of a held text streams as it comes.
    let long: String = (1..=14).map(|n| format!("Line {n} of the answer.\n\n")).collect();
    let rows = plain_rows(turns::background_job(long.trim_end(), long.len() / 2));
    let [last, blank, row, ..] = around_job(&rows);
    assert_eq!([last, blank, row], ["Line 14 of the answer.", "", job], "{rows:#?}");
}
