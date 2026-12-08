//! The files behind the OSC 8 link of a long command in the full form (D15): one file
//! for each call, `<runtime dir>/calls/<call id>.txt`, that holds its whole command as
//! the model wrote it.
//!
//! The format code is pure (`format::full`): it names the calls whose command it
//! wrapped or split. This writer is the one place that writes their files, for the
//! follow loop and for `efr history`. The directory is an argument, so a test writes
//! into a temp dir and never into a real runtime dir. A file is written only when it
//! does not exist yet, with mode 0600, in a directory of mode 0700. The runtime dir is
//! not the sandbox's scratch dir, so a sandboxed command cannot forge a file. Files
//! older than [`KEEP`] go, at most once for each process.

use std::fs::{self, DirBuilder, OpenOptions};
use std::io::Write as _;
use std::os::unix::fs::{DirBuilderExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use efr_protocol::CallId;

use crate::format::full;

/// How long a file stays: the sweep takes away older ones.
pub(crate) const KEEP: Duration = Duration::from_secs(7 * 24 * 60 * 60);

/// The name of the directory of the files below the runtime dir.
const DIR: &str = "calls";

/// The directory of the files below the runtime dir `runtime`.
pub(crate) fn dir_in(runtime: &Path) -> PathBuf {
    runtime.join(DIR)
}

/// The writer of the files in one directory.
#[derive(Debug)]
pub(crate) struct CallFiles {
    dir: PathBuf,
    /// The sweep ran in this process.
    swept: bool,
}

impl CallFiles {
    /// A writer into `dir`.
    pub(crate) fn new(dir: PathBuf) -> CallFiles {
        CallFiles { dir, swept: false }
    }

    /// Writes the file of each call of `files` with its command, when it does not
    /// exist yet. The first write of the process first takes away the files that are
    /// older than [`KEEP`] at `now`. A file that cannot be written gets no second try:
    /// its link then opens nothing, and the rows on the screen stay whole.
    pub(crate) fn write(&mut self, files: &[(CallId, String)], now: SystemTime) {
        if files.is_empty() {
            return;
        }
        if DirBuilder::new().recursive(true).mode(0o700).create(&self.dir).is_err() {
            return;
        }
        if !self.swept {
            self.swept = true;
            sweep(&self.dir, now);
        }
        for (call_id, command) in files {
            let path = full::file_of(&self.dir, *call_id);
            let opened = OpenOptions::new().write(true).create_new(true).mode(0o600).open(&path);
            // NOTE: a file that exists holds the command already: call ids are unique.
            if let Ok(mut file) = opened {
                let _ = file.write_all(command.as_bytes());
            }
        }
    }
}

/// Takes away each file in `dir` whose last change is older than [`KEEP`] at `now`.
fn sweep(dir: &Path, now: SystemTime) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else { continue };
        let old = meta
            .modified()
            .ok()
            .and_then(|changed| now.duration_since(changed).ok())
            .is_some_and(|age| age > KEEP);
        if meta.is_file() && old {
            let _ = fs::remove_file(entry.path());
        }
    }
}

#[cfg(test)]
mod tests;
