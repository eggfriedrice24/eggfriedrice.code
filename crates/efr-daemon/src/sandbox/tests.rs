//! The sandbox service: the launcher's copy, the probe's status and its event, and the
//! call dir of a prepared call. The launcher is a script that answers the probe from a
//! file, so no kernel sandbox runs here.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_config::Settings;
use efr_conversation::CallContext;
use efr_permissions::{Approver, Engine, ExitNeed, Locations, WriteBind};
use efr_protocol::{
    CallId, ConversationId, DesktopEnv, DesktopKind, Event, ExitKind, ExitSource, Grant, Launch,
    ProjectId, Scope, TurnId,
};
use efr_sandbox::{
    DesktopSocket, JobPlan, Mask, MaskKind, MountSnapshot, ProbeFailure, ProbeReport, SandboxSpec,
    SpecLaunch, parse_mountinfo, parse_nonce_hex,
};
use efr_scope::{Git, Home};
use efr_stdx::paths::Dirs;
use efr_test_support::{TestClock, TestRng, TestStore};

use super::{
    HostFacts, JobInput, MOUNT_VIEW_FAILED, NOT_PROBED, PrepareInput, ProbeAsk, SandboxService,
    Seams, ServiceParts, path_variables,
};
use crate::registry::ProjectRegistry;

/// efrd copies only a drop-in file that root owns: a test cannot make one, so this
/// checks that the user's own file, a dir and a missing dir give no copy.
#[test]
fn ssh_drop_ins_copy_no_file_that_the_user_owns() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("10-mine.conf"), "Host x\n").unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    assert!(super::ssh_drop_ins(dir.path()).is_empty());
    assert!(super::ssh_drop_ins(&dir.path().join("missing")).is_empty());
}

/// The copy of ssh's system config for a proxy call: the file's bytes, then the block
/// with efr's `ProxyCommand`, last, so a value of the user's config wins.
#[test]
fn ssh_proxy_config_appends_the_proxy_command_last() {
    let dir = tempfile::tempdir().unwrap();
    let config = dir.path().join("ssh_config");
    let launcher = Path::new("/run/user/1000/efr-sbx/efr-sbx");
    std::fs::write(&config, "Include /etc/ssh/ssh_config.d/*.conf").unwrap();
    let bytes = super::ssh_proxy_config(&config, launcher).unwrap();
    assert_eq!(
        String::from_utf8(bytes).unwrap(),
        "Include /etc/ssh/ssh_config.d/*.conf\n\n\
         # efr: in the sandbox, ssh reaches a host only through the proxy of efr.\n\
         Host *\n    ProxyCommand /run/user/1000/efr-sbx/efr-sbx connect %h %p\n"
    );
    // A link counts by its target.
    let link = dir.path().join("link");
    std::os::unix::fs::symlink(&config, &link).unwrap();
    assert!(super::ssh_proxy_config(&link, launcher).is_some());
    // No copy: a launcher path that the line cannot carry, a missing file, a dir, and a
    // file over the cap.
    for odd in ["/run/user/a b/efr-sbx", "/run/user/%h/efr-sbx", "/run/user/\"/efr-sbx"] {
        assert_eq!(super::ssh_proxy_config(&config, Path::new(odd)), None, "{odd}");
    }
    assert_eq!(super::ssh_proxy_config(&dir.path().join("missing"), launcher), None);
    assert_eq!(super::ssh_proxy_config(dir.path(), launcher), None);
    let big = dir.path().join("big");
    std::fs::write(&big, vec![b'#'; 64 * 1024 + 1]).unwrap();
    assert_eq!(super::ssh_proxy_config(&big, launcher), None);
}

/// A `$NAME` of a `needs` path expands only to a value that is an absolute path, of a
/// name that does not look like a secret: a token never becomes a path.
#[test]
fn only_a_path_of_a_harmless_name_fills_in_a_needs_variable() {
    let env = b"SSH_AUTH_SOCK=/tmp/ssh-x/agent.1\0GH_TOKEN=/looks/like/a/path\0\
                RELATIVE=sock\0OTHER=/not/asked\0EMPTY=\0";
    let names: Vec<String> =
        ["SSH_AUTH_SOCK", "GH_TOKEN", "RELATIVE", "EMPTY", "MISSING"].map(str::to_owned).to_vec();
    assert_eq!(
        path_variables(env, &names),
        [("SSH_AUTH_SOCK".to_owned(), PathBuf::from("/tmp/ssh-x/agent.1"))]
    );
}

/// r017 A6: a session bus counts only when its address names a socket that exists, so a
/// `needs.bus session` on a machine whose bus is gone fails before the review.
#[test]
fn only_a_socket_that_exists_counts_as_a_bus() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("bus");
    let _listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    let file = dir.path().join("file");
    std::fs::write(&file, b"").unwrap();
    assert!(super::is_socket(Some(&socket)));
    assert!(!super::is_socket(Some(&dir.path().join("no-bus"))));
    assert!(!super::is_socket(Some(&file)));
    assert!(!super::is_socket(Some(dir.path())));
    assert!(!super::is_socket(None));
}

struct Fixture {
    _dir: tempfile::TempDir,
    root: PathBuf,
    home: PathBuf,
    dirs: Dirs,
    store: TestStore,
    /// The file whose text the fake launcher prints as its report.
    report: PathBuf,
    /// One line per probe the fake launcher answered.
    probes: PathBuf,
}

impl Fixture {
    async fn new() -> Fixture {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let home = root.join("home");
        let dirs =
            Dirs::new(root.join("c"), root.join("d"), root.join("s"), root.join("r")).unwrap();
        for made in [&home.join("p/app"), &dirs.config().to_path_buf(), &root.join("lib")] {
            std::fs::create_dir_all(made).unwrap();
        }
        let report = root.join("report.json");
        let probes = root.join("probes");
        let script = format!(
            "#!/bin/sh\necho \"$1\" >> '{}'\ncat '{}'\n",
            probes.display(),
            report.display()
        );
        let launcher = root.join("lib/efr-sbx");
        std::fs::write(&launcher, script).unwrap();
        std::fs::set_permissions(&launcher, std::fs::Permissions::from_mode(0o755)).unwrap();
        let store = TestStore::open(TestClock::new().shared()).await.unwrap();
        let fixture = Fixture { _dir: dir, root, home, dirs, store, report, probes };
        fixture.answer(&ProbeReport {
            bwrap: Some("/usr/bin/bwrap".into()),
            landlock_abi: Some(10),
            ..ProbeReport::default()
        });
        fixture
    }

    fn answer(&self, report: &ProbeReport) {
        std::fs::write(&self.report, report.to_json().unwrap()).unwrap();
    }

    fn probes(&self) -> usize {
        std::fs::read_to_string(&self.probes).unwrap_or_default().lines().count()
    }

    async fn service(&self) -> SandboxService {
        let clock = TestClock::new().shared();
        SandboxService::new(ServiceParts {
            dirs: self.dirs.clone(),
            home: Home::new(&self.home).unwrap(),
            host: HostFacts {
                path: "/usr/bin:/bin".to_owned(),
                user_runtime: self.root.join("xrt"),
                ..HostFacts::default()
            },
            source: Some(self.root.join("lib/efr-sbx")),
            seams: Seams::default(),
            registry: ProjectRegistry::of_file(self.dirs.config().join("projects.toml")),
            writer: self.store.writer().clone(),
            clock: Arc::clone(&clock),
            rng: Arc::new(TestRng::new(3)),
            git: Git::new(clock).isolated(),
            programs: Default::default(),
        })
        .await
    }
}

fn unavailable_events(events: &[efr_protocol::EventEnvelope]) -> Vec<String> {
    events
        .iter()
        .filter_map(|envelope| match &envelope.event {
            Event::SandboxUnavailable { reason } => Some(reason.clone()),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn probe_failure_marks_unavailable() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let status = service.status();
    assert_eq!(status.borrow().reason.as_deref(), Some(NOT_PROBED));
    // The copy lies in efr's runtime root, read-only, and is what runs.
    let copy = fixture.dirs.runtime().join("bin/efr-sbx");
    assert_eq!(std::fs::metadata(&copy).unwrap().permissions().mode() & 0o777, 0o500);

    let settings = Settings::default();
    service.probe(&settings).await;
    assert!(status.borrow().available, "{:?}", *status.borrow());
    assert_eq!(fixture.probes(), 1);

    let failure = ProbeFailure::UsernsOff;
    fixture.answer(&ProbeReport { failure: Some(failure.clone()), ..ProbeReport::default() });
    service.probe(&settings).await;
    let now = status.borrow().clone();
    assert!(!now.available);
    assert_eq!(now.reason, Some(failure.reason()));
    // The same failure again records nothing new.
    service.probe(&settings).await;
    let events = fixture.store.events().await.unwrap();
    assert_eq!(unavailable_events(&events), [failure.reason()]);
    // Turned off, the launcher is not asked.
    let mut off = Settings::default();
    off.sandbox.enabled = false;
    service.probe(&off).await;
    assert_eq!(fixture.probes(), 3);
    assert_eq!(status.borrow().reason.as_deref(), Some("sandbox.enabled = false"));
}

#[tokio::test]
async fn a_changed_launcher_is_refused_until_a_restart_copies_it() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    std::fs::write(fixture.root.join("lib/efr-sbx"), "#!/bin/sh\necho changed\n").unwrap();
    service.probe(&Settings::default()).await;
    assert_eq!(service.current().reason, Some(ProbeFailure::LauncherMismatch.reason()),);
    let paths = service.paths().await;
    assert_eq!(paths.launcher_sha256_ok, Some(false));
    assert_eq!(paths.launcher, Some(fixture.dirs.runtime().join("bin/efr-sbx")));
    assert_eq!(paths.runtime, fixture.dirs.runtime().join("sbx"));
    assert_eq!(paths.state, fixture.dirs.state().join("sandbox"));
}

fn call(fixture: &Fixture, launch: Launch, exits: Vec<ExitNeed>) -> CallContext {
    call_n(fixture, 3, launch, exits)
}

/// The call `n` of the conversation.
fn call_n(fixture: &Fixture, n: u128, launch: Launch, exits: Vec<ExitNeed>) -> CallContext {
    let id = |n: u128| uuid::Uuid::from_u128(n);
    CallContext::new(
        ConversationId::from_uuid(id(1)),
        TurnId::from_uuid(id(2)),
        CallId::from_uuid(id(n)),
        fixture.home.join("p/app"),
        fixture.dirs.data().join("scratch/x"),
    )
    .with_scope(Scope::Project(ProjectId::from_uuid(id(9))))
    .with_launch(launch)
    .with_exits(exits)
}

#[tokio::test]
async fn a_prepared_call_has_a_private_call_dir_with_its_spec_and_nonce() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    let locations = Locations::new(&fixture.home)
        .unwrap()
        .with_project(ProjectId::from_uuid(uuid::Uuid::from_u128(9)), fixture.home.join("p/app"))
        .unwrap();
    let engine = Engine::with_defaults(locations);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };

    let before = service.prepare(&call(&fixture, Launch::contained(), Vec::new()), &input).await;
    assert!(matches!(before, Err(crate::DaemonError::SandboxUnavailable { .. })), "{before:?}");

    service.probe(&settings).await;
    let target = fixture.home.join("notes.txt");
    let launch = Launch::Contained { grants: vec![Grant::Write { path: target.clone() }] };
    let need = make_file_need(&target);
    let prepared = service.prepare(&call(&fixture, launch, vec![need]), &input).await.unwrap();
    let dir = &prepared.run.dir;
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(dir), 0o700);
    assert_eq!(mode(&dir.join("spec.json")), 0o600);
    assert_eq!(mode(&dir.join("nonce")), 0o600);
    let nonce = std::fs::read_to_string(dir.join("nonce")).unwrap();
    assert_eq!(parse_nonce_hex(&nonce), Some(prepared.run.nonce));
    let spec = SandboxSpec::from_json(&std::fs::read(dir.join("spec.json")).unwrap()).unwrap();
    assert_eq!(spec.launch, SpecLaunch::Contained);
    assert_eq!(spec.grants, [Grant::Write { path: target.clone() }]);
    assert_eq!(spec.runtime.call_dir, *dir);
    assert_eq!(spec.runtime.launcher, fixture.dirs.runtime().join("bin/efr-sbx"));
    assert_eq!(spec.write_roots[0].path, fixture.home.join("p/app"));
    assert!(target.is_file(), "efrd made the target that the grant binds");
    let made: Vec<&Path> = prepared.made.iter().map(|made| made.path.as_path()).collect();
    assert_eq!(made, [target.as_path()]);
    assert_eq!(prepared.projects, [fixture.home.join("p/app")]);
    assert_eq!(prepared.started, dir.join("started"));
    // The same call id cannot be prepared twice: its files exist. efrd makes the
    // targets last, so the call that does not start makes none.
    drop(prepared);
    let other = fixture.home.join("other.txt");
    let launch = Launch::Contained { grants: vec![Grant::Write { path: other.clone() }] };
    let twice = call(&fixture, launch, vec![make_file_need(&other)]);
    assert!(service.prepare(&twice, &input).await.is_err());
    assert!(!other.exists(), "a call that does not start leaves no target");
}

/// efrd says what a new protected path does from the floors of the spec that it wrote
/// for the call: an autostart dir and a shell startup file get their kinds; a git change,
/// a path that is no floor and a call dir with no spec get none (r017 slice 2, D25).
#[tokio::test]
async fn efrd_names_what_a_new_protected_path_does_from_the_spec_of_the_call() {
    use efr_protocol::{FLOOR_CREATED, PathDoes, SurfaceChange};
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    let engine = project_engine(&fixture);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };
    service.probe(&settings).await;
    let prepared =
        service.prepare(&call(&fixture, Launch::contained(), Vec::new()), &input).await.unwrap();
    let change = |path: PathBuf, rule: &str| SurfaceChange {
        path,
        rule: rule.to_owned(),
        key: None,
        quarantined: true,
        does: None,
        dir: false,
    };
    let floor = |path: &str| change(fixture.home.join(path), FLOOR_CREATED);
    let mut changes = vec![
        floor(".config/autostart"),
        floor(".zshrc"),
        floor("p/app/no-floor"),
        change(fixture.home.join("p/app/.git/hooks/pre-commit"), "hook_planted"),
    ];
    super::quarantine::mark_floors(&prepared.run.dir, &mut changes).await;
    let does: Vec<Option<PathDoes>> = changes.iter().map(|change| change.does).collect();
    assert_eq!(does, [Some(PathDoes::Autostart), Some(PathDoes::ShellStartup), None, None]);
    assert_eq!(changes[0].what(), "a program in it runs at login");
    // A kind that is there stays; a call dir with no spec leaves the rest absent.
    let mut changes = vec![floor(".config/autostart"), floor(".zshrc")];
    changes[1].does = Some(PathDoes::ToolConfig);
    super::quarantine::mark_floors(&fixture.home.join("p/app"), &mut changes).await;
    assert_eq!(changes[0].does, None);
    assert_eq!(changes[1].does, Some(PathDoes::ToolConfig));
    prepared.not_started().await;
}

/// The exit of a `needs.write` of the missing file `target`, which efrd makes.
fn make_file_need(target: &Path) -> ExitNeed {
    ExitNeed {
        kind: ExitKind::Write,
        grants: vec![Grant::Write { path: target.to_path_buf() }],
        part: "echo hi > ~/notes.txt".into(),
        approver: Approver::Classifier,
        names: Vec::new(),
        hosts: Vec::new(),
        backup_before_write: false,
        source: ExitSource::Predicted,
        target: Some(target.to_path_buf()),
        bind: Some(WriteBind::MakeFile),
        link: None,
        copies: Vec::new(),
        covered: None,
        notes: Vec::new(),
        project_env: false,
    }
}

/// When efrd cannot make one target of a call, the call does not start, and the
/// targets that it made before go again, with the call dir.
#[tokio::test]
async fn a_target_that_cannot_be_made_leaves_no_other_target() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    let engine = Engine::with_defaults(Locations::new(&fixture.home).unwrap());
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };
    service.probe(&settings).await;
    let made = fixture.home.join("made.txt");
    let missing = fixture.home.join("missing/out.txt");
    let grants = vec![Grant::Write { path: made.clone() }, Grant::Write { path: missing.clone() }];
    let needs = vec![make_file_need(&made), make_file_need(&missing)];
    let both = call(&fixture, Launch::Contained { grants }, needs);
    let failed = service.prepare(&both, &input).await;
    assert!(matches!(failed, Err(crate::DaemonError::Io { ref path, .. }) if *path == missing));
    assert!(!made.exists(), "the target that efrd made first goes again");
    // The same call id can be prepared again: its call dir went.
    let again = service.prepare(&call(&fixture, Launch::Unsandboxed, Vec::new()), &input).await;
    assert!(again.is_ok(), "{again:?}");
}

#[tokio::test]
async fn a_desktop_grant_binds_the_socket_of_the_prompts_terminal() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = Engine::with_defaults(Locations::new(&fixture.home).unwrap());
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };
    let instance = fixture.root.join("xrt/hypr/abc_1760000000_1");
    std::fs::create_dir_all(&instance).unwrap();
    let _listener = std::os::unix::net::UnixListener::bind(instance.join(".socket.sock")).unwrap();
    let launch =
        Launch::Contained { grants: vec![Grant::Desktop { desktop: DesktopKind::Hyprland }] };
    let conversation = ConversationId::from_uuid(uuid::Uuid::from_u128(1));

    // efrd's own start environment names no Hyprland, and no prompt sent one. The facts
    // of a call read the same lookup before the review (r017 A6).
    assert!(service.desktop_socket(conversation, DesktopKind::Hyprland).is_err());
    assert!(!service.has_session_bus(), "the fixture's machine has no session bus");
    let refused = service.prepare(&call(&fixture, launch.clone(), Vec::new()), &input).await;
    let Err(error) = refused else { panic!("refused: {refused:?}") };
    assert_eq!(
        efr_stdx::with_causes(&error),
        "the sandbox could not plan the call: efr found no Hyprland session in the terminal of \
         this prompt"
    );

    let desktop = DesktopEnv {
        hyprland_instance_signature: Some("abc_1760000000_1".to_owned()),
        ..DesktopEnv::default()
    };
    service.set_desktop(conversation, Some(&desktop));
    assert!(service.desktop_socket(conversation, DesktopKind::Hyprland).is_ok());
    let prepared = service.prepare(&call(&fixture, launch, Vec::new()), &input).await.unwrap();
    let spec = SandboxSpec::from_json(&std::fs::read(prepared.run.dir.join("spec.json")).unwrap())
        .unwrap();
    assert_eq!(
        spec.runtime.desktops,
        [DesktopSocket {
            desktop: DesktopKind::Hyprland,
            path: instance.join(".socket.sock"),
            value: "abc_1760000000_1".to_owned(),
        }]
    );
}

/// The grants for the note of a failed call and the start answer of a job name the
/// registered project that the call named and may write with
/// `sandbox.write_projects = "named"`; with `"turn"` it cannot write it, and with
/// `"all"` every call may write every project (efr's r017 plan, A7).
#[tokio::test]
async fn the_grants_for_the_note_name_the_projects_that_the_call_named() {
    let fixture = Fixture::new().await;
    let lib = fixture.home.join("p/lib");
    std::fs::create_dir_all(&lib).unwrap();
    let registry = format!(
        "[[project]]\nid = \"{}\"\nroot = \"{}\"\n\n[[project]]\nid = \"{}\"\nroot = \"{}\"\n",
        ProjectId::from_uuid(uuid::Uuid::from_u128(9)),
        fixture.home.join("p/app").display(),
        ProjectId::from_uuid(uuid::Uuid::from_u128(10)),
        lib.display(),
    );
    std::fs::write(fixture.dirs.config().join("projects.toml"), registry).unwrap();
    let service = fixture.service().await;
    let engine = project_engine(&fixture);
    let mut settings = Settings::default();
    service.probe(&settings).await;
    let mut grants = Vec::new();
    for (n, write_projects) in [
        (3, efr_config::WriteProjects::Named),
        (4, efr_config::WriteProjects::Turn),
        (5, efr_config::WriteProjects::All),
    ] {
        settings.sandbox.write_projects = write_projects;
        let input = PrepareInput {
            settings: &settings,
            engine: &engine,
            named_paths: vec![lib.join("out.txt")],
            mount_view: false,
            reach: None,
            probe: ProbeAsk::default(),
        };
        let call = call_n(&fixture, n, Launch::contained(), Vec::new());
        let prepared = service.prepare(&call, &input).await.unwrap();
        grants.push(prepared.run.grants.clone());
    }
    assert_eq!(grants, [vec![Grant::Write { path: lib }], Vec::new(), Vec::new()]);
}

/// The engine of the fixture's project.
fn project_engine(fixture: &Fixture) -> Engine {
    let locations = Locations::new(&fixture.home)
        .unwrap()
        .with_project(ProjectId::from_uuid(uuid::Uuid::from_u128(9)), fixture.home.join("p/app"))
        .unwrap();
    Engine::with_defaults(locations)
}

/// The times that the fake launcher ran as the `statvfs` helper.
fn statvfs_runs(fixture: &Fixture) -> usize {
    let runs = std::fs::read_to_string(&fixture.probes).unwrap_or_default();
    runs.lines().filter(|line| *line == "statvfs").count()
}

/// Checks the two files of the mount view in `dir`: private, the table of efrd's
/// mount namespace, and the sizes.
fn assert_mount_files(dir: &Path) {
    let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&dir.join("mounts")), 0o600);
    assert_eq!(mode(&dir.join("mounts.json")), 0o600);
    let table = parse_mountinfo(&std::fs::read(dir.join("mounts")).unwrap());
    assert!(table.iter().any(|entry| entry.target == Path::new("/")), "{table:?}");
    MountSnapshot::from_json(&std::fs::read(dir.join("mounts.json")).unwrap()).unwrap();
}

#[tokio::test]
async fn mount_view_only_for_a_declared_view() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    assert!(service.mount_view(), "the test runs in the mount namespace of its parent");
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = project_engine(&fixture);
    let input = |mount_view| PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view,
        reach: None,
        probe: ProbeAsk::default(),
    };

    let (no_df, with_df) = (input(false), input(true));
    let first = call_n(&fixture, 3, Launch::contained(), Vec::new());
    let plain = service.prepare(&first, &no_df).await.unwrap();
    assert!(!plain.run.dir.join("mounts").exists());
    assert!(!plain.run.dir.join("mounts.json").exists());
    assert_eq!(statvfs_runs(&fixture), 0, "no snapshot for a call without the view");
    // The plan lock of the project goes with the prepared call.
    drop(plain);

    let second = call_n(&fixture, 4, Launch::contained(), Vec::new());
    let df = service.prepare(&second, &with_df).await.unwrap();
    assert_mount_files(&df.run.dir);
    assert_eq!(statvfs_runs(&fixture), 1);
    assert!(!df.notes.contains(&MOUNT_VIEW_FAILED.to_owned()));
    drop(df);

    // The exit child runs on the host, where df is already right.
    let outside = call_n(&fixture, 5, Launch::Unsandboxed, Vec::new());
    let outside = service.prepare(&outside, &with_df).await.unwrap();
    assert!(!outside.run.dir.join("mounts").exists());
}

#[tokio::test]
async fn mount_view_job_gets_snapshot_at_start() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = project_engine(&fixture);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: true,
        reach: None,
        probe: ProbeAsk::default(),
    };
    let job = JobInput {
        plan: JobPlan::new(60, 19),
        line: "while :; do df -h; sleep 60; done",
        env: b"",
    };
    let call = call_n(&fixture, 6, Launch::contained(), Vec::new());
    let prepared = service.prepare_job(&call, &input, job).await.unwrap();
    assert!(prepared.run.dir.starts_with(service.shell_dir(call.conversation_id).join("jobs")));
    assert_mount_files(&prepared.run.dir);
}

#[tokio::test]
async fn only_a_contained_call_asks_its_launcher_for_the_facts_of_a_probe() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = project_engine(&fixture);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk { count_stderr: true, check_options: true },
    };
    let read_spec = |dir: &Path| {
        SandboxSpec::from_json(&std::fs::read(dir.join("spec.json")).unwrap()).unwrap()
    };

    let contained = call_n(&fixture, 7, Launch::contained(), Vec::new());
    let prepared = service.prepare(&contained, &input).await.unwrap();
    let spec = read_spec(&prepared.run.dir);
    assert!(spec.count_stderr && spec.check_options, "{spec:?}");
    drop(prepared);

    // The exit child runs with the user's full rights: no count.
    let outside = call_n(&fixture, 8, Launch::Unsandboxed, Vec::new());
    let prepared = service.prepare(&outside, &input).await.unwrap();
    let spec = read_spec(&prepared.run.dir);
    assert!(!spec.count_stderr && !spec.check_options, "{spec:?}");
    drop(prepared);

    // A job's stderr is its output file.
    let job = JobInput { plan: JobPlan::new(60, 19), line: "rg x", env: b"" };
    let call = call_n(&fixture, 9, Launch::contained(), Vec::new());
    let prepared = service.prepare_job(&call, &input, job).await.unwrap();
    let spec = read_spec(&prepared.run.dir);
    assert!(!spec.count_stderr && !spec.check_options, "{spec:?}");
}

#[tokio::test]
async fn mount_view_failure_adds_a_note() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = project_engine(&fixture);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };
    let first = call(&fixture, Launch::contained(), Vec::new());
    let prepared = service.prepare(&first, &input).await.unwrap();
    let spec = SandboxSpec::from_json(&std::fs::read(prepared.run.dir.join("spec.json")).unwrap());
    let spec = spec.unwrap();

    let failed = tokio::spawn(async { None });
    let mut notes = Vec::new();
    let files = super::mount_files(failed, &spec, &mut notes).await;
    assert!(files.is_empty(), "no file: the call's df shows the sandbox's mounts");
    assert_eq!(notes, [MOUNT_VIEW_FAILED]);
}

#[tokio::test]
async fn an_unmask_grant_gives_the_mounts_below_its_path_their_sizes() {
    let fixture = Fixture::new().await;
    let service = fixture.service().await;
    let settings = Settings::default();
    service.probe(&settings).await;
    let engine = project_engine(&fixture);
    let input = PrepareInput {
        settings: &settings,
        engine: &engine,
        named_paths: Vec::new(),
        mount_view: false,
        reach: None,
        probe: ProbeAsk::default(),
    };
    let first = call(&fixture, Launch::contained(), Vec::new());
    let prepared = service.prepare(&first, &input).await.unwrap();
    let mut spec =
        SandboxSpec::from_json(&std::fs::read(prepared.run.dir.join("spec.json")).unwrap())
            .unwrap();
    let (vault, notes) = (fixture.home.join(".vault"), fixture.home.join("notes"));
    spec.masks.push(Mask { path: vault.clone(), kind: MaskKind::User });
    spec.masks.push(Mask { path: notes.clone(), kind: MaskKind::User });
    spec.grants.push(Grant::Unmask { path: notes.clone() });

    let (masks, below) = super::mount_masks(&spec);
    assert!(masks.contains(&vault));
    assert!(!masks.contains(&notes), "the unmasked path shows its sizes");
    assert_eq!(
        below,
        [
            spec.runtime.user_runtime.clone(),
            spec.runtime.runtime.clone(),
            spec.runtime.data.clone(),
            spec.runtime.state.clone()
        ]
    );
}
