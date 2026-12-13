//! The TM boards against the output of the Lanes build, for the old design tests. A TM
//! board draws the rows of a turn before the lanes. Each row that the Lanes build
//! changes in a known way is compared in its new form, made from the row of the board:
//!
//! - a row of work stands 2 columns in (the spec row "Columns");
//! - a row of work in the folded form shows no time under 2 s (the spec row "Times");
//! - the done row shows no tokens (`efr history --verbose` does);
//! - the changes row names the base names of the files, also where the board names
//!   none, as `efr history` names them now;
//! - a row that does not fit is cut at the room of the lane or at the width of the
//!   window, never at another column;
//! - the row of a file tool shows its path muted, as its word is;
//! - the row of a refused call shows its command muted, as its `$` is (LN7-Calls 5);
//! - the lines under a real error are muted, as its time is (LN6-Fail 9 and 10);
//! - a call moved to a job says `moved to job j4` in the text role, and the row of its
//!   job names its output only: `job j4 · $SCRATCH/jobs/j4.out` (LN5-Long 2);
//! - one blank row stands under the prompt line, and none after the done row;
//! - the last line of `efr history` names what `--verbose` adds in the Lanes build.
//!
//! The line of an answer of a TM board (`✓ allowed · network (github.com)`) is the `?`
//! and `›` rows of the spec row "Questions" between blank rows, whose tests own them
//! (`last-*`): this check leaves out the board's row with the two rows written for it.
//!
//! The undo line of a TM board (`changed 4 files ... · efr undo reverts this turn`)
//! becomes the changes row, whose text the board cannot give: the tests of the changes
//! row own it, and this check leaves the pair out. The fold of reads of a TM board
//! (`✓ read 4 files  a.rs, b.rs, c.rs (+1)`) is the run of folded calls of the Lanes
//! build (`format::fold`), whose tests own it: the TM tests play turns with no mode, so
//! nothing folds, and this check leaves out the board's row with the row of each read
//! that it stands for. Any other row compares as the board draws it.

use efr_render::Glyphs;
use efr_test_support::design::{Depth, Frame, Ink, Look, Row, Segment, expect};

use super::bare;

/// The mark of a cut row.
const MORE: &str = Glyphs::UNICODE.more;

/// The widths at which a written row of a frame `cols` wide can end with a cut: a row
/// of work at the room of the lane after the lane (`format::lane_room`, D22), and a
/// row of the live zone or a notice at the width of the window.
fn cut_widths(cols: u16, depth: Depth) -> [usize; 2] {
    let lane = crate::format::lane_options(&super::design_options(depth, cols));
    [crate::format::lane_room(&lane).saturating_add(crate::format::LANE), usize::from(cols)]
}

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
    let cuts = cut_widths(frame.cols, depth);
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
    // The `›` row of an answer whose `?` row stood for the board's line of the answer.
    let mut answered = false;
    // True while the written rows are the lines under a real error. NOTE: a check that
    // starts at a plain line of output starts under the error that a board cut off
    // (TM-Legend 9, TM-Sequence 8).
    let mut tail = drawn.first().is_some_and(|first| plain_output(first));
    for (number, row) in written.into_iter().enumerate() {
        // NOTE: the label of a long command stands for the row of the board that draws
        // the whole command: the tests of naming own it.
        if row == super::NAMED {
            tail = drawn.get(at).is_some_and(|next| error_row(&next.text));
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
        if answered && answer_row(text) {
            answered = false;
            continue;
        }
        if drawn.get(at).is_some_and(|next| answer_line(&next.text)) && question_row(text) {
            at += 1;
            answered = true;
            continue;
        }
        let next = drawn.get(at);
        // NOTE: a blank row of Lanes where the board draws a row: under the prompt line.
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
        // NOTE: the lines under a real error are muted (LN6-Fail 9 and 10); the board
        // may draw them under the row of another frame, so the written rows tell.
        tail = (tail && under_error(text)) || error_row(text);
        let named = with_names(next, text, muted_look(depth));
        let next = named.as_ref().unwrap_or(next);
        if tail && under_error(text) {
            rows.push(lanes_row(&muted(next, muted_look(depth)), text, cuts));
        } else {
            rows.push(lanes_row(next, text, cuts));
        }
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

/// True for the written row of a real error, `  ✗ $ make  exit 2 · 1.5s`, whose lines
/// follow it.
fn error_row(text: &str) -> bool {
    let text = text.trim_start();
    let failed = text.starts_with(Glyphs::UNICODE.failed) || text.starts_with(Glyphs::ASCII.failed);
    failed && (text.contains("  exit ") || text.contains("  failed"))
}

/// True for a written line of output under the row of a call: 4 columns in, in the
/// lane, and no command row.
fn under_error(text: &str) -> bool {
    text.starts_with("    ") && !text.trim_start().starts_with("$ ")
}

/// True for a row of a TM board that is a line of output in the text role: 4 columns
/// in, on no tint, all of it in the look of the text.
fn plain_output(row: &Row) -> bool {
    row.text.starts_with("    ")
        && row.fill.is_none()
        && row
            .segments
            .iter()
            .all(|segment| segment.text.trim().is_empty() || segment.look == Look::default())
}

/// The look of the muted role in `depth`, as the boards draw it.
fn muted_look(depth: Depth) -> Look {
    match depth {
        Depth::TrueColor => Look { fg: Ink::Rgb(0x86, 0x95, 0xb7), ..Look::default() },
        _ => Look { dim: true, ..Look::default() },
    }
}

/// `row` with the segments in the look of the text in `look`, as a muted row.
fn muted(row: &Row, look: Look) -> Row {
    let mut row = row.clone();
    for segment in &mut row.segments {
        if segment.look == Look::default() && !segment.text.trim().is_empty() {
            segment.look = look;
        }
    }
    row
}

/// `row` of a call that the user moved to a job, `→ $ cargo test  moved to job j4 after
/// 42s`, with `  moved to job j4` in the text role (LN5-Long 2); `None` for another
/// row.
fn moved(row: &Row) -> Option<Row> {
    let at = row.segments.iter().position(|segment| segment.text.contains("  moved to job "))?;
    let segment = &row.segments[at];
    let start = segment.text.find("  moved to job ")?;
    let words_end =
        segment.text[start + 2..].find(" after ").map_or(segment.text.len(), |end| start + 2 + end);
    let (before, rest) = segment.text.split_at(start);
    let (words, after) = rest.split_at(words_end - start);
    let mut row = row.clone();
    let look = segment.look;
    row.segments.splice(
        at..=at,
        [
            Segment { text: before.to_owned(), look },
            Segment { text: words.to_owned(), look: Look::default() },
            Segment { text: after.to_owned(), look },
        ],
    );
    Some(joined(row))
}

/// The row of a job that the user moved, `job j4 · output $SCRATCH/jobs/j4.out · ends in
/// 60 min`, as `job j4 · $SCRATCH/jobs/j4.out`; `None` for another row.
fn moved_job(row: &Row) -> Option<Row> {
    let text = row.text.trim_start();
    if !text.starts_with("job ") || text.contains(" started ") {
        return None;
    }
    let ends = format!(" {} ends in ", Glyphs::UNICODE.separator);
    let mut row = row.clone();
    for segment in &mut row.segments {
        segment.text = segment.text.replacen(" output ", " ", 1);
        if let Some(at) = segment.text.find(&ends) {
            segment.text.truncate(at);
        }
    }
    Some(joined(row))
}

/// True for the line of an answer of a TM board, `✓ allowed · network (github.com)`,
/// which the `?` and `›` rows replace.
fn answer_line(text: &str) -> bool {
    let mut words = text.split_whitespace().skip(1);
    matches!(words.next(), Some("allowed" | "denied" | "answered"))
}

/// True for the `?` row of a question that efr wrote, at column 0.
fn question_row(text: &str) -> bool {
    text.starts_with(&format!("{} ", Glyphs::UNICODE.question))
        || text.starts_with(&format!("{} ", Glyphs::ASCII.question))
}

/// True for the `›` row of an answer that efr wrote, at column 0.
fn answer_row(text: &str) -> bool {
    text.starts_with(&format!("{} ", Glyphs::UNICODE.prompt))
        || text.starts_with(&format!("{} ", Glyphs::ASCII.prompt))
}

/// The last line of `efr history` on a TM board in the words of the Lanes build;
/// `None` for another row.
fn verbose_adds(row: &Row) -> Option<Row> {
    const BOARD: &str = "efr history --verbose adds the output tails and the tokens of each turn";
    const LANES: &str =
        "efr history --verbose adds the whole commands, the output lines, the diffs and the tokens";
    if row.text.trim() != BOARD {
        return None;
    }
    let mut row = row.clone();
    for segment in &mut row.segments {
        segment.text = segment.text.replacen(BOARD, LANES, 1);
    }
    Some(joined(row))
}

/// True for the undo line of a TM board, which the changes row replaces.
fn undo_line(text: &str) -> bool {
    let text = text.trim_start();
    (text.starts_with("changed ") || text.starts_with("moved "))
        && text.contains("efr undo reverts this turn")
}

/// `row` of the board in the form whose text is `text`, the row that efr wrote: the
/// first of the forms that Lanes can give it; the row as drawn, or in the lane when
/// `text` stands there, when none is. `cuts` are the widths of [`cut_widths`].
fn lanes_row(row: &Row, text: &str, cuts: [usize; 2]) -> Row {
    // NOTE: a muted path, the words of a move and the row of a moved job are the only
    // form of their rows, so each form takes them.
    let row = &muted_refusal(&muted_path(row));
    let row = &moved(row)
        .or_else(|| moved_job(row))
        .or_else(|| verbose_adds(row))
        .unwrap_or_else(|| row.clone());
    let forms = [row.clone(), untimed(row), untokened(row), base_named(row, text)];
    let in_lane: Vec<Row> = forms.iter().map(laned).collect();
    // NOTE: a row cut at its room: the board's row, in the lane, cut at one of the
    // widths of the test, never where the written row happens to end.
    let cut_rows: Vec<Row> = if text.ends_with(MORE) {
        in_lane
            .iter()
            .flat_map(|form| {
                let wide = form.text.chars().count();
                cuts.into_iter()
                    .filter(move |&columns| wide >= columns)
                    .map(move |columns| cut(&unmarked(form), columns))
            })
            .collect()
    } else {
        Vec::new()
    };
    let mut all = forms.iter().chain(in_lane.iter()).chain(cut_rows.iter());
    if let Some(found) = all.find(|form| form.text.trim_end() == text) {
        return found.clone();
    }
    if text.starts_with("  ") && !row.text.starts_with("  ") && !row.text.trim().is_empty() {
        return laned(row);
    }
    row.clone()
}

/// `row` 2 columns in, in the lane. A row on a tint, a row of a diff, keeps it under
/// the lane too (`format::lane_rows`).
fn laned(row: &Row) -> Row {
    if row.text.trim().is_empty() {
        return row.clone();
    }
    let mut row = row.clone();
    let bg = row.segments.first().map(|first| first.look.bg).unwrap_or_default();
    let look = Look { bg, ..Look::default() };
    row.segments.insert(0, Segment { text: "  ".to_owned(), look });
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

/// The words of the row of a file tool, after its mark.
const FILE_WORDS: [&str; 5] = ["edit", "write", "delete", "move", "patch"];

/// `row`, the row of a file tool such as `✓ edit crates/a.rs  +5 -1`, with its path in
/// the look of its word, muted (LN5-Imv 2: `edit packages/desktop.txt`). The counts keep
/// their colours.
fn muted_path(row: &Row) -> Row {
    let mut row = row.clone();
    let done = row.text.trim_start().starts_with(Glyphs::UNICODE.ok);
    let word =
        row.segments.iter().take(4).position(|segment| FILE_WORDS.contains(&segment.text.trim()));
    let Some(word) = word.filter(|_| done) else {
        return row;
    };
    let look = row.segments[word].look;
    let rest = row.segments.split_off(word + 1);
    let mut muting = true;
    for segment in rest {
        if !muting || segment.look != Look::default() {
            muting &= counts_at(&segment.text).is_none();
            row.segments.push(segment);
            continue;
        }
        // NOTE: without colour the counts can share the segment of the path; the gap
        // of spaces before them keeps its look.
        let end = counts_at(&segment.text).unwrap_or(segment.text.len());
        muting = end == segment.text.len();
        let (path, tail) = segment.text.split_at(end);
        let (lead, path) = path.split_at(path.len() - path.trim_start().len());
        let (path, gap) = path.split_at(path.trim_end().len());
        row.segments.push(Segment { text: lead.to_owned(), look: segment.look });
        row.segments.push(Segment { text: path.to_owned(), look });
        row.segments.push(Segment { text: format!("{gap}{tail}"), look: segment.look });
    }
    joined(row)
}

/// `row`, the row of a refused call such as `! $ curl x  refused · network`, with what
/// the call does in the muted look of its `$` or of its reason (LN7-Calls 5:
/// `! $ rm -rf ~  refused · deletes ~ (your home directory)`).
fn muted_refusal(row: &Row) -> Row {
    let mut row = row.clone();
    if !row.text.trim_start().starts_with(Glyphs::UNICODE.refused) {
        return row;
    }
    let Some(word) = row.segments.iter().position(|segment| segment.text.trim() == "refused")
    else {
        return row;
    };
    let muted = row.segments[..word]
        .iter()
        .find(|segment| segment.text.trim() == "$")
        .or_else(|| row.segments.get(word + 2).filter(|reason| reason.look != Look::default()))
        .map(|segment| segment.look);
    let Some(look) = muted else {
        return row;
    };
    let rest = row.segments.split_off(1);
    for (at, segment) in rest.into_iter().enumerate() {
        if at + 1 >= word || segment.look != Look::default() || segment.text.trim().is_empty() {
            row.segments.push(segment);
            continue;
        }
        let text = segment.text.as_str();
        let (lead, words) = text.split_at(text.len() - text.trim_start().len());
        let (words, gap) = words.split_at(words.trim_end().len());
        row.segments.push(Segment { text: lead.to_owned(), look: segment.look });
        row.segments.push(Segment { text: words.to_owned(), look });
        row.segments.push(Segment { text: gap.to_owned(), look: segment.look });
    }
    joined(row)
}

/// Where the counts of a row of a file tool start in `text`, with the spaces before
/// them: at a `+` or a `-` after a space or at the start.
fn counts_at(text: &str) -> Option<usize> {
    let signs = ['+', '-', '\u{2212}'];
    if text.trim_start().starts_with(signs) {
        return Some(0);
    }
    text.find(" +").or_else(|| text.find(" -")).or_else(|| text.find(" \u{2212}")).map(|at| {
        // NOTE: the gap is all the spaces before the sign.
        text[..at].trim_end().len()
    })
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
/// does not know, so it can name other files first. The row takes the names of
/// `written` only when they are the same files in another order: the same count, the
/// same count of the rest, each name once, and no more names outside the board's list
/// than the rest hides (with no rest, the same set). The tests of the changes row own
/// the order.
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
        let named: Vec<&str> = shown.split(", ").collect();
        let distinct: std::collections::HashSet<&str> = named.iter().copied().collect();
        let hidden: usize =
            more.split(' ').next().and_then(|count| count.parse().ok()).unwrap_or(0);
        let outside = named.iter().filter(|name| !base.contains(name)).count();
        let same = named.len() == base.len()
            && distinct.len() == named.len()
            && rest == more
            && outside <= hidden;
        let list = if same { shown.to_owned() } else { base.join(", ") };
        names.text = if more.is_empty() { list } else { format!("{list} (+{more}") };
    }
    joined(row)
}

/// `row`, a changes row of a TM board that names no file (`1 file changed  +5 -3`), with
/// the names that efr wrote after its counts in `look`, the muted look; `None` for
/// another row or when efr wrote no names.
fn with_names(row: &Row, written: &str, look: Look) -> Option<Row> {
    let text = row.text.trim_start();
    let counted = text.split(' ').next().is_some_and(|count| count.parse::<u32>().is_ok());
    if !counted || !text.contains(" changed  ") || text.split("  ").count() > 2 {
        return None;
    }
    let names = written.trim_start().split("  ").nth(2)?;
    let mut row = row.clone();
    row.segments.push(Segment { text: "  ".to_owned(), look: Look::default() });
    row.segments.push(Segment { text: names.to_owned(), look });
    Some(joined(row))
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
