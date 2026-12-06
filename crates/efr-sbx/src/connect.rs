//! `efr-sbx connect HOST PORT`: the `ProxyCommand` of ssh in a call with a proxy plan.
//!
//! efrd puts `ProxyCommand <launcher> connect %h %p` at the end of the call's copy of
//! `/etc/ssh/ssh_config`, so ssh, scp, sftp, rsync and git over ssh reach a host only
//! through the bridge on `127.0.0.1:3128` and efrd's proxy, which decides each
//! `CONNECT`. The proxy carries a raw tunnel only for a host grant of the call on a
//! port other than 443 and 80 (`needs.hosts github.com:22`).
//!
//! The helper sends `CONNECT host:port` and reads the answer head: at most
//! [`HEAD_CAP`] bytes within [`HEAD_WAIT`]. On `200` it copies stdin to the socket on
//! a thread and the socket to stdout. It exits 0 as soon as the socket ends and never
//! waits for stdin: OpenBSD `nc` waits for its stdin after the end of the network, and
//! ssh waits for the server's banner with no time limit, so with `nc` a tunnel that the
//! proxy cut hung until a person stopped it. At the end of stdin the helper ends the
//! write side of the socket and reads on. On another answer it writes one line to
//! stderr, which ssh shows, and exits 1.

use std::io::{self, Read, Write};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpStream};
use std::process::ExitCode;
use std::time::Duration;

use efr_protocol::BlockReason;

use crate::os;

/// The most bytes of the proxy's answer head and body that the helper reads.
pub(crate) const HEAD_CAP: usize = 8 * 1024;

/// The longest wait for the connect to the bridge and the proxy's answer.
pub(crate) const HEAD_WAIT: Duration = Duration::from_secs(30);

/// The arguments of `efr-sbx connect`: ssh's `%h` and `%p`.
#[derive(Debug, Clone, clap::Args)]
pub(crate) struct ConnectArgs {
    /// The host, after ssh's config.
    pub(crate) host: String,
    /// The port.
    pub(crate) port: u16,
}

/// Why the helper has no tunnel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Failure {
    /// The proxy refused the `CONNECT`, with the reason code of its answer.
    Refused(String),
    /// The proxy found no way to the host, with its reason.
    Unreachable(String),
    /// No answer: the bridge refused the connect, or the answer did not come, was too
    /// long or was no HTTP answer.
    NoAnswer,
}

impl Failure {
    /// The line for stderr.
    pub(crate) fn line(&self, host: &str, port: u16) -> String {
        match self {
            Failure::Refused(reason) => {
                format!("efr: the proxy of the sandbox refused {host}:{port} ({reason})")
            }
            Failure::Unreachable(reason) => {
                format!("efr: the proxy of the sandbox could not reach {host}:{port} ({reason})")
            }
            Failure::NoAnswer => {
                format!("efr: the proxy of the sandbox gave no answer for {host}:{port}")
            }
        }
    }
}

/// Runs the helper against the bridge of the call.
pub(crate) fn main(args: &ConnectArgs) -> ExitCode {
    let proxy = SocketAddr::from((Ipv4Addr::LOCALHOST, efr_sandbox::PROXY_PORT));
    match run(proxy, &args.host, args.port, io::stdin(), io::stdout()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(failure) => {
            let _ = writeln!(io::stderr(), "{}", failure.line(&args.host, args.port));
            ExitCode::FAILURE
        }
    }
}

/// Opens a tunnel to `host:port` through the proxy at `proxy` and copies `input` to it
/// and it to `output` until the tunnel ends. It returns when the tunnel ends, also
/// while the thread of `input` still waits for bytes.
pub(crate) fn run(
    proxy: SocketAddr,
    host: &str,
    port: u16,
    input: impl Read + Send + 'static,
    mut output: impl Write,
) -> Result<(), Failure> {
    // NOTE: a byte outside visible ASCII could end the request line; the proxy's head
    // parser would refuse such a host too.
    if host.is_empty() || !host.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err(Failure::Refused(code(BlockReason::BadRequest)));
    }
    let mut socket =
        TcpStream::connect_timeout(&proxy, HEAD_WAIT).map_err(|_| Failure::NoAnswer)?;
    let target =
        if host.contains(':') { format!("[{host}]:{port}") } else { format!("{host}:{port}") };
    let head = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n\r\n");
    socket.write_all(head.as_bytes()).map_err(|_| Failure::NoAnswer)?;
    let (status, rest) = read_answer(&mut socket)?;
    if status != 200 {
        return Err(refusal(status, &mut socket, rest));
    }
    socket.set_read_timeout(None).map_err(|_| Failure::NoAnswer)?;
    if output.write_all(&rest).and_then(|()| output.flush()).is_err() {
        return Ok(());
    }
    let up = socket.try_clone().map_err(|_| Failure::NoAnswer)?;
    // NOTE: the thread is never joined: it may wait on stdin for ever, and the process
    // ends with the tunnel.
    let _ = std::thread::Builder::new()
        .name("efr-connect-up".to_owned())
        .spawn(move || copy_up(input, up))
        .map_err(|_| Failure::NoAnswer)?;
    copy_down(&mut socket, &mut output);
    Ok(())
}

/// Copies `input` to the socket; at its end the socket's write side ends too.
fn copy_up(mut input: impl Read, mut socket: TcpStream) {
    let _ = io::copy(&mut input, &mut socket);
    let _ = socket.shutdown(Shutdown::Write);
}

/// Copies the socket to `output` until the socket ends, fails, or `output` fails.
fn copy_down(socket: &mut TcpStream, output: &mut impl Write) {
    let mut chunk = vec![0; 16 * 1024];
    loop {
        let count = match socket.read(&mut chunk) {
            Ok(0) => return,
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(_) => return,
        };
        if output.write_all(&chunk[..count]).and_then(|()| output.flush()).is_err() {
            return;
        }
    }
}

/// The status code of the proxy's answer and the bytes after its head, read within
/// [`HEAD_WAIT`] and [`HEAD_CAP`].
fn read_answer(socket: &mut TcpStream) -> Result<(u16, Vec<u8>), Failure> {
    let deadline = os::now() + HEAD_WAIT;
    let mut bytes = Vec::new();
    let mut chunk = [0; 1024];
    loop {
        if let Some(end) = bytes.windows(4).position(|four| four == b"\r\n\r\n") {
            let status = status_code(&bytes[..end]).ok_or(Failure::NoAnswer)?;
            return Ok((status, bytes.split_off(end + 4)));
        }
        if bytes.len() >= HEAD_CAP {
            return Err(Failure::NoAnswer);
        }
        let left = deadline.saturating_duration_since(os::now());
        if left.is_zero() {
            return Err(Failure::NoAnswer);
        }
        socket.set_read_timeout(Some(left)).map_err(|_| Failure::NoAnswer)?;
        let room = (HEAD_CAP - bytes.len()).min(chunk.len());
        match socket.read(&mut chunk[..room]) {
            Ok(0) => return Err(Failure::NoAnswer),
            Ok(count) => bytes.extend_from_slice(&chunk[..count]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_) => return Err(Failure::NoAnswer),
        }
    }
}

/// The code of the status line `HTTP/1.x NNN ...` of `head`.
fn status_code(head: &[u8]) -> Option<u16> {
    let line = head.split(|byte| *byte == b'\n').next()?;
    let line = std::str::from_utf8(line).ok()?;
    let mut words = line.split(' ');
    words.next().filter(|version| version.starts_with("HTTP/1."))?;
    words.next()?.parse().ok()
}

/// The failure of an answer with `status`: the reason of its body `efr-proxy: <reason>`,
/// read on after `rest` within the caps, when it is a reason that efr knows.
fn refusal(status: u16, socket: &mut TcpStream, mut rest: Vec<u8>) -> Failure {
    let room = u64::try_from(HEAD_CAP.saturating_sub(rest.len())).unwrap_or(0);
    let _ = socket.take(room).read_to_end(&mut rest);
    let text = String::from_utf8_lossy(&rest);
    let text = text.trim().strip_prefix("efr-proxy: ").unwrap_or_default();
    if status == 502 {
        let reason = GATEWAY_REASONS.iter().find(|reason| text == **reason);
        return Failure::Unreachable(reason.copied().unwrap_or("unreachable").to_owned());
    }
    let word = text.split(':').next().unwrap_or_default();
    let known = BlockReason::ALL
        .iter()
        .filter(|reason| **reason != BlockReason::Unknown)
        .map(|reason| code(*reason))
        .find(|known| known == word);
    Failure::Refused(known.unwrap_or_else(|| "refused".to_owned()))
}

/// The reasons of the proxy's `502` answer.
const GATEWAY_REASONS: [&str; 4] = ["no such host", "refused", "timed out", "unreachable"];

/// The code of `reason`, such as `not_allowed`.
fn code(reason: BlockReason) -> String {
    match serde_json::to_value(reason) {
        Ok(serde_json::Value::String(code)) => code,
        _ => "refused".to_owned(),
    }
}

#[cfg(test)]
mod tests;
