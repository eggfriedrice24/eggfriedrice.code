//! `Ctrl+\` as the user's way to type an input for a command that prints nothing.
//!
//! While a shell call runs silently and reports no wait, `efr` must not read keys: text
//! typed then goes on to the user's shell as typeahead, which the user chose. So the
//! view only says that `Ctrl+\` opens an answer line, and the terminal turns that key into
//! SIGQUIT for `efr`, the foreground job, without `efr` reading anything. The press
//! itself throws that typeahead away: the terminal driver flushes unread input when it
//! turns the key into a signal, as it does for Ctrl+C. Nothing here sets `NOFLSH`,
//! which would have to be put back on every way out of `efr`.
//!
//! The key counts only while a [`Quit::wait`] future lives, which the follow loop keeps
//! while that line is shown and while it reads keys: the key reader turns echo and line
//! mode off, and the default action would end the process with the terminal left so.
//! A press then closes an open answer line, or does nothing. Any other SIGQUIT keeps
//! its default meaning: the process ends as it would without a handler. tokio installs a
//! handler once and never removes it, so the listener task of [`ArmedSignal`], started
//! at the first wait, takes every SIGQUIT and does the default action itself for one
//! that comes while nothing waits.

use std::fmt;

use tokio::signal::unix::SignalKind;

use crate::armed::ArmedSignal;
use crate::context::Stop;

/// Where `Ctrl+\` comes from.
pub(crate) trait Quit: Send + Sync + fmt::Debug {
    /// Resolves at the next `Ctrl+\` while the returned future lives. While no such future
    /// lives, `Ctrl+\` keeps its default meaning.
    fn wait(&self) -> Stop;
}

/// `Ctrl+\` from the terminal, as SIGQUIT.
#[derive(Debug, Clone)]
pub(crate) struct CtrlBackslash(ArmedSignal);

impl CtrlBackslash {
    /// `Ctrl+\` whose SIGQUIT ends the process as usual while nothing waits for it.
    pub(crate) fn new() -> Self {
        CtrlBackslash::with_unarmed(default_action)
    }

    /// `Ctrl+\` that calls `unarmed` for a SIGQUIT while nothing waits for it.
    pub(crate) fn with_unarmed(unarmed: fn()) -> Self {
        CtrlBackslash(ArmedSignal::new(SignalKind::quit(), "SIGQUIT", unarmed))
    }
}

impl Quit for CtrlBackslash {
    fn wait(&self) -> Stop {
        self.0.wait()
    }
}

/// What SIGQUIT does without a handler: the process ends, with a core dump where the
/// system keeps them.
fn default_action() {
    // The process ends here, past the view: the cursor and the tab's progress bar must
    // come back first.
    crate::output::restore_terminal();
    // NOTE: this puts the default disposition back and raises the signal again, so the
    // shell sees `efr` end by SIGQUIT, as it would without the handler.
    if let Err(error) =
        signal_hook::low_level::emulate_default_handler(signal_hook::consts::SIGQUIT)
    {
        tracing::warn!(%error, "SIGQUIT could not take its default action");
    }
}

#[cfg(test)]
mod tests;
