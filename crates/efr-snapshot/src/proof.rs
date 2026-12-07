//! What the snapshots before and after a call prove about it ([`CallState`]).
//!
//! An empty compare is no proof that a call changed nothing: the compare leaves out
//! files that it cannot hash and nested repositories, and it never looks at the
//! project's git dir. So each root keeps two more facts at its snapshot before the
//! call ([`RootFacts`]), and takes them again after it:
//!
//! - what the listing left out of the files that git does not ignore. A nested
//!   repository or a name that is not UTF-8 proves nothing. A file that was too large
//!   or that git could not read keeps its `lstat` stamp (size, times, inode), and the
//!   same paths with the same stamps must be there after the call;
//! - the git stamp of a root whose git dirs efr trusts ([`GitStamp`]): `HEAD`, the
//!   refs, the reflogs of `HEAD` and of the stash, the config and the entries of the
//!   index. A root with a `.git` that efr does not trust proves nothing.
//!
//! Files that git ignores are outside the proof, as `/tmp` and the tool caches are,
//! which no snapshot sees.

use std::collections::BTreeMap;
use std::fs::Metadata;
use std::os::unix::fs::MetadataExt as _;
use std::path::Path;

use efr_protocol::FileChanges;

use crate::capture::{LeftOut, LeftOutReason};
use crate::snapshots::Root;

mod git;

pub(crate) use git::{GitStamp, IndexDigests};

/// The most left-out paths whose stamps one root keeps; a root with more proves
/// nothing.
const MAX_STAMPED: usize = 4096;

/// What the snapshots of a call prove about it, besides the files that it changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CallState {
    /// Every root was taken before the call and compared after it, the compare left
    /// out no path that may have changed, and the git stamp of each root is the same.
    Complete,
    /// A root has more files than `snapshot.max_files`: no snapshot of it.
    TooLarge,
    /// A snapshot of a root failed.
    Failed,
    /// The call's command can still write after the snapshot after it.
    RunsOn,
    /// The compare left out a path that may have changed, such as a nested repository,
    /// or a root has a git dir that efr does not trust.
    Incomplete,
    /// The git stamp of a root changed, such as after `git commit` or `git add`.
    GitChanged,
}

impl CallState {
    /// How strongly the state speaks against a proof: of two roots, the call takes the
    /// state with the higher rank.
    fn rank(self) -> u8 {
        match self {
            CallState::Complete => 0,
            CallState::GitChanged => 1,
            CallState::Incomplete => 2,
            CallState::RunsOn => 3,
            CallState::Failed => 4,
            CallState::TooLarge => 5,
        }
    }

    /// The state of a call with `self` in one root and `other` in another.
    pub(crate) fn and(self, other: CallState) -> CallState {
        if other.rank() > self.rank() { other } else { self }
    }
}

/// What [`Snapshots::after_call_state`](crate::Snapshots::after_call_state) found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CallAfter {
    /// The files that the call changed in its roots; `None` when none changed or
    /// nothing could be compared.
    pub changes: Option<FileChanges>,
    /// What the snapshots prove besides.
    pub state: CallState,
}

/// What `lstat` says about a path: enough to see a write, with no read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FileStamp {
    dev: u64,
    ino: u64,
    mode: u32,
    size: u64,
    mtime: (i64, i64),
    ctime: (i64, i64),
}

impl FileStamp {
    /// The stamp of `path` itself, a link as a link; `None` when it is gone.
    pub(crate) fn of(path: &Path) -> Option<FileStamp> {
        std::fs::symlink_metadata(path).ok().map(|metadata| FileStamp::from_metadata(&metadata))
    }

    pub(crate) fn from_metadata(metadata: &Metadata) -> FileStamp {
        FileStamp {
            dev: metadata.dev(),
            ino: metadata.ino(),
            mode: metadata.mode(),
            size: metadata.size(),
            mtime: (metadata.mtime(), metadata.mtime_nsec()),
            ctime: (metadata.ctime(), metadata.ctime_nsec()),
        }
    }
}

/// The state of a root's git dir for the proof.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum GitFacts {
    /// The root has no `.git`.
    NoRepo,
    /// The stamp of its trusted git dirs.
    Stamp(GitStamp),
    /// The root has a `.git` that efr does not trust, or a stamp that is too large:
    /// a git command could change what no stamp sees.
    Unknown,
}

/// What a root keeps for the proof at one snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RootFacts {
    /// Each path that the listing left out with its stamp; `None` when the listing
    /// left out a path that proves nothing, such as a nested repository.
    left_out: Option<BTreeMap<String, Option<FileStamp>>>,
    git: GitFacts,
}

impl RootFacts {
    /// The facts of `root` now, with `listed`, what its snapshot left out of the files
    /// that git does not ignore. It blocks: it reads the stamps.
    pub(crate) fn take(root: &Root, listed: &[LeftOut], digests: &IndexDigests) -> RootFacts {
        RootFacts { left_out: left_out(root.path(), listed), git: git_facts(root, digests) }
    }

    /// What the call did to the root, from its facts before (`self`) and after it.
    pub(crate) fn compare(&self, after: &RootFacts) -> CallState {
        let left_out = match (&self.left_out, &after.left_out) {
            (Some(before), Some(after)) => before == after,
            _ => false,
        };
        if !left_out {
            return CallState::Incomplete;
        }
        match (&self.git, &after.git) {
            (GitFacts::Unknown, _) | (_, GitFacts::Unknown) => CallState::Incomplete,
            (before, after) if before != after => CallState::GitChanged,
            _ => CallState::Complete,
        }
    }
}

/// The left-out paths of `listed` below `root` with their stamps now; `None` when one
/// proves nothing or there are too many.
fn left_out(root: &Path, listed: &[LeftOut]) -> Option<BTreeMap<String, Option<FileStamp>>> {
    let mut stamps = BTreeMap::new();
    for out in listed {
        match out.reason {
            // NOTE: a nested repository changes where the listing never looks, and a
            // name that is not UTF-8 is kept lossy, so no `lstat` finds it.
            LeftOutReason::NestedRepo | LeftOutReason::NotUtf8 | LeftOutReason::RootTooLarge => {
                return None;
            }
            LeftOutReason::TooLarge | LeftOutReason::Unreadable => {
                stamps.insert(out.path.clone(), FileStamp::of(&root.join(&out.path)));
                if stamps.len() > MAX_STAMPED {
                    return None;
                }
            }
            // NOTE: what git ignores is outside the proof.
            _ => {}
        }
    }
    Some(stamps)
}

/// The git facts of `root`.
fn git_facts(root: &Root, digests: &IndexDigests) -> GitFacts {
    match root.git() {
        Some(dirs) => GitStamp::take(dirs, digests).map_or(GitFacts::Unknown, GitFacts::Stamp),
        // NOTE: this crate never reads a `.git` file to find the dirs that it names, so
        // a `.git` that efrd does not trust proves nothing.
        None if std::fs::symlink_metadata(root.path().join(".git")).is_ok() => GitFacts::Unknown,
        None => GitFacts::NoRepo,
    }
}

#[cfg(test)]
mod tests;
