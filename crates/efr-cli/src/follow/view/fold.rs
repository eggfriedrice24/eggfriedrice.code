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
//! scrollback. The rows of the open view are kept for one width, so a frame does not
//! build them again.

use efr_render::RenderOptions;

use crate::format::fold::{Item, Run};
use crate::format::full::Full;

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
    /// The rows of the open view and the width they were made for; `None` when the
    /// calls changed since.
    rows: Option<(u16, String)>,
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
        self.rows = None;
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
            self.close();
            return true;
        }
        self.open = !self.calls().is_empty();
        self.open
    }

    /// True while the view is open.
    pub(super) fn is_open(&self) -> bool {
        self.open
    }

    /// Closes the view, such as at the end of the turn.
    pub(super) fn close(&mut self) {
        self.open = false;
        self.rows = None;
    }

    /// The rows of the open view made for `width`; `None` while the view is closed or
    /// when they must be made again ([`keep_rows`](Self::keep_rows)).
    pub(super) fn rows(&self, width: u16) -> Option<&str> {
        match &self.rows {
            Some((at, rows)) if self.open && *at == width => Some(rows),
            _ => None,
        }
    }

    /// Keeps `rows` as the rows of the open view at `width`.
    pub(super) fn keep_rows(&mut self, width: u16, rows: String) {
        self.rows = Some((width, rows));
    }

    /// The turn ends or a new one starts: the view closes, and no run of the turn
    /// before is the newest any more, so Ctrl+O opens nothing until a run forms.
    pub(super) fn forget(&mut self) {
        self.open = false;
        self.newest.clear();
        self.rows = None;
    }
}
