//! The end of a thought: one `thought_ended` event for each phase of reasoning that
//! ran for [`MIN_THOUGHT`] or more.
//!
//! A phase starts with the first reasoning delta of the model. It ends at the text, the
//! tool call or the step of the provider's web tool that follows it, or at the end of
//! the model's answer, also an answer that failed or that the user interrupted. Its
//! time comes from the turn's clock: from the delta that started it to the event that
//! ended it.
//!
//! The reasoning text never goes into the event log. The event keeps only the title of
//! the phase (its newest line that is all bold, as the `reasoning` drafts name it), or
//! its first words when it has no title, each on one line and at most [`LABEL_CHARS`]
//! characters. The tracker keeps only what it needs for that: the line that still
//! grows, at most [`MAX_LINE`] bytes, and the first [`HEAD`] bytes of the phase.
//!
//! The limit of 2 s lives only here. A client can show the thought that runs from its
//! drafts (the phone does), with no limit, and the row of a thought that ended from
//! this event (`efr history -v` does).

use std::time::Duration;

use efr_protocol::{Event, TurnId};
use efr_provider::ProviderEvent;
use jiff::Timestamp;

use crate::drafts::bold_title;

/// The shortest phase of reasoning that the turn records.
pub(crate) const MIN_THOUGHT: Duration = Duration::from_secs(2);

/// The most characters of the title or of the first words that the event keeps.
pub(crate) const LABEL_CHARS: usize = 80;

/// The first bytes of a phase that its first words come from. Enough for
/// [`LABEL_CHARS`] characters after the blanks between the words are made one.
const HEAD: usize = 1024;

/// The longest line that the search for a title keeps. A longer line is no title.
const MAX_LINE: usize = 1024;

/// The phase of reasoning that runs in the current model call, if any.
#[derive(Debug, Default)]
pub(super) struct Thoughts {
    /// In a box, so the turn stays small while no phase runs.
    phase: Option<Box<Phase>>,
}

/// One phase of reasoning.
#[derive(Debug)]
struct Phase {
    started: Timestamp,
    /// The newest all-bold line of the phase, without the stars.
    title: Option<String>,
    /// The last line of the phase, which may still grow; empty when it grew past
    /// [`MAX_LINE`].
    line: String,
    /// The line grew past [`MAX_LINE`]: it is no title, up to its end.
    long_line: bool,
    /// The first bytes of the phase, at most [`HEAD`].
    head: String,
}

impl Thoughts {
    /// Takes in one provider event at `now`, before the turn records anything for it.
    /// Returns the `thought_ended` of the phase that the event ends, when that phase
    /// ran for [`MIN_THOUGHT`] or more.
    pub(super) fn push(
        &mut self,
        event: &ProviderEvent,
        now: Timestamp,
        turn_id: TurnId,
    ) -> Option<Event> {
        match event {
            ProviderEvent::ReasoningDelta { text } if !text.is_empty() => {
                self.phase.get_or_insert_with(|| Box::new(Phase::new(now))).take(text);
                None
            }
            ProviderEvent::TextDelta { text } if !text.is_empty() => self.end(now, turn_id),
            ProviderEvent::ToolCallStart { .. } | ProviderEvent::HostedCallStart { .. } => {
                self.end(now, turn_id)
            }
            _ => None,
        }
    }

    /// Ends the phase that runs, at `now`: the model's answer ended. Returns its
    /// `thought_ended` when it ran for [`MIN_THOUGHT`] or more.
    pub(super) fn end(&mut self, now: Timestamp, turn_id: TurnId) -> Option<Event> {
        let phase = self.phase.take()?;
        let ran = Duration::try_from(now.duration_since(phase.started)).unwrap_or_default();
        (ran >= MIN_THOUGHT).then(|| phase.event(turn_id, ran))
    }
}

impl Phase {
    fn new(started: Timestamp) -> Self {
        Phase { started, title: None, line: String::new(), long_line: false, head: String::new() }
    }

    /// Takes the reasoning `text` that came next.
    fn take(&mut self, text: &str) {
        if self.head.len() < HEAD {
            let room = text.floor_char_boundary(HEAD - self.head.len());
            self.head.push_str(&text[..room]);
        }
        let mut rest = text;
        while let Some(end) = rest.find('\n') {
            self.grow_line(&rest[..end]);
            self.line_ended();
            rest = &rest[end + 1..];
        }
        self.grow_line(rest);
    }

    /// The line that grows gets `more`.
    fn grow_line(&mut self, more: &str) {
        if self.long_line {
            return;
        }
        if self.line.len() + more.len() > MAX_LINE {
            self.long_line = true;
            self.line.clear();
        } else {
            self.line.push_str(more);
        }
    }

    /// The line that grew is complete: when it is all bold, it is the newest title.
    fn line_ended(&mut self) {
        if let Some(title) = bold_title(&self.line) {
            self.title = Some(title.to_owned());
        }
        self.line.clear();
        self.long_line = false;
    }

    /// The event of the phase, which ran for `ran`.
    fn event(mut self, turn_id: TurnId, ran: Duration) -> Event {
        self.line_ended();
        let title = self.title.as_deref().map(label).filter(|title| !title.is_empty());
        let words = match title {
            Some(_) => None,
            None => Some(label(&self.head)).filter(|words| !words.is_empty()),
        };
        Event::ThoughtEnded { turn_id, title, words, secs: ran.as_secs() }
    }
}

/// `text` on one line: its words with one space between them and no control
/// character, cut after the last whole word that fits in [`LABEL_CHARS`] characters.
/// A first word that alone is longer is cut at [`LABEL_CHARS`] characters.
fn label(text: &str) -> String {
    let mut out = String::new();
    let mut chars = 0;
    for word in text.split(|c: char| c.is_whitespace() || c.is_control()) {
        if word.is_empty() {
            continue;
        }
        let gap = usize::from(!out.is_empty());
        let length = word.chars().count();
        if chars + gap + length > LABEL_CHARS {
            if out.is_empty() {
                out.extend(word.chars().take(LABEL_CHARS));
            }
            break;
        }
        if gap == 1 {
            out.push(' ');
        }
        out.push_str(word);
        chars += gap + length;
    }
    out
}

#[cfg(test)]
mod tests;
