//! The full form of a call (T10): its rows, its wrap at the width of the window (D24),
//! nothing wrapped off a terminal (D18), and the link of a long command (D15). The rows
//! of `ctrl-o-*` and their colours, played in a turn, are in the tests of the follow
//! view (`follow/view/tests/layout/lanes/full.rs`).

use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::*;
use crate::format::lane_options;
use crate::testing::bare;

const HOME: &str = "/home/u";

fn id(n: u8) -> CallId {
    format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
}

/// The options of the lane at `cols` columns, with no colour.
fn lane(cols: u16) -> RenderOptions {
    lane_options(&RenderOptions::new(cols).with_colour(ColourMode::None))
}

/// The lint of `ctrl-o-*`: a purpose, the command under it, one line of output with
/// the 4 spaces of cargo before it.
fn lint() -> Full {
    let piece = |text: &str, tone: Tone| (text.to_owned(), tone);
    Full {
        call_id: id(10),
        head: vec![vec![
            piece("\u{2713}", Tone::Success),
            piece(" ", Tone::Plain),
            piece("lint the daemon", Tone::DimItalic),
            piece("  ", Tone::Plain),
            piece("7.8s", Tone::Dim),
        ]],
        hang: 2,
        command: Some(Command {
            parts: vec!["cargo clippy -p efr-daemon --all-targets -- -D warnings".to_owned()],
            whole: "cargo clippy -p efr-daemon --all-targets -- -D warnings".to_owned(),
        }),
        sandbox: None,
        lines: vec![
            "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s".to_owned(),
        ],
        earlier: 0,
    }
}

/// The rows of `written`, without their paint, each with the lane before it.
fn shown(written: &Written) -> Vec<String> {
    bare(&written.rows).lines().map(|row| format!("  {row}").trim_end().to_owned()).collect()
}

#[test]
fn the_head_counts_the_calls_of_the_fold() {
    let options = lane(100);
    assert_eq!(bare(&header(2, &options)), "ctrl+o \u{b7} the 2 checks in full\n");
    assert_eq!(bare(&header(1, &options)), "ctrl+o \u{b7} the check in full\n");
    let ascii = options.clone().with_glyphs(&Glyphs::ASCII);
    assert_eq!(bare(&header(3, &ascii)), "ctrl+o - the 3 checks in full\n");
}

/// The row over a block of Ctrl+O that does not fit the live zone counts the rows that
/// it hides, in each set of glyphs, and a narrow lane cuts it.
#[test]
fn the_more_row_counts_the_hidden_rows() {
    let options = lane(100);
    assert_eq!(bare(&more_rows(12, &options)), "\u{2026} 12 more rows \u{b7} ,last shows all\n");
    let ascii = options.with_glyphs(&Glyphs::ASCII);
    assert_eq!(bare(&more_rows(1, &ascii)), "... 1 more row - ,last shows all\n");
    assert_eq!(bare(&more_rows(12, &lane(20))), "\u{2026} 12 more rows \u{b7} \u{2026}\n");
}

#[test]
fn a_call_with_a_purpose_has_its_command_and_its_output_under_it() {
    let written = full_call(&lint(), Some(Path::new(HOME)), None, &lane(100));
    assert_eq!(
        shown(&written),
        [
            "  \u{2713} lint the daemon  7.8s",
            "      $ cargo clippy -p efr-daemon --all-targets -- -D warnings",
            "        Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s",
        ]
    );
    assert_eq!(written.files, []);
}

/// D4 of plan r017 slice 2 (LN7-Calls 6): a muted row above the last lines counts the
/// lines before them, its thousands apart, `...` with ASCII glyphs; with no lines before
/// them, or no last lines, there is no such row.
#[test]
fn a_row_counts_the_lines_before_the_last_lines_of_the_output() {
    let earlier = |count: usize, options: &RenderOptions| {
        let call = Full { earlier: count, ..lint() };
        shown(&full_call(&call, None, None, options))
    };
    let rows = earlier(212, &lane(100));
    assert_eq!(rows[2], "    \u{2026} 212 earlier lines");
    assert!(rows[3].trim_start().starts_with("Finished"), "{rows:#?}");
    assert_eq!(earlier(1, &lane(100))[2], "    \u{2026} 1 earlier line");
    assert_eq!(earlier(1_812, &lane(100))[2], "    \u{2026} 1 812 earlier lines");
    let ascii = lane(100).with_glyphs(&Glyphs::ASCII);
    assert_eq!(earlier(212, &ascii)[2], "    ... 212 earlier lines");
    assert_eq!(earlier(0, &lane(100)).len(), 3);
    let none = Full { earlier: 212, lines: Vec::new(), ..lint() };
    assert_eq!(shown(&full_call(&none, None, None, &lane(100))).len(), 2);
}

/// D6 of plan r017 slice 2 (LN7-Calls 4): the `sandbox:` row of a call with a view of
/// the host stands between the command and the output, at the column of the output.
/// At 60 columns it wraps at its words, and its next row starts at the same column.
/// Through a pipe it is one row. A call with no view has none.
#[test]
fn the_sandbox_row_stands_between_the_command_and_the_output() {
    let trace = "sandbox: writes in the project, $SCRATCH, private /tmp; no network; session bus \
                 view";
    let call = Full { sandbox: Some(trace.to_owned()), ..lint() };
    let rows = shown(&full_call(&call, None, None, &lane(100)));
    assert_eq!(rows[2], format!("    {trace}"));
    assert!(rows[3].trim_start().starts_with("Finished"), "{rows:#?}");
    let rows = shown(&full_call(&call, None, None, &lane(60)));
    assert_eq!(
        rows[3..5],
        [
            "    sandbox: writes in the project, $SCRATCH, private /tmp;",
            "    no network; session bus view",
        ]
    );
    let pipe = RenderOptions::new(40).with_terminal(false).with_colour(ColourMode::None);
    let written = full_call(&call, None, None, &pipe);
    assert_eq!(written.rows.lines().nth(2), Some(format!("  {trace}").as_str()));
    assert_eq!(shown(&full_call(&lint(), None, None, &lane(100))).len(), 3);
}

/// D24: at 60 columns the command wraps under the text after `$ ` (column 8) and the
/// output line under its first character, at its spaces, with no mark at the wrap.
#[test]
fn a_narrow_window_wraps_each_row_under_its_text() {
    let written = full_call(&lint(), None, None, &lane(60));
    assert_eq!(
        shown(&written),
        [
            "  \u{2713} lint the daemon  7.8s",
            "      $ cargo clippy -p efr-daemon --all-targets -- -D",
            "        warnings",
            "        Finished `dev` profile [unoptimized + debuginfo]",
            "        target(s) in 7.71s",
        ]
    );
}

/// D18: off a terminal nothing wraps, so a pipe gets whole lines.
#[test]
fn off_a_terminal_nothing_wraps_and_no_link_goes_out() {
    let options = RenderOptions::new(40).with_terminal(false).with_colour(ColourMode::None);
    let written = full_call(&lint(), None, Some(Path::new("/run/efr/calls")), &options);
    let rows: Vec<&str> = written.rows.lines().collect();
    assert_eq!(
        rows,
        [
            "\u{2713} lint the daemon  7.8s",
            "    $ cargo clippy -p efr-daemon --all-targets -- -D warnings",
            "      Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s",
        ]
    );
    assert_eq!(written.files, []);
}

/// D15: each row of a wrapped command opens and closes the link to the file of its
/// call, and the list names the call with its whole command.
#[test]
fn a_wrapped_command_links_each_row_to_its_file() {
    let dir = Path::new("/run/user/1000/efr/calls");
    let written = full_call(&lint(), None, Some(dir), &lane(60));
    let url = format!("file:///run/user/1000/efr/calls/{}.txt", id(10));
    let rows: Vec<&str> = written.rows.lines().collect();
    for row in &rows[1..3] {
        let open = format!("\x1b]8;;{url}\x1b\\");
        assert!(row.contains(&open), "{row:?}");
        assert!(row.ends_with("\x1b]8;;\x1b\\"), "{row:?}");
    }
    // NOTE: the head and the output lines are no part of the command.
    assert!(!rows[0].contains("\x1b]8;"), "{:?}", rows[0]);
    assert!(!rows[3].contains("\x1b]8;"), "{:?}", rows[3]);
    assert_eq!(
        written.files,
        [(id(10), "cargo clippy -p efr-daemon --all-targets -- -D warnings".to_owned())]
    );
    assert_eq!(file_of(dir, id(10)), dir.join(format!("{}.txt", id(10))));
}

/// D15: a command that its cuts split into rows gets the link too, also when each row
/// fits; a command of one row gets no link and no file; with file links off (SSH) or
/// with no hyperlinks there is no link.
#[test]
fn only_a_command_of_more_than_one_row_gets_a_link() {
    let dir = Path::new("/run/user/1000/efr/calls");
    let mut split = lint();
    let whole = "rg -n finish src; rg -n pending src".to_owned();
    split.command = Some(Command {
        parts: vec!["rg -n finish src;".to_owned(), "rg -n pending src".to_owned()],
        whole: whole.clone(),
    });
    let written = full_call(&split, None, Some(dir), &lane(100));
    assert_eq!(
        shown(&written)[1..3],
        ["      $ rg -n finish src;".to_owned(), "        rg -n pending src".to_owned()]
    );
    assert_eq!(written.files, [(id(10), whole)]);
    let one = full_call(&lint(), None, Some(dir), &lane(100));
    assert!(!one.rows.contains("\x1b]8;"), "{:?}", one.rows);
    assert_eq!(one.files, []);
    let off = full_call(&split, None, None, &lane(100));
    assert!(!off.rows.contains("\x1b]8;"), "{:?}", off.rows);
    assert_eq!(off.files, []);
    let no_links = lane(100).with_hyperlinks(false);
    assert_eq!(full_call(&split, None, Some(dir), &no_links).files, []);
}

/// D25: a path under the home directory in a line of output starts with `~`; the
/// command stays as the model wrote it.
#[test]
fn the_output_names_the_home_as_a_tilde_and_the_command_stays() {
    let mut call = lint();
    call.command = Some(Command {
        parts: vec!["cat /home/u/notes.txt &&".to_owned(), "wc -l /home/u/notes.txt".to_owned()],
        whole: "cat /home/u/notes.txt && wc -l /home/u/notes.txt".to_owned(),
    });
    call.lines = vec!["3 /home/u/notes.txt".to_owned()];
    let rows = shown(&full_call(&call, Some(Path::new(HOME)), None, &lane(100)));
    assert_eq!(
        rows[1..],
        [
            "      $ cat /home/u/notes.txt &&",
            "        wc -l /home/u/notes.txt",
            "    3 ~/notes.txt"
        ]
    );
}

#[test]
fn the_block_of_a_fold_is_its_head_and_each_call() {
    let mut read = lint();
    read.call_id = id(11);
    read.head = vec![vec![
        ("\u{2713}".to_owned(), Tone::Success),
        (" ".to_owned(), Tone::Plain),
        ("read".to_owned(), Tone::Dim),
        (" ".to_owned(), Tone::Plain),
        ("crates/efr-daemon/src/state.rs".to_owned(), Tone::Dim),
    ]];
    read.command = None;
    read.lines = Vec::new();
    let rows = fold_block(&[read, lint()], None, &lane(100));
    assert_eq!(
        shown(&Written { rows, files: Vec::new() }),
        [
            "  ctrl+o \u{b7} the 2 checks in full",
            "  \u{2713} read crates/efr-daemon/src/state.rs",
            "  \u{2713} lint the daemon  7.8s",
            "      $ cargo clippy -p efr-daemon --all-targets -- -D warnings",
            "        Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s",
        ]
    );
}
