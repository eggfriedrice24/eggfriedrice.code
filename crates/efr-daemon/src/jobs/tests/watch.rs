//! The watch of a job: the batch follower on the test clock, the batch that waits at
//! the job's end on each path, and the notices of batches after a restart.

use std::io::Write as _;
use std::sync::Arc;

use efr_conversation::NOT_USER_INPUT;
use efr_protocol::{Event, JobId, NoticeKind};
use efr_store::Batch;
use efr_test_support::Wait;
use pretty_assertions::assert_eq;
use tokio_util::sync::CancellationToken;

use super::{Scene, record_start};
use crate::jobs::output::{MatchWindow, Matched, Matcher, Output, WatchEnd, spawn_reader};
use crate::jobs::{BATCH_WINDOW, OUTPUT_GRACE};

/// A batch of a `job_watch_matched` event: its first line, the other lines, the count
/// of the lines left out and the notices left.
type Recorded = (String, Vec<String>, u32, u8);

/// A batch follower of a job of the scene, over a pipe whose write end the test holds
/// as the job's output.
struct Followed {
    writer: Option<std::io::PipeWriter>,
    window: Arc<MatchWindow>,
    output: Output,
    end: CancellationToken,
    task: tokio::task::JoinHandle<WatchEnd>,
}

impl Followed {
    /// The follower of job `number`, whose watch matches lines that start with `match`
    /// and has `wakes` notices.
    async fn new(scene: &Scene, number: u32, wakes: u8) -> Followed {
        let info = record_start(scene, scene.info(number), 0, 0).await;
        let (reader, writer) = std::io::pipe().unwrap();
        let window = Arc::new(MatchWindow::default());
        let watch = Some((Matcher::new("^match").unwrap(), Arc::clone(&window)));
        let output = spawn_reader(&format!("j{number}"), reader, None, watch).unwrap();
        let end = CancellationToken::new();
        let follow = scene.table.clone().follow_matches(
            info,
            Arc::clone(&window),
            output.clone(),
            end.clone(),
            wakes,
        );
        Followed { writer: Some(writer), window, output, end, task: tokio::spawn(follow) }
    }

    /// Writes `text` as the job's output and waits until the reader read it.
    async fn write(&mut self, text: &str) {
        let after = self.output.bytes() + text.len() as u64;
        self.writer.as_mut().unwrap().write_all(text.as_bytes()).unwrap();
        Wait::new("the reader").until(|| self.output.bytes() >= after).await.unwrap();
    }
}

/// The lines `match <from>` to `match <to>`.
fn numbered(from: u32, to: u32) -> Vec<String> {
    (from..=to).map(|n| format!("match {n}")).collect()
}

/// `lines` as the output of a job, one line each.
fn output_of(lines: &[String]) -> String {
    lines.iter().map(|line| format!("{line}\n")).collect()
}

/// How many batch windows the follower started.
fn window_count(scene: &Scene) -> usize {
    scene.clock.requested_sleeps().iter().filter(|sleep| **sleep == BATCH_WINDOW).count()
}

/// Waits until the follower started its `n`th batch window.
async fn window_open(scene: &Scene, n: usize) {
    Wait::new("a batch window").until(|| window_count(scene) >= n).await.unwrap();
}

/// The batches that the store recorded, in order.
async fn recorded(scene: &Scene) -> Vec<Recorded> {
    let events = scene.store.events().await.unwrap();
    events
        .into_iter()
        .filter_map(|envelope| match envelope.event {
            Event::JobWatchMatched { line, more, dropped, wakes_left, .. } => {
                Some((line, more, dropped, wakes_left))
            }
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn lines_within_one_window_are_one_notice() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.write("match 1\nother\nmatch 2\n").await;
    window_open(&scene, 1).await;
    followed.write("match 3\n").await;
    scene.clock.advance(BATCH_WINDOW);

    let notice = scene.notice().await;
    assert_eq!((notice.input.kind, notice.input.wakes), (NoticeKind::Watch, true));
    let text = &notice.input.text;
    assert!(
        text.contains("\nmatched: match 1\nmatched: match 2\nmatched: match 3\nnotices left: 2\n"),
        "{text}"
    );
    assert_eq!(recorded(&scene).await, [("match 1".to_owned(), numbered(2, 3), 0, 2)]);
    // NOTE: the next line opens a window of its own.
    followed.write("match 4\n").await;
    window_open(&scene, 2).await;
    scene.clock.advance(BATCH_WINDOW);
    let notice = scene.notice().await;
    assert!(notice.input.text.contains("\nmatched: match 4\nnotices left: 1\n"));
    assert_eq!(recorded(&scene).await.len(), 2);
    drop(followed.writer.take());
    assert_eq!(followed.task.await.unwrap().waiting, None, "no batch waited at the end");
}

#[tokio::test]
async fn a_burst_is_one_notice_of_its_first_and_last_ten_lines() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.write(&output_of(&numbered(1, 5_000))).await;
    window_open(&scene, 1).await;
    scene.clock.advance(BATCH_WINDOW);

    let notice = scene.notice().await;
    let mut more = numbered(2, 10);
    more.extend(numbered(4_991, 5_000));
    assert_eq!(recorded(&scene).await, [("match 1".to_owned(), more, 4_980, 2)]);
    let text = &notice.input.text;
    assert_eq!(text.matches("\nmatched: ").count(), 20, "{text}");
    assert!(text.contains("[efr: 4980 more matched lines between these are not shown"), "{text}");
    assert_eq!(window_count(&scene), 1, "a burst opens one window");
    drop(followed.writer.take());
    assert_eq!(followed.task.await.unwrap().waiting, None);
}

#[tokio::test]
async fn max_wakes_counts_batches_and_the_last_closes_the_window() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 2).await;
    for n in 1..=2 {
        followed.write(&format!("match {n}a\nmatch {n}b\n")).await;
        window_open(&scene, n).await;
        scene.clock.advance(BATCH_WINDOW);
        scene.notice().await;
    }

    let wakes: Vec<u8> = recorded(&scene).await.into_iter().map(|batch| batch.3).collect();
    assert_eq!(wakes, [1, 0], "two batches of two lines use the two notices");
    let ended = (&mut followed.task).await.unwrap();
    assert_eq!(ended.waiting, None, "the follower ends with the last notice");
    assert!(followed.window.is_closed());
    followed.write("match 3\n").await;
    assert_eq!(followed.window.take(false), None, "the reader puts no line in after the last");
    assert_eq!(recorded(&scene).await.len(), 2);
}

#[tokio::test]
async fn the_end_of_the_output_takes_the_waiting_batch() {
    let scene = Scene::new().await;
    // NOTE: the output ends in the batch window.
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.write("match 1\nmatch 2\n").await;
    window_open(&scene, 1).await;
    drop(followed.writer.take());
    let matched = followed.task.await.unwrap().waiting;
    assert_eq!(matched, Matched::of(numbered(1, 2), 0));
    // NOTE: the output ends before the follower woke for its first line.
    let mut followed = Followed::new(&scene, 2, 3).await;
    followed.write("match 3\n").await;
    drop(followed.writer.take());
    let matched = followed.task.await.unwrap().waiting;
    assert_eq!(matched, Matched::of(numbered(3, 3), 0));
    assert!(recorded(&scene).await.is_empty(), "no batch became a notice of its own");
}

#[tokio::test]
async fn a_cancel_takes_the_waiting_batch_at_once() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.write("match 1\n").await;
    window_open(&scene, 1).await;
    followed.end.cancel();
    let matched = followed.task.await.unwrap().waiting;
    assert_eq!(matched, Matched::of(numbered(1, 1), 0));
    assert!(recorded(&scene).await.is_empty());
}

impl Followed {
    /// Writes `line` as one batch: waits for its batch window, ends it, and waits until
    /// the follower took the batch. `n` is the count of batch windows with this one.
    async fn batch(&mut self, scene: &Scene, n: usize, line: &str) {
        self.write(&format!("{line}\n")).await;
        window_open(scene, n).await;
        scene.clock.advance(BATCH_WINDOW);
        Wait::new("the take of the batch").until(|| self.window.is_empty()).await.unwrap();
    }
}

/// The row of a notice after batches that repeated the last notice's reading.
fn repeats_row(count: u32) -> String {
    match count {
        1 => "[efr: the same matched lines came 1 more time; it did not wake you]".to_owned(),
        _ => {
            format!("[efr: the same matched lines came {count} more times; they did not wake you]")
        }
    }
}

#[tokio::test]
async fn a_batch_that_repeats_the_last_reading_with_a_new_time_spends_no_wake() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.batch(&scene, 1, "match alert at 2026-12-14T12:00:01Z").await;
    let notice = scene.notice().await;
    assert!(!notice.input.text.contains("the same matched lines"), "{}", notice.input.text);
    for (n, time) in [(2, "2026-12-14T12:00:05Z"), (3, "2026-12-14T12:01:09Z")] {
        followed.batch(&scene, n, &format!("match alert at {time}")).await;
    }
    followed.batch(&scene, 4, "match alert at 2026-12-15T09:30:00Z").await;

    assert_eq!(recorded(&scene).await.len(), 1, "a repeat records no batch");
    assert!(!followed.window.is_closed());
    drop(followed.writer.take());
    let end = followed.task.await.unwrap();
    assert_eq!((end.waiting, end.repeats), (None, 3), "the end gets the count");
}

#[tokio::test]
async fn a_new_reading_wakes_at_each_change_and_names_the_repeats() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 3).await;
    followed.batch(&scene, 1, "match cpu 96%").await;
    scene.notice().await;
    followed.batch(&scene, 2, "match cpu 96%").await;
    // NOTE: only clock times are masked: 97% is a new reading.
    followed.batch(&scene, 3, "match cpu 97%").await;
    let text = scene.notice().await.input.text;
    let row = repeats_row(1);
    assert!(text.contains(&format!("{NOT_USER_INPUT}\n{row}\nmatched: match cpu 97%\n")), "{text}");
    followed.batch(&scene, 4, "match cpu 96%").await;
    let text = scene.notice().await.input.text;
    assert!(!text.contains("the same matched lines"), "the count starts again: {text}");

    let lines: Vec<String> = recorded(&scene).await.into_iter().map(|batch| batch.0).collect();
    assert_eq!(lines, ["match cpu 96%", "match cpu 97%", "match cpu 96%"]);
    assert!(followed.window.is_closed(), "the third wake was the last");
}

#[tokio::test]
async fn a_repeat_at_the_last_wake_leaves_the_window_open() {
    let scene = Scene::new().await;
    let mut followed = Followed::new(&scene, 1, 2).await;
    followed.batch(&scene, 1, "match error at 10:00").await;
    scene.notice().await;
    followed.batch(&scene, 2, "match error at 10:05").await;
    assert!(!followed.window.is_closed(), "a repeat spends no wake, also the last one");
    followed.batch(&scene, 3, "match panic at 10:06").await;
    let text = scene.notice().await.input.text;
    assert!(text.contains(&repeats_row(1)), "{text}");
    assert!(text.contains("notices left: 0\n"), "{text}");

    assert!(followed.window.is_closed(), "the new reading spent the last wake");
    let end = (&mut followed.task).await.unwrap();
    assert_eq!((end.waiting, end.repeats), (None, 0));
    assert_eq!(recorded(&scene).await.len(), 2);
}

/// A launcher that prints 30 matching lines and ends at once.
const PRINTS: &str = r#"#!/bin/sh
dir=$3
byte=$(dd bs=1 count=1 2> /dev/null)
if [ -z "$byte" ]; then exit 125; fi
: > "$dir/started"
i=1
while [ $i -le 30 ]; do echo "match $i"; i=$((i+1)); done
printf '{"started":true,"exit_code":0}' > "$dir/result.tmp"
mv "$dir/result.tmp" "$dir/result.json"
"#;

/// A launcher that ends at once and leaves a process that holds the output: it writes
/// its pid to `$dir/holder`, prints `match late` once `$dir/go` exists and then sleeps.
/// Each wait of it ends within 30 s, so a failed test leaves no process for long.
const HOLDS: &str = r#"#!/bin/sh
dir=$3
byte=$(dd bs=1 count=1 2> /dev/null)
if [ -z "$byte" ]; then exit 125; fi
: > "$dir/started"
sh -c 'echo $$ > "$1/holder.tmp"; mv "$1/holder.tmp" "$1/holder"; i=0
while [ ! -e "$1/go" ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done
echo "match late"; exec sleep 30' sh "$dir" &
printf '{"started":true,"exit_code":0}' > "$dir/result.tmp"
mv "$dir/result.tmp" "$dir/result.json"
"#;

/// A launcher that prints the same alert with a new time 4 times, each once
/// `$dir/go<n>` exists, and ends once `$dir/end` exists. Each wait of it ends within
/// 30 s, so a failed test leaves no process for long.
const ALERTS: &str = r#"#!/bin/sh
dir=$3
byte=$(dd bs=1 count=1 2> /dev/null)
if [ -z "$byte" ]; then exit 125; fi
: > "$dir/started"
for step in go1 go2 go3 go4 end; do
  i=0
  while [ ! -e "$dir/$step" ] && [ $i -lt 300 ]; do sleep 0.1; i=$((i+1)); done
  case $step in go*) echo "match disk full at 12:0${step#go}:00";; esac
done
printf '{"started":true,"exit_code":0}' > "$dir/result.tmp"
mv "$dir/result.tmp" "$dir/result.json"
"#;

/// Starts job 1 of `scene` with a watch of lines that start with `match`.
async fn start_watched(scene: &Scene) -> std::path::PathBuf {
    start_watched_window(scene).await.0
}

/// [`start_watched`], with the window of the watch.
async fn start_watched_window(scene: &Scene) -> (std::path::PathBuf, Arc<MatchWindow>) {
    let mut job = scene.new_job(1);
    job.matcher = Some(Matcher::new("^match").unwrap());
    job.wakes = 3;
    let call_dir = job.call_dir.clone();
    let mut spawned = scene.table.spawn(&job).unwrap();
    let window = spawned.matches.clone().expect("a watch has a window");
    scene.table.start(&mut spawned, &job).await.unwrap();
    scene.table.begin(spawned, job, None).await.unwrap();
    (call_dir, window)
}

#[tokio::test]
async fn the_end_notice_counts_the_batches_that_repeated() {
    let scene = Scene::with_launcher(ALERTS).await;
    let (call_dir, window) = start_watched_window(&scene).await;
    for n in 1..=4 {
        std::fs::write(call_dir.join(format!("go{n}")), "").unwrap();
        window_open(&scene, n).await;
        scene.clock.advance(BATCH_WINDOW);
        Wait::new("the take of the batch").until(|| window.is_empty()).await.unwrap();
        if n == 1 {
            assert_eq!(scene.notice().await.input.kind, NoticeKind::Watch, "the first wakes");
        }
    }
    std::fs::write(call_dir.join("end"), "").unwrap();

    let Event::JobEnded { matched, .. } = scene.ended(1).await else { unreachable!() };
    assert!(matched.is_empty(), "no batch waited at the end");
    assert_eq!(recorded(&scene).await.len(), 1, "one wake for 4 alerts");
    let notice = scene.notice().await;
    assert_eq!(notice.input.kind, NoticeKind::Exited);
    let text = &notice.input.text;
    assert!(text.contains(&format!("{NOT_USER_INPUT}\n{}\n", repeats_row(3))), "{text}");
}

#[tokio::test]
async fn a_burst_and_then_an_exit_go_into_the_end_notice() {
    let scene = Scene::with_launcher(PRINTS).await;
    start_watched(&scene).await;

    let Event::JobEnded { matched, matched_dropped, .. } = scene.ended(1).await else {
        unreachable!()
    };
    let mut kept = numbered(1, 10);
    kept.extend(numbered(21, 30));
    assert_eq!((matched, matched_dropped), (kept, 10));
    assert!(recorded(&scene).await.is_empty(), "the batch is in the end, not a notice");
    let notice = scene.notice().await;
    assert_eq!(notice.input.kind, NoticeKind::Exited);
    let text = &notice.input.text;
    assert!(text.contains("\nmatched before the end:\nmatched: match 1\n"), "{text}");
    assert!(text.contains("\n[efr: 10 more matched lines between these"), "{text}");
}

#[tokio::test]
async fn output_that_outlives_the_grace_still_gives_its_batch_to_the_end() {
    let scene = Scene::with_launcher(HOLDS).await;
    let call_dir = start_watched(&scene).await;
    let holder = Wait::new("the holder's pid")
        .until_some(|| std::fs::read_to_string(call_dir.join("holder")).ok())
        .await
        .unwrap();
    let holder = rustix::process::Pid::from_raw(holder.trim().parse().unwrap()).unwrap();
    // NOTE: the launcher ended; the end waits for the rest of the output.
    Wait::new("the output grace")
        .until(|| scene.clock.requested_sleeps().contains(&OUTPUT_GRACE))
        .await
        .unwrap();
    // NOTE: the line comes when three quarters of the grace passed, so its batch
    // window ends after the grace: the end must take the batch.
    assert!(OUTPUT_GRACE / 4 < BATCH_WINDOW);
    scene.clock.advance(OUTPUT_GRACE / 4 * 3);
    std::fs::write(call_dir.join("go"), "").unwrap();
    let key = scene.key(1);
    let read =
        || scene.table.lock().running.get(&key).is_some_and(|entry| entry.output.bytes() > 0);
    Wait::new("the late line").until(read).await.unwrap();
    window_open(&scene, 1).await;
    scene.clock.advance(OUTPUT_GRACE / 4);

    let ended = scene.ended(1).await;
    let _ = rustix::process::kill_process(holder, rustix::process::Signal::KILL);
    let Event::JobEnded { matched, matched_dropped, output_bytes, .. } = ended else {
        unreachable!()
    };
    assert_eq!((matched, matched_dropped), (vec!["match late".to_owned()], 0));
    assert_eq!(output_bytes, "match late\n".len() as u64);
    assert!(recorded(&scene).await.is_empty(), "no notice of its own");
}

#[tokio::test]
async fn a_batch_notice_after_a_restart_has_its_lines() {
    let scene = Scene::new().await;
    let info = record_start(&scene, scene.info(1), 0, 0).await;
    let mut more = numbered(2, 10);
    more.extend(numbered(91, 100));
    let event = Event::JobWatchMatched {
        job_id: JobId::nth(1),
        line: "match 1".to_owned(),
        more,
        dropped: 80,
        wakes_left: 0,
        no_route: 0,
    };
    scene.store.writer().append(Batch::new().event(info.conversation_id, event)).await.unwrap();

    let notices = scene.table.undelivered().await.unwrap();
    let [notice] = notices.try_into().unwrap();
    assert_eq!((notice.input.kind, notice.input.wakes), (NoticeKind::Watch, false));
    let text = &notice.input.text;
    assert!(text.contains("\nmatched: match 1\n"), "{text}");
    assert!(text.contains("matched: match 10\n[efr: 80 more matched lines between"), "{text}");
    assert!(text.contains("matched: match 100\nnotices left: 0\n[efr: the watch is over."));
}
