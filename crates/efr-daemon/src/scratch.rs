//! The scratch collector (efr's r017 plan, B5): the `$SCRATCH` dir of a conversation
//! with no event for `snapshot.max_age_days` goes, and the use of every scratch dir is
//! measured for `efr status`.
//!
//! A dir goes only while its conversation has no running actor (so no turn runs), no
//! running job, no call that outlived its turn and no running delete. The last check
//! and the first step are one step under the lock of the actors
//! ([`Conversations::while_idle`](crate::conversations::Conversations::while_idle)),
//! so no turn can start in between: the dir moves aside inside the scratch root by one
//! rename. A dir that holds `attachments/` stays with its marker and `attachments/`,
//! because the history names those copies; the rest of it moves into a new aside dir.
//! Then, outside the lock, [`DaemonFs::remove_beneath`] deletes the aside dir with no
//! link followed. A pass also deletes an aside dir that an earlier pass left. The
//! conversation and its history stay, and the next turn makes the dir again.
//!
//! A dir whose marker names no conversation that the store knows goes whole after
//! `snapshot.max_age_days` by its own change time. A dir with no marker is never
//! touched.
//!
//! The measure is the disk use of each dir. The collector keeps each size with the
//! time that it read for the dir, and walks the dir again only when that time moved or
//! while a job of the conversation runs, so an idle dir is walked once in the life of
//! efrd.

use std::collections::HashMap;
use std::ffi::OsString;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use efr_conversation::SCRATCH_MARKER;
use efr_protocol::{ConversationId, ScratchDirUsage, ScratchUsage};
use efr_sandbox::ATTACH_DIR;
use efr_stdx::fs::{Measure, tree_bytes};
use jiff::{SignedDuration, Timestamp};
use rustix::fs::{AtFlags, FileType, Mode, OFlags, ResolveFlags};

use crate::sandbox::fs::DaemonFs;
use crate::state::{SCRATCH_DIR, State};

/// The prefix of the name of a dir that the collector moved aside and deletes next.
const ASIDE_PREFIX: &str = ".efr-gone-";

/// One marked scratch dir, as a pass found it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) path: PathBuf,
    /// The conversation that its marker names.
    pub(crate) conversation: ConversationId,
    /// When the conversation last had an event; `None` when the store does not know
    /// it.
    pub(crate) updated_at: Option<Timestamp>,
}

/// What a pass needs to know of efrd.
pub(crate) struct Pass<'a> {
    /// The scratch root, `$XDG_DATA_HOME/efr/scratch`.
    pub(crate) root: &'a Path,
    pub(crate) now: Timestamp,
    /// `snapshot.max_age_days`.
    pub(crate) max_age: SignedDuration,
    /// True while a job or a call that outlived its turn runs in the conversation, or
    /// while a delete of it runs.
    pub(crate) busy: &'a dyn Fn(ConversationId) -> bool,
    /// Runs the step while the conversation has no running actor, so that no turn can
    /// start in between; false, with the step not run, while one runs.
    pub(crate) idle: &'a dyn Fn(ConversationId, &mut dyn FnMut()) -> bool,
}

/// What one pass did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Report {
    /// The scratch dirs that went, whole or all but `attachments/`.
    pub(crate) collected: usize,
    /// The bytes that the deletes freed on the disk.
    pub(crate) freed: u64,
    /// The dirs that the pass walked to measure.
    pub(crate) walked: usize,
    /// The disk use of the scratch dirs that stay.
    pub(crate) total: u64,
}

/// The size of one dir and the time that it was measured for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Measured {
    stamp: Timestamp,
    bytes: u64,
}

/// The sizes that the collector measured, kept from one pass to the next; `None`
/// before the first pass.
#[derive(Debug, Default)]
pub(crate) struct ScratchSizes {
    sizes: Mutex<Option<HashMap<PathBuf, Measured>>>,
}

/// How a dir went aside.
enum Aside {
    /// The whole dir, under this name.
    Whole(OsString),
    /// All of it but its marker and `attachments/`, into a new dir of this name.
    Rest(OsString),
}

impl ScratchSizes {
    /// One pass over `found`, the marked dirs of `pass.root`: the old ones go, the
    /// others are measured. It blocks.
    pub(crate) fn pass(&self, pass: &Pass<'_>, found: Vec<Found>) -> Report {
        let mut report = Report::default();
        let mut aside = left_aside(pass.root);
        let mut stay = Vec::with_capacity(found.len());
        for (index, dir) in found.into_iter().enumerate() {
            let is_aside = dir
                .path
                .file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(ASIDE_PREFIX));
            if is_aside {
                continue;
            }
            let stamp = dir.updated_at.or_else(|| changed(&dir.path)).unwrap_or(pass.now);
            let busy = (pass.busy)(dir.conversation);
            let mut walk = busy;
            if !busy && pass.now.duration_since(stamp) >= pass.max_age {
                let name = aside_name(pass.now, index);
                // NOTE: the copies of the attachments stay only while the history that
                // names them stays.
                let keep = dir.updated_at.is_some();
                let mut moved = None;
                (pass.idle)(dir.conversation, &mut || {
                    moved = set_aside(pass.root, &dir.path, keep, &name);
                });
                match moved {
                    Some(Aside::Whole(name)) => {
                        report.collected += 1;
                        aside.push(name);
                        continue;
                    }
                    Some(Aside::Rest(name)) => {
                        report.collected += 1;
                        aside.push(name);
                        walk = true;
                    }
                    None => {}
                }
            }
            stay.push((dir.path, stamp, walk));
        }
        for name in aside {
            match DaemonFs::remove_beneath(pass.root, Path::new(&name)) {
                Ok(freed) => report.freed = report.freed.saturating_add(freed.unwrap_or(0)),
                Err(error) => tracing::warn!(
                    dir = %pass.root.join(&name).display(),
                    %error,
                    "a scratch dir that was set aside could not be removed"
                ),
            }
        }
        // NOTE: the walks run with no lock held, so `efr status` never waits for one and
        // reads the sizes of the last pass meanwhile.
        let mut known = self.lock().clone().unwrap_or_default();
        let mut next = HashMap::with_capacity(stay.len());
        for (path, stamp, walk) in stay {
            let measured = match known.remove(&path) {
                Some(measured) if !walk && measured.stamp == stamp => measured,
                _ => {
                    report.walked += 1;
                    Measured { stamp, bytes: tree_bytes(&path, Measure::DiskUse) }
                }
            };
            report.total = report.total.saturating_add(measured.bytes);
            next.insert(path, measured);
        }
        *self.lock() = Some(next);
        report
    }

    /// The use of the scratch dirs as the last pass measured it, for `admin.status`;
    /// `None` before the first pass.
    pub(crate) fn usage(&self) -> Option<ScratchUsage> {
        let sizes = self.lock();
        let sizes = sizes.as_ref()?;
        let total_bytes = sizes.values().fold(0_u64, |sum, dir| sum.saturating_add(dir.bytes));
        // NOTE: of two dirs of one size, the first path, so one state gives one answer.
        let biggest = sizes
            .iter()
            .max_by(|(a, one), (b, two)| one.bytes.cmp(&two.bytes).then_with(|| b.cmp(a)))
            .map(|(path, dir)| ScratchDirUsage { path: path.clone(), bytes: dir.bytes });
        let dirs = u32::try_from(sizes.len()).unwrap_or(u32::MAX);
        Some(ScratchUsage { total_bytes, dirs, biggest })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Option<HashMap<PathBuf, Measured>>> {
        // NOTE: the map is replaced whole, so a poisoned lock still holds a usable one.
        self.sizes.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// One pass of the collector over the scratch root of efrd, with `max_age` as
/// `snapshot.max_age_days`. The hourly collector of the snapshots runs it, and once at
/// the start.
pub(crate) async fn collect(state: &std::sync::Arc<State>, max_age: SignedDuration) {
    let root = state.dirs.data().join(SCRATCH_DIR);
    let listed = {
        let root = root.clone();
        tokio::task::spawn_blocking(move || efr_conversation::marked_scratch_dirs(&root)).await
    };
    let Ok(listed) = listed else {
        tracing::warn!("listing the scratch dirs panicked");
        return;
    };
    let ids: Vec<ConversationId> = listed.iter().map(|(_, id)| *id).collect();
    let known = state.readers.with(move |conn| efr_store::conversations::updated_at(conn, &ids));
    let known = match known.await {
        Ok(known) => known,
        Err(error) => {
            tracing::warn!(%error, "the activity of the conversations with a scratch dir could not be read");
            return;
        }
    };
    let found: Vec<Found> = listed
        .into_iter()
        .map(|(path, conversation)| Found {
            updated_at: known.get(&conversation).copied(),
            path,
            conversation,
        })
        .collect();
    let now = state.clock.now();
    let state = std::sync::Arc::clone(state);
    let done = tokio::task::spawn_blocking(move || {
        let shells = state.dirs.runtime().join(crate::sandbox::plan::SHELL_DIR);
        let jobs: Vec<ConversationId> =
            state.jobs.running().iter().map(|job| job.key.conversation).collect();
        let busy = |id: ConversationId| {
            jobs.contains(&id)
                || state.conversations.is_deleting(id)
                || crate::sandbox::gc::launcher_running(&shells.join(id.to_string()))
        };
        let idle =
            |id: ConversationId, step: &mut dyn FnMut()| state.conversations.while_idle(id, step);
        let pass = Pass { root: &root, now, max_age, busy: &busy, idle: &idle };
        state.scratch.pass(&pass, found)
    })
    .await;
    match done {
        Ok(report) if report.collected > 0 => {
            tracing::info!(?report, "removed the scratch dirs of idle conversations");
        }
        Ok(report) => tracing::debug!(?report, "measured the scratch dirs"),
        Err(_) => tracing::warn!("the scratch collector panicked"),
    }
}

/// The change time of `dir` itself, not of what is below it.
fn changed(dir: &Path) -> Option<Timestamp> {
    let modified = std::fs::symlink_metadata(dir).and_then(|meta| meta.modified()).ok()?;
    Timestamp::try_from(modified).ok()
}

/// A name for a dir set aside at `now`; `index` keeps the names of one pass apart.
fn aside_name(now: Timestamp, index: usize) -> OsString {
    OsString::from(format!("{ASIDE_PREFIX}{}-{index}", now.as_nanosecond()))
}

/// The dirs below `root` that an earlier pass set aside and could not delete. It
/// blocks.
fn left_aside(root: &Path) -> Vec<OsString> {
    let Ok(entries) = std::fs::read_dir(root) else { return Vec::new() };
    entries
        .flatten()
        .map(|entry| entry.file_name())
        .filter(|name| name.to_string_lossy().starts_with(ASIDE_PREFIX))
        .collect()
}

/// The flags of an open of a dir below the scratch root.
const DIR_FLAGS: OFlags =
    OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC).union(OFlags::NOFOLLOW);

/// The resolve rule of an open below the scratch root.
const BENEATH: ResolveFlags = ResolveFlags::BENEATH.union(ResolveFlags::NO_SYMLINKS);

/// Moves the scratch dir `dir` of `root` aside to `name`. With `keep` and an
/// `attachments/` dir in it, the dir stays with its marker and `attachments/`, and the
/// rest of it moves into the new dir `name`. Every step goes through the descriptors of
/// `root` and of the dir, so no link is followed. `None` when nothing moved, also for a
/// dir that holds only what stays. It blocks.
fn set_aside(root: &Path, dir: &Path, keep: bool, name: &OsString) -> Option<Aside> {
    let moved = (|| -> std::io::Result<Option<Aside>> {
        let Some(entry) = dir.file_name() else { return Ok(None) };
        let root_fd = DaemonFs::open(root, OFlags::RDONLY | OFlags::DIRECTORY)?;
        let dir_fd = rustix::fs::openat2(&root_fd, entry, DIR_FLAGS, Mode::empty(), BENEATH)?;
        let attachments = rustix::fs::statat(&dir_fd, ATTACH_DIR, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|stat| FileType::from_raw_mode(stat.st_mode) == FileType::Directory);
        if !(keep && attachments) {
            rustix::fs::renameat(&root_fd, entry, &root_fd, name.as_os_str())?;
            return Ok(Some(Aside::Whole(name.clone())));
        }
        let rest = rest_of(&dir_fd)?;
        if rest.is_empty() {
            return Ok(None);
        }
        rustix::fs::mkdirat(&root_fd, name.as_os_str(), Mode::from_raw_mode(0o700))?;
        let aside_fd =
            rustix::fs::openat2(&root_fd, name.as_os_str(), DIR_FLAGS, Mode::empty(), BENEATH)?;
        for each in rest {
            rustix::fs::renameat(&dir_fd, each.as_os_str(), &aside_fd, each.as_os_str())?;
        }
        Ok(Some(Aside::Rest(name.clone())))
    })();
    moved.unwrap_or_else(|error| {
        tracing::warn!(dir = %dir.display(), %error, "a scratch dir could not be set aside");
        None
    })
}

/// The entries of the scratch dir `dir` but its marker and `attachments/`.
fn rest_of(dir: &OwnedFd) -> std::io::Result<Vec<OsString>> {
    let kept = [b".".as_slice(), b"..", SCRATCH_MARKER.as_bytes(), ATTACH_DIR.as_bytes()];
    let mut names = Vec::new();
    for entry in rustix::fs::Dir::read_from(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_bytes();
        if !kept.contains(&name) {
            names.push(std::os::unix::ffi::OsStringExt::from_vec(name.to_vec()));
        }
    }
    Ok(names)
}

#[cfg(test)]
mod tests;
