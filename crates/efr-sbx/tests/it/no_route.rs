//! The no-route fact of a contained call (r015, plan 3.3): the launcher reads the
//! kernel's counters of the call's own network namespace from outside it, also after
//! the call ended, and reports their sum as `summary.no_route`. A call in its own
//! namespace reads the unrouted resolver file, so a lookup counts too, also on a host
//! whose resolver is a stub on loopback, and `ping` gets its ICMP socket, so it fails at
//! the route and counts. A call in the host's namespace is never counted.

use crate::support::{Fixture, Run, need, q, sandbox_or_skip};

/// The line of `self-test --dial` to `address`, which connects over TCP and prints one
/// `dial` line.
fn dial(fixture: &Fixture, address: &str) -> String {
    let inside = fixture.spec.runtime.inside_launcher();
    format!("{} self-test --dial '{address}' --dial-bytes 1", q(&inside))
}

fn no_route(run: &Run) -> u32 {
    run.result().summary.no_route
}

#[test]
fn a_refused_send_counts_also_when_the_command_hides_its_error() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run =
        fixture.run(&format!("{} 2>/dev/null >/dev/null; true", dial(&fixture, "192.0.2.1:80")));
    run.expect_status(0);
    assert!(no_route(&run) >= 1, "{run:#?}");
    // IPv6 counts in its own counter, which the sum holds.
    let run = fixture.run(&dial(&fixture, "[2001:db8::1]:80"));
    assert!(no_route(&run) >= 1, "{run:#?}");
}

#[test]
fn loopback_traffic_does_not_count() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let run = fixture.run(&dial(&fixture, "127.0.0.1:1"));
    assert_eq!(no_route(&run), 0, "{run:#?}");
    let run = fixture.run("true");
    assert_eq!(no_route(&run), 0, "{run:#?}");
}

#[test]
fn a_lookup_goes_to_the_unrouted_name_server_and_counts() {
    let ready = sandbox_or_skip!();
    need!("getent");
    let fixture = Fixture::new(&ready);
    let run = fixture.run("cat /etc/resolv.conf");
    run.expect_status(0);
    assert!(run.stdout.contains("nameserver 192.0.2.53"), "{run:#?}");
    assert!(!run.stdout.contains("127.0.0.53"), "{run:#?}");
    let run = fixture.run("getent hosts example.com");
    assert_ne!(run.status, 0, "{run:#?}");
    assert!(no_route(&run) >= 1, "{run:#?}");
}

#[test]
fn ping_fails_at_the_route_and_counts() {
    let ready = sandbox_or_skip!();
    need!("ping");
    let fixture = Fixture::new(&ready);
    let run = fixture.run("ping -c1 -W1 192.0.2.1");
    assert_ne!(run.status, 0, "{run:#?}");
    assert!(no_route(&run) >= 1, "{run:#?}");
    // The group of the call may open an ICMP socket: ping on loopback works.
    let run = fixture.run("ping -c1 -W1 127.0.0.1 >/dev/null");
    run.expect_status(0);
    assert_eq!(no_route(&run), 0, "{run:#?}");
}

#[test]
fn a_call_in_the_host_namespace_is_not_counted() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.net_view();
    let run = fixture.run("cat /etc/resolv.conf; true");
    assert!(!run.stdout.contains("192.0.2.53"), "{run:#?}");
    assert_eq!(no_route(&run), 0, "{run:#?}");
}

#[test]
fn a_job_reports_its_count_at_its_end() {
    let ready = sandbox_or_skip!();
    let fixture = Fixture::new(&ready);
    let line = format!("{} >/dev/null 2>&1; true", dial(&fixture, "192.0.2.1:80"));
    let run = fixture.run_job(&line, efr_sandbox::JobPlan::new(600, 19));
    assert!(no_route(&run) >= 1, "{run:#?}");
}
