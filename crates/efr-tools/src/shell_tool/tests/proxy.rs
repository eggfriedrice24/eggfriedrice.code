//! The text of the shell tool for efr's network proxy (phase D2, DP28).

use efr_protocol::{BlockReason, Blocked};
use pretty_assertions::assert_eq;

use super::super::{NEEDS_MEMBERS, blocked_note};
use crate::Tool as _;

fn blocked(host: &str, port: u16, reason: BlockReason) -> Blocked {
    serde_json::from_value(serde_json::json!({ "host": host, "port": port, "reason": reason }))
        .unwrap()
}

#[test]
fn blocked_note_one_sentence_per_reason() {
    let entries = [
        blocked("a.test", 443, BlockReason::NotAllowed),
        blocked("b.test", 443, BlockReason::NotAllowed),
        blocked("lan.test", 443, BlockReason::PrivateAddress),
        blocked("a.test", 443, BlockReason::NotAllowed),
        blocked("up.test", 443, BlockReason::UploadLimit),
        blocked("plain.test", 80, BlockReason::Method),
        blocked("front.test", 443, BlockReason::SniMismatch),
        blocked("chrome.test", 443, BlockReason::NotTls),
        blocked("192.0.2.1", 443, BlockReason::IpLiteral),
        blocked("<invalid>", 443, BlockReason::BadRequest),
        blocked("many.test", 443, BlockReason::Limit),
    ];
    let note = blocked_note(&entries, 2, 4_194_304).unwrap();
    let lines: Vec<&str> = note.lines().collect();
    assert_eq!(
        lines,
        [
            "[efr: the network proxy refused a.test:443, b.test:443: not on the allow list. To \
             reach a host, call shell again with needs.hosts, with the port when it is not \
             443. For ssh, name the host with its ssh port: github.com:22, or \
             ssh://host:2222 for another port.]",
            "[efr: the network proxy refused lan.test:443: it resolves to a local or private \
             address. A host grant does not help. For a host of the LAN, use needs.network.]",
            "[efr: the network proxy cut up.test:443: the command sent more than 4194304 \
             bytes, the upload limit of a call (network.max_upload_bytes).]",
            "[efr: the network proxy refused plain.test:80: plain http allows only GET and \
             HEAD.]",
            "[efr: the network proxy refused front.test:443: the TLS server name was not the \
             host of the connection. Do not try another way.]",
            "[efr: the network proxy refused chrome.test:443: the connection sent no TLS hello \
             with a server name, or it asked for Encrypted Client Hello. For ssh, name the \
             host with its ssh port in needs.hosts, such as github.com:22. Else do not try \
             another way.]",
            "[efr: the network proxy refused 192.0.2.1:443: the command named an IP address. \
             Do not try another way.]",
            "[efr: the network proxy refused <invalid>:443: the request was malformed.]",
            "[efr: the network proxy refused many.test:443: the command had too many open \
             connections.]",
            "[efr: the network proxy also refused 2 more connections.]",
        ]
    );
    assert_eq!(blocked_note(&[], 0, 0), None);
    assert_eq!(
        blocked_note(&[], 1, 0).as_deref(),
        Some("[efr: the network proxy also refused 1 more connection.]")
    );
    // Without the number, the upload note names the key.
    let note = blocked_note(&[blocked("up.test", 443, BlockReason::UploadLimit)], 0, 0).unwrap();
    assert!(note.contains("the upload limit of a call (network.max_upload_bytes)"), "{note}");
    // A reason of a newer efrd still gets a sentence.
    let unknown: Blocked = serde_json::from_value(
        serde_json::json!({ "host": "x.test", "port": 443, "reason": "from_the_future" }),
    )
    .unwrap();
    assert_eq!(
        blocked_note(&[unknown], 0, 0).as_deref(),
        Some(
            "[efr: the network proxy refused x.test:443: for a reason that this build does not know.]"
        )
    );
}

#[test]
fn blocked_note_denied() {
    let entries = [
        blocked("github.com", 443, BlockReason::Denied),
        blocked("registry.test", 443, BlockReason::Denied),
        blocked("other.test", 443, BlockReason::NotAllowed),
    ];
    let note = blocked_note(&entries, 0, 0).unwrap();
    let lines: Vec<&str> = note.lines().collect();
    assert_eq!(
        lines,
        [
            "[efr: the network proxy refused github.com:443, registry.test:443: efr denies this \
             host for this command (the deny list, or a credential that the sandbox cannot \
             hide; a note above says which). A host grant does not help. Do not try another \
             way.]",
            "[efr: the network proxy refused other.test:443: not on the allow list. To reach a \
             host, call shell again with needs.hosts, with the port when it is not 443. For \
             ssh, name the host with its ssh port: github.com:22, or ssh://host:2222 for \
             another port.]",
        ]
    );
}

#[test]
fn hosts_member_text_holds_in_both_modes() {
    let (_, text) = NEEDS_MEMBERS.iter().find(|(name, _)| *name == "hosts").unwrap();
    // NOTE: the tool spec is static and part of the cache prefix, so the text must hold
    // with the proxy and without it: it names no allow list and promises no proxy.
    // A dev server for the browser runs as a job, whose port efr forwards (DL16 of the
    // v0.0.4 live items plan). A contained call reaches the forwarded port of a job with
    // no entry (DS45 of the v0.0.4 shell items plan). An ssh port opens one host and
    // port through the proxy, and the whole network with no proxy; every other port
    // other than 443 or 80 opens the whole network in both modes (efr's r015 fix plan,
    // step A). It names each GitHub host of the default list, so a curl of the API names
    // its host on the first call (r015 run, D04, D41, D44, D45).
    assert_eq!(
        *text,
        "Hosts that the proxy does not list, such as gitlab.com or api.github.com. Of GitHub, \
         the proxy lists by default only github.com, codeload.github.com, \
         raw.githubusercontent.com, objects.githubusercontent.com and \
         release-assets.githubusercontent.com, so curl of the GitHub API needs hosts \
         api.github.com, as gh does. For ssh, name the host with \
         its ssh port, such as github.com:22, or ssh://host:2222 for another port: efr opens \
         that one host and port through its proxy, when it is on. Any other port that is not \
         443 or 80, an IP address or localhost opens the whole network. When the proxy is \
         on, a host with a private address, such as one of the LAN or a tailnet, needs \
         needs.network. A server for the user's browser runs as a job; a contained call \
         reaches its forwarded port on 127.0.0.1 with no need."
    );
    for word in ["allow list", "efr's proxy", "phase"] {
        assert!(!text.contains(word), "{word:?} in {text}");
    }
    let spec = super::tool().spec();
    let description = spec.description;
    assert!(description.contains("through efr's proxy, when it is on"), "{description}");
}
