use efr_protocol::{BlockReason, Blocked};
use pretty_assertions::assert_eq;

use super::{follows, hosts};

fn blocked(host: &str, port: u16) -> Blocked {
    Blocked { host: host.to_owned(), port, reason: BlockReason::NotAllowed, count: 1 }
}

#[test]
fn the_refused_hosts_are_named_once_with_their_port() {
    let list = [blocked("api.example.com", 443), blocked("api.example.com", 443), blocked("", 80)];
    assert_eq!(hosts(&list), vec!["api.example.com:443".to_owned()]);
}

/// The notice of its own comes only for the first refused send after the start answer:
/// a job whose start answer told 3 refused sends gets no follower, so no billed turn
/// tells the model what it read seconds before.
#[test]
fn the_follower_starts_only_when_the_start_answer_told_no_refused_send() {
    assert!(follows(false, 0));
    assert!(!follows(false, 3), "the start answer told 3 refused sends");
    assert!(!follows(true, 0), "the job ended within the wait");
    assert!(!follows(true, 3));
}
