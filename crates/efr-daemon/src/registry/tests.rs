use std::path::{Path, PathBuf};
use std::time::Duration;

use efr_protocol::{ProjectId, TurnId};
use efr_scope::Registry;
use efr_stdx::time::Clock as _;
use efr_test_support::TestClock;
use pretty_assertions::assert_eq;

use super::{ProjectRegistry, adds_root};
use crate::full::FullTurns;

fn id(n: u128) -> ProjectId {
    ProjectId::from_uuid(uuid::Uuid::from_u128(n))
}

/// A registry of `(id, root, name)`.
fn registry(projects: &[(u128, &str, Option<&str>)]) -> Registry {
    let mut registry = Registry::empty();
    for (n, root, name) in projects {
        registry.register(id(*n), *root, name.map(str::to_owned)).unwrap();
    }
    registry
}

#[test]
fn a_new_project_a_move_or_a_wider_root_adds_a_root_and_nothing_else_does() {
    let running = registry(&[(1, "/p/app", Some("app")), (2, "/p/lib", None)]);
    let cases = [
        ("the same", registry(&[(1, "/p/app", Some("app")), (2, "/p/lib", None)]), false),
        ("a removed project", registry(&[(1, "/p/app", Some("app"))]), false),
        ("a new name", registry(&[(1, "/p/app", Some("web")), (2, "/p/lib", None)]), false),
        ("no project", Registry::empty(), false),
        (
            "a new project",
            registry(&[(1, "/p/app", None), (2, "/p/lib", None), (3, "/x", None)]),
            true,
        ),
        ("a moved project", registry(&[(1, "/p/web", Some("app")), (2, "/p/lib", None)]), true),
        ("a wider root", registry(&[(1, "/p", Some("app")), (2, "/p/lib", None)]), true),
        ("a project below a root", registry(&[(1, "/p/app", None), (3, "/p/app/sub", None)]), true),
    ];
    for (case, next, adds) in cases {
        assert_eq!(adds_root(&running, &next), adds, "{case}");
    }
}

/// A registry over the file `file` that runs `running`, held when `held`.
fn over(
    file: &Path,
    running: Registry,
    held: bool,
    full: &FullTurns,
    clock: &TestClock,
) -> ProjectRegistry {
    ProjectRegistry::new(file.to_path_buf(), running, held, full.clone(), clock.shared())
}

/// A registry file with the project `/p/app`, and one with `/p/new` too.
fn files() -> (tempfile::TempDir, PathBuf, Registry, Registry) {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("projects.toml");
    let running = registry(&[(1, "/p/app", Some("app"))]);
    let added = registry(&[(1, "/p/app", Some("app")), (2, "/p/new", None)]);
    added.save(&file).unwrap();
    (dir, file, running, added)
}

#[test]
fn a_file_that_adds_a_root_shows_only_with_no_hold_and_no_full_work() {
    let (_dir, file, running, added) = files();
    let clock = TestClock::new();
    let full = FullTurns::default();

    let free = over(&file, running.clone(), false, &full, &clock);
    assert_eq!(free.read_now().unwrap(), added, "no hold and no full work: the file");

    let held = over(&file, running.clone(), true, &full, &clock);
    assert_eq!(held.read_now().unwrap(), running, "a held change: the registry that runs");

    let turn = TurnId::from_uuid(uuid::Uuid::from_u128(5));
    full.begin_turn(turn);
    assert_eq!(free.read_now().unwrap(), running, "full work runs");
    full.end_turn(turn, clock.now());
    assert_eq!(free.read_now().unwrap(), running, "the watcher has not reloaded yet");
    clock.advance(Duration::from_secs(3));
    assert_eq!(free.read_now().unwrap(), added, "after the grace of the end of the work");
    assert_eq!(free.running(), running, "a read never changes what runs");
}

#[test]
fn a_file_that_adds_no_root_shows_also_while_a_change_is_held() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("projects.toml");
    let running = registry(&[(1, "/p/app", Some("app")), (2, "/p/lib", None)]);
    let narrowed = registry(&[(1, "/p/app", Some("web"))]);
    narrowed.save(&file).unwrap();
    let full = FullTurns::default();
    full.begin_turn(TurnId::from_uuid(uuid::Uuid::from_u128(5)));

    let held = over(&file, running, true, &full, &TestClock::new());

    assert_eq!(held.read_now().unwrap(), narrowed);
}

#[tokio::test]
async fn a_change_compares_the_file_with_what_runs_and_settle_replaces_it() {
    let (_dir, file, running, added) = files();
    let registry = over(&file, running.clone(), false, &FullTurns::default(), &TestClock::new());

    let change = registry.change().await;
    assert!(change.adds);
    assert_eq!((&change.file, &change.running), (&added, &running));
    assert_eq!(change.while_held(), running, "a held change keeps what runs");
    let change = registry.change().await;
    registry.settle(change.file, false);

    assert_eq!(registry.running(), added);
    assert!(!registry.change().await.adds);
}

#[tokio::test]
async fn a_registry_that_cannot_be_read_registers_no_project() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("projects.toml");
    std::fs::write(&file, "not toml [").unwrap();
    let registry = ProjectRegistry::of_file(file);

    assert!(registry.read().await.is_err());
    assert_eq!(registry.current().await, Registry::empty());
    assert_eq!(registry.change().await.file, Registry::empty());
}

/// The files below `dir`, in a stable order.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// True for a file of tests, which may read a registry file that a test wrote.
fn is_test(path: &Path) -> bool {
    path.file_name().is_some_and(|name| name == "tests.rs" || name == "testing.rs")
        || path.components().any(|part| part.as_os_str() == "tests")
}

#[test]
fn no_other_file_of_efrd_reads_the_registry_file() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    sources(&src, &mut files);
    // NOTE: `registry.rs` is the reader; `reload/kept.rs` reads the copy that it keeps
    // in the state dir. The others may name the file in one way each: `projects.rs`
    // opens it only to change it, `run.rs` takes its path, and `reload/watcher.rs`
    // watches its name.
    let allowed = [src.join("registry.rs"), src.join("reload/kept.rs")];
    let named: [(&str, &str); 3] = [
        ("projects.rs", "RegistryEdit::open("),
        ("run.rs", "Registry::path_in("),
        ("reload/watcher.rs", "REGISTRY_FILE"),
    ];
    let reads = [
        "Registry::load(",
        ".with_registry(",
        "RegistryEdit::open(",
        "Registry::path_in(",
        "REGISTRY_FILE",
        "RegistryFile",
    ];
    let readers: Vec<String> = files
        .iter()
        .filter(|path| !is_test(path) && !allowed.contains(path))
        .filter_map(|path| {
            let text = std::fs::read_to_string(path).unwrap();
            let name = path.strip_prefix(&src).unwrap().display().to_string();
            let found = reads.iter().find(|read| {
                text.contains(*read)
                    && !named.iter().any(|(file, allowed)| name == *file && allowed == *read)
            })?;
            Some(format!("{name}: {found}"))
        })
        .collect();

    assert!(files.len() > 100, "the walk found the sources: {}", files.len());
    assert_eq!(readers, Vec::<String>::new());
}
