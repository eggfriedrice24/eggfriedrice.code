//! `cargo xtask design-frames`: the frames of the terminal design as test fixtures.
//!
//! It reads the frames that the design boards export (`frames/TM-<board>.jsonl` under
//! the design folder, `research/terminal-design` by default, which git ignores) and
//! the design system (`boards/tokens.json`), and writes
//! `crates/efr-test-support/fixtures/design/TM-<board>.jsonl`, which is checked in. The
//! tests read only the fixture: `efr_test_support::design`.
//!
//! What it does to each frame:
//!
//! - It resolves each token of the design system to what a terminal shows: `#rrggbb`
//!   in a truecolor frame, the ANSI slot in a frame of 16 colours, nothing in a
//!   `NO_COLOR` frame. The token `fg` is the terminal's own foreground, so it is left
//!   out. A segment drawn in the colour of the background (`fg: bg`) is reverse video
//!   of its background colour, as an SGR 7 shows it.
//! - It names the depth of each frame and, for a frame that draws another frame of its
//!   board in another depth, that frame (`variant_of`).
//! - It drops the notes of the boards and the frames that lose: today's look, the
//!   structured long turn, the home marks that were not chosen, the removed lines and
//!   the light frames.
//! - It makes the corrections of the build spec (section 2.3): no live row for the
//!   reasoning, the detail at the end of the status row, the diff sign at column 2, the
//!   scope `app`, a blank row between calls and prose, one row for each read in `efr
//!   history`, and mock names only (the repository is public); and the corrections of
//!   the web board (the build spec of web search, 4.5): only the five rows of a run of
//!   searches and of the OpenAI steps, and no row of today's end line. One correction
//!   of the plan of r017 slice 2 is made on a TM board: the status row says `reviewer
//!   checks` while the reviewer judges, as the newer board LN7-Calls 1 draws it, and
//!   its detail is cut to the room that is left (G10).
//!
//! A row keeps the line breaks of the board, so a test gives mock Markdown with a line
//! break at the end of each prose row.
//!
//! The Lanes boards of rounds 5 and 6 (`LN5-<board>` and `LN6-<board>`, from
//! `--from research/r016-lanes`, whose export maps the palette of those boards to the
//! tokens) go through the same steps. A Lanes board draws the rounds that lost next to
//! the one that won, so only the frames of [`LANES_KEPT`] stay, and the light frames
//! go. Two corrections of the Lanes build plan (r016, section 0.3) are made here: a
//! lane note at 60 columns keeps every word that fits (F4, in the talk of rex and in
//! the long turn of 0.0.17), and a real error with no
//! purpose and a long command shows its programs and its command row (F5). The boards
//! of 0.0.17 (LN5-Imv, LN5-Long, LN6-Depths, LN6-Full and LN6-Rules, "0.0.17 fix") draw
//! the other corrections of r016 themselves (F1, F2, F6, F10 and F11). One correction of
//! the plan of slice 2 (section 6.1) is made here too: the allow row of the imv turn
//! leads with the reviewer, as the newer board LN7-Calls draws it (G6). One more makes
//! two boards agree: the command row of the imv write at 60 columns is cut after its
//! last whole word that fits, as LN6-Rex 4 cuts the rex probe (G8). And the rg error
//! of LN6-Fail 9 failed in under 0.1 s, so its row has no time (G9, D14 of slice 2).
//! The rex probe of LN6-Rules 1 and 2 had the view of the session bus, so `-v` writes
//! its `sandbox:` row under its command, as LN7-Calls 4 draws it (G11, D6 of slice 2).
//!
//! The Lanes boards of rounds 7 and 8 (`LN7-<board>` and `LN8-<board>`, r017 slice 2,
//! from the same folder) keep the frames of `r017::KEPT`, each by number and caption.
//! The corrections of the plan of slice 2 (section 6.2) are made in `r017`: a refusal
//! of a line of several commands is one row with its label cut (G1); an SVG goes as a
//! path with no reason, so its `@` row goes (G2); several files with a reason get one
//! `@` row each (G3); a held notice has no row of its own in the turn (G4); the file of
//! another program is a file in a root (G5); and a time over 1 minute writes its
//! seconds with two digits (G7). G6 is in the corrections of the round 5 boards above.
//! One more makes LN8-Pickup agree with the other boards: its `↪` row stands in the
//! lane, 2 columns in, as the `↪` head row of LN7-Wake does, so at 60 columns the row
//! with no mode part drops `in app` too (in ASCII, whose mark is wider, the title is cut
//! at its words), and no blank row stands between it and the first call (G12, D24 of
//! slice 2).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use anyhow::{Context as _, bail};
use serde_json::{Map, Value as Json, json};

use crate::output;

/// Where the fixtures go, from the root of the repository.
const OUT: &str = "crates/efr-test-support/fixtures/design";

/// The design folder, from the root of the repository, when `--from` is not given.
const DEFAULT_FROM: &str = "research/terminal-design";

/// The ANSI slot of each token of the design system in its terminal theme.
const SLOTS: &[(&str, u8)] = &[
    ("bg_light", 0),
    ("red", 1),
    ("green", 2),
    ("yellow", 3),
    ("blue", 4),
    ("purple", 5),
    ("cyan", 6),
    ("comment", 8),
    ("red_bright", 9),
    ("green_bright", 10),
    ("yellow_bright", 11),
    ("blue_bright", 12),
    ("purple_bright", 13),
    ("cyan_bright", 14),
    ("fg_bright", 15),
];

/// Tokens that are the terminal's own foreground in 16 colours: the text and the
/// punctuation of code (TM-Code: "punctuation in the default foreground").
const DEFAULT_FOREGROUND: &[&str] = &["fg", "fg_dark"];

/// The depth of a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Depth {
    TrueColor,
    Ansi16,
    NoColor,
}

impl Depth {
    fn name(self) -> &'static str {
        match self {
            Depth::TrueColor => "truecolor",
            Depth::Ansi16 => "ansi16",
            Depth::NoColor => "nocolor",
        }
    }
}

/// The prefixes of the boards that become fixtures: the terminal design, and the Lanes
/// boards of rounds 5 to 8.
const BOARDS: &[&str] = &["TM-", "LN5-", "LN6-", "LN7-", "LN8-"];

/// The frames of each Lanes board that stay: the newest round of each subject, with no
/// light frame. A board that is not named here loses every frame: `LN5-Full`,
/// `LN5-Rex`, `LN5-Rules` and `LN5-Talk` are drawn again in round 6.
pub(crate) const LANES_KEPT: &[(&str, &[u64])] = &[
    // The questions of the long turn and a fold with no purpose, in 16 colours and
    // without colour.
    ("LN5-Depths", &[1, 2, 7, 8]),
    // Frame 13, `rg` with exit 2 and a hidden stderr as a real error, lost in round 6.
    ("LN5-Fail", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 14]),
    ("LN5-Imv", &[2, 4]),
    // The long turn at 100 and 60, and the only frame with the approval of the push: the
    // push asks in `cautious` (the fixed board of 0.0.17).
    ("LN5-Long", &[2, 3, 5]),
    ("LN6-Depths", &[1, 2, 4, 5]),
    ("LN6-Fail", &[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11]),
    ("LN6-Full", &[2, 3, 4, 5, 6, 7]),
    ("LN6-Rex", &[2, 4]),
    ("LN6-Rules", &[1, 2, 3]),
    ("LN6-Talk", &[1, 2]),
];

/// The frames that the fixture leaves out (spec 2.3), by board and number.
fn dropped(board: &str, frame: u64) -> bool {
    if r017::owns(board) {
        return r017::dropped(board, frame);
    }
    if board.starts_with("LN") {
        return !LANES_KEPT.iter().any(|(kept, frames)| *kept == board && frames.contains(&frame));
    }
    match board {
        // Today's look.
        "TM-BeforeAfter" => matches!(frame, 1 | 2),
        // Today's look, quiet without the thought row, and the structured long turn.
        "TM-LongTurn" => matches!(frame, 1 | 2 | 5 | 6),
        // The home marks that were not chosen, and the lines that were removed.
        "TM-Scope" => matches!(frame, 12..=16 | 20),
        // The light frames.
        "TM-Depths" => matches!(frame, 13..=16),
        // Today's look: the rows that break when the window gets narrower.
        "TM-Narrow" => matches!(frame, 1 | 2 | 5 | 6 | 9 | 10 | 13 | 14 | 17 | 18 | 21 | 22),
        _ => false,
    }
}

/// The depth of a frame and the frame of its board that it draws in another depth.
pub(crate) fn depth_of(board: &str, frame: u64, caption: Option<&str>) -> (Depth, Option<u64>) {
    match (board, frame) {
        ("TM-Depths", 1..=4) => (Depth::TrueColor, None),
        ("TM-Depths", 5..=8) => (Depth::Ansi16, Some(frame - 4)),
        ("TM-Depths", 9..=12) => (Depth::NoColor, Some(frame - 8)),
        ("TM-Calls", 18) => (Depth::Ansi16, Some(17)),
        ("TM-Calls", 19) => (Depth::NoColor, Some(17)),
        ("TM-Code" | "TM-Diffs", 2) => (Depth::Ansi16, Some(1)),
        ("TM-Code" | "TM-Diffs", 3) => (Depth::NoColor, Some(1)),
        ("TM-Questions", 9) => (Depth::Ansi16, Some(1)),
        ("TM-Questions", 10) => (Depth::NoColor, Some(1)),
        // The model's question (0.0.12): its card (15) and its end lines (22).
        ("TM-Questions", 20) => (Depth::Ansi16, Some(15)),
        ("TM-Questions", 21) => (Depth::NoColor, Some(15)),
        ("TM-Questions", 25) => (Depth::Ansi16, Some(22)),
        ("TM-Questions", 26) => (Depth::NoColor, Some(22)),
        ("TM-Markdown", 2) => (Depth::NoColor, Some(1)),
        ("TM-Web", 11) => (Depth::NoColor, Some(10)),
        // The fold rows of the quiet rule without colour (Lanes, rounds 5 and 6).
        ("LN5-Fail" | "LN6-Fail", 2) => (Depth::NoColor, Some(1)),
        ("LN5-Fail", 7) => (Depth::NoColor, Some(6)),
        ("LN6-Fail", 6) => (Depth::NoColor, Some(5)),
        _ => {
            let caption = caption.unwrap_or_default();
            if caption.contains("16 colours") {
                (Depth::Ansi16, None)
            } else if caption.contains("NO_COLOR") {
                (Depth::NoColor, None)
            } else {
                (Depth::TrueColor, None)
            }
        }
    }
}

pub(crate) fn run(
    root: &Path,
    from: Option<PathBuf>,
    tokens: Option<PathBuf>,
) -> anyhow::Result<bool> {
    let from = from.unwrap_or_else(|| root.join(DEFAULT_FROM));
    // NOTE: a folder of boards with no tokens of its own, such as the Lanes boards,
    // takes the tokens of the design folder.
    let tokens = tokens.unwrap_or_else(|| {
        let own = from.join("boards/tokens.json");
        if own.exists() { own } else { root.join(DEFAULT_FROM).join("boards/tokens.json") }
    });
    let tokens = read_tokens(&tokens)?;
    let frames_dir = from.join("frames");
    let mut boards: Vec<PathBuf> = std::fs::read_dir(&frames_dir)
        .with_context(|| format!("reading {}", frames_dir.display()))?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.extension().is_some_and(|ext| ext == "jsonl")
                && path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .is_some_and(|name| BOARDS.iter().any(|prefix| name.starts_with(prefix)))
        })
        .collect();
    boards.sort();
    let out = root.join(OUT);
    std::fs::create_dir_all(&out).with_context(|| format!("creating {}", out.display()))?;
    let mut written = 0;
    for path in boards {
        let board = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .context("a board file has no name")?
            .to_owned();
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        let mut lines = Vec::new();
        for line in text.lines().filter(|line| !line.trim().is_empty()) {
            let mut frame: Json = serde_json::from_str(line)
                .with_context(|| format!("a frame of {board} is not JSON"))?;
            let number = frame["frame"].as_u64().context("a frame has no number")?;
            if dropped(&board, number) {
                continue;
            }
            correct(&board, number, &mut frame)?;
            let resolved = resolve(&board, number, &frame, &tokens)?;
            lines.push(escape_dashes(&serde_json::to_string(&resolved)?));
        }
        if lines.is_empty() {
            continue;
        }
        let target = out.join(format!("{board}.jsonl"));
        std::fs::write(&target, lines.join("\n") + "\n")
            .with_context(|| format!("writing {}", target.display()))?;
        written += 1;
    }
    output::line(&format!("design-frames: wrote {written} boards to {OUT}"));
    Ok(true)
}

/// `json` with each em dash and en dash written as a JSON escape: a frame keeps the
/// board's text, and the file keeps the tidy rule of the repository (no dash but the
/// hyphen-minus).
pub(crate) fn escape_dashes(json: &str) -> String {
    json.replace('\u{2014}', "\\u2014").replace('\u{2013}', "\\u2013")
}

/// The hex of each colour token of the design system, aliases resolved.
fn read_tokens(path: &Path) -> anyhow::Result<BTreeMap<String, String>> {
    let text =
        std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let json: Json = serde_json::from_str(&text)?;
    let list = json["color"]["tokens"].as_array().context("tokens.json has no color.tokens")?;
    let raw: BTreeMap<String, String> = list
        .iter()
        .filter_map(|token| {
            Some((token["name"].as_str()?.to_owned(), token["value"].as_str()?.to_owned()))
        })
        .collect();
    let mut out = BTreeMap::new();
    for (name, value) in &raw {
        let mut value = value.clone();
        // An alias such as `{fg}` names another token.
        for _ in 0..4 {
            match value.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) {
                Some(alias) => value = raw.get(alias).cloned().unwrap_or_default(),
                None => break,
            }
        }
        if value.starts_with('#') {
            out.insert(name.clone(), value.to_ascii_lowercase());
        }
    }
    Ok(out)
}

/// The corrections of spec 2.3, on the frame as the board exports it.
pub(crate) fn correct(board: &str, frame: u64, json: &mut Json) -> anyhow::Result<()> {
    if r017::owns(board) {
        r017::correct(board, frame, json)?;
    }
    let rows = json["rows"].as_array_mut().context("a frame has no rows")?;
    if board.starts_with("LN") {
        correct_lanes(board, frame, rows)?;
    }
    match (board, frame) {
        // No live row for the reasoning (DECISIONS.md: the boards lose).
        ("TM-Live", 3) => {
            rows.remove(0);
        }
        ("TM-Sequence", 3) => {
            rows.remove(1);
        }
        // Today's sticky line.
        ("TM-Scope", 17) => {
            rows.remove(0);
        }
        // The rejected looks of the web board: the folded run of searches (frame 3) and
        // the rows of a find (frame 5) (DECISIONS-web 3: never folded; a find gets no
        // row).
        ("TM-Web", 3 | 5) => {
            rows.truncate(5);
        }
        // Today's end line.
        ("TM-Web", 13) => {
            rows.remove(0);
        }
        // G10: the state says who decides, `reviewer checks`, as the newer board
        // LN7-Calls 1 draws it (A5 of the plan of r017 slice 2). The band stays over the
        // 3rd to the 5th character, which both words share. The longer state leaves 6
        // columns less for the detail, which is cut at its end to fit 100 columns.
        ("TM-Live", 6) => {
            replace_text(rows, "wing", "wer checks")?;
            replace_text(
                rows,
                "  write ~/.local/share/efr/sessions.db   ",
                "  write ~/.local/share/efr/sess\u{2026}   ",
            )?;
        }
        _ => {}
    }
    // The detail of the status row stands last (DECISIONS.md), after three spaces, and
    // so does a note (`no data for 25s`, `away`, `on the phone`, what the reviewer
    // reviews): the boards of the web search round draw both after the scope, and the
    // user chose that order on 2026-11-12.
    if matches!(
        (board, frame),
        ("TM-Live", 2 | 3 | 5 | 6 | 9 | 10 | 12 | 14 | 25 | 26) | ("TM-Sequence", 2 | 3)
    ) {
        for row in rows.iter_mut() {
            move_detail_last(row);
        }
    }
    // A project of the examples is `app` (DECISIONS.md).
    if matches!((board, frame), ("TM-Live", 8 | 14)) {
        for row in rows.iter_mut() {
            for seg in segs_mut(row) {
                if seg["t"] == "efr" {
                    seg["t"] = json!("app");
                }
            }
        }
    }
    // The diff sign at column 2, as the Diffs board and the Legend draw it (spec 2.2).
    if matches!(
        (board, frame),
        ("TM-Sequence", 8) | ("TM-BeforeAfter", 4) | ("TM-Depths", 1 | 5 | 9)
    ) {
        for row in rows.iter_mut() {
            sign_at_column_two(row);
        }
    }
    // One blank row between a run of calls and prose: the Calls board wins (spec 2.2).
    if (board, frame) == ("TM-Scope", 21) {
        for at in [17, 10, 2] {
            rows.insert(at, json!({"segs": [], "fill": null, "live": false, "dim": false}));
        }
    }
    // `efr history` lists each read, and its last line does not promise the reasoning
    // (spec 3.3).
    if (board, frame) == ("TM-Commands", 4) {
        history_reads(rows)?;
    }
    // Mock names only: the repository is public.
    for row in rows.iter_mut() {
        for seg in segs_mut(row) {
            if let Some(text) = seg["t"].as_str() {
                seg["t"] = json!(mock_names(text));
            }
        }
    }
    Ok(())
}

/// The corrections of the Lanes build plan (r016, section 0.3) and of the plan of r017
/// slice 2 (section 6.1) on a Lanes frame.
pub(crate) fn correct_lanes(board: &str, frame: u64, rows: &mut Vec<Json>) -> anyhow::Result<()> {
    match (board, frame) {
        // F4: the first lane note at 60 keeps every word that fits in 59 columns, in
        // the talk of rex and in the long turn of 0.0.17.
        ("LN6-Talk", 2) => replace_text(
            rows,
            "I start with where rex could be started from: the\u{2026}",
            "I start with where rex could be started from: the units,\u{2026}",
        )?,
        ("LN5-Long", 5) => replace_text(
            rows,
            "The steer goes into pending while finish() already\u{2026}",
            "The steer goes into pending while finish() already runs,\u{2026}",
        )?,
        // F5: a real error with no purpose and a command over 40 columns shows its
        // programs in the text role, and its command row under it. G9: the call failed
        // in under 0.1 s, so its row shows no time (D14 of the plan of slice 2).
        ("LN6-Fail", 9) => {
            let command = "rg -n 'Exec=(imv' ~/.local/share/applications";
            if text_of(&rows[0]) != format!("  \u{2717} $ {command}  exit 2 \u{b7} 0.0s") {
                bail!("{board} {frame}: the row of the error changed");
            }
            rows[0] = json!({"segs": [
                {"t": "  "},
                {"t": "\u{2717}", "fg": "red", "bold": true},
                {"t": " "},
                {"t": "rg  "},
                {"t": "exit 2", "fg": "red"}
            ], "fill": null, "live": false, "dim": false});
            let row = json!({"segs": [
                {"t": "      "},
                {"t": format!("$ {command}"), "fg": "comment"}
            ], "fill": null, "live": false, "dim": false});
            rows.insert(1, row);
        }
        // G11: the probe of rex had the view of the session bus, so `-v` writes its
        // `sandbox:` row under its command, as LN7-Calls 4 draws it for the next call
        // of the turn (D6 of the plan of slice 2). At 60 it wraps at its words.
        ("LN6-Rules", 1 | 2) => {
            let Some(at) = rows.iter().position(|row| text_of(row) == "    ~/.cargo/bin/rex")
            else {
                bail!("{board} {frame}: no output row of the rex probe");
            };
            let cut = REX_TRACE.find(" no network").context("the trace names its network")?;
            let trace = if frame == 1 {
                vec![REX_TRACE]
            } else {
                vec![&REX_TRACE[..cut], &REX_TRACE[cut + 1..]]
            };
            for (n, text) in trace.into_iter().enumerate() {
                let row = json!({"segs": [{"t": "    "}, {"t": text, "fg": "comment"}],
                    "fill": null, "live": false, "dim": false});
                rows.insert(at + n, row);
            }
        }
        // G6: the allow row of the imv turn leads with the reviewer, as LN7-Calls 1 and
        // 2 C draw it, and at 60 columns it keeps the path that efr opened and cuts the
        // asked path in its middle.
        ("LN5-Imv", 2 | 4) => {
            replace_text(rows, " allowed ", " reviewer allowed ")?;
            remove_text(rows, " \u{b7} reviewer")?;
            if frame == 4 {
                replace_text(
                    rows,
                    "\u{b7} write ~/\u{2026}/.config/imv/config)",
                    "\u{b7} write ~/.config (for ~/\u{2026}/config)",
                )?;
                // G8: the command row at 60 is cut after its last whole word that
                // fits, as the rex probe at 60 cuts its command (LN6-Rex 4).
                replace_text(
                    rows,
                    "$ mkdir -p ~/.config/imv\u{2026}",
                    "$ mkdir -p ~/.config/imv && cat\u{2026}",
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// The `sandbox:` row of a call with the view of the session bus in a project (G11).
const REX_TRACE: &str =
    "sandbox: writes in the project, $SCRATCH, private /tmp; no network; session bus view";

/// The text of a row of a frame: its segments joined.
fn text_of(row: &Json) -> String {
    row["segs"].as_array().into_iter().flatten().filter_map(|seg| seg["t"].as_str()).collect()
}

/// Puts `to` in place of the first segment whose text is `from`; an error when no
/// segment is, so a board that changed shows.
fn replace_text(rows: &mut [Json], from: &str, to: &str) -> anyhow::Result<()> {
    for row in rows.iter_mut() {
        for seg in segs_mut(row) {
            if seg["t"] == from {
                seg["t"] = json!(to);
                return Ok(());
            }
        }
    }
    bail!("no segment {from:?} to correct")
}

/// Removes the first segment whose text is `text`; an error when no segment is, so a
/// board that changed shows.
fn remove_text(rows: &mut [Json], text: &str) -> anyhow::Result<()> {
    for row in rows.iter_mut() {
        let Some(segs) = row["segs"].as_array_mut() else { continue };
        if let Some(at) = segs.iter().position(|seg| seg["t"] == text) {
            segs.remove(at);
            return Ok(());
        }
    }
    bail!("no segment {text:?} to remove")
}

/// `text` with mock data in place of what names a real person or machine: the user of
/// `[sudo] password for <user>:`, the owner of `<owner>'s iPhone` and a tailnet address
/// (100.x.y.z) become `sam` and `100.64.70.12`.
pub(crate) fn mock_names(text: &str) -> String {
    let mut out = text.to_owned();
    if let Some((before, rest)) = out.split_once("password for ")
        && let Some((_, after)) = rest.split_once(':')
    {
        out = format!("{before}password for sam:{after}");
    }
    if let Some((before, after)) = out.split_once("'s iPhone") {
        let start = before.rfind(' ').map_or(0, |at| at + 1);
        out = format!("{}sam's iPhone{after}", &before[..start]);
    }
    let words: Vec<String> = out
        .split(' ')
        .map(|word| {
            let (address, rest) = word.split_at(
                word.find(|c: char| c != '.' && !c.is_ascii_digit()).unwrap_or(word.len()),
            );
            let parts: Vec<&str> = address.split('.').collect();
            let tailnet = parts.len() == 4
                && parts[0] == "100"
                && parts.iter().all(|part| !part.is_empty() && part.len() <= 3);
            if tailnet { format!("100.64.70.12{rest}") } else { word.to_owned() }
        })
        .collect();
    words.join(" ")
}

fn segs_mut(row: &mut Json) -> impl Iterator<Item = &mut Json> {
    row["segs"].as_array_mut().into_iter().flatten()
}

/// Moves the detail or the note after the state (two spaces, then the text) to the end
/// of a status row, after three spaces.
pub(crate) fn move_detail_last(row: &mut Json) {
    let Some(segs) = row["segs"].as_array_mut() else { return };
    // Only a status row: it starts with the spinner, or the still dot without motion.
    let spinner = segs.first().and_then(|seg| seg["t"].as_str()).is_some_and(|mark| {
        mark.chars().count() == 1
            && mark.chars().all(|c| ('\u{2800}'..='\u{28ff}').contains(&c) || c == '\u{2022}')
    });
    if !spinner {
        return;
    }
    if let Some(at) = segs.iter().position(|seg| seg["t"] == "  ") {
        if at + 1 >= segs.len() {
            return;
        }
        let detail = segs.remove(at + 1);
        segs.remove(at);
        segs.push(json!({"t": "   "}));
        segs.push(detail);
        return;
    }
    // The text stands in one piece with its spaces, such as `  write ~/x   `: the
    // piece keeps the three spaces before the time, and the text goes to the end.
    let padded = |seg: &Json| {
        seg["t"].as_str().is_some_and(|text| {
            text.starts_with("  ") && text.ends_with("   ") && !text.trim().is_empty()
        })
    };
    let Some(at) = segs.iter().position(padded) else { return };
    let mut detail = segs[at].clone();
    let text = detail["t"].as_str().unwrap_or_default().trim().to_owned();
    detail["t"] = json!(text);
    segs[at]["t"] = json!("   ");
    segs.push(json!({"t": "   "}));
    segs.push(detail);
}

/// A diff row whose sign stands at column 1 gets it at column 2.
pub(crate) fn sign_at_column_two(row: &mut Json) {
    let Some(segs) = row["segs"].as_array_mut() else { return };
    let signed = segs.len() > 1
        && segs[0]["t"] == " "
        && (segs[1]["t"] == "+" || segs[1]["t"] == "-")
        && segs[1]["bold"] == true;
    if signed {
        segs[0]["t"] = json!("  ");
    }
}

/// The rows of `efr history` in TM-Commands frame 4: the folded reads become one row
/// each, and the last line names what `--verbose` adds today.
fn history_reads(rows: &mut Vec<Json>) -> anyhow::Result<()> {
    let folded = rows
        .iter()
        .position(|row| {
            row["segs"].as_array().is_some_and(|segs| {
                segs.iter()
                    .any(|seg| seg["t"].as_str().is_some_and(|t| t.starts_with("read 3 files")))
            })
        })
        .context("TM-Commands frame 4 has no folded reads")?;
    let paths = [
        "crates/efr-daemon/src/turn.rs",
        "crates/efr-daemon/src/rpc.rs",
        "crates/efr-daemon/tests/steer.rs",
    ];
    let read_rows: Vec<Json> = paths
        .iter()
        .map(|path| {
            json!({"segs": [
                {"t": "  "},
                {"t": "\u{2713}", "fg": "green"},
                {"t": " "},
                {"t": format!("read {path}"), "fg": "comment"}
            ], "fill": null, "live": false, "dim": false})
        })
        .collect();
    rows.splice(folded..=folded, read_rows);
    let promise =
        "efr history --verbose adds the reasoning, the output tails and the tokens of each call";
    let mut found = false;
    for row in rows.iter_mut() {
        for seg in segs_mut(row) {
            if seg["t"] == promise {
                seg["t"] = json!(
                    "efr history --verbose adds the output tails and the tokens of each turn"
                );
                found = true;
            }
        }
    }
    if !found {
        bail!("TM-Commands frame 4 has no line about --verbose");
    }
    Ok(())
}

/// A frame as the fixture writes it: colours resolved for its depth.
fn resolve(
    board: &str,
    number: u64,
    frame: &Json,
    tokens: &BTreeMap<String, String>,
) -> anyhow::Result<Json> {
    let caption = frame["caption"].as_str();
    let (depth, variant_of) = depth_of(board, number, caption);
    let colour = |token: &str| -> anyhow::Result<Option<Json>> {
        if DEFAULT_FOREGROUND.contains(&token) && depth != Depth::TrueColor || token == "fg" {
            return Ok(None);
        }
        match depth {
            Depth::NoColor => Ok(None),
            Depth::TrueColor => tokens
                .get(token)
                .map(|hex| Some(json!(hex)))
                .with_context(|| format!("{board} {number}: no token {token}")),
            Depth::Ansi16 => SLOTS
                .iter()
                .find(|(name, _)| *name == token)
                .map(|(_, slot)| Some(json!(slot)))
                .with_context(|| format!("{board} {number}: no slot for {token}")),
        }
    };
    let mut rows = Vec::new();
    for row in frame["rows"].as_array().context("a frame has no rows")? {
        let dim_row = row["dim"] == true;
        let mut segs = Vec::new();
        for seg in row["segs"].as_array().into_iter().flatten() {
            let mut out = Map::new();
            out.insert("t".to_owned(), seg["t"].clone());
            let fg = seg["fg"].as_str();
            let bg = seg["bg"].as_str();
            let mut reverse = seg["reverse"] == true;
            let (fg, bg) = if fg == Some("bg") {
                // The terminal's background as the colour of text: reverse video.
                reverse = true;
                (bg, None)
            } else {
                (fg, bg)
            };
            if let Some(fg) = fg.map(colour).transpose()?.flatten() {
                out.insert("fg".to_owned(), fg);
            }
            if let Some(bg) = bg.map(colour).transpose()?.flatten() {
                out.insert("bg".to_owned(), bg);
            }
            for attribute in ["bold", "italic", "underline", "dim", "strike"] {
                if seg[attribute] == true || (attribute == "dim" && dim_row) {
                    out.insert(attribute.to_owned(), json!(true));
                }
            }
            if reverse {
                out.insert("reverse".to_owned(), json!(true));
            }
            segs.push(Json::Object(out));
        }
        let fill = match row["fill"].as_str() {
            Some(token) if depth == Depth::TrueColor => colour(token)?,
            _ => None,
        };
        rows.push(json!({"live": row["live"] == true, "fill": fill, "segs": segs}));
    }
    let fg = tokens.get("fg").cloned().unwrap_or_default();
    Ok(json!({
        "board": board,
        "frame": number,
        "caption": frame["caption"],
        "cols": frame["cols"],
        "depth": depth.name(),
        "variant_of": variant_of,
        "fg": fg,
        "rows": rows,
    }))
}

mod r017;
#[cfg(test)]
mod tests;
