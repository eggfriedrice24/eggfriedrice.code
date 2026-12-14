use std::borrow::Cow;
use std::fs::File;
use std::io::Write as _;
use std::path::Path;
use std::sync::Arc;

use efr_protocol::{BATCH_HEAD, BATCH_TAIL};
use efr_test_support::Wait;
use pretty_assertions::assert_eq;

use super::{
    Limits, Lines, MAX_LINE_BYTES, MatchWindow, Matched, Matcher, OutputFile, last_lines,
    line_text, make_dir, masked, read, spawn_reader,
};

#[test]
fn the_mask_hides_clock_times_and_dates_only() {
    let cases = [
        ("alert at 12:04", "alert at <time>"),
        ("alert at 9:05:59 now", "alert at <time> now"),
        ("[12:04:59.123] tick", "[<time>] tick"),
        ("12:04:59,5 tick", "<time> tick"),
        ("on 2026-12-14 at 23:59:60", "on <time> at <time>"),
        ("2026-12-14T12:04:59Z boom", "<time>Z boom"),
        ("2026-12-14T12:04:59.5+01:00 boom", "<time>+<time> boom"),
        ("2026-12-14 12:04:59 boom", "<time> boom"),
        ("Dec 14 12:04:59 host kernel: oops", "Dec 14 <time> host kernel: oops"),
        // Not a time or a date: these stay.
        ("cpu 96%", "cpu 96%"),
        ("listening on 8080:80", "listening on 8080:80"),
        ("ratio 99:99", "ratio 99:99"),
        ("24:00 is no hour", "24:00 is no hour"),
        ("build 123:45", "build 123:45"),
        ("v2026-13-01", "v2026-13-01"),
        ("id 12026-12-14", "id 12026-12-14"),
        ("x 12:345", "x 12:345"),
        ("é 10:30 ü", "é <time> ü"),
        ("", ""),
    ];
    for (line, want) in cases {
        assert_eq!(masked(line), want, "{line}");
    }
    assert!(matches!(masked("no time here"), Cow::Borrowed(_)), "a line with none is not copied");
}

#[test]
fn a_reading_is_the_same_only_for_the_same_lines_with_other_times() {
    let batch = |lines: &[&str], dropped| {
        Matched::of(lines.iter().map(|line| (*line).to_owned()).collect(), dropped).unwrap()
    };
    let first = batch(&["error at 12:00:01", "retry at 12:00:02"], 0);
    assert_eq!(first.reading(), batch(&["error at 13:10:00", "retry at 13:10:09"], 0).reading());
    assert_ne!(first.reading(), batch(&["error at 12:00:01"], 0).reading(), "fewer lines");
    assert_ne!(first.reading(), batch(&["error at 12:00:01", "retry at 12:00:02"], 1).reading());
    assert_ne!(first.reading(), batch(&["retry at 12:00:02", "error at 12:00:01"], 0).reading());
    // NOTE: the lines are hashed one by one: a line break cannot move between them.
    assert_ne!(batch(&["ab", "c"], 0).reading(), batch(&["a", "bc"], 0).reading());
}

/// A `$SCRATCH` with the dir of the job outputs that efrd makes.
fn scratch() -> tempfile::TempDir {
    let scratch = tempfile::tempdir().unwrap();
    make_dir(scratch.path()).unwrap();
    scratch
}

fn small() -> Limits {
    Limits { head: 10, rest: 30, keep: 12 }
}

#[test]
fn job_output_head_and_tail_kept() {
    let scratch = scratch();
    let mut file = OutputFile::create(scratch.path(), "j1.out", small()).unwrap();
    let input: Vec<u8> = (0..200_u8).map(|n| b'a' + n % 26).collect();
    for chunk in input.chunks(7) {
        file.write(chunk).unwrap();
    }
    let kept = std::fs::read(scratch.path().join("jobs/j1.out")).unwrap();
    assert_eq!(&kept[..10], &input[..10], "the head stays whole");
    let text = String::from_utf8_lossy(&kept);
    let marker = text.find("\n[").unwrap();
    let after = text[marker..].split_once("bytes omitted]\n").unwrap().1;
    assert!(input.ends_with(after.as_bytes()), "the file ends with the output's end");
    assert!(after.len() >= 12 && after.len() <= 12 + 30, "{}", after.len());
    let omitted: usize = text[marker + 2..].split_whitespace().next().unwrap().parse().unwrap();
    assert_eq!(10 + omitted + after.len(), input.len(), "the marker counts what is left out");
}

#[test]
fn output_rename_keeps_a_whole_file() {
    let scratch = scratch();
    let mut file = OutputFile::create(scratch.path(), "j2.out", small()).unwrap();
    file.write(&[b'x'; 35]).unwrap();
    // NOTE: a reader that opened the file before the cut keeps its whole old file.
    let mut before = File::open(scratch.path().join("jobs/j2.out")).unwrap();
    file.write(&[b'y'; 10]).unwrap();
    let mut old = String::new();
    std::io::Read::read_to_string(&mut before, &mut old).unwrap();
    assert_eq!(old, format!("{}{}", "x".repeat(35), "y".repeat(10)), "the old file stays whole");
    let names: Vec<String> = std::fs::read_dir(scratch.path().join("jobs"))
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    assert!(!names.iter().any(|name| name.ends_with(".tmp")), "{names:?}");
    let new = std::fs::read_to_string(scratch.path().join("jobs/j2.out")).unwrap();
    assert!(new.starts_with("xxxxxxxxxx\n[") && new.ends_with("yyyyyyyyyy"), "{new}");
}

#[test]
fn job_output_link_swap_refused() {
    let scratch = scratch();
    let elsewhere = scratch.path().join("elsewhere");
    std::fs::write(&elsewhere, "keep me").unwrap();
    std::os::unix::fs::symlink(&elsewhere, scratch.path().join("jobs/j3.out")).unwrap();
    assert!(OutputFile::create(scratch.path(), "j3.out", small()).is_err());
    assert_eq!(std::fs::read_to_string(&elsewhere).unwrap(), "keep me");
    // A link in place of the whole dir is refused too.
    let other = tempfile::tempdir().unwrap();
    std::fs::create_dir(other.path().join("real")).unwrap();
    std::os::unix::fs::symlink(other.path().join("real"), other.path().join("jobs")).unwrap();
    assert!(OutputFile::create(other.path(), "j1.out", small()).is_err());
    assert_eq!(std::fs::read_dir(other.path().join("real")).unwrap().count(), 0);
}

#[tokio::test]
async fn output_write_error_keeps_draining() {
    let scratch = scratch();
    let mut file = OutputFile::create(scratch.path(), "j4.out", small()).unwrap();
    // NOTE: a descriptor that refuses writes stands in for a full disk.
    file.file = File::open(scratch.path().join("jobs/j4.out")).unwrap();
    let (reader, mut writer) = std::io::pipe().unwrap();
    let output = spawn_reader("j4", reader, Some(file), None).unwrap();
    for n in 0..1000 {
        writeln!(writer, "line {n}").unwrap();
    }
    drop(writer);
    output.ended().await;
    assert!(output.truncated());
    assert_eq!(
        output.bytes(),
        (0..1000).map(|n: u32| format!("line {n}\n").len() as u64).sum::<u64>()
    );
    assert!(output.tail().ends_with("line 998\nline 999"), "{}", output.tail());
}

#[test]
fn watch_line_cut_at_4_kib() {
    let mut lines = Lines::default();
    let mut seen: Vec<usize> = Vec::new();
    let long = vec![b'a'; MAX_LINE_BYTES + 900];
    lines.feed(&long, &mut |line| seen.push(line.len()));
    lines.feed(b"\nshort\nlast", &mut |line| seen.push(line.len()));
    lines.finish(&mut |line| seen.push(line.len()));
    assert_eq!(seen, [MAX_LINE_BYTES, 5, 4]);
    // NOTE: a cut never splits a character.
    let mut text = "a".repeat(MAX_LINE_BYTES - 1).into_bytes();
    text.extend("é".as_bytes());
    let cut = line_text(&text);
    assert_eq!(cut.len(), MAX_LINE_BYTES - 1);
    // NOTE: a line of valid UTF-8 costs no copy; one with a bad byte is cut after the
    // replacement too.
    assert!(matches!(line_text(b"plain"), Cow::Borrowed("plain")));
    let mut bad = vec![0xff_u8; MAX_LINE_BYTES];
    bad[0] = b'a';
    let replaced = line_text(&bad);
    assert!(matches!(replaced, Cow::Owned(_)));
    assert!(replaced.len() <= MAX_LINE_BYTES && replaced.starts_with('a'));
}

/// The lines `line 1` to `line n`.
fn lines(n: u32) -> Vec<String> {
    (1..=n).map(|n| format!("line {n}")).collect()
}

#[test]
fn match_window_keeps_head_and_tail_and_counts_the_rest() {
    let window = MatchWindow::default();
    assert_eq!(window.take(false), None, "an empty window has no batch");
    for line in lines(3) {
        assert!(window.push(&line));
    }
    assert_eq!(window.take(false), Matched::of(lines(3), 0));
    assert_eq!(window.take(false), None, "a take empties the window");
    for line in lines(5_000) {
        assert!(window.push(&line));
    }
    let Some(taken) = window.take(false) else { unreachable!() };
    let dropped = taken.dropped;
    let kept = taken.into_lines();
    assert_eq!(kept.len(), BATCH_HEAD + BATCH_TAIL);
    assert_eq!(kept[..BATCH_HEAD], lines(10));
    assert_eq!(kept[BATCH_HEAD..], lines(5_000)[4_990..]);
    assert_eq!(dropped, 4_980);
    // The next batch starts with no count.
    assert!(window.push("again"));
    assert_eq!(window.take(false), Matched::of(vec!["again".to_owned()], 0));
}

#[test]
fn match_window_closes_only_with_its_last_batch() {
    let window = MatchWindow::default();
    assert_eq!(window.take(true), None);
    assert!(!window.is_closed(), "a take with no batch leaves the window open");
    assert!(window.push("last"));
    assert_eq!(window.take(true).map(Matched::into_lines), Some(vec!["last".to_owned()]));
    assert!(window.is_closed());
    assert!(!window.push("after the last batch"));
    assert_eq!(window.take(false), None);
}

#[tokio::test]
async fn reader_puts_matches_into_the_window_until_it_closes() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    let window = Arc::new(MatchWindow::default());
    let watch = Some((Matcher::new("^error").unwrap(), Arc::clone(&window)));
    let output = spawn_reader("j5", reader, None, watch).unwrap();
    writeln!(writer, "error one\nfine\nerror two").unwrap();
    window.added().await;
    // NOTE: the reader counts the bytes of a chunk after its lines are in the window.
    let first = b"error one\nfine\nerror two\n".len() as u64;
    Wait::new("the first chunk").until(|| output.bytes() >= first).await.unwrap();
    let taken = window.take(true).unwrap();
    assert_eq!(taken.into_lines(), ["error one", "error two"]);
    writeln!(writer, "fine again\nerror three").unwrap();
    write!(writer, "error four, with no newline").unwrap();
    drop(writer);
    output.ended().await;
    assert_eq!(window.take(false), None, "a closed window takes no line");
    assert!(window.is_closed());
    assert_eq!(
        window.checked.load(std::sync::atomic::Ordering::Relaxed),
        3,
        "after the close no line costs pattern work"
    );
}

#[tokio::test]
async fn reader_puts_a_last_line_without_newline_into_the_window() {
    let (reader, mut writer) = std::io::pipe().unwrap();
    let window = Arc::new(MatchWindow::default());
    let watch = Some((Matcher::new("done").unwrap(), Arc::clone(&window)));
    let output = spawn_reader("j6", reader, None, watch).unwrap();
    write!(writer, "work\ndone").unwrap();
    drop(writer);
    output.ended().await;
    assert_eq!(window.take(false).map(Matched::into_lines), Some(vec!["done".to_owned()]));
}

#[test]
fn watch_pattern_over_200_chars_refused() {
    let refused = Matcher::new(&"a".repeat(201)).unwrap_err();
    assert!(refused.contains("more than 200 characters"), "{refused}");
    assert!(Matcher::new(&"a".repeat(200)).is_ok());
    let invalid = Matcher::new("(unclosed").unwrap_err();
    assert!(invalid.contains("not a valid regular expression"), "{invalid}");
    assert!(Matcher::new("error|panic").unwrap().is_match("a panic here"));
}

#[test]
fn last_lines_take_the_end() {
    assert_eq!(last_lines(b"a\nb\nc\n", 2), "b\nc");
    assert_eq!(last_lines(b"a\nb", 5), "a\nb");
    assert_eq!(last_lines(b"", 5), "");
    assert_eq!(last_lines(b"\n", 5), "");
}

#[test]
fn read_shows_an_offset_or_the_last_lines() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("j1.out");
    let text: String = (1..=100).map(|n| format!("line {n}\n")).collect();
    std::fs::write(&path, &text).unwrap();
    assert_eq!(read(&path, None, 2, 1024).unwrap(), "line 99\nline 100");
    assert_eq!(read(&path, Some(7), 0, 14).unwrap(), "line 2\nline 3\n");
    assert_eq!(read(&path, Some(100_000), 0, 14).unwrap(), "");
    assert!(read(Path::new("/nonexistent/j9.out"), None, 1, 10).is_err());
}
