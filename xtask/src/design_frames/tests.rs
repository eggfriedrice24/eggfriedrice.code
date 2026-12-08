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
    assert!(LANES_KEPT.iter().all(|(board, _)| board.starts_with("LN")));
    assert_eq!(depth_of("LN6-Fail", 2, Some("NO_COLOR \u{b7} 100")), (Depth::NoColor, Some(1)));
    assert_eq!(depth_of("LN6-Fail", 3, Some("ASCII, 16 colours")), (Depth::Ansi16, None));
}

#[test]
fn a_wrapped_first_command_goes_on_at_column_eight() {
    let mut rows = indented_rows(&[
        ("      ", "$ cargo clippy -p efr-daemon --all-targets -- -D"),
        ("      ", "warnings"),
        ("    ", "+         if a &&"),
        ("      ", "b() {"),
    ]);
    correct_lanes("LN6-Full", 2, &mut rows).unwrap();
    assert_eq!(
        joined(&rows),
        [
            "      $ cargo clippy -p efr-daemon --all-targets -- -D",
            "        warnings",
            "    +         if a &&",
            "      b() {"
        ],
        "only the row after a command row moves; the rest of a diff row stays"
    );
    let mut none = indented_rows(&[("      ", "$ ls")]);
    assert!(correct_lanes("LN6-Full", 2, &mut none).is_err(), "a board that changed shows");
}

#[test]
fn the_hint_under_an_open_view_of_ctrl_o_says_less() {
    let hint = |last: &str| {
        let text =
            format!("enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o {last}");
        indented_rows(&[("      ", "$ cargo test"), ("      ", "x"), ("\u{203a}   ", &text)])
    };
    for frame in [3, 4, 6, 7] {
        let mut rows = hint("all");
        correct_lanes("LN6-Full", frame, &mut rows).unwrap();
        assert_eq!(joined(&rows)[2], joined(&hint("less"))[2], "frame {frame}");
    }
    let mut none = indented_rows(&[("      ", "$ ls")]);
    assert!(correct_lanes("LN6-Full", 6, &mut none).is_err(), "a board that changed shows");
}

#[test]
fn the_long_turn_starts_with_four_checks_and_the_rg_error_shows_its_programs() {
    let mut rows = vec![json!({"segs": [
        {"t": "  "}, {"t": "\u{2713}"}, {"t": " "}, {"t": "3 checks  "}, {"t": "read x"},
        {"t": " (+1)"}
    ]})];
    correct_lanes("LN5-Long", 2, &mut rows).unwrap();
    assert_eq!(joined(&rows), ["  \u{2713} 4 checks  read x (+2)"]);
    let command = "rg -n 'Exec=(imv' ~/.local/share/applications";
    let mut error = indented_rows(&[
        ("  ", &format!("\u{2717} $ {command}  exit 2 \u{b7} 0.0s")),
        ("    ", "regex parse error:"),
    ]);
    correct_lanes("LN6-Fail", 9, &mut error).unwrap();
    assert_eq!(
        joined(&error),
        [
            "  \u{2717} rg  exit 2 \u{b7} 0.0s".to_owned(),
            format!("      $ {command}"),
            "    regex parse error:".to_owned()
        ]
    );
    let mut live =
        indented_rows(&[("  ", "find where rex gets started"), ("", "  0.4s   ctx 38%")]);
    correct_lanes("LN6-Rules", 3, &mut live).unwrap();
    assert_eq!(joined(&live)[1], "  3s   ctx 38%");
    let mut moved = indented_rows(&[("  ", "  1.2s   ctx 38%")]);
    assert!(correct_lanes("LN6-Rules", 3, &mut moved).is_err(), "a board that changed shows");
}
