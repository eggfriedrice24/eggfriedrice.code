//! The record of a turn's changed paths with no cap: a turn of more than 5000 paths
//! keeps them all in a blob, and undo, redo, a job's end and a stop of efrd read them
//! whole. A turn of an older efr with a cut record and no blob acts on the paths of its
//! line only, and names the rest as not covered.

use std::path::Path;
use std::time::Duration;

use efr_snapshot::{LeftOutReason, PlanAction, Snapshots, UndoPlan};
use efr_stdx::time::Clock as _;
use pretty_assertions::assert_eq;

use crate::support::{
    World, conversation, git, limits, meta_of, refs, root, store, turn, turn_ref, write,
};
use crate::undo::{one_call_turn, plan, undo_id};

/// More paths than one commit's line names.
const MANY: usize = 6000;

/// Writes the `MANY` files `many/<n>.txt` with `text`.
fn write_many(dir: &Path, text: &str) {
    for n in 0..MANY {
        write(&dir.join(format!("many/{n:05}.txt")), text);
    }
}

/// Applies `plan` with `snapshots` as [`crate::undo::apply`] does, but writes `text`
/// into each file that the plan writes, with no read of its blob: the plans of these
/// tests write one text, and a git run per path would make them slow.
async fn apply_text(snapshots: &Snapshots, plan: &UndoPlan, text: &str) {
    snapshots.capture_before_undo(plan, limits()).await.unwrap();
    for root in &plan.roots {
        for entry in root.entries.iter().filter(|entry| entry.acts()) {
            let path = root.root.join(&entry.path);
            match entry.action {
                PlanAction::Write { .. } => write(&path, text),
                PlanAction::Delete => std::fs::remove_file(&path).unwrap(),
                _ => unreachable!("no link in these tests"),
            }
        }
    }
    snapshots.finish_undo(plan, limits()).await.unwrap();
}

/// The paths of the plan's entries that act, and of those that do not.
fn acting(plan: &UndoPlan) -> (Vec<&str>, Vec<&str>) {
    let entries = plan.roots.iter().flat_map(|root| &root.entries);
    let (acts, rest): (Vec<_>, Vec<_>) = entries.partition(|entry| entry.acts());
    (paths(&acts), paths(&rest))
}

/// The paths of `entries`.
fn paths<'a>(entries: &[&'a efr_snapshot::PlanEntry]) -> Vec<&'a str> {
    entries.iter().map(|entry| entry.path.as_str()).collect()
}

#[tokio::test]
async fn undo_and_redo_of_a_turn_of_6000_paths_act_on_each_and_on_no_other() {
    let world = World::new();
    let dir = world.dir("p");
    write_many(&dir, "old\n");
    let first =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write_many(&dir, "new\n");
    world.snapshots.after_call(first, limits()).await;
    write(&dir.join("theirs.txt"), "another program's\n");
    let second =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(second, limits()).await;
    world.snapshots.turn_end(turn(1), limits()).await;
    let names = refs(&world.only_store(), &world.home()).await;
    assert!(names.contains(&turn_ref(1, "touched")), "the blob has its ref: {names:?}");
    let post = meta_of(&world.only_store(), &world.home(), &turn_ref(1, "post")).await;
    assert_eq!(post["touched"].as_array().unwrap().len(), 5000, "the line keeps its cap");
    assert_eq!(post["touched_more"], true);

    let undo = plan(&world, 1, false, 1).await;
    let (acts, rest) = acting(&undo);
    assert_eq!(acts.len(), MANY);
    assert_eq!(rest, ["theirs.txt"]);
    apply_text(&world.snapshots, &undo, "old\n").await;
    assert_eq!(std::fs::read_to_string(dir.join("many/05999.txt")).unwrap(), "old\n");
    assert_eq!(std::fs::read_to_string(dir.join("theirs.txt")).unwrap(), "another program's\n");

    let redo = world.snapshots.plan_redo(conversation(1), &[], false, limits()).await.unwrap();
    let (acts, rest) = acting(&redo);
    assert_eq!((acts.len(), rest.len()), (MANY, 0));
    apply_text(&world.snapshots, &redo, "new\n").await;
    assert_eq!(std::fs::read_to_string(dir.join("many/05999.txt")).unwrap(), "new\n");
}

#[tokio::test]
async fn a_job_that_joins_an_ended_turn_of_6000_paths_keeps_them_all() {
    let world = World::new();
    let dir = world.dir("p");
    write_many(&dir, "old\n");
    let since = world.clock.now();
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write_many(&dir, "new\n");
    world.snapshots.after_call(call.runs_on(true), limits()).await;
    let job =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.turn_end(turn(1), limits()).await;
    world.clock.advance(Duration::from_secs(30));
    write(&dir.join("job.txt"), "by the job\n");
    world.snapshots.after_job(job, 1, since, limits()).await.unwrap();

    let forced = plan(&world, 1, true, 1).await;
    let (acts, _) = acting(&forced);
    assert_eq!(acts.len(), MANY + 1, "the turn's 6000 paths and the job's");
}

#[tokio::test]
async fn a_stop_in_a_turn_of_6000_paths_keeps_each_path_of_the_calls_that_ended() {
    let world = World::new();
    let dir = world.dir("p");
    write_many(&dir, "old\n");
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write_many(&dir, "new\n");
    world.snapshots.after_call(call, limits()).await;
    // efrd stops before the turn's end: the store has `pre` and `last` only.
    let restarted = store(world.base.path(), &world.clock);

    let forced = restarted
        .plan_undo(conversation(1), turn(1), &[], true, &undo_id(1), limits())
        .await
        .unwrap();
    let (acts, rest) = acting(&forced);
    assert_eq!((acts.len(), rest.len()), (MANY, 0));
    apply_text(&restarted, &forced, "old\n").await;
    assert_eq!(std::fs::read_to_string(dir.join("many/05999.txt")).unwrap(), "old\n");
}

#[tokio::test]
async fn the_collector_removes_the_record_refs_with_their_turn_and_its_undo() {
    let world = World::new();
    let dir = world.dir("p");
    write_many(&dir, "old\n");
    one_call_turn(&world, 1, 1, &dir, || write_many(&dir, "new\n")).await;
    apply_text(&world.snapshots, &plan(&world, 1, false, 1).await, "old\n").await;
    let records = |all: Vec<String>| -> Vec<String> {
        all.into_iter().filter(|name| name.ends_with("/touched")).collect()
    };
    let (git_dir, home) = (world.only_store(), world.home());
    assert_eq!(records(refs(&git_dir, &home).await).len(), 2, "of the turn and of its undo");
    for n in 2..=3 {
        one_call_turn(&world, 1, n, &dir, || write(&dir.join("a.txt"), &format!("{n}\n"))).await;
    }

    world.snapshots.gc(2, Duration::from_secs(30 * 24 * 3600)).await;
    assert_eq!(records(refs(&git_dir, &home).await), Vec::<String>::new());
}

/// Makes the `post` of turn `n` look as an older efr wrote it: the line keeps its cut
/// record, and no blob or ref holds the rest.
async fn as_an_older_turn(world: &World, n: u128) {
    let (git_dir, home) = (world.only_store(), world.home());
    let env = [("GIT_DIR", git_dir.as_path())];
    let post = turn_ref(n, "post");
    let mut meta = meta_of(&git_dir, &home, &post).await;
    meta.as_object_mut().unwrap().remove("touched_blob");
    let tree = git(&home, &home, &env, &["rev-parse", &format!("{post}^{{tree}}")]).await;
    let parent = git(&home, &home, &env, &["rev-parse", &format!("{post}^")]).await;
    let line = format!("efr-meta: {meta}");
    let commit = git(
        &home,
        &home,
        &env,
        &["commit-tree", tree.trim(), "-p", parent.trim(), "-m", "efr turn t post", "-m", &line],
    )
    .await;
    git(&home, &home, &env, &["update-ref", &post, commit.trim()]).await;
    git(&home, &home, &env, &["update-ref", "-d", &turn_ref(n, "touched")]).await;
}

#[tokio::test]
async fn an_older_turn_with_a_cut_record_acts_on_the_paths_of_its_line() {
    let world = World::new();
    let dir = world.dir("p");
    write_many(&dir, "old\n");
    one_call_turn(&world, 1, 1, &dir, || write_many(&dir, "new\n")).await;
    as_an_older_turn(&world, 1).await;

    let undo = plan(&world, 1, false, 1).await;
    assert!(undo.roots[0].touched_more, "the record is cut");
    let (acts, rest) = acting(&undo);
    assert_eq!((acts.len(), rest.len()), (5000, MANY - 5000));
    let beyond = undo.roots[0].entries.iter().find(|entry| entry.path == "many/05999.txt");
    let not_covered = PlanAction::NotCovered(LeftOutReason::RecordCut);
    assert_eq!(beyond.unwrap().action, not_covered, "the cut record cannot tell");
    let forced = plan(&world, 1, true, 2).await;
    assert_eq!(acting(&forced).0.len(), 5000, "force acts on no path outside the record");
}
