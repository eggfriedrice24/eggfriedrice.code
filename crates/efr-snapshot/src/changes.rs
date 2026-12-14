//! What differs between two trees of one store, or a tree and the store's index, from
//! `git diff-tree` or `git diff-index --cached` with `-z -M --raw --numstat`, the
//! turn's own changes of a root, and the list of a call or a turn across its roots.

use std::collections::{BTreeSet, HashSet};
use std::fs;
use std::iter::once;
use std::path::{Path, PathBuf};

use efr_protocol::{ChangeKind, FileChange, FileChanges, OtherFiles};

use crate::SnapshotError;
use crate::snapshots::Snapshots;
use crate::store::Store;

/// The arguments of the comparison of two trees, before the two tree ids.
pub(crate) const DIFF_TREE: &[&str] =
    &["diff-tree", "-r", "-z", "-M", "--raw", "--numstat", "--no-ext-diff", "--no-textconv"];

/// The arguments of the comparison of a tree with the index, before the tree id; the
/// output has the form of [`DIFF_TREE`]'s.
pub(crate) const DIFF_INDEX: &[&str] =
    &["diff-index", "--cached", "-z", "-M", "--raw", "--numstat", "--no-ext-diff", "--no-textconv"];

/// One changed path of one root, relative to the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RootChange {
    pub(crate) path: String,
    pub(crate) kind: ChangeKind,
    pub(crate) from: Option<String>,
    pub(crate) added: u32,
    pub(crate) removed: u32,
    pub(crate) binary: bool,
}

impl RootChange {
    /// True when `paths` holds the path of this change, or the path that a renamed file
    /// had: a rename is one change of two paths.
    pub(crate) fn names_any(&self, paths: &BTreeSet<String>) -> bool {
        paths.contains(&self.path) || self.from.as_ref().is_some_and(|from| paths.contains(from))
    }
}

/// One raw record before its line counts are known.
#[derive(Debug)]
struct Raw {
    kind: ChangeKind,
    path: String,
    from: Option<String>,
    gitlink: bool,
}

/// Reads the output of [`DIFF_TREE`]: every raw record, then every numstat record in
/// the same order. A nested repository (a gitlink) is left out.
pub(crate) fn parse(out: &[u8]) -> Vec<RootChange> {
    let mut tokens = out
        .split(|byte| *byte == 0)
        .map(|token| String::from_utf8_lossy(token).into_owned())
        .peekable();
    let mut raws = Vec::new();
    while let Some(token) = tokens.next_if(|token| token.starts_with(':')) {
        let fields: Vec<&str> = token.split(' ').collect();
        let modes = (fields.first().copied().unwrap_or(""), fields.get(1).copied().unwrap_or(""));
        let status = fields.get(4).and_then(|status| status.chars().next()).unwrap_or('M');
        let gitlink = modes.0 == ":160000" || modes.1 == "160000";
        let (kind, from, path) = match status {
            'A' => (ChangeKind::Added, None, tokens.next().unwrap_or_default()),
            'D' => (ChangeKind::Deleted, None, tokens.next().unwrap_or_default()),
            'R' => {
                let from = tokens.next().unwrap_or_default();
                (ChangeKind::Renamed, Some(from), tokens.next().unwrap_or_default())
            }
            'C' => {
                // NOTE: copies need -C, which this crate does not pass; read one as a new
                // file at its second path.
                let _from = tokens.next();
                (ChangeKind::Added, None, tokens.next().unwrap_or_default())
            }
            _ => (ChangeKind::Modified, None, tokens.next().unwrap_or_default()),
        };
        raws.push(Raw { kind, path, from, gitlink });
    }
    let mut changes = Vec::new();
    for raw in raws {
        let Some(stat) = tokens.next() else { break };
        let mut parts = stat.splitn(3, '\t');
        let added = parts.next().unwrap_or("-");
        let removed = parts.next().unwrap_or("-");
        if raw.from.is_some() && parts.next().is_some_and(str::is_empty) {
            // A rename's numstat names both paths in the next two tokens.
            tokens.next();
            tokens.next();
        }
        if raw.gitlink {
            continue;
        }
        let binary = added == "-" && removed == "-";
        changes.push(RootChange {
            path: raw.path,
            kind: raw.kind,
            from: raw.from,
            added: added.parse().unwrap_or(0),
            removed: removed.parse().unwrap_or(0),
            binary,
        });
    }
    changes
}

/// The turn's own changes of one root, from [`Snapshots::own_changes`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Own {
    /// The diff of `pre` against [`Own::tree`].
    pub(crate) changes: Vec<RootChange>,
    /// The own tree: `pre` with each path of the record as `post` has it. A git name
    /// of `post` itself when each path of the plain compare is in the record, and of
    /// `pre` when none is.
    pub(crate) tree: String,
    /// The files of the plain compare that are not the turn's, sorted, one path for
    /// each: a rename that no call made counts once, at its new path.
    pub(crate) others: Vec<String>,
}

impl Snapshots {
    /// The one rule of the changes row, `efr diff` and `efr undo`: the turn's changes
    /// of a root are the diff of `pre` against the own tree, which is `pre` with each
    /// path of `record` as `post` (a tree id) has it. `plain` is the compare of `pre`
    /// and `post`. When each of its paths is in `record`, it is the result and no git
    /// command runs; when none is, nothing is. Else this builds the own tree as `post`
    /// with the other paths as `pre` has them, so the list and the patch come from one
    /// diff, and git pairs a rename only between the turn's own paths. Such a build
    /// comes for a file of another program, and also for a new ignored file that a
    /// shell call made (a fresh `.env`): the call's snapshot does not take it, so the
    /// record does not name it, but `post` does.
    pub(crate) async fn own_changes(
        &self,
        store: &Store,
        pre: &str,
        post: &str,
        plain: Vec<RootChange>,
        record: &BTreeSet<String>,
    ) -> Result<Own, SnapshotError> {
        let outside = |path: &String| !record.contains(path);
        let paths = || plain.iter().flat_map(|change| once(&change.path).chain(&change.from));
        let foreign: Vec<String> = paths()
            .filter(|path| outside(path))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .cloned()
            .collect();
        if foreign.is_empty() {
            return Ok(Own { changes: plain, tree: post.to_owned(), others: Vec::new() });
        }
        let others: BTreeSet<String> = plain
            .iter()
            .filter_map(|change| {
                if outside(&change.path) {
                    Some(change.path.clone())
                } else {
                    change.from.clone().filter(outside)
                }
            })
            .collect();
        let others = others.into_iter().collect();
        if !paths().any(|path| record.contains(path)) {
            return Ok(Own { changes: Vec::new(), tree: pre.to_owned(), others });
        }
        let tree = {
            let slot = self.slot(store.root());
            let _turn = slot.enter().await;
            self.with_paths(store, post, pre, &foreign).await?
        };
        let changes = self.diff_trees(store, pre, &tree).await?;
        Ok(Own { changes, tree, others })
    }
}

/// The one rule for a file of another program, for the end of a turn and for the plan
/// of an undo: `path` changed in a root in the turn, no call of the turn changed it
/// (`record`), and git does not ignore it (`hidden`, the ignored paths of the turn's
/// compare). The muted row of the end counts such a file, and the undo preview lists
/// it; an ignored file, such as the output of a build that another program ran, is in
/// neither, so both count the same files.
pub(crate) fn is_other_file(path: &str, record: &BTreeSet<String>, hidden: &HashSet<&str>) -> bool {
    !record.contains(path) && !hidden.contains(path)
}

/// Shows a deletion of a file that is still a regular file in `root` as a change with
/// no line counts: the snapshot left the file out because it grew past its size limit
/// (`capture::by_size`), so the store holds no new content to count.
pub(crate) fn mark_left_out(root: &Path, changes: &mut [RootChange]) {
    for change in changes.iter_mut().filter(|change| change.kind == ChangeKind::Deleted) {
        if fs::symlink_metadata(root.join(&change.path)).is_ok_and(|metadata| metadata.is_file()) {
            change.kind = ChangeKind::Modified;
            change.added = 0;
            change.removed = 0;
            change.binary = false;
        }
    }
}

/// The changes of one root with the prefix that shows its paths.
#[derive(Debug, Clone)]
pub(crate) struct Shown {
    pub(crate) root: PathBuf,
    pub(crate) shown: String,
    pub(crate) changes: Vec<RootChange>,
}

/// The list of a call or a turn: every root's changes with the root's prefix, sorted
/// and cut by [`FileChanges::from_files`]. A path below a deeper root of `roots` comes
/// from that root alone, so a file of two nested roots shows once, with the deeper
/// root's prefix; `turn_diff` leaves the same paths out of the outer root's patch
/// ([`deeper_roots`]). `None` when nothing changed.
pub(crate) fn merge(roots: Vec<Shown>) -> Option<FileChanges> {
    // NOTE: a call can change tens of thousands of files (a checkout, an install), so
    // the paths seen go in a set, not a list searched for each change.
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut files: Vec<FileChange> = Vec::new();
    let all: Vec<PathBuf> = roots.iter().map(|root| root.root.clone()).collect();
    for root in roots {
        let deeper = deeper_roots(&root.root, &all);
        for change in root.changes {
            if deeper.iter().any(|below| Path::new(&change.path).starts_with(below)) {
                continue;
            }
            if !seen.insert(root.root.join(&change.path)) {
                continue;
            }
            files.push(FileChange {
                path: format!("{}{}", root.shown, change.path),
                kind: change.kind,
                from: change.from.map(|from| format!("{}{from}", root.shown)),
                added: change.added,
                removed: change.removed,
                binary: change.binary,
                uncounted: false,
            });
        }
    }
    (!files.is_empty()).then(|| FileChanges::from_files(files))
}

/// The paths of one root that changed with no call of the turn and that git does not
/// ignore, sorted, with the prefix that shows them.
#[derive(Debug, Clone)]
pub(crate) struct Others {
    pub(crate) root: PathBuf,
    pub(crate) shown: String,
    pub(crate) paths: Vec<String>,
}

/// The files of another program of each root ([`TurnEnd::other_files`]): the count and
/// the first path. A path below a deeper root of `all` counts for that root alone, as
/// in [`merge`]. A root with no such path is not in the list.
///
/// [`TurnEnd::other_files`]: crate::TurnEnd::other_files
pub(crate) fn others(roots: Vec<Others>, all: &[PathBuf]) -> Vec<(PathBuf, OtherFiles)> {
    let mut found = Vec::new();
    for root in roots {
        let deeper = deeper_roots(&root.root, all);
        let mut paths = root
            .paths
            .iter()
            .filter(|path| !deeper.iter().any(|below| Path::new(path).starts_with(below)));
        let Some(first) = paths.next() else { continue };
        let files = u32::try_from(paths.count().saturating_add(1)).unwrap_or(u32::MAX);
        let first = format!("{}{first}", root.shown);
        found.push((root.root, OtherFiles { files, first }));
    }
    found
}

/// The roots of `all` strictly below `root`, relative to it.
pub(crate) fn deeper_roots(root: &Path, all: &[PathBuf]) -> Vec<PathBuf> {
    all.iter()
        .filter_map(|other| other.strip_prefix(root).ok())
        .filter(|below| !below.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .collect()
}

/// The prefix that shows a path below `root`, as the protocol's
/// [`FileChange::path`] says: empty for the turn's project root, `~/...` below the home
/// directory, else the absolute path, each with a final `/`.
pub fn shown_prefix(root: &Path, project: Option<&Path>, home: &Path) -> String {
    if project == Some(root) {
        return String::new();
    }
    match root.strip_prefix(home) {
        Ok(below) if below.as_os_str().is_empty() => "~/".to_owned(),
        Ok(below) => format!("~/{}/", below.display()),
        Err(_) => {
            let text = root.display().to_string();
            if text.ends_with('/') { text } else { format!("{text}/") }
        }
    }
}

#[cfg(test)]
mod tests;
