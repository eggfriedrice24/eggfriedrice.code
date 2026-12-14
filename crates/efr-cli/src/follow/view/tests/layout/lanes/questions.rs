//! Questions in the Lanes build (T7 of r016): a question and its answer stay as two rows
//! at column 0, `? <question>` and `› <answer>`, between blank rows (the spec row
//! "Questions"). The model's question of the long turn by text against `long-100-note`
//! and `long-60-note`, cell by cell against LN5-Long 2 and 5 and LN5-Depths 1 and 2; the
//! approval of the push in `cautious` against `long-100-cautious` and LN5-Long 3; the
//! live card against `live-question`.

use efr_protocol::Event;
use efr_render::{ColourMode, RenderOptions};
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows};

use super::{acts, row_of, screen, text_rows};
use crate::follow::view::tests::layout::{Act, LOOK, Played, played_at};
use crate::terminal::Size;
use crate::testing::design_options;

/// The start of the `?` row of the model's question of the long turn.
const ASKED: &str = "? A steer that comes after the last call";

/// The start of the `?` row of the approval of the push.
const PUSH: &str = "? allow network (github.com) for git push";

/// The rows of a plain frame without their spaces at the end.
fn plain(name: &str) -> Vec<String> {
    let frame = Frame::plain(name).unwrap();
    frame.rows.iter().map(|row| row.text.trim_end().to_owned()).collect()
}

/// `rows` from the one that starts with `start`, as a terminal of `cols` columns shows
/// them (a long row goes on in the next one, with its paint), `count` of them, each with
/// its newline.
fn block(rows: &[String], start: &str, count: usize, cols: u16) -> String {
    let at = row_of(rows, start);
    let shown: Vec<String> =
        rows[at..].iter().flat_map(|row| painted_wrap(row, usize::from(cols))).collect();
    shown[..count].iter().map(|row| format!("{row}\n")).collect()
}

/// A painted `row` in rows of `cols` characters; a row that goes on starts with the
/// paint that was on where the row before it ended.
fn painted_wrap(row: &str, cols: usize) -> Vec<String> {
    let mut rows = vec![String::new()];
    let mut active = String::new();
    let mut width = 0;
    let mut rest = row;
    while let Some(c) = rest.chars().next() {
        if let Some(after) = rest.strip_prefix("\x1b[") {
            let end = after.find('m').map_or(after.len(), |end| end + 1);
            let sgr = &rest[..end + 2];
            if sgr == "\x1b[0m" {
                active.clear();
            } else {
                active.push_str(sgr);
            }
            rows.last_mut().unwrap().push_str(sgr);
            rest = &rest[end + 2..];
            continue;
        }
        if width == cols {
            if !active.is_empty() {
                rows.last_mut().unwrap().push_str("\x1b[0m");
            }
            rows.push(active.clone());
            width = 0;
        }
        rows.last_mut().unwrap().push(c);
        width += 1;
        rest = &rest[c.len_utf8()..];
    }
    rows
}

/// `row` as a terminal of `cols` columns shows it: in rows of `cols` characters.
fn wrapped(row: &str, cols: u16) -> Vec<String> {
    let chars: Vec<char> = row.chars().collect();
    if chars.is_empty() {
        return vec![String::new()];
    }
    chars.chunks(usize::from(cols)).map(|chunk| chunk.iter().collect()).collect()
}

/// `row` of a look of the screen without its escape sequences, which the look writes as
/// `\e[...m`.
fn unpainted(row: &str) -> String {
    let mut out = String::new();
    let mut rest = row;
    while let Some(at) = rest.find("\\e[") {
        out.push_str(&rest[..at]);
        let after = &rest[at + 3..];
        rest = after.find('m').map_or("", |end| &after[end + 1..]);
    }
    out.push_str(rest);
    out
}

/// The blank row above the model's question, its two rows and the blank row under them,
/// as `long-100-note` and `long-60-note` draw them. At 60 columns the model's question
/// goes on in the next row, as the terminal wraps it. In `auto` the push asks nothing.
#[test]
fn a_question_and_its_answer_are_two_rows_between_blank_rows() {
    for cols in [100, 60] {
        let frame = plain(&format!("long-{cols}-note"));
        // NOTE: the screen keeps a long row whole; the terminal wraps it at the width.
        let rows: Vec<String> =
            text_rows(turns::long(), cols).iter().flat_map(|row| wrapped(row, cols)).collect();
        let want = row_of(&frame, ASKED);
        let at = row_of(&rows, ASKED);
        let end = (want..frame.len()).find(|&row| frame[row].is_empty()).unwrap();
        assert_eq!(rows[at - 1..at + end - want + 1], frame[want - 1..=end], "{cols}");
        assert!(rows.iter().all(|row| !row.starts_with(PUSH)), "{cols}: {rows:#?}");
    }
}

/// `long-100-cautious`: in `cautious` the push asks first. The approval and its answer
/// stand between blank rows, and the row of the push follows them.
#[test]
fn in_cautious_the_push_asks_before_its_row() {
    let frame = plain("long-100-cautious");
    let rows = text_rows(turns::long_cautious(), 100);
    let want = row_of(&frame, PUSH);
    let at = row_of(&rows, PUSH);
    assert!(rows[at - 1].is_empty(), "{rows:#?}");
    assert_eq!(rows[at..at + frame.len() - want], frame[want..], "{rows:#?}");
}

/// The question rows cell by cell: `?` and `›` in the accent role, the question in the
/// text role and the answer bold, in truecolor at 100 and 60 columns (LN5-Long 2 and 5,
/// and the approval of the push in `cautious`, LN5-Long 3), in 16 colours and without
/// colour at 60 (LN5-Depths 1 and 2, where the marks are bold and the answer bold with
/// no colour).
#[test]
fn the_question_rows_are_the_design_in_each_depth() {
    let boards = [
        (("LN5-Long", 2), 100, Depth::TrueColor, ASKED),
        (("LN5-Long", 5), 60, Depth::TrueColor, ASKED),
        (("LN5-Long", 3), 100, Depth::TrueColor, PUSH),
        (("LN5-Depths", 1), 60, Depth::Ansi16, ASKED),
        (("LN5-Depths", 2), 60, Depth::NoColor, ASKED),
    ];
    for ((board, number), cols, depth, start) in boards {
        let frame = Frame::load(board, number).unwrap();
        let script = if start == PUSH { turns::long_cautious() } else { turns::long() };
        let rows = screen(script, design_options(depth, cols), cols);
        let first = frame.row(start).unwrap();
        let last =
            (first..frame.rows.len()).find(|&row| frame.rows[row].text.trim().is_empty()).unwrap();
        let real = block(&rows, start, last - first, cols);
        assert_rows(&frame, first..last, &real, depth);
    }
}

/// `live-question`: while the model's question waits, its card stays as before the
/// Lanes build, with its options and its keys.
#[test]
fn the_live_card_of_a_question_stays_as_it_was() {
    let script: Vec<(i64, Event)> = turns::long();
    let asked = script
        .iter()
        .position(|(_, event)| matches!(event, Event::UserQuestionRequested { .. }))
        .unwrap();
    let mut acts = acts(script[..=asked].to_vec());
    acts.push(Act::Look("asked"));
    let options = RenderOptions::new(100).with_colour(ColourMode::None);
    let size = Size { cols: 100, rows: 40 };
    let Played { shots, .. } = played_at(turns::HOME, turns::turn(), LOOK, options, size, &acts);
    let shown: Vec<String> = shots[0].lines().skip(1).map(unpainted).collect();
    let frame = plain("live-question");
    let card = row_of(&frame, "?");
    let at = shown
        .iter()
        .position(|row| row.trim_start().starts_with("?  A steer"))
        .unwrap_or_else(|| panic!("no card: {shown:#?}"));
    let rows: Vec<String> =
        shown[at..at + frame.len() - card].iter().map(|row| row.trim_end().to_owned()).collect();
    assert_eq!(rows, frame[card..], "{shown:#?}");
}

/// The `?` row of a plain approval (no exit) names the call, never why the mode asks
/// (smoke fail F of r016): a read in `manual`, a command in `cautious`, and a push that
/// names its hosts in `needs.hosts`, whose summary says only `network access`.
#[test]
fn the_question_of_a_plain_approval_names_the_call() {
    let rows = text_rows(turns::plain_asks(), 100);
    let questions: Vec<&str> =
        rows.iter().map(String::as_str).filter(|row| row.starts_with("? ")).collect();
    assert_eq!(questions, turns::PLAIN_ASKS, "{rows:#?}");
}

/// LN8-Floor 1 A, answered (frames 10 and 11): the quarantine question about a new
/// folder and its answer stay as two rows, `? keep the new folder that the last command
/// made` and `› leave in quarantine`, cell by cell at 100 and 60 columns.
#[test]
fn the_answered_quarantine_question_names_the_new_folder() {
    for number in [10, 11] {
        let frame = Frame::load("LN8-Floor", number).unwrap();
        let script = turns::floor_question(turns::FloorKinds::Folder);
        let rows = screen(script, super::frame_options(&frame), frame.cols);
        let start = "? keep the new folder";
        let first = frame.row(start).unwrap();
        let real = block(&rows, start, 2, frame.cols);
        assert_rows(&frame, first..first + 2, &real, frame.depth);
    }
}
