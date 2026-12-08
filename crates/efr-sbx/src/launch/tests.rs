use std::io::{self, Read, Write};

use pretty_assertions::assert_eq;

use super::copy_counted;

/// A reader that gives `parts` one by one, each as one read, then the end of the
/// stream.
struct Parts {
    parts: Vec<io::Result<&'static [u8]>>,
}

impl Read for Parts {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if self.parts.is_empty() {
            return Ok(0);
        }
        let part = self.parts.remove(0)?;
        buf[..part.len()].copy_from_slice(part);
        Ok(part.len())
    }
}

/// A writer that fails every write.
struct Closed;

impl Write for Closed {
    fn write(&mut self, _: &[u8]) -> io::Result<usize> {
        Err(io::Error::from(io::ErrorKind::BrokenPipe))
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn interrupted() -> io::Result<&'static [u8]> {
    Err(io::Error::from(io::ErrorKind::Interrupted))
}

#[test]
fn the_copy_counts_every_byte_and_reads_on_after_an_interrupt() {
    let from = Parts { parts: vec![Ok(b"one\n"), interrupted(), Ok(b"two\n")] };
    let mut out = Vec::new();
    assert_eq!(copy_counted(from, &mut out), Some(8));
    assert_eq!(out, b"one\ntwo\n");
}

#[test]
fn a_write_that_fails_stops_the_copy_but_not_the_count() {
    let from = Parts { parts: vec![Ok(b"one\n"), Ok(b"two\n")] };
    assert_eq!(copy_counted(from, Closed), Some(8));
}

#[test]
fn a_read_that_fails_gives_no_count() {
    let from = Parts { parts: vec![Ok(b"one\n"), Err(io::Error::from(io::ErrorKind::Other))] };
    let mut out = Vec::new();
    assert_eq!(copy_counted(from, &mut out), None);
    assert_eq!(out, b"one\n");
}
