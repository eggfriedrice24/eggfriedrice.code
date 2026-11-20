//! The fake daemon of the tests that run the built `efr`: one accepted connection on a
//! Unix socket that speaks `efr_protocol::framing` on a plain thread. `efr-cli` may not
//! use `efr-transport`, not even here.

use std::collections::VecDeque;
use std::io::{Read as _, Write as _};
use std::os::unix::net::UnixStream;

use efr_protocol::framing::{self, Decoder};
use efr_protocol::{ClientFrame, HelloResult, Method, RequestId, ServerFrame};
use serde::Serialize;

/// One accepted connection of the fake daemon.
pub(crate) struct Conn {
    stream: UnixStream,
    decoder: Decoder,
    ready: VecDeque<Vec<u8>>,
    /// A write may fail: efr may close its end once it has what it needs.
    lossy: bool,
}

impl Conn {
    /// The connection `stream`; each write must reach efr.
    pub(crate) fn new(stream: UnixStream) -> Conn {
        Conn { stream, decoder: Decoder::new(), ready: VecDeque::new(), lossy: false }
    }

    /// The connection `stream`, whose first bytes `first` were read already; a write
    /// that fails is dropped.
    pub(crate) fn lossy(stream: UnixStream, first: &[u8]) -> Conn {
        let mut decoder = Decoder::new();
        let ready = decoder.push(first).unwrap().into_iter().collect();
        Conn { stream, decoder, ready, lossy: true }
    }

    pub(crate) fn recv(&mut self) -> Option<ClientFrame> {
        loop {
            if let Some(payload) = self.ready.pop_front() {
                return Some(ClientFrame::from_json(&payload).unwrap());
            }
            let mut buf = [0_u8; 4096];
            let read = match self.stream.read(&mut buf) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::ConnectionReset => 0,
                Err(error) => panic!("reading from efr failed: {error}"),
            };
            if read == 0 {
                return None;
            }
            self.ready.extend(self.decoder.push(&buf[..read]).unwrap());
        }
    }

    pub(crate) fn request(&mut self) -> (RequestId, Method) {
        match self.recv() {
            Some(ClientFrame::Request { id, method }) => (id, method),
            other => panic!("expected a request, got {other:?}"),
        }
    }

    pub(crate) fn send(&mut self, frame: &ServerFrame) {
        let written = self.stream.write_all(&framing::encode(frame).unwrap());
        if !self.lossy {
            written.unwrap();
        }
    }

    pub(crate) fn item<T: Serialize>(&mut self, id: RequestId, value: &T) {
        self.send(&ServerFrame::item(id, value).unwrap());
    }

    pub(crate) fn reply<T: Serialize>(&mut self, id: RequestId, value: &T) {
        self.item(id, value);
        self.send(&ServerFrame::end(id));
    }

    /// Reads the hello that comes first and answers it with `result`.
    pub(crate) fn hello(&mut self, result: &HelloResult) {
        let (id, method) = self.request();
        assert!(matches!(method, Method::Hello(_)), "hello first, got {}", method.name());
        self.reply(id, result);
    }

    /// Waits until efr closes the connection.
    pub(crate) fn drain(&mut self) {
        while self.recv().is_some() {}
    }
}
