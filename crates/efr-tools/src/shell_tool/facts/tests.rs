use std::path::{Path, PathBuf};

use efr_protocol::{BusKind, DesktopKind, Grant};
use pretty_assertions::assert_eq;

use super::{
    JobStartFacts, JobStartState, MOUNTS_NOTE, grants_list, grants_note, job_no_route_note,
    job_refused_text, job_start_note, no_route_note,
};

const HOME: &str = "/home/u";

fn home() -> &'static Path {
    Path::new(HOME)
}

#[test]
fn the_grants_line_names_the_real_grants() {
    assert_eq!(
        grants_note(&[], home()),
        "[efr: this ran in the auto sandbox with no grants. If it failed for access, call shell \
         again with the narrowest need that fits.]"
    );
    let grants = [
        Grant::Host { host: "gitlab.com".to_owned(), port: 443 },
        Grant::Write { path: PathBuf::from("/home/u/notes") },
    ];
    assert_eq!(
        grants_note(&grants, home()),
        "[efr: this ran in the auto sandbox with these grants: host gitlab.com:443, write \
         ~/notes. If it failed for access to something else, call shell again and add that \
         need.]"
    );
}

#[test]
fn each_grant_has_words() {
    let grants = [
        Grant::OpenNetwork,
        Grant::Socket { path: PathBuf::from("/run/user/1000/ssh-agent.sock") },
        Grant::Bus { bus: BusKind::System },
        Grant::Desktop { desktop: DesktopKind::Hyprland },
        Grant::Device { path: PathBuf::from("/dev/nvme0n1") },
        Grant::Unmask { path: PathBuf::from("/home/u/.ssh") },
        Grant::Env { name: "GH_TOKEN".to_owned() },
        Grant::Keyring,
        Grant::NetView,
        Grant::BusFilter { bus: BusKind::Session },
        Grant::Unknown,
    ];
    assert_eq!(
        grants_list(&grants, home()),
        "network, socket /run/user/1000/ssh-agent.sock, bus system, desktop hyprland, device \
         /dev/nvme0n1, unmask ~/.ssh, env GH_TOKEN, keyring, view network, view session_bus"
    );
    assert_eq!(grants_list(&[Grant::Write { path: home().to_path_buf() }], home()), "write ~");
}

#[test]
fn the_no_route_note_fits_the_network_mode() {
    assert_eq!(no_route_note(0, true), None);
    assert_eq!(
        no_route_note(3, true).unwrap(),
        "[efr: the command tried 3 times to reach the network outside efr's proxy, and the \
         sandbox refused it (ping, DNS, UDP, or a tool that does not use the proxy). What it \
         printed about the network can be wrong. If the task needs this, call shell again with \
         needs.network. A host need does not help a tool that uses neither the proxy nor the \
         ssh config.]"
    );
    assert_eq!(
        no_route_note(1, false).unwrap(),
        "[efr: the command tried once to reach the network, and the sandbox has none. What it \
         printed about the network can be wrong. If the task needs this, call shell again with \
         needs.hosts for a host, or with needs.network for ping, DNS or UDP.]"
    );
    assert_eq!(
        job_no_route_note(2, true).unwrap(),
        "[efr: the job tried 2 times to reach the network outside efr's proxy, and the sandbox \
         refused it (ping, DNS, UDP, or a tool that does not use the proxy). Its output can be \
         wrong. If the job needs this, start it again with needs.network. A host need does \
         not help a tool that uses neither the proxy nor the ssh config.]"
    );
    assert_eq!(job_no_route_note(0, false), None);
}

#[test]
fn the_mounts_note_names_the_view() {
    assert_eq!(
        MOUNTS_NOTE,
        "[efr: df showed the mounts of the sandbox, not of the machine. If the task needs the \
         machine's mounts, call shell again with needs.view mounts.]"
    );
}

#[test]
fn the_job_notice_of_a_refused_send_holds_no_word_of_the_sandbox() {
    assert_eq!(
        job_refused_text("j3", 40, 5, true),
        "[efr: job j3 hit the sandbox 40 s after its start: it tried 5 times to reach the \
         network outside efr's proxy, and the sandbox refused it (ping, DNS, UDP, or a tool \
         that does not use the proxy). The job still runs, and its output can be wrong. If the \
         job needs this, stop it with job_stop and start it again with needs.network.]"
    );
    assert!(
        job_refused_text("j1", 7, 1, false)
            .contains("tried once to reach the network, and the sandbox has none")
    );
}

#[test]
fn the_job_start_answer_has_three_forms() {
    let none = JobStartFacts::default();
    let running = JobStartState::Running { secs: 2 };
    assert_eq!(
        job_start_note(running, Some("network"), false, &none),
        "[efr: after 2 s the job still runs, in the auto sandbox with these grants: network.]"
    );
    let facts = JobStartFacts::new(3, vec!["api.example.com:443".to_owned()]);
    assert_eq!(
        job_start_note(running, Some(""), true, &facts),
        "[efr: after 2 s the job still runs, in the auto sandbox with no grants. Its scripts and \
         programs get nothing more. In that time the sandbox refused it: 3 tries to reach the \
         network outside efr's proxy; the proxy refused api.example.com:443. Its output can be \
         wrong. If the job needs this, stop it with job_stop and start it again with \
         needs.network (for ping, DNS, UDP) or needs.hosts (for that host).]"
    );
    assert_eq!(
        job_start_note(running, Some(""), true, &none),
        "[efr: after 2 s the job still runs, in the auto sandbox with no grants. Its scripts and \
         programs get nothing more.]"
    );
    // With no proxy, refused sends name no host.
    let sends = JobStartFacts::new(2, Vec::new());
    let note = job_start_note(running, Some(""), false, &sends);
    assert!(
        note.ends_with(
            "start it again with needs.network (for ping, DNS, UDP) or needs.hosts (for a host).]"
        ),
        "{note}"
    );
    let ended = JobStartState::Ended { millis: 400, exit_code: Some(1), state: "exited" };
    assert_eq!(
        job_start_note(ended, Some(""), true, &none),
        "[efr: the job ended after 0.4 s with exit code 1. The first lines of its output follow.]"
    );
    let failed = JobStartState::Ended { millis: 1250, exit_code: None, state: "failed" };
    assert_eq!(
        job_start_note(failed, None, false, &none),
        "[efr: the job ended after 1.2 s as failed. The first lines of its output follow.]"
    );
    // A job outside the sandbox names no grants and no refusal.
    assert_eq!(
        job_start_note(running, None, false, &facts),
        "[efr: after 2 s the job still runs.]"
    );
}
