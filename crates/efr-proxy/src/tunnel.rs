//! A `CONNECT` in the order of DP6: the host form, the budget, the lists and the port
//! rule (no lookup before them), the upstream, `200`, the ClientHello with its server
//! name, then the bytes both ways under the call's budget (DP9). A raw tunnel of a
//! call's grant for ssh has no ClientHello check.

use std::io;

use efr_permissions::HostVerdict;
use efr_permissions::network::is_ip_literal;
use efr_protocol::BlockReason;
use efr_stdx::time::{Clock as _, SystemClock};
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _};
use tokio::net::{TcpStream, UnixStream};

use crate::call::{Call, TunnelKind};
use crate::hello::{self, Hello};
use crate::reply::{self, Status};
use crate::upstream;

/// The size of one copy of the splice.
const CHUNK: usize = 16 * 1024;

/// Serves a `CONNECT host:port`. `rest` holds the client bytes that came after the head
/// in the same read: the start of the ClientHello, or of a raw tunnel's bytes.
pub(crate) async fn run(call: &Call, mut client: UnixStream, host: &str, port: u16, rest: Vec<u8>) {
    let literal = is_ip_literal(host);
    let verdict = call.verdict(host, port);
    let allowed = matches!(verdict, HostVerdict::Allowed { .. });
    let tunnel = if literal && !allowed {
        Err(BlockReason::IpLiteral)
    } else if call.spent() {
        Err(BlockReason::UploadLimit)
    } else if verdict == HostVerdict::Denied {
        Err(BlockReason::Denied)
    } else if !allowed {
        Err(BlockReason::NotAllowed)
    } else {
        // Port 80, and a port that only an `http` entry opens, are plain GET and HEAD,
        // never a tunnel.
        call.tunnel(host, port).ok_or(BlockReason::Method)
    };
    let kind = match tunnel {
        Ok(kind) => kind,
        Err(reason) => {
            call.refuse(host, port, reason);
            return reply::send(&mut client, Status::Forbidden, reply::text(reason)).await;
        }
    };
    let private = matches!(verdict, HostVerdict::Allowed { private: true, .. });
    let Some(mut upstream) = upstream::open_or_reply(call, &mut client, host, port, private).await
    else {
        return;
    };
    if client.write_all(reply::ESTABLISHED).await.is_err() {
        return;
    }
    call.opened();
    // NOTE: a raw tunnel sends the bytes that came with the head at once and then
    // splices, because the server of ssh can speak first.
    let bytes = match kind {
        TunnelKind::Raw => rest,
        TunnelKind::Tls => match checked_hello(call, &mut client, host, port, rest).await {
            Some(bytes) => bytes,
            None => return,
        },
    };
    let take = call.reserve(bytes.len());
    if take > 0 {
        if upstream.write_all(&bytes[..take]).await.is_err() {
            return;
        }
        call.sent(take);
    }
    if take < bytes.len() {
        return call.refuse(host, port, BlockReason::UploadLimit);
    }
    splice(call, &mut client, &mut upstream, host, port).await;
}

/// The bytes of the ClientHello after `rest`, when its server name is the host of the
/// `CONNECT`, or `None` after a refusal or the client's end. No byte leaves before it.
async fn checked_hello(
    call: &Call,
    client: &mut UnixStream,
    host: &str,
    port: u16,
    rest: Vec<u8>,
) -> Option<Vec<u8>> {
    let limits = call.deps.limits;
    let literal = is_ip_literal(host);
    let read = read_hello(client, rest, limits.hello_bytes);
    let (bytes, parsed) = match SystemClock.timeout(limits.hello_timeout, read).await {
        Err(_) => {
            call.refuse(host, port, BlockReason::NotTls);
            return None;
        }
        Ok(Err(_)) => return None,
        Ok(Ok(read)) => read,
    };
    let cut = match parsed {
        // The client closed in the middle of its hello.
        Hello::Partial => return None,
        Hello::NotTls | Hello::NotHello | Hello::Done { ech: true, .. } => {
            Some(BlockReason::NotTls)
        }
        Hello::Done { sni: None, .. } if literal => None,
        Hello::Done { sni: None, .. } => Some(BlockReason::NotTls),
        Hello::Done { sni: Some(_), .. } if literal => Some(BlockReason::SniMismatch),
        Hello::Done { sni: Some(name), .. } => {
            let name = name.strip_suffix('.').unwrap_or(&name);
            (!name.eq_ignore_ascii_case(host)).then_some(BlockReason::SniMismatch)
        }
    };
    match cut {
        Some(reason) => {
            call.refuse(host, port, reason);
            None
        }
        None => Some(bytes),
    }
}

/// Reads the ClientHello after `bytes`, at most `cap` bytes in all. A hello that does
/// not fit is [`Hello::NotTls`]; a client that closes first gives [`Hello::Partial`].
async fn read_hello(
    client: &mut UnixStream,
    mut bytes: Vec<u8>,
    cap: usize,
) -> io::Result<(Vec<u8>, Hello)> {
    let mut chunk = vec![0; CHUNK];
    loop {
        let parsed = hello::parse(&bytes);
        if parsed != Hello::Partial {
            return Ok((bytes, parsed));
        }
        if bytes.len() >= cap {
            return Ok((bytes, Hello::NotTls));
        }
        let room = (cap - bytes.len()).min(chunk.len());
        let count = client.read(&mut chunk[..room]).await?;
        if count == 0 {
            return Ok((bytes, Hello::Partial));
        }
        bytes.extend_from_slice(&chunk[..count]);
    }
}

/// How the client's direction of a splice ended.
enum Up {
    /// The client closed its side.
    Closed,
    /// The budget is spent: the tunnel ends now.
    Budget,
}

/// Copies both ways until both sides closed, an error, or the budget.
async fn splice(
    call: &Call,
    client: &mut UnixStream,
    upstream: &mut TcpStream,
    host: &str,
    port: u16,
) {
    let (mut client_read, mut client_write) = client.split();
    let (mut upstream_read, mut upstream_write) = upstream.split();
    let up = pump_up(call, &mut client_read, &mut upstream_write);
    let down = pump_down(call, &mut upstream_read, &mut client_write);
    tokio::pin!(up, down);
    let (mut up_open, mut down_open) = (true, true);
    while up_open || down_open {
        tokio::select! {
            result = &mut up, if up_open => match result {
                Ok(Up::Closed) => up_open = false,
                Ok(Up::Budget) => return call.refuse(host, port, BlockReason::UploadLimit),
                Err(_) => return,
            },
            result = &mut down, if down_open => match result {
                Ok(()) => down_open = false,
                Err(_) => return,
            },
        }
    }
}

/// Client to upstream: at most the rest of the call's budget leaves.
async fn pump_up(
    call: &Call,
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
) -> io::Result<Up> {
    let mut chunk = vec![0; CHUNK];
    loop {
        let count = from.read(&mut chunk).await?;
        if count == 0 {
            to.shutdown().await?;
            return Ok(Up::Closed);
        }
        let take = call.reserve(count);
        if take > 0 {
            to.write_all(&chunk[..take]).await?;
            call.sent(take);
        }
        if take < count {
            return Ok(Up::Budget);
        }
    }
}

/// Upstream to client, counted.
pub(crate) async fn pump_down(
    call: &Call,
    from: &mut (impl AsyncRead + Unpin),
    to: &mut (impl AsyncWrite + Unpin),
) -> io::Result<()> {
    let mut chunk = vec![0; CHUNK];
    loop {
        let count = from.read(&mut chunk).await?;
        if count == 0 {
            return to.shutdown().await;
        }
        to.write_all(&chunk[..count]).await?;
        call.received(count);
    }
}
