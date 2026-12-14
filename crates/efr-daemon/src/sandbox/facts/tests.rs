//! The facts of a shell call: targets, programs and real paths.

use std::path::PathBuf;

use efr_permissions::{FactRequest, TargetKind};
use jiff::Timestamp;

use super::{FactInput, collect, resolve_program};

#[tokio::test]
async fn targets_parents_and_programs_are_collected() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let project = home.join("p");
    std::fs::create_dir_all(project.join("src")).unwrap();
    std::fs::write(project.join("src/a.rs"), "").unwrap();
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(bin.join("tool"), "").unwrap();
    // A file of a builtin's name: where the shell finds the program, its builtin runs.
    std::fs::write(bin.join("printf"), "").unwrap();
    let mut request = FactRequest::default();
    request.targets = vec![project.join("new/dir/file"), project.join("src")];
    request.programs = ["tool", "./src/a.rs", "missing", ":", "printf"].map(str::to_owned).to_vec();
    request.builtins = vec![":".to_owned(), "printf".to_owned()];
    let writes = [project.join("out.txt")];
    let input = FactInput {
        request: &request,
        writes: &writes,
        command_dir: Some(&project),
        shell_path: &format!("relative:{}", bin.display()),
        turn_start: Timestamp::UNIX_EPOCH,
    };
    let facts = collect(&input).await;
    assert_eq!(
        facts.targets,
        [
            (project.join("new/dir/file"), None),
            (project.join("new/dir"), None),
            (project.join("new"), None),
            (project.clone(), Some(TargetKind::Dir)),
            (project.join("src"), Some(TargetKind::Dir)),
            (project.join("out.txt"), None),
        ]
    );
    assert_eq!(
        facts.programs,
        [
            ("tool".to_owned(), Some(bin.join("tool")), true),
            ("./src/a.rs".to_owned(), Some(project.join("src/a.rs")), true),
            ("missing".to_owned(), None, false),
            (":".to_owned(), Some(PathBuf::from("builtin")), false),
            ("printf".to_owned(), Some(PathBuf::from("builtin")), false),
        ]
    );
}

/// H08: efrd asks the kind of every target of an exit, not only of a write, so the
/// record of a socket need of a missing path says `exists: false`.
#[tokio::test]
async fn a_missing_socket_of_needs_has_the_fact_that_it_is_missing() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let there = home.join("there.sock");
    let _listener = std::os::unix::net::UnixListener::bind(&there).unwrap();
    let missing = home.join("gone/app.sock");
    let needs = efr_protocol::Needs {
        sockets: vec![missing.display().to_string(), there.display().to_string()],
        ..efr_protocol::Needs::default()
    };
    let locations = efr_permissions::Locations::new(&home).unwrap();
    let request = FactRequest::default().with_needs(Some(&needs), Some(&home), &locations);
    let input = FactInput {
        request: &request,
        writes: &[],
        command_dir: Some(&home),
        shell_path: "",
        turn_start: Timestamp::UNIX_EPOCH,
    };
    let facts = collect(&input).await;
    assert_eq!(facts.target(&missing), Some(None));
    assert_eq!(facts.target(&home.join("gone")), Some(None));
    assert_eq!(facts.target(&there), Some(Some(TargetKind::Other)));
}

#[test]
fn a_program_resolves_through_absolute_path_entries_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    std::fs::write(root.join("x"), "").unwrap();
    assert_eq!(resolve_program("x", None, &root.display().to_string()), Some(root.join("x")));
    assert_eq!(resolve_program("x", None, "relative"), None);
    assert_eq!(resolve_program("./x", None, ""), None, "no start dir, no answer");
    assert_eq!(
        resolve_program(&root.join("x").display().to_string(), None, ""),
        Some(root.join("x"))
    );
    let _: PathBuf = root;
}

/// A job can set the modification time (mtime) of a program back (`touch -d`), but not
/// its change time (ctime): the program still counts as changed.
#[test]
fn program_with_mtime_set_back_counts_as_changed() {
    let dir = tempfile::tempdir().unwrap();
    let program = dir.path().join("tool");
    std::fs::write(&program, "#!/bin/sh\n").unwrap();
    let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(946_684_800);
    std::fs::File::options().write(true).open(&program).unwrap().set_modified(old).unwrap();
    let hour = jiff::SignedDuration::from_hours(1);
    assert!(super::changed_since(&program, Timestamp::now() - hour));
    assert!(!super::changed_since(&program, Timestamp::now() + hour));
}

#[tokio::test]
async fn real_paths_fact_follows_links() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().canonicalize().unwrap();
    let real = home.join("dotfiles/notes");
    std::fs::create_dir_all(&real).unwrap();
    std::os::unix::fs::symlink(&real, home.join("notes")).unwrap();
    std::fs::write(real.join("a.txt"), "").unwrap();
    // A link to nothing: a write through it lands where it points, which efrd does
    // not know, so it gives no fact.
    std::os::unix::fs::symlink(home.join("gone/x"), home.join("dangling")).unwrap();
    let mut request = FactRequest::default();
    request.real_paths = vec![
        home.join("notes/a.txt"),
        home.join("notes/new/b.txt"),
        home.join("plain/c.txt"),
        home.join("dangling"),
        home.join("dangling/y"),
        PathBuf::from("relative/z"),
    ];
    let input = FactInput {
        request: &request,
        writes: &[],
        command_dir: None,
        shell_path: "",
        turn_start: Timestamp::UNIX_EPOCH,
    };
    let facts = collect(&input).await;
    assert_eq!(
        facts.real_paths,
        vec![
            (home.join("notes/a.txt"), real.join("a.txt")),
            (home.join("notes/new/b.txt"), real.join("new/b.txt")),
            (home.join("plain/c.txt"), home.join("plain/c.txt")),
        ]
    );
}
