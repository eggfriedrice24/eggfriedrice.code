//! The git stamp of a root ([`GitStamp`]): what `git commit`, `git branch`, `git tag`,
//! `git stash`, `git checkout`, `git reset`, `git fetch`, `git config` and `git add`
//! change in a git dir, read with `lstat` and small reads, and no git process. A
//! repository with the reftable format keeps its refs and reflogs in `reftable/`: each
//! update writes a new table and a new `tables.list`, so the stamp holds the bytes of
//! `tables.list` and the `lstat` of each table.
//!
//! `git status` writes the index again when the stat data of an entry is old, so the
//! stamp of the index is a digest of its entries without their stat data
//! ([`index_digest`]): the mode, the object id, the stage, the flags and the path of
//! each. [`IndexDigests`] keeps the digest of each index by its `fstat`, so the index is
//! read again only when it changed on disk.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File, OpenOptions};
use std::hash::{DefaultHasher, Hasher as _};
use std::io::Read as _;
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use crate::project_git::GitDirs;
use crate::proof::FileStamp;

/// The files of a git dir whose `lstat` the stamp takes. For a dir, such as
/// `worktrees` or `rebase-merge`, its `lstat` changes when an entry comes or goes.
const STAT_FILES: &[&str] = &[
    "packed-refs",
    "logs/HEAD",
    "logs/refs/stash",
    "ORIG_HEAD",
    "FETCH_HEAD",
    "MERGE_HEAD",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "BISECT_LOG",
    "BISECT_START",
    "shallow",
    "config",
    "config.worktree",
    "info/exclude",
    "info/sparse-checkout",
    "worktrees",
    "rebase-merge",
    "rebase-apply",
];

/// The dir of the refs and reflogs of a repository with the reftable format, and the
/// list of its tables.
const REFTABLE: &str = "reftable";

/// The list of the tables in [`REFTABLE`], which each update writes again.
const TABLES_LIST: &str = "reftable/tables.list";

/// The most entries below `refs/` of all git dirs of a root; a root with more has no
/// stamp.
const MAX_REFS: usize = 4096;

/// How deep the walk of `refs/` goes.
const MAX_DEPTH: usize = 16;

/// The most bytes of `HEAD` that the stamp reads.
const MAX_HEAD_BYTES: u64 = 4096;

/// The largest index whose entries the stamp reads; a larger one counts by its
/// `lstat` alone.
const MAX_INDEX_BYTES: u64 = 256 * 1024 * 1024;

/// The state of the git dirs of one root at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct GitStamp(BTreeMap<String, Part>);

/// One part of a stamp.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Part {
    /// The bytes of a small file, `HEAD`.
    Content(Vec<u8>),
    /// The `lstat` of a file.
    File(FileStamp),
    /// The digest of the entries of an index.
    Index(u64),
}

impl GitStamp {
    /// The stamp of `dirs` now: of the git dir and, for a linked work tree, of the
    /// common dir too. `None` when they hold more than [`MAX_REFS`] entries below
    /// `refs/`. It blocks.
    pub(crate) fn take(dirs: &GitDirs, digests: &IndexDigests) -> Option<GitStamp> {
        let mut parts = BTreeMap::new();
        let mut seen = 0;
        let mut taken: Vec<&Path> = Vec::new();
        for dir in [dirs.git_dir.as_path(), dirs.common_dir.as_path()] {
            if taken.contains(&dir) {
                continue;
            }
            let n = taken.len();
            taken.push(dir);
            let key = |name: &str| part_key(n, name);
            if let Some(part) = small_file(&dir.join("HEAD")) {
                parts.insert(key("HEAD"), part);
            }
            for name in STAT_FILES {
                if let Some(stamp) = FileStamp::of(&dir.join(name)) {
                    parts.insert(key(name), Part::File(stamp));
                }
            }
            if let Some(part) = digests.part(&dir.join("index")) {
                parts.insert(key("index"), part);
            }
            if let Some(part) = small_file(&dir.join(TABLES_LIST)) {
                parts.insert(key(TABLES_LIST), part);
            }
            let mut walk = Walk { parts: &mut parts, seen: &mut seen, dir: n };
            if !walk.dir(&dir.join("refs"), "refs", 0)
                || !walk.dir(&dir.join(REFTABLE), REFTABLE, 0)
            {
                return None;
            }
        }
        Some(GitStamp(parts))
    }
}

/// The key of the part `name` of the `dir`th git dir of a stamp: `0` for the git dir,
/// `1` for the common dir of a linked work tree.
fn part_key(dir: usize, name: &str) -> String {
    format!("{dir}:{name}")
}

/// The walk of a `refs/` dir into the parts of a stamp.
struct Walk<'a> {
    parts: &'a mut BTreeMap<String, Part>,
    /// The entries seen so far in all the walks of the stamp.
    seen: &'a mut usize,
    /// Which git dir of the stamp the walk is in ([`part_key`]).
    dir: usize,
}

impl Walk<'_> {
    /// Adds the `lstat` of each entry below `dir`, named `name/...`. False when there
    /// are too many entries or the dirs go too deep.
    fn dir(&mut self, dir: &Path, name: &str, depth: usize) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let Ok(entries) = fs::read_dir(dir) else { return true };
        for entry in entries.flatten() {
            *self.seen += 1;
            if *self.seen > MAX_REFS {
                return false;
            }
            let path = entry.path();
            let child = format!("{name}/{}", entry.file_name().to_string_lossy());
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_dir() => {
                    if !self.dir(&path, &child, depth + 1) {
                        return false;
                    }
                }
                Ok(metadata) => {
                    self.parts.insert(
                        part_key(self.dir, &child),
                        Part::File(FileStamp::from_metadata(&metadata)),
                    );
                }
                Err(_) => {}
            }
        }
        true
    }
}

/// Opens `path` for a read that never waits: no link is followed, and a fifo that a
/// command planted in its place does not block the open.
fn open_quietly(path: &Path) -> Option<File> {
    let flags = rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::NOFOLLOW;
    OpenOptions::new().read(true).custom_flags(flags.bits().cast_signed()).open(path).ok()
}

/// The bytes of the small regular file at `path`, or its `lstat` when it is something
/// else or larger; `None` when it is gone.
fn small_file(path: &Path) -> Option<Part> {
    let stamp = FileStamp::of(path)?;
    let Some(file) = open_quietly(path) else { return Some(Part::File(stamp)) };
    match file.metadata() {
        Ok(metadata) if metadata.is_file() && metadata.len() <= MAX_HEAD_BYTES => {
            let mut bytes = Vec::new();
            match file.take(MAX_HEAD_BYTES).read_to_end(&mut bytes) {
                Ok(_) => Some(Part::Content(bytes)),
                Err(_) => Some(Part::File(stamp)),
            }
        }
        _ => Some(Part::File(stamp)),
    }
}

/// The digest of each index that a stamp read, by its path, with the `fstat` of the
/// file that it read.
#[derive(Debug, Default)]
pub(crate) struct IndexDigests(Mutex<HashMap<PathBuf, (FileStamp, u64)>>);

impl IndexDigests {
    /// The part of the index at `path`; `None` when there is none.
    fn part(&self, path: &Path) -> Option<Part> {
        let file = open_quietly(path)?;
        let metadata = file.metadata().ok()?;
        let stamp = FileStamp::from_metadata(&metadata);
        if !metadata.is_file() || metadata.len() > MAX_INDEX_BYTES {
            return Some(Part::File(stamp));
        }
        let cached = self.lock().get(path).copied();
        if let Some((known, digest)) = cached
            && known == stamp
        {
            return Some(Part::Index(digest));
        }
        // NOTE: the read holds the whole index in memory, at most `MAX_INDEX_BYTES`, and
        // only when its `fstat` changed since the last read: the index of a very large
        // repository has tens of megabytes. A larger index counts by its `lstat`, which
        // only makes a call prove less.
        let mut bytes = Vec::with_capacity(usize::try_from(metadata.len()).unwrap_or(0));
        if file.take(MAX_INDEX_BYTES).read_to_end(&mut bytes).is_err() {
            return Some(Part::File(stamp));
        }
        let digest = index_digest(&bytes);
        self.lock().insert(path.to_path_buf(), (stamp, digest));
        Some(Part::Index(digest))
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<PathBuf, (FileStamp, u64)>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The digest of the entries of the index `bytes` without their stat data: what `git
/// add` changes and `git status` does not. An index that this code cannot read
/// (another version, a hash of another size) counts by all its bytes, which only makes
/// a call prove less.
pub(crate) fn index_digest(bytes: &[u8]) -> u64 {
    // NOTE: the object ids of a SHA-1 repository have 20 bytes, of a SHA-256 one 32;
    // the length of each name in its flags tells a wrong guess.
    entries_digest(bytes, 20).or_else(|| entries_digest(bytes, 32)).unwrap_or_else(|| {
        let mut hasher = DefaultHasher::new();
        hasher.write(bytes);
        hasher.finish()
    })
}

/// The bytes of the stat data of an entry, before its mode: ctime, mtime, dev and
/// inode.
const STAT_BEFORE_MODE: usize = 24;

/// The bytes of an entry before its object id: the stat data, the mode, the uid, the
/// gid and the size.
const BEFORE_ID: usize = 40;

/// The flag of an entry with a second word of flags (version 3 and later).
const EXTENDED: u16 = 0x4000;

/// [`index_digest`] with object ids of `id_len` bytes; `None` when the bytes do not
/// read as such an index.
fn entries_digest(bytes: &[u8], id_len: usize) -> Option<u64> {
    let header = bytes.get(..12)?;
    if &header[..4] != b"DIRC" {
        return None;
    }
    let version = u32::from_be_bytes(header[4..8].try_into().ok()?);
    if !(2..=4).contains(&version) {
        return None;
    }
    let count = usize::try_from(u32::from_be_bytes(header[8..12].try_into().ok()?)).ok()?;
    let mut hasher = DefaultHasher::new();
    let mut at = 12;
    // The path of the entry before, from which a path of version 4 starts: one buffer
    // for all the entries. A path of version 2 or 3 is a slice of `bytes`.
    let mut previous: Vec<u8> = Vec::new();
    for _ in 0..count {
        let fixed = bytes.get(at..at + BEFORE_ID + id_len + 2)?;
        let mode = &fixed[STAT_BEFORE_MODE..STAT_BEFORE_MODE + 4];
        let id = &fixed[BEFORE_ID..BEFORE_ID + id_len];
        let flags = u16::from_be_bytes([fixed[BEFORE_ID + id_len], fixed[BEFORE_ID + id_len + 1]]);
        let mut next = at + BEFORE_ID + id_len + 2;
        let mut extended = 0;
        if flags & EXTENDED != 0 {
            if version < 3 {
                return None;
            }
            let word = bytes.get(next..next + 2)?;
            extended = u16::from_be_bytes([word[0], word[1]]);
            next += 2;
        }
        let path: &[u8] = if version == 4 {
            let (strip, used) = varint(bytes.get(next..)?)?;
            next += used;
            let rest = bytes.get(next..)?;
            let end = rest.iter().position(|byte| *byte == 0)?;
            let keep = previous.len().checked_sub(strip)?;
            previous.truncate(keep);
            previous.extend_from_slice(&rest[..end]);
            next += end + 1;
            &previous
        } else {
            let rest = bytes.get(next..)?;
            let end = rest.iter().position(|byte| *byte == 0)?;
            // NOTE: an entry of version 2 or 3 ends with 1 to 8 NUL bytes, so its
            // length is a multiple of 8.
            next = at + ((next - at + end + 8) & !7);
            &rest[..end]
        };
        if usize::from(flags & 0x0fff) != path.len().min(0x0fff) {
            return None;
        }
        hasher.write(mode);
        hasher.write(id);
        hasher.write_u16(flags & !0x0fff);
        hasher.write_u16(extended);
        hasher.write(path);
        hasher.write_u8(0);
        at = next;
    }
    // NOTE: the extensions are caches (the cache tree, the untracked cache, the
    // fsmonitor), except `link` of a split index, which names the shared index that
    // holds the entries.
    while at + id_len < bytes.len() {
        let signature = bytes.get(at..at + 4)?;
        let size = usize::try_from(u32::from_be_bytes(bytes.get(at + 4..at + 8)?.try_into().ok()?))
            .ok()?;
        let data = bytes.get(at + 8..at + 8 + size)?;
        if signature == b"link" {
            hasher.write(data);
        }
        at += 8 + size;
    }
    (at + id_len == bytes.len()).then(|| hasher.finish())
}

/// git's offset number of an index of version 4 at the start of `bytes`, and how many
/// bytes it took.
fn varint(bytes: &[u8]) -> Option<(usize, usize)> {
    let mut used = 0;
    let mut byte = *bytes.get(used)?;
    used += 1;
    let mut value = usize::from(byte & 127);
    while byte & 128 != 0 {
        value = value.checked_add(1)?;
        byte = *bytes.get(used)?;
        used += 1;
        value = value.checked_mul(128)?.checked_add(usize::from(byte & 127))?;
    }
    Some((value, used))
}

#[cfg(test)]
mod tests;
