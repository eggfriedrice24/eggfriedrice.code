//! Decision tables for the `auto` sandbox under efr's network proxy (phase D2): which
//! declared hosts the proxy decides alone, which get a grant of one host and port, and
//! which keep the whole network (DP20, DP21). A line gives no host (efr's r014 plan):
//! the proxy decides each request of a call with no need.

use std::path::PathBuf;
use std::sync::Arc;

use efr_protocol::{Grant, Needs};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::auto::{auto_locations, in_auto, kinds, shell};
use crate::{
    Approver, AutoSupport, CallFacts, Cause, Decision, Effect, Egress, Engine, ExitNeed, HostList,
    HostTable, Preset, RemoteFact, RemoteUrl, Requirements,
};

const APP: &str = "/home/u/p/app";

/// The default allow list of spec 8.3: the six presets, with no pacman mirror.
fn default_allow() -> Vec<String> {
    Preset::ALL.iter().map(|preset| preset.name().to_owned()).collect()
}

/// The host list of the default allow list, with `deny` and the `[[network.hosts]]`
/// tables `hosts`.
pub(super) fn host_list(deny: &[&str], hosts: &[HostTable<'_>]) -> HostList {
    let deny: Vec<String> = deny.iter().map(|host| (*host).to_owned()).collect();
    HostList::compile(&default_allow(), &deny, hosts, &[]).unwrap()
}

/// The engine of the auto tests under the proxy with `list`.
pub(super) fn proxy_engine_with(list: HostList) -> Engine {
    Engine::with_defaults(auto_locations())
        .with_support(AutoSupport { egress: Egress::Proxy, ..AutoSupport::default() })
        .with_hosts(Arc::new(list))
}

/// The engine under the proxy with the default list.
pub(super) fn proxy_engine() -> Engine {
    proxy_engine_with(host_list(&[], &[]))
}

/// The engine of the auto tests with no proxy, with the default list.
pub(super) fn none_engine() -> Engine {
    Engine::with_defaults(auto_locations()).with_hosts(Arc::new(host_list(&[], &[])))
}

/// The decision of the proxy engine with the default list.
fn decide(requirements: Requirements) -> Decision {
    proxy_engine().decide(&in_auto(requirements))
}

/// Every grant of the exits of `decision`, in order.
pub(super) fn grants(decision: &Decision) -> Vec<Grant> {
    decision.exits().flat_map(|need| need.grants.clone()).collect()
}

fn host(host: &str, port: u16) -> Grant {
    Grant::Host { host: host.to_owned(), port }
}

/// A call whose `needs.hosts` holds `words`.
fn needs_hosts(words: &[&str]) -> Requirements {
    let hosts = words.iter().map(|word| (*word).to_owned()).collect();
    shell("make").with_needs(Needs { hosts, ..Needs::default() })
}

/// A line with no need is routine under the proxy and with no proxy, whatever hosts it
/// names: the proxy or the sandbox decides each request.
#[rstest]
#[case::registry("curl https://registry.npmjs.org/left-pad")]
#[case::github_clone("git clone https://github.com/octocat/Hello-World")]
#[case::npm_ci("npm ci")]
#[case::unlisted("curl https://gitlab.test/x")]
#[case::loopback("curl http://localhost:3000/health")]
#[case::raw("nc -z example.test 22")]
#[case::ping("ping -c 1 1.1.1.1")]
#[case::ssh_clone("git clone git@github.com:o/r.git")]
#[case::ssh("ssh build.test uptime")]
fn a_line_with_no_need_is_routine(#[case] line: &str) {
    for engine in [proxy_engine(), none_engine()] {
        let decision = engine.decide(&in_auto(shell(line).with_network()));
        assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]), "{line:?}");
    }
}

/// The exits of a call whose `needs.hosts` holds `words`, with its notes.
fn needs_decision(engine: &Engine, words: &[&str]) -> (Vec<ExitNeed>, Vec<String>) {
    let decision = engine.decide(&in_auto(needs_hosts(words)));
    (decision.exits().cloned().collect(), decision.notes().to_vec())
}

#[test]
fn needs_hosts_on_allow_list_dropped() {
    let (exits, notes) = needs_decision(&proxy_engine(), &["crates.io", "https://github.com/x"]);
    assert!(exits.is_empty(), "{exits:?}");
    assert_eq!(notes.len(), 2, "{notes:?}");
    assert!(notes[0].contains("crates.io:443 is on the allow list"), "{notes:?}");
    // On another port the list does not hold it.
    let (exits, _) = needs_decision(&proxy_engine(), &["github.com:8443"]);
    assert_eq!(exits[0].grants, [Grant::OpenNetwork]);
}

/// A host name on its ssh port is a grant of that one host and port, on the strict
/// route: the proxy carries a raw tunnel there, and checks no byte of it.
#[rstest]
#[case::port_22("github.com:22", "github.com", 22)]
#[case::ssh_url_with_port("ssh://git@example.org:2222/x", "example.org", 2222)]
#[case::ssh_url("ssh://example.org", "example.org", 22)]
#[case::ssh_url_upper_case("SSH://Example.org/x", "example.org", 22)]
fn needs_hosts_ssh_port_gives_one_tunnel(
    #[case] word: &str,
    #[case] name: &str,
    #[case] port: u16,
) {
    let (exits, notes) = needs_decision(&proxy_engine(), &[word]);
    assert_eq!(exits.len(), 1, "{exits:?}");
    assert_eq!(exits[0].grants, [host(name, port)], "{word}");
    assert_eq!(exits[0].approver, Approver::User, "{word}");
    assert_eq!(&*exits[0].part, format!("needs.hosts {name}:{port}"), "{word}");
    assert_eq!(exits[0].hosts, [name]);
    assert!(notes.is_empty(), "{notes:?}");
}

/// The list of the default presets with `git.test` on port 22 and `lan.test` on port 22
/// with `private = true`.
fn ssh_list(deny: &[&str]) -> HostList {
    let tables = [
        HostTable { host: "git.test", port: Some(22), http: false, private: false },
        HostTable { host: "lan.test", port: Some(22), http: false, private: true },
    ];
    host_list(deny, &tables)
}

/// A host that the list has on port 22 still gets one grant for its raw tunnel, on the
/// strict route, and no note: the list carries only TLS and plain HTTP (efr's r017
/// plan, 5.1).
#[rstest]
#[case::port_22("git.test:22")]
#[case::ssh_url("ssh://git@git.test/o/r.git")]
fn needs_hosts_listed_ssh_port_gives_one_tunnel(#[case] word: &str) {
    let (exits, notes) = needs_decision(&proxy_engine_with(ssh_list(&[])), &[word]);
    assert_eq!(exits.len(), 1, "{exits:?}");
    assert_eq!(exits[0].grants, [host("git.test", 22)], "{word}");
    assert_eq!(exits[0].approver, Approver::User, "{word}");
    assert_eq!(&*exits[0].part, "needs.hosts git.test:22", "{word}");
    assert!(notes.is_empty(), "no allow list note: {notes:?}");
}

/// A deny wins before the ssh route: no exit, and the note that no grant opens it.
#[test]
fn needs_hosts_denied_ssh_port_gives_no_exit() {
    let engine = proxy_engine_with(ssh_list(&["git.test"]));
    let (exits, notes) = needs_decision(&engine, &["git.test:22", "ssh://git.test"]);
    assert!(exits.is_empty(), "{exits:?}");
    assert_eq!(
        notes,
        ["[efr: the user's config denies git.test; efr's proxy refuses it, and no grant \
          opens it.]"]
    );
}

/// The proxy refuses a private address for each raw tunnel, so a host that the list has
/// on its ssh port with `private = true` opens the whole network for the call, as an IP
/// address does, and gets no tunnel grant.
#[test]
fn needs_hosts_listed_private_ssh_port_opens_the_network() {
    let (exits, notes) = needs_decision(&proxy_engine_with(ssh_list(&[])), &["lan.test:22"]);
    assert_eq!(exits.len(), 1, "{exits:?}");
    assert_eq!(exits[0].grants, [Grant::OpenNetwork]);
    assert_eq!(exits[0].approver, Approver::User);
    assert_eq!(exits[0].hosts, ["lan.test"]);
    assert!(notes.is_empty(), "{notes:?}");
}

/// An `ssh://` word on a web port stays an error for a host that the list has there.
#[test]
fn needs_hosts_listed_ssh_on_a_web_port_is_an_error() {
    let word = "ssh://github.com:443";
    let decision = proxy_engine().decide(&in_auto(needs_hosts(&[word])));
    assert_eq!(decision.effect(), Effect::Deny);
    assert_eq!(kinds(&decision), []);
    let error = format!("needs.hosts {word}: efr's proxy carries only HTTPS on port 443");
    let errors: Vec<&Cause> = decision.deciding().map(|reason| &reason.cause).collect();
    assert!(
        errors.iter().any(|cause| matches!(
            cause,
            Cause::NeedError { text } if text.starts_with(&error)
        )),
        "{errors:?}"
    );
    assert!(decision.notes().is_empty(), "{:?}", decision.notes());
}

/// Another port, an IP address and `localhost` keep the whole network, as with no
/// proxy every host does.
#[rstest]
#[case::other_port("example.org:2222")]
#[case::address("10.0.0.5:22")]
#[case::localhost("localhost:22")]
#[case::ssh_url_address("ssh://10.0.0.5")]
fn needs_hosts_other_ssh_forms_give_open_network(#[case] word: &str) {
    let (exits, _) = needs_decision(&proxy_engine(), &[word]);
    assert_eq!(exits[0].grants, [Grant::OpenNetwork], "{word}");
    assert_eq!(exits[0].approver, Approver::User, "{word}");
    let (exits, _) = needs_decision(&none_engine(), &[word]);
    assert_eq!(exits[0].grants, [Grant::OpenNetwork], "{word}");
}

#[test]
fn needs_hosts_ssh_with_no_proxy_opens_the_network() {
    let (exits, _) = needs_decision(&none_engine(), &["github.com:22"]);
    assert_eq!(exits[0].grants, [Grant::OpenNetwork]);
    assert_eq!(&*exits[0].part, "needs.hosts github.com");
}

#[rstest]
#[case::https_port("ssh://h.test:443")]
#[case::http_port("ssh://h.test:80/x")]
fn needs_hosts_ssh_on_a_web_port_is_an_error(#[case] word: &str) {
    let decision = proxy_engine().decide(&in_auto(needs_hosts(&[word])));
    assert_eq!(decision.effect(), Effect::Deny);
    assert_eq!(kinds(&decision), []);
    let texts: Vec<String> = decision
        .deciding()
        .filter_map(|reason| match &reason.cause {
            Cause::NeedError { text } => Some(text.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        texts,
        [format!(
            "needs.hosts {word}: efr's proxy carries only HTTPS on port 443 and plain HTTP on \
             port 80. Name the host with its ssh port, such as github.com:22, or \
             needs.network when the server has no other ssh port."
        )]
    );
    assert!(decision.notes().is_empty(), "{:?}", decision.notes());
}

#[test]
fn needs_hosts_denied_refused() {
    let engine = proxy_engine_with(host_list(&["paste.test"], &[]));
    let (exits, notes) = needs_decision(&engine, &["paste.test", "PASTE.test:8443"]);
    assert!(exits.is_empty(), "{exits:?}");
    assert_eq!(
        notes,
        ["[efr: the user's config denies paste.test; efr's proxy refuses it, and no grant \
          opens it.]"]
    );
}

#[test]
fn needs_hosts_http_url_gives_port_80() {
    let (exits, notes) = needs_decision(&proxy_engine(), &["http://mirror.test/arch"]);
    assert_eq!(exits[0].grants, [host("mirror.test", 80)]);
    assert!(notes.is_empty());
    let (exits, _) = needs_decision(&proxy_engine(), &["https://mirror.test/arch"]);
    assert_eq!(exits[0].grants, [host("mirror.test", 443)]);
}

#[test]
fn needs_hosts_non_ascii_is_an_error() {
    for engine in [proxy_engine(), none_engine()] {
        let decision = engine.decide(&in_auto(needs_hosts(&["bücher.test"])));
        assert_eq!(decision.effect(), Effect::Deny);
        assert_eq!(kinds(&decision), []);
        let texts: Vec<String> = decision
            .deciding()
            .filter_map(|reason| match &reason.cause {
                Cause::NeedError { text } => Some(text.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(
            texts,
            ["needs.hosts \"bücher.test\" is no host. Name a host, or a host and a port, such \
              as gitlab.com or github.com:22. Write a host that is not ASCII in its xn-- form."]
        );
    }
    let (exits, _) = needs_decision(&proxy_engine(), &["xn--bcher-kva.test"]);
    assert_eq!(exits[0].grants, [host("xn--bcher-kva.test", 443)]);
}

#[rstest]
#[case::localhost("localhost")]
#[case::localhost_port("localhost:8099")]
#[case::loopback("127.0.0.1:8080")]
#[case::lan("192.168.1.10")]
#[case::link_local("[fe80::1]")]
#[case::public_address("192.0.2.7")]
fn needs_hosts_loopback_gives_open_network(#[case] word: &str) {
    let (exits, notes) = needs_decision(&proxy_engine(), &[word]);
    assert_eq!(exits.len(), 1, "{word}");
    assert_eq!(exits[0].grants, [Grant::OpenNetwork], "{word}");
    // NOTE: the whole network takes the strict route (efr's r014 plan, 3.1).
    assert_eq!(exits[0].approver, Approver::User, "{word}");
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn needs_hosts_other_port_gives_open_network() {
    let (exits, _) = needs_decision(&proxy_engine(), &["db.example.test:5432"]);
    assert_eq!(exits[0].grants, [Grant::OpenNetwork]);
    assert_eq!(exits[0].hosts, ["db.example.test"]);
    // An entry with its own port allows that port.
    let tables =
        [HostTable { host: "db.example.test", port: Some(5432), http: false, private: true }];
    let (exits, notes) =
        needs_decision(&proxy_engine_with(host_list(&[], &tables)), &["db.example.test:5432"]);
    assert!(exits.is_empty(), "{exits:?}");
    assert_eq!(notes.len(), 1);
}

#[test]
fn needs_hosts_under_none_keeps_open_network() {
    let (exits, notes) =
        needs_decision(&none_engine(), &["crates.io", "gitlab.test", "localhost:3000"]);
    let found: Vec<Vec<Grant>> = exits.iter().map(|need| need.grants.clone()).collect();
    // NOTE: the three asks are one exit with the whole network.
    assert_eq!(found, [vec![Grant::OpenNetwork]]);
    assert_eq!(exits[0].hosts, ["crates.io", "gitlab.test", "localhost"]);
    assert!(notes.is_empty(), "{notes:?}");
}

#[test]
fn needs_hosts_raw_word_normalized() {
    let (exits, _) =
        needs_decision(&proxy_engine(), &["  https://User:pw@GitLab.Test.:443/group/x?y  "]);
    assert_eq!(exits[0].grants, [host("gitlab.test", 443)]);
    assert_eq!(exits[0].hosts, ["gitlab.test"]);
    assert_eq!(&*exits[0].part, "needs.hosts gitlab.test");
}

/// A remote of the facts, with each URL as `host`, `ssh://host` or `git@host:`.
pub(super) fn remote(name: &str, fetch: &[&str], push: &[&str]) -> RemoteFact {
    let url = |word: &&str| {
        let ssh = word.contains('@') || word.starts_with("ssh://");
        let host = word.trim_start_matches("ssh://").trim_start_matches("git@");
        let host = host.split([':', '/']).next().unwrap_or(host);
        RemoteUrl {
            host: host.to_owned(),
            port: if ssh { 22 } else { 443 },
            ssh,
            credentials: false,
        }
    };
    RemoteFact {
        name: name.to_owned(),
        fetch: fetch.iter().map(url).collect(),
        push: push.iter().map(url).collect(),
        project: false,
        upstream: false,
        submodule: false,
    }
}

/// The facts of a call in the project root with `remotes`, and the real `git`.
pub(super) fn remote_facts(remotes: Vec<RemoteFact>) -> CallFacts {
    CallFacts {
        remotes: vec![(PathBuf::from(APP), remotes)],
        programs: vec![("git".to_owned(), Some(PathBuf::from("/usr/bin/git")), false)],
        ..CallFacts::default()
    }
}

#[test]
fn the_remotes_of_a_line_give_no_exit() {
    let facts = remote_facts(vec![
        remote("origin", &["github.com"], &["github.com"]),
        remote("work", &["git@gitlab.test:o/r.git"], &["gitlab.test"]),
    ]);
    for line in ["git fetch", "git fetch work", "git push origin main", "git submodule update"] {
        let decision = decide(shell(line).with_facts(facts.clone()));
        assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]), "{line:?}");
    }
}
