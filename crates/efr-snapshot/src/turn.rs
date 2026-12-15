//! The refs of a running turn in each store: `refs/efr/<conversation>/<turn>/pre` at
//! the turn's first snapshot of a root, `/last` after each call that changed files in
//! it, and `/post` at the turn's end ([`Snapshots::turn_end`]). Each commit's
//! `efr-meta:` line carries the paths that the turn's calls changed (`touched`), so an
//! undo acts on those paths only, and a change between two calls stays.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};

use efr_protocol::{ConversationId, FileChanges, OtherFiles, TurnId};

use crate::SnapshotError;
use crate::capture::{LeftOut, LeftOutReason, Limits};
use crate::changes::{self, Others, RootChange, Shown};
use crate::meta::{GitMeta, MAX_TOUCHED, Meta, RECORD_REF, Record};
use crate::mirror::{MIRROR_FETCH_FAILED, Mirror};
use crate::object::{ObjectId, link_id};
use crate::project_git::{GitDirs, Pins, ProjectGit, ProjectRefs};
use crate::runner::Run;
use crate::snapshots::{Missed, Pin, Root, Snap, Snapshots, Taking};
use crate::store::{self, Store};
use crate::undo::current::{self, Current};

/// Which snapshot of a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Phase {
    /// The turn's first snapshot of a root.
    Pre,
    /// The turn's last snapshot of a root, at its end.
    Post,
}

/// One kept snapshot of a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    /// The root.
    pub root: PathBuf,
    /// Which snapshot.
    pub phase: Phase,
    /// The commit in the root's store.
    pub commit: String,
    /// The files in its tree.
    pub files: u32,
    /// The paths that it left out.
    pub skipped: u32,
    /// How long it took.
    pub ms: u64,
}

/// What [`Snapshots::turn_end`] found at the end of a turn.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TurnEnd {
    /// What the turn changed in files; `None` when it changed nothing.
    pub changes: Option<FileChanges>,
    /// The `pre` and `post` snapshot of each root that kept them.
    pub snapshots: Vec<SnapshotInfo>,
    /// What the `pre` or `post` snapshot of a root left out, as absolute paths, each
    /// once; a root with too many files is itself in the list.
    pub left_out: Vec<(PathBuf, LeftOutReason)>,
    /// The roots whose record of the turn is not complete, and why:
    /// [`NOT_COVERED_FAILED`], [`NOT_COVERED_UNFINISHED`] or [`NOT_COVERED_STORE_CHANGED`].
    pub not_covered: Vec<(PathBuf, String)>,
    /// True when at least one root kept a complete record of the turn.
    pub kept: bool,
    /// The roots whose project's refs the turn moved, and which, when the turn's mirror
    /// holds them, so undo can move them back.
    pub refs_moved: Vec<(PathBuf, MovedRefs)>,
    /// The files that changed in a root with no call of the turn, such as a file that
    /// another program saved between two calls, and that git does not ignore: per root,
    /// their count and the first path in sorted order, in the form of the changes row.
    /// Only for a root whose record of the turn is complete.
    pub other_files: Vec<(PathBuf, OtherFiles)>,
    /// What the calls that stopped before their compare after it changed, such as a
    /// call that an interrupt stopped: the end of the turn compares the tree before
    /// each such call with its root, so the window of the call ends with the turn.
    /// `None` when no such call changed a file, and for a call whose compare after it
    /// failed.
    pub stopped: Option<FileChanges>,
    /// The entries of [`changes`](Self::changes) that only a forced undo reverts: those
    /// whose path, or the path that a renamed file had, another program or a job of the
    /// turn changed too (the mixed paths of the record). A rename is one entry, and a
    /// path that is back at its old content is none. `None` when no entry needs
    /// `--force`.
    pub forced: Option<FileChanges>,
    /// The roots of [`not_covered`](Self::not_covered) with [`NOT_COVERED_UNFINISHED`]
    /// where no call ran on, each with the numbers of the jobs of the turn that wrote in
    /// it while the turn ran, sorted: only jobs left its record not complete, so the end
    /// of the turn can name them. A root where no job wrote is not in the list.
    pub jobs: Vec<(PathBuf, Vec<u32>)>,
}

/// The reason in [`TurnEnd::not_covered`] for a root whose snapshot failed in the turn.
pub const NOT_COVERED_FAILED: &str = "a snapshot failed";
/// The reason in [`TurnEnd::not_covered`] for a root that a command can still change
/// after the snapshot of its call, because it ran on past its call (such as after its
/// timeout) or is a job of the running turn.
pub const NOT_COVERED_UNFINISHED: &str = "a call did not finish";
/// The reason in [`TurnEnd::not_covered`] for a root whose `pre` ref is gone or moved,
/// as when an approved command outside the sandbox changed efr's store.
pub const NOT_COVERED_STORE_CHANGED: &str = "the snapshot store changed";
/// The start of the reason in [`TurnEnd::not_covered`] for a git root whose refs the
/// turn's mirror does not hold; why follows, such as `refs: shallow`,
/// `refs: alternates`, `refs: over snapshot.mirror_max_mib`, `refs: mirror over
/// budget` or `refs: the git dir is not trusted`.
pub const NOT_COVERED_REFS: &str = "refs: ";

/// What the `mirror` field of a `pre` line says when the store holds the mirror.
pub(crate) const MIRROR_TAKEN: &str = "taken";

/// One root of a running turn.
#[derive(Debug, Clone)]
pub(crate) struct TurnRoot {
    pub(crate) root: Root,
    pub(crate) state: State,
}

/// What a running turn has of one root.
#[derive(Debug, Clone)]
pub(crate) enum State {
    /// The first snapshot, its commit and what the turn's calls changed since.
    Kept(Box<Kept>),
    /// The root has more files than `snapshot.max_files`.
    TooLarge,
    /// The first snapshot or its ref failed, so no later snapshot becomes `pre`.
    Failed,
}

/// The turn's `pre` of one root, and what the turn's calls changed.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub(crate) pre: Snap,
    pub(crate) commit: String,
    /// The `efr-meta:` line of `pre`, the base of `last` and `post`.
    pub(crate) meta: Meta,
    pub(crate) touched: BTreeSet<String>,
    /// True when a later snapshot of the root failed in the turn, or a command can write
    /// after the snapshot of its call.
    pub(crate) failed: bool,
    /// True when every gap of [`failed`](Self::failed) is a command that can write
    /// after the snapshot of its call, such as one past its timeout or a job: the turn
    /// end then says [`NOT_COVERED_UNFINISHED`].
    pub(crate) unfinished: bool,
    /// True when a call that is not the start of a job ran on past its answer
    /// ([`Gap::RanOn`]).
    pub(crate) ran_on: bool,
    /// The numbers of the jobs of the turn that wrote in the root while the turn ran
    /// ([`Gap::JobWrote`]).
    pub(crate) jobs: BTreeSet<u32>,
    /// The numbers of the jobs that a call of the turn started in the root and whose
    /// end the turn did not see yet ([`Gap::JobStarts`]).
    pub(crate) open_jobs: BTreeSet<u32>,
    /// What the turn's first snapshot took of the project's refs; `None` for a root
    /// that is no git work tree.
    pub(crate) mirror: Option<Mirror>,
    /// The trees before the calls that ended with no compare after them: an
    /// interrupted call, or one whose compare failed. The end of the turn compares
    /// each with the root, so the window of such a call ends with the turn.
    pub(crate) handed: Vec<Handed>,
    /// The paths of `touched` that another program changed too ([`Record::mixed`]).
    pub(crate) mixed: BTreeSet<String>,
    /// The tree of the newest compare of the root: `pre`, then the tree after each
    /// call. A snapshot before a call with another tree finds what changed between two
    /// calls. `None` after a call that ended with no compare ([`Snapshots::hand`]): no
    /// tree tells what changed since.
    pub(crate) seen: Option<String>,
    /// The paths that changed between two calls and that no call changed yet, at most
    /// [`MAX_TOUCHED`]: a call that changes one later makes it mixed.
    pub(crate) between: BTreeSet<String>,
    /// The blob of the record that `last` names, once the record is over
    /// [`MAX_TOUCHED`].
    pub(crate) blob: Option<WrittenBlob>,
    _pin: Pin,
}

/// The tree of a root before a call that ended with no compare after it
/// ([`Kept::handed`]).
#[derive(Debug, Clone)]
pub(crate) struct Handed {
    tree: String,
    /// True when the call stopped: its snapshot dropped before the compare after it, as
    /// when an interrupt stops the call. False when its compare after it failed.
    stopped: bool,
    /// Keeps `tree` until the end of the turn compares it.
    _pin: Pin,
}

/// A blob of a turn's record that the turn wrote, with the size of the record that it
/// holds.
#[derive(Debug, Clone)]
pub(crate) struct WrittenBlob {
    /// The number of its paths.
    paths: usize,
    /// The number of its mixed paths.
    mixed: usize,
    id: String,
}

impl Kept {
    /// The blob that holds the record as it is now: the last one written, when the
    /// record did not grow since. A record only grows.
    fn known_blob(&self) -> Option<String> {
        self.blob
            .as_ref()
            .filter(|blob| blob.paths == self.touched.len() && blob.mixed == self.mixed.len())
            .map(|blob| blob.id.clone())
    }

    /// The record as it is now.
    fn record(&self) -> Record {
        Record { paths: self.touched.clone(), mixed: self.mixed.clone(), cut: false }
    }

    /// Adds the paths of `changes`, and where a renamed file was, to `touched`, as
    /// [`add_path`](Self::add_path) does.
    fn add(&mut self, changes: &[RootChange], job: bool) {
        for change in changes {
            self.add_path(&change.path, job);
            if let Some(from) = &change.from {
                self.add_path(from, job);
            }
        }
    }

    /// Adds `path` to `touched`. A path that changed between two calls is mixed at its
    /// first touch. With `job`, a path that no call of the turn changed is mixed too: a
    /// job's window is long, so its paths need `force` (the user's answer 5 of efr's
    /// r017 plan).
    fn add_path(&mut self, path: &str, job: bool) {
        let new = !self.touched.contains(path);
        if self.between.remove(path) || (job && new) {
            self.mixed.insert(path.to_owned());
        }
        if new {
            self.touched.insert(path.to_owned());
        }
    }

    /// Notes `paths`, which changed with no call of the turn: a path of the record is
    /// mixed, another one waits in `between` while there is room.
    fn changed_between(&mut self, paths: impl IntoIterator<Item = String>) {
        for path in paths {
            if self.touched.contains(&path) {
                self.mixed.insert(path);
            } else if self.between.len() < MAX_TOUCHED {
                self.between.insert(path);
            }
        }
    }
}

/// Why the record of a root of a running turn is not complete ([`Snapshots::mark`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Gap {
    /// A snapshot of the root failed.
    Failed,
    /// A call ran on past its answer, such as one past its timeout, and can write after
    /// the snapshot after it.
    RanOn,
    /// The call that starts the job with this number: the job can write after the
    /// snapshot of its call. An end of the job in the turn with no write in the root
    /// closes the gap ([`Snapshots::close_job`]).
    JobStarts(u32),
    /// The job with this number wrote in the root while the turn ran.
    JobWrote(u32),
}

/// The entry of one path in a tree ([`Snapshots::note_target`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Entry {
    /// The tree has no entry of the path.
    Missing,
    /// A blob: true for a symbolic link, and its id.
    Blob(bool, ObjectId),
    /// A directory, a submodule or a line that did not parse.
    Other,
}

/// The entry of `path` in `listed`, the output of `ls-tree -z <tree> -- <path>`.
fn tree_entry(listed: &[u8], path: &str) -> Entry {
    let mut records = listed.split(|byte| *byte == 0).filter(|record| !record.is_empty());
    let Some(record) = records.next() else { return Entry::Missing };
    let Some((meta, name)) =
        std::str::from_utf8(record).ok().and_then(|text| text.split_once('\t'))
    else {
        return Entry::Other;
    };
    let mut parts = meta.split(' ');
    match (parts.next(), parts.next(), parts.next().and_then(ObjectId::parse)) {
        (Some(mode), Some("blob"), Some(id)) if name == path => Entry::Blob(mode == "120000", id),
        _ => Entry::Other,
    }
}

/// What a running turn has of one root, for a look from outside.
#[derive(Debug, Clone)]
pub(crate) enum View {
    /// A kept `pre`.
    Kept {
        /// True when a later snapshot failed.
        failed: bool,
        /// What the first snapshot took of the project's refs.
        mirror: Option<Mirror>,
    },
    /// The root has more files than `snapshot.max_files`.
    TooLarge,
    /// The first snapshot failed.
    Failed,
    /// The turn has no snapshot of the root.
    Missing,
}

/// The roots of a running turn.
#[derive(Debug, Clone)]
pub(crate) struct TurnRecord {
    pub(crate) conversation: ConversationId,
    pub(crate) roots: Vec<TurnRoot>,
}

/// `refs/efr/<conversation>/<turn>/<name>`.
pub(crate) fn turn_ref(conversation: ConversationId, turn: TurnId, name: &str) -> String {
    format!("refs/efr/{conversation}/{turn}/{name}")
}

impl Snapshots {
    /// True when the running turn `turn` has a snapshot of `root`, or tried one.
    pub(crate) fn in_turn(&self, turn: TurnId, root: &Path) -> bool {
        self.lock_turns()
            .get(&turn)
            .is_some_and(|record| record.roots.iter().any(|known| known.root.path() == root))
    }

    /// What the running turn `turn` has of `root`.
    pub(crate) fn view(&self, turn: TurnId, root: &Path) -> View {
        let turns = self.lock_turns();
        let known = turns
            .get(&turn)
            .and_then(|record| record.roots.iter().find(|known| known.root.path() == root));
        match known.map(|known| &known.state) {
            None => View::Missing,
            Some(State::Kept(kept)) => {
                View::Kept { failed: kept.failed, mirror: kept.mirror.clone() }
            }
            Some(State::TooLarge) => View::TooLarge,
            Some(State::Failed) => View::Failed,
        }
    }

    /// True when the running turn `turn` kept a `pre` of `root`.
    pub(crate) fn keeps(&self, turn: TurnId, root: &Path) -> bool {
        self.lock_turns().get(&turn).is_some_and(|record| {
            record
                .roots
                .iter()
                .any(|known| known.root.path() == root && matches!(known.state, State::Kept(_)))
        })
    }

    /// Makes `snap`, the turn's first snapshot of `root`, its `pre`: writes its commit
    /// and ref at once. A snapshot or a ref that failed marks the root for the turn, so
    /// no later snapshot becomes `pre`. The snapshot comes back when the call can use
    /// it.
    pub(crate) async fn start_root(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        root: &Root,
        snap: Result<Snap, Missed>,
        limits: &Limits,
    ) -> Option<Snap> {
        let state = match &snap {
            Ok(snap) => match self.write_pre(conversation, turn, root, snap, limits).await {
                Ok((commit, meta, mirror)) => State::Kept(Box::new(Kept {
                    pre: snap.clone(),
                    commit,
                    meta,
                    touched: BTreeSet::new(),
                    failed: false,
                    unfinished: false,
                    ran_on: false,
                    jobs: BTreeSet::new(),
                    open_jobs: BTreeSet::new(),
                    mirror,
                    handed: Vec::new(),
                    mixed: BTreeSet::new(),
                    seen: Some(snap.tree.clone()),
                    between: BTreeSet::new(),
                    blob: None,
                    _pin: Pin::new(self.slot(root.path()), &snap.tree),
                })),
                Err(error) => {
                    tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.path().display(), "the first snapshot of a turn could not be kept");
                    State::Failed
                }
            },
            Err(Missed::TooLarge) => State::TooLarge,
            Err(Missed::Failed) => State::Failed,
        };
        let usable = matches!(state, State::Kept(_));
        let mut turns = self.lock_turns();
        let record =
            turns.entry(turn).or_insert_with(|| TurnRecord { conversation, roots: Vec::new() });
        if record.roots.iter().any(|known| known.root.path() == root.path()) {
            return snap.ok();
        }
        record.roots.push(TurnRoot { root: root.clone(), state });
        if usable { snap.ok() } else { None }
    }

    /// Marks the kept `pre` of `root` in the turn `turn` as not complete: a later
    /// snapshot failed, so the turn's calls may have changed paths that `touched` lacks.
    pub(crate) fn mark_failed(&self, turn: TurnId, root: &Path) {
        self.mark(turn, root, Gap::Failed);
    }

    /// Hands `tree`, the snapshot of `root` before a call of the turn `turn` that ended
    /// with no compare after it, to the turn's record: the end of the turn compares it
    /// with the root and adds what changed to `touched`. `pin` keeps the tree until
    /// then. `stopped` says that the call stopped before its compare, so the end of the
    /// turn also reports what changed ([`TurnEnd::stopped`]). Nothing happens for a
    /// root that the turn kept no `pre` of.
    pub(crate) fn hand(&self, turn: TurnId, root: &Path, tree: String, pin: Pin, stopped: bool) {
        self.with_kept(turn, root, |_, kept| {
            kept.handed.push(Handed { tree, stopped, _pin: pin });
            // NOTE: what changed since is the call's or another program's, and no
            // compare can tell them apart, so the next snapshot starts a new window.
            kept.seen = None;
        });
    }

    /// Notes in the record of `root` in the running turn `turn` the paths that changed
    /// with no call of the turn: what differs between the newest compare and `tree`, a
    /// snapshot taken now, less `own`, the paths that a file tool of the turn wrote
    /// meanwhile. `tree` becomes the newest compare (efr's r017 plan, 4.9). Equal trees
    /// run no git command; else one `diff-tree` runs.
    pub(crate) async fn note_between(
        &self,
        turn: TurnId,
        root: &Path,
        tree: &str,
        own: &BTreeSet<String>,
    ) {
        let seen = self.with_kept(turn, root, |_, kept| kept.seen.replace(tree.to_owned()));
        let Some(seen) = seen.flatten().filter(|seen| seen != tree) else { return };
        let Some(changed) = self.changed_names(root, &seen, tree).await else { return };
        self.with_kept(turn, root, |_, kept| {
            kept.changed_between(changed.into_iter().filter(|path| !own.contains(path)));
        });
    }

    /// Notes in the record of `root` in the running turn `turn` whether another program
    /// changed `relative`, a path that a file tool of the turn writes next, since the
    /// newest compare: so the write makes the path mixed, as [`note_between`] does for
    /// a path that a call did not write. It costs one `ls-tree` of the one path and one
    /// read of the one file, not a snapshot of the root. False when only a snapshot of
    /// the changes can tell: the newest compare has no entry of the path but the path
    /// is there now (an ignored file, a file over the size limit, or a new file of
    /// another program), or the tree or the file could not be read.
    ///
    /// [`note_between`]: Self::note_between
    pub(crate) async fn note_target(&self, turn: TurnId, root: &Path, relative: &str) -> bool {
        // NOTE: with no newest compare, the write after the tool notes nothing either.
        let Some(Some(seen)) = self.with_kept(turn, root, |_, kept| kept.seen.clone()) else {
            return true;
        };
        let store = Store::new(self.dir(), root);
        let args = ["ls-tree", "-z", "--full-tree", seen.as_str(), "--", relative];
        let run = Run { literal: true, ..Run::default() };
        let Ok(listed) = self.runner().checked(&store, "ls-tree", &args, run).await else {
            return false;
        };
        let entry = tree_entry(&listed, relative);
        let (base, path) = (root.to_path_buf(), relative.to_owned());
        let read = self.runner().blocking(root, move || current::read(&base, &path)).await;
        let Ok(now) = read else { return false };
        let now = match now {
            Current::Missing => None,
            Current::File { id, .. } => Some((false, id)),
            Current::Link { target } => Some((true, link_id(&target))),
            Current::Unknown => return false,
        };
        let changed = match (entry, now) {
            (Entry::Missing, None) => false,
            (Entry::Missing, Some(_)) | (Entry::Other, _) => return false,
            (Entry::Blob(link, id), now) => now != Some((link, id)),
        };
        if changed {
            self.with_kept(turn, root, |_, kept| kept.changed_between([relative.to_owned()]));
        }
        true
    }

    /// Runs `f` on the kept `pre` of `root` in the running turn `turn`, with the
    /// conversation of the turn; `None` when the turn kept no `pre` of the root.
    fn with_kept<T>(
        &self,
        turn: TurnId,
        root: &Path,
        f: impl FnOnce(ConversationId, &mut Kept) -> T,
    ) -> Option<T> {
        let mut turns = self.lock_turns();
        let record = turns.get_mut(&turn)?;
        let conversation = record.conversation;
        record
            .roots
            .iter_mut()
            .find_map(|known| match &mut known.state {
                State::Kept(kept) if known.root.path() == root => Some(kept),
                _ => None,
            })
            .map(|kept| f(conversation, kept))
    }

    /// Marks the kept `pre` of `root` in the turn `turn` as not complete, for `gap`.
    pub(crate) fn mark(&self, turn: TurnId, root: &Path, gap: Gap) {
        let mut turns = self.lock_turns();
        let Some(record) = turns.get_mut(&turn) else { return };
        for known in &mut record.roots {
            if known.root.path() == root
                && let State::Kept(kept) = &mut known.state
            {
                let unfinished = gap != Gap::Failed;
                kept.unfinished = unfinished && (kept.unfinished || !kept.failed);
                kept.failed = true;
                match gap {
                    Gap::RanOn => kept.ran_on = true,
                    Gap::JobStarts(job) => {
                        kept.open_jobs.insert(job);
                    }
                    Gap::JobWrote(job) => {
                        kept.open_jobs.remove(&job);
                        kept.jobs.insert(job);
                    }
                    Gap::Failed => {}
                }
            }
        }
    }

    /// Closes the gap of the job `job` in `root` for the running turn `turn`: the job
    /// ended and wrote nothing in the root. When each gap of the root was the start of
    /// such a job, the record of the root is complete again, so the end of the turn
    /// says nothing of it. One check of sets in memory; no store is read.
    pub(crate) fn close_job(&self, turn: TurnId, root: &Path, job: u32) {
        self.with_kept(turn, root, |_, kept| {
            // NOTE: `unfinished` with no call that ran on and no job that wrote means
            // that each gap was the start of a job.
            let only_starts = kept.unfinished && !kept.ran_on && kept.jobs.is_empty();
            if kept.open_jobs.remove(&job) && kept.open_jobs.is_empty() && only_starts {
                kept.failed = false;
                kept.unfinished = false;
            }
        });
    }

    /// Adds the paths of `changes` to the turn's `touched` paths of `root`, and moves
    /// its `last` ref to `tree`. The changes of a call make `tree` the newest compare;
    /// those of a job (`job`) do not, because the job's window is not the time since
    /// the last call.
    pub(crate) async fn touch(
        &self,
        turn: TurnId,
        root: &Path,
        changes: &[RootChange],
        tree: &str,
        job: bool,
    ) {
        let taken = self.with_kept(turn, root, |conversation, kept| {
            kept.add(changes, job);
            if !job {
                kept.seen = Some(tree.to_owned());
            }
            let mut meta = kept.meta.clone();
            meta.phase = "last".to_owned();
            // NOTE: over the cap, the blob of the record is written again only when the
            // record grew since, so a stop of efrd in the turn keeps every path.
            let grown = meta
                .set_record(&kept.touched, &kept.mixed, false, kept.known_blob())
                .then(|| kept.record());
            meta.failed = kept.failed;
            (conversation, meta, grown)
        });
        let Some((conversation, mut meta, grown)) = taken else { return };
        let slot = self.slot(root);
        meta.set_left_out(&slot.left_out());
        meta.set_modes(&slot.modes());
        let moved = async {
            if let Some(record) = grown {
                let store = Store::new(self.dir(), root);
                let id = self.write_record_blob(&store, &mut meta, &record).await?;
                let (paths, mixed) = (record.paths.len(), record.mixed.len());
                self.with_kept(turn, root, |_, kept| {
                    kept.blob = Some(WrittenBlob { paths, mixed, id });
                });
            }
            self.move_last(conversation, turn, root, tree, meta).await
        }
        .await;
        if let Err(error) = moved {
            tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "the last snapshot of a call could not be kept");
            self.mark_failed(turn, root);
        }
    }

    /// Adds the absolute `paths` to the turn's `touched` paths of each kept root that
    /// holds them, and returns those roots, each with its paths of `paths`.
    pub(crate) fn touch_paths(
        &self,
        turn: TurnId,
        paths: &[PathBuf],
    ) -> Vec<(PathBuf, BTreeSet<String>)> {
        let mut turns = self.lock_turns();
        let Some(record) = turns.get_mut(&turn) else { return Vec::new() };
        let mut touched_roots = Vec::new();
        for known in &mut record.roots {
            let State::Kept(kept) = &mut known.state else { continue };
            let mut own = BTreeSet::new();
            for path in paths {
                let Ok(relative) = path.strip_prefix(known.root.path()) else { continue };
                match relative.to_str() {
                    Some("") => {}
                    Some(relative) => {
                        kept.add_path(relative, false);
                        own.insert(relative.to_owned());
                    }
                    // NOTE: a snapshot never holds a name that is not UTF-8, so undo
                    // cannot act on it either way.
                    None => {}
                }
            }
            if !own.is_empty() {
                touched_roots.push((known.root.path().to_path_buf(), own));
            }
        }
        touched_roots
    }

    /// Ends the turn `turn`: snapshots each of its roots a last time (`post`), keeps
    /// it as `refs/efr/<conversation>/<turn>/post` (a child of `pre`), and lists what
    /// the turn changed, what its snapshots left out, and the roots whose record is not
    /// complete.
    pub async fn turn_end(&self, turn: TurnId, limits: Limits) -> TurnEnd {
        let Some(record) = self.lock_turns().remove(&turn) else { return TurnEnd::default() };
        let conversation = record.conversation;
        let all: Vec<PathBuf> =
            record.roots.iter().map(|known| known.root.path().to_path_buf()).collect();
        let ended = futures::future::join_all(
            record.roots.into_iter().map(|known| self.end_root(conversation, turn, known, limits)),
        )
        .await;
        let mut end = TurnEnd::default();
        let mut shown = Vec::new();
        let mut stopped = Vec::new();
        let mut forced = Vec::new();
        let mut others = Vec::new();
        let mut left_seen = HashSet::new();
        for root in ended {
            stopped.extend(root.stopped);
            forced.extend(root.forced);
            end.snapshots.extend(root.snapshots);
            for left in root.left_out {
                push_once(&mut end.left_out, &mut left_seen, left);
            }
            end.not_covered.extend(root.not_covered);
            end.jobs.extend(root.jobs);
            end.kept |= root.kept;
            end.refs_moved.extend(root.refs_moved);
            shown.extend(root.changes);
            others.extend(root.others);
        }
        end.changes = changes::merge(shown);
        end.stopped = changes::merge(stopped);
        // NOTE: the same merge as the changes row, so a path below a deeper root
        // counts once there too.
        end.forced = changes::merge(forced);
        end.other_files = changes::others(others, &all);
        end
    }

    /// Ends the turn `turn` as [`turn_end`](Self::turn_end) does, and lists only what
    /// it changed. `None` when the turn took no snapshot or changed nothing.
    pub async fn finish_turn(&self, turn: TurnId, limits: Limits) -> Option<FileChanges> {
        self.turn_end(turn, limits).await.changes
    }

    async fn end_root(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        known: TurnRoot,
        limits: Limits,
    ) -> RootEnd {
        let root = known.root;
        let path = root.path().to_path_buf();
        let mut end = RootEnd::default();
        let mut kept = match known.state {
            State::Kept(kept) => kept,
            State::TooLarge => {
                push_once(
                    &mut end.left_out,
                    &mut end.left_seen,
                    (path, LeftOutReason::RootTooLarge),
                );
                return end;
            }
            State::Failed => {
                end.not_covered.push((path, NOT_COVERED_FAILED.to_owned()));
                return end;
            }
        };
        end.snapshots.push(SnapshotInfo {
            root: path.clone(),
            phase: Phase::Pre,
            commit: kept.commit.clone(),
            files: kept.pre.files,
            skipped: u32::try_from(kept.pre.left_out.len()).unwrap_or(u32::MAX),
            ms: kept.pre.ms,
        });
        end.add_left_out(&path, &kept.pre.left_out);
        if let Some(reason) = kept.mirror.as_ref().and_then(|mirror| mirror.missing) {
            end.not_covered.push((path.clone(), format!("{NOT_COVERED_REFS}{reason}")));
        }
        // NOTE: a call that ended with no compare after it changed what it changed up
        // to now; the same compare as after a call, before `post`, takes its paths. Each
        // tree stays pinned until its compare ends.
        let mut stopped = Vec::new();
        for handed in std::mem::take(&mut kept.handed) {
            match self.changes_since(&path, &handed.tree, &limits, false).await {
                Ok(compared) => {
                    kept.add(&compared.changes, false);
                    if handed.stopped {
                        stopped.extend(compared.changes);
                    }
                }
                Err(_) => kept.failed = true,
            }
        }
        if !stopped.is_empty() {
            let shown = root.shown().to_owned();
            end.stopped = Some(Shown { root: path.clone(), shown, changes: stopped });
        }
        let post = match self.snap(&path, &limits, Taking::Ignored).await {
            Ok(post) => post,
            Err(missed) => {
                let reason = match missed {
                    Missed::TooLarge => LeftOutReason::RootTooLarge,
                    Missed::Failed => {
                        end.not_covered.push((path, NOT_COVERED_FAILED.to_owned()));
                        return end;
                    }
                };
                push_once(&mut end.left_out, &mut end.left_seen, (path.clone(), reason));
                end.not_covered.push((path, NOT_COVERED_FAILED.to_owned()));
                return end;
            }
        };
        end.add_left_out(&path, &post.left_out);
        let plain = if post.tree == kept.pre.tree {
            Some(Vec::new())
        } else {
            self.compare(&path, &kept.pre.tree, &post.tree).await
        };
        let hidden = match &plain {
            Some(plain) if !plain.is_empty() => self.ignored(&path, plain).await,
            _ => Vec::new(),
        };
        // NOTE: a new ignored file, such as a fresh `.env` that a shell call made, is no
        // file of another program: the snapshot of a call does not take it, the last
        // snapshot does.
        let ignored: HashSet<&str> = hidden.iter().map(String::as_str).collect();
        // NOTE: the window after the last call, as before each call (4.9); only a path
        // of the record can become mixed now. A handed call cleared `seen`: what changed
        // since it is the call's.
        if !kept.touched.is_empty()
            && let Some(seen) = kept.seen.as_deref().filter(|seen| *seen != post.tree)
            && let Some(changed) = self.changed_names(&path, seen, &post.tree).await
        {
            kept.changed_between(
                changed.into_iter().filter(|path| !ignored.contains(path.as_str())),
            );
        }
        let mut others = Vec::new();
        if let Some(plain) = plain.filter(|plain| !plain.is_empty()) {
            let store = Store::new(self.dir(), &path);
            match self.own_changes(&store, &kept.pre.tree, &post.tree, plain, &kept.touched).await {
                Ok(own) => {
                    let forced: Vec<RootChange> = own
                        .changes
                        .iter()
                        .filter(|change| change.names_any(&kept.mixed))
                        .cloned()
                        .collect();
                    let shown = || Shown {
                        root: path.clone(),
                        shown: root.shown().to_owned(),
                        changes: Vec::new(),
                    };
                    if !forced.is_empty() {
                        end.forced = Some(Shown { changes: forced, ..shown() });
                    }
                    if !own.changes.is_empty() {
                        end.changes = Some(Shown { changes: own.changes, ..shown() });
                    }
                    others = own.others;
                    others.retain(|path| changes::is_other_file(path, &kept.touched, &ignored));
                }
                Err(error) => {
                    tracing::warn!(error = %efr_stdx::with_causes(&error), root = %path.display(), "the turn's own changes could not be found");
                }
            }
        }
        if !self.pre_holds(conversation, turn, &path, &kept.commit).await {
            end.not_covered.push((path, NOT_COVERED_STORE_CHANGED.to_owned()));
            return end;
        }
        let mut meta = kept.meta.clone();
        meta.phase = "post".to_owned();
        meta.hidden = hidden;
        meta.files = post.files;
        meta.failed = kept.failed;
        meta.set_left_out(&post.left_out);
        meta.set_modes(&post.modes);
        let needs_blob = meta.set_record(&kept.touched, &kept.mixed, false, kept.known_blob());
        if let Some((dirs, pins)) = kept.mirror.as_ref().and_then(|mirror| mirror.git.as_ref()) {
            match self.refs_at_end(dirs, *pins).await {
                Ok(refs) => {
                    meta.head = refs.head_ref.clone().or_else(|| refs.head_commit.clone());
                    meta.refs = refs_with_head(&refs);
                    let mirrored =
                        kept.mirror.as_ref().is_some_and(|mirror| mirror.missing.is_none());
                    let moved = moved_refs(&kept.meta, &meta);
                    if mirrored && moved.count > 0 {
                        end.refs_moved.push((path.clone(), moved));
                    }
                }
                Err(reason) => {
                    meta.head = None;
                    meta.refs.clear();
                    let already =
                        kept.mirror.as_ref().is_some_and(|mirror| mirror.missing.is_some());
                    if !already {
                        end.not_covered.push((path.clone(), format!("{NOT_COVERED_REFS}{reason}")));
                    }
                }
            }
        }
        let kept_post = async {
            if needs_blob {
                let store = Store::new(self.dir(), &path);
                self.write_record_blob(&store, &mut meta, &kept.record()).await?;
            }
            self.keep_post(conversation, turn, &path, &post.tree, &kept.commit, meta).await
        }
        .await;
        match kept_post {
            Ok(commit) => {
                end.snapshots.push(SnapshotInfo {
                    root: path.clone(),
                    phase: Phase::Post,
                    commit,
                    files: post.files,
                    skipped: u32::try_from(post.left_out.len()).unwrap_or(u32::MAX),
                    ms: post.ms,
                });
                if kept.failed {
                    let why =
                        if kept.unfinished { NOT_COVERED_UNFINISHED } else { NOT_COVERED_FAILED };
                    end.not_covered.push((path.clone(), why.to_owned()));
                    if kept.unfinished && !kept.ran_on && !kept.jobs.is_empty() {
                        end.jobs = Some((path.clone(), kept.jobs.iter().copied().collect()));
                    }
                } else {
                    end.kept = true;
                    // NOTE: a root whose record is not complete names no file of
                    // another program: such a file can be a call's.
                    end.others = (!others.is_empty()).then(|| Others {
                        root: path.clone(),
                        shown: root.shown().to_owned(),
                        paths: others,
                    });
                }
            }
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %path.display(), "the snapshots of a turn could not be kept");
                end.not_covered.push((path, NOT_COVERED_FAILED.to_owned()));
            }
        }
        end
    }

    /// Writes the commit of the turn's first snapshot `snap` of `root` and the ref
    /// `pre`, which must not exist yet. The `efr-meta:` line holds the root, the prefix
    /// of its paths, the project's `HEAD`, the mode, the root's `(dev, ino)`, what the
    /// snapshot left out and the modes.
    async fn write_pre(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        root: &Root,
        snap: &Snap,
        limits: &Limits,
    ) -> Result<(String, Meta, Option<Mirror>), SnapshotError> {
        let path = root.path().to_path_buf();
        let store = Store::new(self.dir(), &path);
        let slot = self.slot(&path);
        let _turn = slot.enter().await;
        let now = self.runner().clock().now();
        let time = format!("{} +0000", now.as_second());
        let looked = path.clone();
        let (head, dev_ino) = self
            .runner()
            .blocking(&path, move || {
                let dev_ino = std::fs::metadata(&looked)
                    .map(|metadata| (metadata.dev(), metadata.ino()))
                    .map_err(|source| SnapshotError::Io { path: looked.clone(), source });
                (store::project_head(&looked), dev_ino)
            })
            .await?;
        let mut meta = Meta {
            conversation: conversation.to_string(),
            turn: turn.to_string(),
            phase: "pre".to_owned(),
            root: path.to_string_lossy().into_owned(),
            shown: root.shown().to_owned(),
            head,
            at: now.to_string(),
            mode: root.mode().map(str::to_owned),
            dev_ino: Some(dev_ino?),
            files: snap.files,
            ..Meta::default()
        };
        meta.set_left_out(&snap.left_out);
        meta.set_modes(&snap.modes);
        let mirror = self.take_mirror(conversation, turn, root, &store, limits).await;
        if let Some(mirror) = &mirror {
            meta.mirror = Some(mirror.missing.unwrap_or(MIRROR_TAKEN).to_owned());
            if let Some((dirs, pins)) = &mirror.git {
                meta.git = Some(GitMeta {
                    git_dir: dirs.git_dir.to_string_lossy().into_owned(),
                    common_dir: dirs.common_dir.to_string_lossy().into_owned(),
                    git_dir_dev_ino: pins.git_dir,
                    common_dir_dev_ino: pins.common_dir,
                });
                meta.head =
                    mirror.refs.head_ref.clone().or_else(|| mirror.refs.head_commit.clone());
                meta.refs = refs_with_head(&mirror.refs);
            }
        }
        let commit = self.commit(&store, &snap.tree, None, meta.message(), &time).await?;
        let name = turn_ref(conversation, turn, "pre");
        self.runner().update_refs(&store, format!("create {name} {commit}\n")).await?;
        Ok((commit, meta, mirror))
    }

    /// The project's refs of `root` at the end of a turn, from the git dirs that its
    /// first snapshot pinned; `Err` with why not.
    async fn refs_at_end(&self, dirs: &GitDirs, pins: Pins) -> Result<ProjectRefs, &'static str> {
        let project = match ProjectGit::open_pinned(self.runner(), dirs, pins).await {
            Ok(project) => project,
            Err(Some(refusal)) => return Err(refusal.reason()),
            Err(None) => return Err(MIRROR_FETCH_FAILED),
        };
        project.refs().await.map_err(|_| MIRROR_FETCH_FAILED)
    }

    /// Points the turn's `last` ref of `root` at a commit of `tree` with `meta`.
    async fn move_last(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        root: &Path,
        tree: &str,
        meta: Meta,
    ) -> Result<(), SnapshotError> {
        let store = Store::new(self.dir(), root);
        let slot = self.slot(root);
        let _turn = slot.enter().await;
        let time = format!("{} +0000", self.runner().clock().now().as_second());
        let commit = self.commit(&store, tree, None, meta.message(), &time).await?;
        let name = turn_ref(conversation, turn, "last");
        let record = meta.record_ref(&turn_ref(conversation, turn, RECORD_REF));
        self.runner().update_refs(&store, format!("update {name} {commit}\n{record}")).await
    }

    /// Writes the turn's `post` of `root`, a commit of `tree` whose parent is `pre`,
    /// and removes its `last`.
    async fn keep_post(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        root: &Path,
        tree: &str,
        pre: &str,
        meta: Meta,
    ) -> Result<String, SnapshotError> {
        let store = Store::new(self.dir(), root);
        let slot = self.slot(root);
        let _turn = slot.enter().await;
        let time = format!("{} +0000", self.runner().clock().now().as_second());
        let commit = self.commit(&store, tree, Some(pre), meta.message(), &time).await?;
        let name = turn_ref(conversation, turn, "post");
        // NOTE: `post` holds all that `last` held, so `last` goes in the same step.
        let last = turn_ref(conversation, turn, "last");
        let record = meta.record_ref(&turn_ref(conversation, turn, RECORD_REF));
        self.runner()
            .update_refs(&store, format!("create {name} {commit}\ndelete {last}\n{record}"))
            .await?;
        Ok(commit)
    }

    /// True when the turn's `pre` ref of `root` still names `commit`.
    async fn pre_holds(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        root: &Path,
        commit: &str,
    ) -> bool {
        let store = Store::new(self.dir(), root);
        let name = turn_ref(conversation, turn, "pre");
        let found = self
            .runner()
            .run(&store, &["rev-parse", "--verify", "--quiet", name.as_str()], Run::default())
            .await;
        matches!(found, Ok(output) if output.success && String::from_utf8_lossy(&output.stdout).trim() == commit)
    }
}

/// What the end of a turn found in one root.
#[derive(Debug, Default)]
struct RootEnd {
    changes: Option<Shown>,
    /// What the stopped calls changed in the root ([`TurnEnd::stopped`]).
    stopped: Option<Shown>,
    /// The entries of `changes` that only a forced undo reverts ([`TurnEnd::forced`]).
    forced: Option<Shown>,
    /// The jobs that alone left the root not complete ([`TurnEnd::jobs`]).
    jobs: Option<(PathBuf, Vec<u32>)>,
    snapshots: Vec<SnapshotInfo>,
    left_out: Vec<(PathBuf, LeftOutReason)>,
    /// The entries of `left_out`, so a check for one costs O(1).
    left_seen: HashSet<(PathBuf, LeftOutReason)>,
    not_covered: Vec<(PathBuf, String)>,
    kept: bool,
    refs_moved: Vec<(PathBuf, MovedRefs)>,
    others: Option<Others>,
}

/// The most ref names that [`MovedRefs`] keeps: the end row of a turn names a few.
const MAX_MOVED_NAMES: usize = 3;

/// The refs of a root's project that a turn moved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedRefs {
    /// How many refs moved: a branch, tag or stash that moved, is new or is gone, and
    /// `HEAD` when it names another branch or another detached commit.
    pub count: u32,
    /// The full names of the first 3 of them, such as `refs/heads/main`, in sorted
    /// order; `HEAD` comes last.
    pub names: Vec<String>,
}

/// How many refs differ between the `pre` line `pre` and the `post` line `post`: a
/// branch, tag or stash that moved, is new or is gone, and `HEAD` when it names another
/// branch or another detached commit. `HEAD` that follows its branch is no move of its
/// own.
fn moved_refs(pre: &Meta, post: &Meta) -> MovedRefs {
    let names: BTreeSet<&String> =
        pre.refs.keys().chain(post.refs.keys()).filter(|name| *name != "HEAD").collect();
    let mut moved: Vec<&String> =
        names.into_iter().filter(|name| pre.refs.get(*name) != post.refs.get(*name)).collect();
    let head = "HEAD".to_owned();
    if pre.head != post.head {
        moved.push(&head);
    }
    MovedRefs {
        count: u32::try_from(moved.len()).unwrap_or(u32::MAX),
        names: moved.iter().take(MAX_MOVED_NAMES).map(|name| (*name).clone()).collect(),
    }
}

impl RootEnd {
    fn add_left_out(&mut self, root: &Path, left_out: &[LeftOut]) {
        for left in left_out {
            let path =
                if left.path.is_empty() { root.to_path_buf() } else { root.join(&left.path) };
            push_once(&mut self.left_out, &mut self.left_seen, (path, left.reason));
        }
    }
}

/// Adds `entry` to `list` when `seen` does not hold it yet. `list` keeps the order in
/// which each entry came first: it picks which lines the end of a turn shows within
/// `MAX_NOT_COVERED`, so a sorted set cannot take its place. `seen` holds the same
/// entries as `list`, so one call costs O(1), not O(len).
fn push_once(
    list: &mut Vec<(PathBuf, LeftOutReason)>,
    seen: &mut HashSet<(PathBuf, LeftOutReason)>,
    entry: (PathBuf, LeftOutReason),
) {
    if seen.insert(entry.clone()) {
        list.push(entry);
    }
}

/// The refs of `refs`, with `HEAD` and the commit it names.
pub(crate) fn refs_with_head(refs: &ProjectRefs) -> BTreeMap<String, String> {
    let mut all = refs.refs.clone();
    let head = refs
        .head_commit
        .clone()
        .or_else(|| refs.head_ref.as_ref().and_then(|name| refs.refs.get(name).cloned()));
    if let Some(head) = head {
        all.insert("HEAD".to_owned(), head);
    }
    all
}

#[cfg(test)]
mod tests;
