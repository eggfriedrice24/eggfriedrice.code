//! The Lanes boards of round 7 and 8 (`LN7-<board>` and `LN8-<board>`, r017 slice 2):
//! the frames that stay, by number and caption, and the corrections G1 to G5 and G7 of
//! the plan of slice 2 (section 6.2), with G12, which puts the `↪` row of LN8-Pickup in
//! the lane, and G13, which wraps the title and the rows of the quarantine card in
//! LN8-Floor as every card does. G6 corrects a board of round 5, in
//! [`super::correct_lanes`].
//!
//! A board draws today's look and the options that lost next to the one that won, so
//! only the frames of [`KEPT`] stay. Each kept frame names its caption: when a board is
//! drawn again and its frames move, the export stops with the frame that moved.

use anyhow::{Context as _, bail};
use serde_json::{Value as Json, json};

use super::{replace_text, segs_mut, text_of};

/// The frames of each LN7 and LN8 board that stay, as number and caption. AP-Floor is
/// a board of the phone, which is not exported.
pub(crate) const KEPT: &[(&str, &[(u64, &str)])] = &[
    (
        "LN7-Attach",
        &[
            (1, "The reason of as a path \u{b7} 100"),
            (2, "The reason of as a path \u{b7} 100 \u{b7} NO_COLOR"),
            (3, "The reason of as a path \u{b7} 60"),
            (4, "The reason of as a path \u{b7} 60 \u{b7} NO_COLOR"),
            (5, "Several files \u{b7} 100"),
            (6, "Several files \u{b7} 100 \u{b7} NO_COLOR"),
            (7, "Several files \u{b7} 60"),
            (8, "Several files \u{b7} 60 \u{b7} NO_COLOR"),
            (9, "Clipboard \u{b7} waiting \u{b7} 100"),
            (10, "Clipboard \u{b7} waiting \u{b7} 100 \u{b7} NO_COLOR"),
            (11, "Clipboard \u{b7} waiting \u{b7} 60"),
            (12, "Clipboard \u{b7} waiting \u{b7} 60 \u{b7} NO_COLOR"),
            (13, "Clipboard \u{b7} denied \u{b7} 100"),
            (14, "Clipboard \u{b7} denied \u{b7} 100 \u{b7} NO_COLOR"),
            (15, "Clipboard \u{b7} denied \u{b7} 60"),
            (16, "Clipboard \u{b7} denied \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN7-Calls",
        &[
            // 1: the reviewer in the live zone and in the end row.
            (2, "Live \u{b7} recommended"),
            (3, "Live \u{b7} 60"),
            (4, "Live \u{b7} NO_COLOR"),
            (6, "End row \u{b7} recommended"),
            (7, "End row \u{b7} NO_COLOR"),
            // 2: the allow row at 60, option C.
            (11, "C \u{b7} reviewer leads; the asked path is cut in its middle \u{b7} recommended"),
            (12, "C \u{b7} NO_COLOR"),
            // 3: the refusal of a line of several commands (G1).
            (13, "100"),
            (14, "60 \u{b7} the short form"),
            (15, "60 \u{b7} NO_COLOR"),
            // 4: the sandbox row names a bus view.
            (16, "-v \u{b7} 100"),
            (17, "-v \u{b7} 60"),
            (18, "-v \u{b7} NO_COLOR"),
            // 5: full mode skips the questions.
            (19, "full \u{b7} 100"),
            (20, "full \u{b7} 60"),
            (21, "full \u{b7} NO_COLOR"),
            // 6: a long output in `,last` and `-v` (G7).
            (23, "100"),
            (24, "60"),
            (25, "NO_COLOR"),
        ],
    ),
    (
        "LN7-Copy",
        &[
            (1, "Copied \u{b7} 100"),
            (2, "Copied \u{b7} 100 \u{b7} NO_COLOR"),
            (3, "Copied \u{b7} 60"),
            (4, "Copied \u{b7} 60 \u{b7} NO_COLOR"),
            (5, "Not supported \u{b7} 100"),
            (6, "Not supported \u{b7} 100 \u{b7} NO_COLOR"),
            (7, "Not supported \u{b7} 60"),
            (8, "Not supported \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN7-Ends",
        &[
            (2, "Refs only \u{b7} 100"),
            (3, "Refs only \u{b7} 100 \u{b7} NO_COLOR"),
            (4, "Refs only \u{b7} 60"),
            (5, "Refs only \u{b7} 60 \u{b7} NO_COLOR"),
            (6, "Scratch \u{b7} A nothing \u{b7} recommended"),
            (7, "A \u{b7} 60"),
            (10, "A \u{b7} NO_COLOR"),
            // Another program (G5).
            (11, "Another program \u{b7} A name it \u{b7} recommended"),
            (12, "A \u{b7} 60"),
            (13, "A \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN7-Models",
        &[
            (1, "efr models \u{b7} 100"),
            (2, "efr models \u{b7} 100 \u{b7} NO_COLOR"),
            (3, "efr models \u{b7} 60"),
            (4, "efr models \u{b7} 60 \u{b7} NO_COLOR"),
            (5, "efr models \u{b7} 60 \u{b7} ASCII, NO_COLOR"),
        ],
    ),
    (
        "LN7-Notices",
        &[
            // At the next prompt (G4).
            (3, "At the next prompt \u{b7} 100"),
            (4, "At the next prompt \u{b7} 100 \u{b7} NO_COLOR"),
            (5, "At the next prompt \u{b7} 60"),
            (6, "At the next prompt \u{b7} 60 \u{b7} NO_COLOR"),
            (7, "At the next prompt \u{b7} 60 \u{b7} ASCII, NO_COLOR"),
            (8, "At a waiting prompt \u{b7} 100"),
            (9, "At a waiting prompt \u{b7} 100 \u{b7} NO_COLOR"),
            (10, "At a waiting prompt \u{b7} 60"),
            (11, "At a waiting prompt \u{b7} 60 \u{b7} NO_COLOR"),
            (12, "The limit of this conversation \u{b7} 100"),
            (13, "The limit of this conversation \u{b7} 100 \u{b7} NO_COLOR"),
            (14, "The limit of this conversation \u{b7} 60"),
            (15, "The limit of this conversation \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN7-Status",
        &[
            (1, "Status row, own turn \u{b7} 100"),
            (2, "Status row, own turn \u{b7} 100 \u{b7} NO_COLOR"),
            (3, "Status row, own turn \u{b7} 60"),
            (4, "Status row, own turn \u{b7} 60 \u{b7} NO_COLOR"),
            (5, "Waiting prompt \u{b7} A the corner \u{b7} 100"),
            (6, "Waiting prompt \u{b7} A the corner \u{b7} 100 \u{b7} NO_COLOR"),
            (7, "Waiting prompt \u{b7} A the corner \u{b7} 60"),
            (8, "Waiting prompt \u{b7} A the corner \u{b7} 60 \u{b7} NO_COLOR"),
            // The fallback with no corner.
            (9, "Waiting prompt \u{b7} B a row above the prompt \u{b7} 100"),
            (10, "Waiting prompt \u{b7} B a row above the prompt \u{b7} 100 \u{b7} NO_COLOR"),
            (11, "Waiting prompt \u{b7} B a row above the prompt \u{b7} 60"),
            (12, "Waiting prompt \u{b7} B a row above the prompt \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN7-Wake",
        &[
            (4, "Finished \u{b7} 100"),
            (5, "Finished \u{b7} 100 \u{b7} NO_COLOR"),
            (6, "Finished \u{b7} 60"),
            (7, "Finished \u{b7} 60 \u{b7} NO_COLOR"),
            (8, "Longer than its room \u{b7} 100"),
            (9, "Longer than its room \u{b7} 100 \u{b7} NO_COLOR"),
            (10, "Longer than its room \u{b7} 60"),
            (11, "Longer than its room \u{b7} 60 \u{b7} NO_COLOR"),
            (12, "Failed \u{b7} 100"),
            (13, "Failed \u{b7} 100 \u{b7} NO_COLOR"),
            (14, "Failed \u{b7} 60"),
            (15, "Failed \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN8-Ends",
        &[
            (
                2,
                "B \u{b7} a muted row below, as the another program row of LN7-Ends \u{b7} \
                 recommended",
            ),
            (3, "B \u{b7} NO_COLOR"),
            (5, "B \u{b7} 60"),
            (6, "B \u{b7} 60 \u{b7} NO_COLOR"),
            (9, "B \u{b7} reverts 2, and the muted row \u{b7} recommended"),
            (10, "B \u{b7} NO_COLOR"),
            (12, "B \u{b7} 60"),
            (13, "B \u{b7} 60 \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN8-Floor",
        &[
            // 1: the question with the reviewer off.
            (1, "Git settings \u{b7} today, unchanged"),
            (
                2,
                "A new folder \u{b7} A the kind in the title, the path in the row \u{b7} \
                 recommended",
            ),
            (3, "A \u{b7} NO_COLOR"),
            (5, "Both kinds \u{b7} A"),
            (6, "Git settings \u{b7} 60"),
            (7, "A \u{b7} 60"),
            (8, "A \u{b7} 60 \u{b7} NO_COLOR"),
            (9, "Both kinds \u{b7} 60"),
            (10, "A \u{b7} answered"),
            (11, "A \u{b7} answered \u{b7} 60"),
            // 2: a stopped job, in the lanes form.
            (13, "Git settings \u{b7} lanes form (LN7-Notices)"),
            (14, "A new folder \u{b7} recommended"),
            (15, "NO_COLOR"),
            (16, "Both kinds"),
            (17, "Git settings \u{b7} 60"),
            (18, "A new folder \u{b7} 60"),
            (19, "60 \u{b7} ASCII, NO_COLOR"),
        ],
    ),
    (
        "LN8-Pickup",
        &[
            (3, "A \u{b7} the mode in the \u{21aa} row \u{b7} 100"),
            (4, "A \u{b7} the mode in the \u{21aa} row \u{b7} 100 \u{b7} NO_COLOR"),
            (5, "A \u{b7} the mode in the \u{21aa} row \u{b7} 60"),
            (6, "A \u{b7} the mode in the \u{21aa} row \u{b7} 60 \u{b7} NO_COLOR"),
            (7, "A \u{b7} the mode in the \u{21aa} row \u{b7} 60 \u{b7} ASCII, NO_COLOR"),
            (8, "Same mode: no mode part \u{b7} 100"),
            (9, "Same mode: no mode part \u{b7} 100 \u{b7} NO_COLOR"),
            (10, "Same mode: no mode part \u{b7} 60"),
            (11, "Same mode: no mode part \u{b7} 60 \u{b7} NO_COLOR"),
            // Full mode.
            (
                12,
                "A \u{b7} the \u{21aa} row has no mode part; the fallback row stays \u{b7} \
                 recommended",
            ),
            (13, "A \u{b7} 60"),
            (14, "A \u{b7} NO_COLOR"),
        ],
    ),
    (
        "LN8-Refusals",
        &[
            // 1: the rows of a refused delete.
            (2, "Rows \u{b7} A the condition takes the place of the parenthesis \u{b7} 100"),
            (
                3,
                "Rows \u{b7} A the condition takes the place of the parenthesis \u{b7} 100 \
                 \u{b7} NO_COLOR",
            ),
            (4, "Rows \u{b7} A the condition takes the place of the parenthesis \u{b7} 60"),
            (
                5,
                "Rows \u{b7} A the condition takes the place of the parenthesis \u{b7} 60 \
                 \u{b7} NO_COLOR",
            ),
            (8, "Two variables or more \u{b7} 100"),
            (9, "Two variables or more \u{b7} 100 \u{b7} NO_COLOR"),
            (10, "Two variables or more \u{b7} 60"),
            (11, "Two variables or more \u{b7} 60 \u{b7} NO_COLOR"),
            (12, "In a turn \u{b7} 100"),
            (13, "In a turn \u{b7} 100 \u{b7} NO_COLOR"),
            (14, "In a turn \u{b7} 60"),
            (15, "In a turn \u{b7} 60 \u{b7} NO_COLOR"),
            // 2: the cut of a long command.
            (18, "100 \u{b7} the first command is cut in its middle already"),
            (19, "60 \u{b7} the command is cut in its middle, then the parenthesis goes"),
            (20, "60 \u{b7} NO_COLOR"),
            (21, "40 \u{b7} the command keeps its first cells, the condition is short"),
            (22, "40 \u{b7} NO_COLOR"),
            // 3: an interrupted call.
            (24, "A \u{b7} the mark and the word in the row's own place \u{b7} recommended"),
            (25, "A \u{b7} NO_COLOR"),
            (26, "A \u{b7} ASCII, NO_COLOR"),
            (27, "A \u{b7} 60"),
            (28, "A \u{b7} 60 \u{b7} NO_COLOR"),
            (29, "A \u{b7} 60 \u{b7} ASCII"),
        ],
    ),
];

/// True for a board of round 7 or 8.
pub(crate) fn owns(board: &str) -> bool {
    board.starts_with("LN7-") || board.starts_with("LN8-")
}

/// The caption of frame `frame` of `board` when the frame stays.
fn kept(board: &str, frame: u64) -> Option<&'static str> {
    KEPT.iter()
        .find(|(kept, _)| *kept == board)
        .and_then(|(_, frames)| frames.iter().find(|(number, _)| *number == frame))
        .map(|(_, caption)| *caption)
}

/// True when frame `frame` of `board` does not stay.
pub(crate) fn dropped(board: &str, frame: u64) -> bool {
    kept(board, frame).is_none()
}

/// Checks the caption of a kept frame, then makes the corrections of the plan of slice
/// 2 on it.
pub(crate) fn correct(board: &str, frame: u64, json: &mut Json) -> anyhow::Result<()> {
    let want = kept(board, frame).with_context(|| format!("{board} {frame} is not kept"))?;
    let caption = json["caption"].as_str().unwrap_or_default();
    if caption != want {
        bail!("{board} {frame} has the caption {caption:?}, not {want:?}: the board moved");
    }
    let cols = json["cols"].as_u64().context("a frame has no width")?;
    let rows = json["rows"].as_array_mut().context("a frame has no rows")?;
    match (board, frame) {
        // G1: a call row is one row (decision D38), so the refusal does not wrap: the
        // label is cut, and the reason stays whole.
        ("LN7-Calls", 13..=15) => one_row_refusal(rows, cols)?,
        // G2: an SVG is a text file, so it goes as a path with no reason: its row and
        // its `@` leave the frame.
        ("LN7-Attach", 1..=4) => {
            let at = row_at(rows, "  @ image logo.svg ")?;
            rows.remove(at);
            let prompt = rows
                .iter_mut()
                .flat_map(segs_mut)
                .find(|seg| seg["t"].as_str().is_some_and(|t| t.ends_with(" @logo.svg")))
                .context("no prompt with @logo.svg")?;
            let text = prompt["t"].as_str().unwrap_or_default().trim_end_matches(" @logo.svg");
            prompt["t"] = json!(text);
        }
        // G3: one `@` row per file when a file has a reason (decision D24); at 60 the
        // reason of the pano row goes on the next row at column 4.
        ("LN7-Attach", 5..=8) => one_row_per_file(rows, cols)?,
        // G4: a held notice rides in the turn as the row of its source event, so the
        // turn frames lose its row; the frames of a waiting prompt keep it.
        ("LN7-Notices", 3..=7) => {
            let at = row_at(rows, "  \u{b7} job j7 waits ")
                .or_else(|_| row_at(rows, "  - job j7 waits "))?;
            rows.remove(at);
            while rows.get(at).is_some_and(|row| text_of(row).starts_with("    the hourly")) {
                rows.remove(at);
            }
        }
        // G5: efr sees only a file in a root of the turn (the limit L6 of slice 1).
        ("LN7-Ends", 11 | 13) => replace_text(
            rows,
            "1 file changed by another program \u{b7} ~/Pictures/shot.png \u{b7} efr undo \
             leaves it",
            "1 file changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves it",
        )?,
        // G7: a time over 1 minute writes its seconds with two digits.
        ("LN7-Calls", 23..=25) => replace_text(rows, " \u{b7} 3m 2s", " \u{b7} 3m 02s")?,
        // G12: the `↪` row of a pick-up stands in the lane (D24).
        ("LN8-Pickup", 3..=14) => pickup_in_lane(rows, cols)?,
        // G13: a text row of a card goes on two columns further in (TM-Questions 11),
        // and the title goes on after its last word that fits.
        ("LN8-Floor", 7 | 8) => card_text_goes_on(rows)?,
        ("LN8-Floor", 9) => {
            card_text_goes_on(rows)?;
            replace_text(
                rows,
                "keep the git settings and the new folder that",
                "keep the git settings and the new folder that the last",
            )?;
            replace_text(rows, "the last command made", "command made")?;
        }
        _ => {}
    }
    Ok(())
}

/// The end of the row of a new folder in the card of LN8-Floor 1 at 60 columns, which
/// goes on in the next row.
const GOES_ON: &str = "moved to quarantine";

/// G13: the row that a text row of the quarantine card goes on in stands 2 columns
/// further in than the rows of the card, at column 6, as the card writes every text row
/// that goes on (TM-Questions 11). The board draws it at column 4. In LN8-Floor 9 the
/// title also goes on after its last word that fits (`... folder that the last`, then
/// `command made`), as the card cuts every title; the board cuts it 2 words earlier.
fn card_text_goes_on(rows: &mut [Json]) -> anyhow::Result<()> {
    let mut found = false;
    for row in rows.iter_mut().filter(|row| text_of(row) == format!("    {GOES_ON}")) {
        let indent = segs_mut(row).next().context("a row has no segments")?;
        indent["t"] = json!("      ");
        found = true;
    }
    if !found {
        bail!("no card row that goes on with {GOES_ON:?}");
    }
    Ok(())
}

/// The index of the first row whose text starts with `start`.
fn row_at(rows: &[Json], start: &str) -> anyhow::Result<usize> {
    rows.iter()
        .position(|row| text_of(row).starts_with(start))
        .with_context(|| format!("no row that starts with {start:?}"))
}

/// G1: the refusal row and the row that it wrapped onto become one row, with the label
/// cut as the plan gives it: by the cut of a label in a row of work, after its last
/// whole word that fits.
fn one_row_refusal(rows: &mut Vec<Json>, cols: u64) -> anyhow::Result<()> {
    let label = "enable rex and check that it runs";
    // NOTE: at 100 the label has 25 cells after the first part of the reason, and the
    // word `that` does not fit: the row has 4 cells less than the plan drew.
    let cut = if cols >= 100 {
        "enable rex and check\u{2026}"
    } else {
        "enable rex and check that\u{2026}"
    };
    let at = row_at(rows, "  ! enable rex")?;
    let wrapped = rows.get(at + 1).map(text_of).context("the refusal does not wrap")?;
    rows.remove(at + 1);
    replace_text(&mut rows[at..=at], label, cut)?;
    let last = segs_mut(&mut rows[at]).last().context("a refusal row has no text")?;
    let text = format!("{}{wrapped}", last["t"].as_str().unwrap_or_default());
    last["t"] = json!(text);
    Ok(())
}

/// G12: the `↪` row of a pick-up moves 2 columns in, into the lane, where the view
/// writes it, as it writes every row of work and the `↪` head row of LN7-Wake (r016).
/// In a window of 60 columns the lane has 58 cells, so the row with no mode part (59
/// cells) also drops its place, by the drop order of the board: the age, then `in app`.
/// In ASCII the mark `=>` takes one cell more, so at 60 columns the title is cut in its
/// middle at its words, the last step of that order. And as a row of the lane, it has no
/// blank row between it (or the fallback row under it) and the first call, as
/// TM-Endings 2 and LN7-Wake draw it.
fn pickup_in_lane(rows: &mut Vec<Json>, cols: u64) -> anyhow::Result<()> {
    let at = row_at(rows, "\u{21aa} picked up ").or_else(|_| row_at(rows, "=> picked up "))?;
    let blank = rows[at..]
        .iter()
        .position(|row| text_of(row).is_empty())
        .context("no blank row after the pick-up row")?;
    rows.remove(at + blank);
    let ascii = text_of(&rows[at]).starts_with("=>");
    let row = &mut rows[at];
    if ascii && cols < 100 {
        // NOTE: the mark `=>` takes 2 cells, so the shortest row is 59 cells: the
        // title is cut in its middle at its words.
        replace_text(
            std::slice::from_mut(row),
            " picked up \"fix the proxy test\"",
            " picked up \"fix the...test\"",
        )?;
    }
    if cols < 100 {
        let place =
            segs_mut(row).find(|seg| seg["t"].as_str().is_some_and(|t| t.ends_with("\" in app")));
        if let Some(seg) = place {
            let text = seg["t"].as_str().unwrap_or_default().trim_end_matches(" in app").to_owned();
            seg["t"] = json!(text);
        }
    }
    let segs = row["segs"].as_array_mut().context("a row has no segments")?;
    segs.insert(0, json!({"t": "  "}));
    Ok(())
}

/// G3: the one `@` row of several files becomes one row per file, in the look of the
/// first.
fn one_row_per_file(rows: &mut Vec<Json>, cols: u64) -> anyhow::Result<()> {
    let at = row_at(rows, "  @ image shot.png ")?;
    let end = rows[at..]
        .iter()
        .position(|row| text_of(row).is_empty())
        .map_or(rows.len(), |rest| at + rest);
    let look = rows[at]["segs"][1].clone();
    let row = |indent: &str, text: &str| {
        let mut seg = look.clone();
        seg["t"] = json!(text);
        json!({"segs": [{"t": indent}, seg], "fill": null, "live": false, "dim": false})
    };
    let mut files =
        vec![row("  ", "@ image shot.png 1920x1080 2.1 MB"), row("  ", "@ pdf report.pdf 3.4 MB")];
    if cols >= 100 {
        files.push(row("  ", "@ image pano.png 30000x4000 41 MB as a path \u{b7} too many pixels"));
    } else {
        files.push(row("  ", "@ image pano.png 30000x4000 41 MB"));
        files.push(row("    ", "as a path \u{b7} too many pixels"));
    }
    rows.splice(at..end, files);
    Ok(())
}

#[cfg(test)]
mod tests;
