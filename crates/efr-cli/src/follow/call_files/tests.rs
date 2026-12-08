//! The writer of the files behind the link of a long command (D15).

use std::fs::{self, File, FileTimes};
use std::os::unix::fs::PermissionsExt as _;
use std::time::{Duration, SystemTime};

use pretty_assertions::assert_eq;

use super::*;

fn id(n: u8) -> CallId {
    format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

/// The time of the test: the time of a new file in `temp`, the clock that the files of
/// the writer get too, so they are new.
fn now(temp: &Path) -> SystemTime {
    let probe = temp.join("now");
    fs::write(&probe, "").unwrap();
    fs::metadata(&probe).unwrap().modified().unwrap()
}

/// A file in `dir` named `name` whose last change was `age` before `now`.
fn old_file(dir: &Path, name: &str, now: SystemTime, age: Duration) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, "old").unwrap();
    let file = File::options().write(true).open(&path).unwrap();
    file.set_times(FileTimes::new().set_modified(now - age)).unwrap();
    path
}

#[test]
fn the_file_holds_the_whole_command_with_mode_0600_in_a_dir_of_mode_0700() {
    let temp = tempfile::tempdir().unwrap();
    let dir = dir_in(temp.path());
    assert_eq!(dir, temp.path().join("calls"));
    let mut writer = CallFiles::new(dir.clone());
    let command = "cargo clippy -p efr-daemon --all-targets -- -D warnings && cargo test";
    writer.write(&[(id(1), command.to_owned())], now(temp.path()));
    let file = full::file_of(&dir, id(1));
    assert_eq!(file, dir.join(format!("{}.txt", id(1))));
    assert_eq!(fs::read_to_string(&file).unwrap(), command);
    assert_eq!(mode(&file), 0o600);
    assert_eq!(mode(&dir), 0o700);
}

#[test]
fn a_second_write_of_the_same_call_changes_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let dir = dir_in(temp.path());
    let now = now(temp.path());
    let mut writer = CallFiles::new(dir.clone());
    writer.write(&[(id(1), "first".to_owned())], now);
    writer.write(&[(id(1), "second".to_owned())], now);
    // NOTE: another process, such as `efr history`, finds the file too.
    CallFiles::new(dir.clone()).write(&[(id(1), "third".to_owned())], now);
    assert_eq!(fs::read_to_string(full::file_of(&dir, id(1))).unwrap(), "first");
}

#[test]
fn no_file_and_no_dir_without_a_command() {
    let temp = tempfile::tempdir().unwrap();
    let dir = dir_in(temp.path());
    CallFiles::new(dir.clone()).write(&[], now(temp.path()));
    assert!(!dir.exists());
}

#[test]
fn files_older_than_7_days_go_once_for_each_process() {
    let temp = tempfile::tempdir().unwrap();
    let dir = dir_in(temp.path());
    fs::create_dir(&dir).unwrap();
    let day = Duration::from_secs(24 * 60 * 60);
    let now = now(temp.path());
    let old = old_file(&dir, "old.txt", now, KEEP + day);
    let young = old_file(&dir, "young.txt", now, KEEP - day);
    let mut writer = CallFiles::new(dir.clone());
    writer.write(&[(id(1), "one".to_owned())], now);
    assert!(!old.exists());
    assert!(young.exists());
    assert!(full::file_of(&dir, id(1)).exists());
    // NOTE: the sweep ran: a file that is old now stays until the next process.
    let later = old_file(&dir, "later.txt", now, KEEP + day);
    writer.write(&[(id(2), "two".to_owned())], now);
    assert!(later.exists());
    assert!(full::file_of(&dir, id(2)).exists());
    CallFiles::new(dir.clone()).write(&[(id(3), "three".to_owned())], now);
    assert!(!later.exists());
    assert!(young.exists());
    assert!(full::file_of(&dir, id(1)).exists());
}
