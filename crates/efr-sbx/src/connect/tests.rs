//! The helper against a fake proxy on `127.0.0.1:0`: no bridge, no real host.

use std::io::{Cursor, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::sync::mpsc;
use std::thread::JoinHandle;
use std::time::Duration;

use pretty_assertions::assert_eq;

use super::{Failure, HEAD_CAP, run};

/// The head that the helper sends for `ssh.test:22`.
const HEAD: &[u8] = b"CONNECT ssh.test:22 HTTP/1.1\r\nHost: ssh.test:22\r\n\r\n";

/// A fake proxy that serves one connection with `serve` and gives back what it
/// returns.
fn fake<T: Send + 'static>(
    serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> (SocketAddr, JoinHandle<T>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let handle = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        serve(stream)
    });
    (address, handle)
}

/// Reads the request head of the helper, up to and with `CRLF CRLF`.
fn read_head(stream: &mut TcpStream) -> Vec<u8> {
    let mut head = Vec::new();
    let mut byte = [0; 1];
    while !head.ends_with(b"\r\n\r\n") {
        assert_eq!(stream.read(&mut byte).unwrap(), 1, "the helper closed in its head");
        head.push(byte[0]);
    }
    head
}

/// A refusal of the fake with `status` and the body `body`.
fn answer(status: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\
         Connection: close\r\n\r\n{body}",
        body.len()
    )
}

/// Runs the helper against `proxy` on a thread with `input`, and gives its result and
/// output, or `None` when it did not end within 10 s.
fn run_helper(
    proxy: SocketAddr,
    host: &'static str,
    input: impl Read + Send + 'static,
) -> Option<(Result<(), Failure>, Vec<u8>)> {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let result = run(proxy, host, 22, input, &mut output);
        let _ = sender.send((result, output));
    });
    receiver.recv_timeout(Duration::from_secs(10)).ok()
}

#[test]
fn connect_copies_both_ways_through_a_tunnel() {
    let (proxy, server) = fake(|mut stream| {
        let head = read_head(&mut stream);
        stream.write_all(b"HTTP/1.1 200 Connection established\r\n\r\nSSH-2.0-server\r\n").unwrap();
        let mut got = Vec::new();
        // The helper ends its write side at the end of its input.
        stream.read_to_end(&mut got).unwrap();
        stream.write_all(b"bye").unwrap();
        (head, got)
    });
    let (result, output) =
        run_helper(proxy, "ssh.test", Cursor::new(b"SSH-2.0-client\r\n".to_vec())).unwrap();
    assert_eq!(result, Ok(()));
    assert_eq!(String::from_utf8_lossy(&output), "SSH-2.0-server\r\nbye");
    let (head, got) = server.join().unwrap();
    assert_eq!(String::from_utf8_lossy(&head), String::from_utf8_lossy(HEAD));
    assert_eq!(got, b"SSH-2.0-client\r\n");
}

#[test]
fn connect_ends_when_the_tunnel_ends_while_stdin_stays_open() {
    // The case of the hang: the proxy answers 200 and closes, and stdin never ends.
    let (proxy, server) = fake(|mut stream| {
        read_head(&mut stream);
        stream.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n").unwrap();
    });
    let (reader, writer) = std::io::pipe().unwrap();
    let ended = run_helper(proxy, "ssh.test", reader);
    server.join().unwrap();
    let (result, output) = ended.expect("the helper ended with the tunnel");
    assert_eq!(result, Ok(()));
    assert_eq!(output, Vec::<u8>::new());
    drop(writer);
}

#[test]
fn connect_refusal_names_the_reason_of_the_proxy() {
    let cases = [
        ("403 Forbidden", "efr-proxy: not_allowed: the host is not on the allow list\n", {
            Failure::Refused("not_allowed".to_owned())
        }),
        (
            "403 Forbidden",
            "efr-proxy: private_address: the host resolves to a private or local address\n",
            Failure::Refused("private_address".to_owned()),
        ),
        ("403 Forbidden", "efr-proxy: something new\n", Failure::Refused("refused".to_owned())),
        ("403 Forbidden", "", Failure::Refused("refused".to_owned())),
        ("502 Bad Gateway", "efr-proxy: no such host\n", {
            Failure::Unreachable("no such host".to_owned())
        }),
        (
            "502 Bad Gateway",
            "efr-proxy: \u{1b}[31m\n",
            Failure::Unreachable("unreachable".to_owned()),
        ),
    ];
    for (status, body, wanted) in cases {
        let reply = answer(status, body);
        let (proxy, server) = fake(move |mut stream| {
            read_head(&mut stream);
            stream.write_all(reply.as_bytes()).unwrap();
        });
        let (result, output) = run_helper(proxy, "ssh.test", Cursor::new(Vec::new())).unwrap();
        server.join().unwrap();
        assert_eq!(result, Err(wanted), "{status} {body:?}");
        assert_eq!(output, Vec::<u8>::new());
    }
}

#[test]
fn connect_head_over_the_cap_is_no_answer() {
    let (proxy, server) = fake(|mut stream| {
        read_head(&mut stream);
        // NOTE: the helper stops reading at the cap and closes, so a write may fail.
        let _ = stream.write_all(&vec![b'x'; HEAD_CAP + 10]);
    });
    let (result, _) = run_helper(proxy, "ssh.test", Cursor::new(Vec::new())).unwrap();
    server.join().unwrap();
    assert_eq!(result, Err(Failure::NoAnswer));
}

#[test]
fn connect_with_no_answer_fails() {
    // The proxy closes before its answer.
    let (proxy, server) = fake(|mut stream| {
        read_head(&mut stream);
    });
    let (result, _) = run_helper(proxy, "ssh.test", Cursor::new(Vec::new())).unwrap();
    server.join().unwrap();
    assert_eq!(result, Err(Failure::NoAnswer));
    // An answer that is no HTTP answer.
    let (proxy, server) = fake(|mut stream| {
        read_head(&mut stream);
        stream.write_all(b"SSH-2.0-x\r\n\r\n").unwrap();
    });
    let (result, _) = run_helper(proxy, "ssh.test", Cursor::new(Vec::new())).unwrap();
    server.join().unwrap();
    assert_eq!(result, Err(Failure::NoAnswer));
}

#[test]
fn connect_refuses_a_host_that_could_end_the_request_line() {
    // No listener: the helper must not connect at all.
    let proxy: SocketAddr = "127.0.0.1:9".parse().unwrap();
    for host in ["", "a b", "a\r\nX: y"] {
        let host: &'static str = Box::leak(host.to_owned().into_boxed_str());
        let (result, _) = run_helper(proxy, host, Cursor::new(Vec::new())).unwrap();
        assert_eq!(result, Err(Failure::Refused("bad_request".to_owned())), "{host:?}");
    }
}

#[test]
fn connect_lines_name_the_host_and_port() {
    let line = |failure: Failure| failure.line("github.com", 22);
    assert_eq!(
        line(Failure::Refused("not_allowed".to_owned())),
        "efr: the proxy of the sandbox refused github.com:22 (not_allowed)"
    );
    assert_eq!(
        line(Failure::Unreachable("timed out".to_owned())),
        "efr: the proxy of the sandbox could not reach github.com:22 (timed out)"
    );
    assert_eq!(
        line(Failure::NoAnswer),
        "efr: the proxy of the sandbox gave no answer for github.com:22"
    );
}
