//! The reader of `<runtime dir>/turns.tsv`, the turns that run now (D8 of r017 slice
//! 2). efrd writes the file (`efr-daemon` `turns_file.rs`): one line for each running
//! turn, `<tty or -><TAB><conversation id><TAB><place>`, where the place is the root of
//! the turn's project, else the turn's working directory.
//!
//! The status row of a turn says `another terminal runs a turn here` while a turn of
//! another terminal runs at the same place (LN7-Status). This reader reads no projects
//! file: the place of this turn is the place of the line of its own conversation. A
//! line counts when it is of another conversation, has a terminal that is not the
//! terminal of the own line, and has the same place. A turn with no terminal, such as a
//! turn of the phone, does not count: the words name a terminal. With no own line (the
//! turn is not in the file yet) nothing counts.
//!
//! Cost: the follow loop asks at each tick of the status row (100 ms), but the reader
//! looks at the file at most once in [`STAT_EVERY`] with one `stat`, and reads it only
//! when its stamp changed: efrd replaces the file by a rename, so each write has a new
//! inode. The file is on the runtime tmpfs and holds one short line for each running
//! turn.

use std::fs;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::time::Duration;

use efr_protocol::ConversationId;
use jiff::Timestamp;

use crate::follow::since_then;

/// The file's name in the runtime dir.
const FILE: &str = "turns.tsv";

/// The least time between two looks at the file.
pub(crate) const STAT_EVERY: Duration = Duration::from_secs(1);

/// The terminal field of a turn with no terminal.
const NO_TTY: &[u8] = b"-";

/// What tells one version of the file from the next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stamp {
    inode: u64,
    seconds: i64,
    nanos: i64,
    size: u64,
}

impl Stamp {
    fn of(meta: &fs::Metadata) -> Stamp {
        Stamp {
            inode: meta.ino(),
            seconds: meta.mtime(),
            nanos: meta.mtime_nsec(),
            size: meta.size(),
        }
    }
}

/// The reader of the file in one runtime dir, with what it read last.
#[derive(Debug)]
pub(crate) struct TurnsFile {
    path: PathBuf,
    /// When the reader looked at the file last.
    looked: Option<Timestamp>,
    /// The stamp of the file that it read last; `None` for no file.
    stamp: Option<Stamp>,
    /// A turn of another terminal ran at the own place in the file that it read last.
    another: bool,
    /// How often the reader looked at the file.
    #[cfg(test)]
    looks: usize,
}

impl TurnsFile {
    /// A reader of the file in the runtime dir `runtime`.
    pub(crate) fn new(runtime: &Path) -> TurnsFile {
        TurnsFile {
            path: runtime.join(FILE),
            looked: None,
            stamp: None,
            another: false,
            #[cfg(test)]
            looks: 0,
        }
    }

    /// At `now`, for a turn of the conversation `own`: whether a turn of another
    /// terminal runs at the own place, when that changed since the last answer; `None`
    /// when it did not, or when the reader did not look at the file. It looks when
    /// [`STAT_EVERY`] passed since the last look, or when the clock went back.
    pub(crate) fn poll(&mut self, now: Timestamp, own: ConversationId) -> Option<bool> {
        let due =
            self.looked.is_none_or(|looked| now < looked || since_then(looked, now) >= STAT_EVERY);
        if !due {
            return None;
        }
        self.looked = Some(now);
        #[cfg(test)]
        {
            self.looks += 1;
        }
        let stamp = fs::metadata(&self.path).ok().map(|meta| Stamp::of(&meta));
        if stamp == self.stamp {
            return None;
        }
        self.stamp = stamp;
        // NOTE: a file that went between the stat and the read counts as no file; the
        // next write of efrd gives a new stamp.
        let another = stamp.is_some()
            && fs::read(&self.path).is_ok_and(|text| another_turn(&text, &own.to_string()));
        (another != self.another).then(|| {
            self.another = another;
            another
        })
    }
}

/// One line of the file.
#[derive(Debug, Clone, Copy)]
struct Line<'a> {
    tty: &'a [u8],
    conversation: &'a [u8],
    place: &'a [u8],
}

impl<'a> Line<'a> {
    /// The line `line` of the file, without its newline; `None` for a line that does
    /// not have three fields that are not empty.
    fn parse(line: &'a [u8]) -> Option<Line<'a>> {
        let mut fields = line.splitn(3, |byte| *byte == b'\t');
        let line =
            Line { tty: fields.next()?, conversation: fields.next()?, place: fields.next()? };
        let empty = line.tty.is_empty() || line.conversation.is_empty() || line.place.is_empty();
        (!empty).then_some(line)
    }
}

/// True when the file `text` has a line of the conversation `own`, and a line of
/// another conversation with another terminal at the same place.
fn another_turn(text: &[u8], own: &str) -> bool {
    let lines = || text.split(|byte| *byte == b'\n').filter_map(Line::parse);
    let Some(mine) = lines().find(|line| line.conversation == own.as_bytes()) else {
        return false;
    };
    lines().any(|line| {
        line.conversation != mine.conversation
            && line.tty != NO_TTY
            && line.tty != mine.tty
            && line.place == mine.place
    })
}

#[cfg(test)]
mod tests;
