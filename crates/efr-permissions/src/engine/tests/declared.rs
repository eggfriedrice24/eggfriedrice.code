//! Decision tables for the declared needs of `auto` (efr's r014 plan, 3.1 to 3.9): a
//! call gets more than its sandbox only for a need that the model declared, each need
//! stays in the sandbox but `needs.outside`, a need that efr cannot use or serve is an
//! error, and a read of the line only refuses or makes a route stricter.

use std::path::PathBuf;

use efr_protocol::{
    BusKind, DesktopKind, ExitKind, ExitSource, Grant, Mode, NeedView, Needs, Origin, Scope,
};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::auto::{auto_locations, decide, engine, in_auto, kinds, shell};
use super::input;
use crate::exits::{Ecosystem, ONE_COMMAND};
use crate::{
    Action, Approver, AutoSupport, CallFacts, Cause, Decision, DecisionInput, Effect, Egress,
    Engine, ExitNeed, Policy, Resource, Rule, Subject, TargetKind, WriteBind, job_refusal,
};

const APP: &str = "/home/u/p/app";

/// The texts of the need errors of `decision`, in order.
fn errors(decision: &Decision) -> Vec<String> {
    decision
        .reasons()
        .iter()
        .filter_map(|reason| match (&reason.subject, &reason.cause) {
            (Subject::Needs, Cause::NeedError { text }) => Some(text.clone()),
            _ => None,
        })
        .collect()
}

/// The one exit of `decision`.
fn only_exit(decision: &Decision) -> ExitNeed {
    let exits: Vec<&ExitNeed> = decision.exits().collect();
    let [need] = exits.as_slice() else { panic!("one exit: {exits:?}") };
    (*need).clone()
}

/// Facts that give each of `targets` its kind, `None` for a missing path.
fn targets(targets: &[(&str, Option<TargetKind>)]) -> CallFacts {
    CallFacts {
        targets: targets.iter().map(|(path, kind)| (PathBuf::from(path), *kind)).collect(),
        ..CallFacts::default()
    }
}

fn write(paths: &[&str]) -> Needs {
    Needs { write: paths.iter().map(|path| (*path).to_owned()).collect(), ..Needs::default() }
}

const DIR: Option<TargetKind> = Some(TargetKind::Dir);
const FILE: Option<TargetKind> = Some(TargetKind::File);

/// Each row of the bind table of `needs.write` (efr's r015 fix plan, B2): the bind and
/// the grant, all in the sandbox. A path opens only itself, never its directory.
#[rstest]
#[case::existing_dir("~/Documents", &[("/home/u/Documents", DIR)], WriteBind::Target, "/home/u/Documents")]
#[case::file_in_a_dir(
    "~/Documents/plan.md",
    &[("/home/u/Documents/plan.md", FILE), ("/home/u/Documents", DIR)],
    WriteBind::TargetOnly,
    "/home/u/Documents/plan.md"
)]
#[case::file_with_no_fact("~/Documents/plan.md", &[], WriteBind::TargetOnly, "/home/u/Documents/plan.md")]
#[case::file_in_a_shared_dir("~/.tmux.conf", &[("/home/u/.tmux.conf", FILE)], WriteBind::TargetOnly, "/home/u/.tmux.conf")]
#[case::new_file_in_a_dir(
    "~/Documents/new.md",
    &[("/home/u/Documents/new.md", None), ("/home/u/Documents", DIR)],
    WriteBind::MakeFile,
    "/home/u/Documents/new.md"
)]
#[case::new_dir_in_a_dir(
    "~/Documents/new/",
    &[("/home/u/Documents/new", None), ("/home/u/Documents", DIR)],
    WriteBind::MakeDir,
    "/home/u/Documents/new"
)]
#[case::new_file_in_home("~/notes.txt", &[("/home/u/notes.txt", None), ("/home/u", DIR)], WriteBind::MakeFile, "/home/u/notes.txt")]
#[case::new_dir_in_home("~/newdir/", &[("/home/u/newdir", None), ("/home/u", DIR)], WriteBind::MakeDir, "/home/u/newdir")]
#[case::new_file_in_config(
    "~/.config/tool.toml",
    &[("/home/u/.config/tool.toml", None), ("/home/u/.config", DIR)],
    WriteBind::MakeFile,
    "/home/u/.config/tool.toml"
)]
#[case::missing_dir_on_the_way(
    "~/newproj/src/main.rs",
    &[("/home/u/newproj/src/main.rs", None), ("/home/u/newproj/src", None), ("/home/u/newproj", None), ("/home/u", DIR)],
    WriteBind::MakeFirstDir("/home/u/newproj".into()),
    "/home/u/newproj"
)]
fn a_declared_write_is_a_contained_bind(
    #[case] word: &str,
    #[case] facts: &[(&str, Option<TargetKind>)],
    #[case] bind: WriteBind,
    #[case] granted: &str,
) {
    let decision =
        decide(shell("./setup.sh").with_needs(write(&[word])).with_facts(targets(facts)));
    assert_eq!(decision.effect(), Effect::Ask, "{word}");
    let need = only_exit(&decision);
    assert_eq!(need.kind, ExitKind::Write, "{word}");
    assert_eq!(need.bind, Some(bind), "{word}");
    assert_eq!(need.grants, [Grant::Write { path: granted.into() }], "{word}");
    assert_eq!(need.approver, Approver::Classifier, "{word}");
    assert_eq!(need.source, ExitSource::Needs, "{word}");
    assert!(!need.runs_unsandboxed(), "{word}");
}

/// A named file that is a link: the plan binds the file behind it, so the need names
/// that file in a note for the record and the question. A link is no refusal, and a
/// file that is no link gets no note.
#[test]
fn a_declared_write_of_a_link_names_the_file_behind_it() {
    let mut facts = targets(&[("/home/u/notes/todo.txt", FILE), ("/home/u/notes", DIR)]);
    let real = |to: &str| vec![(PathBuf::from("/home/u/notes/todo.txt"), PathBuf::from(to))];
    facts.real_paths = real("/home/u/Documents/tax.txt");
    let needs = write(&["~/notes/todo.txt"]);
    let decision = decide(shell("./edit.sh").with_needs(needs.clone()).with_facts(facts.clone()));
    let need = only_exit(&decision);
    assert_eq!(need.bind, Some(WriteBind::TargetOnly));
    assert_eq!(need.notes, ["a link to ~/Documents/tax.txt: the call writes that path"]);
    facts.real_paths = real("/home/u/notes/todo.txt");
    let decision = decide(shell("./edit.sh").with_needs(needs).with_facts(facts));
    assert!(only_exit(&decision).notes.is_empty());
}

/// A `deny` or `ask` rule of the user sees each path of a declared need, also when no
/// path of the line names it (efr's r014 plan, 2.3): the target, and the directory that
/// a `Parent` bind opens. A built-in rule is no such rule.
#[rstest]
#[case::deny_the_dir_of_a_file(
    Rule::new(Action::Write, Resource::Under("~/Documents/tax".into()), Effect::Deny),
    write(&["~/Documents/tax/2025.ods"]),
    Effect::Deny
)]
#[case::ask_the_file(
    Rule::new(Action::Write, Resource::Under("~/Documents/tax/2025.ods".into()), Effect::Ask),
    write(&["~/Documents/tax/2025.ods"]),
    Effect::Ask
)]
#[case::deny_an_unmask(
    Rule::new(Action::Read, Resource::Under("~/.ssh".into()), Effect::Deny),
    Needs { unmask: vec!["~/.ssh".to_owned()], ..Needs::default() },
    Effect::Deny
)]
#[case::deny_a_socket(
    Rule::new(Action::Write, Resource::Under("~/run".into()), Effect::Deny),
    Needs { sockets: vec!["~/run/app.sock".to_owned()], ..Needs::default() },
    Effect::Deny
)]
fn a_user_rule_sees_the_paths_of_a_declared_need(
    #[case] rule: Rule,
    #[case] needs: Needs,
    #[case] effect: Effect,
) {
    let facts = targets(&[
        ("/home/u/Documents/tax/2025.ods", FILE),
        ("/home/u/Documents/tax", DIR),
        ("/home/u/.ssh", DIR),
    ]);
    let call =
        || shell("bash $SCRATCH/tidy.sh").with_needs(needs.clone()).with_facts(facts.clone());
    let engine = Engine::with_rules(auto_locations(), Policy::new(vec![rule]).unwrap());
    let decision = engine.decide(&in_auto(call()));
    assert_eq!(decision.effect(), effect, "{needs:?}");
    assert!(
        decision.deciding().any(|reason| matches!(reason.cause, Cause::Rule { .. })
            && matches!(reason.subject, Subject::Path { .. })),
        "{decision:#?}"
    );
    // With no rule of the user the same need goes to the reviewer.
    assert_eq!(decide(call()).effect(), Effect::Ask, "{needs:?}");
    assert!(decide(call()).deciding().all(|reason| !matches!(reason.cause, Cause::Rule { .. })));
}

/// A path of `needs.write` below a directory that holds two or more projects never
/// binds that directory, which would open every project in it (r015 review, S7): the
/// file alone is bound, or efrd makes it first. The turn runs at home scope, so the
/// projects are no write roots and `~/p` is no shared directory.
#[rstest]
#[case::existing_file("~/p/todo.txt", &[("/home/u/p/todo.txt", FILE), ("/home/u/p", DIR)], WriteBind::TargetOnly, "/home/u/p/todo.txt")]
#[case::new_file("~/p/notes.txt", &[("/home/u/p/notes.txt", None), ("/home/u/p", DIR)], WriteBind::MakeFile, "/home/u/p/notes.txt")]
#[case::new_dir("~/p/new/", &[("/home/u/p/new", None), ("/home/u/p", DIR)], WriteBind::MakeDir, "/home/u/p/new")]
#[case::existing_dir("~/p/notes", &[("/home/u/p/notes", DIR), ("/home/u/p", DIR)], WriteBind::Target, "/home/u/p/notes")]
fn a_declared_write_never_binds_a_dir_of_two_projects(
    #[case] word: &str,
    #[case] facts: &[(&str, Option<TargetKind>)],
    #[case] bind: WriteBind,
    #[case] granted: &str,
) {
    let locations = super::locations().with_project(super::id(6), "/home/u/p/web").unwrap();
    let engine = Engine::with_defaults(locations);
    let call = shell("./tidy.sh").with_needs(write(&[word])).with_facts(targets(facts));
    let input = DecisionInput { mode: Mode::Auto, ..input(call, Scope::Machine, Origin::Shell) };
    let need = only_exit(&engine.decide(&input));
    assert_eq!(need.bind, Some(bind), "{word}");
    assert_eq!(need.grants, [Grant::Write { path: granted.into() }], "{word}");
}

#[test]
fn a_declared_write_in_a_write_root_needs_nothing() {
    for word in ["src/x", "/tmp/x", "~/p/lib/x", "~/.cache/x"] {
        let decision = decide(shell("./x.sh").with_needs(write(&[word])));
        assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]), "{word}");
    }
}

#[test]
fn a_declared_write_of_a_synced_folder_is_bound_on_the_strict_route() {
    let facts = targets(&[("/home/u/Dropbox/a.txt", FILE), ("/home/u/Dropbox", DIR)]);
    let decision = decide(
        shell("cp x ~/Dropbox/a.txt").with_needs(write(&["~/Dropbox/a.txt"])).with_facts(facts),
    );
    let need = only_exit(&decision);
    assert_eq!(need.kind, ExitKind::SyncedWrite);
    assert_eq!(need.approver, Approver::User);
    assert_eq!(need.grants, [Grant::Write { path: "/home/u/Dropbox/a.txt".into() }]);
    assert!(!need.runs_unsandboxed());
}

/// Each error of `needs.write`, with its exact text: the call does not run, and no
/// exit leaves the sandbox for it.
#[rstest]
#[case::floor("~/.zshrc", "~/.zshrc", "it runs code later")]
#[case::autostart(
    "~/.config/autostart/x.desktop",
    "~/.config/autostart/x.desktop",
    "it runs code later"
)]
#[case::project_floor(".envrc", "~/p/app/.envrc", "it runs code later")]
#[case::mask("~/.zsh_history", "~/.zsh_history", "the sandbox hides it")]
#[case::env_file(".env", "~/p/app/.env", "the sandbox hides it")]
#[case::home("~", "~", "it is at or above a write root")]
#[case::project_root(".", "~/p/app", "it is at or above a write root")]
#[case::two_projects("~/p", "~/p", "it is at or above a write root")]
#[case::above_config("~/.config", "~/.config", "it is at or above a write root")]
#[case::root("/", "/", "it is at or above a write root")]
#[case::outside_home("/etc/hosts", "/etc/hosts", "it is outside the home directory")]
#[case::srv("/srv/data/x", "/srv/data/x", "it is outside the home directory")]
fn a_declared_write_that_no_bind_serves_is_an_error(
    #[case] word: &str,
    #[case] shown: &str,
    #[case] why: &str,
) {
    let decision = decide(shell("./x.sh").with_needs(write(&[word])));
    assert_eq!(decision.effect(), Effect::Deny, "{word}");
    assert_eq!(kinds(&decision), [], "{word}");
    assert_eq!(
        errors(&decision),
        [format!(
            "needs.write {shown}: efr cannot open this path in the sandbox ({why}). Use \
             write_file or edit for a file, or run the one command with needs.outside."
        )],
        "{word}"
    );
}

#[rstest]
#[case::hosts(
    Needs { hosts: vec!["not a host".to_owned()], ..Needs::default() },
    "needs.hosts \"not a host\" is no host. Name a host, or a host and a port, such as \
     gitlab.com or github.com:22."
)]
#[case::hosts_not_ascii(
    Needs { hosts: vec!["bücher.example".to_owned()], ..Needs::default() },
    "needs.hosts \"bücher.example\" is no host. Name a host, or a host and a port, such as \
     gitlab.com or github.com:22. Write a host that is not ASCII in its xn-- form."
)]
#[case::device(
    Needs { device: Some("/home/u/disk.img".to_owned()), ..Needs::default() },
    "needs.device \"/home/u/disk.img\" is no device node."
)]
#[case::relative_write(
    Needs { write: vec!["~bob/x".to_owned()], ..Needs::default() },
    "needs.write \"~bob/x\" is no path that efr can read. Name an absolute path, or a path \
     that starts with ~/."
)]
#[case::view_network(
    Needs { view: vec![NeedView::Network], ..Needs::default() },
    "needs.view network is off on this machine (network.netview is false, or its self-test \
     failed). Use needs.network."
)]
#[case::view_bus(
    Needs { view: vec![NeedView::SystemBus], ..Needs::default() },
    "needs.view system_bus is off on this machine (dbus.proxy is false, or its self-test \
     failed). Use needs.bus."
)]
#[case::view_mounts(
    Needs { view: vec![NeedView::Mounts], ..Needs::default() },
    "needs.view mounts is off on this machine (efr has no mount view). Use needs.outside."
)]
fn a_need_that_efr_cannot_use_is_an_error(#[case] needs: Needs, #[case] text: &str) {
    let decision = decide(shell("./x.sh").with_needs(needs));
    assert_eq!(decision.effect(), Effect::Deny);
    assert_eq!(errors(&decision), [text]);
    let reason = decision.deciding().next().unwrap();
    assert_eq!(reason.for_model().to_string(), format!("the needs of the call: deny: {text}"));
}

#[test]
fn a_need_that_the_sandbox_gives_already_is_no_error() {
    let needs = Needs {
        write: vec!["src/x".to_owned()],
        device: Some("/dev/null".to_owned()),
        ..Needs::default()
    };
    let decision = decide(shell("./x.sh").with_needs(needs));
    assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]));
    // A listed host under the proxy is a note, not an error.
    let needs = Needs { hosts: vec!["crates.io".to_owned()], ..Needs::default() };
    let decision =
        super::proxy::proxy_engine().decide(&in_auto(shell("cargo fetch").with_needs(needs)));
    assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]));
    assert_eq!(decision.notes().len(), 1, "{:?}", decision.notes());
}

#[test]
fn the_whole_network_is_a_host_exit_on_the_strict_route() {
    let needs = Needs { network: true, ..Needs::default() };
    for egress in [Egress::None, Egress::Proxy] {
        let engine = engine().with_support(AutoSupport { egress, ..AutoSupport::default() });
        let decision = engine.decide(&in_auto(shell("ping -c1 1.1.1.1").with_needs(needs.clone())));
        let need = only_exit(&decision);
        assert_eq!((need.kind, need.grants.clone()), (ExitKind::Host, vec![Grant::OpenNetwork]));
        assert_eq!(need.approver, Approver::User, "{egress:?}");
        assert_eq!(&*need.part, "needs.network");
        assert!(!need.runs_unsandboxed());
        assert!(!job_refusal(&need), "a job may hold the network");
    }
    // Under the proxy a host that opens the whole network takes the same route; a host of
    // its own stays with the reviewer.
    let proxy =
        engine().with_support(AutoSupport { egress: Egress::Proxy, ..AutoSupport::default() });
    for (word, approver) in [
        ("10.0.0.1", Approver::User),
        ("gitlab.com:22", Approver::User),
        ("gitlab.com", Approver::Classifier),
    ] {
        let needs = Needs { hosts: vec![word.to_owned()], ..Needs::default() };
        let need = only_exit(&proxy.decide(&in_auto(shell("x").with_needs(needs))));
        assert_eq!(need.approver, approver, "{word}");
    }
}

#[test]
fn a_view_is_a_grant_with_no_exit_and_no_review() {
    let support =
        AutoSupport { netview: true, mount_view: true, bus_proxy: true, ..AutoSupport::default() };
    let engine = engine().with_support(support);
    let needs = Needs { view: NeedView::ALL.to_vec(), ..Needs::default() };
    let decision =
        engine.decide(&in_auto(shell("ss -tln; df -h; systemctl --failed").with_needs(needs)));
    assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]));
    assert_eq!(
        decision.view_grants().cloned().collect::<Vec<_>>(),
        [
            Grant::NetView,
            Grant::BusFilter { bus: BusKind::System },
            Grant::BusFilter { bus: BusKind::Session }
        ]
    );
    // A script gets a view only when the call declares it: the line gives none.
    for line in ["ss -tln", "systemctl --failed", "notify-send done"] {
        let decision = engine.decide(&in_auto(shell(line)));
        assert_eq!(decision.view_grants().count(), 0, "{line:?}");
    }
}

/// `needs.network` gives the machine's namespace, which holds the network view: efr
/// drops the view, gives the one exit of the network, and tells the model why.
#[test]
fn the_network_view_beside_the_whole_network_is_dropped_with_a_note() {
    for netview in [true, false] {
        let support = AutoSupport { netview, bus_proxy: true, ..AutoSupport::default() };
        let needs = Needs {
            network: true,
            view: vec![NeedView::Network, NeedView::SystemBus],
            reason: Some("the user asked for the open ports and a ping".to_owned()),
            ..Needs::default()
        };
        assert!(needs.check().is_ok());
        let decision = engine()
            .with_support(support)
            .decide(&in_auto(shell("ss -tlnp; ping -c1 1.1.1.1").with_needs(needs)));
        assert!(errors(&decision).is_empty(), "{:?}", errors(&decision));
        let need = only_exit(&decision);
        assert_eq!((&*need.part, need.grants), ("needs.network", vec![Grant::OpenNetwork]));
        assert_eq!(
            decision.view_grants().cloned().collect::<Vec<_>>(),
            [Grant::BusFilter { bus: BusKind::System }],
            "netview {netview}"
        );
        assert_eq!(
            decision.notes(),
            ["[efr: needs.network gives the machine's network, so the call has the network \
              view with no needs.view entry.]"]
        );
    }
    // The view alone keeps its grant and has no note.
    let alone = Needs { view: vec![NeedView::Network], ..Needs::default() };
    let support = AutoSupport { netview: true, ..AutoSupport::default() };
    let decision =
        engine().with_support(support).decide(&in_auto(shell("ss -tln").with_needs(alone)));
    assert_eq!(decision.view_grants().cloned().collect::<Vec<_>>(), [Grant::NetView]);
    assert!(decision.notes().is_empty());
}

#[test]
fn each_desktop_gets_its_own_grant_on_the_strict_route() {
    let needs =
        Needs { desktop: vec![DesktopKind::Hyprland, DesktopKind::Wayland], ..Needs::default() };
    let decision = decide(shell("hyprctl monitors").with_needs(needs));
    let found: Vec<(ExitKind, Vec<Grant>, Approver)> =
        decision.exits().map(|need| (need.kind, need.grants.clone(), need.approver)).collect();
    assert_eq!(
        found,
        [
            (
                ExitKind::DesktopIpc,
                vec![Grant::Desktop { desktop: DesktopKind::Hyprland }],
                Approver::User
            ),
            (
                ExitKind::DesktopIpc,
                vec![Grant::Desktop { desktop: DesktopKind::Wayland }],
                Approver::User
            ),
        ]
    );
    assert!(decision.exits().all(|need| job_refusal(need) && !need.runs_unsandboxed()));
}

#[rstest]
#[case::docker("/var/run/docker.sock")]
#[case::podman("/run/user/1000/podman/podman.sock")]
#[case::user_manager("/run/user/1000/systemd/private")]
fn a_container_socket_is_bound_in_the_sandbox_on_the_strict_route(#[case] socket: &str) {
    let needs = Needs { sockets: vec![socket.to_owned()], ..Needs::default() };
    let decision = decide(
        shell("for i in 1 2 3; do docker stats --no-stream; sleep 5; done")
            .with_needs(needs.clone()),
    );
    let need = only_exit(&decision);
    assert_eq!(need.kind, ExitKind::Privilege);
    assert_eq!(need.grants, [Grant::Socket { path: socket.into() }]);
    assert_eq!(need.approver, Approver::User);
    assert!(!need.runs_unsandboxed(), "the rest of the line stays in the sandbox");
    // No job holds it.
    let job = decide(shell("docker stats").with_needs(needs).with_background());
    assert_eq!(job.effect(), Effect::Deny);
    assert!(job.deciding().all(|reason| reason.cause == Cause::NotAsJob));
}

#[rstest]
#[case::sudo("sudo pacman -S ripgrep", "sudo")]
#[case::path("/usr/bin/sudo make install", "sudo")]
#[case::behind_env("env FOO=1 sudo ls", "sudo")]
#[case::doas("doas pacman -S x", "doas")]
#[case::pkexec("pkexec systemctl restart x", "pkexec")]
#[case::run0("run0 ls", "run0")]
#[case::in_a_pipe("ls | xargs sudo rm", "sudo")]
#[case::beside_other_work("make && sudo make install", "sudo")]
fn a_privileged_program_with_no_outside_need_is_refused_at_once(
    #[case] line: &str,
    #[case] program: &str,
) {
    for needs in [None, Some(write(&["~/notes.txt"]))] {
        let mut requirements = shell(line).with_interactive();
        if let Some(needs) = needs.clone() {
            requirements = requirements.with_needs(needs);
        }
        let decision = decide(requirements);
        assert_eq!(decision.effect(), Effect::Deny, "{line:?}");
        let refused: Vec<&Cause> = decision.deciding().map(|reason| &reason.cause).collect();
        assert_eq!(refused, [&Cause::NeedsOutside { program: program.to_owned() }], "{line:?}");
        assert_eq!(
            crate::needs_outside_text(program),
            format!(
                "{program} does not work in the auto sandbox. Call again with needs.outside, \
                 with this command alone in the line."
            )
        );
    }
}

#[test]
fn a_privileged_word_in_a_line_that_efr_cannot_split_is_no_refusal() {
    for line in ["echo $(sudo cat /etc/shadow)", "x=`sudo id`", "eval sudo ls"] {
        let decision = decide(shell(line));
        assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]), "{line:?}");
    }
}

#[test]
fn an_outside_line_of_sudo_is_a_privilege_exit_that_the_reviewer_takes() {
    let decision = decide(
        shell("sudo pacman -S ripgrep").with_needs(Needs { outside: true, ..Needs::default() }),
    );
    assert_eq!(decision.effect(), Effect::Ask);
    let need = only_exit(&decision);
    assert_eq!(need.kind, ExitKind::Privilege);
    assert_eq!(&*need.part, "sudo pacman -S ripgrep");
    assert_eq!(need.approver, Approver::User);
    assert!(need.runs_unsandboxed());
    let causes: Vec<&Cause> = decision.deciding().map(|reason| &reason.cause).collect();
    assert_eq!(
        causes,
        [
            &Cause::Privileged { program: "sudo".to_owned() },
            &Cause::Exit { kind: ExitKind::Privilege }
        ]
    );
    // No job holds an `outside` line.
    let job = decide(
        shell("make").with_needs(Needs { outside: true, ..Needs::default() }).with_background(),
    );
    assert_eq!(job.effect(), Effect::Deny);
    assert!(job.deciding().all(|reason| reason.cause == Cause::NotAsJob));
}

#[test]
fn only_needs_outside_leaves_the_sandbox() {
    let all = Needs {
        write: vec!["~/Documents".to_owned(), "~/Dropbox/x".to_owned()],
        hosts: vec!["gitlab.com".to_owned(), "10.0.0.1".to_owned()],
        network: true,
        sockets: vec!["/var/run/docker.sock".to_owned(), "/run/user/1000/app.sock".to_owned()],
        bus: Some(BusKind::Session),
        desktop: vec![DesktopKind::X11],
        device: Some("/dev/nvme0n1".to_owned()),
        unmask: vec!["~/.ssh".to_owned()],
        env: vec!["GH_TOKEN".to_owned()],
        keyring: true,
        ..Needs::default()
    };
    let decision = decide(shell("./x.sh").with_needs(all.clone()));
    assert!(decision.exits().count() > 10, "{:?}", kinds(&decision));
    assert!(!decision.exits().any(ExitNeed::runs_unsandboxed), "{:?}", kinds(&decision));
    let decision = decide(shell("./x.sh").with_needs(Needs { outside: true, ..Needs::default() }));
    assert!(decision.exits().all(ExitNeed::runs_unsandboxed));
}

/// The delete guard of full mode reads each shell line of `auto` (efr's r014 plan, 3.9).
#[rstest]
#[case::home("rm -rf ~", true, true)]
#[case::root("rm -rf /", true, true)]
#[case::above_home("rm -rf /home", true, true)]
#[case::system_dir("rm -rf /etc", true, true)]
#[case::two_projects("rm -rf ~/p", true, true)]
#[case::efr_files("rm -rf ~/.config/efr", true, true)]
#[case::a_secret("rm -rf ~/.ssh", true, true)]
#[case::a_floor("rm ~/.zshrc*", true, true)]
#[case::project_root("rm -rf ~/p/app", false, false)]
#[case::unreadable("rm -rf \"$BUILD\"/*", false, true)]
#[case::plain("rm -rf target", false, false)]
fn the_delete_guard_refuses_large_trees_before_any_review(
    #[case] line: &str,
    #[case] contained_refused: bool,
    #[case] outside_refused: bool,
) {
    let refused = |decision: &Decision| {
        decision.effect() == Effect::Deny
            && decision.deciding().all(|reason| reason.cause == Cause::GuardedDelete)
    };
    let contained = decide(shell(line));
    assert_eq!(refused(&contained), contained_refused, "{line:?} contained: {contained:?}");
    if !contained_refused {
        assert_eq!(contained.effect(), Effect::Contain, "{line:?}");
    }
    let outside = decide(shell(line).with_needs(Needs { outside: true, ..Needs::default() }));
    assert_eq!(refused(&outside), outside_refused, "{line:?} outside: {outside:?}");
}

/// A target that efr knows only from the dir of the command runs in the sandbox at
/// home, as a target that efr cannot read did before; with `needs.outside` it is
/// refused, now with its path (efr's r017 plan, D27 and 3.6).
#[rstest]
#[case::cd_then_everything("cd sub && rm -rf *")]
#[case::cd_downloads_then_everything("cd ~/Downloads/x && rm -rf *")]
#[case::everything_here("rm -rf *")]
#[case::pwd("rm -rf $PWD")]
#[case::find_to_xargs("find ~ | xargs rm -rf")]
fn a_target_from_the_dir_runs_contained_at_home(#[case] line: &str) {
    let at_home = || shell(line).with_command_dir("/home/u");
    let contained = decide(at_home());
    assert_eq!(contained.effect(), Effect::Contain, "{line:?}: {contained:?}");
    let outside = decide(at_home().with_needs(Needs { outside: true, ..Needs::default() }));
    assert_eq!(outside.effect(), Effect::Deny, "{line:?}: {outside:?}");
    let targets: Vec<String> =
        outside.critical().map(|delete| delete.describe("/home/u".as_ref())).collect();
    assert!(targets.contains(&"~ (your home directory)".to_owned()), "{line:?}: {targets:?}");
    assert!(outside.deciding().all(|reason| reason.cause == Cause::GuardedDelete), "{line:?}");
}

#[test]
fn an_outside_line_that_deletes_one_project_gets_a_note() {
    let decision =
        decide(shell("rm -rf ~/p/app").with_needs(Needs { outside: true, ..Needs::default() }));
    assert_eq!(decision.effect(), Effect::Ask);
    let need = only_exit(&decision);
    assert!(
        need.notes.contains(&"the line deletes the project ~/p/app".to_owned()),
        "{:?}",
        need.notes
    );
    // One delete of a large tree refuses the whole line, also beside a project.
    let decision =
        decide(shell("rm -rf ~/old ~").with_needs(Needs { outside: true, ..Needs::default() }));
    assert_eq!(decision.effect(), Effect::Deny);
}

#[rstest]
#[case::crates(&["crates.io", "static.crates.io"], false, Some(Ecosystem::Crates))]
#[case::npm(&["registry.npmjs.org"], false, Some(Ecosystem::Npm))]
#[case::mixed(&["crates.io", "registry.npmjs.org"], false, None)]
#[case::other(&["gitlab.com"], false, None)]
#[case::with_the_whole_network(&["crates.io"], true, None)]
fn the_registry_key_reads_the_declared_hosts(
    #[case] hosts: &[&str],
    #[case] network: bool,
    #[case] expected: Option<Ecosystem>,
) {
    let needs = Needs {
        hosts: hosts.iter().map(|host| (*host).to_owned()).collect(),
        network,
        ..Needs::default()
    };
    assert_eq!(crate::exits::registry(&needs), expected, "{hosts:?}");
}

/// The invariant of the rule, part 2 (efr's r014 plan, 6.2): the exits, the views and
/// the errors of a line with needs equal those of `true` with the same needs. Only the
/// rules of 2.3 and the labels of 3.7 may differ.
#[test]
fn the_line_changes_no_grant_of_the_needs() {
    let sets = [
        Needs::default(),
        write(&["~/notes.txt"]),
        Needs { hosts: vec!["gitlab.com".to_owned()], ..Needs::default() },
        Needs { network: true, ..Needs::default() },
        Needs { sockets: vec!["/var/run/docker.sock".to_owned()], ..Needs::default() },
        Needs { bus: Some(BusKind::System), ..Needs::default() },
        Needs { desktop: vec![DesktopKind::Hyprland], ..Needs::default() },
        Needs { device: Some("/dev/nvme0n1".to_owned()), ..Needs::default() },
        Needs { unmask: vec!["~/.config/gh/hosts.yml".to_owned()], ..Needs::default() },
        Needs { env: vec!["GH_TOKEN".to_owned()], ..Needs::default() },
        Needs { keyring: true, ..Needs::default() },
        Needs { view: vec![NeedView::Network], ..Needs::default() },
        write(&["~/.zshrc"]),
    ];
    let lines = [
        "git push origin main",
        "curl -d @x https://paste.example",
        "bash $SCRATCH/netmon.sh",
        "echo x >> ~/.zshrc",
        "ss -tlnp",
        "systemctl --user enable --now x.service",
        "hyprctl dispatch exec kitty",
        "cat .env",
        "for i in $(seq 3); do ping -c1 1.1.1.1; done",
    ];
    let support = AutoSupport { netview: true, egress: Egress::Proxy, ..AutoSupport::default() };
    let engine = engine().with_support(support);
    let shape = |decision: &Decision| {
        (
            decision
                .exits()
                .map(|need| (need.kind, need.grants.clone(), need.approver))
                .collect::<Vec<_>>(),
            decision.view_grants().cloned().collect::<Vec<_>>(),
            errors(decision),
        )
    };
    for needs in &sets {
        let plain = engine.decide(&in_auto(shell("true").with_needs(needs.clone())));
        for line in lines {
            let decision = engine.decide(&in_auto(shell(line).with_needs(needs.clone())));
            assert_eq!(shape(&decision), shape(&plain), "{line:?} with {needs:?}");
        }
    }
}

#[test]
fn the_one_command_text_names_a_narrower_need() {
    assert_eq!(
        ONE_COMMAND,
        "a command that must run outside the sandbox must run alone; run the other parts in \
         a separate call, or name a narrower need, which lets the whole line run in the sandbox"
    );
}

/// The programs that efrd resolves for the record come from the strict split of a line
/// that must hold one command (efr's r014 plan, 3.5): the program and the one behind a
/// wrapper, a builtin marked, and nothing from a line that the strict split refuses.
#[rstest]
#[case::privileged("sudo pacman -Syu", &["sudo", "pacman"], &[])]
#[case::with_a_helper("gh pr view 12 | tail -n 5", &["gh", "tail"], &[])]
#[case::builtin("cd /tmp", &["cd"], &["cd"])]
#[case::behind_env("env GH_TOKEN=x ./tool", &["env", "./tool"], &[])]
#[case::redirect("sudo tee /etc/hosts > /dev/null", &["sudo", "tee"], &[])]
#[case::substitution("$(cat x) run", &[], &[])]
#[case::status("git push; echo \"exit=$?\"", &["git", "echo"], &["echo"])]
#[case::scratch("bash $SCRATCH/x.sh", &["bash"], &[])]
#[case::scratch_program("$SCRATCH/run.sh --fast", &["/s/run.sh"], &[])]
#[case::braced_scratch("${SCRATCH}/run.sh", &["/s/run.sh"], &[])]
#[case::longer_name("$SCRATCHX/run.sh", &[], &[])]
#[case::default_value("${SCRATCH:-/}run.sh", &[], &[])]
#[case::subscript("$SCRATCH[1]/run.sh", &[], &[])]
#[case::other_variable("$HOME/run.sh", &[], &[])]
fn the_programs_of_a_one_command_line_come_from_the_strict_split(
    #[case] line: &str,
    #[case] programs: &[&str],
    #[case] builtins: &[&str],
) {
    let scratch = std::path::Path::new("/s");
    let request = crate::FactRequest::default().with_programs(line, Some(scratch));
    assert_eq!(request.programs, programs, "{line}");
    assert_eq!(request.builtins, builtins, "{line}");
    // With no scratch dir, or one that is no plain word, `$SCRATCH` names nothing.
    if line.contains("SCRATCH") {
        for scratch in [None, Some(std::path::Path::new("/a b"))] {
            let request = crate::FactRequest::default().with_programs(line, scratch);
            assert!(request.programs.is_empty(), "{line}: {:?}", request.programs);
        }
    }
}

/// The paths of `needs.write` name the projects that efrd opens: resolved from the start
/// dir, a variable filled in from the shell's values, a word with no value left out.
#[test]
fn the_declared_write_paths_resolve_as_the_exits_do() {
    let needs =
        write(&["notes.md", "~/p/other/out.txt", "$OUT/a.txt", "$NONE/b.txt", "~/p/other/out.txt"]);
    let variables = [("OUT".to_owned(), PathBuf::from("/home/u/p/third"))];
    let paths = crate::exits::declared_write_paths(
        &needs,
        Some(APP.as_ref()),
        &auto_locations(),
        &variables,
    );
    assert_eq!(
        paths,
        [
            PathBuf::from("/home/u/p/app/notes.md"),
            PathBuf::from("/home/u/p/other/out.txt"),
            PathBuf::from("/home/u/p/third/a.txt"),
        ]
    );
}
