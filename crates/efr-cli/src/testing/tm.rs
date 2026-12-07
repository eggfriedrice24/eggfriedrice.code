//! The TM boards against the output of the Lanes build, for the old design tests. A TM
//! board draws the rows of a turn before the lanes. Each row that the Lanes build
//! changes in a known way is compared in its new form, made from the row of the board:
//!
//! - a row of work stands 2 columns in (the spec row "Columns");
//! - a row of work in the folded form shows no time under 2 s (the spec row "Times");
//! - the done row shows no tokens (`efr history --verbose` does);
//! - the changes row names the base names of the files;
//! - one blank row stands under the prompt line and one after the done row.
//!
//! The undo line of a TM board (`changed 4 files ... · efr undo reverts this turn`)
//! becomes the changes row, whose text the board cannot give: the tests of the changes
//! row own it, and this check leaves the pair out. The fold of reads of a TM board
//! (`✓ read 4 files  a.rs, b.rs, c.rs (+1)`) is the run of folded calls of the Lanes
//! build (`format::fold`), whose tests own it: the TM tests play turns with no mode, so
//! nothing folds, and this check leaves out the board's row with the row of each read
//! that it stands for. Any other row compares as the board draws it.

use efr_render::Glyphs;
use efr_test_support::design::{Depth, Frame, Look, Row, Segment, expect};

use super::bare;

/// The mark of a cut row.
const MORE: &str = Glyphs::UNICODE.more;

/// What [`lanes`] gives: the rows of the board in the Lanes form, the rows of `real`
/// that stand for them, and for each the number of its row in `real`.
pub(crate) struct Lanes {
    pub(crate) frame: Frame,
    pub(crate) real: String,
    pub(crate) rows: Vec<usize>,
}

/// Rows `start..end` of `frame` in `depth`, in the Lanes form where `real` has it,
/// paired with the rows of `real`. `real` has a row more for each blank row that Lanes
/// adds; those rows go.
pub(crate) fn lanes(
    frame: &Frame,
    start: usize,
    end: usize,
    real: &str,
    depth: Depth,
) -> Result<Lanes, String> {
    let board = expect(frame, depth).map_err(|error| error.to_string())?;
    let drawn: Vec<&Row> =
        board.rows.get(start..end).ok_or("the range is not in the frame")?.iter().collect();
    let written: Vec<&str> = real.split_inclusive('\n').collect();
    let stands: usize = drawn.iter().map(|row| written_rows(&row.text)).sum();
    let mut extra = written.len().saturating_sub(stands);
    let mut rows = Vec::new();
    let mut kept = String::new();
    let mut numbers = Vec::new();
    let mut at = 0;
    // The rows of reads that a fold row of the board stands for, still to leave out.
    let mut reads = 0;
    for (number, row) in written.into_iter().enumerate() {
        // NOTE: the label of a long command stands for the row of the board that draws
        // the whole command: the tests of naming own it.
        if row == super::NAMED {
            at += 1;
            continue;
        }
        let text = bare(row);
        let text = text.trim_end_matches('\n').trim_end();
        if reads > 0 && read_row(text) {
            reads -= 1;
            continue;
        }
        if let Some(count) = drawn.get(at).and_then(|next| folded_reads(&next.text))
            && read_row(text)
        {
            at += 1;
            reads = count - 1;
            continue;
        }
        let next = drawn.get(at);
        // NOTE: a blank row of Lanes where the board draws a row: under the prompt
        // line, after the done row.
        if extra > 0 && text.is_empty() && next.is_none_or(|next| !next.text.trim().is_empty()) {
            extra -= 1;
            continue;
        }
        let Some(next) = next else {
            kept.push_str(row);
            continue;
        };
        at += 1;
        if undo_line(&next.text) {
            continue;
        }
        rows.push(lanes_row(next, text));
        kept.push_str(row);
        numbers.push(number);
    }
    // NOTE: the rows of the board that no row of `real` stands for stay, so the check
    // says that they are missing. No row of `real` stands for them.
    for row in drawn.iter().skip(at) {
        rows.push((*row).clone());
        numbers.push(usize::MAX);
    }
    let mut frame = board;
    frame.rows = rows;
    Ok(Lanes { frame, real: kept, rows: numbers })
}

/// The count of the reads of the fold row of a TM board, such as 4 for `✓ read 4 files
/// a.rs, b.rs, c.rs (+1)`; `None` for another row.
fn folded_reads(text: &str) -> Option<usize> {
    let mut words = text.split_whitespace();
    let (_mark, read, count, files) = (words.next()?, words.next()?, words.next()?, words.next()?);
    let count: usize = count.parse().ok()?;
    (read == "read" && files == "files" && count > 1).then_some(count)
}

/// The rows that efr writes for the row of a TM board whose text is `text`, in a turn
/// with no mode: one for each read of a fold row of reads, else one.
pub(crate) fn written_rows(text: &str) -> usize {
    folded_reads(text).unwrap_or(1)
}

/// True for the row of one read that efr wrote: `✓ read <path>`.
fn read_row(text: &str) -> bool {
    text.split_whitespace().nth(1) == Some("read")
}

/// True for the undo line of a TM board, which the changes row replaces.
fn undo_line(text: &str) -> bool {
    let text = text.trim_start();
    (text.starts_with("changed ") || text.starts_with("moved "))
        && text.contains("efr undo reverts this turn")
}

/// `row` of the board in the form whose text is `text`, the row that efr wrote: the
/// first of the forms that Lanes can give it; the row as drawn, or in the lane when
/// `text` stands there, when none is.
fn lanes_row(row: &Row, text: &str) -> Row {
    let forms = [row.clone(), untimed(row), untokened(row), base_named(row, text)];
    let in_lane: Vec<Row> = forms.iter().map(laned).collect();
    // NOTE: a row of work cut at the room of the lane: the board's row, in the lane,
    // cut where the written row ends with `…`.
    let columns = text.chars().count();
    let cuts: Vec<Row> = in_lane
        .iter()
        .filter(|form| text.ends_with(MORE) && form.text.chars().count() >= columns)
        .map(|form| cut(&unmarked(form), columns))
        .collect();
    let mut all = forms.iter().chain(in_lane.iter()).chain(cuts.iter());
    if let Some(found) = all.find(|form| form.text.trim_end() == text) {
        return found.clone();
    }
    if text.starts_with("  ") && !row.text.starts_with("  ") && !row.text.trim().is_empty() {
        return laned(row);
    }
    row.clone()
}

/// `row` 2 columns in, in the lane.
fn laned(row: &Row) -> Row {
    if row.text.trim().is_empty() {
        return row.clone();
    }
    let mut row = row.clone();
    row.segments.insert(0, Segment { text: "  ".to_owned(), look: Look::default() });
    row.text = format!("  {}", row.text);
    row
}

/// `row` with the text of `segments` again.
fn joined(mut row: Row) -> Row {
    row.segments.retain(|segment| !segment.text.is_empty());
    row.text = row.segments.iter().map(|segment| segment.text.as_str()).collect();
    row
}

/// `row` without a time under 2 s after two spaces, such as `  0.4s`.
fn untimed(row: &Row) -> Row {
    let mut row = row.clone();
    let short = |text: &str| {
        text.trim()
            .strip_suffix('s')
            .and_then(|number| number.parse::<f64>().ok())
            .is_some_and(|seconds| seconds < 2.0)
    };
    let Some(at) = row.segments.iter().position(|segment| short(&segment.text)) else {
        return row;
    };
    row.segments.remove(at);
    if let Some(gap) = at.checked_sub(1).and_then(|before| row.segments.get_mut(before)) {
        gap.text = gap.text.strip_suffix("  ").unwrap_or(&gap.text).to_owned();
    }
    joined(row)
}

/// `row` without the `…` of a cut at its end.
fn unmarked(row: &Row) -> Row {
    let mut row = row.clone();
    if let Some(last) = row.segments.last_mut() {
        last.text = last.text.strip_suffix(MORE).unwrap_or(&last.text).to_owned();
    }
    joined(row)
}

/// `row` cut to `columns` with `…` in the look of the last cell that stays, as a row of
/// work is cut at the room of the lane.
fn cut(row: &Row, columns: usize) -> Row {
    let mut row = row.clone();
    let mut left = columns.saturating_sub(1);
    let mut kept = Vec::new();
    for mut segment in std::mem::take(&mut row.segments) {
        let count = segment.text.chars().count();
        if count <= left {
            left -= count;
            kept.push(segment);
            continue;
        }
        segment.text = segment.text.chars().take(left).collect();
        segment.text.push_str(MORE);
        kept.push(segment);
        break;
    }
    row.segments = kept;
    joined(row)
}

/// `row` without the tokens of a done row: its parts `1.1k out` and `cache 91%`.
fn untokened(row: &Row) -> Row {
    let mut row = row.clone();
    let separator = format!(" {} ", Glyphs::UNICODE.separator);
    for segment in &mut row.segments {
        if !segment.text.contains(" out") {
            continue;
        }
        let parts: Vec<&str> = segment
            .text
            .split(separator.as_str())
            .filter(|part| !part.ends_with(" out") && !part.starts_with("cache "))
            .collect();
        segment.text = parts.join(&separator);
    }
    // NOTE: a cost with no part left leaves no gap after the word.
    let mut row = joined(row);
    if row.segments.last().is_some_and(|last| last.text == "  ") {
        row.segments.pop();
    }
    joined(row)
}

/// `row`, a line of the changed files of a turn, with the base names of its files. The
/// changes row names them in the order of the calls that changed them, which a board
/// does not know, so it can name other files first: when `written` names as many base
/// names with the same count of the rest, the row takes its names. The tests of the
/// changes row own the names and their order.
fn base_named(row: &Row, written: &str) -> Row {
    let text = row.text.trim_start();
    let counted = text.split(' ').next().is_some_and(|count| count.parse::<u32>().is_ok());
    if !counted || !text.contains(" changed  ") {
        return row.clone();
    }
    let mut row = row.clone();
    if let Some(names) = row.segments.last_mut() {
        let (list, more) = names.text.split_once(" (+").unwrap_or((names.text.as_str(), ""));
        let base: Vec<&str> =
            list.split(", ").map(|name| name.rsplit('/').next().unwrap_or(name)).collect();
        let shown = written.rsplit("  ").next().unwrap_or_default();
        let (shown, rest) = shown.split_once(" (+").unwrap_or((shown, ""));
        let same = shown.split(", ").count() == base.len() && rest == more;
        let list = if same { shown.to_owned() } else { base.join(", ") };
        names.text = if more.is_empty() { list } else { format!("{list} (+{more}") };
    }
    joined(row)
}

/// The rows that a board draws for `depth` in the range of a check, as a number of rows.
pub(crate) fn bounds(frame: &Frame, range: impl std::ops::RangeBounds<usize>) -> (usize, usize) {
    use std::ops::Bound;
    let start = match range.start_bound() {
        Bound::Included(&n) => n,
        Bound::Excluded(&n) => n + 1,
        Bound::Unbounded => 0,
    };
    let end = match range.end_bound() {
        Bound::Included(&n) => n + 1,
        Bound::Excluded(&n) => n,
        Bound::Unbounded => frame.rows.len(),
    };
    (start, end)
}
