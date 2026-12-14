use pretty_assertions::assert_eq;

use super::{
    DESIGN_ROLES, Depth, ELIDED, Frame, Ink, LANES, LANES_FRAMES, Look, assert_rows, assert_text,
    cells, check_rows, check_rows_where, check_text, expect, rgb,
};

const YELLOW: Ink = Ink::Rgb(0xff, 0xc9, 0x40);
const MUTED: Ink = Ink::Rgb(0x86, 0x95, 0xb7);

#[test]
fn every_board_of_the_fixture_loads_with_its_depths() {
    let boards = [
        "BeforeAfter",
        "Calls",
        "Code",
        "Commands",
        "Depths",
        "Diffs",
        "Endings",
        "Legend",
        "Live",
        "LongTurn",
        "Markdown",
        "Narrow",
        "Questions",
        "Scope",
        "Sequence",
        "Web",
    ];
    for board in boards {
        let first = super::board_frames(&format!("TM-{board}")).unwrap();
        assert!(!first.is_empty(), "{board}");
        for frame in &first {
            assert!(frame.cols >= 40, "{board} {}", frame.number);
            assert_eq!(frame.foreground, Ink::Rgb(0xd8, 0xd3, 0xc3));
        }
    }
    let calls = Frame::load("Calls", 18).unwrap();
    assert_eq!((calls.depth, calls.variant_of), (Depth::Ansi16, Some(17)));
    assert_eq!(
        Frame::load("TM-Calls", 2).unwrap().texts(),
        ["\u{2713} $ cargo test -p efr-daemon steer  38s"]
    );
    assert!(Frame::load("Calls", 99).is_err());
    assert!(Frame::load("Nothing", 1).is_err());
}

#[test]
fn the_fixture_has_the_corrections_of_the_spec() {
    // No live row for the reasoning, and the detail at the end of the status row.
    let live = Frame::load("Live", 3).unwrap();
    assert_eq!(
        live.texts(),
        [
            "\u{283c} thinking   9s   ctx 12%   work/claude-opus-5-5 high   app   planning the migration"
        ]
    );
    // The diff sign at column 2.
    let sequence = Frame::load("Sequence", 8).unwrap();
    assert!(sequence.texts().contains(&"  -         } else {"), "{:?}", sequence.texts());
    // Mock names only.
    let sudo = Frame::load("Live", 22).unwrap();
    assert!(sudo.texts().iter().any(|row| row.contains("password for sam:")));
    // The frames that lose are not there.
    for (board, number) in [("BeforeAfter", 1), ("LongTurn", 5), ("Scope", 12), ("Depths", 13)] {
        assert!(Frame::load(board, number).is_err(), "{board} {number}");
    }
}

#[test]
fn the_web_board_has_its_corrections_and_its_depths() {
    // A run of searches is one row each, never folded, and a find gets no row.
    let run = Frame::load("Web", 3).unwrap();
    assert_eq!(run.texts().len(), 5);
    assert!(run.texts().iter().all(|row| row.starts_with("\u{2713} web ")), "{:?}", run.texts());
    let steps = Frame::load("Web", 5).unwrap();
    assert_eq!(steps.texts().len(), 5);
    assert!(steps.texts().iter().all(|row| !row.contains("web find")), "{:?}", steps.texts());
    // No row of today's end line.
    let ends = Frame::load("Web", 13).unwrap();
    assert_eq!(
        ends.texts()[0],
        "\u{2713} done  42s \u{b7} ctx 43% \u{b7} 1.1k out \u{b7} cache 91%"
    );
    // The depths that the board draws.
    let no_color = Frame::load("Web", 11).unwrap();
    assert_eq!((no_color.depth, no_color.variant_of), (Depth::NoColor, Some(10)));
    let depths: Vec<Depth> =
        [16, 17, 18, 19].map(|number| Frame::load("Web", number).unwrap().depth).to_vec();
    assert_eq!(depths, [Depth::Ansi16, Depth::NoColor, Depth::Ansi16, Depth::NoColor]);
}

#[test]
fn cells_read_sgr_erase_and_hyperlinks() {
    let rows = cells(
        "\x1b[1;38;2;255;201;64m!\x1b[0m \x1b]8;;https://x\x1b\\link\x1b]8;;\x1b\\\n\x1b[48;2;18;23;34mcode\x1b[K\x1b[0m\n",
    );
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].text(), "! link");
    assert_eq!(rows[0].cells[0].look, Look { fg: YELLOW, bold: true, ..Look::default() });
    assert_eq!(rows[0].cells[1].look, Look::default());
    assert_eq!(rows[1].text(), "code");
    assert_eq!(rows[1].fill, Some(Ink::Rgb(0x12, 0x17, 0x22)));
    let sixteen = cells("\x1b[2mmuted\x1b[22m \x1b[33;7mbadge\x1b[27m\x1b[94mx\x1b[39m\ry");
    assert_eq!(sixteen[0].text(), "yuted badgex");
    assert_eq!(sixteen[0].cells[1].look, Look { dim: true, ..Look::default() });
    assert_eq!(
        sixteen[0].cells[6].look,
        Look { fg: Ink::Slot(3), reverse: true, ..Look::default() }
    );
    assert_eq!(sixteen[0].cells[11].look.fg, Ink::Slot(12));
}

#[test]
fn a_frame_of_another_depth_is_the_boards_own_or_derived_through_the_table() {
    // The board's own frame in 16 colours.
    let truecolor = Frame::load("Calls", 17).unwrap();
    assert_eq!(expect(&truecolor, Depth::Ansi16).unwrap().number, 18);
    assert_eq!(expect(&truecolor, Depth::NoColor).unwrap().number, 19);
    // Derived: a muted row is dim, a warning bold without colour, a badge bold.
    let legend = Frame::load("Legend", 23).unwrap();
    let ansi = expect(&legend, Depth::Ansi16).unwrap();
    let badge = ansi.rows[0].segments[0].look;
    assert_eq!(badge, Look { fg: Ink::Slot(3), bold: true, reverse: true, ..Look::default() });
    let none = expect(&legend, Depth::NoColor).unwrap();
    assert_eq!(none.rows[0].segments[0].look, Look { bold: true, ..Look::default() });
    let muted = expect(&Frame::load("Legend", 7).unwrap(), Depth::Ansi16).unwrap();
    assert_eq!(muted.rows[0].segments[2].look, Look { dim: true, ..Look::default() });
}

#[test]
fn the_check_compares_text_colour_and_attributes_of_each_cell() {
    let frame = Frame::load("Legend", 7).unwrap();
    let green = "\x1b[38;2;96;230;84m";
    let muted = "\x1b[38;2;134;149;183m";
    let good =
        format!("{green}\u{2713}\x1b[0m {muted}$ cargo test -p app\x1b[0m  {muted}38s\x1b[0m\n");
    assert_rows(&frame, .., &good, Depth::TrueColor);
    // A trailing space with no colour is a blank, as on a terminal.
    assert_rows(&frame, .., &format!("{}  ", good.trim_end()), Depth::TrueColor);
    let bold = good.replacen(green, "\x1b[1;38;2;96;230;84m", 1);
    let problem = check_rows(&frame, .., &bold, Depth::TrueColor).unwrap_err();
    assert!(problem.contains("column 0"), "{problem}");
    let text = good.replace("38s", "39s");
    assert!(check_rows(&frame, .., &text, Depth::TrueColor).unwrap_err().contains("column 24"));
    let rows = format!("{good}{good}");
    assert!(
        check_rows(&frame, .., &rows, Depth::TrueColor).unwrap_err().contains("1 rows expected")
    );
    // In 16 colours the derived frame: the mark in slot 2, the rest dim.
    let sixteen = "\x1b[32m\u{2713}\x1b[0m \x1b[2m$ cargo test -p app\x1b[0m  \x1b[2m38s\x1b[0m\n";
    assert_rows(&frame, .., sixteen, Depth::Ansi16);
    // The terminal's own foreground and the text role of the design compare equal.
    let prose = Frame::load("Legend", 9).unwrap();
    assert_rows(
        &prose,
        ..,
        "    \x1b[38;2;216;211;195mmake: *** No rule to make target\x1b[0m\n",
        Depth::TrueColor,
    );
    assert_rows(&prose, .., "    make: *** No rule to make target\n", Depth::TrueColor);
}

#[test]
fn the_design_roles_are_the_sixteen_roles_with_their_hex() {
    assert_eq!(DESIGN_ROLES.len(), 16);
    assert!(DESIGN_ROLES.iter().all(|(_, hex)| rgb(hex).is_some()));
    assert_eq!(DESIGN_ROLES[1], ("muted", "#8695b7"));
    assert_eq!(rgb("#ffc940"), Some((0xff, 0xc9, 0x40)));
    assert_eq!(rgb("ffc940"), None);
    assert_eq!(Ink::Rgb(0xff, 0xc9, 0x40), YELLOW);
    assert_ne!(MUTED, YELLOW);
}

/// TM-Narrow wins over a board that fills a row to the edge: the row must come tinted
/// under its text and 1 column after it, with no erase to the edge.
#[test]
fn a_row_that_a_board_fills_compares_as_tinted_under_its_text() {
    // TM-Legend 38 has no fill; TM-Code 1 row 87 is a code row of plain text on
    // `code.bg`.
    let frame = Frame::load("Code", 1).unwrap();
    let fill = "\x1b[48;2;18;23;34m";
    let text = "efrd 0.0.5 \u{b7} protocol 1";
    // The tint behind each cell and 1 more cell.
    let tinted = format!("{fill}{text} \x1b[0m\n");
    assert_rows(&frame, 87..88, &tinted, Depth::TrueColor);
    // The fill to the edge is what TM-Narrow takes away.
    let edge = format!("{fill}{text}\x1b[K\x1b[0m\n");
    let problem = check_rows(&frame, 87..88, &edge, Depth::TrueColor).unwrap_err();
    assert!(problem.contains("fill"), "{problem}");
    // The tint must end 1 column after the text, not at the text.
    let short = format!("{fill}{text}\x1b[0m\n");
    let problem = check_rows(&frame, 87..88, &short, Depth::TrueColor).unwrap_err();
    assert!(problem.contains(&format!("column {}", text.chars().count())), "{problem}");
    // A cell on another background still differs.
    let other = format!("\x1b[48;2;1;2;3m{text}\x1b[0m{fill} \x1b[0m\n");
    let problem = check_rows(&frame, 87..88, &other, Depth::TrueColor).unwrap_err();
    assert!(problem.contains("column 0"), "{problem}");
    // No tint at all differs too.
    let bare = format!("{text}\n");
    assert!(check_rows(&frame, 87..88, &bare, Depth::TrueColor).is_err());
}

#[test]
fn a_tinted_row_is_the_row_and_a_part_can_be_text_only() {
    // TM-Legend 21: an added row on `diff.add.bg`. efr writes each cell on the tint and
    // 1 cell more; the board draws the fill behind the row.
    let frame = Frame::load("Legend", 21).unwrap();
    let fill = "\x1b[48;2;25;44;23m";
    let sign = "\x1b[1;38;2;96;230;84;48;2;25;44;23m+\x1b[0m";
    let code = format!("\x1b[38;2;192;132;252mlet\x1b[0m{fill} x = 1;");
    let row = format!("{fill}  {sign}{fill} {code} \x1b[0m\n");
    // The colours of the code are not the board's: the check fails on them, and passes
    // when they compare by their text.
    let problem = check_rows(&frame, .., &row, Depth::TrueColor).unwrap_err();
    assert!(problem.contains("column 8"), "{problem}");
    check_rows_where(&frame, .., &row, Depth::TrueColor, |_, column| column >= 4).unwrap();
    // The text still counts.
    let other = row.replace("x = 1", "y = 1");
    assert!(
        check_rows_where(&frame, .., &other, Depth::TrueColor, |_, column| column >= 4).is_err()
    );
}

// --- the Lanes build (r016) ------------------------------------------------------

/// The text of each row of `frame`, without the spaces at its end.
fn trimmed(frame: &Frame) -> Vec<String> {
    frame.texts().iter().map(|row| row.trim_end().to_owned()).collect()
}

#[test]
fn every_plain_frame_of_the_lanes_build_loads_and_has_a_file() {
    let mut files: Vec<String> = std::fs::read_dir(LANES)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    files.sort();
    let mut named: Vec<String> =
        LANES_FRAMES.iter().map(|frame| format!("{}.txt", frame.name)).collect();
    named.sort();
    assert_eq!(files, named, "each file is in LANES_FRAMES, and each frame has a file");
    for known in LANES_FRAMES {
        let frame = Frame::plain(known.name).unwrap();
        assert!(frame.plain && !frame.rows.is_empty(), "{}", known.name);
        assert_eq!((frame.cols, frame.caption.as_deref()), (known.cols, Some(known.name)));
        for row in &frame.rows {
            assert!(row.text.chars().count() <= usize::from(known.cols), "{}", known.name);
            assert!(row.segments.iter().all(|segment| segment.look == Look::default()));
            assert!(!row.text.contains('\u{200b}'), "{}: {:?}", known.name, row.text);
        }
    }
    assert!(Frame::plain("nothing-100").is_err());
}

/// Each plain frame holds the text of the board frames that draw it: the first as a
/// whole, each other one as a run of rows between its rows of `⋮`.
#[test]
fn a_plain_frame_holds_the_text_of_its_board_frames() {
    for known in LANES_FRAMES {
        let plain = trimmed(&Frame::plain(known.name).unwrap());
        for (at, (board, number)) in known.boards.iter().enumerate() {
            let frame = Frame::load(board, *number).unwrap();
            assert_eq!(frame.cols, known.cols, "{} and {board} {number}", known.name);
            let mut rows = trimmed(&frame);
            if at == 0 {
                assert_eq!(rows, plain, "{} is {board} {number}", known.name);
                continue;
            }
            while rows.first().is_some_and(|row| row == ELIDED) {
                rows.remove(0);
            }
            while rows.last().is_some_and(|row| row == ELIDED) {
                rows.pop();
            }
            assert!(
                plain.windows(rows.len()).any(|run| run == rows.as_slice()),
                "{board} {number} draws rows of {}",
                known.name
            );
        }
    }
}

#[test]
fn the_lanes_boards_have_the_corrections_of_the_plan() {
    let texts = |board: &str, number: u32| trimmed(&Frame::load(board, number).unwrap());
    // The boards of 0.0.17 draw F1, F2, F6, F10 and F11 themselves. F1: a wrapped first
    // command of the full form goes on at column 8.
    let last = texts("LN6-Full", 2);
    assert!(last.contains(&"        crates/efr-daemon/src".to_owned()), "{last:?}");
    assert!(texts("LN6-Full", 3).contains(&"        warnings".to_owned()));
    assert!(texts("LN6-Rules", 2).contains(&"        --no-pager;".to_owned()));
    // F2: the first run of the long turn has 4 calls.
    assert_eq!(
        texts("LN5-Long", 2)[2],
        "  \u{2713} 4 checks  read crates/efr-daemon/src/turn.rs \u{b7} find where a steer meets the end (+2)"
    );
    assert_eq!(
        texts("LN5-Long", 5)[3],
        "  \u{2713} 4 checks  read crates/efr-daemon/src/turn.rs (+3)"
    );
    // F4: the first note at 60 keeps each word that fits in 59 columns, in the talk of
    // rex and in the long turn.
    for (board, number, at) in [("LN6-Talk", 2, 2), ("LN5-Long", 5, 4)] {
        let note = &texts(board, number)[at];
        assert_eq!(note.chars().count(), 59, "{board} {number}: {note}");
    }
    // G6: the allow row of the imv turn leads with the reviewer.
    assert!(texts("LN5-Imv", 2).contains(
        &"  \u{2713} reviewer allowed \u{b7} write ~/.config (for ~/.config/imv/config)".to_owned()
    ));
    assert!(texts("LN5-Imv", 4).contains(
        &"  \u{2713} reviewer allowed \u{b7} write ~/.config (for ~/\u{2026}/config)".to_owned()
    ));
    // In `auto` the push asks nothing; only the cautious frame has the approval.
    assert!(texts("LN5-Long", 2).iter().all(|row| !row.starts_with("? allow network")));
    assert!(texts("LN5-Long", 3).contains(&"? allow network (github.com) for git push".to_owned()));
    // F5: the programs and the command row of a real error with no purpose; G9: no time
    // for a failure under 0.1 s.
    assert_eq!(
        texts("LN6-Fail", 9)[..2],
        ["  \u{2717} rg  exit 2", "      $ rg -n 'Exec=(imv' ~/.local/share/applications"]
    );
    // F6: the running row shows whole seconds from 1 s.
    assert!(texts("LN6-Rules", 3)[0].ends_with("started  3s   ctx 38%"));
    // D19: the sign of a diff row is bold without colour, and the live row has its
    // spinner in the accent colour and the gauge in the colour of its level.
    let no_color = Frame::load("LN6-Depths", 5).unwrap();
    let sign = no_color.rows.iter().find_map(|row| {
        row.text.starts_with("    + ").then(|| row.segments.iter().find(|seg| seg.text == "+"))?
    });
    assert!(sign.is_some_and(|sign| sign.look.bold), "{sign:?}");
    let live = Frame::load("LN6-Rules", 3).unwrap();
    let ink = |text: &str| live.rows[0].segments.iter().find(|seg| seg.text == text).unwrap().look;
    assert_eq!(ink("\u{2839}").fg, Ink::Rgb(0xff, 0xc9, 0x40));
    assert_eq!(ink("ctx 38%").fg, Ink::Rgb(0x60, 0xe6, 0x54));
    // The rounds that lost and the light frames are not there.
    for (board, number) in [("LN6-Rex", 1), ("LN5-Fail", 13), ("LN6-Depths", 3), ("LN6-Full", 1)] {
        assert!(Frame::load(board, number).is_err(), "{board} {number}");
    }
    assert!(Frame::load("LN5-Rex", 2).is_err());
    // The depths of the quiet rule.
    let no_color = Frame::load("LN6-Fail", 2).unwrap();
    assert_eq!((no_color.depth, no_color.variant_of), (Depth::NoColor, Some(1)));
    assert_eq!(Frame::load("LN6-Fail", 3).unwrap().depth, Depth::Ansi16);
    assert_eq!(Frame::load("LN6-Depths", 2).unwrap().depth, Depth::NoColor);
}

#[test]
fn the_boards_of_rounds_7_and_8_load_with_the_corrections_of_slice_2() {
    let boards = [
        ("LN7-Attach", 16),
        ("LN7-Calls", 19),
        ("LN7-Copy", 8),
        ("LN7-Ends", 10),
        ("LN7-Models", 5),
        ("LN7-Notices", 13),
        ("LN7-Status", 12),
        ("LN7-Wake", 12),
        ("LN8-Ends", 8),
        ("LN8-Floor", 17),
        ("LN8-Pickup", 12),
        ("LN8-Refusals", 23),
    ];
    for (board, count) in boards {
        let frames = super::board_frames(board).unwrap();
        assert_eq!(frames.len(), count, "{board}");
        for frame in &frames {
            let no_color = frame.caption.as_deref().is_some_and(|c| c.contains("NO_COLOR"));
            assert_eq!(frame.depth == Depth::NoColor, no_color, "{board} {}", frame.number);
        }
    }
    let texts = |board: &str, number: u32| trimmed(&Frame::load(board, number).unwrap());
    // G1: the refusal of several commands is one row.
    assert_eq!(
        texts("LN7-Calls", 14)[0],
        "  ! enable rex and check that\u{2026}  refused \u{b7} one command only"
    );
    // G2: no SVG row.
    assert!(texts("LN7-Attach", 3).iter().all(|row| !row.contains("logo.svg")));
    // G3: one `@` row for each file.
    assert_eq!(texts("LN7-Attach", 7)[3], "  @ pdf report.pdf 3.4 MB");
    // G4: a held notice has no row in the turn, and keeps it at a waiting prompt.
    assert!(texts("LN7-Notices", 5).iter().all(|row| !row.contains("job j7")));
    assert!(texts("LN7-Notices", 10).iter().any(|row| row.contains("job j7 waits")));
    // G5 and G7.
    assert!(texts("LN7-Ends", 11).iter().any(|row| row.contains(" \u{b7} docs/shot.png \u{b7} ")));
    assert!(texts("LN7-Calls", 25)[0].ends_with("exit 101 \u{b7} 3m 02s"));
    // G12: the `↪` row of a pick-up stands in the lane; at 60 it drops `in app` too.
    assert_eq!(
        texts("LN8-Pickup", 10)[1],
        "  \u{21aa} picked up \"fix the proxy test\" \u{b7} ,new starts fresh"
    );
    // G13: the row that a text row of a card goes on in stands 2 columns further in,
    // and a title goes on after its last word that fits.
    assert!(texts("LN8-Floor", 7).contains(&"      moved to quarantine".to_owned()));
    assert!(texts("LN8-Floor", 9).contains(&"    command made".to_owned()));
    // Today's look and the options that lost are not there.
    for (board, number) in [("LN7-Calls", 1), ("LN7-Calls", 22), ("LN8-Refusals", 30)] {
        assert!(Frame::load(board, number).is_err(), "{board} {number}");
    }
}

/// The frames of the long turn and of `,last` show the text "The steer goes into
/// pending ..." as a lane note (the rule of the spec), 2 columns in, right under the
/// fold and right before the first edit, as the boards of 0.0.17 draw it. In `auto` the
/// push asks nothing, so only the cautious frame has the approval.
#[test]
fn the_note_frames_have_a_lane_note_and_no_approval() {
    for (name, note_rows) in
        [("long-100-note", 1), ("long-60-note", 1), ("last-100-note", 2), ("last-60-note", 3)]
    {
        let rows = trimmed(&Frame::plain(name).unwrap());
        let at = rows.iter().position(|row| row.starts_with("  The steer")).unwrap();
        assert!(!rows[at - 1].is_empty(), "{name}: no blank row before the note");
        let after = &rows[at + note_rows];
        assert!(after.starts_with("  \u{2713} edit"), "{name}: {after}");
        assert!(rows.iter().all(|row| !row.starts_with("\u{25cf} The steer")), "{name}");
        assert!(rows.iter().all(|row| !row.starts_with("? allow network")), "{name}");
    }
    let cautious = trimmed(&Frame::plain("long-100-cautious").unwrap());
    let ask = cautious.iter().position(|row| row == "? allow network (github.com) for git push");
    assert_eq!(cautious[ask.unwrap() + 1], "\u{203a} allow");
}

#[test]
fn a_row_is_found_by_the_start_of_its_text() {
    let rex = Frame::plain("rex-100").unwrap();
    assert_eq!(rex.row("\u{2713} 2 checks").unwrap(), 2);
    assert_eq!(rex.row("! enable rex").unwrap(), 3);
    let missing = rex.row("\u{2717} nothing").unwrap_err().to_string();
    assert!(missing.contains("rex-100"), "{missing}");
    let board = Frame::load("LN6-Rex", 2).unwrap();
    assert_eq!(board.row("\u{2713} done").unwrap(), rex.row("\u{2713} done").unwrap());
}

#[test]
fn the_text_check_compares_text_only_and_wraps_at_the_width_of_the_frame() {
    let frame = Frame::plain("fold-purpose-ascii-60").unwrap();
    let row = "  + 2 checks  find where rex gets started (exit 2) (+1)";
    // Any look passes.
    assert_text(&frame, .., &format!("\x1b[2m{row}\x1b[0m\n"));
    check_text(&frame, .., &format!("{row}\n")).unwrap();
    // A plain frame in the check of colours compares its text alone too.
    check_rows(&frame, .., &format!("\x1b[1;31m{row}\x1b[0m\n"), Depth::NoColor).unwrap();
    let other = check_text(&frame, .., "  + 2 checks  find where rex gets started (exit 1) (+1)\n")
        .unwrap_err();
    assert!(other.contains("fold-purpose-ascii-60") && other.contains("column 48"), "{other}");
    // A row wider than the frame goes on in the next row, as on a terminal.
    let wide = format!("{row}{}\n", " x".repeat(5));
    assert!(check_text(&frame, .., &wide).unwrap_err().contains("1 rows expected"));
    // A row range of a turn.
    let rex = Frame::plain("rex-60").unwrap();
    let fold = rex.row("\u{2713} 2 checks").unwrap();
    assert_text(
        &rex,
        fold..fold + 2,
        "  \u{2713} 2 checks  find where rex gets started (exit 2) (+1)\n  ! enable rex and check that it runs  refused \u{b7} session bus\n",
    );
}

#[test]
fn each_script_of_a_turn_is_one_turn_whose_calls_start_before_they_end() {
    use efr_protocol::Event;

    use super::turns::{imv_follow_up, rex, turn};

    for script in [rex(), imv_follow_up()] {
        assert!(script.windows(2).all(|pair| pair[0].0 <= pair[1].0), "the times rise");
        assert!(matches!(script.first(), Some((0, Event::TurnStarted { .. }))));
        assert!(matches!(script.last(), Some((_, Event::TurnCompleted { .. }))));
        let mut started = Vec::new();
        for (_, event) in &script {
            assert_eq!(event.turn_id(), Some(turn()));
            match event {
                Event::ToolCallStarted { call_id, .. } => started.push(*call_id),
                Event::ToolCallCompleted { call_id, .. } => {
                    assert!(started.contains(call_id), "{call_id} ends before it starts");
                }
                _ => {}
            }
        }
    }
}
