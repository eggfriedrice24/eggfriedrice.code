//! A unified diff as one [`DiffLine`] for each line: its kind, its painted sign, its
//! painted content cut into rows, and the fill of its rows. The seam between the two
//! slices of the terminal look that draw a diff: this crate paints the lines (the
//! colours of each depth), the CLI lays them out (the indent, the sign column, the
//! cut, the `… N more lines` row).
//!
//! The colours of each depth (TM-Diffs 1 to 3, TM-Legend 20, 21): the sign bold in
//! `diff.add` or `diff.remove`; in truecolor the diffed file's syntax colours inside
//! and the row of an added or a removed line on `diff.add.bg` or `diff.remove.bg` (the
//! blend of a truecolor code theme when the palette sets neither); in 16 colours the
//! whole line in the role's colour, with no syntax and no background; without colour a
//! removed line dim. A context line has no fill and, outside truecolor, no colour. A
//! hunk header is whole in `diff.hunk`.

use unicode_segmentation::UnicodeSegmentation as _;

use crate::code::{CodeBlock, CodeStyle, DiffKind, source_lines};
use crate::highlight::ASSETS;
use crate::options::RenderOptions;
use crate::palette::Role;
use crate::style::{
    Line, Painter, Span, Style, expand_tabs, on_fill, push_span, sanitize, sgr_parameters,
};
use crate::width::{WidthMethod, display_width, text_width};

/// What a line of a unified diff is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum DiffLineKind {
    /// A line that starts with `+` inside a hunk.
    Added,
    /// A line that starts with `-` inside a hunk.
    Removed,
    /// A line that starts with a space inside a hunk, or an empty line there.
    Context,
    /// A hunk header, `@@ -a,b +c,d @@` and what follows it.
    Hunk,
    /// Anything else: file headers, `diff --git`, `index`, `\ No newline at end of
    /// file`, and text outside a hunk.
    Other,
}

/// One line of a unified diff, painted.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct DiffLine {
    /// What the line is.
    pub kind: DiffLineKind,
    /// The sign of an added, removed or context line, painted: `+` and `-` bold in
    /// their roles, a context line's space as it is. Empty for any other kind, whose
    /// whole text is in [`rows`](Self::rows).
    pub sign: String,
    /// The rest of the line, painted and cut into rows of at most the options' width,
    /// never at a space: the rows of a line read back as the line. Each row opens and
    /// closes its own SGR state; a row that a cut ends keeps its trailing spaces. At
    /// least one row, which may be empty.
    pub rows: Vec<String>,
    /// The SGR parameters of the background of the line's rows, for a caller that
    /// tints each row under its text: the background of `diff.add.bg` or
    /// `diff.remove.bg`, or the blend of a truecolor code theme when the palette sets
    /// neither. The sign and each span of the rows are on it already, so a reset inside
    /// them does not drop it; the caller writes `ESC [ <fill> m` before its indent and
    /// again before the one cell after the text that ends the tint, then resets before
    /// the newline. It never fills to the edge (TM-Narrow). `None` for other kinds,
    /// and outside truecolor.
    pub fill: Option<String>,
}

/// The lines of the unified diff `diff`, in order, painted for `options`. When the
/// output is not a terminal, each line is one plain row with its sign apart.
///
/// The calls slice lays these lines out under a file edit (2 columns, the sign, one
/// space, the content, the fill); the render slice gives them the design's colours in
/// each depth. A line wider than the width is cut into rows at the width, never at a
/// space, because a diff shows code: the rows of a line read back as the line.
pub fn diff_lines(diff: &str, options: &RenderOptions) -> Vec<DiffLine> {
    let lines = source_lines(diff);
    if !options.is_terminal() {
        return lines.into_iter().map(plain_line).collect();
    }
    let style = CodeStyle::new(options, &ASSETS);
    let mut block = CodeBlock::new("diff", &style);
    let painter = Painter::new(options.colour(), options.hyperlinks())
        .with_text(options.palette().colour_in(Role::Text, options.colour()));
    let width = options.columns().max(1);
    let method = options.width_method();
    lines
        .into_iter()
        .map(|source| {
            let line = block.line(source);
            let colour = block.changed_fill();
            let mut spans = on_fill(line, colour);
            let kind = kind_of(block.diff_kind());
            let sign = match kind {
                DiffLineKind::Added | DiffLineKind::Removed | DiffLineKind::Context
                    if !spans.is_empty() =>
                {
                    // NOTE: the sign can share its span with the text after it, as a
                    // context line's space does with the plain text that follows.
                    let mut first = spans.remove(0);
                    let at = first.text.chars().next().map_or(0, char::len_utf8);
                    let rest = first.text.split_off(at);
                    if !rest.is_empty() {
                        spans.insert(0, Span { text: rest, ..first.clone() });
                    }
                    let mut out = String::new();
                    painter.paint(&mut out, std::slice::from_ref(&first));
                    out.pop();
                    // NOTE: the painter drops a trailing space, which is all of the sign
                    // of a context line.
                    if out.is_empty() { first.text } else { out }
                }
                _ => String::new(),
            };
            let rows = paint_rows(&painter, &spans, width, method);
            let fill = colour.and_then(|colour| sgr_parameters(Style::PLAIN.on(colour)));
            DiffLine { kind, sign, rows, fill }
        })
        .collect()
}

/// A line of a diff for output that is not a terminal: the sign apart, no colour.
fn plain_line(line: &str) -> DiffLine {
    let line = line.strip_suffix('\r').unwrap_or(line);
    let text = sanitize(&expand_tabs(line)).into_owned();
    let kind = if text.starts_with("@@") {
        DiffLineKind::Hunk
    } else if text.starts_with("+++ ") || text.starts_with("--- ") {
        DiffLineKind::Other
    } else {
        match text.as_bytes().first() {
            Some(b'+') => DiffLineKind::Added,
            Some(b'-') => DiffLineKind::Removed,
            Some(b' ') => DiffLineKind::Context,
            _ => DiffLineKind::Other,
        }
    };
    let (sign, rest) = match kind {
        DiffLineKind::Added | DiffLineKind::Removed | DiffLineKind::Context => {
            let (sign, rest) = text.split_at(1);
            (sign.to_owned(), rest.to_owned())
        }
        _ => (String::new(), text),
    };
    DiffLine { kind, sign, rows: vec![rest], fill: None }
}

fn kind_of(kind: Option<DiffKind>) -> DiffLineKind {
    match kind {
        Some(DiffKind::Added) => DiffLineKind::Added,
        Some(DiffKind::Removed) => DiffLineKind::Removed,
        Some(DiffKind::Context) => DiffLineKind::Context,
        Some(DiffKind::HunkHeader) => DiffLineKind::Hunk,
        _ => DiffLineKind::Other,
    }
}

/// `spans` cut into rows of at most `width` columns and painted; a row that a cut ends
/// keeps its trailing spaces.
fn paint_rows(painter: &Painter, spans: &Line, width: usize, method: WidthMethod) -> Vec<String> {
    let rows = split(spans, width, method);
    let last = rows.len().saturating_sub(1);
    rows.iter()
        .enumerate()
        .map(|(at, row)| {
            let mut out = String::new();
            painter.paint(&mut out, row);
            out.pop();
            if at < last {
                let row_width: usize = row.iter().map(|span| text_width(&span.text, method)).sum();
                let shown = display_width(&out, method);
                out.push_str(&" ".repeat(row_width.saturating_sub(shown)));
            }
            out
        })
        .collect()
}

/// `line` cut into rows of at most `width` columns as a terminal that counts by
/// `method` shows them; a row takes one piece at least.
fn split(line: &Line, width: usize, method: WidthMethod) -> Vec<Line> {
    let mut rows: Vec<Line> = vec![Vec::new()];
    let mut used = 0;
    for span in line {
        let pieces: Vec<&str> = match method {
            WidthMethod::Grapheme => span.text.graphemes(true).collect(),
            WidthMethod::CodePoint => span.text.split_inclusive(|_| true).collect(),
        };
        for piece in pieces {
            let piece_width = text_width(piece, method);
            if used > 0 && used + piece_width > width {
                rows.push(Vec::new());
                used = 0;
            }
            if let Some(row) = rows.last_mut() {
                push_span(row, Span::linked(piece, span.style, span.link.clone()));
            }
            used += piece_width;
        }
    }
    rows
}

#[cfg(test)]
mod tests;
