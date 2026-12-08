//! The full form of the Lanes build (T10 of r016): Ctrl+O prints the newest run of
//! folded calls in full, once (`ctrl-o-100`, `ctrl-o-60`, `ctrl-o-one-100`,
//! `ctrl-o-one-60`, LN6-Full 6, 3, 7 and 4), by text and cell by cell; the key on a
//! view with the input row, pressed again, with no fold and on a newer fold; and
//! `render.calls = "full"`, which folds nothing.

use efr_protocol::Event;
use efr_render::{ColourMode, RenderOptions};
use efr_test_support::design::{Depth, Frame, assert_rows, assert_text, turns};

use super::super::{Act, LOOK, Look, Played, bare, played_at};
use super::live::Live;
use crate::terminal::Size;
use crate::testing::design_options;

use Act::Event as Sent;

/// The look of `render.calls = "full"`.
const FULL: Look = Look { full: true, ..LOOK };

/// Ctrl+O.
const CTRL_O: u8 = 0x0f;

/// The long turn up to `until` and then Ctrl+O, played at `cols` columns in `options`:
/// the rows of the screen, painted.
fn pressed(until: i64, options: RenderOptions, cols: u16) -> Vec<String> {
    let mut acts: Vec<Act> = turns::long()
        .into_iter()
        .filter(|(millis, _)| *millis <= until)
        .map(|(millis, event)| Sent(millis, event))
        .collect();
    acts.push(Act::CtrlO);
    let size = Size { cols, rows: 60 };
    let Played { screen, .. } = played_at(turns::HOME, turns::turn(), LOOK, options, size, &acts);
    screen.rows
}

/// The rows of `frame` from `start` to the row before the next empty row.
fn block(frame: &Frame, start: usize) -> std::ops::Range<usize> {
    let end = (start..frame.rows.len()).find(|at| frame.rows[*at].text.is_empty());
    start..end.unwrap_or(frame.rows.len())
}

/// `rows` from `start` on, `count` of them, each with its newline.
fn joined(rows: &[String], start: usize, count: usize) -> String {
    rows[start..start + count].iter().map(|row| format!("{row}\n")).collect()
}

/// The index of the first row of `rows` that starts with `start` after its spaces.
fn row_of(rows: &[String], start: &str) -> usize {
    let at = rows.iter().position(|row| bare(row).trim_start().starts_with(start));
    at.unwrap_or_else(|| panic!("no row starts with {start:?}: {rows:#?}"))
}

/// The rows of each Ctrl+O frame, from the fold row to the last row of the block:
/// by text against the plain frame, and cell by cell against its board in truecolor
/// (D11, D12). In `ctrl-o-*` the user presses the key while the run of the two checks
/// still grows; in `ctrl-o-one-*` while the run of one read grows over the edit that
/// runs after it.
#[test]
fn ctrl_o_prints_the_newest_fold_as_its_frames_draw_it() {
    let frames = [
        ("ctrl-o-100", 100, 6, 106_900, "\u{2713} 2 checks"),
        ("ctrl-o-60", 60, 3, 106_900, "\u{2713} 2 checks"),
        ("ctrl-o-one-100", 100, 7, 120_000, "\u{2713} read crates/efr-daemon/src/state.rs"),
        ("ctrl-o-one-60", 60, 4, 120_000, "\u{2713} read crates/efr-daemon/src/state.rs"),
    ];
    for (name, cols, number, until, fold) in frames {
        let plain = Frame::plain(name).unwrap();
        let range = block(&plain, plain.row(fold).unwrap());
        let rows = pressed(until, design_options(Depth::TrueColor, cols), cols);
        // NOTE: the fold row stands right above the head of the block.
        let start = row_of(&rows, "ctrl+o \u{b7}") - 1;
        assert!(bare(&rows[start]).trim_start().starts_with(fold), "{name}: {rows:#?}");
        let real = joined(&rows, start, range.len());
        assert_text(&plain, range.clone(), &bare(&real));
        let board = Frame::load("LN6-Full", number).unwrap();
        let at = board.row(fold).unwrap();
        assert_eq!(block(&board, at).len(), range.len(), "{name}");
        assert_rows(&board, block(&board, at), &real, Depth::TrueColor);
    }
}

/// The key on a view with the input row: nothing before the first fold; the first
/// press writes the run that still grows and prints it; a second press with no newer
/// run prints nothing; the calls after the block fold into a new run, and the next
/// press prints that one (D11, D12).
#[test]
fn ctrl_o_prints_each_run_once_and_the_calls_after_it_fold_again() {
    for cols in [100, 60] {
        let heads = |live: &Live| {
            let rows = live.screen.lines();
            rows.iter().filter(|row| row.trim_start().starts_with("ctrl+o \u{b7}")).count()
        };
        let mut live = Live::with_look(cols, LOOK);
        live.script(turns::long(), 500).key(600, CTRL_O);
        assert_eq!(heads(&live), 0, "{cols}: no run yet");
        live.between(turns::long(), 501, 106_900).key(106_950, CTRL_O);
        assert_eq!(heads(&live), 1, "{cols}");
        let rows = live.screen.lines();
        let head = rows.iter().position(|row| row.contains("the 2 checks in full")).unwrap();
        assert!(rows[head - 1].trim_start().starts_with("\u{2713} 2 checks"), "{rows:#?}");
        live.key(106_960, CTRL_O).key(106_970, CTRL_O);
        assert_eq!(heads(&live), 1, "{cols}: a second press prints nothing");
        live.between(turns::long(), 107_000, 110_010).key(110_020, CTRL_O);
        assert_eq!(heads(&live), 2, "{cols}");
        let rows = live.screen.lines();
        let head = rows.iter().position(|row| row.contains("the check in full")).unwrap();
        let read = "\u{2713} read crates/efr-daemon/src/state.rs";
        assert!(rows[head - 1].trim_start().starts_with(read), "{rows:#?}");
        assert!(rows[head + 1].trim_start().starts_with(read), "{rows:#?}");
        let folds = rows.iter().filter(|row| row.trim_start().starts_with("\u{2713} 2 checks"));
        assert_eq!(folds.count(), 1, "{cols}: the run of the 2 checks is written once");
    }
}

/// The long turn played whole with Ctrl+O pressed once while the run of the two checks
/// grows: the rows after the block are the rows of the turn without the key.
#[test]
fn the_rows_after_the_block_are_the_rows_without_the_key() {
    let cols = 100;
    let options = RenderOptions::new(cols).with_colour(ColourMode::None);
    let size = Size { cols, rows: 60 };
    let script = turns::long();
    let acts = |press: bool| {
        let mut acts = Vec::new();
        for (millis, event) in script.clone() {
            // NOTE: the run of the two checks grows until the model reads the steer.
            if press && millis == 109_000 {
                acts.push(Act::CtrlO);
            }
            acts.push(Sent(millis, event));
        }
        acts
    };
    let play = |press: bool| {
        let played =
            played_at(turns::HOME, turns::turn(), LOOK, options.clone(), size, &acts(press));
        played.screen.rows.iter().map(|row| bare(row)).collect::<Vec<String>>()
    };
    let (without, with) = (play(false), play(true));
    let fold = row_of(&without, "\u{2713} 2 checks");
    assert_eq!(with[..=fold], without[..=fold]);
    let head = fold + 1;
    assert!(with[head].trim_start().starts_with("ctrl+o \u{b7} the 2 checks in full"));
    let after = &without[fold + 1..];
    assert_eq!(with.len(), without.len() + 7, "the block is the head and 6 rows: {with:#?}");
    assert_eq!(with[with.len() - after.len()..], *after);
}

/// `render.calls = "full"` (section 8): the rex turn and the long turn at 60 and 100
/// columns. Nothing folds, each call shows in full when it ends, a lane note shows
/// whole, and Ctrl+O changes nothing.
#[test]
fn render_calls_full_folds_nothing_and_shows_each_call_in_full() {
    let mut shown = Vec::new();
    for (name, script) in [("rex", turns::rex()), ("long", turns::long())] {
        for cols in [100, 60] {
            let options = RenderOptions::new(cols).with_colour(ColourMode::None);
            let size = Size { cols, rows: 80 };
            let mut acts: Vec<Act> =
                script.iter().cloned().map(|(millis, event)| Sent(millis, event)).collect();
            let played = played_at(turns::HOME, turns::turn(), FULL, options.clone(), size, &acts);
            let rows: Vec<String> = played.screen.rows.iter().map(|row| bare(row)).collect();
            for row in &rows {
                assert!(!row.contains(" checks  ") && !row.contains(" reads  "), "{row:?}");
            }
            // NOTE: the lane note of the long turn shows whole, its end too.
            if name == "long" {
                let text = rows.iter().map(|row| row.trim()).collect::<Vec<_>>().join(" ");
                assert!(text.contains("steers during the last call."), "{rows:#?}");
            }
            // NOTE: Ctrl+O at the end of each call changes nothing.
            let mut pressed = Vec::new();
            for act in acts.drain(..) {
                let ends = matches!(act, Sent(_, Event::ToolCallCompleted { .. }));
                pressed.push(act);
                if ends {
                    pressed.push(Act::CtrlO);
                }
            }
            let again = played_at(turns::HOME, turns::turn(), FULL, options, size, &pressed);
            assert_eq!(again.screen.rows, played.screen.rows, "{name} {cols}");
            shown.push(format!("=== {name} at {cols} columns\n{}", rows.join("\n")));
        }
    }
    insta::assert_snapshot!(shown.join("\n"));
}

/// With `render.calls = "full"` byte 0x0f of the input row prints nothing, and the hint
/// of the empty row does not name Ctrl+O.
#[test]
fn render_calls_full_has_no_ctrl_o() {
    for cols in [100, 60] {
        let mut live = Live::with_look(cols, FULL);
        live.script(turns::long(), 1_510).key(1_600, CTRL_O);
        let rows = live.screen.lines();
        assert!(!rows.iter().any(|row| row.contains("ctrl+o")), "{rows:#?}");
        assert_eq!(
            live.last(1),
            ["\u{203a}   enter steer \u{b7} tab queue \u{b7} esc interrupt"],
            "{cols}"
        );
        let mut folded = Live::with_look(cols, LOOK);
        folded.script(turns::long(), 1_510);
        assert!(folded.last(1)[0].ends_with("esc interrupt \u{b7} ctrl+o all"), "{cols}");
    }
}
