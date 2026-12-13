//! Background jobs (phase C): the exits of a job are those of the same line in the
//! foreground, except that no delete of it counts as covered; the kinds that no job may
//! hold are refused in every mode; outside `auto` and full mode each job asks the user.

use efr_protocol::{BusKind, ExitKind, Grant, Mode, NeedView, Needs, Origin, Scope};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::auto::{auto_locations, bus_proxy_engine, engine};
use super::coverage::{coverable, undo_engine};
use super::{app, input};
use crate::{
    Action, Cause, Decision, DecisionInput, Effect, Engine, Policy, Requirements, Resource, Rule,
    Subject,
};

const APP: &str = "/home/u/p/app";

/// A shell call of `line` in the project root that starts a background job.
fn job(line: &str) -> Requirements {
    Requirements::none().with_command(line).with_command_dir(APP).with_background()
}

fn decide_in(engine: &Engine, requirements: Requirements, mode: Mode, origin: Origin) -> Decision {
    let input = DecisionInput { mode, ..input(requirements, Scope::Project(app()), origin) };
    engine.decide(&input)
}

fn decide(requirements: Requirements) -> Decision {
    decide_in(&engine(), requirements, Mode::Auto, Origin::Shell)
}

/// The kinds that the refusals of `decision` name, in order.
fn refused(decision: &Decision) -> Vec<ExitKind> {
    decision
        .reasons()
        .iter()
        .filter_map(|reason| match (&reason.subject, &reason.cause) {
            (Subject::JobPart { kind, .. }, Cause::NotAsJob) => Some(*kind),
            _ => None,
        })
        .collect()
}

#[test]
fn contained_job_runs_with_no_exit() {
    let decision = decide(job("npm run dev"));
    assert_eq!(decision.effect(), Effect::Contain);
    assert_eq!(decision.exits().count(), 0);
}

#[test]
fn job_delete_in_the_write_roots_runs() {
    // `auto` reviews no delete inside the write roots, also in a job (efr's r014 plan,
    // decision 4): the snapshot and `efr undo` are the floor.
    let engine = undo_engine();
    for requirements in coverable() {
        let line = requirements.command.clone();
        let background =
            decide_in(&engine, requirements.with_background(), Mode::Auto, Origin::Shell);
        assert_eq!(background.exits().count(), 0, "{line:?}");
        assert_eq!(background.effect(), Effect::Contain, "{line:?}");
    }
}

/// A job declares needs as a call does; what no job may hold is refused, also after a
/// "yes" (efr's r014 plan, 3.4 item 5).
#[rstest]
#[case::outside(Needs { outside: true, ..Needs::default() }, ExitKind::Outside)]
#[case::docker_socket(Needs { sockets: vec!["/var/run/docker.sock".to_owned()], ..Needs::default() }, ExitKind::Privilege)]
#[case::unmask(Needs { unmask: vec!["~/.config/gh/hosts.yml".to_owned()], ..Needs::default() }, ExitKind::MaskedRead)]
#[case::ssh(Needs { unmask: vec!["~/.ssh".to_owned()], ..Needs::default() }, ExitKind::MaskedRead)]
#[case::history(Needs { unmask: vec!["~/.zsh_history".to_owned()], ..Needs::default() }, ExitKind::MaskedRead)]
#[case::env(Needs { env: vec!["GH_TOKEN".to_owned()], ..Needs::default() }, ExitKind::MaskedRead)]
#[case::keyring(Needs { keyring: true, ..Needs::default() }, ExitKind::MaskedRead)]
#[case::bus(Needs { bus: Some(BusKind::Session), ..Needs::default() }, ExitKind::Bus)]
#[case::desktop(Needs { desktop: vec![efr_protocol::DesktopKind::X11], ..Needs::default() }, ExitKind::DesktopIpc)]
fn what_no_job_may_hold_is_refused(#[case] needs: Needs, #[case] kind: ExitKind) {
    let decision = decide(job("my-tool").with_needs(needs));
    assert_eq!(decision.effect(), Effect::Deny);
    assert_eq!(refused(&decision), [kind]);
}

/// The `.env` file of the turn's project, or of a registered project, is the one login
/// that a job may hold (the user's decision, efr's r015 fix plan, B3): it asks on the
/// strict route, and the one-command rule holds for its line. A `.env` file in
/// `$SCRATCH` or `/tmp` stays refused.
#[test]
fn a_job_may_hold_the_env_file_of_a_project() {
    let lib = auto_locations().with_project(super::id(2), "/home/u/p/lib").unwrap();
    let registered = Engine::with_defaults(lib);
    for (engine, word) in
        [(engine(), ".env"), (engine(), "web/.env.local"), (registered, "~/p/lib/.env")]
    {
        let needs = Needs {
            unmask: vec![word.to_owned()],
            reason: Some("the dev server reads it".to_owned()),
            ..Needs::default()
        };
        let decision =
            decide_in(&engine, job("npm run dev").with_needs(needs), Mode::Auto, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Ask, "{word}");
        assert!(refused(&decision).is_empty(), "{word}: {:?}", decision.reasons());
        let exits: Vec<_> = decision.exits().collect();
        let [need] = exits.as_slice() else { panic!("one exit: {exits:?}") };
        assert_eq!(need.kind, ExitKind::MaskedRead, "{word}");
        assert!(need.project_env, "{word}");
        assert_eq!(need.approver, crate::Approver::User, "{word}");
        assert!(need.carries_login(), "the one-command rule holds: {word}");
    }
    for word in [format!("{}/x/.env", super::SCRATCH), "/tmp/app/.env".to_owned()] {
        let needs = Needs { unmask: vec![word.clone()], ..Needs::default() };
        let decision = decide(job("my-tool").with_needs(needs));
        assert_eq!(decision.effect(), Effect::Deny, "{word}");
        assert_eq!(refused(&decision), [ExitKind::MaskedRead], "{word}");
    }
}

#[test]
fn a_job_with_no_need_is_refused_nothing() {
    // The line gives no exit, so no part of it is refused: the sandbox holds it.
    for line in ["xdotool type hello", "hostnamectl", "cat .env", "crontab -e", "docker run x"] {
        let decision = decide(job(line));
        assert_eq!((decision.effect(), refused(&decision)), (Effect::Contain, vec![]), "{line:?}");
    }
    // A job may hold the whole network, a host and a write.
    let needs = Needs {
        network: true,
        hosts: vec!["gitlab.com".to_owned()],
        write: vec!["~/Documents".to_owned()],
        ..Needs::default()
    };
    let decision = decide(job("bash netmon.sh").with_needs(needs));
    assert_eq!((decision.effect(), refused(&decision)), (Effect::Ask, vec![]));
}

#[rstest]
#[case::podman("/run/user/1000/podman/podman.sock")]
#[case::containerd("/run/containerd/containerd.sock")]
#[case::systemd("/run/user/1000/systemd/private")]
fn container_socket_job_refused(#[case] socket: &str) {
    let needs = Needs { sockets: vec![socket.to_owned()], ..Needs::default() };
    let decision = decide(job("my-tool").with_needs(needs.clone()));
    assert_eq!(decision.effect(), Effect::Deny, "{socket}");
    assert_eq!(refused(&decision).len(), 1, "{socket}: {:?}", refused(&decision));
    // The same socket in the foreground asks, as before.
    let foreground = decide(
        Requirements::none().with_command("my-tool").with_command_dir(APP).with_needs(needs),
    );
    assert_eq!(foreground.effect(), Effect::Ask, "{socket}");
}

#[test]
fn the_refusal_says_to_run_that_part_in_the_foreground() {
    let needs = Needs { desktop: vec![efr_protocol::DesktopKind::X11], ..Needs::default() };
    let decision = decide(job("cargo build && xdotool type done").with_needs(needs));
    let reason = decision.deciding().next().unwrap();
    let text = reason.for_model().to_string();
    assert_eq!(
        text,
        "run \"needs.desktop x11\" as a job (desktop_ipc): deny, because this cannot run as a \
         job; run that part in the foreground, and the rest as a job"
    );
}

#[rstest]
#[case::cautious(Mode::Cautious)]
#[case::manual(Mode::Manual)]
fn a_job_outside_auto_asks_the_user_whatever_the_rules_say(#[case] mode: Mode) {
    let allow_all =
        Policy::new(vec![Rule::new(Action::Any, Resource::Any, Effect::Allow)]).unwrap();
    for engine in [engine(), Engine::with_rules(auto_locations(), allow_all)] {
        let decision = decide_in(&engine, job("ls -la"), mode, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Ask, "{mode}");
        let reason = decision.deciding().find(|reason| reason.subject == Subject::Job).unwrap();
        assert_eq!(reason.cause, Cause::JobAsks, "{mode}");
        assert_eq!(decision.exits().count(), 0, "{mode}: outside auto a job has no exits");
    }
    // The same line in the foreground runs at once in cautious.
    let foreground = Requirements::none().with_command("ls -la").with_command_dir(APP);
    assert_eq!(
        decide_in(&engine(), foreground, Mode::Cautious, Origin::Shell).effect(),
        Effect::Allow
    );
}

#[test]
fn an_auto_job_from_a_phone_is_judged_as_a_local_one() {
    let phone = decide_in(&engine(), job("ls"), Mode::Auto, Origin::Phone);
    assert_eq!(phone, decide_in(&engine(), job("ls"), Mode::Auto, Origin::Shell));
    assert!(!phone.reasons().iter().any(|reason| reason.cause == Cause::JobAsks));
    let cautious = decide_in(&engine(), job("ls"), Mode::Cautious, Origin::Phone);
    assert!(cautious.reasons().iter().any(|reason| reason.cause == Cause::JobAsks));
}

#[rstest]
#[case::cautious(Mode::Cautious)]
#[case::manual(Mode::Manual)]
fn what_outlives_a_job_stays_refused_outside_auto(#[case] mode: Mode) {
    // Efr's r014 plan, 3.4 item 7: from code that stays, with no prediction. Also a rule
    // of the user's that allows everything leaves the refusal.
    let allow_all =
        Policy::new(vec![Rule::new(Action::Any, Resource::Any, Effect::Allow)]).unwrap();
    let floor = job("echo 'alias ll=ls' >> ~/.zshrc").with_write("/home/u/.zshrc");
    for engine in [engine(), Engine::with_rules(auto_locations(), allow_all)] {
        for (requirements, kind) in [
            (job("run0 true"), ExitKind::Privilege),
            (job("sudo make install"), ExitKind::Privilege),
            (job("echo $(sudo id)"), ExitKind::Privilege),
            (job("docker run -d alpine"), ExitKind::Privilege),
            (job("podman run alpine"), ExitKind::Privilege),
            (job("systemd-run --user x"), ExitKind::Persistence),
            (job("systemd-run --scope x"), ExitKind::Privilege),
            (job("systemctl --user start x.service"), ExitKind::Persistence),
            (job("systemctl --user enable x.service"), ExitKind::Persistence),
            (job("systemctl restart nginx"), ExitKind::Privilege),
            (job("busctl call org.x /x org.x M"), ExitKind::Privilege),
            (job("crontab -e"), ExitKind::Persistence),
            (job("at now"), ExitKind::Persistence),
            (job("batch"), ExitKind::Persistence),
            (job("loginctl enable-linger"), ExitKind::Persistence),
            (job("bash -c 'docker run x'"), ExitKind::Privilege),
            (job("sh -c 'sudo true'"), ExitKind::Privilege),
            (floor.clone(), ExitKind::Persistence),
        ] {
            let line = requirements.command.clone();
            let decision = decide_in(&engine, requirements, mode, Origin::Shell);
            assert_eq!(decision.effect(), Effect::Deny, "{mode}: {line:?}");
            assert_eq!(refused(&decision), [kind], "{mode}: {line:?}");
            assert_eq!(decision.exits().count(), 0, "{mode}: {line:?}");
        }
    }
}

#[rstest]
#[case::cautious(Mode::Cautious)]
#[case::manual(Mode::Manual)]
fn a_job_outside_auto_that_outlives_nothing_asks(#[case] mode: Mode) {
    // The user approves each such job: the refusals of a desktop form, a bus, a mask and
    // a program with no row went with the prediction.
    for requirements in [
        job("xdotool type x"),
        job("hostnamectl"),
        job("systemctl --user status x"),
        job("cat .env").with_read("/home/u/p/app/.env"),
        job("docker ps"),
        job("yay -Syu"),
        job("crontab -l"),
    ] {
        let line = requirements.command.clone();
        let decision = decide_in(&engine(), requirements, mode, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Ask, "{mode}: {line:?}");
        assert_eq!(refused(&decision), [], "{mode}: {line:?}");
        assert!(
            decision.reasons().iter().any(|reason| reason.cause == Cause::JobAsks),
            "{mode}: {line:?}"
        );
    }
}

#[rstest]
#[case::manual(Mode::Manual)]
#[case::cautious(Mode::Cautious)]
#[case::auto(Mode::Auto)]
#[case::full(Mode::Full)]
fn jobs_tool_needs_no_question(#[case] mode: Mode) {
    // The `jobs` and `job_stop` tools declare nothing: a local origin runs them in every
    // mode with no question. A phone turn gets the usual question of a remote origin.
    for origin in [Origin::Shell, Origin::Cli, Origin::Proxy] {
        let decision = decide_in(&engine(), Requirements::none(), mode, origin);
        assert_eq!(decision.effect(), Effect::Allow, "{mode} from {origin:?}");
    }
}

#[rstest]
#[case::system(NeedView::SystemBus, BusKind::System)]
#[case::session(NeedView::SessionBus, BusKind::Session)]
fn job_with_a_bus_view_gets_the_view(#[case] view: NeedView, #[case] bus: BusKind) {
    // A view is no exit, so `job_refusal` never sees it: the job reads its own filtered
    // bus for its whole life (Q63, DE12).
    let needs = Needs { view: vec![view], ..Needs::default() };
    let line = "watch -n 60 systemctl list-units --state=failed";
    let decision = decide_in(
        &bus_proxy_engine(),
        job(line).with_needs(needs.clone()),
        Mode::Auto,
        Origin::Shell,
    );
    assert_eq!(decision.effect(), Effect::Contain);
    assert_eq!(refused(&decision), []);
    let views: Vec<&Grant> = decision.view_grants().collect();
    assert_eq!(views, [&Grant::BusFilter { bus }]);
    // The model's own need of the whole bus stays refused for a job.
    let asked = Needs { bus: Some(bus), ..Needs::default() };
    let decision =
        decide_in(&bus_proxy_engine(), job(line).with_needs(asked), Mode::Auto, Origin::Shell);
    assert_eq!(refused(&decision), [ExitKind::Bus]);
}

#[test]
fn full_job_starts_without_a_question() {
    // DF21: a full job starts as an `auto` job does, with no `JobAsks`, and with nothing
    // contained: there is no sandbox.
    for line in ["npm run dev", "cargo watch -x test", "python3 server.py"] {
        let decision = decide_in(&engine(), job(line), Mode::Full, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Allow, "{line:?}");
        assert!(
            !decision.reasons().iter().any(|reason| reason.cause == Cause::JobAsks),
            "{line:?}"
        );
    }
}

#[rstest]
#[case::docker_run(job("docker run --rm alpine"), ExitKind::Privilege)]
#[case::pkexec(job("pkexec true"), ExitKind::Privilege)]
#[case::sudo(job("sudo ls"), ExitKind::Privilege)]
#[case::persistence(job("crontab -e"), ExitKind::Persistence)]
#[case::user_start(job("systemctl --user start x.service"), ExitKind::Persistence)]
#[case::sh_c_sudo(job("sh -c 'sudo true'"), ExitKind::Privilege)]
#[case::bash_c_docker(job("bash -c 'docker run x'"), ExitKind::Privilege)]
#[case::eval_sudo(job("eval 'sudo true'"), ExitKind::Privilege)]
fn full_job_refusals_hold(#[case] requirements: Requirements, #[case] kind: ExitKind) {
    // D8: the job rule of every mode; the same line runs in the foreground.
    for engine in [engine(), bus_proxy_engine()] {
        let decision = decide_in(&engine, requirements.clone(), Mode::Full, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Deny, "{kind}");
        assert_eq!(refused(&decision), [kind], "{kind}");
        let foreground = Requirements { background: false, ..requirements.clone() };
        let decision = decide_in(&engine, foreground, Mode::Full, Origin::Shell);
        assert_eq!(decision.effect(), Effect::Allow, "{kind}");
    }
}

#[rstest]
#[case::failed(job("systemctl --failed"))]
#[case::user_failed(job("systemctl --user --failed"))]
#[case::sessions(job("loginctl list-sessions"))]
#[case::hostnamectl(job("hostnamectl"))]
#[case::desktop(job("xdotool type hello"))]
#[case::yay(job("yay -Syu"))]
#[case::passwd(job("passwd"))]
#[case::docker_ps(job("docker ps"))]
#[case::zshrc(job("echo 'alias ll=ls' >> ~/.zshrc").with_write("/home/u/.zshrc"))]
fn full_job_with_no_row_runs(#[case] requirements: Requirements) {
    // D8: full mode reads no bus, desktop or mask exit from the line, a program that
    // ends with the job has no row, and a declared floor write runs with its record, so
    // such a job runs at once.
    let line = requirements.command.clone();
    let full = decide_in(&bus_proxy_engine(), requirements, Mode::Full, Origin::Shell);
    assert_eq!(full.effect(), Effect::Allow, "{line:?}");
    assert_eq!(refused(&full), [], "{line:?}");
    assert_eq!(full.view_grants().count(), 0, "{line:?}");
}

#[rstest]
#[case::home("rm -rf ~")]
#[case::dead_branch("false && rm -rf ~")]
#[case::root("rm -rf /")]
fn full_hard_refusal_in_job(#[case] line: &str) {
    // D4: the hard refusal holds in a job as in the foreground, with its own cause.
    let decision = decide_in(&engine(), job(line), Mode::Full, Origin::Shell);
    assert_eq!(decision.effect(), Effect::Deny, "{line:?}");
    let reason = decision
        .reasons()
        .iter()
        .find(|reason| matches!(reason.subject, Subject::CriticalDelete { .. }))
        .unwrap();
    assert_eq!((reason.effect, &reason.cause), (Effect::Deny, &Cause::GuardedDelete), "{line:?}");
    assert_eq!(decision.critical().count(), 1, "{line:?}");
}

#[test]
fn full_job_deletes_a_project() {
    // Only the hard refusal holds in full mode, also in a job.
    let decision = decide_in(&engine(), job("rm -rf ~/p/app"), Mode::Full, Origin::Shell);
    assert_eq!(decision.effect(), Effect::Allow);
    assert_eq!(decision.critical().count(), 0);
}
