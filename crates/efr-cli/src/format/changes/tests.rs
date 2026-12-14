use efr_config::DiffGroups;
use efr_protocol::{ChangeKind, FileChange, FileChanges};
use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::{
    DiffParts, TurnFiles, UndoHint, call_fact, cut_fact, diff_parts, more_lines, short_path, stat,
    turn_line, turn_row,
};
use crate::format::{Painted, Tone};
use crate::testing::readable;

fn file(path: &str, kind: ChangeKind, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

/// The hint of a row that plain undo reverts whole, when `hint` holds.
fn all(hint: bool) -> Option<UndoHint> {
    hint.then_some(UndoHint::All)
}

fn changes(files: Vec<FileChange>, more: u32) -> FileChanges {
    let added = files.iter().map(|file| file.added).sum();
    let removed = files.iter().map(|file| file.removed).sum();
    FileChanges { files, more, added, removed }
}

/// No groups of `[diff.groups]`: the built-in groups only.
fn no_groups() -> DiffGroups {
    DiffGroups::default()
}

fn text(pieces: &[(String, Tone)]) -> String {
    pieces.iter().map(|(text, _)| text.as_str()).collect()
}

/// The options of a terminal 80 columns wide.
fn options() -> RenderOptions {
    RenderOptions::new(80)
}

/// The spec row "A call that changed something": `new ~/.config/imv/config +6`,
/// `deleted 14 files`, `changed Cargo.toml +1 · Cargo.lock +18` (`write-fact`,
/// `delete-fact`, `short-fact`). A file of the project shows its base name; a file
/// outside it shows its whole path, `~` for the home directory.
#[test]
fn the_fact_of_a_call_names_two_files_of_a_kind_and_counts_more() {
    let home = changes(vec![file("~/.config/imv/config", ChangeKind::Added, 6, 0)], 0);
    assert_eq!(text(&call_fact(&home, &options())), "new ~/.config/imv/config +6");
    let outside = changes(
        vec![
            file("/etc/hosts", ChangeKind::Modified, 1, 0),
            file("$SCRATCH/notes.md", ChangeKind::Modified, 2, 0),
        ],
        0,
    );
    assert_eq!(
        text(&call_fact(&outside, &options())),
        "changed /etc/hosts +1 \u{b7} $SCRATCH/notes.md +2"
    );
    let old: Vec<FileChange> = (1..=14)
        .map(|n| file(&format!("tests/fixtures/old/{n}.json"), ChangeKind::Deleted, 0, 9))
        .collect();
    assert_eq!(text(&call_fact(&changes(old, 0), &options())), "deleted 14 files");
    let cargo = changes(
        vec![
            file("crates/efr-store/Cargo.toml", ChangeKind::Modified, 1, 0),
            file("Cargo.lock", ChangeKind::Modified, 18, 0),
        ],
        0,
    );
    assert_eq!(text(&call_fact(&cargo, &options())), "changed Cargo.toml +1 \u{b7} Cargo.lock +18");
    let mixed = changes(
        vec![
            file("src/a.rs", ChangeKind::Modified, 3, 1),
            file("old.rs", ChangeKind::Deleted, 0, 40),
            file("notes.md", ChangeKind::Added, 12, 0),
            file("src/b.rs", ChangeKind::Modified, 1, 0),
            file("src/c.rs", ChangeKind::Modified, 1, 0),
        ],
        2,
    );
    assert_eq!(
        text(&call_fact(&mixed, &options())),
        "changed 3 files \u{b7} deleted old.rs -40 \u{b7} new notes.md +12 (+2 more)"
    );
}

/// D21 of plan r017 slice 2 (LN7-Calls 5): when every listed file has one kind, the
/// fact counts them all, also the files that efrd does not list, with the thousands
/// apart, and all of it is muted. A fact of mixed kinds keeps `(+N more)`, its
/// thousands apart too.
#[test]
fn a_fact_of_one_kind_counts_every_file_and_groups_the_thousands() {
    let deleted = |count: u32| -> Vec<FileChange> {
        (1..=count).map(|n| file(&format!("~/.cache/yay/{n}"), ChangeKind::Deleted, 0, 0)).collect()
    };
    let yay = FileChanges::from_files(deleted(1_812));
    assert_eq!(yay.more, 1_762);
    let fact = call_fact(&yay, &options());
    assert_eq!(fact, [("deleted 1 812 files".to_owned(), Tone::Dim)]);
    let fourteen = call_fact(&changes(deleted(14), 0), &options());
    assert_eq!(fourteen, [("deleted 14 files".to_owned(), Tone::Dim)]);
    // Two files of one kind keep their names.
    let two = call_fact(&changes(deleted(2), 0), &options());
    assert_eq!(text(&two), "deleted ~/.cache/yay/1 \u{b7} ~/.cache/yay/2");
    let mut mixed = deleted(49);
    mixed.push(file("notes.md", ChangeKind::Added, 12, 0));
    assert_eq!(
        text(&call_fact(&changes(mixed, 1_200), &options())),
        "deleted 49 files \u{b7} new notes.md +12 (+1 200 more)"
    );
}

/// A fact that does not fit is cut by whole items, so that no file loses its counts:
/// `changed Cargo.toml +1 …`. A first item that does not fit gets the cut of a row.
#[test]
fn a_fact_that_does_not_fit_is_cut_by_whole_items() {
    let cargo = changes(
        vec![
            file("crates/efr-store/Cargo.toml", ChangeKind::Modified, 1, 0),
            file("Cargo.lock", ChangeKind::Modified, 18, 0),
        ],
        0,
    );
    let fact = call_fact(&cargo, &options());
    assert_eq!(
        text(&cut_fact(&fact, 40, &options())),
        "changed Cargo.toml +1 \u{b7} Cargo.lock +18"
    );
    for room in [23, 30, 37] {
        assert_eq!(
            text(&cut_fact(&fact, room, &options())),
            "changed Cargo.toml +1 \u{2026}",
            "{room}"
        );
    }
    assert_eq!(cut_fact(&fact, 23, &options()).last(), Some(&(" \u{2026}".to_owned(), Tone::Dim)));
    assert_eq!(text(&cut_fact(&fact, 12, &options())), "changed Car\u{2026}");
}

/// A first item with a long path outside the project that does not fit has the path
/// cut in its middle, the file name and the counts whole (`imv-60`); ` …` follows when
/// more items stand after it. When not even the file name fits, the cut of a row.
#[test]
fn a_long_path_of_a_fact_is_cut_in_its_middle() {
    let desktop = file("~/.local/share/applications/imv.desktop", ChangeKind::Added, 6, 0);
    let one = call_fact(&changes(vec![desktop.clone()], 0), &options());
    assert_eq!(text(&one), "new ~/.local/share/applications/imv.desktop +6");
    assert_eq!(text(&cut_fact(&one, 40, &options())), "new ~/\u{2026}/applications/imv.desktop +6");
    assert_eq!(text(&cut_fact(&one, 27, &options())), "new ~/\u{2026}/imv.desktop +6");
    let cut = cut_fact(&one, 27, &options());
    assert_eq!(cut[1], (" ~/\u{2026}/imv.desktop".to_owned(), Tone::Text));
    assert_eq!(cut.last(), Some(&("+6".to_owned(), Tone::Success)));
    assert_eq!(text(&cut_fact(&one, 9, &options())), "new ~/.l\u{2026}");
    let two = call_fact(
        &changes(vec![desktop, file("~/.config/imv/config", ChangeKind::Added, 2, 0)], 0),
        &options(),
    );
    assert_eq!(text(&cut_fact(&two, 30, &options())), "new ~/\u{2026}/imv.desktop +6 \u{2026}");
}

#[test]
fn a_rename_names_both_sides_and_an_uncounted_or_binary_file_has_no_counts() {
    let mut renamed = file("src/new.rs", ChangeKind::Renamed, 1, 1);
    renamed.from = Some("src/old.rs".to_owned());
    let mut logo = file("logo.png", ChangeKind::Modified, 0, 0);
    logo.binary = true;
    let mut rc = file("~/.zshrc", ChangeKind::Modified, 4, 1);
    rc.uncounted = true;
    let changes = changes(vec![renamed, logo, rc], 0);
    assert_eq!(
        text(&call_fact(&changes, &options())),
        "renamed old.rs \u{2192} new.rs +1 -1 \u{b7} changed logo.png \u{b7} ~/.zshrc"
    );
}

/// LN5-Imv: the word and ` · ` muted, a name in `text`, the counts in colour.
#[test]
fn the_fact_mutes_its_words_and_paints_its_counts() {
    let changes = changes(
        vec![file("a.rs", ChangeKind::Modified, 3, 1), file("b.rs", ChangeKind::Modified, 1, 0)],
        0,
    );
    let fact = call_fact(&changes, &options());
    assert_eq!(fact[0], ("changed".to_owned(), Tone::Dim));
    assert_eq!(fact[1], (" a.rs".to_owned(), Tone::Text));
    assert!(fact.contains(&("+3".to_owned(), Tone::Success)), "{fact:?}");
    assert!(fact.contains(&("-1".to_owned(), Tone::Failure)), "{fact:?}");
    assert!(fact.contains(&(" \u{b7} ".to_owned(), Tone::Dim)), "{fact:?}");
}

#[test]
fn a_path_cannot_drive_the_terminal() {
    let changes = changes(vec![file("a\x1b[2Jb.rs", ChangeKind::Added, 1, 0)], 0);
    assert_eq!(text(&call_fact(&changes, &options())), "new a\u{241b}[2Jb.rs +1");
}

#[test]
fn nothing_changed_gives_no_fact_and_no_line() {
    let none = FileChanges::default();
    assert!(call_fact(&none, &options()).is_empty());
    assert!(turn_line(&none, &options()).is_empty());
    // Only files that the list left out still count.
    let left_out = FileChanges { more: 3, ..FileChanges::default() };
    assert_eq!(text(&call_fact(&left_out, &options())), "3 files changed");
    assert_eq!(text(&turn_line(&left_out, &options())), "3 files changed");
}

#[test]
fn the_line_of_a_turn_counts_files_and_lines_and_names_three() {
    let three = changes(
        vec![
            file("crates/efr-daemon/src/turn.rs", ChangeKind::Modified, 20, 7),
            file("crates/efr-daemon/tests/steer.rs", ChangeKind::Added, 4, 0),
            file("CHANGELOG.md", ChangeKind::Deleted, 0, 0),
        ],
        0,
    );
    let line = turn_line(&three, &options());
    assert_eq!(
        text(&line),
        "3 files changed  +24 -7  crates/efr-daemon/src/turn.rs, tests/steer.rs, CHANGELOG.md"
    );
    assert_eq!(line[0], ("3 files changed".to_owned(), Tone::Text));
    assert_eq!(line.last().map(|piece| piece.1), Some(Tone::Dim));
    let one = changes(vec![file("a.rs", ChangeKind::Modified, 5, 0)], 0);
    assert_eq!(text(&turn_line(&one, &options())), "1 file changed  +5  a.rs");
    // More than three: the rest are counted (TM-LongTurn 3).
    let four = changes(
        vec![
            file("crates/efr-store/src/sqlite.rs", ChangeKind::Added, 142, 0),
            file("crates/efr-store/src/lib.rs", ChangeKind::Modified, 3, 1),
            file("crates/efr-store/Cargo.toml", ChangeKind::Modified, 1, 0),
            file("Cargo.lock", ChangeKind::Modified, 1, 2),
        ],
        0,
    );
    assert_eq!(
        text(&turn_line(&four, &options())),
        "4 files changed  +147 -3  crates/efr-store/src/sqlite.rs, lib.rs, Cargo.toml (+1 more)"
    );
}

/// The changes row of `imv-100` and `imv-60`: base names of the files of the project
/// and the `~` path of a file at home, in the order of the calls, the hint of `efr
/// undo` when a shell call changed a file, and no names when the row does not fit.
#[test]
fn the_changes_row_names_files_in_the_order_of_the_calls() {
    let files = changes(
        vec![
            file("config/mimeapps.list", ChangeKind::Modified, 4, 2),
            file("packages/desktop.txt", ChangeKind::Modified, 1, 0),
            file("~/.local/share/applications/imv.desktop", ChangeKind::Added, 6, 0),
        ],
        0,
    );
    // The first call changes desktop.txt; the second changes mimeapps.list and
    // desktop.txt again, which keeps the place of its first call.
    let mut order = TurnFiles::default();
    order.add(&changes(vec![file("packages/desktop.txt", ChangeKind::Modified, 1, 0)], 0), false);
    let second = vec![
        file("config/mimeapps.list", ChangeKind::Modified, 4, 2),
        file("packages/desktop.txt", ChangeKind::Modified, 1, 0),
    ];
    order.add(&changes(second, 0), false);
    // A call that changed no file is no shell call that changed one.
    order.add(&FileChanges::default(), true);
    assert!(!order.shell_changed());
    assert_eq!(order.place("packages/desktop.txt"), 0);
    let row = |hint: bool, room| text(&turn_row(&files, &order, all(hint), room, &options()));
    // A file outside the project shows its whole path, cut in its middle when the row
    // does not fit, its file name whole.
    assert_eq!(
        row(true, 120),
        "3 files changed  +11 -2  desktop.txt, mimeapps.list, \
         ~/.local/share/applications/imv.desktop \u{b7} efr undo reverts them"
    );
    assert_eq!(
        row(true, 98),
        "3 files changed  +11 -2  desktop.txt, mimeapps.list, ~/\u{2026}/imv.desktop \u{b7} efr \
         undo reverts them"
    );
    assert_eq!(
        row(true, 105),
        "3 files changed  +11 -2  desktop.txt, mimeapps.list, ~/\u{2026}/applications/imv.desktop \
         \u{b7} efr undo reverts them"
    );
    assert_eq!(
        row(false, 98),
        "3 files changed  +11 -2  desktop.txt, mimeapps.list, ~/.local/share/applications/imv.desktop"
    );
    // The row does not fit 58 even with the cut path: the names go, the hint stays.
    assert_eq!(row(true, 58), "3 files changed  +11 -2 \u{b7} efr undo reverts them");
    // One file shows its path; the rest of a long list is counted.
    let one = changes(vec![file("src/a.rs", ChangeKind::Modified, 5, 0)], 0);
    assert_eq!(
        text(&turn_row(&one, &TurnFiles::default(), all(true), 98, &options())),
        "1 file changed  +5  src/a.rs \u{b7} efr undo reverts it"
    );
    let more = FileChanges { more: 4, ..changes(vec![file("a/x.rs", ChangeKind::Added, 1, 0)], 0) };
    assert_eq!(
        text(&turn_row(&more, &TurnFiles::default(), None, 98, &options())),
        "5 files changed  +1  x.rs (+4 more)"
    );
    assert!(
        turn_row(&FileChanges::default(), &TurnFiles::default(), all(true), 98, &options())
            .is_empty()
    );
    // A shell call that changed a file sets the hint.
    let mut shell = TurnFiles::default();
    shell.add(&one, true);
    assert!(shell.shell_changed());
}

/// The changes row at a narrow width (plan r017 slice 2, R2; LN8-Ends 2 at 60): when not
/// all names fit, the first names that fit stay and ` (+N)` counts every file with no
/// name; the names go only when not even the first one fits so. ` (+N more)` stays for a
/// row whose three names all fit.
#[test]
fn the_changes_row_keeps_the_first_names_that_fit() {
    let three = vec![
        file("src/main.rs", ChangeKind::Modified, 4, 1),
        file("src/lib.rs", ChangeKind::Modified, 3, 1),
        file("notes.txt", ChangeKind::Modified, 2, 0),
    ];
    let mut order = TurnFiles::default();
    for one in &three {
        order.add(&changes(vec![one.clone()], 0), false);
    }
    let files = changes(three, 0);
    let row = |files: &FileChanges, room| text(&turn_row(files, &order, None, room, &options()));
    assert_eq!(row(&files, 98), "3 files changed  +9 -2  main.rs, lib.rs, notes.txt");
    assert_eq!(row(&files, 45), "3 files changed  +9 -2  main.rs, lib.rs (+1)");
    assert_eq!(row(&files, 40), "3 files changed  +9 -2  main.rs (+2)");
    assert_eq!(row(&files, 35), "3 files changed  +9 -2");
    let five = FileChanges { more: 2, ..files.clone() };
    assert_eq!(row(&five, 98), "5 files changed  +9 -2  main.rs, lib.rs, notes.txt (+2 more)");
    assert_eq!(row(&five, 50), "5 files changed  +9 -2  main.rs, lib.rs (+3)");
}

#[test]
fn a_later_path_drops_the_directories_it_shares_with_the_first() {
    assert_eq!(short_path("crates/a/tests/steer.rs", "crates/a/src/turn.rs"), "tests/steer.rs");
    assert_eq!(short_path("crates/a/src/lib.rs", "crates/a/src/turn.rs"), "lib.rs");
    assert_eq!(short_path("CHANGELOG.md", "crates/a/src/turn.rs"), "CHANGELOG.md");
    // A shared start of a name is no shared directory.
    assert_eq!(short_path("crates/ab/x.rs", "crates/a/y.rs"), "ab/x.rs");
}

#[test]
fn a_diff_splits_into_its_headers_its_lines_and_the_cut() {
    let diff = "diff --git a/a.rs b/a.rs\nindex 1..2 100644\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-old\n+new\n... 120 more lines\n";
    assert_eq!(
        diff_parts(diff),
        DiffParts {
            head: vec!["diff --git a/a.rs b/a.rs", "index 1..2 100644", "--- a/a.rs", "+++ b/a.rs"],
            body: vec!["@@ -1 +1 @@", "-old", "+new"],
            cut: 120,
        }
    );
    // Without headers, and with a line before the first hunk that is not one, nothing
    // is a header.
    assert_eq!(diff_parts("@@ -1 +1 @@\n-a\n+b\n").head, Vec::<&str>::new());
    let odd = diff_parts("note\n--- a/a.rs\n@@ -1 +1 @@\n");
    assert_eq!((odd.head.len(), odd.body.len()), (0, 3));
    // A line of the diff that only looks like the cut stays a line.
    assert_eq!(diff_parts("+... 3 more lines\n").cut, 0);
    assert_eq!(more_lines(1, &efr_render::Glyphs::UNICODE), "\u{2026} 1 more line");
}

#[test]
fn the_stat_lists_each_file_with_its_counts() {
    let mut renamed = file("src/new.rs", ChangeKind::Renamed, 0, 0);
    renamed.from = Some("src/old.rs".to_owned());
    let mut logo = file("logo.png", ChangeKind::Added, 0, 0);
    logo.binary = true;
    let changes = changes(
        vec![
            file("src/a.rs", ChangeKind::Modified, 3, 1),
            renamed,
            logo,
            file("~/notes/old.md", ChangeKind::Deleted, 0, 12),
        ],
        2,
    );
    let mut shown = Vec::new();
    for (name, options) in [
        ("colour", RenderOptions::new(80)),
        ("NO_COLOR", RenderOptions::new(80).with_colour(ColourMode::None)),
        ("not a terminal", RenderOptions::new(80).with_terminal(false)),
    ] {
        shown.push(format!("=== {name}\n{}", readable(&stat(&changes, &no_groups(), &options))));
    }
    insta::assert_snapshot!(shown.join("\n"));
}

/// [`super::undo_line`] at 80 columns with no limit of room.
fn undo_line(changes: Option<&FileChanges>, info: &efr_protocol::TurnUndoInfo) -> Vec<Painted> {
    undo_line_in(changes, info, usize::MAX)
}

/// [`super::undo_line`] with its hint, at 80 columns, in `room` columns.
fn undo_line_in(
    changes: Option<&FileChanges>,
    info: &efr_protocol::TurnUndoInfo,
    room: usize,
) -> Vec<Painted> {
    super::undo_line(changes, info, all(true), room, &options())
}

fn undo(roots: &[(&str, u32)], home_files: u32) -> efr_protocol::TurnUndoInfo {
    efr_protocol::TurnUndoInfo {
        undoable: true,
        roots: roots
            .iter()
            .map(|(shown, files)| efr_protocol::RootFiles::new(*shown, *files))
            .collect(),
        home_files,
        not_covered: Vec::new(),
        not_covered_more: 0,
        other_files: None,
        forced: None,
    }
}

#[test]
fn the_undo_line_names_the_roots_and_the_home_files() {
    let two = changes(
        vec![file("a.rs", ChangeKind::Modified, 1, 0), file("b.rs", ChangeKind::Added, 0, 0)],
        0,
    );
    let line = |changes: Option<&FileChanges>, info| text(&undo_line(changes, &info));
    assert_eq!(
        line(Some(&two), undo(&[("a", 1), ("b", 1)], 3)),
        "changed 2 files  +1  in a, b and 3 in ~ \u{b7} efr undo reverts this turn"
    );
    assert_eq!(
        line(Some(&two), undo(&[("a", 2), ("empty", 0)], 0)),
        "changed 2 files  +1  in a \u{b7} efr undo reverts this turn"
    );
    assert_eq!(line(None, undo(&[], 0)), "", "nothing changed");
    let off = efr_protocol::TurnUndoInfo { undoable: false, ..undo(&[("a", 1)], 1) };
    assert_eq!(line(Some(&two), off), "", "undo cannot take it back now");
    // TM-Endings 17: the count in text, the counts in colour, the rest muted.
    let four = changes(vec![file("a.rs", ChangeKind::Modified, 12, 3)], 3);
    let pieces = undo_line(Some(&four), &undo(&[("app", 4)], 2));
    assert_eq!(pieces[0], ("changed 4 files".to_owned(), Tone::Text));
    assert_eq!(
        pieces.last(),
        Some(&("in app and 2 in ~ \u{b7} efr undo reverts this turn".to_owned(), Tone::Dim))
    );
}

#[test]
fn the_undo_line_counts_a_file_outside_the_roots_once() {
    let line = |changes: Option<&FileChanges>, info| text(&undo_line(changes, &info));
    let both = changes(
        vec![file("a.rs", ChangeKind::Modified, 1, 0), file("~/notes.md", ChangeKind::Added, 6, 0)],
        0,
    );
    assert_eq!(
        line(Some(&both), undo(&[("app", 1)], 1)),
        "changed 1 file  +7  in app and 1 in ~ \u{b7} efr undo reverts this turn"
    );
    let home = changes(vec![file("~/notes.md", ChangeKind::Added, 6, 0)], 0);
    assert_eq!(
        line(Some(&home), undo(&[], 1)),
        "changed 1 file  in ~ \u{b7} efr undo reverts this turn"
    );
}

/// LN8-Refusals 3: the undo line keeps its place while it fits, and loses it at 60
/// columns (the room of the lane is 58).
#[test]
fn the_undo_line_leaves_out_its_place_when_it_does_not_fit() {
    let mut files: Vec<FileChange> =
        (0..212).map(|n| file(&format!("dist/{n}.js"), ChangeKind::Deleted, 0, 0)).collect();
    files.push(file("package.json", ChangeKind::Modified, 2, 1));
    let changed = changes(files, 0);
    let line = |room| text(&undo_line_in(Some(&changed), &undo(&[("app", 213)], 0), room));
    assert_eq!(line(98), "changed 213 files  +2 -1  in app \u{b7} efr undo reverts this turn");
    assert_eq!(line(58), "changed 213 files  +2 -1  efr undo reverts this turn");
}

#[test]
fn the_row_of_another_programs_files_names_the_first_while_it_fits() {
    let others = |files| efr_protocol::OtherFiles { files, first: "docs/shot.png".to_owned() };
    let row = |files, room| super::other_files_row(&others(files), room, &options());
    assert_eq!(
        row(1, 80),
        "1 file changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves it"
    );
    assert_eq!(
        row(2, 80),
        "2 files changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves them"
    );
    assert_eq!(row(1, 60), "1 file changed by another program \u{b7} efr undo leaves it");
    let hostile = efr_protocol::OtherFiles { files: 1, first: "a\u{1b}[2J".to_owned() };
    let row = super::other_files_row(&hostile, 80, &options());
    assert!(row.contains("a\u{241b}[2J"), "{row}");
}

fn forced(count: u32, first: &str, plain: u32) -> efr_protocol::ForcedFiles {
    efr_protocol::ForcedFiles { count, first: first.to_owned(), plain }
}

/// LN8-Ends 1 and 2 (B) and T3 of plan r017 slice 2: the `--force` row names the count
/// and the first path when plain undo reverts the other entries, and loses the path,
/// then the words after `--force`, when it does not fit.
#[test]
fn the_force_row_names_the_paths_that_only_a_forced_undo_reverts() {
    let row = |forced, room| super::forced_row(&forced, room, &options());
    assert_eq!(row(forced(0, "", 3), 98), None);
    assert_eq!(
        row(forced(1, "notes.txt", 0), 98).as_deref(),
        Some("also changed by another program \u{b7} efr undo --force reverts it")
    );
    assert_eq!(
        row(forced(1, "notes.txt", 0), 58).as_deref(),
        Some("also changed by another program \u{b7} efr undo --force")
    );
    assert_eq!(
        row(forced(2, "notes.txt", 0), 98).as_deref(),
        Some("also changed by another program \u{b7} efr undo --force reverts them")
    );
    assert_eq!(
        row(forced(1, "notes.txt", 2), 98).as_deref(),
        Some(
            "1 also changed by another program \u{b7} notes.txt \u{b7} efr undo --force reverts it"
        )
    );
    assert_eq!(
        row(forced(2, "src/lib.rs", 1), 98).as_deref(),
        Some(
            "2 also changed by another program \u{b7} src/lib.rs \u{b7} efr undo --force reverts \
             them"
        )
    );
    assert_eq!(
        row(forced(1, "notes.txt", 2), 58).as_deref(),
        Some("1 also changed by another program \u{b7} efr undo --force")
    );
    let hostile = super::forced_row(&forced(1, "a\u{1b}[2J", 1), 98, &options());
    assert!(hostile.is_some_and(|row| row.contains("a\u{241b}[2J")));
}

/// Decision D10: with no entry that needs `--force` the hint of the changes row needs a
/// shell call; with some, it counts the others for every kind of call; with all, it goes.
/// The line of `efr undo` follows the same rule.
#[test]
fn the_undo_hint_counts_what_plain_undo_reverts() {
    let mut order = TurnFiles::default();
    let three = changes(
        vec![
            file("src/main.rs", ChangeKind::Modified, 4, 1),
            file("src/lib.rs", ChangeKind::Modified, 3, 1),
            file("notes.txt", ChangeKind::Modified, 2, 0),
        ],
        0,
    );
    order.add(&three, false);
    let not_covered: Vec<String> = Vec::new();
    let rows = |completed, info: &efr_protocol::TurnUndoInfo, room| {
        let facts = super::EndFacts {
            completed,
            changes: Some(&three),
            undo: Some(info),
            order: &order,
            not_covered: &not_covered,
            undone: false,
        };
        let rows = super::end_rows(&facts, room, &options());
        (rows.changed.map(|row| text(&row)).unwrap_or_default(), rows.muted)
    };
    let plain = undo(&[("app", 3)], 0);
    assert_eq!(rows(true, &plain, 98).0, "3 files changed  +9 -2  main.rs, lib.rs, notes.txt");
    let some = efr_protocol::TurnUndoInfo {
        forced: Some(Box::new(forced(1, "notes.txt", 2))),
        ..plain.clone()
    };
    assert_eq!(
        rows(true, &some, 98),
        (
            "3 files changed  +9 -2  main.rs, lib.rs, notes.txt \u{b7} efr undo reverts 2"
                .to_owned(),
            vec![
                "1 also changed by another program \u{b7} notes.txt \u{b7} efr undo --force \
                 reverts it"
                    .to_owned()
            ]
        )
    );
    assert_eq!(
        rows(true, &some, 58).0,
        "3 files changed  +9 -2  main.rs (+2) \u{b7} efr undo reverts 2"
    );
    assert_eq!(
        rows(false, &some, 98).0,
        "changed 3 files  +9 -2  in app \u{b7} efr undo reverts 2"
    );
    let all = efr_protocol::TurnUndoInfo {
        forced: Some(Box::new(forced(3, "src/main.rs", 0))),
        other_files: Some(efr_protocol::OtherFiles { files: 1, first: "docs/shot.png".to_owned() }),
        ..plain
    };
    let (row, muted) = rows(true, &all, 98);
    assert_eq!(row, "3 files changed  +9 -2  main.rs, lib.rs, notes.txt");
    assert_eq!(
        muted,
        [
            "also changed by another program \u{b7} efr undo --force reverts them",
            "1 file changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves it",
        ]
    );
    assert_eq!(rows(false, &all, 98).0, "changed 3 files  +9 -2  in app");
}

/// O1 of plan r017 slice 2: a turn that `efr undo` already took back has no undo hint,
/// on the changes row, on the line of `efr undo` and on the row of a turn that only
/// moved refs. The other rows stay.
#[test]
fn a_turn_that_undo_took_back_has_no_hint() {
    let one = changes(vec![file("a.rs", ChangeKind::Modified, 1, 0)], 0);
    let mut order = TurnFiles::default();
    order.add(&one, true);
    let others = efr_protocol::OtherFiles { files: 1, first: "docs/shot.png".to_owned() };
    let info = efr_protocol::TurnUndoInfo { other_files: Some(others), ..undo(&[("app", 1)], 0) };
    let refs = refs_moved(2, &["refs/heads/main", "refs/tags/v0.0.17"]);
    let row = |completed, changes, info, undone| {
        let facts = super::EndFacts {
            completed,
            changes,
            undo: Some(info),
            order: &order,
            not_covered: &[],
            undone,
        };
        let rows = super::end_rows(&facts, 98, &options());
        (rows.changed.map(|row| text(&row)).unwrap_or_default(), rows.muted.len())
    };
    assert_eq!(
        row(true, Some(&one), &info, false).0,
        "1 file changed  +1  a.rs \u{b7} efr undo reverts it"
    );
    assert_eq!(row(true, Some(&one), &info, true), ("1 file changed  +1  a.rs".to_owned(), 1));
    assert_eq!(row(false, Some(&one), &info, true).0, "changed 1 file  +1  in app");
    assert_eq!(row(true, None, &refs, true).0, "2 refs moved  main, tag v0.0.17");
}

#[test]
fn the_not_covered_line_counts_what_it_leaves_out() {
    assert_eq!(super::not_covered_line(&[], 0), None);
    assert_eq!(super::not_covered_line(&[], 3).as_deref(), Some("not covered: and 3 more"));
    let hostile = ["a\u{1b}[2J (big)".to_owned()];
    assert_eq!(
        super::not_covered_line(&hostile, 0).as_deref(),
        Some("not covered: a\u{241b}[2J (big)")
    );
}

/// The undo info of a turn that moved `refs` refs of `app`, which names `names`.
fn refs_moved(refs: u32, names: &[&str]) -> efr_protocol::TurnUndoInfo {
    let mut info = undo(&[], 0);
    info.roots = vec![efr_protocol::RootFiles {
        refs,
        ref_names: names.iter().map(|name| (*name).to_owned()).collect(),
        ..efr_protocol::RootFiles::new("app", 0)
    }];
    info
}

/// LN7-Ends, "Refs only" at 100 and 60: the count in text, the refs by name and the
/// hint muted; below 80 columns a tag has no word `tag`.
#[test]
fn the_row_of_a_turn_that_only_moved_refs_names_them() {
    let info = refs_moved(2, &["refs/heads/main", "refs/tags/v0.0.17"]);
    for (width, row) in [
        (100, "2 refs moved  main, tag v0.0.17 \u{b7} efr undo reverts them"),
        (60, "2 refs moved  main, v0.0.17 \u{b7} efr undo reverts them"),
    ] {
        let options = RenderOptions::new(width);
        let room = crate::format::lane_fit(&crate::format::lane_options(&options));
        let pieces = super::undo_line(None, &info, all(true), room, &options);

        assert_eq!(text(&pieces), row, "at {width}");
        assert_eq!(pieces[0], ("2 refs moved".to_owned(), Tone::Text));
        assert!(pieces[1..].iter().all(|(_, tone)| matches!(tone, Tone::Plain | Tone::Dim)));
    }
}

#[test]
fn the_row_of_moved_refs_counts_the_rest_and_drops_the_names_with_no_room() {
    let info = refs_moved(5, &["refs/heads/main", "refs/stash", "HEAD"]);
    assert_eq!(
        text(&undo_line(None, &info)),
        "5 refs moved  main, stash, HEAD (+2 more) \u{b7} efr undo reverts them"
    );
    let one = refs_moved(1, &["refs/heads/main"]);
    let narrow = super::undo_line(None, &one, all(true), 30, &options());
    assert_eq!(text(&narrow), "1 ref moved \u{b7} efr undo reverts it");
    // An efrd before v0.0.17 names no ref: the row names the root.
    assert_eq!(
        text(&undo_line(None, &refs_moved(1, &[]))),
        "1 ref moved  in app \u{b7} efr undo reverts it"
    );
    assert!(undo_line(None, &refs_moved(0, &[])).is_empty(), "nothing to take back");
}

fn evals() -> DiffGroups {
    DiffGroups::new(vec![("evals".to_owned(), vec!["evals/".to_owned()])])
}

#[test]
fn the_table_of_the_groups_aligns_its_counts_and_ends_with_the_total() {
    let mut listed = changes(
        vec![
            file("src/a.rs", ChangeKind::Modified, 120, 30),
            file("tests/a.rs", ChangeKind::Added, 77, 0),
            file("evals/case.toml", ChangeKind::Added, 503, 14),
            file("Cargo.lock", ChangeKind::Modified, 0, 0),
        ],
        3,
    );
    // The files that the list leaves out added 20 lines and removed 1.
    listed.added += 20;
    listed.removed += 1;
    let mut shown = Vec::new();
    for (name, options) in [
        ("colour", RenderOptions::new(80)),
        ("NO_COLOR", RenderOptions::new(80).with_colour(ColourMode::None)),
        ("not a terminal", RenderOptions::new(80).with_terminal(false)),
    ] {
        let table = super::group_table(&listed, &evals(), &options);
        shown.push(format!("=== {name}\n{}", readable(&table)));
    }
    insta::assert_snapshot!(shown.join("\n"));
    let code = changes(vec![file("src/a.rs", ChangeKind::Modified, 1, 0)], 0);
    assert_eq!(super::group_table(&code, &evals(), &RenderOptions::new(80)), "");
}

#[test]
fn a_group_without_changed_lines_has_no_row_of_the_table() {
    let options = RenderOptions::new(80).with_terminal(false);
    let binary = changes(
        vec![
            file("src/a.rs", ChangeKind::Modified, 2, 0),
            file("tests/b.rs", ChangeKind::Added, 4, 1),
            file("docs/logo.png", ChangeKind::Added, 0, 0),
        ],
        // The files that the list leaves out changed no line either.
        2,
    );
    insta::assert_snapshot!(super::group_table(&binary, &no_groups(), &options));
    // Code and a group of binary files only: there is no table.
    let only = changes(
        vec![
            file("src/a.rs", ChangeKind::Modified, 2, 0),
            file("docs/a.png", ChangeKind::Added, 0, 0),
        ],
        0,
    );
    assert_eq!(super::group_table(&only, &no_groups(), &options), "");
}

/// T8 of plan r017 slice 2 (D34): efrd copies files in the home directory before a
/// call, not before the turn, so its line says so; the snapshots of a root keep their
/// words.
#[test]
fn the_line_of_a_home_copy_says_that_it_is_taken_before_a_call() {
    use efr_protocol::SnapshotPhase::{Post, Pre};
    let line = super::snapshot_line;
    assert_eq!(
        line("home", Pre, "06fefe4a9b1c", 1, 0, 10),
        "home copy before a call: 1 file, 10 ms (06fefe4)"
    );
    assert_eq!(
        line("home", Pre, "06fefe4a9b1c", 3, 1, 12),
        "home copy before a call: 3 files, 1 left out, 12 ms (06fefe4)"
    );
    assert_eq!(
        line("app", Pre, "1a2b3c4d5e6f", 120, 3, 45),
        "snapshot before the turn of app: 120 files, 3 left out, 45 ms (1a2b3c4)"
    );
    assert_eq!(
        line("app", Post, "5d6e7f8a9b0c", 120, 0, 40),
        "snapshot after the turn of app: 120 files, 40 ms (5d6e7f8)"
    );
}
