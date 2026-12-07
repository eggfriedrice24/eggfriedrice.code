use std::fs;
use std::path::Path;

use pretty_assertions::{assert_eq, assert_ne};

use super::{IndexDigests, Part, index_digest, varint};

/// Runs git in the throwaway repository `dir` with no user or system config.
fn git(dir: &Path, args: &[&str]) {
    let mut command = efr_stdx::process::command("git", dir);
    let output = command
        .as_std_mut()
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "init.defaultBranch=main"])
        .args(args)
        .env("HOME", dir)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&output.stderr));
}

/// A repository with a few files in nested dirs, all added.
fn repo() -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    for (path, text) in [("a.txt", "a\n"), ("src/lib.rs", "x\n"), ("src/lib/inner.rs", "y\n")] {
        let file = dir.path().join(path);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, text).unwrap();
    }
    git(dir.path(), &["init", "-q"]);
    git(dir.path(), &["add", "."]);
    dir
}

fn digest(dir: &Path) -> u64 {
    index_digest(&fs::read(dir.join(".git/index")).unwrap())
}

/// The digest of all of `bytes`, as an index that this code cannot read gets it.
fn whole(bytes: &[u8]) -> u64 {
    let mut hasher = std::hash::DefaultHasher::new();
    std::hash::Hasher::write(&mut hasher, bytes);
    std::hash::Hasher::finish(&hasher)
}

#[test]
fn new_stat_data_keeps_the_digest_and_a_new_entry_changes_it() {
    let dir = repo();
    let first = digest(dir.path());
    let bytes = fs::read(dir.path().join(".git/index")).unwrap();
    // NOTE: a git built without nanosecond times compares whole seconds.
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let file = fs::File::options().write(true).open(dir.path().join("a.txt")).unwrap();
    file.set_modified(long_ago).unwrap();
    git(dir.path(), &["update-index", "-q", "--refresh"]);
    assert_ne!(fs::read(dir.path().join(".git/index")).unwrap(), bytes, "no new stat data");
    assert_eq!(digest(dir.path()), first);
    fs::write(dir.path().join("b.txt"), "b\n").unwrap();
    git(dir.path(), &["add", "b.txt"]);
    assert_ne!(digest(dir.path()), first);
}

#[test]
fn each_index_version_reads_as_the_same_entries() {
    let dir = repo();
    git(dir.path(), &["update-index", "--index-version", "2"]);
    let two = digest(dir.path());
    let bytes = fs::read(dir.path().join(".git/index")).unwrap();
    assert_ne!(two, whole(&bytes), "version 2 did not read as entries");
    git(dir.path(), &["update-index", "--index-version", "4"]);
    assert_eq!(digest(dir.path()), two);
    git(dir.path(), &["update-index", "--index-version", "3"]);
    assert_eq!(digest(dir.path()), two);
}

#[test]
fn an_intent_to_add_and_a_skipped_work_tree_change_the_digest() {
    let dir = repo();
    let first = digest(dir.path());
    fs::write(dir.path().join("b.txt"), "b\n").unwrap();
    git(dir.path(), &["add", "-N", "b.txt"]);
    let intent = digest(dir.path());
    assert_ne!(intent, first);
    git(dir.path(), &["update-index", "--skip-worktree", "a.txt"]);
    assert_ne!(digest(dir.path()), intent);
}

#[test]
fn bytes_that_are_no_index_count_whole() {
    assert_eq!(index_digest(b"not an index"), whole(b"not an index"));
    let mut cut = fs::read(repo().path().join(".git/index")).unwrap();
    cut.truncate(cut.len() / 2);
    assert_eq!(index_digest(&cut), whole(&cut));
}

#[test]
fn the_digests_read_an_index_again_only_when_it_changed() {
    let dir = repo();
    let digests = IndexDigests::default();
    let index = dir.path().join(".git/index");
    let Some(Part::Index(first)) = digests.part(&index) else { panic!("no digest") };
    assert_eq!(digests.lock().len(), 1);
    assert_eq!(digests.part(&index), Some(Part::Index(first)));
    fs::write(dir.path().join("b.txt"), "b\n").unwrap();
    git(dir.path(), &["add", "b.txt"]);
    assert_ne!(digests.part(&index), Some(Part::Index(first)));
    assert_eq!(digests.part(&dir.path().join(".git/missing")), None);
}

#[test]
fn varint_reads_gits_offset_numbers() {
    assert_eq!(varint(&[0]), Some((0, 1)));
    assert_eq!(varint(&[127]), Some((127, 1)));
    assert_eq!(varint(&[0x80, 0]), Some((128, 2)));
    assert_eq!(varint(&[0x81, 0x7f]), Some((383, 2)));
    assert_eq!(varint(&[0x80]), None);
}
