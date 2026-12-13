//! The one rule of the changes row, `efr diff` and `efr undo`: a file is the turn's when
//! the turn's record names it. A file that another program changed between two calls
//! or after the last one is in no row, no patch and no undo, also with `force`, and the
//! end of the turn counts it; each fixture checks that the row and `efr diff` list the
//! same changes.

use efr_protocol::{ChangeKind, OtherFiles, UndoReason};
use efr_snapshot::{PlanAction, TurnEnd, UndoPlan};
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

/// The action of the plan's entry for `path`.
fn action(plan: &UndoPlan, path: &str) -> PlanAction {
    let entries = plan.roots.iter().flat_map(|root| &root.entries);
    let found = entries.into_iter().find(|entry| entry.path == path);
    found.unwrap_or_else(|| panic!("no entry for {path}: {plan:#?}")).action.clone()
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
            assert_eq!(action(&undo, "new.log"), outside, "force: {force}");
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
