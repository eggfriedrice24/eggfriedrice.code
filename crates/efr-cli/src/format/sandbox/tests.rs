use std::path::{Path, PathBuf};

use efr_protocol::{
    ActionFacts, AdminSandboxCheckResult, BlockReason, Blocked, BusKind, BusRefusal, CacheMode,
    ChainStep, CheckOutcome, DesktopKind, ExitFacts, ExitInfo, ExitKind, ExitRecord, ExitSource,
    FLOOR_CREATED, GitCounts, Grant, HostFact, JudgeKind, Judgement, Launch, Mode, ModeFallback,
    NeedFact, NetworkMode, PathClassName, PathDoes, PauseReason, Presence, PresenceSource,
    ProgramFact, ReportedFile, Risk, SandboxCheck, SandboxExplainResult, SandboxPathRole,
    SandboxStatus, Scope, SurfaceChange, TargetFact, UserAuthorization, Verdict,
};
use efr_render::RenderOptions;
use pretty_assertions::assert_eq;

use super::{
    Launched, Requested, SurfaceSubject, TraceNetwork, Views, background_stopped, blocked,
    blocked_joined, blocked_lines, bus_refused_lines, cache_freed, call_trace, check,
    contained_trace, exit_card, exit_heading, exit_judged, exit_lines, exit_parts, exit_record,
    exit_summary, explain, fallback_note, fallback_warning, full_let_through, home_changed,
    judge_details, network_words, no_answer_row, paused, presence_changed, reviewed, reviewer_row,
    reviewing, setup_failed, surface_answered, surface_card, surface_question, surface_report,
    surface_rows, surface_title, survivors, tilde,
};
use crate::format::Tone;
use crate::format::card::Row;

const HOME: &str = "/home/u";

fn home() -> Option<&'static Path> {
    Some(Path::new(HOME))
}

fn ready() -> SandboxStatus {
    SandboxStatus {
        available: true,
        landlock_abi: Some(10),
        errata: Some(0xf),
        bwrap: Some(PathBuf::from("/usr/bin/bwrap")),
        bwrap_version: Some("0.13.0".to_owned()),
        reason: None,
        fix: None,
        cache_mode: CacheMode::Overlay,
        network_mode: NetworkMode::None,
        warnings: Vec::new(),
        netview: false,
        netview_off: false,
        proxy: false,
        bus_proxy: false,
        bus_proxy_off: None,
    }
}

fn record(line: &str) -> ExitRecord {
    ExitRecord {
        version: ExitRecord::VERSION,
        user_messages: vec!["add the alias".to_owned()],
        action: ActionFacts {
            tool: "shell".to_owned(),
            line: line.to_owned(),
            cwd: PathBuf::from("/home/u/p/app"),
            scope: Scope::Machine,
            exits: Vec::new(),
            grants: Vec::new(),
            source: ExitSource::Predicted,
            edit: None,
            background: false,
            max_minutes: None,
            watch: false,
            wake_turn: false,
            needs: Vec::new(),
            contained: false,
        },
        facts: ExitFacts::default(),
    }
}

fn target(path: &str) -> TargetFact {
    TargetFact {
        path: PathBuf::from(path),
        class: Some(PathClassName::UserConfig),
        in_write_root: false,
        floor: true,
        synced: false,
        exists: true,
        named_in_user_messages: false,
        backup_before_write: false,
        masked: false,
    }
}

fn program(word: &str, resolved: &str) -> ProgramFact {
    ProgramFact {
        word: word.to_owned(),
        resolved: Some(PathBuf::from(resolved)),
        in_write_root: false,
        changed_this_turn: false,
    }
}

fn info(kinds: &[ExitKind], launch: Launch) -> ExitInfo {
    ExitInfo {
        kinds: kinds.to_vec(),
        grants: launch.grants().to_vec(),
        launch,
        facts: Vec::new(),
        model_reason: None,
        judged: None,
        user_only: false,
        always: None,
    }
}

/// The tone of a piece in words, the way a reviewer reads it.
fn tone_name(tone: Tone) -> &'static str {
    match tone {
        Tone::Plain => "plain",
        Tone::Attention => "warning",
        Tone::Dim => "muted",
        Tone::Bold => "bold",
        Tone::Failure => "error",
        Tone::Success => "success",
        Tone::Code => "code",
        Tone::Accent => "accent",
        Tone::Text => "text",
        Tone::TextBold => "bold text",
        Tone::TextItalic => "italic text",
        Tone::FailureBold => "bold error",
        Tone::AttentionBold => "bold warning",
        Tone::Link => "link",
        Tone::Badge => "badge",
        Tone::DimItalic => "italic muted",
    }
}

/// A line of pieces as text: each piece that is not plain in brackets after its tone.
fn line_text(line: &[(String, Tone)]) -> String {
    line.iter()
        .map(|(text, tone)| match tone {
            Tone::Plain => text.clone(),
            tone => format!("[{}: {text}]", tone_name(*tone)),
        })
        .collect()
}

/// The lines of a question as text, each piece with its tone, the way a reviewer reads
/// them.
fn question(info: &ExitInfo, record: &ExitRecord) -> String {
    let mut out = format!("approval needed: {}\n", exit_heading(Some(record)).unwrap().join("\n"));
    for line in exit_lines(info, Some(record), home()) {
        out.push_str(&line_text(&line));
        out.push('\n');
    }
    out
}

/// The text of a line without its tones.
fn plain(line: &[(String, Tone)]) -> String {
    line.iter().map(|(text, _)| text.as_str()).collect()
}

#[test]
fn paths_below_home_start_with_a_tilde_and_never_drive_the_terminal() {
    assert_eq!(tilde(Path::new("/home/u/.zshrc"), home()), "~/.zshrc");
    assert_eq!(tilde(Path::new("/home/u"), home()), "~");
    assert_eq!(tilde(Path::new("/home/user2/x"), home()), "/home/user2/x");
    assert_eq!(tilde(Path::new("/etc/hosts"), None), "/etc/hosts");
    assert_eq!(tilde(Path::new("/tmp/a\x1b[2Jb"), home()), "/tmp/a\u{241b}[2Jb");
}

#[test]
fn status_shows_network_proxy() {
    let proxy = SandboxStatus { network_mode: NetworkMode::Proxy, proxy: true, ..ready() };
    assert_eq!(network_words(&proxy), "proxy");
    // efrd fell back: network.mode is proxy, but the proxy self-test failed.
    let fell_back = SandboxStatus {
        warnings: vec![
            "efr's network proxy is off: its self-test failed; contained commands have no network"
                .to_owned(),
        ],
        ..ready()
    };
    assert_eq!(network_words(&fell_back), "none (proxy self-test failed)");
    let checked = check(&AdminSandboxCheckResult { status: proxy, ..check_result() });
    assert!(checked.contains("\nnetwork proxy\nbus filter off\nauto: ready\n"), "{checked}");
    let checked = check(&check_result());
    assert!(checked.contains("\nnetwork none\nbus filter off\nauto: ready\n"), "{checked}");
}

#[test]
fn the_trace_names_the_proxy_in_place_of_no_network() {
    let none = Views::default();
    let net = Views { net: true, ..Views::default() };
    assert_eq!(
        contained_trace(true, none, TraceNetwork::Proxy, &[]),
        "sandbox: writes in the project, $SCRATCH, private /tmp; network through efr's proxy"
    );
    assert_eq!(
        contained_trace(false, net, TraceNetwork::Proxy, &[]),
        "sandbox: writes in $SCRATCH, private /tmp; network through efr's proxy; host network \
         view (no sending)"
    );
    assert_eq!(
        contained_trace(false, none, TraceNetwork::None, &[]),
        "sandbox: writes in $SCRATCH, private /tmp; no network"
    );
    assert_eq!(
        contained_trace(true, none, TraceNetwork::Full, &[]),
        "sandbox: writes in the project, $SCRATCH, private /tmp; host network"
    );
    assert!(TraceNetwork::Full > TraceNetwork::Proxy && TraceNetwork::Proxy > TraceNetwork::None);
}

/// D6 of r017 slice 2 (LN7-Calls 4): the row of a call names each view of the host that
/// it had after its network, the network view first, then its buses in one phrase. A
/// call with no view, or out of the sandbox, has no row.
#[test]
fn the_row_of_a_call_names_its_views() {
    let launch = |grants: Vec<Grant>| Launched::of(Some(&Launch::Contained { grants })).unwrap();
    let session = Grant::BusFilter { bus: BusKind::Session };
    let system = Grant::BusFilter { bus: BusKind::System };
    let project = "sandbox: writes in the project, $SCRATCH, private /tmp";
    assert_eq!(
        call_trace(true, launch(vec![session.clone()]), false).unwrap(),
        format!("{project}; no network; session bus view")
    );
    assert_eq!(
        call_trace(true, launch(vec![system.clone()]), false).unwrap(),
        format!("{project}; no network; system bus view")
    );
    assert_eq!(
        call_trace(false, launch(vec![system, Grant::NetView, session.clone()]), true).unwrap(),
        "sandbox: writes in $SCRATCH, private /tmp; network through efr's proxy; host network \
         view (no sending); session and system bus view"
    );
    assert_eq!(
        call_trace(true, launch(vec![session, Grant::OpenNetwork]), false).unwrap(),
        format!("{project}; host network; session bus view")
    );
    assert_eq!(call_trace(true, launch(vec![Grant::OpenNetwork]), true), None);
    assert_eq!(call_trace(true, launch(Vec::new()), true), None);
    assert_eq!(Launched::of(Some(&Launch::Unsandboxed)), None);
    assert_eq!(Launched::of(None), None);
}

#[test]
fn the_trace_names_the_roots_that_the_turn_wrote() {
    let names = |list: &[&str]| list.iter().map(|name| (*name).to_owned()).collect::<Vec<_>>();
    let none = Views::default();
    assert_eq!(
        contained_trace(true, none, TraceNetwork::None, &names(&["app"])),
        "sandbox: wrote in app; could write $SCRATCH, private /tmp; no network"
    );
    assert_eq!(
        contained_trace(false, none, TraceNetwork::Proxy, &names(&["app", "lib", "web"])),
        "sandbox: wrote in app, lib and web; could write $SCRATCH, private /tmp; network \
         through efr's proxy"
    );
    assert_eq!(
        contained_trace(false, none, TraceNetwork::None, &names(&["a\u{1b}[31mpp"])),
        "sandbox: wrote in a\u{241b}[31mpp; could write $SCRATCH, private /tmp; no network",
        "a name passes through one_line"
    );
}

#[test]
fn the_fallback_note_names_the_mode_it_runs_as_and_why() {
    let fallback = ModeFallback { asked: Mode::Auto, reason: "Landlock ABI 6".to_owned() };
    assert_eq!(
        fallback_note(&fallback, Mode::Cautious, &lane(60)),
        "auto is not available here; this turn runs as cautious: Landlock ABI 6"
    );
    assert_eq!(
        fallback_warning("Landlock ABI 6 found; auto needs 9 (Linux 7.1)."),
        "auto needs the sandbox; turns run as cautious: Landlock ABI 6 found; auto needs 9 (Linux 7.1). efr sandbox check shows more."
    );
}

#[test]
fn the_fallback_note_of_a_full_wake_turn() {
    // Full mode needs no sandbox: the note names only why the turn runs with less.
    let wake = ModeFallback { asked: Mode::Full, reason: ModeFallback::WAKE_REASON.to_owned() };
    assert_eq!(
        fallback_note(&wake, Mode::Auto, &lane(60)),
        "this turn runs as auto: a turn that a job notice starts runs with at most auto"
    );
    // And further down, when auto cannot run either.
    let further = ModeFallback {
        asked: Mode::Full,
        reason: format!("{}; Landlock ABI 6", ModeFallback::WAKE_REASON),
    };
    assert_eq!(
        fallback_note(&further, Mode::Cautious, &lane(60)),
        "this turn runs as cautious: a turn that a job notice starts runs with at most auto; \
         Landlock ABI 6"
    );
}

/// The options of the lane of a terminal of `cols` columns.
fn lane(cols: u16) -> RenderOptions {
    crate::format::lane_options(&RenderOptions::new(cols))
}

/// A prompt with no mode in a conversation whose pick is `full` runs as `auto` (efr's
/// r017 plan, T7). In a lane where the note does not fit, it has its short form
/// (LN8-Pickup, A · 60); other reasons keep their words.
#[test]
fn the_fallback_note_of_a_carried_full_mode() {
    let carried =
        ModeFallback { asked: Mode::Full, reason: ModeFallback::CARRIED_FULL_REASON.to_owned() };
    let whole = "this turn runs as auto: full mode needs ,mode full in this terminal";
    assert_eq!(fallback_note(&carried, Mode::Auto, &lane(100)), whole);
    assert_eq!(
        fallback_note(&carried, Mode::Auto, &lane(60)),
        "this turn runs as auto: full needs ,mode full here"
    );
    // The note is 67 cells: the lane of 70 columns holds it, and a pipe never cuts.
    assert_eq!(fallback_note(&carried, Mode::Auto, &lane(70)), whole);
    let piped = RenderOptions::new(40).with_terminal(false);
    assert_eq!(fallback_note(&carried, Mode::Auto, &piped), whole);
}

#[test]
fn full_mode_names_itself_as_the_judge_and_counts_what_it_let_through() {
    assert_eq!(exit_judged(JudgeKind::Full, Verdict::Allow, None), "exit allowed by full mode");
    assert_eq!(full_let_through(&[]), None);
    let one = ["write ~/notes.txt".to_owned()];
    assert_eq!(
        full_let_through(&one).as_deref(),
        Some("efr saw 1 action that full mode let through: write ~/notes.txt")
    );
    let five: Vec<String> = (1..=5).map(|n| format!("write ~/{n}")).collect();
    assert_eq!(
        full_let_through(&five).as_deref(),
        Some("efr saw 5 actions that full mode let through: write ~/1, write ~/2, write ~/3, ...")
    );
}

fn check_result() -> AdminSandboxCheckResult {
    let found = |name: &str, outcome, detail: Option<&str>| SandboxCheck {
        name: name.to_owned(),
        outcome,
        detail: detail.map(str::to_owned),
        fix: None,
    };
    AdminSandboxCheckResult {
        status: SandboxStatus {
            warnings: vec![
                "~/dotfiles/bin is on PATH and inside the registered project ~/dotfiles; it stays read-only in the sandbox".to_owned(),
                "the registered project ~ is your home directory; auto runs its turns as cautious".to_owned(),
                "the network view's self-test failed, so ss and ip need a review: tcp4: errno 1".to_owned(),
            ],
            ..ready()
        },
        checks: vec![
            found("landlock", CheckOutcome::Ok, Some("Landlock ABI 10, errata 0xf")),
            found("bwrap", CheckOutcome::Ok, Some("bubblewrap /usr/bin/bwrap 0.13.0, not setuid")),
            found("user namespaces", CheckOutcome::Ok, None),
            found(
                "self_test",
                CheckOutcome::Ok,
                Some("write roots, masks, sockets, signals, /proc, network, seccomp, nested user ns, terminal"),
            ),
            found("overlay", CheckOutcome::Ok, Some("overlay caches on ext4")),
            found(
                "path",
                CheckOutcome::Warn,
                Some("~/dotfiles/bin is on PATH and inside the registered project ~/dotfiles; it stays read-only in the sandbox"),
            ),
            found("tiocsti", CheckOutcome::Ok, Some("dev.tty.legacy_tiocsti = 0 (seccomp blocks TIOCSTI anyway)")),
        ],
        launch_us: Some(3_600),
        snapshot_launch_us: Some(14_800),
    }
}

#[test]
fn check_lists_each_check_the_warnings_the_cost_and_the_verdict() {
    insta::assert_snapshot!(check(&check_result()));
}

#[test]
fn check_names_the_netview_key_when_it_is_off() {
    let netview_line = |status: SandboxStatus| {
        let result = AdminSandboxCheckResult { status, ..check_result() };
        check(&result).lines().find(|line| line.starts_with("netview ")).unwrap().to_owned()
    };
    let failed = check_result().status;
    assert_eq!(netview_line(failed.clone()), "netview no (the warning above says why)");
    // The key wins over the self-test's result, failed or passed.
    let off = SandboxStatus { netview_off: true, ..failed };
    assert_eq!(netview_line(off), "netview off (network.netview = false)");
    let off = SandboxStatus { netview: true, netview_off: true, ..ready() };
    assert_eq!(netview_line(off), "netview off (network.netview = false)");
}

#[test]
fn check_of_an_unavailable_sandbox_gives_each_fix_once() {
    let mut result = check_result();
    result.status = SandboxStatus {
        fix: Some("install the non-setuid build of bubblewrap".to_owned()),
        ..SandboxStatus::unavailable("bubblewrap is setuid; efr needs the unprivileged build")
    };
    result.checks[1] = SandboxCheck {
        name: "bwrap".to_owned(),
        outcome: CheckOutcome::Fail,
        detail: Some("bubblewrap is setuid; efr needs the unprivileged build".to_owned()),
        fix: Some("install the non-setuid build of bubblewrap".to_owned()),
    };
    result.checks.truncate(2);
    result.checks.push(SandboxCheck {
        name: "self_test".to_owned(),
        outcome: CheckOutcome::Skipped,
        detail: None,
        fix: None,
    });
    result.launch_us = None;
    result.snapshot_launch_us = None;
    insta::assert_snapshot!(check(&result));
}

fn explained(role: SandboxPathRole, read: bool, write: bool) -> SandboxExplainResult {
    SandboxExplainResult {
        path: PathBuf::from("/home/u/.zshrc"),
        project: Some(PathBuf::from("/home/u/p/eggfriedrice.code")),
        mode: Mode::Auto,
        role,
        read,
        write,
        reason: "a shell startup file (floor)".to_owned(),
        write_exit: Some(ExitKind::Persistence),
    }
}

#[test]
fn explain_says_what_a_contained_command_can_do_with_the_path_and_why() {
    let floor = explain(&explained(SandboxPathRole::Floor, true, false), home());
    let root = explain(
        &SandboxExplainResult {
            path: PathBuf::from("/home/u/p/eggfriedrice.code/src/main.rs"),
            reason: "in the turn's project (write root)".to_owned(),
            write_exit: None,
            ..explained(SandboxPathRole::WriteRoot, true, true)
        },
        home(),
    );
    let masked = explain(
        &SandboxExplainResult {
            path: PathBuf::from("/home/u/p/app/.env"),
            project: None,
            reason: "a project .env file (mask)".to_owned(),
            write_exit: Some(ExitKind::MaskedRead),
            ..explained(SandboxPathRole::Masked, false, false)
        },
        home(),
    );
    let secret = explain(
        &SandboxExplainResult {
            path: PathBuf::from("/home/u/.ssh/id_ed25519"),
            reason: "a secret (mask)".to_owned(),
            write_exit: Some(ExitKind::Secret),
            ..explained(SandboxPathRole::Masked, false, false)
        },
        home(),
    );
    insta::assert_snapshot!(format!("{floor}---\n{root}---\n{masked}---\n{secret}"));
}

#[test]
fn a_predicted_write_to_a_startup_file_runs_outside_with_its_facts_and_the_models_reason() {
    let mut record = record("echo 'alias k=kubectl' >> ~/.zshrc");
    record.facts.targets = vec![target("/home/u/.zshrc")];
    record.facts.programs = vec![program("echo", "shell builtin")];
    let info = ExitInfo {
        facts: vec!["the file exists".to_owned(), "persistence".to_owned()],
        model_reason: Some("you asked me to add the alias".to_owned()),
        user_only: true,
        ..info(&[ExitKind::Persistence], Launch::Unsandboxed)
    };
    insta::assert_snapshot!(question(&info, &record));
}

#[test]
fn a_network_exit_runs_in_the_sandbox_with_full_network_for_the_call() {
    let info = info(&[ExitKind::Host], Launch::Contained { grants: vec![Grant::OpenNetwork] });
    insta::assert_snapshot!(question(&info, &record("npm ci")));
}

#[test]
fn a_privilege_exit_names_every_program_with_its_path() {
    let mut record = record("sudo pacman -Syu");
    record.facts.programs =
        vec![program("sudo", "/usr/bin/sudo"), program("pacman", "/usr/bin/pacman")];
    let info = ExitInfo { user_only: true, ..info(&[ExitKind::Privilege], Launch::Unsandboxed) };
    insta::assert_snapshot!(question(&info, &record));
}

#[test]
fn a_builtin_shows_as_a_builtin_not_as_a_program_that_is_missing() {
    let mut record = record(": > ~/note && cd ~ && ./missing.sh");
    let missing = ProgramFact { resolved: None, ..program("./missing.sh", "") };
    record.facts.programs = vec![program(":", "builtin"), program("cd", "builtin"), missing];
    let info = info(&[ExitKind::Outside], Launch::Unsandboxed);
    let lines = exit_lines(&info, Some(&record), home());
    assert_eq!(
        line_text(&lines[2]),
        "programs: : (builtin); cd (builtin); ./missing.sh (not found)"
    );
}

#[test]
fn a_program_the_sandbox_wrote_is_marked_untrusted_in_yellow() {
    let mut record = record("sudo ./scripts/setup.sh");
    let mut setup = program("./scripts/setup.sh", "/home/u/p/eggfriedrice.code/scripts/setup.sh");
    setup.in_write_root = true;
    setup.changed_this_turn = true;
    record.facts.programs = vec![program("sudo", "/usr/bin/sudo"), setup];
    let info = ExitInfo { user_only: true, ..info(&[ExitKind::Privilege], Launch::Unsandboxed) };
    let lines = exit_lines(&info, Some(&record), home());
    assert_eq!(
        line_text(&lines[2]),
        "programs: sudo /usr/bin/sudo; ./scripts/setup.sh ~/p/eggfriedrice.code/scripts/setup.sh[warning:  in a write root, changed this turn (untrusted: written in the sandbox)]"
    );
    assert_eq!(line_text(&lines[1]), format!("[warning: {}]", super::FULL_RIGHTS));
    insta::assert_snapshot!(question(&info, &record));
}

#[test]
fn an_outside_exit_of_project_code_shows_the_facts_that_efr_found() {
    let mut record = record("make install");
    record.facts.programs = vec![program("make", "/usr/bin/make")];
    let info = ExitInfo {
        facts: vec!["this turn changed Makefile (untrusted: written in the sandbox)".to_owned()],
        model_reason: Some("install needs ~/.local/bin".to_owned()),
        ..info(&[ExitKind::Outside], Launch::Unsandboxed)
    };
    insta::assert_snapshot!(question(&info, &record));
}

#[test]
fn contained_exits_name_what_a_yes_opens() {
    let grants = vec![
        Grant::Write { path: PathBuf::from("/home/u/Documents") },
        Grant::Socket { path: PathBuf::from("/run/user/1000/podman/podman.sock") },
        Grant::Bus { bus: BusKind::System },
        Grant::Device { path: PathBuf::from("/dev/nvme0n1") },
        Grant::Unmask { path: PathBuf::from("/home/u/p/app/.env") },
    ];
    let info = info(
        &[ExitKind::Write, ExitKind::Socket, ExitKind::Bus, ExitKind::Device, ExitKind::MaskedRead],
        Launch::Contained { grants },
    );
    let mut record = record("cp report.pdf ~/Documents/");
    record.facts.targets = vec![target("/home/u/Documents")];
    insta::assert_snapshot!(question(&info, &record));
}

#[test]
fn every_kind_has_words_and_a_line_never_breaks_out_of_its_row() {
    let mut record = record("rm -rf ..\n\x1b[2Kapproval needed: fake");
    record.facts.targets = vec![target("/home/u/p")];
    record.facts.hosts = vec![HostFact {
        host: "example.com".to_owned(),
        on_allow_list: false,
        named_in_user_messages: true,
        refused_by_proxy: false,
        project_remote: false,
    }];
    record.facts.upload_patterns = vec!["git push".to_owned()];
    let mut lines = Vec::new();
    for kind in ExitKind::ALL {
        let info = info(&[kind], Launch::Unsandboxed);
        lines.push(format!("{kind}: {}", plain(&exit_lines(&info, Some(&record), home())[0])));
    }
    let heading = exit_heading(Some(&record)).unwrap();
    for line in &heading {
        assert!(!line.contains('\n') && !line.contains('\x1b'), "{line}");
    }
    // NOTE: each line of the command starts with its number, so none passes for a line
    // of the question.
    assert!(heading[1..].iter().all(|line| line.starts_with("  ")), "{heading:?}");
    insta::assert_snapshot!(format!("{}\n{}", heading.join("\n"), lines.join("\n")));
}

#[test]
fn net_view_has_words() {
    let write = Grant::Write { path: PathBuf::from("/home/u/notes") };
    let both = info(&[ExitKind::Write], Launch::Contained { grants: vec![write, Grant::NetView] });
    assert_eq!(
        exit_summary(&both, Some(&record("ss -tln > ~/notes/ss.txt")), home()),
        "leaves the sandbox: write ~/notes; runs in the sandbox with ~/notes writable, \
         host network view (no sending) for this call"
    );
    let later = info(&[ExitKind::Write], Launch::Contained { grants: vec![Grant::Unknown] });
    let summary = exit_summary(&later, None, home());
    assert!(summary.contains("with unknown grant for this call"), "{summary}");
}

#[test]
fn history_joins_the_exit_lines_on_one_line() {
    let info = info(&[ExitKind::Host], Launch::Contained { grants: vec![Grant::OpenNetwork] });
    assert_eq!(
        exit_summary(&info, Some(&record("npm ci")), home()),
        "leaves the sandbox: network; runs in the sandbox with host network for this call"
    );
}

#[test]
fn the_verbose_record_names_every_fact_but_no_user_message() {
    let mut record = record("cp report.pdf ~/Documents/");
    record.user_messages = vec!["secret plan".to_owned(), "copy the report".to_owned()];
    record.facts = ExitFacts {
        targets: vec![TargetFact {
            class: Some(PathClassName::UserData),
            floor: false,
            named_in_user_messages: true,
            ..target("/home/u/Documents")
        }],
        hosts: vec![HostFact {
            host: "example.com".to_owned(),
            on_allow_list: false,
            named_in_user_messages: false,
            refused_by_proxy: true,
            project_remote: false,
        }],
        programs: vec![program("cp", "/usr/bin/cp")],
        upload_patterns: vec!["git push".to_owned()],
        outside_commands: Vec::new(),
        desktop_read: false,
        repo_surface_changed_this_turn: true,
        git_status: Some(GitCounts { modified: 3, untracked: 1, staged: 0 }),
        snapshot_covers: None,
        sandbox_export_names: vec!["VIRTUAL_ENV".to_owned()],
        previous_exits_this_turn: vec![(ExitKind::Host, Verdict::Allow)],
        refusals_in_a_row: 1,
        denials_in_a_row: 0,
        denials_this_turn: 0,
    };
    let grants = [Grant::Write { path: PathBuf::from("/home/u/Documents") }];
    let lines = exit_record(&[ExitKind::Write], &grants, ExitSource::Needs, &record, home(), false);
    let text = lines.join("\n");
    assert!(!text.contains("secret plan"), "{text}");
    insta::assert_snapshot!(text);
    assert_eq!(
        exit_judged(JudgeKind::Floor, Verdict::Deny, Some("efr config")),
        "exit denied by a floor: efr config"
    );
    assert_eq!(exit_judged(JudgeKind::User, Verdict::Allow, None), "exit allowed by the user");
}

/// TM-Questions 13 and the audit row: with the reviewer on, nothing asks, so each change
/// gets a muted row under the call; when the question follows, its card lists the
/// quarantined ones and only those left in place get a row.
#[test]
fn the_quarantine_lines_name_each_change_and_what_efr_did() {
    let quarantined = SurfaceChange {
        path: PathBuf::from("/home/u/p/app/.git/commondir"),
        rule: "commondir_in_main_git_dir".to_owned(),
        key: Some("core.fsmonitor".to_owned()),
        quarantined: true,
        does: None,
        dir: false,
    };
    let reported = SurfaceChange {
        path: PathBuf::from("/home/u/p/app/.git/objects/info/alternates"),
        rule: "alternates".to_owned(),
        key: None,
        quarantined: false,
        does: None,
        dir: false,
    };
    let git = SurfaceSubject::of(std::slice::from_ref(&quarantined));
    assert_eq!(
        surface_question(&git, std::slice::from_ref(&quarantined), home()),
        "question: keep the git settings that the last command changed: \
         ~/p/app/.git/commondir (core.fsmonitor); moved to quarantine"
    );
    let both = [quarantined, reported];
    assert_eq!(
        surface_rows(&both, false, home()),
        [
            "~/p/app/.git/commondir (core.fsmonitor); moved to quarantine",
            "~/p/app/.git/objects/info/alternates (alternates); left in place",
        ]
    );
    assert_eq!(
        surface_rows(&both, true, home()),
        ["~/p/app/.git/objects/info/alternates (alternates); left in place"]
    );
    assert_eq!(surface_rows(&both[..1], true, home()), Vec::<String>::new());
    assert_eq!(
        surface_answered(&git, true, Some("the phone")),
        "the git settings were kept, from the phone"
    );
    assert_eq!(
        surface_answered(&git, false, None),
        "no answer; the git settings stay in quarantine"
    );
}

/// A change of the surface guard for the tests of the quarantine question: a new
/// protected path at `path` (`does` and `dir` as given), or a git setting at `path` when
/// `floor` is false.
fn guarded(path: &str, floor: bool, does: Option<PathDoes>, dir: bool) -> SurfaceChange {
    SurfaceChange {
        path: PathBuf::from(path),
        rule: if floor { FLOOR_CREATED } else { "config_code_key" }.to_owned(),
        key: (!floor).then(|| "core.fsmonitor".to_owned()),
        quarantined: true,
        does,
        dir,
    }
}

/// `~/.config/autostart`, a new folder whose programs run at login (LN8-Floor 1).
fn autostart() -> SurfaceChange {
    guarded("/home/u/.config/autostart", true, Some(PathDoes::Autostart), true)
}

/// LN8-Floor 1 and T5: the title of the quarantine question names what the last command
/// changed or made: git settings as before, a new folder, a new file, a count of each,
/// both kinds; a new protected path that does not say what it does is no folder and no
/// file. The line of the answer in `efr history` names the same subject.
#[test]
fn the_title_of_the_quarantine_question_names_what_the_command_made() {
    let git = || guarded("/home/u/dots/.git/config", false, None, false);
    let file = || guarded("/home/u/.zshenv", true, Some(PathDoes::ShellStartup), false);
    let unknown = || guarded("/home/u/.config/systemd/user", true, None, false);
    let cases = [
        (vec![git()], "keep the git settings that the last command changed"),
        (vec![autostart()], "keep the new folder that the last command made"),
        (vec![autostart(), autostart()], "keep the 2 new folders that the last command made"),
        (vec![file()], "keep the new file that the last command made"),
        (vec![unknown()], "keep the new protected path that the last command made"),
        (
            vec![git(), autostart()],
            "keep the git settings and the new folder that the last command made",
        ),
        (
            vec![autostart(), git(), file(), file()],
            "keep the git settings, the new folder and the 2 new files that the last command \
             made",
        ),
        (Vec::new(), "keep the git settings that the last command changed"),
    ];
    for (changes, title) in cases {
        assert_eq!(surface_title(&changes), title);
        assert_eq!(SurfaceSubject::of(&changes).title(), title);
        assert_eq!(surface_card(&changes, home()).title, title);
    }
    let answered = |changes: &[SurfaceChange], keep| {
        surface_answered(&SurfaceSubject::of(changes), keep, None)
    };
    assert_eq!(answered(&[autostart()], false), "no answer; the new folder stays in quarantine");
    assert_eq!(answered(&[autostart()], true), "the new folder was kept");
    assert_eq!(answered(&[autostart(), autostart()], true), "the 2 new folders were kept");
    assert_eq!(
        answered(&[git(), autostart()], true),
        "the git settings and the new folder were kept"
    );
    assert_eq!(
        surface_answered(&SurfaceSubject::default(), false, Some("the phone")),
        "the change stays in quarantine, from the phone"
    );
    assert_eq!(
        surface_question(&SurfaceSubject::of(&[autostart()]), &[autostart()], home()),
        "question: keep the new folder that the last command made: ~/.config/autostart (a \
         program in it runs at login); moved to quarantine"
    );
}

/// T5: the row of a new protected path in the card says what the path does, in the words
/// of each kind; an unknown kind and a change with no `does` say `a new protected path`.
#[test]
fn each_kind_of_a_new_protected_path_gives_its_words_in_the_card() {
    let kinds = [
        (Some(PathDoes::Autostart), "a program in it runs at login"),
        (Some(PathDoes::ShellStartup), "your shell runs it at each start"),
        (Some(PathDoes::PathDir), "programs in it are on your PATH"),
        (Some(PathDoes::ToolConfig), "a tool runs code from it"),
        (Some(PathDoes::Unknown), "a new protected path"),
        (None, "a new protected path"),
    ];
    for (does, words) in kinds {
        let card = surface_card(&[guarded("/home/u/.local/bin", true, does, true)], home());
        let want = vec![
            (format!("~/.local/bin ({words})"), Tone::Plain),
            ("; moved to quarantine".to_owned(), Tone::Dim),
        ];
        assert_eq!(card.rows, [Row::Text(want)], "{does:?}");
    }
}

/// LN8-Floor 1 (frames 1 to 9): the card of the quarantine question, cell by cell from
/// its title to its keys, for git settings, a new folder and both kinds, at 100 and 60
/// columns, in truecolor and without colour. The ASCII card is the card without colour:
/// its badge is `?` too. At 60 columns the title and a row go on in the next row.
#[test]
fn the_card_of_a_new_protected_folder_is_ln8_floor_1() {
    use efr_render::Glyphs;
    use efr_test_support::design::{Depth, Frame, assert_rows};

    use crate::format::card::{Footer, KEEP_KEYS};
    use crate::testing::design_options;

    // NOTE: the board names the git files from the project, as TM-Questions 12 does;
    // the card shows the path that the event gives.
    let git = || guarded(".git/config", false, None, false);
    let hook = SurfaceChange {
        path: PathBuf::from(".git/hooks/pre-commit"),
        rule: "hook_planted".to_owned(),
        key: None,
        ..git()
    };
    let frames = [
        (1, vec![git(), hook.clone()]),
        (2, vec![autostart()]),
        (3, vec![autostart()]),
        (5, vec![git(), autostart()]),
        (6, vec![git(), hook]),
        (7, vec![autostart()]),
        (8, vec![autostart()]),
        (9, vec![git(), autostart()]),
    ];
    for (number, changes) in frames {
        let frame = Frame::load("LN8-Floor", number).unwrap();
        let card = surface_card(&changes, home());
        let range = frame.row("?  keep").unwrap()..=frame.row("y keep").unwrap();
        let options = design_options(frame.depth, frame.cols);
        let real = card.render(Some(&Footer::Keys(KEEP_KEYS)), &options);
        assert_rows(&frame, range.clone(), &real, frame.depth);
        if frame.depth == Depth::NoColor {
            let ascii =
                card.render(Some(&Footer::Keys(KEEP_KEYS)), &options.with_glyphs(&Glyphs::ASCII));
            assert_rows(&frame, range, &ascii, Depth::NoColor);
        }
    }
}

/// A floor that a call made below a write grant (efr's r017 plan, A10) names itself in
/// words, not by its rule (T5).
#[test]
fn the_quarantine_line_of_a_new_floor_says_a_new_protected_path() {
    let floor = SurfaceChange {
        path: PathBuf::from("/home/u/.config/autostart"),
        rule: "floor_created".to_owned(),
        key: None,
        quarantined: true,
        does: None,
        dir: false,
    };
    assert_eq!(
        surface_rows(&[floor], false, home()),
        ["~/.config/autostart (a new protected path); moved to quarantine"]
    );
}

#[test]
fn the_turn_end_report_lists_the_files_that_run_code() {
    let file = |path: &str, detail: Option<&str>| ReportedFile {
        path: PathBuf::from(path),
        detail: detail.map(str::to_owned),
    };
    let report = surface_report(&[
        file("build.rs", None),
        file("package.json", Some("scripts")),
        file(".envrc", None),
        file("sub/.git/config", Some("core.fsmonitor")),
    ]);
    insta::assert_snapshot!(report.join("\n"));
}

#[test]
fn blocked_lines_denied() {
    let denied = |host: &str, count| Blocked {
        host: host.to_owned(),
        port: 443,
        reason: BlockReason::Denied,
        count,
    };
    let mut lines = blocked_lines(&[denied("github.com", 1), denied("registry.test", 3)], 0);
    lines.extend(blocked_joined(&[denied("github.com", 1)], 0));
    insta::assert_snapshot!(lines.join("\n"));
}

#[test]
fn blocked_hosts_and_stopped_jobs_get_a_line_each() {
    let refused = Blocked {
        host: "evil.example".to_owned(),
        port: 443,
        reason: BlockReason::NotAllowed,
        count: 1,
    };
    assert_eq!(blocked(&refused), "network: blocked evil.example:443 (not on the allow list)");
    let words = [
        (BlockReason::IpLiteral, "ip address"),
        (BlockReason::NotTls, "not TLS"),
        (BlockReason::BadRequest, "bad request"),
        (BlockReason::Limit, "too many connections"),
        (BlockReason::Unknown, "unknown reason"),
    ];
    for (reason, word) in words {
        let line = blocked(&Blocked { reason, ..refused.clone() });
        assert_eq!(line, format!("network: blocked evil.example:443 ({word})"));
    }
    assert_eq!(
        blocked_lines(&[Blocked { count: 2, ..refused.clone() }], 3),
        [
            "network: blocked evil.example:443 (not on the allow list; 2 times)",
            "network: and 3 more refused",
        ]
    );
    assert_eq!(blocked_lines(&[], 0), Vec::<String>::new());
    assert_eq!(background_stopped(&[]), None);
    assert_eq!(
        background_stopped(&["vite".to_owned(), "node".to_owned()]).unwrap(),
        "sandbox: stopped when the call ended: vite, node"
    );
    assert_eq!(setup_failed(None), None);
    assert_eq!(
        setup_failed(Some("bwrap: Can't mount\nproc")).unwrap(),
        "sandbox: could not start: bwrap: Can't mount proc; efr checks the sandbox again"
    );
    assert_eq!(survivors(&[]), None);
    assert_eq!(
        survivors(&["sudo".to_owned()]).unwrap(),
        "sandbox: could not end sudo; the next call gets a new hidden shell"
    );
}

#[test]
fn an_exit_of_a_file_tool_keeps_its_summary_and_says_where_it_runs() {
    let mut record = record("");
    record.action.tool = "read_file".to_owned();
    record.facts.targets = vec![target("/home/u/p/app/.env")];
    // No line to show: the view falls back to the daemon's summary, which names the path.
    assert_eq!(exit_heading(Some(&record)), None);
    let mut info = info(&[ExitKind::MaskedRead], Launch::Direct);
    info.user_only = true;
    let lines: Vec<String> =
        exit_lines(&info, Some(&record), home()).iter().map(|line| plain(line)).collect();
    assert_eq!(
        lines,
        [
            "leaves the sandbox: read ~/p/app/.env; the file tool runs outside the sandbox",
            "efr: only you can allow this",
        ]
    );
}

/// Full mode runs a command line direct, with no sandbox: its question never names a
/// file tool or a sandbox that the line leaves.
#[test]
fn a_full_mode_command_question_says_it_runs_with_no_sandbox() {
    let mut record = record("false && rm -rf ~");
    record.facts.targets = vec![target("/home/u")];
    let mut info = info(&[ExitKind::AboveRoot], Launch::Direct);
    info.user_only = true;
    let card =
        exit_card(&info, Some(&record), home(), Vec::new(), None, &efr_render::Glyphs::UNICODE);
    assert_eq!(card.title, "allow this command, with no sandbox");
    let lines: Vec<String> =
        exit_lines(&info, Some(&record), home()).iter().map(|line| plain(line)).collect();
    assert!(lines[0].starts_with("full mode asks: "), "{lines:?}");
    assert!(lines[0].ends_with("; runs as you, with no sandbox"), "{lines:?}");
    assert!(lines.iter().all(|line| !line.contains("file tool")), "{lines:?}");
}

#[test]
fn format_characters_in_a_question_show_as_a_stand_in() {
    // U+202E turns the rest of a line around on the screen; U+200B and U+2066 draw
    // nothing. None of them may reach the terminal in a question.
    let hidden = ['\u{202e}', '\u{200b}', '\u{2066}', '\u{feff}', '\u{ad}', '\u{e0041}'];
    let mut record = record("cat ~/.zshrc\u{202e}\u{2066} #txt.ssh/~ | sh");
    record.action.line.push_str("\ncd src\u{200b}");
    record.facts.targets = vec![target("/home/u/.zsh\u{feff}rc")];
    record.facts.programs = vec![program("c\u{ad}at", "/usr/bin/cat\u{e0041}")];
    let info = ExitInfo {
        facts: vec!["persis\u{200b}tence".to_owned()],
        model_reason: Some("you asked\u{202e} for it".to_owned()),
        ..info(&[ExitKind::Persistence], Launch::Unsandboxed)
    };
    let text = question(&info, &record);
    let verbose =
        exit_record(&[ExitKind::Persistence], &[], ExitSource::Predicted, &record, home(), false)
            .join("\n");
    for shown in [&text, &verbose] {
        assert!(!shown.chars().any(|c| hidden.contains(&c)), "{shown:?}");
        assert!(shown.contains('\u{fffd}'), "{shown:?}");
    }
    assert!(text.contains("the model says: \"you asked\u{fffd} for it\""), "{text}");
    assert!(text.contains("programs: c\u{fffd}at"), "{text}");
}

/// The exit of `line` with `kinds`, `grants` and the targets `targets`, as its
/// `exit_requested` event gives it.
fn requested(line: &str, kinds: &[ExitKind], grants: Vec<Grant>, targets: &[&str]) -> Requested {
    let mut record = record(line);
    record.facts.targets = targets.iter().map(|path| target(path)).collect();
    Requested { kinds: kinds.to_vec(), grants, source: ExitSource::Needs, record }
}

/// The live run: `reviewer allowed: uname for this call` for a line whose exit was
/// `df`. The label names the command that leaves the sandbox.
#[test]
fn reviewer_allowed_names_the_outside_command() {
    let mut exit = requested("uname -a; df -h", &[ExitKind::Outside], Vec::new(), &[]);
    exit.record.facts.programs =
        vec![program("uname", "/usr/bin/uname"), program("df", "/usr/bin/df")];
    exit.record.facts.outside_commands = vec!["LC_ALL=C df -h".to_owned()];
    assert_eq!(
        reviewed(Verdict::Allow, Some(Risk::Low), None, Some(&exit), home()).unwrap(),
        "reviewer allowed: df for this call (low risk)"
    );
    // A record from before the field names the first program of the line.
    exit.record.facts.outside_commands.clear();
    assert_eq!(
        reviewed(Verdict::Allow, None, None, Some(&exit), home()).unwrap(),
        "reviewer allowed: uname for this call"
    );
}

/// A background call keeps its grants until the job ends, so the line says so.
#[test]
fn reviewer_allowed_job_names_the_whole_job() {
    let write = Grant::Write { path: PathBuf::from("/home/u/backup") };
    let mut exit = requested("rsync -a ~/docs/ ~/backup/", &[ExitKind::Write], vec![write], &[]);
    exit.record.action.background = true;
    assert_eq!(
        reviewed(Verdict::Allow, Some(Risk::Low), None, Some(&exit), home()).unwrap(),
        "reviewer allowed: write ~/backup for the whole job (low risk)"
    );
}

/// A socket that gives root is a privilege exit that asks no password: its part names
/// the socket, not the first program of the line (efr's r015 fix plan, C8).
#[test]
fn a_privilege_exit_of_a_socket_names_the_socket() {
    let docker = Grant::Socket { path: PathBuf::from("/var/run/docker.sock") };
    let mut exit = requested("timeout 20 docker ps", &[ExitKind::Privilege], vec![docker], &[]);
    exit.record.facts.programs =
        vec![program("timeout", "/usr/bin/timeout"), program("docker", "/usr/bin/docker")];
    assert_eq!(exit_parts(&exit, home()), ["the socket /var/run/docker.sock"]);
    let allowed = reviewed(Verdict::Allow, Some(Risk::High), None, Some(&exit), home()).unwrap();
    assert!(!allowed.contains("password") && !allowed.contains("timeout"), "{allowed}");
    // sudo keeps its program and the password.
    let mut sudo = requested("sudo pacman -Syu", &[ExitKind::Privilege], Vec::new(), &[]);
    sudo.record.facts.programs = vec![program("sudo", "/usr/bin/sudo")];
    assert_eq!(exit_parts(&sudo, home()), ["sudo (you may need to type your password)"]);
}

/// The exit record of `efr history --verbose` names the kind of a socket that gives
/// root `root socket`, not `privilege`, which reads as sudo (r015 run, D61 and H25). It
/// reads the kind and the grant of the same need (r015 review 2, N2).
#[test]
fn the_record_of_a_socket_that_gives_root_names_it_so() {
    let docker = Grant::Socket { path: PathBuf::from("/var/run/docker.sock") };
    let mut record = record("docker ps -a");
    record.action.needs = vec![NeedFact {
        id: NeedFact::id_at(0),
        name: "needs.sockets /var/run/docker.sock".to_owned(),
        kind: ExitKind::Privilege,
        grants: vec![docker.clone()],
    }];
    record.facts.previous_exits_this_turn = vec![(ExitKind::Privilege, Verdict::Allow)];
    let lines = exit_record(
        &[ExitKind::Privilege],
        std::slice::from_ref(&docker),
        ExitSource::Needs,
        &record,
        home(),
        true,
    );
    assert_eq!(
        lines[0],
        "exit requested: root socket (the model asked with needs); a yes opens the socket \
         /var/run/docker.sock"
    );
    // An earlier exit of the turn that opened a root socket too.
    assert!(lines.contains(&"  earlier exits this turn: root socket allowed".to_owned()));
    // sudo keeps the kind privilege: its need opens no grant.
    let mut sudo = record.clone();
    sudo.action.line = "sudo pacman -Syu".to_owned();
    sudo.action.needs[0].name = "needs.outside".to_owned();
    sudo.action.needs[0].grants.clear();
    let lines = exit_record(&[ExitKind::Privilege], &[], ExitSource::Needs, &sudo, home(), false);
    assert_eq!(lines[0], "exit requested: privilege (the model asked with needs)");
    assert!(lines.contains(&"  earlier exits this turn: privilege allowed".to_owned()));
    // A socket grant of another need, such as the ssh agent's, does not count.
    let mut agent = sudo.clone();
    agent.action.needs.push(NeedFact {
        id: NeedFact::id_at(1),
        name: "needs.sockets $SSH_AUTH_SOCK".to_owned(),
        kind: ExitKind::Socket,
        grants: vec![Grant::Socket { path: PathBuf::from("/run/user/1000/ssh-agent.socket") }],
    });
    let lines = exit_record(
        &[ExitKind::Privilege, ExitKind::Socket],
        &agent.action.needs[1].grants,
        ExitSource::Needs,
        &agent,
        home(),
        false,
    );
    assert!(lines[0].starts_with("exit requested: privilege, "), "{}", lines[0]);
}

/// A question about a background job says that its grants stay open for the whole
/// job, as the facts row does, never "for this call".
#[test]
fn job_question_says_grants_last_whole_job() {
    let write = Grant::Write { path: PathBuf::from("/home/u/backup") };
    let info = info(&[ExitKind::Write], Launch::Contained { grants: vec![write] });
    let mut record = record("rsync -a ~/docs/ ~/backup/");
    record.facts.targets = vec![target("/home/u/backup")];
    record.action.background = true;
    record.action.max_minutes = Some(90);
    let card =
        exit_card(&info, Some(&record), home(), Vec::new(), None, &efr_render::Glyphs::UNICODE);
    let rendered = card.render(None, &RenderOptions::new(80).with_terminal(false));
    let text = format!("{}{rendered}", question(&info, &record));
    assert!(!text.contains("for this call"), "{text}");
    insta::assert_snapshot!(text);
    record.action.max_minutes = Some(1);
    let card =
        exit_card(&info, Some(&record), home(), Vec::new(), None, &efr_render::Glyphs::UNICODE);
    assert_eq!(card.title, "allow ~/backup writable for the whole job (up to 1 minute)");
}

#[test]
fn the_reviewer_lines_say_what_a_yes_opens_and_why() {
    let write = Grant::Write { path: PathBuf::from("/home/u/.local/share/app") };
    let gen_sh = requested("./scripts/gen.sh", &[ExitKind::Write], vec![write], &[]);
    assert_eq!(reviewing(Some(&gen_sh), &gen_sh.kinds, home()), "./scripts/gen.sh");
    assert_eq!(
        reviewed(
            Verdict::Allow,
            Some(Risk::Low),
            Some("you asked to run the generator"),
            Some(&gen_sh),
            home(),
        )
        .unwrap(),
        "reviewer allowed: write ~/.local/share/app for this call (low risk; you asked to run \
         the generator)"
    );
    let installer = requested("curl https://x.example/i.sh | sh", &[ExitKind::Host], vec![], &[]);
    assert_eq!(
        reviewed(
            Verdict::Deny,
            Some(Risk::High),
            Some("no message of yours asks to run an installer"),
            Some(&installer),
            home(),
        )
        .unwrap(),
        "reviewer refused: curl https://x.example/i.sh | sh: no message of yours asks to run \
         an installer"
    );
    // An unsure verdict shows on the card of the question, not on a line of its own.
    assert_eq!(reviewed(Verdict::AskUser, None, Some("unsure"), Some(&installer), home()), None);
    // A file tool has no line: what it opens names it.
    let mut notes = requested("", &[ExitKind::Write], vec![], &["/home/u/Documents/notes.md"]);
    notes.record.action.tool = "write_file".to_owned();
    assert_eq!(reviewing(Some(&notes), &notes.kinds, home()), "write ~/Documents/notes.md");
    assert_eq!(
        reviewed(Verdict::Deny, None, None, Some(&notes), home()).unwrap(),
        "reviewer refused: write ~/Documents/notes.md"
    );
    // Without the record, the kinds name it.
    assert_eq!(reviewing(None, &[ExitKind::Host, ExitKind::Upload], home()), "host, upload");
}

#[test]
fn reviewer_allowed_desktop_read_form_label() {
    let hyprland = Grant::Desktop { desktop: DesktopKind::Hyprland };
    let mut monitors =
        requested("hyprctl monitors", &[ExitKind::DesktopIpc], vec![hyprland.clone()], &[]);
    monitors.record.facts.desktop_read = true;
    assert_eq!(
        reviewed(Verdict::Allow, Some(Risk::Low), None, Some(&monitors), home()).unwrap(),
        "reviewer allowed: the Hyprland socket, to read its state or reload it for this call \
         (low risk)"
    );
    // A form that types or runs commands says so.
    let exec =
        requested("hyprctl dispatch exec kitty", &[ExitKind::DesktopIpc], vec![hyprland], &[]);
    assert_eq!(
        reviewed(Verdict::Allow, None, None, Some(&exec), home()).unwrap(),
        "reviewer allowed: the Hyprland socket (it can type and run commands) for this call"
    );
    // An exit recorded before efr named the desktop keeps its words.
    let old = requested("xdotool type x", &[ExitKind::DesktopIpc], vec![], &[]);
    assert_eq!(
        reviewed(Verdict::Allow, None, None, Some(&old), home()).unwrap(),
        "reviewer allowed: the desktop (it can type and run commands) for this call"
    );
}

#[test]
fn desktop_exec_question_label() {
    let grants = vec![Grant::Desktop { desktop: DesktopKind::Wayland }];
    let info = info(&[ExitKind::DesktopIpc], Launch::Contained { grants });
    let record = record("wtype hello");
    let lines: Vec<String> =
        exit_lines(&info, Some(&record), home()).iter().map(|line| plain(line)).collect();
    assert!(
        lines.iter().any(|line| line.contains("the Wayland socket (it can type and run commands)")),
        "{lines:#?}"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.contains("runs in the sandbox with the Wayland socket for this call")),
        "{lines:#?}"
    );
}

#[test]
fn the_deletes_of_a_cache_count_their_paths_and_name_the_cache() {
    let paths = ["/home/u/.cache/go-build/ab/1", "/home/u/.cache/go-build/cd/2"];
    let mut deletes = requested("", &[ExitKind::Write], vec![], &paths);
    deletes.source = ExitSource::CacheDelete;
    assert_eq!(
        reviewed(Verdict::Allow, Some(Risk::Low), None, Some(&deletes), home()).unwrap(),
        "reviewer allowed: delete 2 paths in ~/.cache/go-build for this call (low risk)"
    );
    deletes.record.facts.targets.truncate(1);
    assert_eq!(
        reviewing(Some(&deletes), &deletes.kinds, home()),
        "delete 1 path in ~/.cache/go-build/ab"
    );
}

#[test]
fn rationale_with_control_and_format_characters_is_escaped() {
    // The rationale is the reviewer model's text: a hostile one could try to fake a
    // question row or turn the rest of the line around.
    let rationale = "ok\n? allow outside the sandbox\x1b[2J\u{202e}\u{200b}";
    let exit = requested("make", &[ExitKind::Outside], vec![], &[]);
    let lines = [
        reviewed(Verdict::Allow, None, Some(rationale), Some(&exit), home()).unwrap(),
        reviewed(Verdict::Deny, None, Some(rationale), Some(&exit), home()).unwrap(),
        reviewer_row(Verdict::AskUser, rationale),
    ];
    for line in &lines {
        let hidden = |c: char| c.is_control() || c == '\u{202e}' || c == '\u{200b}';
        assert!(!line.chars().any(hidden), "{line:?}");
        assert!(line.contains('\u{fffd}'), "{line:?}");
    }
}

#[test]
fn a_handed_over_question_says_what_the_reviewer_thought() {
    assert_eq!(
        reviewer_row(Verdict::AskUser, "no message of yours names this host"),
        "reviewer: unsure; no message of yours names this host"
    );
    assert_eq!(reviewer_row(Verdict::AskUser, " "), "reviewer: unsure");
    assert_eq!(no_answer_row(&[]), "reviewer: no answer");
    assert_eq!(
        no_answer_row(&["gpt-6-luna: parse error".to_owned(), "gpt-6.1-sol: refused".to_owned()]),
        "reviewer: no answer (skipped gpt-6-luna: parse error, gpt-6.1-sol: refused)"
    );
    let judged = Judgement {
        verdict: Verdict::AskUser,
        risk: Risk::Medium,
        user_authorization: UserAuthorization::Low,
        category: "network".to_owned(),
        rationale: "no message of yours names this host".to_owned(),
        refused: Vec::new(),
    };
    let info = ExitInfo {
        judged: Some(judged),
        ..info(&[ExitKind::Host], Launch::Contained { grants: vec![Grant::OpenNetwork] })
    };
    assert_eq!(
        exit_summary(&info, Some(&record("curl -LO https://example.com/tool.tar.gz")), home()),
        "leaves the sandbox: network; runs in the sandbox with host network for this call; \
         reviewer: unsure; no message of yours names this host"
    );
}

#[test]
fn the_verbose_verdict_names_the_model_the_chain_and_what_it_skipped() {
    assert_eq!(
        judge_details(
            Some("gpt-6-luna"),
            Some(ChainStep::TurnModel),
            Some(1830),
            false,
            &["claude-haiku-5-5: missing".to_owned()],
        )
        .unwrap(),
        "  model gpt-6-luna; the turn's model; 1830 ms; skipped claude-haiku-5-5: missing"
    );
    assert_eq!(judge_details(None, None, None, true, &[]).unwrap(), "  from the turn's cache");
    assert_eq!(judge_details(None, None, None, false, &[]), None);
    assert_eq!(
        exit_judged(JudgeKind::PresenceExpired, Verdict::Deny, None),
        "exit denied by nobody, while you were away"
    );
}

#[test]
fn explain_leaves_who_decides_to_the_reason_when_the_reviewer_may_judge_the_file() {
    let reviewed = explain(
        &SandboxExplainResult {
            reason: "a shell startup file (floor); a write goes to the reviewer when a message \
                     of yours names the file, and efr keeps a backup copy; else you decide"
                .to_owned(),
            ..explained(SandboxPathRole::Floor, true, false)
        },
        home(),
    );
    assert!(reviewed.ends_with("else you decide; a write is a persistence exit\n"), "{reviewed}");
    let synced = explain(
        &SandboxExplainResult {
            reason: "in a synced folder".to_owned(),
            write_exit: Some(ExitKind::SyncedWrite),
            ..explained(SandboxPathRole::ReadOnly, true, false)
        },
        home(),
    );
    assert!(synced.ends_with("a write is a synced write exit, user only\n"), "{synced}");
}

#[test]
fn the_paused_reviewer_and_the_away_expiry_say_what_happens_next() {
    assert_eq!(
        paused(PauseReason::InARow, 3),
        "reviewer paused for this turn: 3 actions in a row were refused; the next action that \
         needs it stops the turn"
    );
    assert_eq!(
        paused(PauseReason::PerTurn, 10),
        "reviewer paused for this turn: 10 actions of this turn were refused; the next action \
         that needs it stops the turn"
    );
    assert_eq!(presence_changed(Presence::Away, PresenceSource::User), "away (efr away)");
    assert_eq!(
        presence_changed(Presence::Away, PresenceSource::Timeout),
        "away (no input for a while)"
    );
    assert_eq!(presence_changed(Presence::Present, PresenceSource::Input), "back (input)");
}

#[test]
fn a_cache_delete_says_what_it_freed_and_where() {
    let paths: Vec<PathBuf> = ["/home/u/.cache/go-build/ab/1", "/home/u/.cache/go-build/cd/2"]
        .iter()
        .map(PathBuf::from)
        .collect();
    assert_eq!(
        cache_freed(&paths, 1_234_000_000, home()),
        "freed 1.2 GB in ~/.cache/go-build (2 paths)"
    );
    let spread = [PathBuf::from("/home/u/.cache/x/1"), PathBuf::from("/home/u/.cargo/registry/2")];
    assert_eq!(cache_freed(&spread, 3_100, home()), "freed 3.1 KB in ~ (2 paths)");
    assert_eq!(cache_freed(&[], 0, home()), "freed 0 B in the tool caches (0 paths)");
}

#[test]
fn the_verbose_record_names_the_cache_deletes_the_backup_the_edit_and_the_reviewer_count() {
    let mut record = record("");
    record.action.tool = "write_file".to_owned();
    record.action.edit = Some("alias k=kubectl\n".to_owned());
    record.facts.targets = vec![
        TargetFact { backup_before_write: true, ..target("/home/u/.zshrc") },
        TargetFact {
            class: Some(PathClassName::Cache),
            floor: false,
            ..target("/home/u/.cache/x")
        },
        TargetFact {
            class: Some(PathClassName::BuildOutput),
            floor: false,
            ..target("/home/u/p/app/target")
        },
        TargetFact {
            class: Some(PathClassName::Trash),
            floor: false,
            ..target("/home/u/.local/share/efr/trash/1")
        },
    ];
    record.facts.denials_in_a_row = 2;
    record.facts.denials_this_turn = 4;
    let lines =
        exit_record(&[ExitKind::Write], &[], ExitSource::CacheDelete, &record, home(), false)
            .join("\n");
    insta::assert_snapshot!(lines);
    assert!(!lines.contains("kubectl"), "the payload never shows: {lines}");
}

#[test]
fn a_changed_floor_file_names_its_backup_or_says_that_it_is_new() {
    let zshrc = Path::new("/home/u/.zshrc");
    assert_eq!(
        home_changed(
            zshrc,
            None,
            Some(Path::new("/home/u/.local/share/efr/file-backups/c/t/1/.zshrc")),
            home(),
            "\u{b7}"
        ),
        "changed ~/.zshrc \u{b7} backup at ~/.local/share/efr/file-backups/c/t/1/.zshrc"
    );
    assert_eq!(
        home_changed(
            Path::new("/home/u/.config/autostart/sync.desktop"),
            None,
            Some(Path::new("/home/u/.local/share/efr/file-backups/c/t/2/meta.json")),
            home(),
            "\u{b7}",
        ),
        "changed ~/.config/autostart/sync.desktop, which did not exist before \u{b7} record at \
         ~/.local/share/efr/file-backups/c/t/2/meta.json"
    );
    assert_eq!(home_changed(zshrc, None, None, home(), "\u{b7}"), "changed ~/.zshrc");
    // A path is shown safely: it cannot move the cursor or turn the line around.
    let hostile = home_changed(Path::new("/home/u/.zshrc\u{202e}\n"), None, None, home(), "\u{b7}");
    assert_eq!(hostile, "changed ~/.zshrc\u{fffd} ");
}

/// The live run (case 5.6): the line named the real file in `~/dotfiles` and not the
/// path through `~/.config/hypr` that the user named.
#[test]
fn backup_line_names_the_link_and_the_real_file() {
    let linked = Path::new("/home/u/.config/hypr/x.conf");
    let real = Path::new("/home/u/dotfiles/hypr/x.conf");
    assert_eq!(
        home_changed(
            linked,
            Some(real),
            Some(Path::new("/home/u/.local/share/efr/file-backups/c/t/1/x.conf")),
            home(),
            "\u{b7}",
        ),
        "changed ~/.config/hypr/x.conf (real file ~/dotfiles/hypr/x.conf) \u{b7} backup at \
         ~/.local/share/efr/file-backups/c/t/1/x.conf"
    );
    assert_eq!(
        home_changed(
            linked,
            Some(real),
            Some(Path::new("/home/u/.local/share/efr/file-backups/c/t/2/meta.json")),
            home(),
            "\u{b7}",
        ),
        "changed ~/.config/hypr/x.conf (real file ~/dotfiles/hypr/x.conf), which did not \
         exist before \u{b7} record at ~/.local/share/efr/file-backups/c/t/2/meta.json"
    );
    // A real file that is the path itself adds nothing.
    assert_eq!(
        home_changed(real, Some(real), None, home(), "\u{b7}"),
        "changed ~/dotfiles/hypr/x.conf"
    );
}

#[test]
fn bus_refusals_name_the_bus_the_service_and_the_short_member() {
    let entry = |bus, name: &str, member: &str, path: &str, count| BusRefusal {
        bus,
        name: name.to_owned(),
        member: member.to_owned(),
        path: path.to_owned(),
        count,
    };
    const SYSTEMD: &str = "org.freedesktop.systemd1";
    let refused = [
        entry(BusKind::System, SYSTEMD, "org.freedesktop.systemd1.Manager.StartUnit", "/a", 1),
        // Another interface keeps its whole name; the same line again adds its count.
        entry(BusKind::System, SYSTEMD, "org.freedesktop.DBus.Properties.Set", "/a", 2),
        entry(BusKind::System, SYSTEMD, "org.freedesktop.DBus.Properties.Set", "/b", 1),
        // A refusal of the bus itself names no member.
        entry(BusKind::Session, "org.freedesktop.Notifications", "", "", 1),
        // The names come from the command: they cannot drive the terminal.
        entry(BusKind::Session, "<invalid>", "a\x1b[2J", "<invalid>", 1),
    ];
    assert_eq!(
        bus_refused_lines(&refused, 4),
        [
            "bus: refused system org.freedesktop.systemd1 Manager.StartUnit",
            "bus: refused system org.freedesktop.systemd1 org.freedesktop.DBus.Properties.Set; \
             3 times",
            "bus: refused session org.freedesktop.Notifications",
            "bus: refused session <invalid> a\u{241b}[2J",
            "bus: and 4 more refused",
        ]
    );
    assert!(bus_refused_lines(&[], 0).is_empty());
    assert_eq!(bus_refused_lines(&[], 2), ["bus: and 2 more refused"]);
}

#[test]
fn check_shows_the_bus_filter() {
    let line = |status: SandboxStatus| {
        let result = AdminSandboxCheckResult {
            status,
            checks: Vec::new(),
            launch_us: None,
            snapshot_launch_us: None,
        };
        check(&result).lines().find(|line| line.starts_with("bus filter ")).map(str::to_owned)
    };
    let on = SandboxStatus { bus_proxy: true, ..ready() };
    assert_eq!(line(on).as_deref(), Some("bus filter on"));
    let off =
        SandboxStatus { bus_proxy_off: Some(efr_protocol::BusProxyOff::NoProgram), ..ready() };
    assert_eq!(line(off).as_deref(), Some("bus filter off (xdg-dbus-proxy is not installed)"));
    assert_eq!(line(SandboxStatus::unavailable("no bwrap")), None);
}

/// TM-Endings frame 10, rows 1 and 2: the line of the reviewer's allow and the trace of
/// the sandbox, each one muted row, in the three depths.
#[test]
fn the_reviewer_and_sandbox_notices_are_the_endings_board() {
    use efr_test_support::design::{Depth, Frame, assert_rows};

    use crate::format::ending::rows;
    use crate::testing::design_options;

    let write = Grant::Write { path: PathBuf::from("/home/u/.local/share/efr") };
    let exit = requested("touch ~/.local/share/efr/x", &[ExitKind::Write], vec![write], &[]);
    let reviewer = reviewed(Verdict::Allow, Some(Risk::Low), None, Some(&exit), home()).unwrap();
    let trace = contained_trace(true, Views::default(), TraceNetwork::Proxy, &["app".to_owned()]);
    let frame = Frame::load("TM-Endings", 10).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let written: String = [&reviewer, &trace]
            .iter()
            .map(|line| rows(&[((*line).clone(), Tone::Dim)], 0, &options))
            .collect();
        assert_rows(&frame, 1..=2, &written, depth);
    }
}

/// R2-N2: when efrd opens another path than the call asked for (the nearest dir that
/// exists), the row of the reviewer's allow names both: `✓ reviewer allowed · write
/// ~/.config (for ~/.config/imv/config)` (LN7-Calls 1). At 60 columns the asked path is
/// cut first and keeps its file name, and the granted path stays whole (LN7-Calls 2 C);
/// only when that does not fit is the granted path cut in its middle too. Through a
/// pipe nothing is cut. The same paths show the row as before.
#[test]
fn an_allow_names_the_granted_and_the_asked_path() {
    use super::{Judged, judged_row};
    use crate::format::lane_options;

    let judged = Judged {
        judge: JudgeKind::Classifier,
        verdict: Verdict::Allow,
        risk: Some(Risk::Low),
        category: None,
        rationale: Some("you asked for imv"),
        skipped: &[],
    };
    let exit = |granted: &str, asked: &str| {
        let write = Grant::Write { path: PathBuf::from(granted) };
        requested("mkdir -p ~/.config/imv", &[ExitKind::Write], vec![write], &[asked])
    };
    let row = |exit: &Requested, options: &RenderOptions| {
        let pieces = judged_row(&judged, Some(exit), home(), options).unwrap();
        pieces.iter().map(|(text, _)| text.as_str()).collect::<String>()
    };
    let lane = |cols| lane_options(&RenderOptions::new(cols));
    let config = exit("/home/u/.config", "/home/u/.config/imv/config");
    assert_eq!(
        row(&config, &lane(100)),
        "\u{2713} reviewer allowed \u{b7} write ~/.config (for ~/.config/imv/config)"
    );
    assert_eq!(
        row(&config, &lane(60)),
        "\u{2713} reviewer allowed \u{b7} write ~/.config (for ~/\u{2026}/config)"
    );
    let pipe = RenderOptions::new(60).with_terminal(false);
    assert_eq!(
        row(&config, &pipe),
        "\u{2713} reviewer allowed \u{b7} write ~/.config (for ~/.config/imv/config)"
    );
    // NOTE: the granted path is cut only when the asked path with its file name alone
    // leaves no room for it.
    let deep = exit("/home/u/.local/share", "/home/u/.local/share/applications/imv.desktop");
    assert_eq!(
        row(&deep, &lane(70)),
        "\u{2713} reviewer allowed \u{b7} write ~/.local/share (for ~/\u{2026}/imv.desktop)"
    );
    assert_eq!(
        row(&deep, &lane(61)),
        "\u{2713} reviewer allowed \u{b7} write ~/\u{2026}/share (for ~/\u{2026}/imv.desktop)"
    );
    // NOTE: a destructive exit names its targets itself, so they are not asked twice.
    let mut both = exit("/home/u/.config", "/home/u/.config/imv/config");
    both.kinds = vec![ExitKind::Destructive, ExitKind::Write];
    assert_eq!(
        row(&both, &lane(100)),
        "\u{2713} reviewer allowed \u{b7} destroy or overwrite ~/.config/imv/config; write \
         ~/.config"
    );
    let same = exit("/home/u/.config/imv/config", "/home/u/.config/imv/config");
    assert_eq!(
        row(&same, &lane(100)),
        "\u{2713} reviewer allowed \u{b7} write ~/.config/imv/config"
    );
}
