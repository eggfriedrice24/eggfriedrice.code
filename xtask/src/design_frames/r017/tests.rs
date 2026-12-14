use serde_json::{Value as Json, json};

use super::{KEPT, correct, dropped, owns};

/// A frame of `board` with its kept caption, `cols` wide, with one row for each item of
/// `rows`: the indent, then the text in the look of a muted row.
fn frame(board: &str, number: u64, cols: u64, rows: &[(&str, &str)]) -> Json {
    let caption = super::kept(board, number).unwrap();
    let rows: Vec<Json> = rows
        .iter()
        .map(|(indent, text)| {
            json!({"segs": [{"t": indent}, {"t": text, "fg": "comment"}], "fill": null})
        })
        .collect();
    json!({"caption": caption, "cols": cols, "rows": rows})
}

/// The text of each row of `frame`.
fn texts(frame: &Json) -> Vec<String> {
    frame["rows"].as_array().unwrap().iter().map(super::text_of).collect()
}

#[test]
fn only_the_frames_of_the_kept_list_stay_and_each_has_its_caption() {
    assert!(owns("LN7-Calls") && owns("LN8-Floor") && !owns("LN6-Rex") && !owns("TM-Calls"));
    assert!(dropped("LN7-Calls", 1) && dropped("LN7-Calls", 22) && !dropped("LN7-Calls", 13));
    assert!(dropped("LN8-Refusals", 23) && !dropped("LN8-Refusals", 24));
    assert!(dropped("AP-Floor", 1), "a board of the phone is not exported");
    let frames: usize = KEPT.iter().map(|(_, frames)| frames.len()).sum();
    assert_eq!(frames, 155);
    let mut moved = frame("LN7-Wake", 4, 100, &[]);
    moved["caption"] = json!("Today \u{b7} 100");
    let error = correct("LN7-Wake", 4, &mut moved).unwrap_err().to_string();
    assert!(error.contains("the board moved"), "{error}");
}

#[test]
fn g1_a_refusal_of_several_commands_is_one_row_with_its_label_cut() {
    let row = |reason: &str, rest: &str| {
        json!({"caption": "", "rows": [
            {"segs": [
                {"t": "  "}, {"t": "!", "fg": "yellow"}, {"t": " "},
                {"t": "enable rex and check that it runs", "fg": "comment", "italic": true},
                {"t": "  "}, {"t": "refused", "fg": "yellow"}, {"t": " "},
                {"t": reason, "fg": "comment"}
            ]},
            {"segs": [{"t": rest, "fg": "comment"}]}
        ]})
    };
    let mut wide = row("\u{b7} a command that must run outside the sandbox must ru", "n alone");
    wide["caption"] = json!("100");
    wide["cols"] = json!(100);
    correct("LN7-Calls", 13, &mut wide).unwrap();
    let label = "  ! enable rex and check\u{2026}";
    let reason = "  refused \u{b7} a command that must run outside the sandbox must run alone";
    assert_eq!(texts(&wide), [format!("{label}{reason}")]);
    let mut narrow = row("\u{b7} one command", " only");
    narrow["caption"] = json!("60 \u{b7} the short form");
    narrow["cols"] = json!(60);
    correct("LN7-Calls", 14, &mut narrow).unwrap();
    assert_eq!(
        texts(&narrow),
        ["  ! enable rex and check that\u{2026}  refused \u{b7} one command only"]
    );
    assert_eq!(narrow["rows"][0]["segs"][3]["italic"], true, "the label keeps its look");
}

#[test]
fn g2_an_svg_has_no_row_and_no_at_in_the_prompt() {
    let mut json = frame(
        "LN7-Attach",
        1,
        100,
        &[
            ("", "~/p/app main \u{276f} , what is wrong? @shot.png @logo.svg"),
            ("  ", "@ image shot.png 2.1 MB as a path \u{b7} broken image"),
            ("  ", "@ image logo.svg 12 KB as a path \u{b7} the model reads no SVG"),
            ("", ""),
        ],
    );
    correct("LN7-Attach", 1, &mut json).unwrap();
    assert_eq!(
        texts(&json),
        [
            "~/p/app main \u{276f} , what is wrong? @shot.png",
            "  @ image shot.png 2.1 MB as a path \u{b7} broken image",
            "",
        ]
    );
}

#[test]
fn g3_several_files_get_one_at_row_each() {
    let board = [
        ("  ", "@ image shot.png 1920x1080 2.1 MB, pdf report.pdf 3.4 MB, image pano.png"),
        ("  ", "path \u{b7} too many pixels"),
        ("", ""),
        ("", "\u{22ee}"),
    ];
    let mut wide = frame("LN7-Attach", 5, 100, &board);
    correct("LN7-Attach", 5, &mut wide).unwrap();
    assert_eq!(
        texts(&wide),
        [
            "  @ image shot.png 1920x1080 2.1 MB",
            "  @ pdf report.pdf 3.4 MB",
            "  @ image pano.png 30000x4000 41 MB as a path \u{b7} too many pixels",
            "",
            "\u{22ee}",
        ]
    );
    let mut narrow = frame("LN7-Attach", 7, 60, &board);
    correct("LN7-Attach", 7, &mut narrow).unwrap();
    assert_eq!(
        texts(&narrow)[..4],
        [
            "  @ image shot.png 1920x1080 2.1 MB",
            "  @ pdf report.pdf 3.4 MB",
            "  @ image pano.png 30000x4000 41 MB",
            "    as a path \u{b7} too many pixels",
        ]
    );
    assert_eq!(narrow["rows"][3]["segs"][1]["fg"], "comment", "each row has the look of the board");
}

#[test]
fn g4_a_held_notice_has_no_row_in_the_turn() {
    let wide = [
        ("  ", "\u{2713} job j3 ended after 4m 12s \u{b7} npm run build"),
        ("  ", "\u{b7} job j7 waits for your next prompt \u{b7} the hourly limit (12) is reached"),
        ("  ", "\u{2713} read $SCRATCH/jobs/j4.out"),
    ];
    let mut json = frame("LN7-Notices", 3, 100, &wide);
    correct("LN7-Notices", 3, &mut json).unwrap();
    assert_eq!(
        texts(&json),
        [
            "  \u{2713} job j3 ended after 4m 12s \u{b7} npm run build",
            "  \u{2713} read $SCRATCH/jobs/j4.out"
        ]
    );
    let ascii = [
        ("  ", "| job j6 matched 20 lines (19 not shown): FAIL src/..."),
        ("  ", "- job j7 waits for your next prompt"),
        ("    ", "the hourly limit of all conversations is reached"),
        ("  ", "+ read $SCRATCH/jobs/j4.out"),
    ];
    let mut json = frame("LN7-Notices", 7, 60, &ascii);
    correct("LN7-Notices", 7, &mut json).unwrap();
    assert_eq!(
        texts(&json),
        [
            "  | job j6 matched 20 lines (19 not shown): FAIL src/...",
            "  + read $SCRATCH/jobs/j4.out"
        ]
    );
    let mut waiting = frame("LN7-Notices", 8, 100, &wide);
    correct("LN7-Notices", 8, &mut waiting).unwrap();
    assert_eq!(texts(&waiting).len(), 3, "a waiting prompt keeps the row");
}

#[test]
fn g5_the_file_of_another_program_is_a_file_in_a_root() {
    let row =
        "1 file changed by another program \u{b7} ~/Pictures/shot.png \u{b7} efr undo leaves it";
    let mut json = frame("LN7-Ends", 11, 100, &[("  ", row)]);
    correct("LN7-Ends", 11, &mut json).unwrap();
    assert_eq!(
        texts(&json),
        ["  1 file changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves it"]
    );
}

#[test]
fn g12_the_pick_up_row_stands_in_the_lane() {
    let pick = |board_row: &[&str]| {
        let segs: Vec<Json> = board_row.iter().map(|text| json!({"t": text})).collect();
        json!({"segs": segs, "fill": null})
    };
    let full = [
        "\u{21aa}",
        " picked up \"fix the proxy test\" in app",
        " (25 min ago)",
        " \u{b7} ",
        ",new",
        " starts fresh",
    ];
    let read = pick(&["  \u{2713} read tests/proxy.rs"]);
    let mut wide = frame("LN8-Pickup", 8, 100, &[]);
    wide["rows"] = json!([pick(&full), pick(&[]), read.clone()]);
    correct("LN8-Pickup", 8, &mut wide).unwrap();
    assert_eq!(
        texts(&wide),
        [
            "  \u{21aa} picked up \"fix the proxy test\" in app (25 min ago) \u{b7} ,new starts fresh",
            "  \u{2713} read tests/proxy.rs"
        ]
    );
    // At 60 the row with no mode part drops its place too; the fallback row under it
    // stays, and the blank row after it goes.
    let fallback = pick(&["  this turn runs as auto: full needs ,mode full here"]);
    let mut narrow = frame("LN8-Pickup", 13, 60, &[]);
    let row = pick(&[full[0], full[1], full[3], full[4], full[5]]);
    narrow["rows"] = json!([row, fallback, pick(&[]), read]);
    correct("LN8-Pickup", 13, &mut narrow).unwrap();
    assert_eq!(
        texts(&narrow),
        [
            "  \u{21aa} picked up \"fix the proxy test\" \u{b7} ,new starts fresh",
            "  this turn runs as auto: full needs ,mode full here",
            "  \u{2713} read tests/proxy.rs"
        ]
    );
    // In ASCII the mark takes one cell more, so the title is cut at its words.
    let ascii =
        ["=>", " picked up \"fix the proxy test\"", " - runs as ", "cautious", " - ", ",new"];
    let mut json = frame("LN8-Pickup", 7, 60, &[]);
    json["rows"] = json!([pick(&ascii), pick(&[])]);
    correct("LN8-Pickup", 7, &mut json).unwrap();
    assert_eq!(texts(&json), ["  => picked up \"fix the...test\" - runs as cautious - ,new"]);
}

#[test]
fn g13_the_row_that_a_card_row_goes_on_in_stands_two_columns_further_in() {
    let rows = [
        (" ?  ", "keep the git settings and the new folder that"),
        ("    ", "the last command made"),
        ("    ", "~/.config/autostart (a program in it runs at login);"),
        ("    ", "moved to quarantine"),
    ];
    let mut json = frame("LN8-Floor", 9, 60, &rows);
    correct("LN8-Floor", 9, &mut json).unwrap();
    assert_eq!(
        texts(&json),
        [
            " ?  keep the git settings and the new folder that the last",
            "    command made",
            "    ~/.config/autostart (a program in it runs at login);",
            "      moved to quarantine"
        ]
    );
    // NOTE: a card that does not go on is a board that changed.
    let mut whole = frame("LN8-Floor", 7, 60, &rows[2..3]);
    assert!(correct("LN8-Floor", 7, &mut whole).is_err());
}

#[test]
fn g7_a_time_over_a_minute_has_two_digits_of_seconds() {
    let mut json = frame("LN7-Calls", 24, 60, &[("  ", "exit 101"), ("", " \u{b7} 3m 2s")]);
    correct("LN7-Calls", 24, &mut json).unwrap();
    assert_eq!(texts(&json), ["  exit 101", " \u{b7} 3m 02s"]);
}
