//! The deletes that the delete guard finds: a delete or a move of a tree that only the
//! user may give up. `auto` refuses most of them before any review; full mode refuses
//! only a delete of the whole tree of `/`, of the home directory or of a dir above it
//! ([`CriticalDelete::is_hard_refusal`], efr's r017 plan, 3.3). The detector that finds
//! them in a line is `exits::critical`; these are its types.

use std::fmt;
use std::path::{Path, PathBuf};

use efr_protocol::RefusalKind;

use crate::path_class::tilde;

/// One delete or move of a line that the delete guard finds.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct CriticalDelete {
    /// The simple command, its words joined by spaces.
    pub part: String,
    /// What it deletes.
    pub target: CriticalTarget,
    /// True when the target and all it holds go. False only for a change of modes or
    /// owners (`chmod -R` and the like), for a pattern of a plain `rm` (only the files
    /// at the top go), and for a `find` that a name test narrows. The strict side is
    /// true.
    pub whole: bool,
    /// True when the line does not show the target, and efr knows it from the dir of
    /// the command: a pattern such as `rm -rf *`, `$PWD`, or the root of a `find` whose
    /// names go to `xargs`. A contained call of `auto` runs such a delete, as it runs
    /// a target that efr cannot read.
    pub resolved: bool,
    /// True when only the empty reading of full mode finds it: the line deletes the
    /// target when a variable or a substitution in it is empty (`rm -rf "$X"/*`). With
    /// a value the line may delete a narrower path, so the model writes that path.
    pub empty: bool,
    /// The names whose empty value makes the line delete the target, for a delete that
    /// only the empty reading finds ([`Self::empty`]): one group for each word that
    /// gives the target, with the names of its expansions and of the `cd` or the
    /// wrapper dir option that took the command to its dir. The delete needs all names
    /// of one group empty, and one group is enough, as
    /// `efr_protocol::RefusalKind::Delete` says. Empty for any other delete, and when
    /// efr has no name. The guard reads only the target, never this member.
    pub if_empty: Vec<Vec<String>>,
}

/// The target of a [`CriticalDelete`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum CriticalTarget {
    /// A path that efr reads, and why a delete of it is critical.
    Path {
        /// The path, absolute.
        path: PathBuf,
        /// Why a delete of it is critical.
        why: CriticalWhy,
    },
    /// A word whose path efr cannot read, as the line wrote it.
    Unreadable {
        /// The word.
        word: String,
    },
}

/// Why a delete of a path is critical.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum CriticalWhy {
    /// The path is `/`.
    Root,
    /// The path is the home directory.
    Home,
    /// The path holds the home directory.
    AboveHome,
    /// A system directory outside the home directory, such as `/etc` or `/usr/lib`.
    SystemDir,
    /// The path holds two or more projects or write roots.
    HoldsProjects,
    /// The path holds a file that runs code later, such as a shell startup file.
    HoldsFloor,
    /// The path holds efr's config or its own files.
    HoldsEfr,
    /// The path is or holds a secret.
    HoldsSecret,
    /// The path is the root of a registered project or of the turn's project.
    ProjectRoot,
}

impl CriticalWhy {
    /// Why, in a few words for the user, such as `a system directory`.
    pub const fn describe(self) -> &'static str {
        match self {
            CriticalWhy::Root => "the root directory",
            CriticalWhy::Home => "your home directory",
            CriticalWhy::AboveHome => "it holds your home directory",
            CriticalWhy::SystemDir => "a system directory",
            CriticalWhy::HoldsProjects => "it holds more than one project",
            CriticalWhy::HoldsFloor => "it holds files that run code later",
            CriticalWhy::HoldsEfr => "it holds efr's config or files",
            CriticalWhy::HoldsSecret => "it holds a secret",
            CriticalWhy::ProjectRoot => "a project",
        }
    }
}

impl CriticalDelete {
    /// True for the delete that full mode refuses: the whole tree of `/`, of the home
    /// directory or of a dir above it (efr's r017 plan, D4).
    pub fn is_hard_refusal(&self) -> bool {
        self.whole
            && matches!(
                self.target,
                CriticalTarget::Path {
                    why: CriticalWhy::Root | CriticalWhy::Home | CriticalWhy::AboveHome,
                    ..
                }
            )
    }

    /// The target and why, for the user, with a path below `home` as `~/...`, such as
    /// `~ (your home directory)` or `"$X"/* (efr cannot read the target)`.
    pub fn describe(&self, home: &Path) -> String {
        let (tree, why) = self.tree(home);
        format!("{tree} ({why})")
    }

    /// The refusal of this delete as parts, for a row that fits them to its width
    /// (`tool_call_completed.refusal_kind`): the tree, why, and the names of
    /// [`Self::if_empty`]. Its whole words are the text of the refusal.
    pub fn refusal_kind(&self, home: &Path) -> RefusalKind {
        let (tree, why) = self.tree(home);
        RefusalKind::Delete { tree, why: why.to_owned(), if_empty: self.if_empty.clone() }
    }

    /// The target for the user, with a path below `home` as `~/...`, and why.
    fn tree(&self, home: &Path) -> (String, &'static str) {
        match &self.target {
            CriticalTarget::Path { path, why } => (tilde(path, home), why.describe()),
            CriticalTarget::Unreadable { word } => (word.clone(), UNREADABLE),
        }
    }
}

/// Why a delete of a target that efr cannot read is critical.
const UNREADABLE: &str = "efr cannot read the target";

impl fmt::Display for CriticalTarget {
    /// The target as the engine reads it, with the path in full.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            CriticalTarget::Path { path, why } => {
                write!(f, "{} ({})", path.display(), why.describe())
            }
            CriticalTarget::Unreadable { word } => write!(f, "{word} ({UNREADABLE})"),
        }
    }
}

#[cfg(test)]
mod tests;
