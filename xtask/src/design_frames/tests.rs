use serde_json::json;

use super::{
    Depth, LANES_KEPT, correct, correct_lanes, depth_of, dropped, escape_dashes, mock_names,
    move_detail_last, sign_at_column_two,
};

#[test]
fn the_detail_of_a_status_row_moves_to_its_end() {
    let mut row = json!({"segs": [
        {"t": "\u{283c}"}, {"t": " "}, {"t": "thinking"}, {"t": "  "}, {"t": "planning"},
        {"t": "   "}, {"t": "9s"}, {"t": "   "}, {"t": "app"}
    ]});
    move_detail_last(&mut row);
    let text: String =
        row["segs"].as_array().unwrap().iter().map(|seg| seg["t"].as_str().unwrap()).collect();
    assert_eq!(text, "\u{283c} thinking   9s   app   planning");
    // A note in one piece with its spaces moves too, and the time keeps its gap.
    let mut row = json!({"segs": [
        {"t": "\u{283c}"}, {"t": " "}, {"t": "reviewing"}, {"t": "  write ~/x   "}, {"t": "40s"},
        {"t": "   "}, {"t": "app"}
    ]});
    move_detail_last(&mut row);
    let text: String =
        row["segs"].as_array().unwrap().iter().map(|seg| seg["t"].as_str().unwrap()).collect();
    assert_eq!(text, "\u{283c} reviewing   40s   app   write ~/x");
    // A row that is not a status row stays.
    let mut prompt = json!({"segs": [{"t": "~"}, {"t": "  "}, {"t": "x"}]});
    let before = prompt.clone();
    move_detail_last(&mut prompt);
    assert_eq!(prompt, before);
}

/// G10: the status row of TM-Live 6 says `reviewer checks`, as LN7-Calls 1 draws it, and
/// keeps the band over the 3rd to the 5th character and the detail at its end, cut to
/// the 6 columns less that it has.
#[test]
fn the_reviewer_state_says_who_checks() {
    let mut frame = json!({"rows": [{"segs": [
        {"t": "\u{283c}", "fg": "yellow"}, {"t": " "}, {"t": "re", "fg": "comment"},
        {"t": "vie"}, {"t": "wing", "fg": "comment"},
        {"t": "  write ~/.local/share/efr/sessions.db   "}, {"t": "40s"}, {"t": "   "},
        {"t": "app"}
    ]}]});
    correct("TM-Live", 6, &mut frame).unwrap();
    assert_eq!(
        joined(frame["rows"].as_array().unwrap()),
        ["\u{283c} reviewer checks   40s   app   write ~/.local/share/efr/sess\u{2026}"]
    );
    assert_eq!(frame["rows"][0]["segs"][3], json!({"t": "vie"}), "the band stays");
    assert_eq!(frame["rows"][0]["segs"][4]["fg"], "comment");
    let mut new = json!({"rows": [{"segs": [{"t": "\u{283c} reviewer checks"}]}]});
    assert!(correct("TM-Live", 6, &mut new).is_err(), "a board that changed shows");
}

#[test]
fn a_diff_sign_at_column_one_moves_to_column_two() {
    let mut row = json!({"segs": [{"t": " "}, {"t": "-", "bold": true}, {"t": " x"}]});
    sign_at_column_two(&mut row);
    assert_eq!(row["segs"][0]["t"], "  ");
    let mut prose = json!({"segs": [{"t": " "}, {"t": "-"}]});
    sign_at_column_two(&mut prose);
    assert_eq!(prose["segs"][0]["t"], " ");
}

#[test]
fn each_depth_and_its_truecolor_frame_are_named() {
    assert_eq!(depth_of("TM-Calls", 18, Some("16 colours")), (Depth::Ansi16, Some(17)));
    assert_eq!(depth_of("TM-Depths", 9, Some("the mid-size turn")), (Depth::NoColor, Some(1)));
    assert_eq!(depth_of("TM-Scope", 9, Some("16 colours")), (Depth::Ansi16, None));
    assert_eq!(depth_of("TM-Scope", 18, Some("NO_COLOR")), (Depth::NoColor, None));
    assert_eq!(depth_of("TM-Live", 3, None), (Depth::TrueColor, None));
    assert_eq!(depth_of("TM-Web", 11, Some("NO_COLOR")), (Depth::NoColor, Some(10)));
    assert_eq!(depth_of("TM-Web", 16, Some("16 colours")), (Depth::Ansi16, None));
    assert_eq!(depth_of("TM-Web", 19, Some("NO_COLOR · 60")), (Depth::NoColor, None));
}

/// A frame of `n` rows, row `i` holding the text `row i`.
fn rows(n: usize) -> serde_json::Value {
    let rows: Vec<_> = (0..n).map(|i| json!({"segs": [{"t": format!("row {i}")}]})).collect();
    json!({ "rows": rows })
}

fn texts(frame: &serde_json::Value) -> Vec<String> {
    frame["rows"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["segs"][0]["t"].as_str().unwrap().to_owned())
        .collect()
}

#[test]
fn the_web_board_loses_its_rejected_rows_and_todays_end_line() {
    for frame in [3, 5] {
        let mut json = rows(9);
        correct("TM-Web", frame, &mut json).unwrap();
        assert_eq!(texts(&json), ["row 0", "row 1", "row 2", "row 3", "row 4"], "frame {frame}");
    }
    let mut json = rows(6);
    correct("TM-Web", 13, &mut json).unwrap();
    assert_eq!(texts(&json), ["row 1", "row 2", "row 3", "row 4", "row 5"]);
    let mut json = rows(6);
    correct("TM-Web", 1, &mut json).unwrap();
    assert_eq!(texts(&json).len(), 6, "another frame keeps its rows");
}

#[test]
fn a_frame_keeps_mock_names_only() {
    let mut frame = json!({"rows": [{"segs": [{"t": "[sudo] password for someone:"}]}]});
    correct("TM-Live", 22, &mut frame).unwrap();
    assert_eq!(frame["rows"][0]["segs"][0]["t"], "[sudo] password for sam:");
    assert_eq!(
        mock_names("paired: someone's iPhone · since Oct 2"),
        "paired: sam's iPhone · since Oct 2"
    );
    assert_eq!(
        mock_names("listening on 100.1.2.3:7447 (tailscale0)"),
        "listening on 100.64.70.12:7447 (tailscale0)"
    );
    assert_eq!(mock_names("ctx 100.5% of 10.0.0.1"), "ctx 100.5% of 10.0.0.1");
}

#[test]
fn a_dash_of_the_board_is_kept_as_a_json_escape() {
    let line = serde_json::to_string(&json!({"t": "> \u{2014} notes"})).unwrap();
    let escaped = escape_dashes(&line);
    assert_eq!(escaped, r#"{"t":"> \u2014 notes"}"#);
    let back: serde_json::Value = serde_json::from_str(&escaped).unwrap();
    assert_eq!(back["t"], "> \u{2014} notes");
}

/// Rows as a Lanes board writes them: each one the indent, then the text.
fn indented_rows(rows: &[(&str, &str)]) -> Vec<serde_json::Value> {
    rows.iter().map(|(indent, text)| json!({"segs": [{"t": indent}, {"t": text}]})).collect()
}

/// The text of each row of `rows`.
fn joined(rows: &[serde_json::Value]) -> Vec<String> {
    rows.iter()
        .map(|row| {
            row["segs"].as_array().unwrap().iter().map(|seg| seg["t"].as_str().unwrap()).collect()
        })
        .collect()
}

#[test]
fn a_lanes_board_keeps_the_newest_round_and_no_light_frame() {
    assert!(!dropped("LN6-Rex", 2) && dropped("LN6-Rex", 1));
    assert!(dropped("LN6-Depths", 3) && dropped("LN6-Depths", 6));
    assert!(dropped("LN5-Fail", 13) && !dropped("LN5-Fail", 14));
    assert!(dropped("LN5-Rex", 2) && dropped("LN5-Full", 3));
    // The long turn of 0.0.17: round 5 at 100 and 60, and the cautious push.
    assert!([2, 3, 5].iter().all(|&frame| !dropped("LN5-Long", frame)));
    assert!(dropped("LN5-Long", 1) && dropped("LN5-Long", 4));
    assert!(LANES_KEPT.iter().all(|(board, _)| board.starts_with("LN")));
    assert_eq!(depth_of("LN6-Fail", 2, Some("NO_COLOR \u{b7} 100")), (Depth::NoColor, Some(1)));
    assert_eq!(depth_of("LN6-Fail", 3, Some("ASCII, 16 colours")), (Depth::Ansi16, None));
}

#[test]
fn the_fixed_boards_draw_the_corrections_of_r016_themselves() {
    // F1, F2, F6, F10 and F11 went: the boards of 0.0.17 draw them, so a frame passes
    // as the board has it.
    let rows = indented_rows(&[
        ("      ", "$ cargo clippy -p efr-daemon --all-targets -- -D"),
        ("        ", "warnings"),
        ("\u{203a}   ", "enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o less"),
        ("  ", "find where rex gets started  3s   ctx 38%"),
    ]);
    for (board, frame) in
        [("LN6-Full", 2), ("LN6-Full", 6), ("LN6-Depths", 4), ("LN6-Rules", 3), ("LN5-Long", 2)]
    {
        let mut corrected = rows.clone();
        correct_lanes(board, frame, &mut corrected).unwrap();
        assert_eq!(corrected, rows, "{board} {frame}");
    }
}

#[test]
fn the_allow_row_of_the_imv_turn_leads_with_the_reviewer() {
    let allow = |asked: &str| {
        vec![json!({"segs": [
            {"t": "  "}, {"t": "\u{2713}", "fg": "green"}, {"t": " allowed "},
            {"t": asked, "fg": "comment"}, {"t": " \u{b7} reviewer", "fg": "comment"}
        ]})]
    };
    let mut wide = allow("\u{b7} write ~/.config (for ~/.config/imv/config)");
    correct_lanes("LN5-Imv", 2, &mut wide).unwrap();
    assert_eq!(
        joined(&wide),
        ["  \u{2713} reviewer allowed \u{b7} write ~/.config (for ~/.config/imv/config)"]
    );
    let mut narrow = allow("\u{b7} write ~/\u{2026}/.config/imv/config)");
    // G8: the command row at 60 is cut after its last whole word, as LN6-Rex 4 cuts.
    narrow.push(json!({"segs": [
        {"t": "      "}, {"t": "$ mkdir -p ~/.config/imv\u{2026}"}, {"t": "  (here-doc, 3 lines)"}
    ]}));
    correct_lanes("LN5-Imv", 4, &mut narrow).unwrap();
    assert_eq!(
        joined(&narrow.split_off(1)),
        ["      $ mkdir -p ~/.config/imv && cat\u{2026}  (here-doc, 3 lines)"]
    );
    assert_eq!(
        joined(&narrow),
        ["  \u{2713} reviewer allowed \u{b7} write ~/.config (for ~/\u{2026}/config)"],
        "at 60 columns the opened path stays and the asked path is cut in its middle"
    );
    assert_eq!(narrow[0]["segs"][3]["fg"], "comment", "the fact keeps its colour");
    let mut new = joined(&narrow).into_iter().map(|text| json!({"segs": [{"t": text}]})).collect();
    assert!(correct_lanes("LN5-Imv", 4, &mut new).is_err(), "a board that changed shows");
}

#[test]
fn a_lane_note_at_60_keeps_every_word_that_fits() {
    let mut rows =
        indented_rows(&[("  ", "The steer goes into pending while finish() already\u{2026}")]);
    correct_lanes("LN5-Long", 5, &mut rows).unwrap();
    let note = &joined(&rows)[0];
    assert_eq!(note, "  The steer goes into pending while finish() already runs,\u{2026}");
    assert_eq!(note.chars().count(), 59);
    let mut moved = indented_rows(&[("  ", "The steer goes into pending\u{2026}")]);
    assert!(correct_lanes("LN5-Long", 5, &mut moved).is_err(), "a board that changed shows");
}

/// G11: `-v` writes the `sandbox:` row of the rex probe, which had the view of the
/// session bus, between its command and its output, muted; at 60 it wraps at its words.
#[test]
fn the_rex_probe_has_its_sandbox_row() {
    let probe = || {
        indented_rows(&[
            ("        ", "~/.xinitrc ~/.zprofile 2>/dev/null"),
            ("    ", "~/.cargo/bin/rex"),
        ])
    };
    let mut wide = probe();
    correct_lanes("LN6-Rules", 1, &mut wide).unwrap();
    assert_eq!(
        joined(&wide),
        [
            "        ~/.xinitrc ~/.zprofile 2>/dev/null",
            "    sandbox: writes in the project, $SCRATCH, private /tmp; no network; session bus view",
            "    ~/.cargo/bin/rex",
        ]
    );
    assert_eq!(wide[1]["segs"][1]["fg"], "comment");
    let mut narrow = probe();
    correct_lanes("LN6-Rules", 2, &mut narrow).unwrap();
    assert_eq!(
        joined(&narrow)[1..3],
        [
            "    sandbox: writes in the project, $SCRATCH, private /tmp;",
            "    no network; session bus view",
        ]
    );
    let mut moved = indented_rows(&[("    ", "~/.local/bin/rex")]);
    assert!(correct_lanes("LN6-Rules", 1, &mut moved).is_err(), "a board that changed shows");
}

/// F5 and G9: the rg error shows its programs and its command row, and no time, as it
/// failed in under 0.1 s.
#[test]
fn the_rg_error_shows_its_programs() {
    let command = "rg -n 'Exec=(imv' ~/.local/share/applications";
    let mut error = indented_rows(&[
        ("  ", &format!("\u{2717} $ {command}  exit 2 \u{b7} 0.0s")),
        ("    ", "regex parse error:"),
    ]);
    correct_lanes("LN6-Fail", 9, &mut error).unwrap();
    assert_eq!(
        joined(&error),
        [
            "  \u{2717} rg  exit 2".to_owned(),
            format!("      $ {command}"),
            "    regex parse error:".to_owned()
        ]
    );
}
