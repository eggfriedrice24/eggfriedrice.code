//! Moving quarantined changes back (efr's auto spec, section 5.6): after a call, the
//! launcher moved each git change that runs programs to `$SBX/quarantine/<call>/`, with
//! an index `entries.json` of `{from, to}`. When the user answers "yes, keep it",
//! efrd moves the named entries back, through descriptors opened with no link on the
//! way, and never over something that is there now. An entry whose copy across file
//! systems was cut short (`truncated` in the index) stays: moving it back would put a
//! part of a file where the whole one was. Before a change reaches the record, efrd
//! says what a new protected path does ([`mark_floors`]).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use efr_protocol::{FLOOR_CREATED, SurfaceChange};
use efr_sandbox::{MAX_SPEC_BYTES, SPEC_FILE, SandboxSpec};
use rustix::fs::{OFlags, RenameFlags};
use serde::Deserialize;

use crate::sandbox::fs::DaemonFs;

/// The quarantine's index file.
pub(crate) const INDEX: &str = "entries.json";

/// The most bytes of the index.
const MAX_INDEX: usize = 1024 * 1024;

/// One entry of the index.
#[derive(Debug, Deserialize)]
struct Entry {
    /// Where it was.
    from: PathBuf,
    /// Its name in the quarantine dir.
    to: String,
    /// Its files whose copy across file systems keeps only their first bytes.
    #[serde(default)]
    truncated: Vec<PathBuf>,
}

/// Moves each quarantined change of `changes` back from `dir`. Fails with the reason
/// for the model when one stays. It blocks.
pub(crate) fn restore(dir: &Path, changes: &[SurfaceChange]) -> Result<(), String> {
    let index = DaemonFs::read(&dir.join(INDEX), MAX_INDEX)
        .map_err(|error| format!("the quarantine of this call cannot be read: {error}"))?;
    let entries: Vec<Entry> = serde_json::from_slice(&index)
        .map_err(|error| format!("the quarantine index does not read: {error}"))?;
    let mut failed = Vec::new();
    for change in changes.iter().filter(|change| change.quarantined) {
        let Some(entry) = entries.iter().find(|entry| entry.from == change.path) else {
            failed.push(format!("{} is not in the quarantine", change.path.display()));
            continue;
        };
        if entry.to.contains('/') || entry.to.starts_with('.') {
            failed.push(format!("{} has a bad quarantine name", change.path.display()));
            continue;
        }
        if let Some(cut) = entry.truncated.first() {
            failed.push(format!(
                "{} stays in {}: the quarantine kept only the first bytes of {}",
                change.path.display(),
                dir.display(),
                cut.display()
            ));
            continue;
        }
        if let Err(error) = move_back(&dir.join(&entry.to), &entry.from) {
            failed.push(format!("{} could not move back: {error}", change.path.display()));
        }
    }
    if failed.is_empty() { Ok(()) } else { Err(failed.join("; ")) }
}

/// Sets what each new protected path of `changes` does (`SurfaceChange.does`), from the
/// floors of the spec that efrd wrote to `call_dir` for the call
/// ([`SandboxSpec::floor_does`]). The launcher knows only the paths of the floors; the
/// spec has their kinds. Only a `floor_created` change with no `does` makes efrd read
/// the spec, so a call that made no protected path reads nothing. A spec that cannot be
/// read leaves `does` absent, and the row says `a new protected path`.
pub(crate) async fn mark_floors(call_dir: &Path, changes: &mut [SurfaceChange]) {
    let unmarked = |change: &SurfaceChange| change.rule == FLOOR_CREATED && change.does.is_none();
    let paths: Vec<PathBuf> = changes
        .iter()
        .filter(|change| unmarked(change))
        .map(|change| change.path.clone())
        .collect();
    if paths.is_empty() {
        return;
    }
    let spec = call_dir.join(SPEC_FILE);
    let found = tokio::task::spawn_blocking(move || {
        let bytes = DaemonFs::read(&spec, MAX_SPEC_BYTES).ok()?;
        let spec = SandboxSpec::from_json(&bytes).ok()?;
        Some(paths.iter().map(|path| spec.floor_does(path, &DaemonFs)).collect::<Vec<_>>())
    })
    .await;
    let Ok(Some(found)) = found else {
        tracing::debug!(dir = %call_dir.display(), "the spec of a call that made a protected path does not read");
        return;
    };
    for (change, does) in changes.iter_mut().filter(|change| unmarked(change)).zip(found) {
        change.does = does;
    }
}

/// Moves `from`, in the quarantine, to `to`, which must not exist.
fn move_back(from: &Path, to: &Path) -> io::Result<()> {
    let invalid = || io::Error::from(io::ErrorKind::InvalidInput);
    let (from_dir, from_name) =
        (from.parent().ok_or_else(invalid)?, from.file_name().ok_or_else(invalid)?);
    let (to_dir, to_name) = (to.parent().ok_or_else(invalid)?, to.file_name().ok_or_else(invalid)?);
    let from_fd = DaemonFs::open(from_dir, OFlags::RDONLY | OFlags::DIRECTORY)?;
    let to_fd = DaemonFs::open(to_dir, OFlags::RDONLY | OFlags::DIRECTORY)?;
    match rustix::fs::renameat_with(&from_fd, from_name, &to_fd, to_name, RenameFlags::NOREPLACE) {
        Ok(()) => Ok(()),
        Err(rustix::io::Errno::XDEV) => {
            if fs::symlink_metadata(to).is_ok() {
                return Err(io::Error::from(io::ErrorKind::AlreadyExists));
            }
            copy_tree(from, to)?;
            if fs::symlink_metadata(from)?.is_dir() {
                fs::remove_dir_all(from)
            } else {
                fs::remove_file(from)
            }
        }
        Err(errno) => Err(errno.into()),
    }
}

/// Copies `from` to `to`, keeping links as links.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(from)?;
    if meta.is_symlink() {
        std::os::unix::fs::symlink(fs::read_link(from)?, to)
    } else if meta.is_dir() {
        fs::create_dir(to)?;
        for entry in fs::read_dir(from)? {
            let entry = entry?;
            copy_tree(&entry.path(), &to.join(entry.file_name()))?;
        }
        fs::set_permissions(to, meta.permissions())
    } else {
        fs::copy(from, to).map(drop)
    }
}

#[cfg(test)]
mod tests;
