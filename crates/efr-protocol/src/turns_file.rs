//! `<runtime root>/turns.tsv`, the turns that run now (v0.0.17, D8): the one contract of
//! the file for efrd, which writes it, and `efr`, which reads it. The zsh plugin reads
//! the same form with no fork.
//!
//! One line for each running turn: `<tty><TAB><conversation id><TAB><place>`. `<tty>` is
//! the terminal of the turn (`/dev/pts/4`), or [`TURNS_NO_TTY`] for a turn with none,
//! such as a turn of the phone. `<place>` is the root of the turn's project, else the
//! turn's working directory. A line whose terminal or place holds a tab, a line break
//! or a carriage return is not written: it cannot be one field of a line.

/// The file's name in the runtime root.
pub const TURNS_FILE: &str = "turns.tsv";

/// The terminal field of a turn with no terminal.
pub const TURNS_NO_TTY: &str = "-";

/// One line of the file, as bytes: the place is a path, which can be any bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TurnsLine<'a> {
    /// The terminal of the turn; `None` for a turn with none.
    pub tty: Option<&'a [u8]>,
    /// The turn's conversation id, as text.
    pub conversation: &'a [u8],
    /// The root of the turn's project, else its working directory.
    pub place: &'a [u8],
}

impl<'a> TurnsLine<'a> {
    /// The line `line` of the file, without its newline; `None` for a line that does
    /// not have three fields that are not empty.
    pub fn parse(line: &'a [u8]) -> Option<TurnsLine<'a>> {
        let mut fields = line.splitn(3, |byte| *byte == b'\t');
        let (tty, conversation, place) = (fields.next()?, fields.next()?, fields.next()?);
        if tty.is_empty() || conversation.is_empty() || place.is_empty() {
            return None;
        }
        let tty = (tty != TURNS_NO_TTY.as_bytes()).then_some(tty);
        Some(TurnsLine { tty, conversation, place })
    }

    /// Adds the line with its newline to `text`; false, with nothing added, when a field
    /// holds a tab, a line break or a carriage return.
    pub fn write(&self, text: &mut Vec<u8>) -> bool {
        let breaks = |bytes: &[u8]| bytes.iter().any(|byte| b"\t\n\r".contains(byte));
        let tty = self.tty.unwrap_or(TURNS_NO_TTY.as_bytes());
        if breaks(tty) || breaks(self.conversation) || breaks(self.place) {
            return false;
        }
        for (field, end) in [(tty, b'\t'), (self.conversation, b'\t'), (self.place, b'\n')] {
            text.extend_from_slice(field);
            text.push(end);
        }
        true
    }
}

#[cfg(test)]
mod tests;
