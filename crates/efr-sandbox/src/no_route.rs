//! The no-route fact (F3): how often the kernel found no route for a send of a call.
//!
//! A contained call has a network namespace of its own with only loopback. Each send to
//! another address fails in the kernel with `ENETUNREACH`, and the kernel counts it in
//! `Ip: OutNoRoutes` of `/proc/<pid>/net/snmp` and `Ip6OutNoRoutes` of `snmp6`. The
//! program cannot hide this: it is no text of its output. The launcher and efrd open
//! both files of a process in the call's namespace from outside it, and read them
//! again after the call ended: an open file keeps the namespace's counters. This module
//! only reads the text of the two files; the opens are the caller's.

/// The file of the IPv4 counters, below `/proc/<pid>/`.
pub const SNMP_FILE: &str = "net/snmp";

/// The file of the IPv6 counters, below `/proc/<pid>/`.
pub const SNMP6_FILE: &str = "net/snmp6";

/// The most bytes of one counter file that a reader keeps: the files hold about 1.5 KiB
/// and 3 KiB.
pub const MAX_SNMP_BYTES: usize = 64 * 1024;

/// The sum of `OutNoRoutes` in the `Ip:` rows of `snmp` and of `Ip6OutNoRoutes` in
/// `snmp6`, cut to `u32`. `None` when a file does not hold its counter.
pub fn no_route_count(snmp: &[u8], snmp6: &[u8]) -> Option<u32> {
    let v4 = ip_out_no_routes(&String::from_utf8_lossy(snmp))?;
    let v6 = ip6_out_no_routes(&String::from_utf8_lossy(snmp6))?;
    Some(u32::try_from(v4.saturating_add(v6)).unwrap_or(u32::MAX))
}

/// `OutNoRoutes` of `snmp`: the first `Ip:` row names the counters, the second holds
/// their values.
fn ip_out_no_routes(snmp: &str) -> Option<u64> {
    let mut rows = snmp.lines().filter(|line| line.starts_with("Ip: "));
    let names = rows.next()?;
    let values = rows.next()?;
    let at = names.split_whitespace().position(|name| name == "OutNoRoutes")?;
    values.split_whitespace().nth(at)?.parse().ok()
}

/// `Ip6OutNoRoutes` of `snmp6`: one counter per row, its name and its value.
fn ip6_out_no_routes(snmp6: &str) -> Option<u64> {
    let row =
        snmp6.lines().find(|line| line.split_whitespace().next() == Some("Ip6OutNoRoutes"))?;
    row.split_whitespace().nth(1)?.parse().ok()
}

#[cfg(test)]
mod tests;
