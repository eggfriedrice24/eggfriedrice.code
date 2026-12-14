//! The `efr-meta:` line of a turn's commits (`pre`, `last` and `post`) and of an undo's
//! commits (`before`, `after` and the markers): one JSON object that says which root,
//! conversation, turn and undo the commit belongs to, and what the snapshot left out,
//! the modes it saw, the paths that the turn's calls (or the undo) changed and the
//! project's refs. A field that an older commit lacks reads as its default.

use std::collections::{BTreeMap, BTreeSet};

use crate::SnapshotError;
use crate::capture::LeftOut;
use crate::runner::Run;
use crate::snapshots::Snapshots;
use crate::store::Store;

/// The most left-out paths, modes and changed paths that one line names; the rest
/// only counts. A record of more changed paths keeps them all in a blob
/// ([`Snapshots::write_record`]).
pub(crate) const MAX_LEFT_OUT: usize = 1000;
pub(crate) const MAX_MODES: usize = 1000;
pub(crate) const MAX_TOUCHED: usize = 5000;

/// The name of the ref, below the refs of a turn or of an undo, that keeps the blob of
/// a record over [`MAX_TOUCHED`] paths, so the collector does not prune it.
pub(crate) const RECORD_REF: &str = "touched";

/// The paths that a turn's calls changed, or that an undo wrote, read back whole. Its
/// JSON is the blob of a record over [`MAX_TOUCHED`] paths: `touched`, `mixed` (each a
/// sorted list) and `cut`.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Record {
    #[serde(rename = "touched")]
    pub(crate) paths: BTreeSet<String>,
    /// The paths of `paths` that another program changed too in the turn, between two
    /// calls or after the last one: undo acts on them only with `force` (efr's r017
    /// plan, 4.9).
    pub(crate) mixed: BTreeSet<String>,
    /// True when paths are missing: a commit of an older efr cut its record at
    /// [`MAX_TOUCHED`] and kept no blob, or the blob is gone.
    pub(crate) cut: bool,
}

/// The `efr-meta:` line of one commit.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct Meta {
    pub(crate) conversation: String,
    pub(crate) turn: String,
    /// `pre`, `last` or `post`; empty in a commit from before phase B.
    pub(crate) phase: String,
    pub(crate) root: String,
    /// The prefix of the root's paths.
    pub(crate) shown: String,
    /// The project's `HEAD`: the branch it names (`refs/heads/main`) or a commit id.
    pub(crate) head: Option<String>,
    pub(crate) at: String,
    /// The mode of the turn (`auto`, `cautious`, `manual`), as the daemon names it.
    pub(crate) mode: Option<String>,
    /// The `(dev, ino)` of the root.
    pub(crate) dev_ino: Option<(u64, u64)>,
    /// The changed paths that are ignored, whose content the diff leaves out.
    pub(crate) hidden: Vec<String>,
    /// What the snapshot left out, at most [`MAX_LEFT_OUT`].
    pub(crate) left_out: Vec<LeftOut>,
    pub(crate) left_out_more: u32,
    /// Modes other than 0644 and 0755 of the files that the snapshots saw, at most
    /// [`MAX_MODES`].
    pub(crate) modes: BTreeMap<String, u32>,
    /// The paths that the turn's calls changed so far, at most [`MAX_TOUCHED`].
    pub(crate) touched: Vec<String>,
    /// True when the turn's calls changed more paths than [`MAX_TOUCHED`].
    pub(crate) touched_more: bool,
    /// With `touched_more`: the blob that holds the whole record. A commit of an older
    /// efr has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) touched_blob: Option<String>,
    /// The paths of `touched` that another program changed too ([`Record::mixed`]),
    /// when the line holds the whole record; past [`MAX_TOUCHED`] the blob holds them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub(crate) mixed: Vec<String>,
    /// True when a snapshot of the root failed in the turn, so the record of what the
    /// turn changed is not complete.
    pub(crate) failed: bool,
    /// The project's git dirs that the daemon trusts, and their `(dev, ino)`.
    pub(crate) git: Option<GitMeta>,
    /// The project's refs at this snapshot: name to commit id, `HEAD` included.
    pub(crate) refs: BTreeMap<String, String>,
    /// The mirror of the project's refs: `taken`, or why there is none.
    pub(crate) mirror: Option<String>,
    /// The number of files in the tree.
    pub(crate) files: u32,
    /// The undo that wrote this commit (`before`, `after`, `started`, `undone`,
    /// `redone`, `home`); `None` in a commit of a turn.
    pub(crate) undo: Option<String>,
}

/// The project's git dirs as a turn's first commit records them.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(crate) struct GitMeta {
    pub(crate) git_dir: String,
    pub(crate) common_dir: String,
    pub(crate) git_dir_dev_ino: (u64, u64),
    pub(crate) common_dir_dev_ino: (u64, u64),
}

impl Meta {
    /// Sets the left-out record, cut at [`MAX_LEFT_OUT`].
    pub(crate) fn set_left_out(&mut self, left_out: &[LeftOut]) {
        let mut sorted = left_out.to_vec();
        sorted.sort();
        sorted.dedup();
        self.left_out_more =
            u32::try_from(sorted.len().saturating_sub(MAX_LEFT_OUT)).unwrap_or(u32::MAX);
        sorted.truncate(MAX_LEFT_OUT);
        self.left_out = sorted;
    }

    /// Sets the modes, cut at [`MAX_MODES`].
    pub(crate) fn set_modes(&mut self, modes: &BTreeMap<String, u32>) {
        self.modes =
            modes.iter().take(MAX_MODES).map(|(path, mode)| (path.clone(), *mode)).collect();
    }

    /// Sets the record of the line from `paths` and `mixed`: the first [`MAX_TOUCHED`]
    /// paths, and `touched_more` when there are more or the record was `cut`; `mixed`
    /// only with all paths. With `touched_more` the line names `known`, a blob that holds
    /// this record already. True when the line needs a new blob of the whole record
    /// ([`Snapshots::write_record_blob`]).
    pub(crate) fn set_record(
        &mut self,
        paths: &BTreeSet<String>,
        mixed: &BTreeSet<String>,
        cut: bool,
        known: Option<String>,
    ) -> bool {
        self.touched = paths.iter().take(MAX_TOUCHED).cloned().collect();
        // NOTE: a record that was cut stays cut; only its blob can say so.
        self.touched_more = paths.len() > MAX_TOUCHED || cut;
        self.mixed = if self.touched_more { Vec::new() } else { mixed.iter().cloned().collect() };
        self.touched_blob = known.filter(|_| self.touched_more);
        self.touched_more && self.touched_blob.is_none()
    }

    /// Sets the record of the line to the record of `other`, its blob too.
    pub(crate) fn copy_record_of(&mut self, other: Meta) {
        self.touched = other.touched;
        self.touched_more = other.touched_more;
        self.mixed = other.mixed;
        self.touched_blob = other.touched_blob;
    }

    /// The command of `update-ref --stdin` that points `name`, the [`RECORD_REF`] of the
    /// commit's turn or undo, at the blob of the record; empty when the record has
    /// none.
    pub(crate) fn record_ref(&self, name: &str) -> String {
        self.touched_blob.as_ref().map(|blob| format!("update {name} {blob}\n")).unwrap_or_default()
    }

    /// The commit message of a turn's commit of `phase`, with this line.
    pub(crate) fn message(&self) -> String {
        let line = serde_json::to_string(self).unwrap_or_else(|_| "{}".to_owned());
        format!("efr turn {} {}\n\nefr-meta: {line}\n", self.turn, self.phase)
    }

    /// The `efr-meta:` line of a commit's text (`git cat-file commit`), or the default.
    pub(crate) fn of_commit(text: &str) -> Meta {
        text.lines()
            .find_map(|line| line.strip_prefix("efr-meta: "))
            .and_then(|line| serde_json::from_str(line).ok())
            .unwrap_or_default()
    }
}

impl Snapshots {
    /// Sets the record of `meta` to `paths`, with no cap: the line holds the first
    /// [`MAX_TOUCHED`], and past them `store` gets one blob of the whole record, which
    /// `touched_blob` names. The caller points the [`RECORD_REF`] of the turn or undo at
    /// it ([`Meta::record_ref`]) in the same ref update as the commit. A record within
    /// the cap runs no git command.
    pub(crate) async fn write_record(
        &self,
        store: &Store,
        meta: &mut Meta,
        record: &Record,
    ) -> Result<(), SnapshotError> {
        if meta.set_record(&record.paths, &record.mixed, record.cut, None) {
            self.write_record_blob(store, meta, record).await?;
        }
        Ok(())
    }

    /// Writes the blob of `record` into `store` and names it in `meta`, the line of the
    /// record ([`Meta::set_record`]); its id.
    pub(crate) async fn write_record_blob(
        &self,
        store: &Store,
        meta: &mut Meta,
        record: &Record,
    ) -> Result<String, SnapshotError> {
        let bytes = serde_json::to_vec(record)
            .map_err(|_| SnapshotError::BadOutput { command: "hash-object" })?;
        let out = self
            .runner()
            .checked(
                store,
                "hash-object",
                &["hash-object", "-w", "--stdin"],
                Run { stdin: Some(bytes), ..Run::default() },
            )
            .await?;
        let id = String::from_utf8_lossy(&out).trim().to_owned();
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(SnapshotError::BadOutput { command: "hash-object" });
        }
        meta.touched_blob = Some(id.clone());
        Ok(id)
    }

    /// The record of the commit whose line is `meta`, whole. A line within the cap is
    /// the record and runs no git command; past it, one `cat-file` reads the blob. A
    /// commit of an older efr with no blob, or a blob that is gone, gives the paths of
    /// the line with `cut`.
    pub(crate) async fn read_record(&self, store: &Store, meta: &Meta) -> Record {
        let line = || Record {
            paths: meta.touched.iter().cloned().collect(),
            mixed: meta.mixed.iter().cloned().collect(),
            cut: meta.touched_more,
        };
        let Some(blob) = meta.touched_blob.as_deref().filter(|_| meta.touched_more) else {
            return line();
        };
        let read = self
            .runner()
            .checked(store, "cat-file", &["cat-file", "blob", blob], Run::default())
            .await;
        let parsed = read.ok().and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok());
        match parsed {
            Some(whole) => whole,
            None => {
                tracing::warn!(root = %store.root().display(), blob, "the record of a turn's paths could not be read; undo acts on the paths of its line");
                line()
            }
        }
    }
}

#[cfg(test)]
mod tests;
