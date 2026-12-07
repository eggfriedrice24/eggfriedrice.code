//! The reasoning of the model on a terminal (T9 of r016). While the model thinks, one
//! row of the live zone stands at column 2 above the status row: `▸ <title>`, the mark
//! in the `accent` role and the newest title of the reasoning bold in the `text` role.
//! A reasoning without a title, such as the reasoning of a Claude model, puts its
//! newest words in that place in italic ([`Reasoning::words`]), by the rules of
//! `newest`: whole words in at most 50 columns, only when the phase has run for 1 s
//! (the summary of a short phase comes in one piece just before the tool call that
//! follows it, so its words would show for a moment and go), and a start that moves a
//! few words at a time, so the words stand still while they grow. Before the words, the
//! row is the mark alone. The row shows from the first draft of the phase until the
//! phase ends, with no time limit, and nothing of it goes to the scrollback. The status
//! row says `thinking` with no words of the reasoning. Bold and italic are no colour, so
//! they stay with `NO_COLOR` (frame `thought-live`).
//!
//! The view only draws the reasoning: it keeps the phase that runs, and nothing of it
//! goes to the model or to the store from here.

use efr_render::{Glyphs, RenderOptions, WidthMethod, text_width};
use jiff::Timestamp;

use super::newest::Growing;
use crate::format::{self, Tone};

/// The reasoning of the followed turn.
#[derive(Debug, Default)]
pub(crate) struct Reasoning {
    /// The phase that runs now. In a box, so the view stays small in the futures that
    /// hold it.
    phase: Option<Box<Phase>>,
}

/// One phase of reasoning: from its first draft to the text, the tool call or the end
/// that follows it.
#[derive(Debug, Default)]
struct Phase {
    /// Its text, from the reasoning of the turn that the drafts of the phase brought,
    /// and the frames that drew it.
    text: Growing,
    /// The newest bold title, safe to print.
    title: Option<String>,
}

impl Reasoning {
    /// Takes the reasoning `delta` at byte `offset` of the reasoning of the turn, under
    /// `title`, the newest bold title, already safe to print. A phase starts when none
    /// runs. True when what shows changed.
    pub(crate) fn take(&mut self, offset: u64, delta: &str, title: Option<String>) -> bool {
        let started = self.phase.is_none();
        let phase = self.phase.get_or_insert_with(|| {
            Box::new(Phase { text: Growing::from(offset), ..Phase::default() })
        });
        let fresh = phase.text.take(offset, delta);
        let titled = title.is_some() && title != phase.title;
        if title.is_some() {
            phase.title = title;
        }
        started || titled || !fresh.is_empty()
    }

    /// True while a phase of reasoning runs.
    pub(crate) fn running(&self) -> bool {
        self.phase.is_some()
    }

    /// The frame at `now` draws the phase that runs.
    pub(crate) fn at(&mut self, now: Timestamp) {
        if let Some(phase) = &mut self.phase {
            phase.text.at(now);
        }
    }

    /// The newest words of the phase that runs. `None` for a phase with a title, which
    /// shows in their place, before the first words, and before the phase has run for
    /// [`WORDS_AFTER`](super::newest::WORDS_AFTER).
    pub(crate) fn words(&self, more: &str, method: WidthMethod) -> Option<String> {
        let phase = self.phase.as_ref()?;
        if phase.title.is_some() {
            return None;
        }
        phase.text.words(|tail| format::markdown_words(tail, false, true), more, method)
    }

    /// Ends the phase that runs. It leaves nothing.
    pub(crate) fn end(&mut self) {
        self.phase = None;
    }

    /// The row of the phase that runs, at the width of `options`, with its newline:
    /// the mark, then the title in bold or the newest words in italic, cut to the
    /// width. `None` when no phase runs.
    pub(crate) fn row(&self, options: &RenderOptions) -> Option<String> {
        let phase = self.phase.as_ref()?;
        let method = options.width_method();
        let glyphs = options.glyphs();
        let room =
            usize::from(options.width()).saturating_sub(text_width(glyphs.thought, method) + 1);
        let label = match &phase.title {
            Some(title) => Some((cut(title, room, glyphs, method), Tone::TextBold)),
            None => self
                .words(glyphs.more, method)
                .map(|words| (cut(&words, room, glyphs, method), Tone::TextItalic)),
        };
        let mut row = format::paint(glyphs.thought, Tone::Accent, options);
        if let Some((label, tone)) = label.filter(|(label, _)| room > 0 && !label.is_empty()) {
            row.push(' ');
            row.push_str(&format::paint(&label, tone, options));
        }
        row.push('\n');
        Some(row)
    }
}

/// `text` cut to `columns` with the mark of more text of `glyphs` at the cut, without a
/// space before it.
fn cut(text: &str, columns: usize, glyphs: &Glyphs, method: WidthMethod) -> String {
    if text_width(text, method) <= columns {
        return text.to_owned();
    }
    let more = glyphs.more;
    let room = columns.saturating_sub(text_width(more, method));
    let mut kept = String::new();
    let mut used = 0;
    for c in text.chars() {
        let width = text_width(&c.to_string(), method);
        if used + width > room {
            break;
        }
        used += width;
        kept.push(c);
    }
    format!("{}{more}", kept.trim_end())
}

#[cfg(test)]
mod tests;
