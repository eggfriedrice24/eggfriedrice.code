use efr_render::{ColourMode, RenderOptions, WidthMethod, display_width};
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{
    DiffFile, DiffForm, Op, PatchFile, count, file_diffs, files, layout, short_hunk, split_painted,
    summary, text, wrap_painted,
};
use crate::format::{Tone, call_text};
use crate::testing::readable;

/// A patch that updates two files, adds one, deletes one and moves one.
const PATCH: &str = "*** Begin Patch
*** Update File: src/a.rs
@@ fn main() {
-    old();
+    new();
+    more();
     done();
*** Update File: src/b.rs
@@
+use std::fmt;
*** Add File: notes.md
+# Notes
+
*** Delete File: old.rs
*** Update File: src/expr.rs
*** Move to: src/expression.rs
@@ pub fn parse
-    let a = 1;
+    let a = 2;
*** End of File
*** End Patch
";

fn file(path: &str, op: Op, added: u32, removed: u32) -> PatchFile {
    PatchFile { path: path.to_owned(), op, added, removed }
}

#[test]
fn the_text_comes_from_either_form_of_the_call() {
    assert_eq!(text(&json!("*** Begin Patch\n")), Some("*** Begin Patch\n"));
    assert_eq!(text(&json!({ "input": "*** Begin Patch\n" })), Some("*** Begin Patch\n"));
    assert_eq!(text(&json!({ "patch": "x" })), None);
    assert_eq!(text(&json!(7)), None);
}

#[test]
fn the_files_of_a_patch_with_their_counts_in_order() {
    assert_eq!(
        files(PATCH),
        [
            file("src/a.rs", Op::Update, 2, 1),
            file("src/b.rs", Op::Update, 1, 0),
            file("notes.md", Op::Add, 2, 0),
            file("old.rs", Op::Delete, 0, 0),
            file("src/expr.rs", Op::Move("src/expression.rs".to_owned()), 1, 1),
        ]
    );
    assert_eq!(
        summary(&files(PATCH)),
        "src/a.rs +2 -1, src/b.rs +1, new notes.md +2, delete old.rs, \
         move src/expr.rs \u{2192} src/expression.rs +1 -1"
    );
}

#[test]
fn a_patch_read_leniently_and_safely() {
    // Spaces around the markers, two updates of one file, and nothing after the end.
    let patch = "  *** Begin Patch\n *** Update File:  src/a.rs \n-a\n+b\n*** Update File: src/a.rs\n+c\n*** End Patch \n+ignored\n";
    assert_eq!(files(patch), [file("src/a.rs", Op::Update, 2, 1)]);
    // A patch without a file names none, and a path cannot drive the terminal.
    assert_eq!(summary(&files("not a patch")), "");
    let patch = "*** Begin Patch\n*** Add File: a\u{1b}[2Jb\n+x\n*** End Patch\n";
    assert_eq!(summary(&files(patch)), "new a\u{241b}[2Jb +1");
}

#[test]
fn an_apply_patch_call_is_named_by_its_files() {
    let freeform = json!(PATCH);
    let text = call_text("apply_patch", &freeform);
    assert_eq!(text.name, "apply_patch");
    assert_eq!(text.lines, [summary(&files(PATCH))]);
    // The function form reads the same.
    assert_eq!(call_text("apply_patch", &json!({ "input": PATCH })), text);
    let short = "*** Begin Patch\n*** Update File: src/a.rs\n-a\n+b\n+c\n*** Update File: src/b.rs\n+d\n*** End Patch\n";
    assert_eq!(call_text("apply_patch", &json!(short)).lines, ["src/a.rs +2 -1, src/b.rs +1"]);
    // A patch without a file shows the tool alone.
    let empty = call_text("apply_patch", &json!("*** Begin Patch\n"));
    assert_eq!(empty.name, "apply_patch");
    assert!(empty.lines.is_empty(), "{:?}", empty.lines);
}

/// A diff of a patch as the daemon sends it: the diffs of its files one after the
/// other, the second with a removed line `-- note` that looks like a header.
const DIFF: &str = "--- a/src/a.rs
+++ b/src/a.rs
@@ -1,3 +1,4 @@
 fn main() {
-    old();
+    new();
+    more();
     done();
--- a/schema.sql
+++ b/schema.sql
@@ -1,2 +1,2 @@
--- note
++++ b
 select 1;
--- /dev/null
+++ b/notes.md
@@ -0,0 +1,2 @@
+# Notes
+
--- a/old.rs
+++ /dev/null
@@ -1,1 +0,0 @@
-fn old() {}
--- a/src/expr.rs
+++ b/src/expression.rs
@@ -1,1 +1,1 @@
-    let a = 1;
+    let a = 2;
... 12 more lines
";

#[test]
fn a_diff_of_several_files_is_cut_into_one_per_file() {
    let diffs = file_diffs(DIFF);
    let kinds: Vec<DiffFile> = diffs.iter().map(|diff| diff.file.clone()).collect();
    assert_eq!(
        kinds,
        [
            DiffFile::Update("src/a.rs".to_owned()),
            DiffFile::Update("schema.sql".to_owned()),
            DiffFile::Add("notes.md".to_owned()),
            DiffFile::Delete("old.rs".to_owned()),
            DiffFile::Move { from: "src/expr.rs".to_owned(), to: "src/expression.rs".to_owned() },
        ]
    );
    // The lines that look like headers stay in their hunk.
    assert_eq!(diffs[1].parts.body, ["@@ -1,2 +1,2 @@", "--- note", "++++ b", " select 1;"]);
    // Each file keeps its own headers, and the daemon's cut belongs to the last.
    assert_eq!(diffs[0].parts.head, ["--- a/src/a.rs", "+++ b/src/a.rs"]);
    assert_eq!(diffs[4].parts.cut, 12);
    assert!(diffs[..4].iter().all(|diff| diff.parts.cut == 0));
    // The parts give the text back.
    let joined: String = diffs.iter().map(super::FileDiff::text).collect();
    assert_eq!(joined, DIFF);
}

#[test]
fn a_preview_marks_a_delete_and_a_move_before_their_diff() {
    let preview = "--- a/src/a.rs\n+++ b/src/a.rs\n@@ -1,1 +1,1 @@\n-a\n+b\ndelete old.rs\n--- a/old.rs\n+++ b/old.rs\n@@ -1,1 +0,0 @@\n-x\nmove a.rs -> b.rs\n--- a/a.rs\n+++ b/b.rs\ndelete empty.txt\n";
    let diffs = file_diffs(preview);
    let kinds: Vec<DiffFile> = diffs.iter().map(|diff| diff.file.clone()).collect();
    assert_eq!(
        kinds,
        [
            DiffFile::Update("src/a.rs".to_owned()),
            DiffFile::Delete("old.rs".to_owned()),
            DiffFile::Move { from: "a.rs".to_owned(), to: "b.rs".to_owned() },
            DiffFile::Delete("empty.txt".to_owned()),
        ]
    );
    // The mark is not a line of the diff.
    assert_eq!(diffs[1].parts.head, ["--- a/old.rs", "+++ b/old.rs"]);
    assert!(diffs[3].parts.body.is_empty() && diffs[3].parts.head.is_empty());
    // A move without a change has its headers and no lines.
    assert_eq!(diffs[2].parts.head, ["--- a/a.rs", "+++ b/b.rs"]);
    assert!(diffs[2].parts.body.is_empty());
    let outside = file_diffs("--- /dev/null\n+++ b//tmp/notes.txt\n@@ -0,0 +1 @@\n+x\n");
    assert_eq!(
        outside[0].file,
        DiffFile::Add("/tmp/notes.txt".to_owned()),
        "an absolute path stays"
    );
    let renamed =
        file_diffs("--- a/x.rs\n+++ b/y.rs\n--- a/z.rs\n+++ b/z.rs\n@@ -1 +1 @@\n-a\n+b\n");
    assert_eq!(renamed[0].file, DiffFile::Move { from: "x.rs".to_owned(), to: "y.rs".to_owned() });
    assert_eq!(renamed[1].file, DiffFile::Update("z.rs".to_owned()));
}

#[test]
fn a_diff_of_one_file_is_one_item() {
    assert_eq!(file_diffs("@@ -1 +1 @@\n-a\n+b\n").len(), 1);
    assert_eq!(
        file_diffs("diff --git a/x b/x\nindex 1..2\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n").len(),
        1
    );
    assert!(file_diffs("").is_empty());
    // A hunk without counts ends at the headers of the next file.
    let loose = "--- a/x\n+++ b/x\n@@\n-a\n+b\n--- a/y\n+++ b/y\n@@\n+c\n";
    assert_eq!(file_diffs(loose).len(), 2);
}

#[test]
fn the_heading_of_a_file_marks_a_delete_and_a_move_in_a_question() {
    let delete = DiffFile::Delete("old.rs".to_owned());
    assert_eq!(delete.heading(true), [("delete old.rs".to_owned(), Tone::Attention)]);
    assert_eq!(
        delete.heading(false),
        [("deleted ".to_owned(), Tone::Dim), ("old.rs".to_owned(), Tone::Code)]
    );
    let moved = DiffFile::Move { from: "a.rs".to_owned(), to: "b.rs".to_owned() };
    assert_eq!(moved.heading(true), [("move a.rs \u{2192} b.rs".to_owned(), Tone::Attention)]);
    assert_eq!(moved.path(), Some("b.rs"));
    let added = DiffFile::Add("n.md".to_owned());
    assert_eq!(
        added.heading(true),
        [("new ".to_owned(), Tone::Dim), ("n.md".to_owned(), Tone::Plain)]
    );
    assert!(DiffFile::Unknown.heading(true).is_empty());
}

#[test]
fn a_short_diff_shows_every_row_and_counts_what_the_daemon_cut() {
    let diffs = file_diffs(DIFF);
    let options = RenderOptions::new(40).with_colour(ColourMode::None).with_terminal(false);
    // NOTE: a first hunk with no function context has no row (TM-Diffs 1).
    let first = layout(&diffs[0].parts, None, "  ", DiffForm::Cut, &options);
    assert_eq!(
        first,
        "    fn main() {\n  -     old();\n  +     new();\n  +     more();\n        done();\n"
    );
    // No hint of `efr diff` (D17).
    let last = layout(&diffs[4].parts, None, "  ", DiffForm::Cut, &options);
    assert!(
        last.ends_with("  +     let a = 2;\n  \u{2026} 12 more lines\n"),
        "{}",
        readable(&last)
    );
}

/// D20: 4 changed lines and `… n more lines` only when the cut saves 2 rows or more,
/// so with 5 and 6 changed lines every row shows; n counts the rows left out.
#[test]
fn a_diff_shows_4_changed_lines_only_when_the_cut_saves_2_rows() {
    let options = RenderOptions::new(60).with_colour(ColourMode::None).with_terminal(false);
    let diff_of = |changed: usize| {
        let mut diff = "@@ -1,1 +1,13 @@ fn steer() {\n     keep();\n".to_owned();
        for n in 1..=changed {
            diff.push_str(&format!("+    step({n});\n"));
        }
        diff
    };
    for (changed, more) in [(5, None), (6, None), (7, Some(3)), (12, Some(8))] {
        let diff = diff_of(changed);
        let parts = crate::format::changes::diff_parts(&diff);
        let out = layout(&parts, Some("src/turn.rs"), "  ", DiffForm::Cut, &options);
        let rows: Vec<&str> = out.lines().collect();
        match more {
            None => {
                assert_eq!(rows.len(), changed + 2, "{changed}: {out}");
                assert!(!out.contains('\u{2026}'), "{changed}: {out}");
            }
            Some(more) => {
                // The hunk, the line that stays and 4 changed lines, then the count.
                assert_eq!(rows.len(), 7, "{changed}: {out}");
                assert_eq!(rows[5], "  +     step(4);", "{changed}");
                assert_eq!(rows[6], format!("  \u{2026} {more} more lines"), "{changed}");
            }
        }
    }
}

#[test]
fn a_row_of_a_diff_is_its_sign_a_space_and_its_text() {
    let options = RenderOptions::new(40).with_colour(ColourMode::None).with_terminal(false);
    let diff = "@@ -88,4 +88,5 @@ impl Turn {\n     keep();\n-    old();\n+    new();\n+\n";
    let parts = crate::format::changes::diff_parts(diff);
    assert_eq!(
        layout(&parts, Some("src/turn.rs"), "  ", DiffForm::Cut, &options),
        "  @@ 88 impl Turn\n        keep();\n  -     old();\n  +     new();\n  +\n"
    );
    // A new file starts at its first line: its hunk says nothing.
    let new =
        crate::format::changes::diff_parts("--- /dev/null\n+++ b/n.md\n@@ -0,0 +1,1 @@\n+# N\n");
    assert_eq!(layout(&new, None, "  ", DiffForm::Cut, &options), "  + # N\n");
    assert_eq!(count(diff), (2, 1));
}

#[test]
fn the_hunk_header_is_short() {
    let glyphs = &efr_render::Glyphs::UNICODE;
    assert_eq!(short_hunk("@@ -88,7 +88,11 @@ impl Turn {", glyphs), "@@ 88 impl Turn");
    assert_eq!(
        short_hunk("@@ -140,1 +140,1 @@ fn judge(line: &str) {", glyphs),
        "@@ 140 fn judge(line: &str)"
    );
    assert_eq!(short_hunk("@@ -1 +1 @@", glyphs), "@@ 1");
    assert_eq!(short_hunk("@@ not a header", glyphs), "@@ not a header");
}

/// The spec row "Diffs" (D22, D23): on a terminal a row of a diff wider than the room of
/// the lane is one row, cut there with `…` at a character, with no `↩` and no erase to
/// the edge: its tint ends 1 column after its text. Off a terminal it is whole.
#[test]
fn a_wide_row_of_a_diff_is_cut_with_its_tint_under_its_text() {
    let mut palette = efr_render::Palette::new();
    palette.set(efr_render::Role::DiffAddBg, efr_render::Colour::Rgb(25, 44, 23));
    palette.set(efr_render::Role::DiffRemoveBg, efr_render::Colour::Rgb(57, 29, 30));
    // The options of the lane of a window of 32 columns: a row of work has 29 columns.
    let options = RenderOptions::new(30).with_colour(ColourMode::TrueColor).with_palette(palette);
    let line = "+        while let Ok(msg) = self.rx.try_recv() {";
    let diff = format!("@@ -1,1 +1,1 @@\n{line}\n");
    let parts = crate::format::changes::diff_parts(&diff);
    let out = layout(&parts, Some("src/turn.rs"), "  ", DiffForm::Cut, &options);
    assert!(!out.contains("\x1b[K"), "{}", readable(&out));
    assert!(!out.contains('\u{21a9}'), "{}", readable(&out));
    assert_eq!(out.matches('\n').count(), 1, "{}", readable(&out));
    let tint = "\x1b[48;2;25;44;23m";
    assert!(out.starts_with(&format!("{tint}  ")), "{}", readable(&out));
    assert!(out.ends_with("\u{2026} \x1b[0m\n"), "{}", readable(&out));
    let shown = crate::testing::bare(&out);
    assert_eq!(display_width(shown.trim_end(), WidthMethod::CodePoint), 29, "{shown:?}");
    let piped = options.clone().with_terminal(false);
    let whole =
        crate::testing::bare(&layout(&parts, Some("src/turn.rs"), "  ", DiffForm::Cut, &piped));
    assert!(whole.contains("try_recv() {"), "{whole}");
    // The sign splits from the paint after it.
    let painted = split_painted("\x1b[33mabcdef\x1b[0mgh", 4, 4, WidthMethod::CodePoint);
    assert_eq!(painted, ["\x1b[33mabcd\x1b[0m", "\x1b[33mef\x1b[0mgh"]);
    assert_eq!(display_width(&painted[0], WidthMethod::CodePoint), 4);
}

/// The full form (D13, section 7 of the r016 plan): every changed line shows, and on a
/// terminal a wide row wraps at a word with its tint, the next rows under the code
/// after the sign and its space.
#[test]
fn a_whole_diff_shows_every_line_and_wraps_a_wide_row_under_its_code() {
    let mut palette = efr_render::Palette::new();
    palette.set(efr_render::Role::DiffAddBg, efr_render::Colour::Rgb(25, 44, 23));
    palette.set(efr_render::Role::DiffRemoveBg, efr_render::Colour::Rgb(57, 29, 30));
    let options = RenderOptions::new(30).with_colour(ColourMode::TrueColor).with_palette(palette);
    let mut diff = "@@ -1,1 +1,13 @@\n".to_owned();
    for n in 1..=12 {
        diff.push_str(&format!("+step({n});\n"));
    }
    diff.push_str("+let first = self.rx.try_recv() and more;\n");
    let parts = crate::format::changes::diff_parts(&diff);
    let out = layout(&parts, Some("src/turn.rs"), "  ", DiffForm::Whole, &options);
    let shown = crate::testing::bare(&out);
    let rows: Vec<&str> = shown.lines().map(str::trim_end).collect();
    assert!(!shown.contains('\u{2026}'), "{shown}");
    assert!(rows.contains(&"  + step(12);"), "{shown}");
    let wide = rows.iter().position(|row| row.starts_with("  + let first")).expect("the wide row");
    assert_eq!(
        rows[wide..],
        ["  + let first =", "    self.rx.try_recv() and", "    more;"],
        "{shown}"
    );
    // Each row of the wrap keeps the tint of its line.
    let tint = "\x1b[48;2;25;44;23m";
    let painted: Vec<&str> = out.lines().collect();
    let at = painted.len() - 3;
    for row in &painted[at..] {
        assert!(row.contains(tint), "{}", readable(row));
    }
}

#[test]
fn a_painted_row_wraps_at_a_word_and_keeps_its_paint() {
    let rows = wrap_painted("\x1b[33mabc def\x1b[0m ghi", 7, 2, WidthMethod::CodePoint);
    let shown: Vec<String> = rows.iter().map(|row| crate::testing::bare(row)).collect();
    assert_eq!(shown, ["abc def", "ghi"]);
    assert!(rows[0].starts_with("\x1b[33m"), "{rows:?}");
    // A row that fits stays as it is.
    assert_eq!(
        wrap_painted("\x1b[33mabc\x1b[0m", 7, 2, WidthMethod::CodePoint),
        ["\x1b[33mabc\x1b[0m"]
    );
}
