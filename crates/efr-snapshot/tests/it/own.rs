//! The one rule of the changes row, `efr diff` and `efr undo`: a file is the turn's when
//! the turn's record names it. A file that another program changed between two calls
//! or after the last one is in no row, no patch and no undo, also with `force`, and the
//! end of the turn counts it; each fixture checks that the row and `efr diff` list the
//! same changes. A file of the record that another program changed too in the turn
//! (a mixed path), or that only a job changed, needs `force`.

use std::time::Duration;

use efr_protocol::{ChangeKind, OtherFiles, UndoReason};
use efr_snapshot::{PlanAction, TurnEnd, UndoPlan};
use efr_stdx::time::Clock as _;
use pretty_assertions::assert_eq;

use crate::support::{World, conversation, limits, root, turn, write};
use crate::undo::{apply, plan};

/// The paths of the changes row of turn `n`, after a check that `efr diff` lists the
/// same changes.
async fn row(world: &World, n: u128, end: &TurnEnd) -> Vec<String> {
    let diff = world.snapshots.turn_diff(conversation(1), Some(turn(n)), false, 100).await;
    let diff = diff.unwrap().unwrap();
    assert_eq!(end.changes.clone().unwrap_or_default(), diff.changes, "efr diff lists the row");
    diff.changes.files.iter().map(|file| file.path.clone()).collect()
}

/// The paths of the entries of the changes row that only a forced undo reverts, after a
/// check that their count is that of the list.
fn forced_row(end: &TurnEnd) -> Vec<String> {
    let forced = end.forced.clone().unwrap_or_default();
    let paths: Vec<String> = forced.files.iter().map(|file| file.path.clone()).collect();
    assert_eq!(forced.count(), paths.len() as u64, "{forced:?}");
    paths
}

/// The action of the plan's entry for `path`.
fn action(plan: &UndoPlan, path: &str) -> PlanAction {
    let entries = plan.roots.iter().flat_map(|root| &root.entries);
    let found = entries.into_iter().find(|entry| entry.path == path);
    found.unwrap_or_else(|| panic!("no entry for {path}: {plan:#?}")).action.clone()
}

/// The paths of the plan's entries that no call of the turn changed: the rows of the
/// files of another program in the undo preview.
fn skipped(plan: &UndoPlan) -> Vec<&str> {
    let entries = plan.roots.iter().flat_map(|root| &root.entries);
    let outside = PlanAction::Skip(UndoReason::OutsideTurnCalls);
    let theirs = entries.filter(|entry| entry.action == outside && entry.forced.is_none());
    theirs.map(|entry| entry.path.as_str()).collect()
}

/// What `force` would override for the entry of `path`: `Some` when `force` acts on it.
fn forced(plan: &UndoPlan, path: &str) -> Option<UndoReason> {
    let entries = plan.roots.iter().flat_map(|root| &root.entries);
    entries.into_iter().find(|entry| entry.path == path).and_then(|entry| entry.forced)
}

/// One call of turn `n` in `dir` that runs `call`; with `runs_on`, the call's command
/// goes on after it, so the root's record is not complete.
async fn call(world: &World, n: u128, dir: &std::path::Path, runs_on: bool, call: impl FnOnce()) {
    let before =
        world.snapshots.before_call(conversation(1), turn(n), vec![root(dir)], limits()).await;
    call();
    world.snapshots.after_call(before.runs_on(runs_on), limits()).await;
}

#[tokio::test]
async fn files_that_appear_between_two_calls_are_in_no_row_no_patch_and_no_undo() {
    for runs_on in [false, true] {
        let world = World::new();
        let dir = world.dir("p");
        write(&dir.join(".gitignore"), "*.log\n");
        write(&dir.join("a.txt"), "old\n");
        call(&world, 1, &dir, false, || write(&dir.join("a.txt"), "new\n")).await;
        write(&dir.join("theirs.txt"), "another program's\n");
        write(&dir.join("new.log"), "an ignored file\n");
        call(&world, 1, &dir, runs_on, || {}).await;
        let end = world.snapshots.turn_end(turn(1), limits()).await;
        assert_eq!(end.kept, !runs_on, "{end:?}");

        assert_eq!(row(&world, 1, &end).await, ["a.txt"], "runs on: {runs_on}");
        let diff = world.snapshots.turn_diff(conversation(1), None, true, 100).await;
        let patch = diff.unwrap().unwrap().diff.unwrap();
        assert!(!patch.contains("theirs.txt") && !patch.contains("new.log"), "{patch}");
        for (force, n) in [(false, 1), (true, 2)] {
            let undo = plan(&world, 1, force, n).await;
            let outside = PlanAction::Skip(UndoReason::OutsideTurnCalls);
            assert_eq!(action(&undo, "theirs.txt"), outside, "force: {force}");
            assert_eq!(skipped(&undo), ["theirs.txt"], "no row for the ignored file");
            assert_eq!(forced(&undo, "theirs.txt"), None, "force never acts on it");
        }
        apply(&world, &plan(&world, 1, false, 3).await).await;
        assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "old\n");
        assert!(dir.join("theirs.txt").exists() && dir.join("new.log").exists());
    }
}

#[tokio::test]
async fn a_file_that_another_program_changed_after_the_turn_needs_force_and_goes_to_the_trash() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join("a.txt"), "old\n");
    call(&world, 1, &dir, false, || write(&dir.join("a.txt"), "by the call\n")).await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    assert_eq!(row(&world, 1, &end).await, ["a.txt"]);
    write(&dir.join("a.txt"), "by another program\n");

    let undo = plan(&world, 1, false, 1).await;
    assert_eq!(action(&undo, "a.txt"), PlanAction::Skip(UndoReason::ChangedAfterTurn));
    let trash = apply(&world, &plan(&world, 1, true, 2).await).await;
    assert_eq!(std::fs::read_to_string(dir.join("a.txt")).unwrap(), "old\n");
    assert_eq!(trash, [("a.txt".to_owned(), b"by another program\n".to_vec())]);
}

#[tokio::test]
async fn a_delete_of_the_turn_never_pairs_with_a_file_of_another_program() {
    let world = World::new();
    let dir = world.dir("p");
    let text = "one\ntwo\nthree\nfour\nfive\n";
    write(&dir.join("a.txt"), text);
    call(&world, 1, &dir, false, || std::fs::remove_file(dir.join("a.txt")).unwrap()).await;
    write(&dir.join("copy.txt"), text);
    let end = world.snapshots.turn_end(turn(1), limits()).await;

    assert_eq!(row(&world, 1, &end).await, ["a.txt"]);
    let files = end.changes.unwrap().files;
    assert_eq!((files[0].kind, files[0].from.as_deref()), (ChangeKind::Deleted, None));
    let undo = plan(&world, 1, false, 1).await;
    assert!(matches!(action(&undo, "a.txt"), PlanAction::Write { .. }));
    assert_eq!(action(&undo, "copy.txt"), PlanAction::Skip(UndoReason::OutsideTurnCalls));
}

#[tokio::test]
async fn a_file_that_another_program_writes_while_a_call_runs_is_the_calls_and_its_bytes_go_to_the_trash()
 {
    // NOTE: limit L1: a snapshot cannot tell who wrote a file in the window of a call.
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join("a.txt"), "old\n");
    call(&world, 1, &dir, false, || {
        write(&dir.join("a.txt"), "by the call\n");
        write(&dir.join("shot.png"), "another program's\n");
    })
    .await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    assert_eq!(row(&world, 1, &end).await, ["a.txt", "shot.png"]);

    let undo = plan(&world, 1, false, 1).await;
    assert_eq!(action(&undo, "shot.png"), PlanAction::Delete, "the preview lists it");
    let trash = apply(&world, &undo).await;
    assert!(!dir.join("shot.png").exists());
    assert!(trash.contains(&("shot.png".to_owned(), b"another program's\n".to_vec())), "{trash:?}");
}

#[tokio::test]
async fn the_end_counts_the_files_of_another_program_but_no_ignored_file_and_no_incomplete_root() {
    for runs_on in [false, true] {
        let world = World::new();
        let dir = world.dir("p");
        write(&dir.join(".gitignore"), "*.log\n");
        write(&dir.join("a.txt"), "old\n");
        write(&dir.join("c.txt"), "one\ntwo\nthree\nfour\n");
        call(&world, 1, &dir, false, || {
            write(&dir.join("a.txt"), "new\n");
            // NOTE: a new ignored file of a shell call is not the turn's (D19), and it
            // is no file of another program either.
            write(&dir.join("fresh.log"), "a log\n");
        })
        .await;
        write(&dir.join("theirs.txt"), "another program's\n");
        write(&dir.join("b/shot.png"), "another program's\n");
        std::fs::rename(dir.join("c.txt"), dir.join("d.txt")).unwrap();
        call(&world, 1, &dir, runs_on, || {}).await;
        let end = world.snapshots.turn_end(turn(1), limits()).await;

        assert_eq!(row(&world, 1, &end).await, ["a.txt"]);
        let others: Vec<&OtherFiles> = end.other_files.iter().map(|(_, others)| others).collect();
        if runs_on {
            assert_eq!(others, Vec::<&OtherFiles>::new(), "the file can be the call's");
        } else {
            let first = "b/shot.png".to_owned();
            assert_eq!(others, [&OtherFiles { files: 3, first }], "a rename counts once");
        }
    }
}

/// M1: the ignored files that another program writes in a turn, such as the `gen/` of a
/// build watcher, are in neither the muted row nor the undo preview, so the preview
/// lists the files that the muted row counts.
#[tokio::test]
async fn ignored_files_of_another_program_are_in_neither_the_muted_row_nor_the_preview() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join(".gitignore"), "gen/\n");
    write(&dir.join("a.txt"), "old\n");
    call(&world, 1, &dir, false, || write(&dir.join("a.txt"), "new\n")).await;
    for n in 0..3 {
        write(&dir.join(format!("gen/out{n}.js")), "built\n");
    }
    write(&dir.join("theirs.txt"), "another program's\n");
    call(&world, 1, &dir, false, || {}).await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;

    let others: Vec<&OtherFiles> = end.other_files.iter().map(|(_, others)| others).collect();
    assert_eq!(others, [&OtherFiles { files: 1, first: "theirs.txt".to_owned() }]);
    for (force, n) in [(false, 1), (true, 2)] {
        let undo = plan(&world, 1, force, n).await;
        assert_eq!(skipped(&undo), ["theirs.txt"], "force: {force}: {undo:#?}");
    }
}

/// The text of `name` in `dir`.
fn read(dir: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap()
}

#[tokio::test]
async fn a_file_that_a_call_and_another_program_both_changed_needs_force_and_goes_to_the_trash() {
    let world = World::new();
    let dir = world.dir("p");
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        write(&dir.join(name), "old\n");
    }
    call(&world, 1, &dir, false, || {
        for name in ["a.txt", "c.txt", "d.txt"] {
            write(&dir.join(name), "by the call\n");
        }
    })
    .await;
    // NOTE: between two calls: a file of the record, and one that the next call changes.
    write(&dir.join("a.txt"), "by another program\n");
    write(&dir.join("b.txt"), "by another program\n");
    call(&world, 1, &dir, false, || write(&dir.join("b.txt"), "by the call\n")).await;
    // NOTE: after the last call.
    write(&dir.join("c.txt"), "by another program\n");
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    assert_eq!(row(&world, 1, &end).await, ["a.txt", "b.txt", "c.txt", "d.txt"]);
    assert_eq!(forced_row(&end), ["a.txt", "b.txt", "c.txt"], "the entries that need force");

    let undo = plan(&world, 1, false, 1).await;
    for name in ["a.txt", "b.txt", "c.txt"] {
        assert_eq!(action(&undo, name), PlanAction::Skip(UndoReason::OutsideTurnCalls), "{name}");
        assert!(forced(&undo, name).is_some(), "force acts on {name}");
    }
    assert!(matches!(action(&undo, "d.txt"), PlanAction::Write { .. }), "the call's alone");
    let trash = apply(&world, &plan(&world, 1, true, 2).await).await;
    for name in ["a.txt", "b.txt", "c.txt", "d.txt"] {
        assert_eq!(read(&dir, name), "old\n", "{name}");
    }
    for name in ["a.txt", "c.txt"] {
        let kept = (name.to_owned(), b"by another program\n".to_vec());
        assert!(trash.contains(&kept), "{name}: {trash:?}");
    }
}

/// D22: the entries that only a forced undo reverts count as the changes row does: a
/// mixed path that is back at its old content is no entry, and a renamed file whose old
/// path another program changed is one entry.
#[tokio::test]
async fn the_entries_that_need_force_count_as_the_changes_row_does() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join("a.txt"), "old\n");
    write(&dir.join("c.txt"), "one\ntwo\nthree\nfour\nfive\n");
    write(&dir.join("e.txt"), "old\n");
    call(&world, 1, &dir, false, || {
        write(&dir.join("a.txt"), "by the call\n");
        write(&dir.join("e.txt"), "by the call\n");
    })
    .await;
    // NOTE: another program puts `a.txt` back and edits `c.txt`, which the next call
    // renames.
    write(&dir.join("a.txt"), "old\n");
    write(&dir.join("c.txt"), "one\ntwo\nthree\nfour\nFIVE\n");
    call(&world, 1, &dir, false, || std::fs::rename(dir.join("c.txt"), dir.join("d.txt")).unwrap())
        .await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;

    assert_eq!(row(&world, 1, &end).await, ["d.txt", "e.txt"]);
    assert_eq!(forced_row(&end), ["d.txt"]);
    let renamed = &end.forced.as_ref().unwrap().files[0];
    assert_eq!((renamed.kind, renamed.from.as_deref()), (ChangeKind::Renamed, Some("c.txt")));
    let undo = plan(&world, 1, false, 1).await;
    assert!(forced(&undo, "c.txt").is_some(), "the old path of the rename needs force");
    assert!(forced(&undo, "e.txt").is_none(), "{undo:#?}");
}

#[tokio::test]
async fn a_call_with_no_compare_after_it_and_a_file_tool_mix_no_path() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join(".gitignore"), ".env\n");
    write(&dir.join("a.txt"), "old\n");
    // NOTE: an interrupted call: its tree goes to the end of the turn.
    let before =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write(&dir.join("interrupted.txt"), "by the call\n");
    drop(before);
    call(&world, 1, &dir, false, || write(&dir.join("a.txt"), "by the call\n")).await;
    // NOTE: a file tool writes a tracked file and a new ignored one.
    let written = vec![dir.join("tool.txt"), dir.join(".env")];
    for target in &written {
        world
            .snapshots
            .before_write(conversation(1), turn(1), vec![root(&dir)], target, limits())
            .await;
    }
    write(&dir.join("tool.txt"), "by the tool\n");
    write(&dir.join(".env"), "KEY=1\n");
    world.snapshots.after_write(turn(1), written, limits()).await;
    call(&world, 1, &dir, false, || {}).await;
    world.snapshots.turn_end(turn(1), limits()).await;

    let undo = plan(&world, 1, false, 1).await;
    assert!(matches!(action(&undo, "a.txt"), PlanAction::Write { .. }), "{undo:#?}");
    for name in ["interrupted.txt", "tool.txt", ".env"] {
        assert_eq!(action(&undo, name), PlanAction::Delete, "{name}");
    }
}

/// One write of a file tool of turn 1 in `dir`: `name` gets `text`.
async fn file_tool(world: &World, dir: &std::path::Path, name: &str, text: &str) {
    let target = dir.join(name);
    world
        .snapshots
        .before_write(conversation(1), turn(1), vec![root(dir)], &target, limits())
        .await;
    write(&target, text);
    world.snapshots.after_write(turn(1), vec![dir.join(name)], limits()).await;
}

/// Smoke F4 of r017 slice 2 (LN8-Ends 2 B): in a turn of file tools alone, another
/// program writes a file and then the tool writes it. The path is mixed, so a plain undo
/// keeps the line of the other program; the file of the tool alone is the turn's.
#[tokio::test]
async fn a_file_that_another_program_writes_before_a_file_tool_needs_force() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join("a.txt"), "old\n");
    write(&dir.join("notes.txt"), "old\n");
    file_tool(&world, &dir, "a.txt", "by the tool\n").await;
    write(&dir.join("notes.txt"), "old\nby another program\n");
    file_tool(&world, &dir, "notes.txt", "old\nby another program\nby the tool\n").await;
    // NOTE: a file that is in no tree of the turn yet: the check of the one path cannot
    // tell, so a snapshot of the changes does.
    write(&dir.join("new.txt"), "by another program\n");
    file_tool(&world, &dir, "new.txt", "by the tool\n").await;
    // NOTE: a file that the tool wrote before and writes again, with no other write.
    file_tool(&world, &dir, "a.txt", "by the tool again\n").await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;

    assert_eq!(row(&world, 1, &end).await, ["a.txt", "new.txt", "notes.txt"]);
    assert_eq!(forced_row(&end), ["new.txt", "notes.txt"], "the entries that need force");
    let undo = plan(&world, 1, false, 1).await;
    for path in ["notes.txt", "new.txt"] {
        assert_eq!(action(&undo, path), PlanAction::Skip(UndoReason::OutsideTurnCalls), "{path}");
        assert!(forced(&undo, path).is_some(), "force acts on {path}");
    }
    assert!(matches!(action(&undo, "a.txt"), PlanAction::Write { .. }), "the tool's alone");
}

#[tokio::test]
async fn a_file_that_only_a_job_of_the_turn_changed_needs_force() {
    let world = World::new();
    let dir = world.dir("p");
    write(&dir.join("a.txt"), "old\n");
    let since = world.clock.now();
    let start =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(start.runs_on(true), limits()).await;
    let job =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    call(&world, 1, &dir, false, || write(&dir.join("a.txt"), "by the call\n")).await;
    world.clock.advance(Duration::from_secs(30));
    write(&dir.join("job.txt"), "by the job\n");
    world.snapshots.after_job(job, 1, since, limits()).await.unwrap();
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    assert_eq!(row(&world, 1, &end).await, ["a.txt", "job.txt"]);
    assert_eq!(forced_row(&end), ["job.txt"], "a path that only a job changed needs force");

    let undo = plan(&world, 1, false, 1).await;
    assert!(matches!(action(&undo, "a.txt"), PlanAction::Write { .. }), "{undo:#?}");
    assert_eq!(action(&undo, "job.txt"), PlanAction::Skip(UndoReason::OutsideTurnCalls));
    assert_eq!(forced(&undo, "job.txt"), Some(UndoReason::OutsideTurnCalls), "force acts on it");
    apply(&world, &plan(&world, 1, true, 2).await).await;
    assert!(!dir.join("job.txt").exists());
}

/// A file that a job and a call of the turn both changed needs `force` in either order:
/// the window of the call (or of the end of the turn) sees the job's change as one of
/// another program.
#[tokio::test]
async fn a_file_that_a_job_and_a_call_both_changed_needs_force_in_either_order() {
    for job_first in [true, false] {
        let world = World::new();
        let dir = world.dir("p");
        write(&dir.join("a.txt"), "old\n");
        let since = world.clock.now();
        let start =
            world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
        world.snapshots.after_call(start.runs_on(true), limits()).await;
        let job =
            world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
        let by_call = || write(&dir.join("a.txt"), "by the call\n");
        if !job_first {
            call(&world, 1, &dir, false, by_call).await;
        }
        world.clock.advance(Duration::from_secs(30));
        write(&dir.join("a.txt"), "by the job\n");
        world.snapshots.after_job(job, 1, since, limits()).await.unwrap();
        if job_first {
            call(&world, 1, &dir, false, by_call).await;
        }
        world.snapshots.turn_end(turn(1), limits()).await;

        let undo = plan(&world, 1, false, 1).await;
        let skip = PlanAction::Skip(UndoReason::OutsideTurnCalls);
        assert_eq!(action(&undo, "a.txt"), skip, "job first: {job_first}");
        assert!(forced(&undo, "a.txt").is_some(), "job first: {job_first}");
    }
}
