//! The clipboard fixtures of `efr clip` (`crates/efr-cli/tests/fixtures/clip/`, its
//! README has the format) against libghostty-vt at the pin: `Terminal::paste` makes
//! the paste event, and the exact read of the fixture must get the grant of that paste
//! and the reply of the fixture. Most fixtures are the bytes that Ghostty 1.4.0 sent in
//! a capture (their README names the source of each), so the check also shows that the
//! pin answers as the released Ghostty does. It covers the protocol, not the read of the clipboard of the desktop. The test
//! drives libghostty-vt directly; no test of this binary sets the log hook of the
//! library.

use std::cell::{Cell, RefCell};
use std::path::{Path, PathBuf};

use libghostty_vt::Terminal;
use libghostty_vt::effect::{ClipboardMime, ClipboardReadError, ClipboardReplyContent};
use libghostty_vt::paste::Options;
use pretty_assertions::assert_eq;

/// The password of the events of the fixtures.
const PASSWORD: &str = "Zml4dHVyZS1wdw==";

/// How the clipboard answers the read.
#[derive(Debug, Clone, Copy)]
enum Clipboard {
    /// It serves `data` for its one type.
    Serves(&'static str),
    /// It has no data for its type.
    Empty,
    /// The read is denied: `clipboard-read = deny`, or Deny in the dialog.
    Denied,
}

/// The one type of an image on the clipboard of the desktop.
const IMAGE: &[&str] = &["image/png"];

/// The types of a text on the clipboard of the desktop, as Ghostty 1.4.0 listed them in
/// the capture of r017. The read asks for the first one.
const TEXT: &[&str] = &["text/plain", "text/plain;charset=utf-8", "TEXT", "STRING", "UTF8_STRING"];

/// The fixtures, the types of the clipboard of each and how it answers the read of the
/// first type.
const CASES: &[(&str, &[&str], Clipboard)] = &[
    ("image.bin", IMAGE, Clipboard::Serves("image.png")),
    ("text.bin", TEXT, Clipboard::Serves("text.txt")),
    ("denied.bin", IMAGE, Clipboard::Denied),
    // NOTE: libghostty-vt has no dialog; the reply after a click has the bytes of a
    // read with no dialog, and only the gap of the fixture differs.
    ("dialog_allow.bin", IMAGE, Clipboard::Serves("image.png")),
    ("dialog_deny.bin", IMAGE, Clipboard::Denied),
    ("image_no_data.bin", IMAGE, Clipboard::Empty),
];

fn fixtures() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../efr-cli/tests/fixtures/clip")
}

/// The event, the read and the whole reply of the fixture `name`, with no gaps.
fn fixture(name: &str) -> (Vec<u8>, Vec<u8>, Vec<u8>) {
    let bytes = std::fs::read(fixtures().join(name)).unwrap();
    let fields: Vec<&[u8]> = bytes.split(|&byte| byte == 0).collect();
    let reply = fields[2..].iter().step_by(2).copied().collect::<Vec<_>>().concat();
    (fields[0].to_vec(), fields[1].to_vec(), reply)
}

/// `bytes` with each `from` replaced by `to`.
fn replace(bytes: &[u8], from: &str, to: &str) -> Vec<u8> {
    String::from_utf8(bytes.to_vec()).unwrap().replace(from, to).into_bytes()
}

/// The one-time password in a paste event.
fn password(event: &[u8]) -> String {
    let event = std::str::from_utf8(event).unwrap();
    let start = event.find(":pw=").unwrap() + 4;
    let end = start + event[start..].find(['\x1b', ';', ':']).unwrap();
    event[start..end].to_owned()
}

#[test]
fn the_clipboard_fixtures_are_what_libghostty_vt_sends_for_the_read_of_efr_clip() {
    for &(name, types, clipboard) in CASES {
        let mime = types[0];
        let (event, request, reply) = fixture(name);
        let data = match clipboard {
            Clipboard::Serves(file) => std::fs::read(fixtures().join(file)).unwrap(),
            Clipboard::Empty | Clipboard::Denied => Vec::new(),
        };
        let output = RefCell::new(Vec::new());
        let granted = Cell::new(None);
        let mut terminal = Terminal::new(80, 24).unwrap();
        terminal.on_pty_write(|_, bytes| output.borrow_mut().extend_from_slice(bytes)).unwrap();
        terminal
            .on_clipboard_read(|_, read| {
                granted.set(Some(read.granted()));
                match clipboard {
                    Clipboard::Serves(_) | Clipboard::Empty => {
                        let content = [ClipboardReplyContent::new(mime.as_bytes(), &data)];
                        read.reply(Ok(&content), &[], false);
                    }
                    Clipboard::Denied => read.reply(Err(ClipboardReadError::Denied), &[], false),
                }
            })
            .unwrap();
        terminal.vt_write(b"\x1b[?5522h");

        let mimes: Vec<ClipboardMime<'_>> =
            types.iter().map(|kind| ClipboardMime::new(kind.as_bytes())).collect();
        assert!(terminal.paste(Options::new(), &mimes, |_, _| Ok(())).unwrap(), "{name}");
        let sent = output.take();
        let real = password(&sent);
        assert_eq!(replace(&sent, &real, PASSWORD), event, "{name}: the event");

        terminal.vt_write(&replace(&request, PASSWORD, &real));
        assert_eq!(granted.get(), Some(true), "{name}: the paste grants the read of efr");
        assert_eq!(output.take(), reply, "{name}: the reply");
    }
}
