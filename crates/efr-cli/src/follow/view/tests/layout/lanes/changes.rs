//! What a call changed in the Lanes build (T5 of r016): the fact on the row of a shell
//! call (`write-fact`, `delete-fact`, `short-fact`), the rows of an edit and of its diff
//! by the cut rule (`diff-60`, the edits of `imv-*` and `long-*`), and only the first
//! edit of a file in a turn with its lines. By text against the plain frames, and cell
//! by cell against LN5-Imv, LN5-Long and LN5-Depths.

use efr_protocol::{ChangeKind, Event, FileChange, FileChanges, Launch};
use efr_render::{ColourMode, RenderOptions};
use efr_test_support::design::turns;
use efr_test_support::design::{Depth, Frame, assert_rows, check_rows_where};
use serde_json::json;

use super::{bare, column, row_of, screen, text_rows};
use crate::follow::view::tests::layout::{
    Act, LOOK, Played, ended, file, file_changes, played, started, turn_started,
};
use crate::terminal::Size;
use crate::testing::design_options;

use Act::Event as Sent;

/// The rows of a plain frame without their spaces at the end.
fn plain(name: &str) -> Vec<String> {
    let frame = Frame::plain(name).unwrap();
    frame.rows.iter().map(|row| row.text.trim_end().to_owned()).collect()
}

/// The rows that a terminal of `cols` columns keeps at the end of `script`, without
/// colour, with the events of `crate::testing::turn`.
fn rows_of(script: &[Act], cols: u16) -> Vec<String> {
    let size = Size { cols, rows: 40 };
    let options = RenderOptions::new(cols).with_colour(ColourMode::None);
    let Played { screen, .. } = played(crate::testing::turn(), LOOK, options, size, script);
    screen.rows.iter().map(|row| bare(row).trim_end().to_owned()).collect()
}

/// The end of shell call `n` with exit 0 that changed `changes`.
fn changed(n: u8, changes: FileChanges) -> Event {
    let mut end = ended(n, Some(0), None);
    if let Event::ToolCallCompleted { changes: slot, .. } = &mut end {
        *slot = Some(changes);
    }
    end
}

/// The start of shell call `n` in the sandbox.
fn shell(n: u8, input: serde_json::Value) -> Event {
    started(n, "shell", input, Some(Launch::contained()))
}

/// `write-fact`: the shell call of the imv turn that writes a file at home names it on
/// its row by its `~` path, `new ~/.config/imv/config +3`, also at 60 columns
/// (`imv-60`).
#[test]
fn a_shell_call_that_wrote_a_file_names_it_on_its_row() {
    let start = "\u{2713} write the imv config";
    for (cols, frame) in [(100, plain("write-fact")), (60, plain("imv-60"))] {
        let rows = text_rows(turns::imv_follow_up(), cols);
        let at = row_of(&rows, start);
        let want = frame.iter().position(|row| row.trim_start().starts_with(start)).unwrap();
        assert_eq!(rows[at], frame[want], "{cols}");
        assert_eq!(column(&rows[at + 1]), 6, "{cols}: the command row: {rows:#?}");
    }
}

/// `delete-fact`: more than 2 files of a kind are counted, `deleted 14 files`.
#[test]
fn a_shell_call_that_deleted_many_files_counts_them() {
    let frame = plain("delete-fact");
    let command =
        "find tests/fixtures/old -maxdepth 1 -name \"*.json\" -mtime +7 -print -exec rm -f {} +";
    let old: Vec<FileChange> = (1..=14)
        .map(|n| file(&format!("tests/fixtures/old/{n:02}.json"), ChangeKind::Deleted, 0, 9))
        .collect();
    let script = [
        Sent(0, turn_started()),
        Sent(10, shell(1, json!({ "purpose": "tidy the build", "command": command }))),
        Sent(400, changed(1, file_changes(old, 0))),
    ];
    let rows = rows_of(&script, 100);
    let at = row_of(&rows, "\u{2713} tidy the build");
    assert_eq!(rows[at..at + 2], frame[..2], "{rows:#?}");
}

/// LN7-Calls 5 (frames 19, 20, 21; D21 of plan r017 slice 2): a call that deleted files
/// of one kind counts all of them, also the files that efrd does not list, with the
/// thousands apart, and the fact is muted: `deleted 1 812 files`. Cell by cell at 100
/// and 60 columns and without colour, from the first call to the refused one.
#[test]
fn a_call_that_deleted_files_of_one_kind_counts_them_all() {
    for number in [19, 20, 21] {
        let frame = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (frame.depth, frame.cols);
        let rows = screen(turns::clean_home(), design_options(depth, cols), cols);
        let (first, last) = ("\u{2713} $ du", "! $ rm -rf ~");
        let real: String = rows[row_of(&rows, first)..=row_of(&rows, last)]
            .iter()
            .map(|row| format!("{row}\n"))
            .collect();
        assert_rows(&frame, frame.row(first).unwrap()..=frame.row(last).unwrap(), &real, depth);
    }
}

/// `short-fact`: a short command keeps its row, and the fact follows it with the
/// names of the 2 files that it changed.
#[test]
fn a_short_command_and_its_fact_share_its_row() {
    let frame = plain("short-fact");
    let cargo = file_changes(
        vec![
            file("crates/efr-store/Cargo.toml", ChangeKind::Modified, 1, 0),
            file("Cargo.lock", ChangeKind::Modified, 18, 0),
        ],
        0,
    );
    let script = [
        Sent(0, turn_started()),
        Sent(10, shell(1, json!({ "command": "cargo add rusqlite -p efr-store" }))),
        Sent(1_210, changed(1, cargo)),
    ];
    let rows = rows_of(&script, 100);
    assert_eq!(rows[row_of(&rows, "\u{2713} $ cargo add")], frame[0], "{rows:#?}");
}

/// `diff-60`: at 60 columns a row of a diff wider than the lane is cut with `…` at a
/// character; the rows that fit stay whole.
#[test]
fn a_wide_row_of_a_diff_is_cut_at_60_columns() {
    let frame = plain("diff-60");
    let path = "crates/efr-daemon/src/turn.rs";
    let diff = "--- a/crates/efr-daemon/src/turn.rs\n+++ b/crates/efr-daemon/src/turn.rs\n\
                @@ -92,1 +92,1 @@ impl Turn {\n\
                -        if self.pending.is_empty() {\n\
                +        if self.pending.is_empty() && self.rx.is_empty() {\n";
    let edit = json!({ "path": path, "old_string": "a", "new_string": "b" });
    let mut end = changed(1, file_changes(vec![file(path, ChangeKind::Modified, 1, 1)], 0));
    if let Event::ToolCallCompleted { diff: slot, exit_code, .. } = &mut end {
        *slot = Some(diff.to_owned());
        *exit_code = None;
    }
    let script = [Sent(0, turn_started()), Sent(10, started(1, "edit", edit, None)), Sent(20, end)];
    let rows = rows_of(&script, 60);
    let at = row_of(&rows, "\u{2713} edit");
    assert_eq!(rows[at..at + 4], frame[..4], "{rows:#?}");
    // Through a pipe the row stays whole (D18).
    let piped = RenderOptions::new(60).with_terminal(false);
    let Played { err, .. } = played(crate::testing::turn(), LOOK, piped, Size::default(), &script);
    assert!(err.contains("self.rx.is_empty() {"), "{err}");
}

/// The edit and diff rows and the write row of `imv-100` and `imv-60`: the edit names
/// its file, muted, and shows all of its diff, as a cut would save fewer than 2 rows.
/// A `.txt` file has no hunk row, and the diff keeps 1 line of context after the
/// change.
#[test]
fn the_edit_diff_and_write_rows_of_the_imv_turn_are_its_frames() {
    for cols in [100, 60] {
        let frame = plain(&format!("imv-{cols}"));
        let rows = text_rows(turns::imv_follow_up(), cols);
        let start = row_of(&frame, "\u{2713} edit packages/desktop.txt");
        let reviewer = row_of(&frame, "\u{2713} reviewer allowed");
        let at = row_of(&rows, "\u{2713} edit packages/desktop.txt");
        assert_eq!(rows[at..at + reviewer - start], frame[start..reviewer], "{cols}");
        let write = row_of(&frame, "\u{2713} write the imv");
        let written = row_of(&rows, "\u{2713} write the imv");
        assert_eq!(rows[written..written + 3], frame[write..write + 3], "{cols}");
    }
}

/// The code of the rows of a diff in `rows`, from column 6 on: its colours are the
/// render slice's (`efr_render::diff_lines`, its own tests), so a check compares those
/// cells by their text and their tint.
fn diff_code(rows: &[String]) -> impl Fn(usize, usize) -> bool + use<> {
    let code: Vec<bool> = rows
        .iter()
        .map(|row| {
            let text = bare(row);
            text.starts_with("    ")
                && matches!(text.chars().nth(4), Some('+' | '-' | ' '))
                && !text.trim_start().starts_with(['@', '\u{2026}'])
        })
        .collect();
    move |row, col| col >= 6 && code.get(row).copied().unwrap_or(false)
}

/// The same rows cell by cell: LN5-Imv 2 at 100 columns and 4 at 60, in truecolor.
#[test]
fn the_edit_diff_and_write_rows_of_the_imv_turn_are_the_design() {
    for (cols, number) in [(100, 2), (60, 4)] {
        let frame = Frame::load("LN5-Imv", number).unwrap();
        let rows = screen(turns::imv_follow_up(), design_options(Depth::TrueColor, cols), cols);
        let start = frame.row("\u{2713} edit packages/desktop.txt").unwrap();
        let end = frame.row("\u{2713} reviewer allowed").unwrap();
        let at = row_of(&rows, "\u{2713} edit packages/desktop.txt");
        let shown = &rows[at..at + end - start];
        let real: String = shown.iter().map(|row| format!("{row}\n")).collect();
        let code = diff_code(shown);
        if let Err(problem) = check_rows_where(&frame, start..end, &real, Depth::TrueColor, code) {
            panic!("{problem}");
        }
        let write = frame.row("\u{2713} write the imv").unwrap();
        let written = row_of(&rows, "\u{2713} write the imv");
        let real: String =
            rows[written..written + 3].iter().map(|row| format!("{row}\n")).collect();
        assert_rows(&frame, write..write + 3, &real, Depth::TrueColor);
    }
}

/// The edit rows of `long-100-note`: the first edit of `turn.rs` shows its diff, whole
/// (5 changed lines); the 3 edits after it show their rows only.
#[test]
fn only_the_first_edit_of_a_file_in_a_turn_shows_its_lines() {
    for cols in [100, 60] {
        let frame = plain(&format!("long-{cols}-note"));
        let rows = text_rows(turns::long(), cols);
        let start = row_of(&frame, "\u{2713} edit");
        let failed = row_of(&frame, "\u{2717} $ cargo test");
        let at = row_of(&rows, "\u{2713} edit");
        assert_eq!(rows[at..at + failed - start], frame[start..failed], "{cols}");
        let edits: Vec<usize> = (0..rows.len())
            .filter(|&at| rows[at].trim_start().starts_with("\u{2713} edit"))
            .collect();
        assert_eq!(edits.len(), 4, "{rows:#?}");
        // NOTE: a diff row stands 4 columns in; after a later edit comes a row of work, or
        // the blank row above a question.
        for &later in &edits[1..] {
            let next = &rows[later + 1];
            assert!(next.is_empty() || column(next) == 2, "{cols}: no diff rows: {rows:#?}");
        }
        for counts in ["+1 -1", "+2 -3", "+6"] {
            let row = format!("\u{2713} edit crates/efr-daemon/src/turn.rs  {counts}");
            assert_eq!(rows[row_of(&rows, &row)].trim_start(), row, "{cols}");
        }
    }
}

/// The edit and diff rows of the long turn cell by cell: LN5-Long 2 at 100 columns in
/// truecolor (the code of the diff by its text and fill: its colours are the render
/// slice's), and an edit row in 16 colours and without colour at 60 (LN5-Depths 1, 2).
#[test]
fn the_edit_and_diff_rows_of_the_long_turn_are_the_design() {
    let frame = Frame::load("LN5-Long", 2).unwrap();
    let rows = screen(turns::long(), design_options(Depth::TrueColor, 100), 100);
    let start = frame.row("\u{2713} edit").unwrap();
    let end = frame.row("\u{2717} $ cargo test").unwrap();
    let at = row_of(&rows, "\u{2713} edit");
    let real: String = rows[at..at + end - start].iter().map(|row| format!("{row}\n")).collect();
    // NOTE: the code starts at column 6, after the sign and its space.
    let code = |row: usize, col: usize| row > 1 && col >= 6;
    if let Err(problem) = check_rows_where(&frame, start..end, &real, Depth::TrueColor, code) {
        panic!("{problem}");
    }
    for (depth, number) in [(Depth::Ansi16, 1), (Depth::NoColor, 2)] {
        let frame = Frame::load("LN5-Depths", number).unwrap();
        let rows = screen(turns::long(), design_options(depth, 60), 60);
        for counts in ["+2 -3", "+6"] {
            let start = format!("\u{2713} edit crates/efr-daemon/src/turn.rs  {counts}");
            let at = frame.row(&start).unwrap();
            let real = format!("{}\n", rows[row_of(&rows, &start)]);
            assert_rows(&frame, at..=at, &real, depth);
        }
    }
}

/// An edit of a file under the home directory names it from `~` (D25).
#[test]
fn an_edit_under_the_home_names_its_path_from_the_tilde() {
    let path = "/home/user/.config/hypr/hyprland.conf";
    let edit = json!({ "path": path, "old_string": "a", "new_string": "b" });
    let mut end = changed(1, file_changes(vec![file(path, ChangeKind::Modified, 1, 0)], 0));
    if let Event::ToolCallCompleted { exit_code, .. } = &mut end {
        *exit_code = None;
    }
    let script = [Sent(0, turn_started()), Sent(10, started(1, "edit", edit, None)), Sent(20, end)];
    let rows = rows_of(&script, 100);
    assert_eq!(
        rows[row_of(&rows, "\u{2713} edit")],
        "  \u{2713} edit ~/.config/hypr/hyprland.conf  +1"
    );
}
