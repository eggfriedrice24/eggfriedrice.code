//! What the snapshots of a call prove (`after_call_state`): a clean call is complete;
//! a root that is too large or that fails, a left-out path that changed, a nested
//! repository and a `.git` that efr does not trust prove nothing; each git action that
//! changes `HEAD`, a ref, a reflog, the config or the index changes the stamp, and the
//! git commands that only read do not. Every repository is a throwaway one in a temp
//! dir.

use std::fs;
use std::path::{Path, PathBuf};

use efr_snapshot::{CallState, GitDirs, Limits, Root};
use pretty_assertions::assert_eq;

use crate::support::{World, conversation, git, git_root, limits, project, root, turn, write};

/// The state of one call in `root` that runs `call` between its two snapshots, with
/// `limits`.
async fn state_of(
    world: &World,
    root: Root,
    limits: Limits,
    call: impl AsyncFnOnce(),
) -> CallState {
    let before = world.snapshots.before_call(conversation(1), turn(1), vec![root], limits).await;
    call().await;
    world.snapshots.after_call_state(before, limits).await.state
}

/// The state of a call in the git project `dir` that runs the git commands `call`.
async fn git_state(world: &World, dir: &Path, call: &[&[&str]]) -> CallState {
    let home = world.home();
    state_of(world, git_root(dir), limits(), async || {
        for args in call {
            git(dir, &home, &[], args).await;
        }
    })
    .await
}

#[tokio::test]
async fn a_call_that_changes_nothing_is_complete() {
    let world = World::new();
    let dir = world.dir("plain");
    write(&dir.join("a.txt"), "a\n");
    assert_eq!(state_of(&world, root(&dir), limits(), async || {}).await, CallState::Complete);
    let dir = project(&world, "repo").await;
    assert_eq!(git_state(&world, &dir, &[]).await, CallState::Complete);
}

#[tokio::test]
async fn a_root_over_max_files_is_too_large() {
    let world = World::new();
    let dir = world.dir("big");
    for n in 0..5 {
        write(&dir.join(format!("f{n}.txt")), "x\n");
    }
    let few = Limits { max_files: 3, ..limits() };
    assert_eq!(state_of(&world, root(&dir), few, async || {}).await, CallState::TooLarge);
}

#[tokio::test]
async fn a_root_whose_snapshot_fails_is_failed() {
    let world = World::new();
    let script = world.base.path().join("git-fails");
    let world = world.with_git_script(&script, "#!/bin/sh\nexit 1\n");
    let dir = world.dir("plain");
    write(&dir.join("a.txt"), "a\n");
    assert_eq!(state_of(&world, root(&dir), limits(), async || {}).await, CallState::Failed);
}

#[tokio::test]
async fn a_new_file_over_the_size_limit_is_incomplete() {
    let world = World::new();
    let dir = world.dir("plain");
    write(&dir.join("a.txt"), "a\n");
    let state = state_of(&world, root(&dir), limits(), async || {
        write(&dir.join("large.bin"), &"x".repeat(4096));
    })
    .await;
    assert_eq!(state, CallState::Incomplete);
}

#[tokio::test]
async fn a_large_file_that_did_not_change_stays_complete_and_one_that_changed_does_not() {
    let world = World::new();
    let dir = world.dir("plain");
    write(&dir.join("large.bin"), &"x".repeat(4096));
    assert_eq!(state_of(&world, root(&dir), limits(), async || {}).await, CallState::Complete);
    let grown = state_of(&world, root(&dir), limits(), async || {
        write(&dir.join("large.bin"), &"y".repeat(8192));
    })
    .await;
    assert_eq!(grown, CallState::Incomplete);
    let gone = state_of(&world, root(&dir), limits(), async || {
        fs::remove_file(dir.join("large.bin")).unwrap();
    })
    .await;
    assert_eq!(gone, CallState::Incomplete);
}

#[tokio::test]
async fn a_nested_repository_is_incomplete() {
    let world = World::new();
    let upstream = project(&world, "upstream").await;
    let dir = project(&world, "repo").await;
    let clone: &[&str] = &["clone", "-q", upstream.to_str().unwrap(), "vendor/upstream"];
    assert_eq!(git_state(&world, &dir, &[clone]).await, CallState::Incomplete);
    // NOTE: it stays there, so the next call proves nothing either.
    assert_eq!(git_state(&world, &dir, &[]).await, CallState::Incomplete);
}

#[tokio::test]
async fn a_dot_git_that_efr_does_not_trust_is_incomplete() {
    let world = World::new();
    let dir = project(&world, "repo").await;
    assert_eq!(state_of(&world, root(&dir), limits(), async || {}).await, CallState::Incomplete);
}

#[tokio::test]
async fn git_commands_that_only_read_keep_the_stamp() {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "repo").await;
    git(&dir, &home, &[], &["branch", "other"]).await;
    // NOTE: a file with a new mtime and the same bytes makes `git status` write the
    // index again with new stat data: the stamp reads the entries, not the file.
    let index = dir.join(".git/index");
    let old = fs::metadata(&index).unwrap().modified().unwrap();
    let long_ago = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
    let file = fs::File::options().write(true).open(dir.join("a.txt")).unwrap();
    file.set_modified(long_ago).unwrap();
    let state = git_state(
        &world,
        &dir,
        &[&["status"], &["log", "--oneline"], &["diff"], &["branch", "--list"], &["show", "-s"]],
    )
    .await;
    assert_eq!(state, CallState::Complete);
    assert_ne!(fs::metadata(&index).unwrap().modified().unwrap(), old, "git status wrote no index");
}

/// The state of a call in a fresh project that runs `setup` before its first snapshot
/// and `call` between its two snapshots.
async fn action(setup: &[&[&str]], call: &[&[&str]]) -> CallState {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "repo").await;
    for args in setup {
        git(&dir, &home, &[], args).await;
    }
    git_state(&world, &dir, call).await
}

#[tokio::test]
async fn a_commit_changes_the_stamp() {
    let state = action(&[], &[&["commit", "-q", "--allow-empty", "-m", "x"]]).await;
    assert_eq!(state, CallState::GitChanged);
}

#[tokio::test]
async fn a_new_branch_changes_the_stamp() {
    assert_eq!(action(&[], &[&["branch", "new"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_deleted_branch_changes_the_stamp() {
    let state = action(&[&["branch", "old"]], &[&["branch", "-q", "-D", "old"]]).await;
    assert_eq!(state, CallState::GitChanged);
}

#[tokio::test]
async fn a_deleted_packed_branch_changes_the_stamp() {
    let setup: &[&[&str]] = &[&["branch", "old"], &["pack-refs", "--all"]];
    assert_eq!(action(setup, &[&["branch", "-q", "-D", "old"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_tag_changes_the_stamp() {
    assert_eq!(action(&[], &[&["tag", "v1"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_checkout_changes_the_stamp() {
    let state = action(&[&["branch", "other"]], &[&["checkout", "-q", "other"]]).await;
    assert_eq!(state, CallState::GitChanged);
}

#[tokio::test]
async fn a_reset_changes_the_stamp() {
    let setup: &[&[&str]] = &[&["commit", "-q", "--allow-empty", "-m", "two"]];
    let state = action(setup, &[&["reset", "-q", "--soft", "HEAD~1"]]).await;
    assert_eq!(state, CallState::GitChanged);
}

#[tokio::test]
async fn a_config_change_changes_the_stamp() {
    assert_eq!(action(&[], &[&["config", "core.hooksPath", "x"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn git_add_changes_the_stamp() {
    let world = World::new();
    let dir = project(&world, "repo").await;
    write(&dir.join("b.txt"), "b\n");
    assert_eq!(git_state(&world, &dir, &[&["add", "b.txt"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_stash_push_and_a_stash_drop_change_the_stamp() {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "repo").await;
    write(&dir.join("a.txt"), "one\n");
    assert_eq!(git_state(&world, &dir, &[&["stash", "push", "-q"]]).await, CallState::GitChanged);
    write(&dir.join("a.txt"), "two\n");
    git(&dir, &home, &[], &["stash", "push", "-q"]).await;
    // NOTE: a drop of the older entry changes only the reflog of the stash.
    let state = git_state(&world, &dir, &[&["stash", "drop", "-q", "stash@{1}"]]).await;
    assert_eq!(state, CallState::GitChanged);
    assert_eq!(git_state(&world, &dir, &[&["stash", "drop", "-q"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_local_fetch_changes_the_stamp() {
    let world = World::new();
    let home = world.home();
    let upstream = project(&world, "upstream").await;
    let dir = project(&world, "repo").await;
    git(&dir, &home, &[], &["remote", "add", "up", upstream.to_str().unwrap()]).await;
    assert_eq!(git_state(&world, &dir, &[&["fetch", "-q", "up"]]).await, CallState::GitChanged);
}

#[tokio::test]
async fn a_commit_in_a_linked_work_tree_changes_its_stamp() {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "repo").await;
    let linked: PathBuf = world.home().join("linked");
    git(&dir, &home, &[], &["worktree", "add", "-q", "-b", "side", linked.to_str().unwrap()]).await;
    let linked = fs::canonicalize(linked).unwrap();
    let dirs = GitDirs { git_dir: dir.join(".git/worktrees/linked"), common_dir: dir.join(".git") };
    let tree = || Root::new(&linked, "").with_git(Some(dirs.clone()));
    assert_eq!(state_of(&world, tree(), limits(), async || {}).await, CallState::Complete);
    let state = state_of(&world, tree(), limits(), async || {
        git(&linked, &home, &[], &["commit", "-q", "--allow-empty", "-m", "x"]).await;
    })
    .await;
    assert_eq!(state, CallState::GitChanged);
}

/// A project in the reftable format, with one commit, as [`project`]; `None` when the
/// git of this machine has no reftable format (before git 2.45, as on Ubuntu 24.04).
async fn reftable_project(world: &World) -> Option<PathBuf> {
    let home = world.home();
    let dir = world.dir("reftable");
    write(&dir.join("a.txt"), "a\n");
    let mut init = efr_stdx::process::command("git", &dir);
    init.args(["init", "-q", "--ref-format=reftable"])
        .env("HOME", &home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null");
    if !init.output().await.unwrap().status.success() {
        return None;
    }
    git(&dir, &home, &[], &["add", "a.txt"]).await;
    git(&dir, &home, &[], &["commit", "-q", "-m", "one"]).await;
    assert!(dir.join(".git/reftable/tables.list").is_file(), "no reftable");
    Some(dir)
}

/// A repository in the reftable format keeps its refs in `reftable/`, and `HEAD` is a
/// stub that never changes: each ref change still changes the stamp, and a read does
/// not.
#[tokio::test]
async fn each_ref_change_of_a_reftable_repository_changes_the_stamp() {
    let world = World::new();
    let Some(dir) = reftable_project(&world).await else { return };
    assert_eq!(git_state(&world, &dir, &[&["log", "-q", "-1"]]).await, CallState::Complete);
    let calls: &[&[&str]] = &[
        &["commit", "-q", "--allow-empty", "-m", "x"],
        &["branch", "new"],
        &["tag", "v1"],
        &["reset", "-q", "--soft", "HEAD~1"],
    ];
    for call in calls {
        assert_eq!(git_state(&world, &dir, &[call]).await, CallState::GitChanged, "{call:?}");
    }
    write(&dir.join("a.txt"), "two\n");
    assert_eq!(git_state(&world, &dir, &[&["stash", "push", "-q"]]).await, CallState::GitChanged);
}

/// A write of `info/exclude` and a new linked work tree change the stamp.
#[tokio::test]
async fn an_exclude_and_a_new_work_tree_change_the_stamp() {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "repo").await;
    let state = state_of(&world, git_root(&dir), limits(), async || {
        write(&dir.join(".git/info/exclude"), "*.log\n");
    })
    .await;
    assert_eq!(state, CallState::GitChanged);
    let linked = world.home().join("linked");
    let state = state_of(&world, git_root(&dir), limits(), async || {
        git(&dir, &home, &[], &["worktree", "add", "-q", "--detach", linked.to_str().unwrap()])
            .await;
    })
    .await;
    assert_eq!(state, CallState::GitChanged);
}

#[tokio::test]
async fn the_state_of_a_root_that_compared_nothing_is_incomplete() {
    let world = World::new();
    let gone = world.home().join("gone");
    let state = state_of(&world, root(&gone), limits(), async || {}).await;
    assert_eq!(state, CallState::Incomplete);
}

#[tokio::test]
async fn a_call_that_runs_on_says_so() {
    let world = World::new();
    let dir = world.dir("plain");
    let before =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    let state = world.snapshots.after_call_state(before.runs_on(true), limits()).await.state;
    assert_eq!(state, CallState::RunsOn);
}

#[tokio::test]
async fn the_compared_paths_are_the_roots_and_their_git_dirs() {
    let world = World::new();
    let dir = project(&world, "repo").await;
    let plain = world.dir("plain");
    // A linked work tree of the same repository shares its common dir: it is
    // compared once.
    let linked = world.home().join("linked");
    let home = world.home();
    git(&dir, &home, &[], &["worktree", "add", "-q", "--detach", linked.to_str().unwrap()]).await;
    let linked_dirs =
        GitDirs { git_dir: dir.join(".git/worktrees/linked"), common_dir: dir.join(".git") };
    let roots =
        vec![git_root(&dir), root(&plain), Root::new(&linked, "").with_git(Some(linked_dirs))];
    let before = world.snapshots.before_call(conversation(1), turn(1), roots, limits()).await;
    let mut expected =
        vec![dir.clone(), dir.join(".git"), dir.join(".git/worktrees/linked"), linked, plain];
    expected.sort();
    assert_eq!(before.compared(), expected);
    before.discard();
}
