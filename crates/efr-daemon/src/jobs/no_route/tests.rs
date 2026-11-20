use std::fs;
use std::path::Path;

use super::Counter;

/// Writes `text` to `root/path`, with its dirs.
fn file(root: &Path, path: &str, text: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

/// Makes `root/path` a link to `target`, with its dirs.
fn link(root: &Path, path: &str, target: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(target, path).unwrap();
}

const SNMP: &str = "Ip: Forwarding OutNoRoutes\nIp: 1 2\n";

/// A `/proc` with efrd, the launcher 100, bwrap 101 in efrd's namespace and the job's
/// init 102 in a namespace of its own.
fn proc_root(root: &Path) {
    link(root, "self/ns/net", "net:[1]");
    file(root, "100/task/100/children", "101");
    link(root, "100/ns/net", "net:[1]");
    file(root, "101/task/101/children", "102 ");
    link(root, "101/ns/net", "net:[1]");
    link(root, "102/ns/net", "net:[2]");
    file(root, "102/net/snmp", SNMP);
    file(root, "102/net/snmp6", "Ip6OutNoRoutes 3\n");
}

#[test]
fn the_counter_of_the_first_process_in_another_namespace() {
    let dir = tempfile::tempdir().unwrap();
    proc_root(dir.path());
    let mut counter = Counter::open(dir.path(), 100).unwrap();
    assert_eq!(counter.read(), Some(5));
    // The open files read again from their start.
    file(dir.path(), "102/net/snmp6", "Ip6OutNoRoutes 4\n");
    assert_eq!(counter.read(), Some(6));
}

#[test]
fn no_counter_while_the_job_has_no_namespace_of_its_own() {
    let dir = tempfile::tempdir().unwrap();
    link(dir.path(), "self/ns/net", "net:[1]");
    file(dir.path(), "100/task/100/children", "101");
    link(dir.path(), "101/ns/net", "net:[1]");
    assert!(Counter::open(dir.path(), 100).is_none());
    assert!(Counter::open(dir.path(), 7).is_none());
}
