//! A signal that a wait takes while one lives, and that takes its default action while
//! none does.
//!
//! tokio installs a signal handler once and never removes it. So the listener task,
//! started at the first wait, takes every signal of its kind from then on: it wakes the
//! waits that live, and does the default action itself for a signal that comes while
//! nothing waits. Before the first wait the signal keeps the default action of the
//! system. `Ctrl+\` (`quit.rs`) and Ctrl+Z (`context.rs`) use it.

use std::fmt;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Once};

use tokio::signal::unix::{SignalKind, signal};
use tokio::sync::watch;

use crate::context::Stop;

/// A signal that each live [`wait`](ArmedSignal::wait) takes.
#[derive(Debug, Clone)]
pub(crate) struct ArmedSignal {
    state: Arc<State>,
}

struct State {
    /// The signal.
    kind: SignalKind,
    /// Its name in the log.
    name: &'static str,
    /// How many waits live.
    armed: AtomicUsize,
    /// Counts the signals that came while a wait lived.
    presses: watch::Sender<u64>,
    /// Starts the listener once.
    listening: Once,
    /// What the signal does while nothing waits: the default action, or a test's
    /// stand-in.
    unarmed: fn(),
}

impl fmt::Debug for State {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("State")
            .field("name", &self.name)
            .field("armed", &self.armed.load(Ordering::Relaxed))
            .field("presses", &*self.presses.borrow())
            .finish_non_exhaustive()
    }
}

impl ArmedSignal {
    /// The signal `kind`, named `name` in the log, which calls `unarmed` when it comes
    /// while nothing waits for it.
    pub(crate) fn new(kind: SignalKind, name: &'static str, unarmed: fn()) -> ArmedSignal {
        let (presses, _) = watch::channel(0);
        ArmedSignal {
            state: Arc::new(State {
                kind,
                name,
                armed: AtomicUsize::new(0),
                presses,
                listening: Once::new(),
                unarmed,
            }),
        }
    }

    /// Resolves at the next signal that comes while the returned future lives. The wait
    /// counts from now, not from its first poll, and the first wait installs the
    /// handler.
    pub(crate) fn wait(&self) -> Stop {
        // Subscribed before the count goes up, so only a signal from now on counts.
        let mut presses = self.state.presses.subscribe();
        let armed = Armed::new(Arc::clone(&self.state));
        listen(&self.state);
        Box::pin(async move {
            let _armed = armed;
            if presses.changed().await.is_err() {
                // The sender lives in the state, which this future holds.
                std::future::pending::<()>().await;
            }
        })
    }
}

/// One live wait, counted while it lives.
struct Armed(Arc<State>);

impl Armed {
    fn new(state: Arc<State>) -> Self {
        state.armed.fetch_add(1, Ordering::AcqRel);
        Armed(state)
    }
}

impl Drop for Armed {
    fn drop(&mut self) {
        self.0.armed.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Starts the task that takes every signal of the state's kind, once per state. When
/// the handler cannot be installed, nothing waits for the signal, and it keeps its
/// default action anyway.
fn listen(state: &Arc<State>) {
    state.listening.call_once(|| match signal(state.kind) {
        Ok(mut signals) => {
            let state = Arc::clone(state);
            tokio::spawn(async move {
                while signals.recv().await.is_some() {
                    if state.armed.load(Ordering::Acquire) > 0 {
                        state.presses.send_modify(|count| *count = count.wrapping_add(1));
                    } else {
                        (state.unarmed)();
                    }
                }
            });
        }
        Err(error) => {
            tracing::debug!(%error, signal = state.name, "a signal handler could not be installed");
        }
    });
}
