//! The facts of a shell call that the engine reads in `auto` and full mode (efr's auto
//! spec, section 7.2). efr reads no line for them (efr's r014 plan, section 1): the
//! request comes from the call's declared `needs`, and in full mode from the paths that
//! the tool declares as writes. The facts are whether each target exists and what it
//! is, and for a line that runs outside the sandbox or gets a login, where each program
//! word of its one command leads and whether that file changed in this turn: its
//! modification time (mtime) or change time (ctime) at or after the turn's start, or
//! the start of a background job of the conversation that ran since the previous turn
//! started (`jobs/since.rs`). A word that the shell runs itself, a zsh builtin or
//! reserved word such as `:` or `cd` ([`FactRequest::builtins`]), leads to [`BUILTIN`],
//! not to a file. `efr-permissions` reads no file, so efrd collects them before the
//! engine decides.
//!
//! A fact that cannot be found is left out, and the engine assumes the stricter case:
//! the target exists. So a lost fact asks, and never runs more.
//!
//! For a call that names hosts, efrd reads the remotes of the turn's project
//! (`remotes.rs`, phase D2): one hardened git run per repository.
//!
//! For the always-allow rules (phase E, DE40), it gives the real path of each path of
//! [`FactRequest::real_paths`]: the path after every link, or for a path that does not
//! exist, the real path of its nearest existing parent with the rest joined. A path
//! with a link that leads nowhere on its way, or one that efrd cannot look at, gets no
//! fact, so no rule covers it.
//!
//! For each socket of `needs.sockets` it tells whether an ssh process listens there
//! (`ssh.rs`, OQS17): an ssh control socket, which only the user opens.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use efr_permissions::{CallFacts, FactRequest, TargetKind};
use jiff::Timestamp;

/// The flags of every git run of efrd on a repository that the model can write: a
/// planted fsmonitor or hook never runs.
pub(crate) const HARDENED: &[&str] = &[
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
    "-c",
    "core.untrackedCache=false",
];

/// Where a program word leads that the shell runs itself, a builtin or a reserved
/// word: a relative path, which names no file, as `ProgramFact::resolved` says.
pub(crate) const BUILTIN: &str = "builtin";

/// What the collection needs besides the call's request.
pub(crate) struct FactInput<'a> {
    /// What the engine reads for the call.
    pub(crate) request: &'a FactRequest,
    /// The paths that the tool declared as writes, which the engine reads: those of a
    /// file tool, and those of a shell call of full mode.
    pub(crate) writes: &'a [PathBuf],
    /// The directory the line starts in.
    pub(crate) command_dir: Option<&'a Path>,
    /// The hidden shell's `PATH`, where a program word resolves.
    pub(crate) shell_path: &'a str,
    /// When the turn's first call was judged, or a background job of the conversation
    /// that ran since the previous turn started, if earlier (`jobs/since.rs`); a
    /// program changed after it changed in this turn.
    pub(crate) turn_start: Timestamp,
}

/// The facts of one call.
pub(crate) async fn collect(input: &FactInput<'_>) -> CallFacts {
    let mut facts = CallFacts::default();
    let targets: Vec<PathBuf> = input.request.targets.iter().chain(input.writes).cloned().collect();
    let shell_path = input.shell_path.to_owned();
    let programs = input.request.programs.clone();
    let builtins = input.request.builtins.clone();
    let command_dir = input.command_dir.map(Path::to_path_buf);
    let turn_start = input.turn_start;
    let real = input.request.real_paths.clone();
    let resolved = tokio::task::spawn_blocking(move || {
        real.iter().filter_map(|path| Some((path.clone(), real_path(path)?))).collect()
    });
    let sockets = input.request.sockets.clone();
    let ssh = tokio::task::spawn_blocking(move || super::ssh::listened(&sockets));
    let looked = tokio::task::spawn_blocking(move || {
        let mut found: Vec<(PathBuf, Option<TargetKind>)> = Vec::new();
        // NOTE: the paths of `found`, so a call of many targets stays linear.
        let mut seen: HashSet<PathBuf> = HashSet::new();
        for target in &targets {
            for (path, kind) in target_and_parents(target) {
                if seen.insert(path.clone()) {
                    found.push((path, kind));
                }
            }
        }
        let programs: Vec<(String, Option<PathBuf>, bool)> = programs
            .iter()
            .map(|word| {
                if builtins.contains(word) {
                    return (word.clone(), Some(PathBuf::from(BUILTIN)), false);
                }
                let resolved = resolve_program(word, command_dir.as_deref(), &shell_path);
                let changed =
                    resolved.as_deref().is_some_and(|path| changed_since(path, turn_start));
                (word.clone(), resolved, changed)
            })
            .collect();
        (found, programs)
    })
    .await;
    if let Ok((targets, programs)) = looked {
        facts.targets = targets;
        facts.programs = programs;
    }
    facts.real_paths = resolved.await.unwrap_or_default();
    // NOTE: a lost fact counts every named socket as an ssh control socket (OQS17).
    facts.ssh_sockets = ssh.await.unwrap_or_else(|_| input.request.sockets.clone());
    facts
}

/// The real path of the absolute `path` after every link: for a path that does not
/// exist, the real path of its nearest existing parent with the rest joined. `None` when
/// a part that exists cannot be resolved (a link that leads nowhere, or no right to look
/// at it): a write there may land anywhere.
pub(crate) fn real_path(path: &Path) -> Option<PathBuf> {
    if !path.is_absolute() {
        return None;
    }
    let mut missing: Vec<&std::ffi::OsStr> = Vec::new();
    let mut at = path;
    loop {
        match std::fs::symlink_metadata(at) {
            Ok(_) => {
                let mut real = std::fs::canonicalize(at).ok()?;
                real.extend(missing.iter().rev());
                return Some(real);
            }
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing.push(at.file_name()?);
                at = at.parent()?;
            }
            Err(_) => return None,
        }
    }
}

/// `target` with its kind, then each parent up to the first one that exists.
fn target_and_parents(target: &Path) -> Vec<(PathBuf, Option<TargetKind>)> {
    let mut out = Vec::new();
    let mut current = Some(target);
    while let Some(path) = current {
        let kind = kind_of(path);
        out.push((path.to_path_buf(), kind));
        if kind.is_some() {
            break;
        }
        current = path.parent();
    }
    out
}

/// What `path` is, without following a link at its end; `None` when it is missing.
fn kind_of(path: &Path) -> Option<TargetKind> {
    let meta = std::fs::symlink_metadata(path).ok()?;
    let kind = meta.file_type();
    Some(if kind.is_dir() {
        TargetKind::Dir
    } else if kind.is_file() {
        TargetKind::File
    } else if kind.is_symlink() {
        // NOTE: a link counts as what it reaches, as a write through it would.
        match std::fs::metadata(path) {
            Ok(meta) if meta.is_dir() => TargetKind::Dir,
            Ok(meta) if meta.is_file() => TargetKind::File,
            _ => TargetKind::Other,
        }
    } else {
        TargetKind::Other
    })
}

/// Where the program `word` leads: a path with a `/` from `dir`, else the first match
/// in the absolute entries of `path`, with links followed.
pub(crate) fn resolve_program(word: &str, dir: Option<&Path>, path: &str) -> Option<PathBuf> {
    if word.contains('/') {
        let candidate = match word.strip_prefix('/') {
            Some(_) => PathBuf::from(word),
            None => dir?.join(word),
        };
        return std::fs::canonicalize(candidate).ok().filter(|found| found.is_file());
    }
    path.split(':')
        .filter(|entry| entry.starts_with('/'))
        .map(|entry| Path::new(entry).join(word))
        .find(|candidate| candidate.is_file())
        .map(|found| std::fs::canonicalize(&found).unwrap_or(found))
}

/// True when `path` was changed at or after `since`: its modification time (mtime) or
/// its change time (ctime). A process can set the mtime of a file it wrote back
/// (`touch -d`), but no process without privilege can set its ctime.
pub(crate) fn changed_since(path: &Path, since: Timestamp) -> bool {
    let Ok(meta) = std::fs::metadata(path) else { return true };
    match meta.modified().ok().and_then(|time| Timestamp::try_from(time).ok()) {
        Some(modified) => modified >= since || status_changed_since(&meta, since),
        None => true,
    }
}

/// True when the change time (ctime) of the file of `meta` is at or after `since`: a
/// copy that kept an old mtime still has a new ctime.
fn status_changed_since(meta: &std::fs::Metadata, since: Timestamp) -> bool {
    // NOTE: whole seconds, so a change in the turn's first second counts too.
    std::os::unix::fs::MetadataExt::ctime(meta) >= since.as_second()
}

pub(crate) mod remotes;

#[cfg(test)]
mod tests;
