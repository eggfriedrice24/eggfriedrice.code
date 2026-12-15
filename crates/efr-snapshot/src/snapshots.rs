//! [`Snapshots`]: the store of every root and the snapshots of each call. The turn's
//! refs are in `turn.rs`.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use efr_protocol::{ConversationId, FileChanges, TurnId};
use efr_scope::{Git, Home};
use efr_stdx::time::{Clock, Stopwatch};

use crate::SnapshotError;
use crate::capture::{self, LeftOut, Limits, Reported, Staged};
use crate::changes::{self, RootChange, Shown};
use crate::project_git::GitDirs;
use crate::proof::{CallAfter, CallState, IndexDigests, RootFacts};
use crate::runner::{Run, Runner};
use crate::store::Store;
use crate::turn::{Gap, TurnRecord};

mod slot;

pub(crate) use slot::{Pin, Slot};

/// How long one git run of a snapshot may take. The first snapshot of a large root
/// hashes every file.
pub const DEFAULT_SNAPSHOT_TIMEOUT: Duration = Duration::from_secs(30);

/// The most paths that [`Snapshots::with_paths`] names on a command line.
const MAX_PATH_ARGS: usize = 1000;

/// The directory below efr's data root that holds every store.
pub const SNAPSHOTS_DIR: &str = "snapshots";

/// What [`Snapshots`] is built from.
#[derive(Debug, Clone)]
pub struct SnapshotParts {
    /// The directory of the stores, `$D/snapshots`, which the sandbox masks.
    pub dir: PathBuf,
    /// How git runs; the store adds its own hardening.
    pub git: Git,
    /// The home directory, for git's environment.
    pub home: Home,
    /// The clock of git's timeout and of the commits' times.
    pub clock: Arc<dyn Clock>,
    /// The user's own `core.excludesFile`, resolved once by the daemon, because the
    /// store's git reads no global config.
    pub excludes_file: Option<PathBuf>,
    /// How long one git run may take.
    pub timeout: Duration,
    /// The parent dir of every conversation's `$SCRATCH`. efr takes no snapshot of
    /// `$SCRATCH`, so a store of a root below it is from an older efr: no list of a
    /// conversation's stores holds it, and the collector deletes it.
    pub scratch: Option<PathBuf>,
}

/// A directory whose files a call can change: the turn's project or a project that a
/// line names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Root {
    path: PathBuf,
    shown: String,
    mode: Option<String>,
    dirs: Option<GitDirs>,
}

impl Root {
    /// The root at `path`, whose changed files show as `shown` and their path, such as
    /// `""` or `"~/p/app/"` ([`shown_prefix`](crate::shown_prefix)).
    pub fn new(path: impl Into<PathBuf>, shown: impl Into<String>) -> Self {
        Root { path: path.into(), shown: shown.into(), mode: None, dirs: None }
    }

    /// The root with the git dirs of its project that the daemon trusts. Only a root
    /// with them gets a mirror of its refs; this crate never reads a `.git` file of a
    /// root to find them.
    pub fn with_git(mut self, dirs: Option<GitDirs>) -> Self {
        self.dirs = dirs;
        self
    }

    /// The root with the mode of the turn (`auto`, `full`, `cautious`, `manual`), which the
    /// turn's first commit of the root records.
    pub fn with_mode(mut self, mode: impl Into<String>) -> Self {
        self.mode = Some(mode.into());
        self
    }

    /// The root's path.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The prefix of its changed files.
    pub fn shown(&self) -> &str {
        &self.shown
    }

    /// The mode of the turn, when the caller named it.
    pub fn mode(&self) -> Option<&str> {
        self.mode.as_deref()
    }

    /// The trusted git dirs of the root's project.
    pub fn git(&self) -> Option<&GitDirs> {
        self.dirs.as_ref()
    }
}

/// The snapshots before one call, which [`Snapshots::after_call`] compares with the
/// snapshots after it.
///
/// A call snapshot that is dropped without [`Snapshots::after_call`], such as the one
/// of a call that the user interrupted, hands its trees to the turn's record: the end
/// of the turn compares each with its root, so the paths that the call changed join
/// the turn's record and its window ends with the turn.
#[derive(Debug, Default)]
pub struct CallSnapshot {
    pub(crate) turn: Option<TurnId>,
    /// The conversation of the turn.
    pub(crate) conversation: Option<ConversationId>,
    pub(crate) before: Vec<(Root, String, Pin)>,
    /// The store that the drop hands the trees to; `None` once the snapshot after the
    /// call ran.
    pub(crate) owner: Option<Snapshots>,
    /// True when the call's command may still write after the snapshot after it.
    runs_on: bool,
    /// The number of the background job that the call starts: what runs on is the job.
    starts_job: Option<u32>,
    /// The facts of each root of `before` for the proof, by its path.
    facts: HashMap<PathBuf, RootFacts>,
    /// Why a root that the call asked for has no snapshot: the strongest reason.
    missed: Option<CallState>,
}

impl CallSnapshot {
    /// True when no root was snapshotted.
    pub fn is_empty(&self) -> bool {
        self.before.is_empty()
    }

    /// The canonical paths that the snapshots compare: each root and the trusted git
    /// dirs whose stamp it takes, sorted, each once: two work trees of one repository
    /// share their common dir. A path that a call can write and that lies below none
    /// of them is outside the proof.
    pub fn compared(&self) -> Vec<PathBuf> {
        let mut paths: Vec<PathBuf> = Vec::new();
        for (root, _, _) in &self.before {
            paths.push(root.path().to_path_buf());
            if let Some(dirs) = root.git() {
                paths.push(dirs.git_dir.clone());
                paths.push(dirs.common_dir.clone());
            }
        }
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    /// Says that the call's command can still run after its tool answered, such as one
    /// that ran past its timeout: [`Snapshots::after_call`] then marks the roots as not
    /// complete for the turn, since a later write would be missing from the record.
    #[must_use]
    pub fn runs_on(mut self, runs_on: bool) -> Self {
        self.runs_on |= runs_on;
        self
    }

    /// Says that the call starts the background job `job` (its number), which writes
    /// after the call: as [`runs_on`](Self::runs_on), but no call ran on, so the end of
    /// the turn can name the jobs that wrote in the root
    /// ([`TurnEnd::jobs`](crate::TurnEnd::jobs)), and a job that ends in the turn with no
    /// write leaves the root complete ([`Snapshots::after_job`]).
    #[must_use]
    pub fn starts_job(mut self, job: u32) -> Self {
        self.runs_on = true;
        self.starts_job = Some(job);
        self
    }

    /// Drops the snapshot of a call that did not run: its roots stay complete.
    pub fn discard(mut self) {
        self.owner = None;
    }

    /// The store that took the snapshot; `None` once the snapshot after the call ran or
    /// the snapshot was discarded.
    pub fn snapshots(&self) -> Option<Snapshots> {
        self.owner.clone()
    }

    /// Marks each root of the snapshot as not complete for its turn.
    fn mark_unfinished(&self, owner: &Snapshots) {
        let Some(turn) = self.turn else { return };
        let gap = self.starts_job.map_or(Gap::RanOn, Gap::JobStarts);
        for (root, _, _) in &self.before {
            owner.mark(turn, root.path(), gap);
        }
    }
}

impl Drop for CallSnapshot {
    fn drop(&mut self) {
        let (Some(owner), Some(turn)) = (self.owner.take(), self.turn) else { return };
        if self.before.is_empty() {
            return;
        }
        tracing::info!(
            roots = self.before.len(),
            "a call ended without its snapshot after it; the end of its turn compares its roots"
        );
        for (root, tree, pin) in std::mem::take(&mut self.before) {
            owner.hand(turn, root.path(), tree, pin, true);
        }
    }
}

/// One snapshot of a root: its tree and what it left out.
#[derive(Debug, Clone, Default)]
pub(crate) struct Snap {
    pub(crate) tree: String,
    /// The files in the tree.
    pub(crate) files: u32,
    /// How long the snapshot took.
    pub(crate) ms: u64,
    /// What the snapshots of the root left out by now.
    pub(crate) left_out: Vec<LeftOut>,
    /// What this snapshot left out of the files that git does not ignore.
    pub(crate) listed: Vec<LeftOut>,
    /// The modes other than 0644 and 0755 that they saw.
    pub(crate) modes: BTreeMap<String, u32>,
}

/// What [`Snapshots::changes_since`] compared.
#[derive(Debug, Clone, Default)]
pub(crate) struct Compared {
    /// The changes since the tree before.
    pub(crate) changes: Vec<RootChange>,
    /// The new tree, when the caller asked for it and something changed.
    pub(crate) tree: Option<String>,
    /// What the compare left out of the files that git does not ignore.
    pub(crate) listed: Vec<LeftOut>,
}

/// What one [`Snapshots::snap`] takes besides the changed files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taking {
    /// Nothing more: the snapshot of a call.
    Changes,
    /// The small ignored files: the turn's last snapshot, a coverage check after the
    /// turn's first snapshot, an undo.
    Ignored,
    /// The turn's first snapshot of the root: the small ignored files, after a refresh
    /// of the stat data of the index (`capture::refresh`).
    First,
}

/// Why a snapshot has no tree.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Missed {
    /// The root has more files than `snapshot.max_files`, now or a short time ago.
    TooLarge,
    /// git or the file system failed.
    Failed,
}

/// efr's own snapshot store: one bare repository per root below [`SnapshotParts::dir`]
/// (efr's auto spec, section 10).
///
/// Cheap to clone; the clones share the stores and the running turns. One snapshot of a
/// store runs at a time; snapshots of different roots run together.
#[derive(Debug, Clone)]
pub struct Snapshots {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    dir: PathBuf,
    runner: Runner,
    slots: Mutex<HashMap<PathBuf, Arc<Slot>>>,
    turns: Mutex<HashMap<TurnId, TurnRecord>>,
    /// The roots whose unreadable files the log named already.
    reported: Reported,
    /// The digest of each project index that a git stamp read.
    digests: Arc<IndexDigests>,
    /// [`SnapshotParts::scratch`].
    scratch: Option<PathBuf>,
}

impl Snapshots {
    /// The store of `parts`. Nothing is read or written until the first snapshot.
    pub fn new(parts: SnapshotParts) -> Self {
        let runner =
            Runner::new(parts.git, parts.home, parts.clock, parts.timeout, parts.excludes_file);
        Snapshots {
            inner: Arc::new(Inner {
                dir: parts.dir,
                runner,
                slots: Mutex::default(),
                turns: Mutex::default(),
                reported: Reported::default(),
                digests: Arc::default(),
                scratch: parts.scratch,
            }),
        }
    }

    /// The directory of the stores.
    pub fn dir(&self) -> &Path {
        &self.inner.dir
    }

    /// The parent dir of every `$SCRATCH` ([`SnapshotParts::scratch`]).
    pub(crate) fn scratch(&self) -> Option<PathBuf> {
        self.inner.scratch.clone()
    }

    pub(crate) fn runner(&self) -> &Runner {
        &self.inner.runner
    }

    /// Snapshots `roots` before a call of the turn `turn` that can write them. The
    /// first snapshot of a root in a turn is the turn's `pre`: it takes the small
    /// ignored files too, and its commit and ref are written at once. A root that
    /// cannot be snapshotted is left out, with a line in the log; when that happens in
    /// the turn, the turn's record of the root is not complete, and the end of the
    /// turn says so.
    pub async fn before_call(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        roots: Vec<Root>,
        limits: Limits,
    ) -> CallSnapshot {
        let roots = self.canonical(roots).await;
        let taken = futures::future::join_all(roots.into_iter().map(|root| async move {
            let first = !self.in_turn(turn, root.path());
            let taking = if first { Taking::First } else { Taking::Changes };
            let snap = self.snap(root.path(), &limits, taking).await;
            let missed = match &snap {
                Err(Missed::TooLarge) => CallState::TooLarge,
                _ => CallState::Failed,
            };
            let snap = if first {
                self.start_root(conversation, turn, &root, snap, &limits).await
            } else {
                match snap {
                    Ok(snap) => {
                        self.note_between(turn, root.path(), &snap.tree, &BTreeSet::new()).await;
                        Some(snap)
                    }
                    Err(_) => {
                        self.mark_failed(turn, root.path());
                        None
                    }
                }
            };
            let Some(snap) = snap else { return Err(missed) };
            let facts = self.root_facts(&root, snap.listed).await;
            let pin = Pin::new(self.slot(root.path()), &snap.tree);
            Ok((root, snap.tree, pin, facts))
        }))
        .await;
        let mut call = CallSnapshot {
            turn: Some(turn),
            conversation: Some(conversation),
            before: Vec::new(),
            owner: Some(self.clone()),
            runs_on: false,
            starts_job: None,
            facts: HashMap::new(),
            missed: None,
        };
        for taken in taken {
            match taken {
                Ok((root, tree, pin, facts)) => {
                    if let Some(facts) = facts {
                        call.facts.insert(root.path().to_path_buf(), facts);
                    }
                    call.before.push((root, tree, pin));
                }
                Err(missed) => {
                    call.missed = Some(call.missed.map_or(missed, |known| known.and(missed)));
                }
            }
        }
        call
    }

    /// Snapshots the roots of `call` again after the call and lists what changed.
    /// `None` when nothing changed or nothing could be compared. The paths that
    /// changed join the turn's `touched` paths of the root, and
    /// `refs/efr/<conversation>/<turn>/last` moves to the new tree.
    pub async fn after_call(&self, call: CallSnapshot, limits: Limits) -> Option<FileChanges> {
        self.after_call_state(call, limits).await.changes
    }

    /// [`after_call`](Self::after_call), and what the snapshots prove about the call
    /// besides its changes ([`CallState`]): the state is complete only when every root
    /// that the call asked for was taken before it and compared after it, the compare
    /// left out no path that may have changed, and the git stamp of each root is the
    /// same.
    pub async fn after_call_state(&self, call: CallSnapshot, limits: Limits) -> CallAfter {
        let mut call = call;
        call.owner = None;
        // NOTE: marked first, so the `last` ref that this snapshot moves says so too.
        if call.runs_on {
            call.mark_unfinished(self);
        }
        let turn = call.turn;
        let before = std::mem::take(&mut call.before);
        let mut facts = std::mem::take(&mut call.facts);
        // NOTE: a call with no root compared nothing, so it proves nothing.
        let mut state = match call.missed {
            Some(missed) => missed,
            None if before.is_empty() => CallState::Incomplete,
            None => CallState::Complete,
        };
        if call.runs_on {
            state = state.and(CallState::RunsOn);
        }
        let compared = futures::future::join_all(before.into_iter().map(|(root, before, pin)| {
            let facts = facts.remove(root.path());
            async move {
                let kept = turn.is_some_and(|turn| self.keeps(turn, root.path()));
                let compared = self.changes_since(root.path(), &before, &limits, kept).await;
                let compared = match compared {
                    Ok(compared) => {
                        drop(pin);
                        compared
                    }
                    Err(missed) => {
                        // NOTE: the end of the turn tries the compare once more, so the
                        // call's writes stay in its record (efr's r017 plan, 4.4).
                        if let Some(turn) = turn {
                            self.hand(turn, root.path(), before, pin, false);
                        }
                        let state = match missed {
                            Missed::TooLarge => CallState::TooLarge,
                            Missed::Failed => CallState::Failed,
                        };
                        return (None, state);
                    }
                };
                let Compared { changes, tree, listed } = compared;
                if let (Some(turn), Some(tree)) = (turn, tree) {
                    self.touch(turn, root.path(), &changes, &tree, false).await;
                }
                let watch = Stopwatch::start();
                let after = self.root_facts(&root, listed).await;
                tracing::debug!(phase = "snapshot_stamp", root = %root.path().display(), elapsed_ms = %watch, "phase=snapshot_stamp elapsed_ms={}", watch);
                let state = match (facts, after) {
                    (Some(before), Some(after)) => before.compare(&after),
                    _ => CallState::Incomplete,
                };
                let shown = Shown { root: root.path().to_path_buf(), shown: root.shown, changes };
                (Some(shown), state)
            }
        }))
        .await;
        let mut shown = Vec::new();
        for (root, root_state) in compared {
            shown.extend(root);
            state = state.and(root_state);
        }
        CallAfter { changes: changes::merge(shown), state }
    }

    /// The facts of `root` for the proof, with `listed`, what its snapshot left out of
    /// the files that git does not ignore; `None` when they could not be read.
    async fn root_facts(&self, root: &Root, listed: Vec<LeftOut>) -> Option<RootFacts> {
        let digests = Arc::clone(&self.inner.digests);
        let taken = root.clone();
        let facts = self
            .runner()
            .blocking(root.path(), move || RootFacts::take(&taken, &listed, &digests))
            .await;
        match facts {
            Ok(facts) => Some(facts),
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.path().display(), "the git stamp of a root could not be read");
                None
            }
        }
    }

    /// True when a root of `roots` has more files than `snapshot.max_files`, as the
    /// running turn `turn` or a recent snapshot found: the root is skipped, so no
    /// snapshot of it runs now. It counts no file.
    pub async fn knows_too_large(&self, turn: TurnId, roots: Vec<PathBuf>) -> bool {
        let now = self.runner().clock().now();
        self.canonical(roots.into_iter().map(|path| Root::new(path, "")).collect())
            .await
            .iter()
            .any(|root| {
                matches!(self.view(turn, root.path()), crate::turn::View::TooLarge)
                    || self.slot(root.path()).skipped(now)
            })
    }

    /// Makes sure that the turn `turn` has its `pre` snapshot of each of `roots`, before
    /// a file tool writes `target` (an absolute path) into one of them. For a root that
    /// the turn has already, it notes whether another program changed `target` since
    /// the newest compare: so a write of another program to a file that the tool then
    /// writes makes the path mixed, and a plain `efr undo` does not take it back. Every
    /// other path that changed meanwhile, [`after_write`](Self::after_write) notes. The
    /// check reads the one path in the newest tree and the one file
    /// ([`note_target`](Self::note_target)); only when that cannot tell, a snapshot of
    /// the changes notes what changed, as [`before_call`](Self::before_call) does.
    pub async fn before_write(
        &self,
        conversation: ConversationId,
        turn: TurnId,
        roots: Vec<Root>,
        target: &Path,
        limits: Limits,
    ) {
        let roots = self.canonical(roots).await;
        let owned = target.to_path_buf();
        let resolved = self.runner().blocking(target, move || resolve_parent(&owned)).await.ok();
        let resolved = resolved.as_deref();
        futures::future::join_all(roots.into_iter().map(|root| async move {
            if !self.in_turn(turn, root.path()) {
                let snap = self.snap(root.path(), &limits, Taking::First).await;
                self.start_root(conversation, turn, &root, snap, &limits).await;
                return;
            }
            let relative = resolved
                .and_then(|target| target.strip_prefix(root.path()).ok())
                .and_then(Path::to_str)
                .filter(|relative| !relative.is_empty());
            if let Some(relative) = relative
                && self.note_target(turn, root.path(), relative).await
            {
                return;
            }
            match self.snap(root.path(), &limits, Taking::Changes).await {
                Ok(snap) => {
                    self.note_between(turn, root.path(), &snap.tree, &BTreeSet::new()).await;
                }
                Err(_) => self.mark_failed(turn, root.path()),
            }
        }))
        .await;
    }

    /// Adds the files that a file tool of the turn `turn` wrote (absolute paths) to the
    /// turn's `touched` paths of the roots that hold them, and moves the turn's `last`
    /// ref of each such root to a snapshot taken now. So an efrd stop before the turn's
    /// end keeps the write and its path, and `efr undo --force` takes it back.
    pub async fn after_write(&self, turn: TurnId, written: Vec<PathBuf>, limits: Limits) {
        let first = written.first().cloned().unwrap_or_default();
        let resolved = self
            .runner()
            .blocking(&first, move || written.iter().map(|path| resolve_parent(path)).collect())
            .await;
        let resolved: Vec<PathBuf> = match resolved {
            Ok(resolved) => resolved,
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), "the paths of a file tool's write could not be read");
                return;
            }
        };
        let roots = self.touch_paths(turn, &resolved);
        futures::future::join_all(roots.into_iter().map(|(root, own)| async move {
            match self.snap(&root, &limits, Taking::Changes).await {
                Ok(snap) => {
                    self.note_between(turn, &root, &snap.tree, &own).await;
                    self.touch(turn, &root, &[], &snap.tree, false).await;
                }
                Err(_) => self.mark_failed(turn, &root),
            }
        }))
        .await;
    }

    pub(crate) fn lock_turns(&self) -> MutexGuard<'_, HashMap<TurnId, TurnRecord>> {
        self.inner.turns.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The lock of the store of the canonical `root`.
    pub(crate) fn slot(&self, root: &Path) -> Arc<Slot> {
        let mut slots = self.inner.slots.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(slots.entry(root.to_path_buf()).or_default())
    }

    /// `roots` with their canonical paths, without duplicates and without a root that
    /// is not a directory.
    pub(crate) async fn canonical(&self, roots: Vec<Root>) -> Vec<Root> {
        let first = roots.first().map(|root| root.path().to_path_buf()).unwrap_or_default();
        let resolved = self
            .runner()
            .blocking(&first, move || {
                let mut out: Vec<Root> = Vec::new();
                for root in roots {
                    let Ok(path) = std::fs::canonicalize(root.path()) else { continue };
                    if path.is_dir() && !out.iter().any(|known| known.path == path) {
                        out.push(Root { path, ..root });
                    }
                }
                out
            })
            .await;
        match resolved {
            Ok(roots) => roots,
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), "the roots of a snapshot could not be read");
                Vec::new()
            }
        }
    }

    /// One snapshot of the canonical `root` that takes what `taking` says, or why there
    /// is none, with a line in the log.
    pub(crate) async fn snap(
        &self,
        root: &Path,
        limits: &Limits,
        taking: Taking,
    ) -> Result<Snap, Missed> {
        let ignored = taking != Taking::Changes;
        let slot = self.slot(root);
        let _turn = slot.enter().await;
        let now = self.runner().clock().now();
        if slot.skipped(now) {
            tracing::debug!(root = %root.display(), "no snapshot of this root: it was skipped a short time ago");
            return Err(Missed::TooLarge);
        }
        let store = Store::new(self.dir(), root);
        let watch = Stopwatch::start();
        let cached = slot.tree();
        let mut listed = Vec::new();
        let taken: Result<Result<String, &str>, SnapshotError> = async {
            let captured = capture::stage(
                self.runner(),
                &self.inner.reported,
                &store,
                limits,
                capture::Take {
                    ignored,
                    refresh: taking == Taking::First,
                    fresh: cached.is_none(),
                },
                &slot.ready,
            )
            .await?;
            slot.note(&captured);
            listed = captured.listed;
            match captured.staged {
                Staged::Skipped(reason) => Ok(Err(reason)),
                Staged::Unchanged if cached.is_some() => Ok(Ok(cached.clone().unwrap_or_default())),
                Staged::Unchanged | Staged::Changed => {
                    capture::write_tree(self.runner(), &store).await.map(Ok)
                }
            }
        }
        .await;
        tracing::debug!(phase = "snapshot", root = %root.display(), ignored, elapsed_ms = %watch, "phase=snapshot elapsed_ms={}", watch);
        match taken {
            Ok(Ok(tree)) => {
                slot.set_tree(Some(tree.clone()));
                let files = store.index_entries().unwrap_or(0);
                Ok(Snap {
                    tree,
                    files: u32::try_from(files).unwrap_or(u32::MAX),
                    ms: u64::try_from(watch.elapsed().as_millis()).unwrap_or(u64::MAX),
                    left_out: slot.left_out(),
                    listed,
                    modes: slot.modes(),
                })
            }
            Ok(Err(reason)) => {
                slot.skip(now);
                tracing::debug!(root = %root.display(), reason, "no snapshot of this root");
                Err(Missed::TooLarge)
            }
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "a snapshot failed");
                Err(Missed::Failed)
            }
        }
    }

    /// The changes of the canonical `root` since the tree `before`: the index takes
    /// the root's changes and is compared with `before` directly. Without `tree`, the
    /// new tree is written only when a later snapshot needs it, which saves a git run
    /// in each call that changes files; with it, a call that changed files writes its
    /// tree at once and returns it. Why nothing could be compared, with a line in the
    /// log.
    pub(crate) async fn changes_since(
        &self,
        root: &Path,
        before: &str,
        limits: &Limits,
        tree: bool,
    ) -> Result<Compared, Missed> {
        let slot = self.slot(root);
        let _turn = slot.enter().await;
        let now = self.runner().clock().now();
        if slot.skipped(now) {
            tracing::debug!(root = %root.display(), "no snapshot of this root: it was skipped a short time ago");
            return Err(Missed::TooLarge);
        }
        let store = Store::new(self.dir(), root);
        let watch = Stopwatch::start();
        let cached = slot.tree();
        let compared: Result<Result<_, &str>, SnapshotError> = async {
            let captured = capture::stage(
                self.runner(),
                &self.inner.reported,
                &store,
                limits,
                capture::Take { ignored: false, refresh: false, fresh: cached.is_none() },
                &slot.ready,
            )
            .await?;
            slot.note(&captured);
            let staged = captured.staged;
            let listed = captured.listed;
            match staged {
                Staged::Skipped(reason) => Ok(Err(reason)),
                Staged::Unchanged if cached.as_deref() == Some(before) => {
                    Ok(Ok(Compared { listed, ..Compared::default() }))
                }
                Staged::Unchanged | Staged::Changed => {
                    if staged == Staged::Changed {
                        slot.set_tree(None);
                    }
                    let mut args: Vec<&str> = changes::DIFF_INDEX.to_vec();
                    args.push(before);
                    let out =
                        self.runner().checked(&store, "diff-index", &args, Run::default()).await?;
                    let changes = self.read_changes(&store, &out).await?;
                    let written = if tree && !changes.is_empty() {
                        let written = capture::write_tree(self.runner(), &store).await?;
                        slot.set_tree(Some(written.clone()));
                        Some(written)
                    } else {
                        None
                    };
                    Ok(Ok(Compared { changes, tree: written, listed }))
                }
            }
        }
        .await;
        // NOTE: not `snapshot_after`: efrd's line of that name holds this one of each
        // root, and a sum of the lines of one name counted each root twice.
        tracing::debug!(phase = "snapshot_changes", root = %root.display(), elapsed_ms = %watch, "phase=snapshot_changes elapsed_ms={}", watch);
        match compared {
            Ok(Ok(compared)) => Ok(compared),
            Ok(Err(reason)) => {
                slot.skip(now);
                tracing::debug!(root = %root.display(), reason, "no snapshot of this root");
                Err(Missed::TooLarge)
            }
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "a snapshot failed");
                Err(Missed::Failed)
            }
        }
    }

    /// The changes from tree `from` to tree `to` in the store of `root`, or `None` with
    /// a line in the log.
    pub(crate) async fn compare(
        &self,
        root: &Path,
        from: &str,
        to: &str,
    ) -> Option<Vec<RootChange>> {
        let store = Store::new(self.dir(), root);
        match self.diff_trees(&store, from, to).await {
            Ok(changes) => Some(changes),
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "two snapshots could not be compared");
                None
            }
        }
    }

    /// The paths that differ between the trees `from` and `to` of the canonical `root`,
    /// from one `diff-tree --name-only` with no rename pairs; `None`, with a line in the
    /// log, when they could not be compared.
    pub(crate) async fn changed_names(
        &self,
        root: &Path,
        from: &str,
        to: &str,
    ) -> Option<Vec<String>> {
        let store = Store::new(self.dir(), root);
        let args = ["diff-tree", "-r", "-z", "--name-only", "--no-renames", from, to];
        match self.runner().checked(&store, "diff-tree", &args, Run::default()).await {
            Ok(out) => Some(
                out.split(|byte| *byte == 0)
                    .filter(|name| !name.is_empty())
                    .map(|name| String::from_utf8_lossy(name).into_owned())
                    .collect(),
            ),
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "two snapshots could not be compared");
                None
            }
        }
    }

    pub(crate) async fn diff_trees(
        &self,
        store: &Store,
        from: &str,
        to: &str,
    ) -> Result<Vec<RootChange>, SnapshotError> {
        let mut args: Vec<&str> = changes::DIFF_TREE.to_vec();
        args.extend([from, to]);
        let out = self.runner().checked(store, "diff-tree", &args, Run::default()).await?;
        self.read_changes(store, &out).await
    }

    /// The tree `base` (an object id, whose length gives the form of the zero id) with
    /// each of `paths` as the tree (or commit) `from` has it: taken from `from`, or gone
    /// when `from` lacks it. Built in a second index, so the store's persistent index
    /// keeps its stat cache. The caller holds the store's gate.
    pub(crate) async fn with_paths(
        &self,
        store: &Store,
        base: &str,
        from: &str,
        paths: &[String],
    ) -> Result<String, SnapshotError> {
        let index = store.build_index();
        let result = self.build_tree(store, &index, base, from, paths).await;
        let _ = std::fs::remove_file(&index);
        result
    }

    async fn build_tree(
        &self,
        store: &Store,
        index: &Path,
        base: &str,
        from: &str,
        paths: &[String],
    ) -> Result<String, SnapshotError> {
        let _ = std::fs::remove_file(index);
        let built = |stdin: Option<Vec<u8>>, literal: bool| Run {
            stdin,
            literal,
            index: Some(index),
            ..Run::default()
        };
        self.runner().checked(store, "read-tree", &["read-tree", base], built(None, false)).await?;
        // NOTE: a long list of paths could pass the limit of a command line, so it reads
        // the whole tree. A path names the files below a directory too, so only an
        // exact path of `paths` counts.
        let mut args: Vec<&str> = vec!["ls-tree", "-r", "-z", "--full-tree", from];
        if paths.len() <= MAX_PATH_ARGS {
            args.push("--");
            args.extend(paths.iter().map(String::as_str));
        }
        let listed = self.runner().checked(store, "ls-tree", &args, built(None, true)).await?;
        let wanted: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let mut found: HashSet<&str> = HashSet::new();
        let mut taken: Vec<u8> = Vec::new();
        for record in listed.split(|byte| *byte == 0) {
            let path = record
                .iter()
                .position(|byte| *byte == b'\t')
                .and_then(|tab| std::str::from_utf8(&record[tab + 1..]).ok());
            if let Some(path) = path.and_then(|path| wanted.get(path)) {
                found.insert(path);
                taken.extend_from_slice(record);
                taken.push(0);
            }
        }
        // NOTE: the paths that are gone go first, so a file that became a directory
        // leaves before the files below it come.
        let zero = "0".repeat(base.len());
        let mut info: Vec<u8> = Vec::new();
        for path in paths.iter().filter(|path| !found.contains(path.as_str())) {
            info.extend_from_slice(format!("0 {zero}\t{path}").as_bytes());
            info.push(0);
        }
        info.extend(taken);
        self.runner()
            .checked(
                store,
                "update-index",
                &["update-index", "-z", "--replace", "--index-info"],
                built(Some(info), false),
            )
            .await?;
        let out =
            self.runner().checked(store, "write-tree", &["write-tree"], built(None, false)).await?;
        let tree = String::from_utf8(out)
            .map(|tree| tree.trim().to_owned())
            .map_err(|_| SnapshotError::BadOutput { command: "write-tree" })?;
        if tree.is_empty() || !tree.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(SnapshotError::BadOutput { command: "write-tree" });
        }
        Ok(tree)
    }

    /// The changes in `out`, the output of [`changes::DIFF_TREE`] or
    /// [`changes::DIFF_INDEX`] in `store`, with the files that the snapshot left out
    /// for their size marked ([`changes::mark_left_out`]).
    async fn read_changes(
        &self,
        store: &Store,
        out: &[u8],
    ) -> Result<Vec<RootChange>, SnapshotError> {
        let mut found = changes::parse(out);
        if !found.iter().any(|change| change.kind == efr_protocol::ChangeKind::Deleted) {
            return Ok(found);
        }
        let root = store.root().to_path_buf();
        self.runner()
            .blocking(&root.clone(), move || {
                changes::mark_left_out(&root, &mut found);
                found
            })
            .await
    }

    /// The paths of `changes` (and where a renamed file was) that the ignore rules of
    /// `root` name now: a snapshot took them as small ignored files, such as `.env`,
    /// and `turn_diff` shows them without their content. Empty, with a line in the
    /// log, when git cannot tell.
    pub(crate) async fn ignored(&self, root: &Path, changes: &[RootChange]) -> Vec<String> {
        let store = Store::new(self.dir(), root);
        let paths: Vec<String> = changes
            .iter()
            .flat_map(|change| std::iter::once(change.path.clone()).chain(change.from.clone()))
            .collect();
        match capture::split_ignored(self.runner(), &store, root, paths).await {
            Ok((ignored, _)) => ignored,
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), root = %root.display(), "the ignored files of a turn could not be found");
                Vec::new()
            }
        }
    }

    /// Writes a commit of `tree` with `message`, at `time` (`<seconds> +0000`).
    pub(crate) async fn commit(
        &self,
        store: &Store,
        tree: &str,
        parent: Option<&str>,
        message: String,
        time: &str,
    ) -> Result<String, SnapshotError> {
        let mut args = vec!["commit-tree", tree];
        if let Some(parent) = parent {
            args.extend(["-p", parent]);
        }
        let out = self
            .runner()
            .checked(
                store,
                "commit-tree",
                &args,
                Run {
                    stdin: Some(message.into_bytes()),
                    commit_time: Some(time.to_owned()),
                    ..Run::default()
                },
            )
            .await?;
        let commit = String::from_utf8(out)
            .map(|commit| commit.trim().to_owned())
            .map_err(|_| SnapshotError::BadOutput { command: "commit-tree" })?;
        if commit.is_empty() || !commit.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(SnapshotError::BadOutput { command: "commit-tree" });
        }
        Ok(commit)
    }
}

/// `path` with its parent directory resolved, so it compares with the canonical roots;
/// `path` itself when the parent is gone.
fn resolve_parent(path: &Path) -> PathBuf {
    match (path.parent(), path.file_name()) {
        (Some(parent), Some(name)) => {
            std::fs::canonicalize(parent).map_or_else(|_| path.to_path_buf(), |dir| dir.join(name))
        }
        _ => path.to_path_buf(),
    }
}
