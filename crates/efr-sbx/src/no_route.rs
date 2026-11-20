//! The no-route counter of one call ([`efr_sandbox::no_route_count`]), read from
//! outside the call's network namespace.
//!
//! The launcher opens both counter files of the inner stage, which runs in the call's
//! own network namespace, as soon as the inner stage sends its process id, and reads
//! them once more after the call ended. An open file keeps the namespace's counters, so
//! the last read sees every send of the call, also of a process that left the
//! namespace first. Nothing runs in the namespace for it.

use std::fs::File;
use std::io::{Read, Seek};

use efr_sandbox::{MAX_SNMP_BYTES, SNMP_FILE, SNMP6_FILE, no_route_count};

/// The open counter files of one network namespace.
#[derive(Debug)]
pub(crate) struct Counter {
    snmp: File,
    snmp6: File,
}

impl Counter {
    /// Opens the counter files of the network namespace of the process `pid`; `None`
    /// when either does not open.
    pub(crate) fn open(pid: u32) -> Option<Counter> {
        let open = |name: &str| File::open(format!("/proc/{pid}/{name}")).ok();
        Some(Counter { snmp: open(SNMP_FILE)?, snmp6: open(SNMP6_FILE)? })
    }

    /// The count now; `None` when a file cannot be read or holds no counter.
    pub(crate) fn read(&mut self) -> Option<u32> {
        let snmp = read_from_start(&mut self.snmp)?;
        let snmp6 = read_from_start(&mut self.snmp6)?;
        no_route_count(&snmp, &snmp6)
    }
}

/// The bytes of `file` from its start, at most [`MAX_SNMP_BYTES`].
fn read_from_start(file: &mut File) -> Option<Vec<u8>> {
    file.rewind().ok()?;
    let mut bytes = Vec::new();
    let cap = u64::try_from(MAX_SNMP_BYTES).unwrap_or(u64::MAX);
    file.by_ref().take(cap).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}
