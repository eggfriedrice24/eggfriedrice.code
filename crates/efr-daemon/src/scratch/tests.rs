use std::cell::Cell;
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use efr_conversation::{SCRATCH_MARKER, marked_scratch_dirs};
use efr_protocol::{ConversationId, Event, Origin};
use efr_sandbox::ATTACH_DIR;
use efr_store::Batch;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::{ASIDE_PREFIX, Found, Pass, Report, ScratchSizes};

const MAX_AGE: SignedDuration = SignedDuration::from_hours(30 * 24);

fn conversation(n: u128) -> ConversationId {
    ConversationId::from_uuid(uuid::Uuid::from_u128(n))
}

/// The time of the tests: the change time of a dir is real, so it is the real now.
fn now() -> Timestamp {
    use efr_stdx::time::Clock as _;
    efr_stdx::time::SystemClock.now()
}

fn days(n: i64) -> SignedDuration {
    SignedDuration::from_hours(24 * n)
}

/// A scratch root in a temp dir.
struct Root {
    _temp: tempfile::TempDir,
    path: PathBuf,
}

fn root() -> Root {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("scratch");
    fs::create_dir(&path).unwrap();
    Root { _temp: temp, path }
}

/// Makes the marked scratch dir `name` of conversation `n`, with a file of 4096 bytes.
fn scratch(root: &Path, name: &str, n: u128) -> PathBuf {
    let dir = root.join(name);
    fs::create_dir(&dir).unwrap();
    fs::write(dir.join(SCRATCH_MARKER), format!("{}\n", conversation(n))).unwrap();
    fs::write(dir.join("notes.md"), vec![b'x'; 4096]).unwrap();
    dir
}

/// Gives the dir `attachments/` with one copy in it.
fn attach(dir: &Path) {
    fs::create_dir(dir.join(ATTACH_DIR)).unwrap();
    fs::write(dir.join(ATTACH_DIR).join(".efr-attachments"), b"").unwrap();
    fs::write(dir.join(ATTACH_DIR).join("a1-report.txt"), b"attached").unwrap();
}

/// The marked dirs of `root`, with the event times of `known`.
fn found(root: &Root, known: &HashMap<ConversationId, Timestamp>) -> Vec<Found> {
    marked_scratch_dirs(&root.path)
        .into_iter()
        .map(|(path, conversation)| Found {
            updated_at: known.get(&conversation).copied(),
            path,
            conversation,
        })
        .collect()
}

/// The names in `dir`, sorted.
fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

/// One pass at `now` where nothing is busy and no actor runs.
fn pass_at(sizes: &ScratchSizes, root: &Root, now: Timestamp, found: Vec<Found>) -> Report {
    let busy = |_| false;
    let idle = |_, step: &mut dyn FnMut()| {
        step();
        true
    };
    let pass = Pass { root: &root.path, now, max_age: MAX_AGE, busy: &busy, idle: &idle };
    sizes.pass(&pass, found)
}

#[test]
fn the_dir_of_a_conversation_with_no_event_for_the_max_age_goes() {
    let root = root();
    let old = scratch(&root.path, "2026-01-01-old-0001", 1);
    let new = scratch(&root.path, "2026-01-01-new-0002", 2);
    let known = HashMap::from([(conversation(1), now() - days(31)), (conversation(2), now())]);

    let report = pass_at(&ScratchSizes::default(), &root, now(), found(&root, &known));

    assert!(!old.exists());
    assert!(new.join("notes.md").exists());
    assert_eq!(report.collected, 1);
    assert!(report.freed >= 4096, "{report:?}");
    assert_eq!(names(&root.path), ["2026-01-01-new-0002"]);
}

#[test]
fn a_running_job_or_a_running_actor_keeps_the_dir() {
    let root = root();
    let job = scratch(&root.path, "job-0001", 1);
    let actor = scratch(&root.path, "actor-0002", 2);
    let old = now() - days(40);
    let known = HashMap::from([(conversation(1), old), (conversation(2), old)]);
    let busy = |id| id == conversation(1);
    let asked = Cell::new(Vec::new());
    let idle = |id, step: &mut dyn FnMut()| {
        let mut seen = asked.take();
        seen.push(id);
        asked.set(seen);
        if id == conversation(2) {
            return false;
        }
        step();
        true
    };
    let pass = Pass { root: &root.path, now: now(), max_age: MAX_AGE, busy: &busy, idle: &idle };

    let report = ScratchSizes::default().pass(&pass, found(&root, &known));

    assert!(job.join("notes.md").exists());
    assert!(actor.join("notes.md").exists());
    assert_eq!(report.collected, 0);
    assert_eq!(asked.take(), [conversation(2)], "a busy dir is never even tried");
}

#[test]
fn a_dir_with_attachments_keeps_them_and_its_marker_and_loses_the_rest() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-kept-0001", 1);
    attach(&dir);
    fs::create_dir_all(dir.join("build/out")).unwrap();
    fs::write(dir.join("build/out/big.bin"), vec![0_u8; 8192]).unwrap();
    let known = HashMap::from([(conversation(1), now() - days(31))]);
    let sizes = ScratchSizes::default();

    let report = pass_at(&sizes, &root, now(), found(&root, &known));

    assert_eq!(report.collected, 1);
    assert_eq!(names(&dir), [SCRATCH_MARKER, ATTACH_DIR]);
    assert_eq!(fs::read(dir.join(ATTACH_DIR).join("a1-report.txt")).unwrap(), b"attached");
    assert_eq!(names(&root.path), ["2026-01-01-kept-0001"], "the aside dir went");
    assert_eq!(report.walked, 1, "the dir that stays is measured again");
    // NOTE: the next turn finds the dir by its marker, as before.
    assert_eq!(marked_scratch_dirs(&root.path), [(dir.clone(), conversation(1))]);

    let again = pass_at(&sizes, &root, now(), found(&root, &known));
    assert_eq!(again, Report { total: report.total, ..Report::default() }, "nothing left to do");
    assert_eq!(names(&root.path), ["2026-01-01-kept-0001"], "no empty aside dir");
}

#[test]
fn the_dir_of_an_unknown_conversation_goes_whole_by_its_own_change_time() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-gone-0001", 1);
    attach(&dir);
    let sizes = ScratchSizes::default();

    let fresh = pass_at(&sizes, &root, now(), found(&root, &HashMap::new()));
    assert_eq!(fresh.collected, 0);
    assert!(dir.exists());

    let later = pass_at(&sizes, &root, now() + days(31), found(&root, &HashMap::new()));
    assert_eq!(later.collected, 1);
    assert!(!dir.exists(), "no history names its attachments");
}

#[test]
fn a_dir_with_no_marker_is_never_touched() {
    let root = root();
    let plain = root.path.join("explain");
    fs::create_dir(&plain).unwrap();
    fs::write(plain.join("file"), b"x").unwrap();

    let report =
        pass_at(&ScratchSizes::default(), &root, now() + days(400), found(&root, &HashMap::new()));

    assert_eq!(report, Report::default());
    assert!(plain.join("file").exists());
}

#[test]
fn a_link_inside_goes_as_a_link_and_its_target_stays() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-link-0001", 1);
    let outside = root.path.with_file_name("outside");
    fs::create_dir(&outside).unwrap();
    fs::write(outside.join("keep.txt"), b"keep").unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("to-outside")).unwrap();
    std::os::unix::fs::symlink(outside.join("keep.txt"), dir.join("to-file")).unwrap();
    let known = HashMap::from([(conversation(1), now() - days(31))]);

    let report = pass_at(&ScratchSizes::default(), &root, now(), found(&root, &known));

    assert_eq!(report.collected, 1);
    assert!(!dir.exists());
    assert_eq!(fs::read(outside.join("keep.txt")).unwrap(), b"keep");
}

#[test]
fn a_link_at_attachments_is_not_kept() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-link-0001", 1);
    let outside = root.path.with_file_name("outside");
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join(ATTACH_DIR)).unwrap();
    let known = HashMap::from([(conversation(1), now() - days(31))]);

    pass_at(&ScratchSizes::default(), &root, now(), found(&root, &known));

    assert!(!dir.exists(), "only a real attachments/ dir keeps its scratch dir");
    assert!(outside.exists());
}

/// The check and the move are one step under the lock of the actors; a turn that
/// starts right after it makes the dir again and loses no file to the delete.
#[test]
fn a_turn_that_starts_while_the_pass_removes_gets_a_fresh_dir_and_loses_no_file() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-race-0001", 1);
    let known = HashMap::from([(conversation(1), now() - days(31))]);
    let busy = |_| false;
    let idle = |_, step: &mut dyn FnMut()| {
        step();
        // The turn that waited for the lock: its scratch dir is new, with a new file.
        fs::create_dir(&dir).unwrap();
        fs::write(dir.join(SCRATCH_MARKER), format!("{}\n", conversation(1))).unwrap();
        fs::write(dir.join("new.txt"), b"new").unwrap();
        true
    };
    let pass = Pass { root: &root.path, now: now(), max_age: MAX_AGE, busy: &busy, idle: &idle };

    let report = ScratchSizes::default().pass(&pass, found(&root, &known));

    assert_eq!(report.collected, 1);
    assert_eq!(fs::read(dir.join("new.txt")).unwrap(), b"new");
    assert!(!dir.join("notes.md").exists());
    assert_eq!(names(&root.path), ["2026-01-01-race-0001"]);
}

#[test]
fn a_dir_that_an_earlier_pass_set_aside_goes() {
    let root = root();
    let left = root.path.join(format!("{ASIDE_PREFIX}1-0"));
    fs::create_dir_all(left.join("deep/er")).unwrap();
    fs::write(left.join(SCRATCH_MARKER), format!("{}\n", conversation(1))).unwrap();
    fs::write(left.join("deep/er/file"), vec![1_u8; 4096]).unwrap();

    let report = pass_at(&ScratchSizes::default(), &root, now(), found(&root, &HashMap::new()));

    assert!(!left.exists());
    assert!(report.freed >= 4096, "{report:?}");
    assert_eq!(report.walked, 0, "an aside dir is never measured");
}

/// The pass of a real efrd: the store gives the event times, and a conversation whose
/// actor runs keeps its dir.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn efrd_removes_the_dir_of_an_idle_conversation_and_keeps_one_whose_actor_runs() {
    let dirs = efr_test_support::TestDirs::new().unwrap();
    let clock = efr_test_support::TestClock::new();
    let deps = crate::testing::deps(&dirs, &clock);
    let daemon = crate::start(crate::Settings::default(), deps).await.unwrap();
    let state = daemon.state();
    // NOTE: the pass of the start ends first, and the test clock never wakes the next
    // one, so no other pass runs beside the ones of the test.
    while state.scratch.usage().is_none() {
        tokio::task::yield_now().await;
    }
    let created = || Event::ConversationCreated { origin: Origin::Shell, tty: None, route: None };
    let batch = Batch::new().event(conversation(1), created()).event(conversation(2), created());
    state.writer.append(batch).await.unwrap();
    let root = state.dirs.data().join(crate::state::SCRATCH_DIR);
    fs::create_dir_all(&root).unwrap();
    let idle = scratch(&root, "2026-01-01-idle-0001", 1);
    attach(&idle);
    let live = scratch(&root, "2026-01-01-live-0002", 2);
    fs::write(live.join("big.bin"), vec![3_u8; 1024 * 1024]).unwrap();
    let _actor = state.conversations.open(conversation(2));

    super::collect(&state, MAX_AGE).await;
    assert!(idle.join("notes.md").exists(), "a new conversation keeps its dir");
    let before = state.scratch.usage().unwrap();
    assert_eq!(before.dirs, 2);

    // NOTE: a max age of 0 in place of a clock that moves on.
    super::collect(&state, SignedDuration::ZERO).await;
    assert_eq!(names(&idle), [SCRATCH_MARKER, ATTACH_DIR]);
    assert!(live.join("notes.md").exists());
    let after = state.scratch.usage().unwrap();
    assert_eq!(after.dirs, 2, "the dir with attachments stays");
    assert!(after.total_bytes < before.total_bytes, "{after:?} {before:?}");
    let biggest = after.biggest.unwrap();
    assert_eq!(biggest.path, live);
    assert!(biggest.bytes >= 1024 * 1024, "{biggest:?}");
}

#[test]
fn the_use_names_the_count_the_sum_and_the_biggest_dir() {
    let root = root();
    let small = scratch(&root.path, "2026-01-01-small-0001", 1);
    let big = scratch(&root.path, "2026-01-01-big-0002", 2);
    fs::write(big.join("big.bin"), vec![4_u8; 256 * 1024]).unwrap();
    let known = HashMap::from([(conversation(1), now()), (conversation(2), now())]);
    let sizes = ScratchSizes::default();
    assert_eq!(sizes.usage(), None);

    let report = pass_at(&sizes, &root, now(), found(&root, &known));

    let usage = sizes.usage().unwrap();
    assert_eq!(usage.dirs, 2);
    assert_eq!(usage.total_bytes, report.total);
    let biggest = usage.biggest.unwrap();
    assert_eq!(biggest.path, big);
    let sum = |dir: &Path| efr_stdx::fs::tree_bytes(dir, efr_stdx::fs::Measure::DiskUse);
    assert_eq!(biggest.bytes, sum(&big));
    assert_eq!(usage.total_bytes, sum(&big) + sum(&small));

    fs::remove_dir_all(&big).unwrap();
    pass_at(&sizes, &root, now(), found(&root, &known));
    assert_eq!(sizes.usage().unwrap().dirs, 1, "a dir that went leaves the sizes");
}

#[test]
fn a_dir_is_walked_again_only_when_its_conversation_had_an_event_or_a_job_runs() {
    let root = root();
    let dir = scratch(&root.path, "2026-01-01-walk-0001", 1);
    let sizes = ScratchSizes::default();
    let at = now();
    let mut known = HashMap::from([(conversation(1), at)]);

    let first = pass_at(&sizes, &root, at, found(&root, &known));
    assert_eq!(first.walked, 1);
    assert!(first.total >= 4096, "{first:?}");

    fs::write(dir.join("more.bin"), vec![2_u8; 65536]).unwrap();
    let idle = pass_at(&sizes, &root, at, found(&root, &known));
    assert_eq!(idle.walked, 0);
    assert_eq!(idle.total, first.total, "the kept size");

    known.insert(conversation(1), at + SignedDuration::from_secs(1));
    let moved = pass_at(&sizes, &root, at, found(&root, &known));
    assert_eq!(moved.walked, 1);
    assert!(moved.total >= first.total + 65536, "{moved:?}");

    let busy = |_| true;
    let idle_step = |_, step: &mut dyn FnMut()| {
        step();
        true
    };
    let pass = Pass { root: &root.path, now: at, max_age: MAX_AGE, busy: &busy, idle: &idle_step };
    assert_eq!(sizes.pass(&pass, found(&root, &known)).walked, 1);
    assert_eq!(sizes.pass(&pass, found(&root, &known)).walked, 1, "a running job writes");
}
