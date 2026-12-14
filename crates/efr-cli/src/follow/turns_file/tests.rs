//! The reader of the running turns (D8 of r017 slice 2).

use jiff::SignedDuration;
use pretty_assertions::assert_eq;

use super::*;
use crate::testing::{CONVERSATION, conversation, now};

/// Another conversation.
const OTHER: &str = "019a9b11-3d00-7a10-8b20-0000000000aa";

/// A third conversation.
const THIRD: &str = "019a9b11-3d00-7a10-8b20-0000000000bb";

/// The time `millis` after the start of the test.
fn at(millis: i64) -> Timestamp {
    now() + SignedDuration::from_millis(millis)
}

/// A line of the file as efrd writes it.
fn line(tty: &str, conversation: &str, place: &str) -> String {
    format!("{tty}\t{conversation}\t{place}\n")
}

fn another(lines: &[String]) -> bool {
    another_turn(lines.concat().as_bytes(), CONVERSATION)
}

#[test]
fn a_turn_of_another_terminal_at_the_own_place_counts() {
    let lines = [
        line("/dev/pts/3", CONVERSATION, "/home/u/p/app"),
        line("/dev/pts/4", OTHER, "/home/u/p/app"),
    ];
    assert!(another(&lines));
    // The order of the lines does not matter.
    assert!(another(&[lines[1].clone(), lines[0].clone()]));
}

#[test]
fn the_own_conversation_is_not_counted() {
    assert!(!another(&[line("/dev/pts/3", CONVERSATION, "/home/u/p/app")]));
}

#[test]
fn the_place_comes_from_the_own_line() {
    let own = line("/dev/pts/3", CONVERSATION, "/home/u/p/lib");
    assert!(!another(&[own.clone(), line("/dev/pts/4", OTHER, "/home/u/p/app")]));
    assert!(another(&[own.clone(), line("/dev/pts/4", OTHER, "/home/u/p/lib")]));
    // A place is one whole field: a folder inside the place is another place.
    assert!(!another(&[own, line("/dev/pts/4", OTHER, "/home/u/p/lib/src")]));
}

#[test]
fn no_own_line_gives_no_note() {
    let lines =
        [line("/dev/pts/4", OTHER, "/home/u/p/app"), line("/dev/pts/5", THIRD, "/home/u/p/app")];
    assert!(!another(&lines));
}

#[test]
fn a_turn_with_no_terminal_or_of_the_own_terminal_is_not_counted() {
    let own = line("/dev/pts/3", CONVERSATION, "/home/u/p/app");
    // A turn of the phone.
    assert!(!another(&[own.clone(), line("-", OTHER, "/home/u/p/app")]));
    // A job notice turn of another conversation of this terminal.
    assert!(!another(&[own.clone(), line("/dev/pts/3", OTHER, "/home/u/p/app")]));
    // An own turn of the phone counts a turn of a terminal.
    let phone = line("-", CONVERSATION, "/home/u/p/app");
    assert!(another(&[phone, line("/dev/pts/4", OTHER, "/home/u/p/app")]));
}

#[test]
fn a_broken_line_is_left_out() {
    let own = line("/dev/pts/3", CONVERSATION, "/home/u/p/app");
    let broken = [
        format!("/dev/pts/4\t{OTHER}\n"),
        format!("\t{OTHER}\t/home/u/p/app\n"),
        "/dev/pts/4\n".to_owned(),
        String::new(),
    ];
    for broken in broken {
        assert!(!another(&[own.clone(), broken.clone()]), "{broken:?}");
    }
    // The end of the file needs no newline.
    let last = line("/dev/pts/4", OTHER, "/home/u/p/app");
    assert!(another(&[own, last.trim_end().to_owned()]));
}

#[test]
fn twenty_ticks_make_at_most_two_looks() {
    let temp = tempfile::tempdir().unwrap();
    let mut file = TurnsFile::new(temp.path());
    for tick in 1..=20 {
        file.poll(at(tick * 100), conversation());
    }
    assert_eq!(file.looks, 2);
}

#[test]
fn the_reader_answers_only_a_change_and_reads_only_a_new_file() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("turns.tsv");
    let own = line("/dev/pts/3", CONVERSATION, "/home/u/p/app");
    let mut file = TurnsFile::new(temp.path());
    // No file: no turn of another terminal, which is what the view shows already.
    assert_eq!(file.poll(at(0), conversation()), None);
    fs::write(&path, own.clone()).unwrap();
    assert_eq!(file.poll(at(1_000), conversation()), None);
    // Inside a second the reader does not look.
    let both = [own.clone(), line("/dev/pts/4", OTHER, "/home/u/p/app")].concat();
    fs::write(&path, &both).unwrap();
    assert_eq!(file.poll(at(1_500), conversation()), None);
    assert_eq!(file.poll(at(2_000), conversation()), Some(true));
    assert_eq!(file.poll(at(3_000), conversation()), None);
    // efrd writes the file by a rename.
    let next = temp.path().join("turns.tsv.next");
    fs::write(&next, own).unwrap();
    fs::rename(&next, &path).unwrap();
    assert_eq!(file.poll(at(4_000), conversation()), Some(false));
    fs::write(&path, both).unwrap();
    assert_eq!(file.poll(at(5_000), conversation()), Some(true));
    // A stopped efrd leaves no file, or an empty one.
    fs::remove_file(&path).unwrap();
    assert_eq!(file.poll(at(6_000), conversation()), Some(false));
}

#[test]
fn a_clock_that_went_back_looks_again() {
    let temp = tempfile::tempdir().unwrap();
    let mut file = TurnsFile::new(temp.path());
    file.poll(at(10_000), conversation());
    file.poll(at(5_000), conversation());
    assert_eq!(file.looks, 2);
}
