use std::fs;

use pretty_assertions::assert_eq;

use super::{CallState, FileStamp, left_out};
use crate::capture::{LeftOut, LeftOutReason};

fn out(path: &str, reason: LeftOutReason) -> LeftOut {
    LeftOut { path: path.to_owned(), reason }
}

#[test]
fn the_stronger_state_of_two_roots_wins() {
    use CallState::{Complete, Failed, GitChanged, Incomplete, RunsOn, TooLarge};
    let order = [Complete, GitChanged, Incomplete, RunsOn, Failed, TooLarge];
    for (low, weak) in order.iter().enumerate() {
        for strong in &order[low..] {
            assert_eq!(weak.and(*strong), *strong);
            assert_eq!(strong.and(*weak), *strong);
        }
    }
}

#[test]
fn a_nested_repository_or_a_name_that_is_not_utf8_proves_nothing() {
    let dir = tempfile::tempdir().unwrap();
    for reason in [LeftOutReason::NestedRepo, LeftOutReason::NotUtf8] {
        assert_eq!(left_out(dir.path(), &[out("x", reason)]), None);
    }
}

#[test]
fn a_large_or_unreadable_file_keeps_its_stamp_and_ignored_files_count_for_nothing() {
    let dir = tempfile::tempdir().unwrap();
    fs::write(dir.path().join("large.bin"), "x").unwrap();
    let listed = [
        out("large.bin", LeftOutReason::TooLarge),
        out("gone", LeftOutReason::Unreadable),
        out("target/x", LeftOutReason::SkippedDir),
        out("big.log", LeftOutReason::IgnoredTooLarge),
    ];
    let stamps = left_out(dir.path(), &listed).unwrap();
    let keys: Vec<&str> = stamps.keys().map(String::as_str).collect();
    assert_eq!(keys, ["gone", "large.bin"]);
    assert_eq!(stamps["gone"], None);
    assert_eq!(stamps["large.bin"], FileStamp::of(&dir.path().join("large.bin")));
}
