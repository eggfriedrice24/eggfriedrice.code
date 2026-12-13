//! The changes of one call, in a plain directory and in a git project.

use std::fs;
use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, symlink};

use efr_protocol::{ChangeKind, FileChange, FileChanges};
use efr_snapshot::{CallState, CoverResult, LeftOutReason, Limits, Phase, Root, RootCover};
use pretty_assertions::assert_eq;

use crate::support::{
    World, all_bytes, conversation, git, git_root, left_out, limits, meta_of, project, refs, root,
    tree_of, turn, turn_ref, write,
};

fn file(path: &str, kind: ChangeKind, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

/// A shell call that edits, adds, deletes and renames files, and changes a binary file.
fn edit_everything(dir: &std::path::Path) {
    write(&dir.join("keep.txt"), "a\nB\nc\nd\ne\nf\ng\nh\nI\n");
    fs::remove_file(dir.join("gone.txt")).unwrap();
    fs::rename(dir.join("old.txt"), dir.join("new.txt")).unwrap();
    fs::write(dir.join("bin.dat"), [0_u8, 1, 3]).unwrap();
    write(&dir.join("sub/added.txt"), "n\n");
}

fn seed(dir: &std::path::Path) {
    write(&dir.join("keep.txt"), "a\nb\nc\nd\ne\nf\ng\nh\n");
    write(&dir.join("gone.txt"), "one\ntwo\n");
    write(&dir.join("old.txt"), "x\ny\nz\nw\nv\nu\n");
    fs::write(dir.join("bin.dat"), [0_u8, 1, 2]).unwrap();
}

fn expected() -> FileChanges {
    let mut binary = file("bin.dat", ChangeKind::Modified, 0, 0);
    binary.binary = true;
    let mut renamed = file("new.txt", ChangeKind::Renamed, 0, 0);
    renamed.from = Some("old.txt".to_owned());
    FileChanges::from_files(vec![
        binary,
        file("gone.txt", ChangeKind::Deleted, 0, 2),
        file("keep.txt", ChangeKind::Modified, 2, 1),
        renamed,
        file("sub/added.txt", ChangeKind::Added, 1, 0),
    ])
}

#[tokio::test]
async fn a_shell_call_in_a_plain_directory_lists_every_kind_of_change() {
    let world = World::new();
    let dir = world.dir("plain");
    seed(&dir);
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    assert!(!call.is_empty());
    edit_everything(&dir);
    let changes = world.snapshots.after_call(call, limits()).await.unwrap();
    assert_eq!(changes, expected());
}

#[tokio::test]
async fn a_call_that_changes_nothing_lists_nothing() {
    let world = World::new();
    let dir = world.dir("quiet");
    seed(&dir);
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    assert_eq!(world.snapshots.after_call(call, limits()).await, None);
}

#[tokio::test]
async fn snapshot_leaves_user_index_untouched() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("project");
    seed(&dir);
    write(&dir.join(".gitignore"), "*.log\n");
    git(&dir, &home, &[], &["init", "-q"]).await;
    git(&dir, &home, &[], &["add", "-A"]).await;
    git(&dir, &home, &[], &["commit", "-q", "-m", "seed"]).await;
    write(&dir.join("staged.txt"), "staged\n");
    git(&dir, &home, &[], &["add", "staged.txt"]).await;
    let before = all_bytes(&dir.join(".git"));
    let status = git(&dir, &home, &[], &["status", "--porcelain"]).await;

    // NOTE: with the git dirs, the turn also mirrors the project's refs, which reads
    // the project's .git and writes nothing there.
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![git_root(&dir)], limits()).await;
    edit_everything(&dir);
    let changes = world.snapshots.after_call(call, limits()).await.unwrap();
    assert_eq!(changes, expected());
    let finished = world.snapshots.finish_turn(turn(1), limits()).await.unwrap();
    assert_eq!(finished, expected());
    assert!(refs(&world.only_store(), &home).await.iter().any(|name| name.contains("efr-mirror")));

    assert_eq!(all_bytes(&dir.join(".git")), before, "the project's .git and index are unchanged");
    edit_back(&dir);
    assert_eq!(git(&dir, &home, &[], &["status", "--porcelain"]).await, status);
}

/// The names of the files in `dir`, sorted.
fn names(dir: &std::path::Path) -> Vec<String> {
    let mut found: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    found.sort();
    found
}

/// A project whose config makes git run a program for every code key it can: each
/// writes a marker into the returned directory.
async fn trapped_project(world: &World) -> (std::path::PathBuf, std::path::PathBuf) {
    let home = world.home();
    let dir = project(world, "trapped").await;
    git(&dir, &home, &[], &["branch", "feature"]).await;
    let markers = world.base.path().join("markers");
    let hooks = world.base.path().join("hooks");
    fs::create_dir_all(&markers).unwrap();
    fs::create_dir_all(&hooks).unwrap();
    for hook in ["post-index-change", "reference-transaction", "pre-auto-gc", "post-checkout"] {
        let path = hooks.join(hook);
        write(&path, &format!("#!/bin/sh\ntouch '{}/hook-{hook}'\n", markers.display()));
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let mark = |name: &str| format!("touch '{}/{name}'; true", markers.display());
    let settings = [
        ("core.fsmonitor".to_owned(), mark("fsmonitor")),
        ("filter.x.clean".to_owned(), format!("{}; cat", mark("clean"))),
        ("filter.x.process".to_owned(), mark("process")),
        ("core.hooksPath".to_owned(), hooks.display().to_string()),
        ("core.alternateRefsCommand".to_owned(), mark("alternate-refs")),
        ("uploadpack.packObjectsHook".to_owned(), mark("pack-objects-hook")),
    ];
    for (key, value) in &settings {
        git(&dir, &home, &[], &["config", key, value]).await;
    }
    write(&dir.join(".gitattributes"), "* filter=x\n");
    (dir, markers)
}

#[tokio::test]
async fn snapshot_never_runs_repo_config() {
    let world = World::new();
    let home = world.home();
    let (dir, markers) = trapped_project(&world).await;

    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![git_root(&dir)], limits()).await;
    write(&dir.join("a.txt"), "changed\n");
    world.snapshots.after_call(call, limits()).await.unwrap();
    let asks = [
        RootCover::Tracked,
        RootCover::Untracked,
        RootCover::Refs,
        RootCover::Stash,
        RootCover::Path(dir.join("a.txt")),
    ];
    let found =
        world.snapshots.covers(conversation(1), turn(1), &git_root(&dir), &asks, limits()).await;
    assert_eq!(found, [CoverResult::Covered; 5]);
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    assert!(end.kept && end.not_covered.is_empty(), "{end:?}");
    let store = world.only_store();
    let mirrored = refs(&store, &home).await;
    assert!(mirrored.iter().any(|name| name.ends_with("/heads/feature")), "{mirrored:?}");
    assert_eq!(
        names(&markers),
        Vec::<String>::new(),
        "the capture, the mirror and the coverage check ran no code"
    );

    // NOTE: the keys act for plain git, so the test proves something. Older git fails
    // the add after the fake fsmonitor ran, so only the markers count.
    let _ = efr_stdx::process::command("git", &dir)
        .args(["add", "-A"])
        .env("HOME", &home)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .await
        .unwrap();
    assert!(!names(&markers).is_empty());
}

#[tokio::test]
async fn snapshot_objects_not_hardlinked() {
    let world = World::new();
    let home = world.home();
    let dir = project(&world, "linked").await;
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![git_root(&dir)], limits()).await;
    write(&dir.join("a.txt"), "b\n");
    world.snapshots.after_call(call, limits()).await;
    world.snapshots.turn_end(turn(1), limits()).await;
    let store = world.only_store();
    assert!(refs(&store, &home).await.iter().any(|name| name.starts_with("refs/efr-mirror/")));

    let inodes = |dir: &std::path::Path| {
        let mut found = Vec::new();
        let mut stack = vec![dir.to_path_buf()];
        while let Some(at) = stack.pop() {
            for entry in fs::read_dir(&at).unwrap().filter_map(Result::ok) {
                let metadata = fs::symlink_metadata(entry.path()).unwrap();
                if metadata.is_dir() {
                    stack.push(entry.path());
                } else {
                    assert_eq!(metadata.nlink(), 1, "{}", entry.path().display());
                    found.push((metadata.dev(), metadata.ino()));
                }
            }
        }
        found
    };
    let ours = inodes(&store.join("objects"));
    let theirs = inodes(&dir.join(".git/objects"));
    assert!(!ours.is_empty());
    assert!(ours.iter().all(|inode| !theirs.contains(inode)), "no object is shared");
}

/// Undoes [`edit_everything`] by hand, so the project's status can be compared.
fn edit_back(dir: &std::path::Path) {
    write(&dir.join("keep.txt"), "a\nb\nc\nd\ne\nf\ng\nh\n");
    write(&dir.join("gone.txt"), "one\ntwo\n");
    fs::rename(dir.join("new.txt"), dir.join("old.txt")).unwrap();
    fs::write(dir.join("bin.dat"), [0_u8, 1, 2]).unwrap();
    fs::remove_dir_all(dir.join("sub")).unwrap();
}

#[tokio::test]
async fn snapshot_captures_untracked_not_large_ignored() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("ignored");
    write(&dir.join(".gitignore"), ".env\n*.log\ntarget/\nsecret/\n");
    write(&dir.join("main.rs"), "fn main() {}\n");
    write(&dir.join(".env"), "TOKEN=1\n");
    write(&dir.join("small.log"), "log\n");
    fs::write(dir.join("big.log"), vec![b'x'; 2 * 1024 * 1024]).unwrap();
    write(&dir.join("target/debug/app"), "binary\n");
    write(&dir.join("secret/key"), "k\n");
    fs::write(dir.join("huge.bin"), vec![b'y'; 4096]).unwrap();
    symlink("/etc/passwd", dir.join("passwd-link")).unwrap();

    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write(&dir.join("main.rs"), "fn main() { run(); }\n");
    world.snapshots.after_call(call, limits()).await.unwrap();
    world.snapshots.finish_turn(turn(1), limits()).await.unwrap();

    let store = world.only_store();
    let pre = format!("refs/efr/{}/{}/pre", conversation(1), turn(1));
    let tree = tree_of(&store, &home, &pre).await;
    let names: Vec<&str> = tree.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [".env", ".gitignore", "main.rs", "passwd-link", "secret/key", "small.log"],
        "big.log is above 1 MiB, target/ is a build dir, huge.bin is above the 1 KiB limit"
    );
    assert_eq!(tree["passwd-link"], "120000", "a link is kept as a link");
    assert!(!dir.join(".git").exists(), "a plain directory gets no .git");
    let meta = meta_of(&store, &home, &pre).await;
    assert_eq!(
        left_out(&meta),
        [
            ("big.log".to_owned(), "ignored_too_large".to_owned()),
            ("huge.bin".to_owned(), "too_large".to_owned()),
            ("target".to_owned(), "skipped_dir".to_owned()),
        ],
        "the record names what the snapshot left out, and why"
    );
}

#[tokio::test]
async fn snapshot_captures_small_ignored_env_file() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("env");
    write(&dir.join(".gitignore"), ".env\n.env.*\n");
    write(&dir.join(".env"), "TOKEN=1\n");
    write(&dir.join(".env.local"), "TOKEN=2\n");
    write(&dir.join("app.rs"), "fn main() {}\n");
    let call = world
        .snapshots
        .before_call(conversation(1), turn(1), vec![root(&dir)], Limits::default())
        .await;
    world.snapshots.after_call(call, Limits::default()).await;
    world.snapshots.finish_turn(turn(1), Limits::default()).await;
    let tree = tree_of(&world.only_store(), &home, &turn_ref(1, "pre")).await;
    let names: Vec<&str> = tree.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [".env", ".env.local", ".gitignore", "app.rs"],
        "the default limits take .env"
    );
}

#[tokio::test]
async fn snapshot_skips_large_files_and_says_so() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("large");
    write(&dir.join("small.txt"), "s\n");
    fs::write(dir.join("dump.sql"), vec![b'd'; 4096]).unwrap();
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(call, limits()).await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    let store = world.only_store();
    let tree = tree_of(&store, &home, &turn_ref(1, "pre")).await;
    assert!(!tree.contains_key("dump.sql"), "above the 1 KiB limit of the test");
    for phase in ["pre", "post"] {
        let meta = meta_of(&store, &home, &turn_ref(1, phase)).await;
        assert_eq!(left_out(&meta), [("dump.sql".to_owned(), "too_large".to_owned())], "{phase}");
    }
    assert_eq!(end.left_out, [(dir.join("dump.sql"), LeftOutReason::TooLarge)]);
    let skipped: Vec<(Phase, u32, u32)> =
        end.snapshots.iter().map(|info| (info.phase, info.files, info.skipped)).collect();
    assert_eq!(skipped, [(Phase::Pre, 1, 1), (Phase::Post, 1, 1)], "one file, one left out");
    assert!(end.kept && end.not_covered.is_empty());
}

#[tokio::test]
async fn turn_end_lists_each_left_out_path_once_in_the_order_first_seen() {
    let world = World::new();
    let dir = world.dir("large");
    write(&dir.join("small.txt"), "s\n");
    for name in ["m.sql", "z.sql"] {
        fs::write(dir.join(name), vec![b'd'; 4096]).unwrap();
    }
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    fs::write(dir.join("b.sql"), vec![b'd'; 4096]).unwrap();
    world.snapshots.after_call(call, limits()).await;
    let end = world.snapshots.turn_end(turn(1), limits()).await;
    // NOTE: `pre` left out m and z, `post` b, m and z. The order picks the lines that
    // the end of the turn shows, so the path that only `post` left out comes last.
    let too_large = |name: &str| (dir.join(name), LeftOutReason::TooLarge);
    assert_eq!(end.left_out, [too_large("m.sql"), too_large("z.sql"), too_large("b.sql")]);
}

#[tokio::test]
async fn snapshot_reads_project_info_exclude() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("excluded");
    git(&dir, &home, &[], &["init", "-q"]).await;
    write(&dir.join(".git/info/exclude"), "notes/\n");
    write(&dir.join("notes/todo.md"), "t\n");
    write(&dir.join("src.rs"), "s\n");
    let off = Limits { ignored_small: false, ..limits() };
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], off).await;
    world.snapshots.after_call(call, off).await;
    world.snapshots.finish_turn(turn(1), off).await;
    let store = world.only_store();
    let tree = tree_of(&store, &home, &turn_ref(1, "pre")).await;
    assert_eq!(tree.keys().collect::<Vec<_>>(), ["src.rs"], "notes/ is ignored by info/exclude");
    let meta = meta_of(&store, &home, &turn_ref(1, "pre")).await;
    assert_eq!(left_out(&meta), [("notes".to_owned(), "ignored_off".to_owned())]);
}

#[tokio::test]
async fn snapshot_records_modes_of_private_files() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("modes");
    write(&dir.join(".gitignore"), ".env\n");
    write(&dir.join(".env"), "TOKEN=1\n");
    write(&dir.join("run.sh"), "#!/bin/sh\n");
    write(&dir.join("plain.txt"), "p\n");
    fs::set_permissions(dir.join(".env"), fs::Permissions::from_mode(0o600)).unwrap();
    fs::set_permissions(dir.join("run.sh"), fs::Permissions::from_mode(0o700)).unwrap();
    fs::set_permissions(dir.join("plain.txt"), fs::Permissions::from_mode(0o644)).unwrap();
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(call, limits()).await;
    world.snapshots.finish_turn(turn(1), limits()).await;
    let meta = meta_of(&world.only_store(), &home, &turn_ref(1, "pre")).await;
    assert_eq!(meta["modes"], serde_json::json!({ ".env": 0o600, "run.sh": 0o700 }));
}

#[tokio::test]
async fn a_root_with_too_many_files_is_skipped() {
    let world = World::new();
    let dir = world.dir("many");
    for n in 0..5 {
        write(&dir.join(format!("f{n}")), "x\n");
    }
    let few = Limits { max_files: 3, ..limits() };
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], few).await;
    assert!(call.is_empty());
    assert_eq!(world.snapshots.finish_turn(turn(1), few).await, None);
}

#[tokio::test]
async fn a_root_with_too_many_files_never_lists_its_ignored_files() {
    let world = World::with_git_log();
    let dir = world.dir("many");
    write(&dir.join(".gitignore"), "*.log\n");
    write(&dir.join("build.log"), "x\n");
    for n in 0..5 {
        write(&dir.join(format!("f{n}")), "x\n");
    }
    let few = Limits { max_files: 3, ..limits() };
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], few).await;
    assert!(call.is_empty());
    assert_eq!(
        world.git_runs(),
        ["config", "config", "init", "ls-files"],
        "the format check and one listing; the ignored one never ran"
    );

    // A root below the limit lists its ignored files too, after the check.
    let small = world.dir("small");
    write(&small.join(".gitignore"), "*.log\n");
    write(&small.join("build.log"), "x\n");
    write(&small.join("a.rs"), "x\n");
    let call = world.snapshots.before_call(conversation(1), turn(2), vec![root(&small)], few).await;
    assert!(!call.is_empty());
    let runs = world.git_runs();
    assert_eq!(runs.iter().filter(|run| *run == "ls-files").count(), 2, "{runs:?}");
}

#[tokio::test]
async fn a_skipped_root_is_not_scanned_again_for_a_while() {
    let world = World::new();
    let dir = world.dir("many");
    for n in 0..5 {
        write(
            &dir.join(format!("f{n}")),
            "x
",
        );
    }
    let few = Limits { max_files: 3, ..limits() };
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], few).await;
    assert!(call.is_empty());
    for n in 0..3 {
        fs::remove_file(dir.join(format!("f{n}"))).unwrap();
    }
    // NOTE: a scan would find 2 files now; the skip holds without one.
    let call = world.snapshots.before_call(conversation(1), turn(2), vec![root(&dir)], few).await;
    assert!(call.is_empty(), "the skip holds for a while");
    world.clock.advance(std::time::Duration::from_secs(11 * 60));
    let call = world.snapshots.before_call(conversation(1), turn(3), vec![root(&dir)], few).await;
    assert!(!call.is_empty(), "then the root is scanned again");
}

#[tokio::test]
async fn two_roots_show_their_paths_with_their_prefixes() {
    let world = World::new();
    let project = world.dir("p/app");
    let named = world.dir("p/lib");
    write(&project.join("a.rs"), "x\n");
    let roots = vec![Root::new(&project, ""), Root::new(&named, "~/p/lib/")];
    let call = world.snapshots.before_call(conversation(1), turn(1), roots, limits()).await;
    write(&project.join("a.rs"), "y\n");
    write(&named.join("notes.md"), "n\n");
    let changes = world.snapshots.after_call(call, limits()).await.unwrap();
    let paths: Vec<&str> = changes.files.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(paths, ["a.rs", "~/p/lib/notes.md"]);
}

#[tokio::test]
async fn a_leftover_index_lock_does_not_hide_the_next_change() {
    let world = World::new();
    let dir = world.dir("locked");
    write(&dir.join("a.txt"), "1\n");
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(call, limits()).await;
    // NOTE: a git that the snapshot timeout or a stop of efrd killed leaves its lock.
    let lock = world.only_store().with_extension("index.lock");
    fs::write(&lock, "").unwrap();

    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write(&dir.join("a.txt"), "2\n");
    let changes = world.snapshots.after_call(call, limits()).await.unwrap();
    assert_eq!(changes.files, [file("a.txt", ChangeKind::Modified, 1, 1)]);
    assert!(!lock.exists(), "the leftover lock is gone");
    assert!(world.snapshots.finish_turn(turn(1), limits()).await.is_some());
}

#[tokio::test]
async fn a_file_that_grows_past_its_limit_leaves_the_snapshot_and_shows_as_changed() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("grows");
    write(&dir.join(".gitignore"), "*.log\n");
    write(&dir.join("dev.db"), "small\n");
    write(&dir.join("app.log"), "small\n");
    // Ignored files above 1 MiB leave too, below the 4 MiB of untracked files.
    let wide = Limits { max_file_bytes: 4 * 1024 * 1024, ..limits() };
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], wide).await;
    fs::write(dir.join("dev.db"), vec![b'd'; 5 * 1024 * 1024]).unwrap();
    fs::write(dir.join("app.log"), vec![b'l'; 2 * 1024 * 1024]).unwrap();
    let changes = world.snapshots.after_call(call, wide).await.unwrap();
    let both =
        [file("app.log", ChangeKind::Modified, 0, 0), file("dev.db", ChangeKind::Modified, 0, 0)];
    assert_eq!(changes.files, both, "changed, with no line counts");

    // The next call does not hash the large file again, and lists nothing for it.
    let call = world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], wide).await;
    fs::write(dir.join("dev.db"), vec![b'e'; 6 * 1024 * 1024]).unwrap();
    assert_eq!(world.snapshots.after_call(call, wide).await, None);

    let turn_changes = world.snapshots.finish_turn(turn(1), wide).await.unwrap();
    assert_eq!(turn_changes.files, both);
    let post = format!("refs/efr/{}/{}/post", conversation(1), turn(1));
    let tree = tree_of(&world.only_store(), &home, &post).await;
    assert_eq!(tree.keys().collect::<Vec<_>>(), [".gitignore"], "both large files are left out");
}

/// The list of a call says what changed in a root while the call ran: a snapshot cannot
/// tell who made a change, so another conversation's write at the same time shows in
/// both, and joins the turn's record (limit L1). A write after a call is in no record
/// of that turn. The docs say so (the README of this crate and of efr-cli).
#[tokio::test]
async fn two_conversations_on_one_project_each_see_what_changed_during_their_call() {
    let world = World::new();
    let dir = world.dir("shared");
    write(&dir.join("a.txt"), "a\n");
    write(&dir.join("b.txt"), "b\n");
    let first =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    let second =
        world.snapshots.before_call(conversation(2), turn(2), vec![root(&dir)], limits()).await;
    write(&dir.join("b.txt"), "b2\n");
    let changes = world.snapshots.after_call(second, limits()).await.unwrap();
    assert_eq!(changes.files, [file("b.txt", ChangeKind::Modified, 1, 1)]);
    write(&dir.join("a.txt"), "a2\n");
    let changes = world.snapshots.after_call(first, limits()).await.unwrap();
    assert_eq!(
        changes.files,
        [file("a.txt", ChangeKind::Modified, 1, 1), file("b.txt", ChangeKind::Modified, 1, 1)],
        "the first call's list holds the second conversation's write too"
    );
    let turn_one = world.snapshots.finish_turn(turn(1), limits()).await.unwrap();
    assert_eq!(turn_one.files.len(), 2, "and so does its turn");
    let turn_two = world.snapshots.finish_turn(turn(2), limits()).await.unwrap();
    assert_eq!(turn_two.files.len(), 1, "the first conversation wrote a.txt after its call");
}

/// A file in each built-in cache dir, at the root and deeper.
const CACHE_FILES: &[&str] = &[
    "__pycache__/a.pyc",
    "pkg/__pycache__/b.pyc",
    ".pytest_cache/v/x",
    "node_modules/.cache/x",
    "packages/web/node_modules/.cache/x",
];

/// The paths of every tree that the turn `n` took of the only store.
async fn turn_paths(world: &World, n: u128) -> Vec<String> {
    let store = world.only_store();
    let mut paths = Vec::new();
    for phase in ["pre", "post"] {
        paths.extend(tree_of(&store, &world.home(), &turn_ref(n, phase)).await.into_keys());
    }
    paths
}

#[tokio::test]
async fn a_call_that_writes_only_cache_dirs_changes_nothing_and_proves_it() {
    let world = World::new();
    let dir = world.dir("caches");
    write(&dir.join("app.py"), "print(1)\n");
    write(&dir.join("__pycache__/old.pyc"), "old\n");
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    for path in CACHE_FILES {
        write(&dir.join(path), "cache\n");
    }
    let after = world.snapshots.after_call_state(call, limits()).await;
    assert_eq!(after.changes, None, "no .gitignore, and still no change");
    assert_eq!(after.state, CallState::Complete);
    assert_eq!(world.snapshots.finish_turn(turn(1), limits()).await, None);
    let paths = turn_paths(&world, 1).await;
    assert!(paths.iter().all(|path| path == "app.py"), "{paths:?}");
}

#[tokio::test]
async fn a_cache_dir_that_is_not_built_in_still_shows() {
    let world = World::new();
    let dir = world.dir("own-cache");
    write(&dir.join("app.py"), "print(1)\n");
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    write(&dir.join(".cache/x"), "kept\n");
    write(&dir.join("__pycache__/a.pyc"), "cache\n");
    let changes = world.snapshots.after_call(call, limits()).await.unwrap();
    assert_eq!(changes.files, [file(".cache/x", ChangeKind::Added, 1, 0)]);
}

#[tokio::test]
async fn a_store_of_format_2_lets_go_of_its_cache_files_once() {
    let world = World::new();
    let home = world.home();
    let dir = world.dir("old");
    write(&dir.join("app.py"), "print(1)\n");
    for path in CACHE_FILES {
        write(&dir.join(path), "cache\n");
    }
    let call =
        world.snapshots.before_call(conversation(1), turn(1), vec![root(&dir)], limits()).await;
    world.snapshots.after_call(call, limits()).await;
    world.snapshots.finish_turn(turn(1), limits()).await;

    // NOTE: a store of format 2: an exclude file without the cache dirs, and an index
    // that holds their files.
    let git_dir = world.only_store();
    let index = git_dir.with_extension("index");
    fs::write(git_dir.join("info/exclude"), "").unwrap();
    let env = [("GIT_DIR", git_dir.as_path())];
    git(&home, &home, &env, &["config", "efr.format", "2"]).await;
    let env = [
        ("GIT_DIR", git_dir.as_path()),
        ("GIT_INDEX_FILE", index.as_path()),
        ("GIT_WORK_TREE", dir.as_path()),
    ];
    git(&dir, &home, &env, &["add", "-A"]).await;
    let held = git(&dir, &home, &env, &["ls-files"]).await;
    assert_eq!(held.lines().count(), CACHE_FILES.len() + 1, "the old index holds the caches");

    // A new efrd process: its first snapshot of the root drops the old index.
    let snapshots = crate::support::store(world.base.path(), &world.clock);
    let call = snapshots.before_call(conversation(1), turn(2), vec![root(&dir)], limits()).await;
    write(&dir.join("pkg/__pycache__/b.pyc"), "changed\n");
    snapshots.after_call(call, limits()).await;
    assert_eq!(snapshots.finish_turn(turn(2), limits()).await, None);
    let paths = turn_paths(&world, 2).await;
    assert!(paths.iter().all(|path| path == "app.py"), "{paths:?}");
    assert_eq!(git(&dir, &home, &env, &["ls-files"]).await, "app.py\n");
}
