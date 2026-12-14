//! Errors and efr's own rows in the Lanes build (T6 of r016): a real error with its
//! last lines (`error-rg`, `error-pytest`, the error of `long-*`), a refusal as the row
//! of its call, an allow of the reviewer (`imv-*`) and a call moved to a job (`long-*`).
//! By text against the plain frames, and cell by cell against LN6-Fail, LN5-Fail,
//! LN5-Imv, LN5-Long and LN5-Depths.

use efr_protocol::{Event, Launch};
use efr_render::{ColourMode, RenderOptions};
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows};
use serde_json::json;

use super::{row_of, screen, text_rows};
use crate::follow::view::tests::layout::{Act, LOOK, Played, played_at, started, turn_started};
use crate::terminal::Size;
use crate::testing::design_options;

use Act::Event as Sent;

/// The rows of a plain frame without their spaces at the end.
fn plain(name: &str) -> Vec<String> {
    let frame = Frame::plain(name).unwrap();
    frame.rows.iter().map(|row| row.text.trim_end().to_owned()).collect()
}

/// The end of shell call `n` with `code` and `output`; `quiet` as efrd says.
fn exited(n: u8, code: i32, output: &str, quiet: bool) -> Event {
    let mut end = super::super::ended(n, Some(code), None);
    if let Event::ToolCallCompleted { output: slot, quiet: said, .. } = &mut end {
        output.clone_into(slot);
        *said = quiet;
    }
    end
}

/// A turn of one shell call that runs `command` for `millis` and ends with `code` and
/// `output`, for the user of the frames.
fn failed(command: &str, millis: i64, code: i32, output: &str, quiet: bool) -> Vec<Act> {
    let input = json!({ "command": command });
    vec![
        Sent(0, turn_started()),
        Sent(10, started(1, "shell", input, Some(Launch::contained()))),
        Sent(10 + millis, exited(1, code, output, quiet)),
    ]
}

/// The rows that a terminal of `cols` columns keeps at the end of `acts` in `options`,
/// with their paint.
fn painted(acts: &[Act], options: RenderOptions, cols: u16) -> Vec<String> {
    let size = Size { cols, rows: 40 };
    let turn = crate::testing::turn();
    let Played { screen, .. } = played_at(turns::HOME, turn, LOOK, options, size, acts);
    screen.rows
}

/// The rows of `rows` from the one that starts with `start`, `count` of them, each with
/// its newline.
fn block(rows: &[String], start: &str, count: usize) -> String {
    let at = row_of(rows, start);
    rows[at..at + count].iter().map(|row| format!("{row}\n")).collect()
}

/// `error-rg` (LN6-Fail 9) and `error-pytest` (LN6-Fail 10, LN5-Fail 14): a real error is
/// a bold `✗`, its label in the text role, `exit N · time`, the command row under a long
/// command, and its last lines 4 columns in, muted.
#[test]
fn a_real_error_is_its_row_and_its_last_lines() {
    let rg = "rg -n 'Exec=(imv' ~/.local/share/applications";
    let pytest = "pytest -q tests/api";
    let cases = [
        (
            "error-rg",
            rg,
            30,
            2,
            "regex parse error:\n    Exec=(imv\nerror: unclosed group\n",
            &[("LN6-Fail", 9)][..],
        ),
        (
            "error-pytest",
            pytest,
            6_200,
            1,
            "FAILED tests/api/test_auth.py::test_refresh_expired - AssertionError: 401 != 200\n1 failed, 37 passed in 6.08s\n",
            &[("LN6-Fail", 10), ("LN5-Fail", 14)][..],
        ),
    ];
    for (name, command, millis, code, output, boards) in cases {
        let acts = failed(command, millis, code, output, false);
        let frame = plain(name);
        let options = RenderOptions::new(100).with_colour(ColourMode::None);
        let rows: Vec<String> =
            painted(&acts, options, 100).iter().map(|row| super::bare(row)).collect();
        let at = row_of(&rows, "\u{2717}");
        assert_eq!(rows[at..at + frame.len()], frame[..], "{name}: {rows:#?}");
        let real = painted(&acts, design_options(Depth::TrueColor, 100), 100);
        for (board, number) in boards {
            let board = Frame::load(board, *number).unwrap();
            let count = board.rows.len();
            assert_rows(&board, 0..count, &block(&real, "\u{2717}", count), Depth::TrueColor);
        }
    }
}

/// A probe with exit 1 and no `quiet` member, as an older daemon sends it and as a
/// direct call of D29 ends, is a real error with its lines.
#[test]
fn a_probe_that_efrd_does_not_call_quiet_is_a_real_error() {
    let acts = failed("rg -n steer src", 300, 1, "src/a.rs: Permission denied\n", false);
    let options = RenderOptions::new(100).with_colour(ColourMode::None);
    let rows: Vec<String> =
        painted(&acts, options, 100).iter().map(|row| super::bare(row)).collect();
    let at = row_of(&rows, "\u{2717}");
    assert_eq!(rows[at], "  \u{2717} $ rg -n steer src  exit 1 \u{b7} 0.3s", "{rows:#?}");
    assert_eq!(rows[at + 1], "    src/a.rs: Permission denied", "{rows:#?}");
}

/// A failed call with a purpose (a long command) names it in the text role and in
/// italic, not dim, in each depth (the spec row "Errors").
#[test]
fn the_purpose_of_a_real_error_is_in_the_text_role_and_italic() {
    let purpose = "run the tests of the api";
    let command =
        "pytest -q tests/api --maxfail=1 -p no:cacheprovider --tb=short -k 'refresh and not slow'";
    let input = json!({ "purpose": purpose, "command": command });
    let acts = [
        Sent(0, turn_started()),
        Sent(10, started(1, "shell", input, Some(Launch::contained()))),
        Sent(6_210, exited(1, 1, "1 failed\n", false)),
    ];
    for depth in Depth::ALL {
        let rows = painted(&acts, design_options(depth, 100), 100);
        let row = &rows[row_of(&rows, "\u{2717}")];
        let before = &row[..row.find(purpose).unwrap_or_else(|| panic!("{depth:?}: {row:?}"))];
        let sgr = before.rsplit("\u{1b}[").next().unwrap_or_default().trim_end_matches('m');
        // NOTE: the attributes come before a colour: `3;38;2;...` in truecolor.
        let attributes: Vec<&str> =
            sgr.split(';').take_while(|part| part.parse::<u8>().is_ok_and(|n| n < 30)).collect();
        assert!(attributes.contains(&"3"), "{depth:?}: {row:?}");
        assert!(!attributes.contains(&"2"), "{depth:?}: {row:?}");
    }
}

/// The error of the long turn: its last lines cut in the middle with their last 18
/// columns, by text against `long-100-note` and `long-60-note` and cell by cell against
/// LN5-Long 2 and 5.
#[test]
fn the_error_of_the_long_turn_keeps_the_end_of_its_lines() {
    let start = "\u{2717} $ cargo test -p efr-daemon steer";
    for (cols, number) in [(100, 2), (60, 5)] {
        let rows = text_rows(turns::long(), cols);
        let frame = plain(&format!("long-{cols}-note"));
        let at = row_of(&rows, start);
        let want = frame.iter().position(|row| row.trim_start().starts_with(start)).unwrap();
        assert_eq!(rows[at..at + 4], frame[want..want + 4], "{cols}");
        let board = Frame::load("LN5-Long", number).unwrap();
        let first = board.row(start).unwrap();
        let real = screen(turns::long(), design_options(Depth::TrueColor, cols), cols);
        assert_rows(&board, first..first + 4, &block(&real, start, 4), Depth::TrueColor);
    }
}

/// The call of the long turn that the user moved to job j4: `→ $ cargo test --workspace
/// moved to job j4 after 42s` with the words in the text role, then `job j4 ·
/// $SCRATCH/jobs/j4.out`, muted. By text against `long-*-note`, cell by cell against
/// LN5-Long 2 and 5 and LN5-Depths 1 and 2.
#[test]
fn a_call_moved_to_a_job_is_its_row_and_the_row_of_its_job() {
    let start = "\u{2192} $ cargo test --workspace";
    for cols in [100, 60] {
        let rows = text_rows(turns::long(), cols);
        let frame = plain(&format!("long-{cols}-note"));
        let at = row_of(&rows, start);
        let want = frame.iter().position(|row| row.trim_start().starts_with(start)).unwrap();
        assert_eq!(rows[at..at + 2], frame[want..want + 2], "{cols}");
    }
    let boards = [
        (("LN5-Long", 2), 100, Depth::TrueColor),
        (("LN5-Long", 5), 60, Depth::TrueColor),
        (("LN5-Depths", 1), 60, Depth::Ansi16),
        (("LN5-Depths", 2), 60, Depth::NoColor),
    ];
    for ((board, number), cols, depth) in boards {
        let board = Frame::load(board, number).unwrap();
        let first = board.row(start).unwrap();
        let real = screen(turns::long(), design_options(depth, cols), cols);
        assert_rows(&board, first..first + 2, &block(&real, start, 2), depth);
    }
}

/// The allow of the reviewer in the imv turn (R2-N2): efrd opens `~/.config`, the
/// nearest dir that exists, for `~/.config/imv/config`, and the row names the granted
/// path and the asked path, led by who allowed (D11 of r017 slice 2): `✓ reviewer
/// allowed · write ~/.config (for ~/.config/imv/config)`. At 60 columns the asked path
/// is cut in its middle and keeps its file name, and the granted path stays whole. No
/// risk and no reason shows. The row and the rows around it are those of `imv-100` and
/// `imv-60`, by text, and of LN5-Imv 2 and 4 (with G6), cell by cell.
#[test]
fn an_allow_of_the_reviewer_is_one_row_with_what_it_opens() {
    let start = "\u{2713} reviewer allowed";
    for (cols, number) in [(100, 2), (60, 4)] {
        let rows = text_rows(turns::imv_follow_up(), cols);
        let at = row_of(&rows, start);
        let frame = plain(&format!("imv-{cols}"));
        let want = frame.iter().position(|row| row.trim_start().starts_with(start)).unwrap();
        assert_eq!(rows[at - 3..at + 4], frame[want - 3..want + 4], "{cols}");
        assert!(!rows.join("\n").contains("low risk"), "{rows:#?}");
        let board = Frame::load("LN5-Imv", number).unwrap();
        let first = board.row(start).unwrap();
        let real = screen(turns::imv_follow_up(), design_options(Depth::TrueColor, cols), cols);
        assert_rows(&board, first..first + 4, &block(&real, start, 4), Depth::TrueColor);
    }
}

/// D11 of r017 slice 2: the allow row of the imv write, cell by cell against the end row
/// of LN7-Calls 1 (frames 6 and 7, 100 columns) and LN7-Calls 2 C (frames 11 and 12, 60
/// columns), in truecolor and with `NO_COLOR`. `reviewer allowed` is in the text role,
/// and at 60 the asked path keeps its file name while the granted path stays whole.
#[test]
fn the_allow_row_is_the_end_row_of_ln7_calls() {
    let start = "\u{2713} reviewer allowed";
    for number in [6, 7, 11, 12] {
        let board = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let real = screen(turns::imv_follow_up(), design_options(depth, cols), cols);
        let at = board.row(start).unwrap();
        assert_rows(&board, at..=at, &block(&real, start, 1), depth);
    }
}

/// A call that efr refused itself (the `refusal` member, no reviewer) keeps its label
/// whole. On a terminal the reason is its short words (plan T6 of r016): a need that efr
/// cannot serve is its member and its words, `write ~/.local/share/...`. A path in it
/// is cut in its middle when that fits, else the reason is cut after its last whole
/// word to the room that is left. Through a pipe the reason stays whole (smoke fail C
/// of r016).
#[test]
fn a_refusal_of_efr_keeps_the_label_and_cuts_the_reason() {
    let purpose = "write the imv desktop file";
    let command =
        "printf '[Desktop Entry]\\nName=imv\\n' > ~/.local/share/applications/imv.desktop";
    let write = "needs.write ~/.local/share/applications/imv.desktop: efr cannot open this path \
                 in the sandbox (it runs code later). Use needs.outside";
    let outside = "a command that must run outside the sandbox must run alone; run the other \
                   commands in calls of their own";
    let input = json!({ "purpose": purpose, "command": command });
    for (reason, cols, want) in [
        (
            write,
            100,
            "  ! write the imv desktop file  refused \u{b7} write \
             ~/.local/share/applications/imv.desktop",
        ),
        (
            write,
            80,
            "  ! write the imv desktop file  refused \u{b7} write \
             ~/\u{2026}/applications/imv.desktop",
        ),
        (write, 72, "  ! write the imv desktop file  refused \u{b7} write ~/\u{2026}/imv.desktop"),
        (write, 60, "  ! write the imv desktop file  refused \u{b7} write\u{2026}"),
        (outside, 60, "  ! write the imv desktop file  refused \u{b7} a command that\u{2026}"),
    ] {
        let acts = [
            Sent(0, turn_started()),
            Sent(10, started(1, "shell", input.clone(), Some(Launch::contained()))),
            Sent(20, super::super::ended(1, None, Some(reason))),
        ];
        let options = RenderOptions::new(cols).with_colour(ColourMode::None);
        let rows: Vec<String> =
            painted(&acts, options, cols).iter().map(|row| super::bare(row)).collect();
        assert_eq!(rows[row_of(&rows, "! write")], want, "{cols}: {rows:#?}");
        let size = Size { cols, rows: 40 };
        let piped = RenderOptions::new(cols).with_terminal(false);
        let Played { err, .. } =
            played_at(turns::HOME, crate::testing::turn(), LOOK, piped, size, &acts);
        assert!(err.contains(&format!("refused \u{b7} {}", reason.replace('\n', " "))), "{err}");
    }
}
