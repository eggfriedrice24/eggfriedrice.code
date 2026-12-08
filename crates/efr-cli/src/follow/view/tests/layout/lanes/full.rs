//! The full form of the Lanes build (T10 of r016): Ctrl+O shows the newest run of
//! folded calls in full in the live zone (`ctrl-o-100`, `ctrl-o-60`, `ctrl-o-one-100`,
//! `ctrl-o-one-60`, LN6-Full 6, 3, 7 and 4), by text and cell by cell; the key on a
//! view with the input row: with no fold, pressed again, on a newer fold, on a short
//! screen, on a tall one where it takes half of the rows, at the end of the turn and
//! before a queued prompt, with nothing in the scrollback; and `render.calls = "full"`,
//! which folds nothing.

use efr_protocol::{Event, TurnId};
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
/// (D12). In `ctrl-o-*` the user presses the key while the run of the two checks still
/// grows; in `ctrl-o-one-*` while the run of one read grows over the edit that runs
/// after it. The block stands in the live zone, under the row of the run that grows,
/// as the frames draw it, and the hint of the input row ends with `ctrl+o less` (F11).
#[test]
fn ctrl_o_shows_the_newest_fold_as_its_frames_draw_it() {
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
        // NOTE: the hint row is the last row of the frame and of its board.
        let hint = &plain.rows[plain.rows.len() - 1].text;
        assert_eq!(&board.rows[board.rows.len() - 1].text, hint, "{name}");
        let mut live = Live::with_look(cols, LOOK);
        live.script(turns::long(), until).key(until + 50, CTRL_O);
        assert_eq!(&live.last(1)[0], hint, "{name}");
    }
}

/// The head rows of the view of Ctrl+O on the whole screen, the scrollback too.
fn heads(live: &Live) -> usize {
    let rows = live.screen.lines();
    rows.iter().filter(|row| row.trim_start().starts_with("ctrl+o \u{b7}")).count()
}

/// The key on a view with the input row: nothing before the first fold; the first
/// press shows the run that still grows in full under its row, and the hint says
/// `ctrl+o less`; a second press hides it again; an open view follows the newest run.
/// The screen never holds more than one head row, so nothing of the view goes to the
/// scrollback.
#[test]
fn ctrl_o_opens_and_closes_the_newest_fold_in_the_live_zone() {
    for cols in [100, 60] {
        let mut live = Live::with_look(cols, LOOK);
        live.script(turns::long(), 500).key(600, CTRL_O);
        assert_eq!(heads(&live), 0, "{cols}: no run yet");
        assert!(live.last(1)[0].ends_with("ctrl+o all"), "{cols}: {:?}", live.last(1));
        live.between(turns::long(), 501, 106_900).key(106_950, CTRL_O);
        assert_eq!(heads(&live), 1, "{cols}");
        let rows = live.screen.lines();
        let head = rows.iter().position(|row| row.contains("the 2 checks in full")).unwrap();
        assert!(rows[head - 1].trim_start().starts_with("\u{2713} 2 checks"), "{rows:#?}");
        assert!(live.last(1)[0].ends_with("ctrl+o less"), "{cols}: {:?}", live.last(1));
        live.key(106_960, CTRL_O);
        assert_eq!(heads(&live), 0, "{cols}: the second press hides the view");
        assert!(live.last(1)[0].ends_with("ctrl+o all"), "{cols}: {:?}", live.last(1));
        // NOTE: the view follows the newest run: the run of one read that grows over
        // the edit after it.
        live.key(106_970, CTRL_O).between(turns::long(), 107_000, 120_000);
        assert_eq!(heads(&live), 1, "{cols}");
        let rows = live.screen.lines();
        let head = rows.iter().position(|row| row.contains("the check in full")).unwrap();
        let read = "\u{2713} read crates/efr-daemon/src/state.rs";
        assert!(rows[head - 1].trim_start().starts_with(read), "{rows:#?}");
        assert!(rows[head + 1].trim_start().starts_with(read), "{rows:#?}");
        let folds = rows.iter().filter(|row| row.trim_start().starts_with("\u{2713} 2 checks"));
        assert_eq!(folds.count(), 1, "{cols}: the run of the 2 checks is written once");
        // NOTE: the end of the turn closes the view.
        live.between(turns::long(), 120_001, i64::MAX);
        assert_eq!(heads(&live), 0, "{cols}: {:#?}", live.screen.lines());
    }
}

/// A screen too short for the view of Ctrl+O: the view shows its last rows under one
/// row that counts the rest, and the fold row, the status row and the input row keep
/// their place. A taller screen after a resize shows the whole view again.
#[test]
fn a_view_taller_than_its_room_shows_its_last_rows() {
    let mut live = Live::with_look(100, LOOK);
    live.script(turns::long(), 106_900).rows(10).key(106_950, CTRL_O);
    // NOTE: 9 rows of live zone: the fold row, 3 rows of the view, a blank row, the
    // unread steer, the status row, a blank row and the input row. The view has its head
    // and 6 rows, so 5 of them do not show.
    let rows = live.last(9);
    assert!(rows[0].starts_with("  \u{2713} 2 checks"), "{rows:#?}");
    assert_eq!(rows[1], "  \u{2026} 5 more rows \u{b7} ,last shows all", "{rows:#?}");
    assert!(rows[2].starts_with("      $ cargo clippy"), "{rows:#?}");
    assert!(rows[3].trim_start().starts_with("Finished"), "{rows:#?}");
    assert_eq!(rows[4], "", "{rows:#?}");
    assert!(rows[5].starts_with("\u{21b3} steer"), "{rows:#?}");
    assert!(rows[6].trim_start().starts_with("\u{2022} waiting"), "{rows:#?}");
    assert!(rows[8].ends_with("ctrl+o less"), "{rows:#?}");
    live.rows(60).tick(106_960);
    let rows = live.last(13);
    assert!(rows[0].starts_with("  \u{2713} 2 checks"), "{rows:#?}");
    assert!(rows[1].starts_with("  ctrl+o \u{b7} the 2 checks in full"), "{rows:#?}");
    assert!(!rows.iter().any(|row| row.contains("more rows")), "{rows:#?}");
}

/// The view of Ctrl+O takes at most half of the screen rows, also when the rest of the
/// live zone leaves more: a window that gets smaller then pushes rows of the scrollback
/// out first, not the top of the live zone. At 60 columns the view of the two checks
/// is 9 rows, and on a screen of 16 rows the zone leaves it 9, but it takes 8.
#[test]
fn the_view_takes_at_most_half_of_the_screen() {
    let mut live = Live::with_look(60, LOOK);
    live.script(turns::long(), 106_900).rows(16).key(106_950, CTRL_O);
    // NOTE: the fold row, 8 rows of the view, a blank row, the unread steer, the status
    // row, a blank row and the input row.
    let rows = live.last(14);
    assert!(rows[0].starts_with("  \u{2713} 2 checks"), "{rows:#?}");
    assert_eq!(rows[1], "  \u{2026} 2 more rows \u{b7} ,last shows all", "{rows:#?}");
    assert!(rows[2].starts_with("      $ cargo test -p efr-daemon steer"), "{rows:#?}");
    assert_eq!(rows[9], "", "{rows:#?}");
    assert!(rows[10].starts_with("\u{21b3} steer"), "{rows:#?}");
    assert!(rows[13].ends_with("ctrl+o less"), "{rows:#?}");
    live.rows(18).tick(106_960);
    let rows = live.last(15);
    assert!(rows[1].starts_with("  ctrl+o \u{b7} the 2 checks in full"), "{rows:#?}");
}

/// A prompt that the view queued runs after the long turn: Ctrl+O between the end of
/// the turn and the start of the next one opens nothing, because the view closed with
/// the turn and its runs are over.
#[test]
fn ctrl_o_after_the_end_of_a_turn_before_a_queued_prompt_opens_nothing() {
    let mut live = Live::with_look(100, LOOK);
    let next: TurnId = "019a9b1c-3d00-7a10-8b20-0000000000ff".parse().unwrap();
    live.view.queued_prompt(next, "then update the docs".to_owned(), false);
    live.script(turns::long(), i64::MAX).key(10_000_000, CTRL_O);
    assert_eq!(live.view.turn(), next, "the view follows the queued prompt");
    assert_eq!(heads(&live), 0, "{:#?}", live.screen.lines());
    let rows = live.screen.lines();
    assert!(!rows.iter().any(|row| row.ends_with("ctrl+o less")), "{rows:#?}");
}

/// The long turn played whole with Ctrl+O pressed while the run of the two checks
/// grows: the view closes at the end of the turn, and the rows of the turn are the
/// rows without the key. The scrollback keeps the folded form.
#[test]
fn the_view_leaves_nothing_in_the_scrollback() {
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
    assert_eq!(with, without);
    row_of(&with, "\u{2713} 2 checks");
    assert!(!with.iter().any(|row| row.contains("ctrl+o")), "{with:#?}");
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
