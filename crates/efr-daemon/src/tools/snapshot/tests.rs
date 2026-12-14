use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_config::Settings;
use efr_conversation::CallContext;
use efr_permissions::{Engine, Locations};
use efr_protocol::{
    BusKind, CallId, CallProof, ChangeKind, ConversationId, FileChange, FileChanges, ForcedFiles,
    Grant, ProjectId, Scope, TurnId,
};
use efr_scope::{Git, Home};
use efr_snapshot::{
    CallState, DEFAULT_SNAPSHOT_TIMEOUT, NOT_COVERED_REFS, SnapshotParts, Snapshots,
};
use efr_test_support::TestClock;
use efr_tools::{WrittenDiff, WrittenFile, WrittenKind, written_diff};
use pretty_assertions::assert_eq;

use super::{
    CallSnapshots, Reach, forced_files, proof_of, reach, with_shown_header, with_shown_paths,
};

/// The registered project of the tests, `<home>/p`.
fn project_id() -> ProjectId {
    ProjectId::from_uuid(uuid::Uuid::from_u128(9))
}

/// The root of [`project_id`] below `home`.
fn project(home: &Path) -> PathBuf {
    home.join("p")
}

/// The parent dir of every `$SCRATCH` below `home`.
fn scratch_root(home: &Path) -> PathBuf {
    home.join("data/scratch")
}

fn snapshots(home: &Path, settings: Settings) -> CallSnapshots {
    let clock = TestClock::new();
    let store = Snapshots::new(SnapshotParts {
        dir: home.join("data/snapshots"),
        git: Git::new(clock.shared()).isolated(),
        home: Home::new(home).unwrap(),
        clock: clock.shared(),
        excludes_file: None,
        timeout: DEFAULT_SNAPSHOT_TIMEOUT,
        scratch: Some(scratch_root(home)),
    });
    let locations = Locations::new(home).unwrap().with_project(project_id(), project(home));
    let engine = Engine::with_defaults(locations.unwrap());
    let (_, engine) = tokio::sync::watch::channel(Arc::new(engine));
    let (_, settings) = tokio::sync::watch::channel(Arc::new(settings));
    CallSnapshots::new(store, engine, settings, Home::new(home).unwrap())
}

/// A call of a turn in the project [`project`], with its `$SCRATCH` below
/// [`scratch_root`].
fn call(home: &Path) -> CallContext {
    let mut call = call_outside(home);
    call.scope = Scope::Project(project_id());
    call
}

/// A call of a turn outside every project.
fn call_outside(home: &Path) -> CallContext {
    CallContext::new(
        ConversationId::from_uuid(uuid::Uuid::from_u128(1)),
        TurnId::from_uuid(uuid::Uuid::from_u128(2)),
        CallId::from_uuid(uuid::Uuid::from_u128(3)),
        home,
        scratch_root(home).join("s1"),
    )
}

/// `count` files in `$SCRATCH` of `call`.
fn fill_scratch(call: &CallContext, count: usize) {
    std::fs::create_dir_all(&call.scratch).unwrap();
    for n in 0..count {
        std::fs::write(call.scratch.join(format!("f{n}")), format!("{n}\n")).unwrap();
    }
}

#[tokio::test]
async fn a_turn_counts_and_undoes_its_project_files_and_no_scratch_file() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    std::fs::create_dir_all(project(&home)).unwrap();
    let snapshots = snapshots(&home, Settings::default());
    let call = call(&home);
    fill_scratch(&call, 1);
    let before = snapshots.before_call(&call, &[]).await;
    fill_scratch(&call, 300);
    std::fs::write(project(&home).join("a.txt"), "a\n").unwrap();
    let (changes, _) = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
    let paths: Vec<String> = changes.unwrap().files.into_iter().map(|file| file.path).collect();
    assert_eq!(paths, ["a.txt"]);

    let ended = snapshots.turn_end(call.turn_id).await;
    let turn: Vec<String> = ended.end.changes.unwrap().files.into_iter().map(|f| f.path).collect();
    assert_eq!(turn, ["a.txt"]);
    let kept: Vec<&Path> = ended.roots.iter().map(|(_, _, root)| root.as_path()).collect();
    assert_eq!(kept, [project(&home).as_path()]);
    let roots = snapshots.undo_roots(vec![(project(&home), String::new())]).await;
    let limits = snapshots.limits().unwrap();
    let plan = snapshots
        .store()
        .plan_undo(call.conversation_id, call.turn_id, &roots, false, "u-1", limits)
        .await
        .unwrap();
    let undone: Vec<(&Path, &str)> = plan
        .roots
        .iter()
        .flat_map(|root| {
            root.entries.iter().map(|entry| (root.root.as_path(), entry.path.as_str()))
        })
        .collect();
    assert_eq!(undone, [(project(&home).as_path(), "a.txt")]);
    let stores = std::fs::read_dir(home.join("data/snapshots")).unwrap();
    let git_dirs =
        stores.filter(|entry| entry.as_ref().unwrap().path().extension() == Some("git".as_ref()));
    assert_eq!(git_dirs.count(), 1, "no store of $SCRATCH");
}

#[tokio::test]
async fn a_contained_call_that_writes_only_scratch_proves_unchanged() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    std::fs::create_dir_all(project(&home)).unwrap();
    let snapshots = snapshots(&home, Settings::default());
    for call in [call(&home), call_outside(&home)] {
        let before = snapshots.before_call(&call, &[]).await;
        fill_scratch(&call, 3);
        let after = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
        assert_eq!(after, (None, Some(CallProof::Unchanged)), "{:?}", call.scope);
    }
    // A call outside every project that could write elsewhere, or that ran with the
    // user's rights, proves nothing.
    let call = call_outside(&home);
    let elsewhere = Reach::Contained(vec![PathBuf::from("/var/tmp/elsewhere")]);
    for reach in [elsewhere, Reach::Unconfined] {
        let before = snapshots.before_call(&call, &[]).await;
        let after = snapshots.after_call(before, &reach).await;
        assert_eq!(after, (None, Some(CallProof::Uncovered)), "{reach:?}");
    }
}

#[tokio::test]
async fn a_scratch_over_max_files_makes_no_call_too_large() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    std::fs::create_dir_all(project(&home)).unwrap();
    let mut settings = Settings::default();
    settings.snapshot.max_files = 5;
    let snapshots = snapshots(&home, settings);
    let call = call(&home);
    fill_scratch(&call, 20);
    let before = snapshots.before_call(&call, &[]).await;
    fill_scratch(&call, 40);
    let after = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
    assert_eq!(after, (None, Some(CallProof::Unchanged)));
    assert_eq!(snapshots.tool_proof(&call).await, None);
}

#[test]
fn the_header_of_a_written_diff_names_the_shown_path() {
    let path = Path::new("/home/u/p/a.rs");
    let diff = written_diff(path, Some("x\n"), "y\n", 2000).unwrap();
    assert_eq!(
        with_shown_header(&diff.text, (path, "a.rs"), (path, "a.rs")),
        "--- a/a.rs\n+++ b/a.rs\n@@ -1,1 +1,1 @@\n-x\n+y\n"
    );
    let new = written_diff(path, None, "y\n", 2000).unwrap();
    assert!(
        with_shown_header(&new.text, (path, "~/p/a.rs"), (path, "~/p/a.rs"))
            .starts_with("--- /dev/null\n+++ b/~/p/a.rs\n")
    );
}

#[test]
fn a_patch_preview_names_the_shown_paths_and_keeps_its_hunk_lines() {
    let shown = |path: &Path| match path.strip_prefix("/home/u/p") {
        Ok(below) => below.display().to_string(),
        Err(_) => path.display().to_string(),
    };
    let preview = "--- a/home/u/p/a.rs\n+++ b/home/u/p/a.rs\n@@ -1 +1 @@\n\
                   --- a/home/u/p/x\n+++ b/home/u/p/y\n\
                   --- /dev/null\n+++ b/home/u/p/new.txt\n@@ -0,0 +1 @@\n+delete /home/u/p/n\n\
                   delete /home/u/p/old.rs\n--- a/home/u/p/old.rs\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-x\n\
                   move /home/u/p/e.rs -> /etc/f.rs\n--- a/home/u/p/e.rs\n+++ b/etc/f.rs\n\
                   @@ -1,3 +1,3 @@\n a\n-b\n... 2 more lines\n--- a/home/u/p/z\n+++ b/home/u/p/z\n";

    assert_eq!(
        with_shown_paths(preview, shown),
        "--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n--- a/home/u/p/x\n+++ b/home/u/p/y\n\
         --- /dev/null\n+++ b/new.txt\n@@ -0,0 +1 @@\n+delete /home/u/p/n\n\
         delete old.rs\n--- a/old.rs\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-x\n\
         move e.rs -> /etc/f.rs\n--- a/e.rs\n+++ b//etc/f.rs\n\
         @@ -1,3 +1,3 @@\n a\n-b\n... 2 more lines\n--- a/z\n+++ b/z\n"
    );
}

#[test]
fn a_write_shows_as_a_change_with_its_diff_under_scratch_home_or_absolute() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let snapshots = snapshots(home, Settings::default());
    let call = call_outside(home);
    let file = |path: PathBuf, old: Option<&str>| {
        vec![WrittenFile {
            diff: written_diff(&path, old, "one\ntwo\n", 2000),
            kind: if old.is_none() { WrittenKind::Created } else { WrittenKind::Changed },
            binary: false,
            path,
        }]
    };

    let (changes, diff) = snapshots.written(&call, &file(call.scratch.join("notes.md"), None));
    let changes = changes.unwrap();
    assert_eq!(changes.files[0].path, "$SCRATCH/notes.md");
    assert_eq!(changes.files[0].kind, ChangeKind::Added);
    assert_eq!((changes.added, changes.removed), (2, 0));
    assert!(diff.unwrap().starts_with("--- /dev/null\n+++ b/$SCRATCH/notes.md\n"));

    let (changes, _) = snapshots.written(&call, &file(home.join("p/x.rs"), Some("one\n")));
    let changes = changes.unwrap();
    assert_eq!(changes.files[0].path, "~/p/x.rs");
    assert_eq!(changes.files[0].kind, ChangeKind::Modified);

    let (changes, diff) =
        snapshots.written(&call, &file(PathBuf::from("/etc/x.conf"), Some("a\n")));
    assert_eq!(changes.unwrap().files[0].path, "/etc/x.conf");
    // The path stays absolute after `a/` and `b/`, so a client does not show it as a
    // path in the project.
    assert!(diff.unwrap().starts_with("--- a//etc/x.conf\n+++ b//etc/x.conf\n"));

    let same = file(home.join("p/same.rs"), Some("one\ntwo\n"));
    assert_eq!(snapshots.written(&call, &same), (None, None), "no change, no line");

    let binary = [WrittenFile {
        path: home.join("p/blob"),
        kind: WrittenKind::Changed,
        binary: true,
        diff: None,
    }];
    let (changes, diff) = snapshots.written(&call, &binary);
    assert!(changes.unwrap().files[0].binary);
    assert_eq!(diff, None);
}

#[test]
fn a_patch_shows_every_file_with_its_kind_and_one_diff_after_another() {
    let home = tempfile::tempdir().unwrap();
    let home = home.path();
    let snapshots = snapshots(home, Settings::default());
    let call = call_outside(home);
    let diff =
        |text: String, added: usize, removed: usize| Some(WrittenDiff { text, added, removed });
    let (a, gone, from, to) =
        (home.join("p/a.rs"), home.join("p/gone.rs"), home.join("p/old.rs"), home.join("p/new.rs"));
    let written = [
        WrittenFile {
            path: a.clone(),
            kind: WrittenKind::Changed,
            binary: false,
            diff: diff(format!("--- a{0}\n+++ b{0}\n@@ -1,1 +1,1 @@\n-x\n+y\n", a.display()), 1, 1),
        },
        WrittenFile {
            path: gone.clone(),
            kind: WrittenKind::Deleted,
            binary: false,
            diff: diff(
                format!("--- a{}\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-z\n", gone.display()),
                0,
                1,
            ),
        },
        WrittenFile {
            path: to.clone(),
            kind: WrittenKind::Moved { from: from.clone() },
            binary: false,
            diff: diff(format!("--- a{}\n+++ b{}\n", from.display(), to.display()), 0, 0),
        },
        WrittenFile {
            path: home.join("p/same.rs"),
            kind: WrittenKind::Changed,
            binary: false,
            diff: None,
        },
    ];

    let (changes, text) = snapshots.written(&call, &written);

    let changes = changes.unwrap();
    let listed: Vec<(&str, ChangeKind, Option<&str>)> = changes
        .files
        .iter()
        .map(|file| (file.path.as_str(), file.kind, file.from.as_deref()))
        .collect();
    assert_eq!(
        listed,
        [
            ("~/p/a.rs", ChangeKind::Modified, None),
            ("~/p/gone.rs", ChangeKind::Deleted, None),
            ("~/p/new.rs", ChangeKind::Renamed, Some("~/p/old.rs")),
        ],
        "sorted by path, the unchanged file left out"
    );
    assert_eq!((changes.added, changes.removed), (1, 2));
    assert_eq!(
        text.unwrap(),
        "--- a/~/p/a.rs\n+++ b/~/p/a.rs\n@@ -1,1 +1,1 @@\n-x\n+y\n\
         --- a/~/p/gone.rs\n+++ /dev/null\n@@ -1,1 +0,0 @@\n-z\n\
         --- a/~/p/old.rs\n+++ b/~/p/new.rs\n"
    );
}

#[tokio::test]
async fn snapshots_off_take_none() {
    let home = tempfile::tempdir().unwrap();
    let mut settings = Settings::default();
    settings.snapshot.enabled = false;
    let snapshots = snapshots(home.path(), settings);
    let call = call(home.path());
    std::fs::create_dir_all(project(home.path())).unwrap();
    assert!(snapshots.before_call(&call, &[]).await.is_none());
    assert!(!home.path().join("data/snapshots").exists());
}

#[tokio::test]
async fn a_shell_call_lists_what_it_changed_in_the_project() {
    let home = tempfile::tempdir().unwrap();
    let snapshots = snapshots(home.path(), Settings::default());
    let call = call(home.path());
    std::fs::create_dir_all(project(home.path())).unwrap();
    let before = snapshots.before_call(&call, &[]).await;
    std::fs::write(project(home.path()).join("out.txt"), "1\n2\n").unwrap();
    let (changes, proof) = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
    let changes = changes.unwrap();
    assert_eq!(changes.files[0].path, "out.txt");
    assert_eq!(proof, None, "a call with changes has no proof");
    let turn = snapshots.finish_turn(call.conversation_id, call.turn_id).await.unwrap();
    assert_eq!(turn, changes);
}

/// A git repository at `dir`, with one commit, with git's own config switched off.
async fn git_init(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    std::fs::write(dir.join("a.txt"), "a\n").unwrap();
    for args in [
        &["init", "-q", "-b", "main"][..],
        &["add", "a.txt"],
        &["-c", "user.name=t", "-c", "user.email=t@t", "commit", "-q", "-m", "one"],
    ] {
        let status = efr_stdx::process::command("git", dir)
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .await
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
}

#[tokio::test]
async fn mirror_max_mib_zero_turns_the_mirror_off() {
    let home = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(home.path()).unwrap();
    git_init(&project(&home)).await;
    let end_with = async |mib: u32, turn: u128| {
        let mut settings = Settings::default();
        settings.snapshot.mirror_max_mib = mib;
        let snapshots = snapshots(&home, settings).with_state(home.join("state"));
        let mut call = call(&home);
        call.turn_id = TurnId::from_uuid(uuid::Uuid::from_u128(turn));
        let limits = snapshots.limits().unwrap();
        let before = snapshots.before_call(&call, &[]).await;
        snapshots.after_call(before, &Reach::Unconfined).await;
        (limits, snapshots.turn_end(call.turn_id).await.end.not_covered)
    };

    let (off, refs) = end_with(0, 2).await;
    let (on, kept) = end_with(512, 3).await;

    assert_eq!((off.mirror_max_bytes, on.mirror_max_bytes), (0, 512 * 1024 * 1024));
    let [(_, reason)] = refs.try_into().unwrap();
    assert_eq!(reason, format!("{NOT_COVERED_REFS}snapshot.mirror_max_mib is 0"));
    assert_eq!(kept, [], "with a budget the turn mirrors the refs");
}

#[test]
fn the_first_reason_against_a_proof_wins_and_changes_keep_only_too_large() {
    use CallState::{Complete, Failed, GitChanged, Incomplete, RunsOn, TooLarge};
    let cases = [
        (Complete, false, Some(CallProof::Unchanged)),
        (Complete, true, Some(CallProof::Uncovered)),
        (GitChanged, false, Some(CallProof::GitChanged)),
        (GitChanged, true, Some(CallProof::Uncovered)),
        (Incomplete, false, Some(CallProof::Uncovered)),
        (RunsOn, true, Some(CallProof::RunsOn)),
        (Failed, true, Some(CallProof::Failed)),
        (TooLarge, true, Some(CallProof::TooLarge)),
    ];
    for (state, outside, proof) in cases {
        assert_eq!(proof_of(state, outside, false), proof, "{state:?} outside={outside}");
        let kept = (state == TooLarge).then_some(CallProof::TooLarge);
        assert_eq!(proof_of(state, outside, true), kept, "{state:?} with changes");
    }
}

/// The store of a home whose project is a git repository with one commit, a call
/// there, and the repository.
async fn in_repository(
    settings: Settings,
) -> (tempfile::TempDir, CallSnapshots, CallContext, PathBuf) {
    let temp = tempfile::tempdir().unwrap();
    let home = std::fs::canonicalize(temp.path()).unwrap();
    git_init(&project(&home)).await;
    let snapshots = snapshots(&home, settings).with_state(home.join("state"));
    let call = call(&home);
    (temp, snapshots, call, project(&home))
}

/// The changes and the proof of a call that runs the git commands `lines` in the
/// repository of [`in_repository`], with an untracked `b.txt`, and could write `reach`.
async fn proof_of_git(
    lines: &[&[&str]],
    reach: &Reach,
) -> (Option<FileChanges>, Option<CallProof>) {
    let (_temp, snapshots, call, repo) = in_repository(Settings::default()).await;
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    let before = snapshots.before_call(&call, &[]).await;
    for args in lines {
        let status = efr_stdx::process::command("git", &repo)
            .args(["-c", "user.name=t", "-c", "user.email=t@t"])
            .args(*args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .status()
            .await
            .unwrap();
        assert!(status.success(), "git {args:?}");
    }
    snapshots.after_call(before, reach).await
}

#[tokio::test]
async fn a_contained_call_that_changes_nothing_is_unchanged() {
    let contained = Reach::Contained(Vec::new());
    let read: &[&str] = &["status", "--short"];
    assert_eq!(proof_of_git(&[read], &contained).await, (None, Some(CallProof::Unchanged)));
}

#[tokio::test]
async fn a_commit_and_an_add_are_git_changed() {
    let contained = Reach::Contained(Vec::new());
    let commit: &[&str] = &["commit", "-q", "--allow-empty", "-m", "x"];
    assert_eq!(proof_of_git(&[commit], &contained).await, (None, Some(CallProof::GitChanged)));
    // NOTE: the index is part of the git stamp, so `git add` keeps its own row.
    let add: &[&str] = &["add", "b.txt"];
    assert_eq!(proof_of_git(&[add], &contained).await, (None, Some(CallProof::GitChanged)));
}

#[tokio::test]
async fn a_clone_into_the_root_is_uncovered() {
    let contained = Reach::Contained(Vec::new());
    let clone: &[&str] = &["clone", "-q", ".", "vendor/self"];
    assert_eq!(proof_of_git(&[clone], &contained).await, (None, Some(CallProof::Uncovered)));
}

#[tokio::test]
async fn a_call_that_could_write_outside_the_compared_roots_is_uncovered() {
    let outside = Reach::Contained(vec![PathBuf::from("/var/tmp/elsewhere")]);
    assert_eq!(proof_of_git(&[], &outside).await, (None, Some(CallProof::Uncovered)));
    assert_eq!(proof_of_git(&[], &Reach::Unconfined).await, (None, Some(CallProof::Uncovered)));
}

#[tokio::test]
async fn the_git_dir_of_a_root_counts_as_compared() {
    let (_temp, snapshots, call, repo) = in_repository(Settings::default()).await;
    let before = snapshots.before_call(&call, &[]).await;
    let reach = Reach::Contained(vec![repo.join(".git"), repo.join("new")]);
    assert_eq!(snapshots.after_call(before, &reach).await, (None, Some(CallProof::Unchanged)));
}

#[tokio::test]
async fn snapshots_off_say_off_on_every_call() {
    let mut settings = Settings::default();
    settings.snapshot.enabled = false;
    let (_temp, snapshots, call, _) = in_repository(settings).await;
    let before = snapshots.before_call(&call, &[]).await;
    let after = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
    assert_eq!(after, (None, Some(CallProof::Off)));
    assert_eq!(snapshots.tool_proof(&call).await, Some(CallProof::Off));
}

#[tokio::test]
async fn a_root_over_max_files_is_too_large_and_a_later_read_says_so() {
    let mut settings = Settings::default();
    settings.snapshot.max_files = 1;
    let (_temp, snapshots, call, repo) = in_repository(settings).await;
    std::fs::write(repo.join("b.txt"), "b\n").unwrap();
    assert_eq!(snapshots.tool_proof(&call).await, None, "no snapshot ran yet");
    let before = snapshots.before_call(&call, &[]).await;
    let after = snapshots.after_call(before, &Reach::Contained(Vec::new())).await;
    assert_eq!(after, (None, Some(CallProof::TooLarge)));
    assert_eq!(snapshots.tool_proof(&call).await, Some(CallProof::TooLarge));
}

/// A contained call with a grant that reaches past the files (a socket, the whole bus,
/// the network, the keyring) could change a state that no snapshot holds: no proof. A
/// write grant adds its path, and a grant that only reads (the network view, the bus
/// view) keeps the call contained.
#[test]
fn a_grant_past_the_files_takes_the_proof_away() {
    let roots = [PathBuf::from("/p/app")];
    let socket = Grant::Socket { path: PathBuf::from("/run/docker.sock") };
    let bus = Grant::Bus { bus: BusKind::Session };
    for grant in [socket, bus, Grant::OpenNetwork, Grant::Keyring] {
        assert!(
            matches!(reach(true, &roots, std::slice::from_ref(&grant)), Reach::Unconfined),
            "{grant:?}"
        );
    }
    let write = Grant::Write { path: PathBuf::from("/var/tmp/out") };
    let views = [
        write,
        Grant::NetView,
        Grant::BusFilter { bus: BusKind::Session },
        Grant::BusFilter { bus: BusKind::System },
    ];
    let Reach::Contained(paths) = reach(true, &roots, &views) else {
        panic!("a write, the network view and the bus views stay contained");
    };
    assert_eq!(paths, [PathBuf::from("/p/app"), PathBuf::from("/var/tmp/out")]);
    assert!(matches!(reach(false, &roots, &[]), Reach::Unconfined));
}

/// D22: the entries that only `efr undo --force` reverts count the roots and the home
/// files of the changes row together, the first is the first in the row's order, and
/// `plain` is the rest of the row.
#[test]
fn the_forced_entries_count_the_roots_and_the_home_files_of_the_row() {
    let file = |path: &str| FileChange {
        path: path.to_owned(),
        kind: ChangeKind::Modified,
        from: None,
        added: 1,
        removed: 1,
        binary: false,
        uncounted: false,
    };
    let row = FileChanges::from_files(
        ["main.rs", "lib.rs", "notes.txt", "~/notes.md"].map(file).to_vec(),
    );
    let roots = FileChanges::from_files(vec![file("notes.txt")]);

    let both = forced_files(Some(roots.clone()), vec![file("~/notes.md")], Some(&row));
    let expected = ForcedFiles { count: 2, first: "notes.txt".to_owned(), plain: 2 };
    assert_eq!(both.as_deref(), Some(&expected));
    let home = forced_files(None, vec![file("~/notes.md")], Some(&row));
    let expected = ForcedFiles { count: 1, first: "~/notes.md".to_owned(), plain: 3 };
    assert_eq!(home.as_deref(), Some(&expected));
    let all = FileChanges::from_files(vec![file("notes.txt")]);
    let only = forced_files(Some(roots), Vec::new(), Some(&all));
    let expected = ForcedFiles { count: 1, first: "notes.txt".to_owned(), plain: 0 };
    assert_eq!(only.as_deref(), Some(&expected), "no plain entry: no hint");
    assert_eq!(forced_files(None, Vec::new(), Some(&row)), None);
}
