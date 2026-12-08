//! The run of folded calls of the follow view (the Lanes build, T4): calls that
//! `format::fold::Proof` lets join, one after the other with nothing written between
//! them, show as one growing row in the live zone, such as `✓ 2 checks  find where rex
//! gets started (exit 2) · read the status and the log of rex`. The row is written once
//! when anything else is written: another block, an answer, a question, the end of the
//! turn. A run of one call is that call's row alone (`format::fold::row`).
//!
//! The run takes its place in the spacing of the turn when its first call joins it, as
//! a row: what follows it is spaced as after a row, whether the run is written yet or
//! not. When stdout is not a terminal nothing folds: each call is a row of its own.
//!
//! Ctrl+O opens and closes the calls of the newest run in full in the live zone (the
//! user decision of 2026-12-08 after the Lanes build): the run that grows, else the
//! newest run that was written. While the view is open it follows the newest run, so a
//! call that joins or a new run shows at once, and nothing of it goes to the
//! scrollback. The rows of the open view are kept for one width with the rows that each
//! line takes, so a frame neither builds nor measures them again.

use efr_render::{RenderOptions, WidthMethod};

use crate::format::fold::{Item, Run};
use crate::format::full::Full;
use crate::live::rows_of;

/// The calls that fold into one row.
#[derive(Debug, Default)]
pub(super) struct Fold {
    /// The calls of the run and the separator before its row.
    run: Run,
    /// The calls of the run in the full form, in order.
    full: Vec<Full>,
    /// The calls of the newest run that was written, in the full form.
    newest: Vec<Full>,
    /// Ctrl+O shows the calls of the newest run in full in the live zone.
    open: bool,
    /// The rows of the open view; `None` when the calls changed since.
    view: Option<View>,
}

/// The rows of the open view of Ctrl+O, made for one width.
#[derive(Debug)]
struct View {
    width: u16,
    /// The rows, each line with its newline.
    text: String,
    /// For each line of `text`: the byte where it ends, and the rows of `text` from
    /// its start to there at `width`.
    ends: Vec<(usize, usize)>,
}

impl Fold {
    /// True while it holds no call.
    pub(super) fn is_empty(&self) -> bool {
        self.run.is_empty()
    }

    /// Adds `item`, with the call in the full form, to the run; `separator` is what
    /// stands before the row, taken from the turn's spacing when the run was empty.
    pub(super) fn push(
        &mut self,
        item: Item,
        full: Full,
        separator: impl FnOnce() -> &'static str,
    ) {
        self.run.push(item, separator);
        self.full.push(full);
        self.view = None;
    }

    /// The live row of the run, with its separator and its newline, at the width of
    /// `options`, or nothing while it holds no call. `live_body` writes it after the
    /// live text of a message and before the row of a running call.
    pub(super) fn live(&self, options: &RenderOptions) -> String {
        self.run.row(options)
    }

    /// The run as it is written once, and an empty run in its place. Its calls become
    /// the newest run that was written; the open view shows the same calls.
    pub(super) fn take(&mut self, options: &RenderOptions) -> String {
        let written = self.run.take(options);
        self.newest = std::mem::take(&mut self.full);
        written
    }

    /// The calls of the newest run in the full form: the run that grows, else the
    /// newest run that was written; empty before the first run of the turn.
    pub(super) fn calls(&self) -> &[Full] {
        if self.full.is_empty() { &self.newest } else { &self.full }
    }

    /// Ctrl+O: opens the view when a run exists, and closes an open view. True when the
    /// view changed.
    pub(super) fn toggle(&mut self) -> bool {
        if self.open {
            self.open = false;
            self.view = None;
            return true;
        }
        self.open = !self.calls().is_empty();
        self.open
    }

    /// True while the view is open.
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// The open view of Ctrl+O at `width`: its rows are made for `width`
    /// ([`keep_rows`](Self::keep_rows)).
    fn view_at(&self, width: u16) -> Option<&View> {
        self.view.as_ref().filter(|view| self.open && view.width == width)
    }

    /// True when the view is open and its rows are made for `width`.
    pub(super) fn made(&self, width: u16) -> bool {
        self.view_at(width).is_some()
    }

    /// Keeps `text` as the rows of the open view at `width`, with the rows that each of
    /// its lines takes when the terminal counts widths by `method`.
    pub(super) fn keep_rows(&mut self, width: u16, text: String, method: WidthMethod) {
        let mut ends = Vec::new();
        let (mut end, mut rows) = (0, 0);
        for line in text.split_inclusive('\n') {
            end += line.len();
            rows += rows_of(line, width, method);
            ends.push((end, rows));
        }
        self.view = Some(View { width, text, ends });
    }

    /// The last rows of the open view at `width` that fit in `room` rows, and how many
    /// rows of it stand above them and do not show. A cut view leaves one row of the
    /// room for the row that counts them. The whole view with 0 when it fits, and
    /// nothing when the room has no row. `None` while the view is closed or its rows
    /// are not made for `width`.
    pub(super) fn shown(&self, width: u16, room: usize) -> Option<(&str, usize)> {
        let view = self.view_at(width)?;
        let total = view.ends.last().map_or(0, |(_, rows)| *rows);
        if total <= room {
            return Some((&view.text, 0));
        }
        if room == 0 {
            return Some(("", 0));
        }
        // NOTE: the first line under which at most `room - 1` rows stand; the last line
        // has none, so there is always one.
        let cut = view.ends.partition_point(|(_, rows)| total - rows > room - 1);
        let (start, hidden) = view.ends[cut];
        Some((&view.text[start..], hidden))
    }

    /// The turn ends or a new one starts: the view closes, and no run of the turn
    /// before is the newest any more, so Ctrl+O opens nothing until a run forms.
    pub(super) fn forget(&mut self) {
        self.open = false;
        self.newest.clear();
        self.view = None;
    }
}
