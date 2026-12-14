//! The parity of the live view and `efr history` (plan r017 slice 2, section 3): one
//! script of events, such as a turn of `efr_test_support::design::turns`, plays through
//! a `TurnView` on a terminal and through the transcript of `efr history` at the same
//! width. Both must show the same rows of work: the rows of the calls, the job rows and
//! the end rows. A step that adds a row adds its case to `parity/tests.rs`.

use std::path::{Path, PathBuf};

use efr_protocol::{ConversationHistoryResult, Event, EventEnvelope, Seq, TurnId};
use efr_render::{ColourMode, RenderOptions};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};

use super::{Grid, bare};
use crate::commands::history::{Shown, transcript};
use crate::follow::{Look, TurnView};
use crate::terminal::Size;

/// The time of the prompt of a script: each event comes the milliseconds of its script
/// after it.
fn at(millis: i64) -> Timestamp {
    super::now() + SignedDuration::from_millis(millis)
}

/// The events of `script` with their sequence numbers and times.
fn envelopes(script: &[(i64, Event)]) -> Vec<EventEnvelope> {
    script
        .iter()
        .zip(1..)
        .map(|((millis, event), seq)| EventEnvelope {
            seq: Seq::new(seq),
            conversation_id: None,
            at: at(*millis),
            event: event.clone(),
        })
        .collect()
}

/// The options of a terminal of `cols` columns without colour: the rows compare by
/// their text.
fn options(cols: u16) -> RenderOptions {
    RenderOptions::new(cols).with_colour(ColourMode::None)
}

/// The rows of work of `text`: each row of the lane (at 2 columns or more), without its
/// spaces at the end; no blank row, no row at column 0 (a prompt, an answer, the head
/// of a transcript).
fn lane_rows<'a>(lines: impl Iterator<Item = &'a str>) -> Vec<String> {
    lines
        .map(|line| bare(line).trim_end().to_owned())
        .filter(|line| line.starts_with("  ") && !line.trim().is_empty())
        .collect()
}

/// How one script plays on both sides.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Played<'a> {
    /// The turn of the script, which the view follows.
    pub(crate) turn: TurnId,
    /// The home directory of the user.
    pub(crate) home: &'a str,
    /// The width of the terminal.
    pub(crate) cols: u16,
    /// The full form: `render.calls = "full"` in the view, `--verbose` in `efr history`.
    pub(crate) full: bool,
}

impl Played<'_> {
    /// The rows of work that a terminal keeps at the end of `script` in the view.
    pub(crate) fn view_rows(&self, script: &[(i64, Event)]) -> Vec<String> {
        lane_rows(self.view_lines(script).iter().map(String::as_str))
    }

    /// Every row that a terminal keeps at the end of `script` in the view, also those at
    /// column 0, such as the `?` row of a question.
    pub(crate) fn view_lines(&self, script: &[(i64, Event)]) -> Vec<String> {
        let look =
            Look { motion: false, summary: true, progress: false, bell: false, full: self.full };
        let size = Size { cols: self.cols, rows: 60 };
        let mut view = TurnView::new(self.turn, options(self.cols))
            .with_look(look)
            .with_home(Some(PathBuf::from(self.home)));
        view.start();
        let mut grid = Grid::new(self.cols);
        // NOTE: on a terminal the frame writes what an event commits.
        for envelope in envelopes(script) {
            view.envelope(&envelope, size, true);
            grid.write(&view.frame(size, envelope.at));
        }
        grid.lines().iter().map(|line| bare(line).trim_end().to_owned()).collect()
    }

    /// The rows of work of `script` in the transcript of `efr history`.
    pub(crate) fn history_rows(&self, script: &[(i64, Event)]) -> Vec<String> {
        let options = options(self.cols);
        let shown = Shown {
            options: &options,
            verbose: self.full,
            last: false,
            home: Some(Path::new(self.home)),
            scratch_root: None,
            zone: &TimeZone::UTC,
            head: None,
            file_links: false,
            links: None,
            last_undone: false,
        };
        let page = ConversationHistoryResult { events: envelopes(script), next_cursor: None };
        lane_rows(transcript(super::conversation(), &page, &shown).lines())
    }

    /// Asserts that the view and `efr history` show the same rows of work for `script`:
    /// the rows of the transcript from the first row that the view shows on (a
    /// transcript shows the model of the turn above it). Gives the rows.
    pub(crate) fn assert_same(&self, script: &[(i64, Event)]) -> Vec<String> {
        let view = self.view_rows(script);
        let history = self.history_rows(script);
        let first = view.first().unwrap_or_else(|| panic!("the view shows no row of work"));
        let at = history.iter().position(|row| row == first).unwrap_or_else(|| {
            panic!("efr history does not show {first:?}:\n{history:#?}\nthe view:\n{view:#?}")
        });
        pretty_assertions::assert_eq!(history[at..], view[..], "{} columns", self.cols);
        view
    }
}

#[cfg(test)]
mod tests;
