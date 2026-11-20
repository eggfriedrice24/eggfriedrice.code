use efr_protocol::{BlockReason, Blocked};
use pretty_assertions::assert_eq;

use super::hosts;

fn blocked(host: &str, port: u16) -> Blocked {
    Blocked { host: host.to_owned(), port, reason: BlockReason::NotAllowed, count: 1 }
}

#[test]
fn the_refused_hosts_are_named_once_with_their_port() {
    let list = [blocked("api.example.com", 443), blocked("api.example.com", 443), blocked("", 80)];
    assert_eq!(hosts(&list), vec!["api.example.com:443".to_owned()]);
}
