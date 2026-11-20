//! The only module that writes to stdout and stderr. Every other module builds text
//! and hands it here.
//!
//! It writes through `std::io::Write` instead of the print macros, so the print lints
//! need no exception: `println!` panics when the reader of a pipe goes away
//! (`efr history | head`), and a write returns the error, which ends the command
//! quietly instead.
//!
//! Stdout is written without the line buffer of `io::stdout`, which writes a text with
//! a newline in two calls: up to its last newline, then the rest at the flush. A frame
//! of the live zone is one write call, so the terminal gets it whole.
//!
//! While a turn runs, the view hides the cursor and may show a progress bar in the
//! terminal's tab. [`set_restore`] keeps the bytes that undo that, and
//! [`restore_terminal`] writes them on a way out that skips the view: a panic (the hook
//! of [`install_panic_hook`]) or the default action of SIGQUIT.

use std::fmt;
use std::fs::File;
use std::io::{self, Write};
use std::os::fd::{AsFd as _, BorrowedFd};
use std::sync::{Mutex, PoisonError};

use crate::error::CliError;

/// Where `efr` writes: the process's stdout and stderr, or buffers in tests.
pub(crate) struct Output {
    stdout: Box<dyn Write + Send>,
    stderr: Box<dyn Write + Send>,
}

impl fmt::Debug for Output {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Output").finish_non_exhaustive()
    }
}

impl Output {
    /// The process's stdout and stderr.
    pub(crate) fn process() -> Output {
        let stdout = unbuffered(io::stdout().as_fd()).unwrap_or_else(|| Box::new(io::stdout()));
        Output { stdout, stderr: Box::new(io::stderr()) }
    }

    /// Other writers in place of stdout and stderr.
    #[cfg(test)]
    pub(crate) fn from_writers(
        stdout: Box<dyn Write + Send>,
        stderr: Box<dyn Write + Send>,
    ) -> Output {
        Output { stdout, stderr }
    }

    /// Writes `text` to stdout in one call and flushes it, so a frame of the live zone
    /// reaches the terminal at once and whole.
    pub(crate) fn out(&mut self, text: &str) -> Result<(), CliError> {
        if text.is_empty() {
            return Ok(());
        }
        let seen = efr_stdx::mark::marker(text.as_bytes());
        efr_stdx::mark::value("out.begin", seen, text.len() as u64);
        let written = self
            .stdout
            .write_all(text.as_bytes())
            .and_then(|()| self.stdout.flush())
            .map_err(|source| CliError::Output { source });
        efr_stdx::mark::value("out.end", seen, text.len() as u64);
        written
    }

    /// Writes `value` to stdout as pretty JSON and a newline, for `--json`.
    pub(crate) fn json(&mut self, value: &impl serde::Serialize) -> Result<(), CliError> {
        let mut text = serde_json::to_string_pretty(value)
            .map_err(|error| CliError::Output { source: error.into() })?;
        text.push('\n');
        self.out(&text)
    }

    /// Writes `bytes` to stdout in one call and flushes it: for an answer to the zsh
    /// plugin that can hold bytes of no text, such as the keys typed during a read.
    pub(crate) fn out_bytes(&mut self, bytes: &[u8]) -> Result<(), CliError> {
        self.stdout
            .write_all(bytes)
            .and_then(|()| self.stdout.flush())
            .map_err(|source| CliError::Output { source })
    }

    /// Writes `text` to stderr. A failure is dropped: stderr is where failures are
    /// reported, so there is nowhere left to report this one.
    pub(crate) fn err(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let written = self.stderr.write_all(text.as_bytes()).and_then(|()| self.stderr.flush());
        drop(written);
    }
}

/// A writer of `fd` with no buffer, so each `write_all` of a text is one write call (or
/// more only when the terminal takes part of it). It writes to a copy of the file
/// descriptor, which closes on exec; `None` when no copy can be made.
fn unbuffered(fd: BorrowedFd<'_>) -> Option<Box<dyn Write + Send>> {
    let copy = fd.try_clone_to_owned().ok()?;
    Some(Box::new(File::from(copy)))
}

/// What [`restore_terminal`] writes: the bytes that undo what the view did to the
/// terminal, such as `CSI ? 25 h` for a hidden cursor.
static RESTORE: Mutex<String> = Mutex::new(String::new());

/// Keeps `text` as what a sudden way out must write to stdout to leave the terminal as
/// it was; empty when nothing needs to be undone.
pub(crate) fn set_restore(text: &str) {
    let mut restore = RESTORE.lock().unwrap_or_else(PoisonError::into_inner);
    if *restore != text {
        text.clone_into(&mut restore);
    }
}

/// Takes what [`set_restore`] kept, so it is written once.
fn take_restore() -> String {
    std::mem::take(&mut *RESTORE.lock().unwrap_or_else(PoisonError::into_inner))
}

/// Writes what [`set_restore`] kept to stdout, once. A failure is dropped: the process
/// is on its way out.
pub(crate) fn restore_terminal() {
    let text = take_restore();
    if text.is_empty() {
        return;
    }
    let mut stdout = io::stdout();
    drop(stdout.write_all(text.as_bytes()).and_then(|()| stdout.flush()));
}

/// Makes a panic restore the terminal first, then report as before.
pub(crate) fn install_panic_hook() {
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        restore_terminal();
        report(info);
    }));
}

#[cfg(test)]
mod tests;
