//! The raw tunnel of a call's grant on a port other than 443 and 80, which efr gives
//! only for ssh: no ClientHello check, and every other rule of a `CONNECT` holds.

use std::time::Duration;

use efr_permissions::HostTable;
use efr_protocol::{BlockReason, Blocked};
use efr_proxy::{Guard, Limits};
use pretty_assertions::assert_eq;

use crate::kit::{BUDGET, Client, GLOBAL_V4_OWN, Upstream, World, ip, list, short};

/// The first bytes of an ssh client.
const BANNER: &[u8] = b"SSH-2.0-OpenSSH_9.9\r\n";

fn blocked(host: &str, port: u16, reason: BlockReason) -> Blocked {
    Blocked { host: host.to_owned(), port, reason, count: 1 }
}

/// A world with no listed host, where `ssh.test` resolves to 127.0.0.1 and port 2222
/// there reaches an echo server.
async fn ssh_world() -> (World, Upstream) {
    let world = World::new(list(&[], &[], &[]));
    let echo = Upstream::echo().await;
    world.table.add("ssh.test", &["127.0.0.1"]);
    world.table.add("other.test", &["127.0.0.1"]);
    world.connector.route("127.0.0.1:2222", echo.addr);
    world.connector.route("127.0.0.1:2223", echo.addr);
    world.connector.route("127.0.0.1:443", echo.addr);
    (world, echo)
}

#[tokio::test]
async fn proxy_raw_tunnel_carries_ssh_bytes_for_a_grant() {
    let (world, echo) = ssh_world().await;
    let (call, path) = world.call(&[("ssh.test", 2222)], BUDGET);
    let mut client = Client::connect(&path).await;
    assert_eq!(client.connect_to("ssh.test:2222").await, 200);
    client.send(BANNER).await;
    assert_eq!(client.exact(BANNER.len()).await, BANNER, "the echo came back");
    let data = vec![0x5a; 3000];
    client.send(&data).await;
    assert_eq!(client.exact(data.len()).await, data);
    drop(client);
    let report = call.close(Duration::from_secs(5)).await;
    assert_eq!(report.blocked, Vec::new(), "no not_tls record");
    assert_eq!(report.tunnels, 1);
    assert_eq!(report.bytes_up, u64::try_from(BANNER.len() + data.len()).unwrap());
    assert_eq!(echo.got(), vec![[BANNER, &data].concat()]);
}

#[tokio::test]
async fn proxy_raw_tunnel_sends_bytes_of_the_head_read() {
    let (world, echo) = ssh_world().await;
    let (call, path) = world.call(&[("ssh.test", 2222)], BUDGET);
    let mut client = Client::connect(&path).await;
    // The banner comes in the same write as the head.
    let head = b"CONNECT ssh.test:2222 HTTP/1.1\r\nHost: ssh.test:2222\r\n\r\n";
    client.send(&[head.as_slice(), BANNER].concat()).await;
    assert_eq!(client.status().await, 200);
    assert_eq!(client.exact(BANNER.len()).await, BANNER);
    drop(client);
    echo.settled(1).await;
    assert_eq!(echo.got(), vec![BANNER.to_vec()]);
    assert_eq!(call.blocked(), (Vec::new(), 0));
}

#[tokio::test]
async fn proxy_raw_tunnel_needs_the_host_and_port_of_a_grant() {
    let (world, echo) = ssh_world().await;
    let (call, path) = world.call(&[("ssh.test", 2222)], BUDGET);
    for target in ["ssh.test:2223", "other.test:2222"] {
        let mut client = Client::connect(&path).await;
        assert_eq!(client.connect_to(target).await, 403, "{target}");
        let body = String::from_utf8(client.rest().await).unwrap();
        assert!(body.contains("not_allowed"), "{body}");
    }
    assert_eq!(
        call.blocked().0,
        vec![
            blocked("ssh.test", 2223, BlockReason::NotAllowed),
            blocked("other.test", 2222, BlockReason::NotAllowed)
        ]
    );
    assert_eq!(world.table.asked(), Vec::<String>::new(), "no lookup for a refused host");
    assert_eq!(echo.total(), 0);
}

#[tokio::test]
async fn proxy_grant_on_443_still_cuts_ssh_bytes() {
    let world = World::build(list(&[], &[], &[]), Guard::with_loopback(), Vec::new(), short());
    let echo = Upstream::echo().await;
    world.table.add("ssh.test", &["127.0.0.1"]);
    world.connector.route("127.0.0.1:443", echo.addr);
    let (call, path) = world.call(&[("ssh.test", 443)], BUDGET);
    let mut client = Client::connect(&path).await;
    assert_eq!(client.connect_to("ssh.test:443").await, 200);
    client.send(BANNER).await;
    assert!(client.closed().await, "the proxy cut the tunnel");
    assert_eq!(call.blocked().0, vec![blocked("ssh.test", 443, BlockReason::NotTls)]);
    assert_eq!(echo.total(), 0, "no client byte left");
}

#[tokio::test]
async fn proxy_raw_tunnel_keeps_the_upload_budget() {
    let (world, echo) = ssh_world().await;
    let budget = 1024;
    let (call, path) = world.call(&[("ssh.test", 2222)], budget);
    let mut client = Client::connect(&path).await;
    assert_eq!(client.connect_to("ssh.test:2222").await, 200);
    client.send(&vec![0x5a; 4096]).await;
    let _ = client.rest().await;
    echo.settled(1).await;
    assert_eq!(echo.total(), usize::try_from(budget).unwrap());
    assert_eq!(call.blocked().0[0].reason, BlockReason::UploadLimit);
}

#[tokio::test]
async fn proxy_raw_tunnel_refuses_a_private_address() {
    let world = World::build(
        list(&[], &[], &[]),
        Guard::strict(),
        vec![(ip(GLOBAL_V4_OWN), 32)],
        Limits::default(),
    );
    world.table.add("lan.test", &["192.168.0.7"]);
    let (call, path) = world.call(&[("lan.test", 22)], BUDGET);
    let mut client = Client::connect(&path).await;
    assert_eq!(client.connect_to("lan.test:22").await, 403);
    let body = String::from_utf8(client.rest().await).unwrap();
    assert!(body.contains("private_address"), "{body}");
    assert_eq!(call.blocked().0, vec![blocked("lan.test", 22, BlockReason::PrivateAddress)]);
    assert_eq!(world.connector.seen(), Vec::new(), "no connect");
}

/// An entry of the list for the host and port of a grant, such as a plain HTTP entry
/// with `private = true`, gives no raw tunnel: the list decides that host and port, and
/// it carries no raw bytes.
#[tokio::test]
async fn proxy_raw_tunnel_needs_a_host_that_the_list_does_not_hold() {
    let hosts = [HostTable { host: "lan.test", port: Some(22), http: true, private: true }];
    let world = World::build(
        list(&[], &[], &hosts),
        Guard::strict(),
        vec![(ip(GLOBAL_V4_OWN), 32)],
        Limits::default(),
    );
    world.table.add("lan.test", &["192.168.0.7"]);
    let (_call, path) = world.call(&[("lan.test", 22)], BUDGET);
    let mut client = Client::connect(&path).await;
    assert_ne!(client.connect_to("lan.test:22").await, 200);
    assert_eq!(world.connector.seen(), Vec::new(), "no connect");
}
