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

/// What one copy of a file holds, as a count needs it.
enum Read<'a> {
    /// No file there.
    Missing,
    /// Text.
    Text(&'a str),
    /// Bytes that are no text: not UTF-8, or with a NUL byte.
    Binary,
}

/// The copy of `side` in `blobs`; `None` when efr cannot count it: no copy, a link, a
/// state, a blob that the store cannot read or one over [`MAX_COUNTED_BYTES`] (none of
/// these is in `blobs`).
fn read<'a>(blobs: &'a HashMap<ObjectId, Vec<u8>>, side: &HomeSide) -> Option<Read<'a>> {
    let blob: &ObjectId = match side {
        HomeSide::Missing => return Some(Read::Missing),
        HomeSide::File { blob, .. } => blob,
        _ => return None,
    };
    match std::str::from_utf8(blobs.get(blob)?) {
        Ok(text) if !text.contains('\0') => Some(Read::Text(text)),
        _ => Some(Read::Binary),
    }
}

/// The `FileChange` of each of `changes`, with the path as the end of a turn shows it.
/// It reads every copy that it counts with one batch of the home store, not with a git
/// process for each file. A state such as the crontab, and a file that is missing on
/// both sides, have none.
pub(super) async fn count(store: &Snapshots, changes: &[(&HomeChange, String)]) -> Vec<FileChange> {
    let ids: Vec<ObjectId> = changes
        .iter()
        .flat_map(|(change, _)| [&change.before, &change.after])
        .filter_map(|side| match side {
            HomeSide::File { blob, .. } => Some(blob.clone()),
            _ => None,
        })
        .collect();
    let blobs = match store.home_blobs(&ids, MAX_COUNTED_BYTES).await {
        Ok(blobs) => blobs,
        Err(error) => {
            // NOTE: each file then counts as `uncounted`, with no lines.
            tracing::warn!(error = %efr_stdx::with_causes(&error), "the home store could not read the copies to count");
            HashMap::new()
        }
    };
    changes.iter().filter_map(|(change, shown)| count_one(&blobs, change, shown.clone())).collect()
}

/// The text of `read`: `Some(None)` for no file, `None` for bytes that are no text.
fn text(read: Read<'_>) -> Option<Option<&str>> {
    match read {
        Read::Missing => Some(None),
        Read::Text(text) => Some(Some(text)),
        Read::Binary => None,
    }
}

/// The `FileChange` of `change`, shown as `shown`, from the copies `blobs`.
fn count_one(
    blobs: &HashMap<ObjectId, Vec<u8>>,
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
    let (Some(old), Some(new)) = (read(blobs, &change.before), read(blobs, &change.after)) else {
        return Some(FileChange { uncounted: true, ..file });
    };
    let (Some(old), Some(new)) = (text(old), text(new)) else {
        return Some(FileChange { binary: true, ..file });
    };
    // NOTE: the line counts need no diff text: 0 lines of it.
    let Some(diff) = efr_tools::written_diff(&change.path, old, new.unwrap_or_default(), 0) else {
        return Some(file);
    };
    let lines = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    Some(FileChange { added: lines(diff.added), removed: lines(diff.removed), ..file })
}

#[cfg(test)]
mod tests;
