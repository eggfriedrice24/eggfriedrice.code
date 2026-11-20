//! The no-route counter of a running contained job (r015, plan 3.4): the kernel's
//! count of the job's sends that found no route ([`efr_sandbox::no_route_count`]), read
//! by efrd from outside the job's network namespace while the job runs.
//!
//! The launcher reads the same counter after the job ended and reports it in
//! `result.json`; efrd needs it earlier, for the start answer, the watch notices and
//! the one notice of a refused send. It finds the first process below the job's
//! launcher whose network namespace is not efrd's own (the init that bwrap starts),
//! opens the two counter files there and keeps them: an open file keeps the namespace's
//! counters. Nothing runs in the job for it. Every read blocks; async code reads on the
//! blocking pool.

use std::fs::File;
use std::io::{Read, Seek};
use std::path::{Path, PathBuf};

use efr_sandbox::{MAX_SNMP_BYTES, SNMP_FILE, SNMP6_FILE, no_route_count};

/// The open counter files of one job's network namespace.
#[derive(Debug)]
pub(crate) struct Counter {
    snmp: File,
    snmp6: File,
}

impl Counter {
    /// Opens the counters of the job whose launcher is `launcher`, below `proc_root`
    /// (`/proc`); `None` while no process below it has a network namespace of its own,
    /// or when the files do not open. It blocks.
    pub(crate) fn open(proc_root: &Path, launcher: u32) -> Option<Counter> {
        let own = std::fs::read_link(proc_root.join("self/ns/net")).ok()?;
        let pid = namespace_pid(proc_root, launcher, &own)?;
        let dir = proc_root.join(pid.to_string());
        Some(Counter {
            snmp: File::open(dir.join(SNMP_FILE)).ok()?,
            snmp6: File::open(dir.join(SNMP6_FILE)).ok()?,
        })
    }

    /// The count now; `None` when a file cannot be read or holds no counter. It
    /// blocks.
    pub(crate) fn read(&mut self) -> Option<u32> {
        let snmp = read_from_start(&mut self.snmp)?;
        let snmp6 = read_from_start(&mut self.snmp6)?;
        no_route_count(&snmp, &snmp6)
    }
}

/// The first process below `launcher`, nearest first, whose network namespace is not
/// `own`.
fn namespace_pid(proc_root: &Path, launcher: u32, own: &Path) -> Option<u32> {
    let mut level = vec![launcher];
    // NOTE: bwrap's init is the launcher's grandchild; a few levels are enough, and a
    // job's own deep tree is never walked.
    for _ in 0..4 {
        let mut next = Vec::new();
        for pid in level {
            for child in children(proc_root, pid) {
                let link: Option<PathBuf> =
                    std::fs::read_link(proc_root.join(format!("{child}/ns/net"))).ok();
                if link.as_deref().is_some_and(|link| link != own) {
                    return Some(child);
                }
                next.push(child);
            }
        }
        level = next;
    }
    None
}

/// The children of `pid`, from the `children` file of each of its threads.
fn children(proc_root: &Path, pid: u32) -> Vec<u32> {
    let Ok(tasks) = std::fs::read_dir(proc_root.join(format!("{pid}/task"))) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for task in tasks.flatten() {
        if let Ok(text) = std::fs::read_to_string(task.path().join("children")) {
            found.extend(text.split_whitespace().filter_map(|word| word.parse::<u32>().ok()));
        }
    }
    found
}

/// The bytes of `file` from its start, at most [`MAX_SNMP_BYTES`].
fn read_from_start(file: &mut File) -> Option<Vec<u8>> {
    file.rewind().ok()?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_SNMP_BYTES).unwrap_or(u64::MAX);
    file.by_ref().take(cap).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
mod tests;
