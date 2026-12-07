//! The files outside the roots in the `changes` of a call and of a turn: each home file
//! that a call changed, with the lines that it added and removed, counted from the
//! copies of efr's home store (plan D42). The turn counts the copy from before the
//! first call that changed a file against the copy after the last one, so a write of
//! 6 lines and then an edit of 1 line count `+6` for the turn. A file that efr has no
//! copy of counts as `uncounted`, with no lines.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use efr_conversation::FileBackup;
use efr_protocol::{ChangeKind, FileChange};
use efr_snapshot::{HomeDelta, HomeSide, ObjectId, Snapshots};

/// The most bytes of one copy of a file whose lines efr counts; a larger file is
/// `uncounted`.
const MAX_COUNTED_BYTES: usize = 1024 * 1024;

/// One home file that a call changed: the path as the call named it, and what the
/// copies hold of it before and after.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct HomeChange {
    pub(super) path: PathBuf,
    pub(super) before: HomeSide,
    pub(super) after: HomeSide,
}

impl HomeChange {
    /// True when the two copies differ, or when a copy does not hold the file, so
    /// nobody can tell.
    pub(super) fn changed(&self) -> bool {
        self.before != self.after || [&self.before, &self.after].contains(&&HomeSide::NotCovered)
    }
}

/// The home changes of the files `changed`, with the sides of their `deltas`.
pub(super) fn of(deltas: &[HomeDelta], changed: &[FileBackup]) -> Vec<HomeChange> {
    let sides: HashMap<&Path, &HomeDelta> =
        deltas.iter().map(|delta| (delta.path.as_path(), delta)).collect();
    changed
        .iter()
        .filter_map(|backup| {
            let real = backup.real.as_deref().unwrap_or(&backup.path);
            let delta = sides.get(real)?;
            Some(HomeChange {
                path: backup.path.clone(),
                before: delta.before.clone(),
                after: delta.after.clone(),
            })
        })
        .collect()
}

/// The bytes of one copy of a file, as a count needs them.
enum Read {
    /// No file there.
    Missing,
    /// Text.
    Text(String),
    /// Bytes that are no text: not UTF-8, or with a NUL byte.
    Binary,
}

/// The copy of `side`; `None` when efr cannot count it: no copy, a link, a state, a
/// blob that the store cannot read or one over [`MAX_COUNTED_BYTES`].
async fn read(store: &Snapshots, side: &HomeSide) -> Option<Read> {
    let blob: &ObjectId = match side {
        HomeSide::Missing => return Some(Read::Missing),
        HomeSide::File { blob, .. } => blob,
        _ => return None,
    };
    let bytes = store.home_blob(blob).await.ok()?;
    if bytes.len() > MAX_COUNTED_BYTES {
        return None;
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => Some(Read::Text(text)),
        _ => Some(Read::Binary),
    }
}

/// The `FileChange` of `change`, shown as `shown`; `None` for a state such as the
/// crontab, and for a file that is missing on both sides.
pub(super) async fn count(
    store: &Snapshots,
    change: &HomeChange,
    shown: String,
) -> Option<FileChange> {
    let kind = match (&change.before, &change.after) {
        (HomeSide::State, _) | (_, HomeSide::State) | (HomeSide::Missing, HomeSide::Missing) => {
            return None;
        }
        (HomeSide::Missing, _) => ChangeKind::Added,
        (_, HomeSide::Missing) => ChangeKind::Deleted,
        _ => ChangeKind::Modified,
    };
    let file = FileChange {
        path: shown,
        kind,
        from: None,
        added: 0,
        removed: 0,
        binary: false,
        uncounted: false,
    };
    let (Some(old), Some(new)) =
        (read(store, &change.before).await, read(store, &change.after).await)
    else {
        return Some(FileChange { uncounted: true, ..file });
    };
    let text = |read: &Read| match read {
        Read::Missing => Some(None),
        Read::Text(text) => Some(Some(text.clone())),
        Read::Binary => None,
    };
    let (Some(old), Some(new)) = (text(&old), text(&new)) else {
        return Some(FileChange { binary: true, ..file });
    };
    let new = new.unwrap_or_default();
    // NOTE: the line counts need no diff text: 0 lines of it.
    let Some(diff) = efr_tools::written_diff(&change.path, old.as_deref(), &new, 0) else {
        return Some(file);
    };
    let lines = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Some(FileChange { added: lines(diff.added), removed: lines(diff.removed), ..file })
}

#[cfg(test)]
mod tests;
