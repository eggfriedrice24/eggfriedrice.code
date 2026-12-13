//! The targets that efrd makes for a write grant, and their removal after a failed
//! call: only an entry that efrd made, that nothing changed, and that is empty.

use std::path::Path;

use super::{DaemonFs, Made};

/// A temp dir and its path with every link resolved, as efrd's paths are.
fn temp() -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    (dir, root)
}

/// Makes `target` and returns what efrd made, which must be something.
fn made(target: &Path, dir: bool) -> Made {
    DaemonFs::make(target, dir).unwrap().unwrap()
}

#[test]
fn make_records_only_an_entry_that_it_made() {
    let (_dir, root) = temp();
    let file = root.join("out");
    std::fs::write(&file, "kept\n").unwrap();
    assert_eq!(DaemonFs::make(&file, false).unwrap(), None, "a file that was there");
    let dir = root.join("sub");
    std::fs::create_dir(&dir).unwrap();
    assert_eq!(DaemonFs::make(&dir, true).unwrap(), None, "a directory that was there");
    let new = made(&root.join("new"), false);
    assert_eq!((new.path.as_path(), new.dir), (root.join("new").as_path(), false));
    // A "yes" that comes twice records nothing the second time.
    assert_eq!(DaemonFs::make(&root.join("new"), false).unwrap(), None);
}

#[test]
fn remove_made_takes_an_unchanged_empty_file_and_directory() {
    let (_dir, root) = temp();
    let file = made(&root.join("out"), false);
    let dir = made(&root.join("build"), true);
    assert!(DaemonFs::remove_made(&file).unwrap());
    assert!(DaemonFs::remove_made(&dir).unwrap());
    assert!(!root.join("out").exists());
    assert!(!root.join("build").exists());
    // Gone already: nothing to remove.
    assert!(!DaemonFs::remove_made(&file).unwrap());
}

#[test]
fn remove_made_keeps_a_file_with_bytes() {
    let (_dir, root) = temp();
    let target = root.join("out");
    let file = made(&target, false);
    std::fs::write(&target, "data\n").unwrap();
    assert!(!DaemonFs::remove_made(&file).unwrap());
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "data\n");
}

#[test]
fn remove_made_keeps_a_file_that_was_replaced() {
    let (_dir, root) = temp();
    let target = root.join("out");
    let file = made(&target, false);
    // An empty file of its own, put over the one that efrd made: a new inode.
    let other = root.join("other");
    std::fs::write(&other, "").unwrap();
    std::fs::rename(&other, &target).unwrap();
    assert!(!DaemonFs::remove_made(&file).unwrap());
    assert!(target.is_file());
}

#[test]
fn remove_made_keeps_a_file_whose_change_time_moved() {
    let (_dir, root) = temp();
    let target = root.join("out");
    let file = made(&target, false);
    // NOTE: the clock of the file system can be coarse; the change time must move.
    std::thread::sleep(std::time::Duration::from_millis(20));
    // `touch -d`: a new modification time, which moves the change time to now.
    let then = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
    std::fs::File::options().write(true).open(&target).unwrap().set_modified(then).unwrap();
    assert!(!DaemonFs::remove_made(&file).unwrap());
    assert!(target.is_file());
}

#[test]
fn remove_made_keeps_a_directory_with_an_entry() {
    let (_dir, root) = temp();
    let target = root.join("build");
    let dir = made(&target, true);
    std::fs::write(target.join("a.o"), "").unwrap();
    assert!(!DaemonFs::remove_made(&dir).unwrap());
    assert!(target.join("a.o").is_file());
}

#[test]
fn remove_made_keeps_a_path_whose_parent_is_now_a_link() {
    let (_dir, root) = temp();
    let parent = root.join("dir");
    std::fs::create_dir(&parent).unwrap();
    let file = made(&parent.join("out"), false);
    // The parent moves away and a link to it takes its place: the open of the parent
    // follows no link, so the remove cannot be led there.
    let moved = root.join("moved");
    std::fs::rename(&parent, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &parent).unwrap();
    assert!(!matches!(DaemonFs::remove_made(&file), Ok(true)));
    assert!(moved.join("out").is_file());
}
