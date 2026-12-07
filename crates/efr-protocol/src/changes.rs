//! What the agent changed in files: the list of a call or a turn, as efr's own
//! snapshot store compares it, and the shape of a unified diff that a client shows.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The most files that a [`FileChanges`] lists; the rest are counted in
/// [`FileChanges::more`].
pub const MAX_LISTED_FILES: usize = 50;

/// The most lines of the unified diff of one `write_file` call in
/// `tool_call_completed`; a last line `... N more lines` says how many are left out.
pub const MAX_CALL_DIFF_LINES: usize = 2000;

/// The most lines of the unified diff that `conversation.diff` returns; a last line
/// `... N more lines` says how many are left out.
pub const MAX_TURN_DIFF_LINES: usize = 20_000;

/// What happened to one file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ChangeKind {
    /// The file is new.
    Added,
    /// The file's content, mode or link target changed.
    Modified,
    /// The file is gone.
    Deleted,
    /// The file moved; [`FileChange::from`] names where it was.
    Renamed,
}

/// One changed file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileChange {
    /// The file as a client shows it: relative to the turn's project root, under
    /// `$SCRATCH/` for the conversation's scratch directory, under `~/` in the home
    /// directory, otherwise absolute.
    pub path: String,
    /// What happened.
    pub kind: ChangeKind,
    /// Where a renamed file was, in the same form as `path`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// Lines added; 0 for a binary file.
    pub added: u32,
    /// Lines removed; 0 for a binary file.
    pub removed: u32,
    /// True when the file is binary, so no lines are counted. False when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub binary: bool,
    /// True when efr has no copy of a file outside the roots to count its lines
    /// against, or the file is too large to count: the file counts, its lines do not,
    /// and `added` and `removed` are 0. False when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub uncounted: bool,
}

/// What efr's snapshots prove about a call that changed no file that they compare
/// (`tool_call_completed.proof`). Only [`CallProof::Unchanged`] proves that the call
/// changed nothing; each other value says why the snapshots cannot prove it. A client
/// that does not know a value reads [`CallProof::Unknown`], and proves nothing with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum CallProof {
    /// The call could write only in the roots that efr compared (and in `/tmp` and the
    /// tool caches), the compare left out no path that changed, and the git stamp of
    /// each root is the same. Files that git ignores, `/tmp` and the tool caches are
    /// outside the proof.
    Unchanged,
    /// `snapshot.enabled` is off: efr takes no snapshot in this turn.
    Off,
    /// A root of the call has more files than `snapshot.max_files`, so efr takes no
    /// snapshot of it.
    TooLarge,
    /// A snapshot of a root of the call failed.
    Failed,
    /// The call answered while its command still runs, so it can still write.
    RunsOn,
    /// The call could write where efr compared nothing, or the compare left out a
    /// path that may have changed, such as a nested repository or a large file.
    Uncovered,
    /// The git stamp of a root changed: `HEAD`, a ref, a reflog, the config or the
    /// index of its git dir, such as after `git commit`, `git branch` or `git add`.
    GitChanged,
    /// A value that this build does not know.
    #[serde(other)]
    Unknown,
}

/// The files that changed in the roots of a call or a turn while it ran, and each file
/// outside the roots that efr copied before a call changed it. efr compares its own
/// snapshots and copies, so a file that another conversation or the user changed at the
/// same time is listed too. A turn compares the copy of a file outside the roots before
/// its first call that changed the file with the copy after its last one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FileChanges {
    /// The changed files, at most [`MAX_LISTED_FILES`], sorted by path.
    pub files: Vec<FileChange>,
    /// How many changed files `files` leaves out.
    #[serde(default)]
    pub more: u32,
    /// Lines added in all changed files, the ones left out too.
    #[serde(default)]
    pub added: u32,
    /// Lines removed in all changed files, the ones left out too.
    #[serde(default)]
    pub removed: u32,
}

impl FileChanges {
    /// The list of `files` (in any order) with totals, sorted by path and cut to
    /// [`MAX_LISTED_FILES`].
    pub fn from_files(mut files: Vec<FileChange>) -> Self {
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let added = files.iter().fold(0_u32, |sum, file| sum.saturating_add(file.added));
        let removed = files.iter().fold(0_u32, |sum, file| sum.saturating_add(file.removed));
        let more = files.len().saturating_sub(MAX_LISTED_FILES);
        files.truncate(MAX_LISTED_FILES);
        FileChanges { files, more: u32::try_from(more).unwrap_or(u32::MAX), added, removed }
    }

    /// This list with `extra` added, such as the files outside the roots that a call
    /// changed: sorted by path and cut to [`MAX_LISTED_FILES`] again, and the totals
    /// count both.
    #[must_use]
    pub fn with_files(self, extra: Vec<FileChange>) -> Self {
        let added = extra.iter().fold(self.added, |sum, file| sum.saturating_add(file.added));
        let removed = extra.iter().fold(self.removed, |sum, file| sum.saturating_add(file.removed));
        let more = self.more;
        let mut files = self.files;
        files.extend(extra);
        let joined = FileChanges::from_files(files);
        FileChanges { more: joined.more.saturating_add(more), added, removed, ..joined }
    }

    /// The number of changed files, the ones left out too.
    pub fn count(&self) -> u64 {
        self.files.len() as u64 + u64::from(self.more)
    }

    /// True when no file changed.
    pub fn is_empty(&self) -> bool {
        self.count() == 0
    }
}

#[cfg(test)]
mod tests;
