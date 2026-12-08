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
//! The calls of the newest run that was written stay until Ctrl+O prints them in full
//! (T10, D11): a newer run takes their place, and a print takes them away, so a second
//! Ctrl+O with no newer run prints nothing.

use efr_render::RenderOptions;

use crate::format::fold::{self, Item};
use crate::format::full::Full;

/// The calls that fold into one row.
#[derive(Debug, Default)]
pub(super) struct Fold {
    /// What the turn's spacing put before the row, when the first call joined.
    separator: &'static str,
    /// The calls of the run, in order.
    items: Vec<Item>,
    /// The calls of the newest run that was written and that Ctrl+O did not print yet,
    /// in the full form.
    newest: Vec<Full>,
}

impl Fold {
    /// True while it holds no call.
    pub(super) fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// Adds `item` to the run; `separator` is what stands before the row, taken from
    /// the turn's spacing when the run was empty.
    pub(super) fn push(&mut self, item: Item, separator: impl FnOnce() -> &'static str) {
        if self.is_empty() {
            self.separator = separator();
        }
        self.items.push(item);
    }

    /// The live row of the run, with its separator and its newline, at the width of
    /// `options`, or nothing while it holds no call. `live_body` writes it after the
    /// live text of a message and before the row of a running call.
    pub(super) fn live(&self, options: &RenderOptions) -> String {
        if self.is_empty() {
            return String::new();
        }
        format!("{}{}", self.separator, fold::row(&self.items, options))
    }

    /// The run as it is written once, and an empty run in its place. Its calls become
    /// the newest run, which Ctrl+O prints.
    pub(super) fn take(&mut self, options: &RenderOptions) -> String {
        let written = self.live(options);
        self.separator = "";
        self.newest = std::mem::take(&mut self.items).into_iter().map(|item| item.full).collect();
        written
    }

    /// The calls of the newest run that was written, in the full form, which Ctrl+O
    /// prints once: empty when none was written since the last print.
    pub(super) fn take_newest(&mut self) -> Vec<Full> {
        std::mem::take(&mut self.newest)
    }

    /// A new turn starts: no run of the turn before it is the newest any more.
    pub(super) fn forget(&mut self) {
        self.newest.clear();
    }
}
