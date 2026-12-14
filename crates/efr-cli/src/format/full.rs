//! The full form of a call (the Lanes build, r016, section 7 and T10): one builder for
//! its 4 users, Ctrl+O, `render.calls = "full"`, `,last` and `efr history -v` (D13).
//!
//! ```text
//! ctrl+o · the 2 checks in full
//! ✓ run the steer tests  38s
//!     $ cargo test -p efr-daemon steer
//!   test result: ok. 12 passed; 0 failed
//! ✓ lint the daemon  7.8s
//!     $ cargo clippy -p efr-daemon --all-targets -- -D
//!       warnings
//!       Finished `dev` profile [unoptimized + debuginfo]
//!       target(s) in 7.71s
//! ```
//!
//! The rows are written in the options of the lane, so their columns count from the
//! mark of the call: the head (the mark, what names the call, how it ended), then for a
//! shell call whose head is not its command the command at column 4 (`$ ` and one
//! command for each row, cut at its top-level operators), then for a contained call
//! with a view of the host its muted `sandbox:` row at column 2 (LN7-Calls 4, D6 of
//! plan r017 slice 2: `sandbox: writes in the project, $SCRATCH, private /tmp; no
//! network; session bus view`), then the last lines of its output at column 2, under a
//! muted row that counts the lines with text before them, `… 212 earlier lines`
//! (LN7-Calls 6; none for an output that efr cut, D37 of plan r017 slice 2). On a
//! terminal efr wraps each row at its spaces at the width of the window, at most
//! [`ROW_MAX`] columns (D24): the next rows of a head stand under its text, of a command
//! under the text after `$ `, of the `sandbox:` row at its column, and of an output line
//! under its first character. No `\` and no mark at a wrap. Off a terminal nothing
//! wraps (D18).
//!
//! The builder is pure: it writes no file and reads no environment. A command that it
//! wrapped or split into more than one row gets an OSC 8 link to a file that holds the
//! whole command as one line (D15), when the caller gives the directory of those files;
//! the builder names each such call and its command in [`Written::files`], and the
//! command layer writes the files. Ctrl+O gives no directory: its block stands in the
//! live zone only ([`fold_block`]).

use std::path::{Path, PathBuf};
use std::time::Duration;

use efr_protocol::CallId;
use efr_render::{Glyphs, RenderOptions, file_url_exact};

use super::{
    COMMAND, DETAIL, LANE, Painted, ROW_MAX, Tone, hyperlink, paint, paint_pieces, tilde_in,
};

/// The time from which the full form names how long a call ran (section 7).
pub(crate) const FULL_TIME: Duration = Duration::from_millis(100);

/// The columns of a lane before the command of a shell call: column 6 of the screen.
const COMMAND_COLUMN: usize = COMMAND - LANE;

/// The columns of a lane before the next rows of a command: under the text after `$ `,
/// column 8 of the screen (D1).
const COMMAND_HANG: usize = COMMAND_COLUMN + 2;

/// The columns of a lane before a line of output: column 4 of the screen.
const OUTPUT_COLUMN: usize = DETAIL - LANE;

/// One call in the full form, as the caller knows it when the call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Full {
    /// The call.
    pub(crate) call_id: CallId,
    /// The rows that name the call, each as pieces: the first starts with the mark and
    /// a space, a next row (a next line of what a tool does) stands at `hang`.
    pub(crate) head: Vec<Vec<Painted>>,
    /// The column where the text of the head starts, after the mark and its space.
    pub(crate) hang: usize,
    /// The command of a shell call whose head is not the command itself.
    pub(crate) command: Option<Command>,
    /// The `sandbox:` row of a contained call that had a view of the host
    /// (`format::sandbox::call_trace`), safe to print.
    pub(crate) sandbox: Option<String>,
    /// The last lines of its output with text in them, safe to print.
    pub(crate) lines: Vec<String>,
    /// The lines with text in them before [`Self::lines`] in its output; 0 when there
    /// are none or efr does not know them (an output that efr cut).
    pub(crate) earlier: usize,
}

/// The command of a shell call in the full form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Command {
    /// Its rows before they wrap (`CallText::command_parts`).
    pub(crate) parts: Vec<String>,
    /// The whole command as the model wrote it, for its file (D15).
    pub(crate) whole: String,
}

/// What the full form writes.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Written {
    /// The rows, each with its newline, in the options of the lane.
    pub(crate) rows: String,
    /// The calls whose command the rows wrapped or split behind a link, each with its
    /// whole command: the command layer writes each into its file ([`file_of`]).
    pub(crate) files: Vec<(CallId, String)>,
}

impl Written {
    /// Adds `other` after these rows.
    fn push(&mut self, other: Written) {
        self.rows.push_str(&other.rows);
        self.files.extend(other.files);
    }
}

/// The file in `dir` that holds the whole command of call `call_id` (D15).
pub(crate) fn file_of(dir: &Path, call_id: CallId) -> PathBuf {
    dir.join(format!("{call_id}.txt"))
}

/// The rows of `call` in the full form, in the options of the lane. `home` is the home
/// directory, which a line of output shows as `~`; `links` is the directory of the
/// files behind the link of a long command, or `None` when no link goes out (file links
/// off, such as over SSH).
pub(crate) fn full_call(
    call: &Full,
    home: Option<&Path>,
    links: Option<&Path>,
    options: &RenderOptions,
) -> Written {
    let mut written = Written::default();
    let room = room(options);
    let method = options.width_method();
    for (at, row) in call.head.iter().enumerate() {
        let indent = if at == 0 { 0 } else { call.hang };
        let rows = match room {
            Some(room) => super::wrap_spans(
                row,
                room.saturating_sub(indent).max(1),
                room.saturating_sub(call.hang).max(1),
                method,
            ),
            None => vec![row.clone()],
        };
        for (sub, pieces) in rows.iter().enumerate() {
            written.rows.push_str(&" ".repeat(if sub == 0 { indent } else { call.hang }));
            paint_pieces(&mut written.rows, pieces, options);
            written.rows.push('\n');
        }
    }
    if let Some(command) = &call.command {
        written.push(command_rows(call.call_id, command, links, options));
    }
    // NOTE: the row of the sandbox wraps at its words, each next row at its column
    // (LN7-Calls 4).
    if let Some(trace) = &call.sandbox {
        let rows = match room {
            Some(room) => {
                let room = room.saturating_sub(OUTPUT_COLUMN);
                super::wrap_words(trace, room, 0, usize::MAX, method).rows
            }
            None => vec![trace.clone()],
        };
        for row in rows {
            written.rows.push_str(&" ".repeat(OUTPUT_COLUMN));
            written.rows.push_str(&paint(&row, Tone::Dim, options));
            written.rows.push('\n');
        }
    }
    if call.earlier > 0 && !call.lines.is_empty() {
        written.rows.push_str(&" ".repeat(OUTPUT_COLUMN));
        let row = earlier_lines(call.earlier, options.glyphs());
        written.rows.push_str(&paint(&row, Tone::Dim, options));
        written.rows.push('\n');
    }
    for line in &call.lines {
        let line = match home {
            Some(home) => tilde_in(line, home),
            None => line.clone(),
        };
        let lead = line.len() - line.trim_start_matches(' ').len();
        let rows = match room {
            Some(room) => {
                let room = room.saturating_sub(OUTPUT_COLUMN);
                super::wrap_words(&line, room, lead, usize::MAX, method).rows
            }
            None => vec![line.clone()],
        };
        for (sub, row) in rows.iter().enumerate() {
            let indent = OUTPUT_COLUMN + if sub == 0 { 0 } else { lead };
            written.rows.push_str(&" ".repeat(indent));
            written.rows.push_str(&paint(row, Tone::Dim, options));
            written.rows.push('\n');
        }
    }
    written
}

/// `… 212 earlier lines`, the muted row above the last lines of an output that has
/// `count` lines with text before them (LN7-Calls 6; `...` with ASCII glyphs).
pub(crate) fn earlier_lines(count: usize, glyphs: &Glyphs) -> String {
    let unit = if count == 1 { "line" } else { "lines" };
    format!("{} {} earlier {unit}", glyphs.more, super::grouped(count))
}

/// The columns that a row of the full form can take in the lane on a terminal: the
/// width of the window up to [`ROW_MAX`]; `None` off a terminal, where nothing wraps.
pub(crate) fn room(options: &RenderOptions) -> Option<usize> {
    options
        .is_terminal()
        .then(|| usize::from(options.width()).clamp(COMMAND_HANG + 1, ROW_MAX - LANE))
}

/// `pieces` as rows at column 0 of the screen, with their newlines: on a terminal
/// wrapped at its spaces at the width of the window, at most [`ROW_MAX`] columns, each
/// next row `hang` columns in, under the text after a mark (section 7: the `›` prompt
/// of the `,last` head and a `?` question). Off a terminal it is one row.
pub(crate) fn hung_rows(pieces: &[Painted], hang: usize, options: &RenderOptions) -> String {
    let mut out = String::new();
    if !options.is_terminal() {
        paint_pieces(&mut out, pieces, options);
        out.push('\n');
        return out;
    }
    let room = usize::from(options.width()).clamp(hang + 1, ROW_MAX);
    let rows = super::wrap_spans(pieces, room, room - hang, options.width_method());
    for (at, row) in rows.iter().enumerate() {
        if at > 0 {
            out.push_str(&" ".repeat(hang));
        }
        paint_pieces(&mut out, row, options);
        out.push('\n');
    }
    out
}

/// The rows of `command`, the command of call `call_id`, muted: `$ ` and its first part
/// at column 4 of the lane, each next row of it and each next part at column 6. With
/// `links`, when it takes more than one row, each row is a link to its file.
fn command_rows(
    call_id: CallId,
    command: &Command,
    links: Option<&Path>,
    options: &RenderOptions,
) -> Written {
    let method = options.width_method();
    let mut rows: Vec<(usize, String)> = Vec::new();
    for (at, part) in command.parts.iter().enumerate() {
        let text = if at == 0 { format!("$ {part}") } else { part.clone() };
        let column = if at == 0 { COMMAND_COLUMN } else { COMMAND_HANG };
        match room(options) {
            Some(room) => {
                let room = room.saturating_sub(column);
                let hang = COMMAND_HANG - column;
                let wrapped = super::wrap_words(&text, room, hang, usize::MAX, method);
                for (sub, row) in wrapped.rows.into_iter().enumerate() {
                    rows.push((if sub == 0 { column } else { COMMAND_HANG }, row));
                }
            }
            None => rows.push((column, text)),
        }
    }
    let link = links
        .filter(|_| rows.len() > 1 && options.is_terminal() && options.hyperlinks())
        .and_then(|dir| file_of(dir, call_id).to_str().map(file_url_exact));
    let mut written = Written::default();
    for (column, row) in &rows {
        written.rows.push_str(&" ".repeat(*column));
        let painted = paint(row, Tone::Dim, options);
        match &link {
            Some(url) => written.rows.push_str(&hyperlink(url, &painted)),
            None => written.rows.push_str(&painted),
        }
        written.rows.push('\n');
    }
    if link.is_some() {
        written.files.push((call_id, command.whole.clone()));
    }
    written
}

/// The head of the block that Ctrl+O shows, with its newline, muted: `ctrl+o · the 2
/// checks in full`, or `ctrl+o · the check in full` for a fold of one call (D12).
pub(crate) fn header(count: usize, options: &RenderOptions) -> String {
    let what = if count == 1 { "the check".to_owned() } else { format!("the {count} checks") };
    let text = format!("ctrl+o {} {what} in full", options.glyphs().separator);
    dim_row(&text, options)
}

/// The block that Ctrl+O shows in the live zone for the calls of one fold, in the
/// options of the lane: the [`header`], then each call in the full form (D12). The live
/// zone draws it again at each change, so a long command gets no link and no file.
pub(crate) fn fold_block(calls: &[Full], home: Option<&Path>, options: &RenderOptions) -> String {
    let mut rows = header(calls.len(), options);
    for call in calls {
        rows.push_str(&full_call(call, home, None, options).rows);
    }
    rows
}

/// The row that stands for the first `hidden` rows of a [`fold_block`] that does not
/// fit the live zone, with its newline, muted and cut to the lane: `… 12 more rows ·
/// ,last shows all`.
pub(crate) fn more_rows(hidden: usize, options: &RenderOptions) -> String {
    let glyphs = options.glyphs();
    let rows = if hidden == 1 { "row" } else { "rows" };
    let text = format!("{} {hidden} more {rows} {} ,last shows all", glyphs.more, glyphs.separator);
    let text = super::cut(&text, super::lane_fit(options), glyphs.more, options.width_method());
    dim_row(&text, options)
}

/// `text` muted, with its newline.
fn dim_row(text: &str, options: &RenderOptions) -> String {
    let mut row = paint(text, Tone::Dim, options);
    row.push('\n');
    row
}

#[cfg(test)]
mod tests;
