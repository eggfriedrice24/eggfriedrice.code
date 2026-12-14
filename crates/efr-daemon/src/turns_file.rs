//! `<runtime root>/turns.tsv`: the turns that run now, for the zsh plugin and `efr`
//! (v0.0.17, D8).
//!
//! A terminal shows the note `another terminal runs a turn here` in its prompt corner
//! and in the status row of its own turn while a turn of another terminal runs in the
//! same project, or outside projects in the same folder. The plugin may start no
//! program for its corner, so efrd writes the running turns in a form that zsh reads
//! with no fork, in the form of `projects.tsv` (`projects_file.rs`): one line for each
//! running turn, `<tty><TAB><conversation id><TAB><place>`, mode 0600, by an atomic
//! rename, written only when its text changed.
//!
//! - `<tty>` is the terminal that sent the turn's prompt (`$TTY`, such as
//!   `/dev/pts/4`), or the terminal of the conversation for a turn that job notices
//!   started. A turn with no terminal, such as a turn of the phone, has `-`; both
//!   readers leave it out, because the words name a terminal.
//! - `<place>` is the root of the turn's project, else the turn's working directory.
//! - A line whose terminal or place holds a tab, a line break or a carriage return is
//!   left out: it cannot be one field of a line.
//!
//! The task follows the committed `turn_started` and the end events of a turn. Four
//! rules keep the file true:
//!
//! - When the broadcast of the commits lags, the task reads the running turns from the
//!   store again, so a lost event never leaves a line behind or out.
//! - efrd writes the file at start, so the file of an efrd that crashed never stays,
//!   and the empty file at shutdown, so an efrd that stopped leaves no lines.
//! - After a write that changed the file, the task wakes the waiting prompt of each
//!   terminal with an empty line (`notices::wake_fifo::send_all`). The plugin then reads
//!   the file again. The write, the read of the notices directory and the sends run on
//!   the blocking pool.
//! - A batch that changes no line writes nothing and wakes no prompt.
//!
//! Cost: the start of a turn reads three rows of the store (the turn, the event that
//! queued it and its conversation) on the reader pool. The end of a turn and every
//! other event read nothing.

use std::collections::BTreeMap;
use std::os::unix::ffi::OsStrExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{ConversationId, Event, EventEnvelope, ProjectId, Scope, TurnId};
use efr_store::conversations::TurnStatus;
use efr_store::{Committed, Readers};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use crate::notices::{NOTICES_DIR, wake_fifo};
use crate::state::State;

/// The file's name in the runtime root.
pub(crate) const FILE: &str = "turns.tsv";

/// The field of a turn with no terminal.
const NO_TTY: &str = "-";

/// Where the file of the runtime root `runtime` is.
pub(crate) fn path(runtime: &Path) -> PathBuf {
    runtime.join(FILE)
}

/// One running turn, as a line of the file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Line {
    /// The terminal of the turn, such as `/dev/pts/4`; `None` for a turn with none.
    pub(crate) tty: Option<String>,
    /// The turn's conversation.
    pub(crate) conversation: ConversationId,
    /// The root of the turn's project, else its working directory.
    pub(crate) place: PathBuf,
}

/// The file's text for `lines`, in their order. A line whose terminal or place holds a
/// tab, a line break or a carriage return is left out.
pub(crate) fn text<'a>(lines: impl IntoIterator<Item = &'a Line>) -> Vec<u8> {
    let breaks = |bytes: &[u8]| bytes.iter().any(|byte| b"\t\n\r".contains(byte));
    let mut text = Vec::new();
    for line in lines {
        let tty = line.tty.as_deref().unwrap_or(NO_TTY).as_bytes();
        let place = line.place.as_os_str().as_bytes();
        if breaks(tty) || breaks(place) {
            continue;
        }
        text.extend_from_slice(tty);
        text.push(b'\t');
        text.extend_from_slice(line.conversation.to_string().as_bytes());
        text.push(b'\t');
        text.extend_from_slice(place);
        text.push(b'\n');
    }
    text
}

/// The root of a registered project, from the engine that runs now.
pub(crate) type Roots = Arc<dyn Fn(&ProjectId) -> Option<PathBuf> + Send + Sync>;

/// What the task reads and writes.
pub(crate) struct Parts {
    /// The store's readers.
    pub(crate) readers: Readers,
    /// The runtime root: the file is there, and the FIFOs of the terminals are in its
    /// notices directory.
    pub(crate) runtime: PathBuf,
    /// The root of each registered project.
    pub(crate) roots: Roots,
}

/// What the store knows of a running turn, before its place is known.
struct Found {
    tty: Option<String>,
    conversation: ConversationId,
    scope: Option<Scope>,
    cwd: Option<PathBuf>,
}

impl Parts {
    /// The parts of `state`.
    fn of(state: &State) -> Self {
        let engine = state.engine.subscribe();
        let roots: Roots = Arc::new(move |id: &ProjectId| {
            engine.borrow().locations().project_root(id).map(Path::to_path_buf)
        });
        Parts { readers: state.readers.clone(), runtime: state.dirs.runtime().to_path_buf(), roots }
    }

    /// The line of `found`: its place is its project's root, else its working
    /// directory; `None` without either.
    fn line(&self, found: Found) -> Option<Line> {
        let root = match &found.scope {
            Some(Scope::Project(id)) => (self.roots)(id),
            _ => None,
        };
        let place = root.or(found.cwd)?;
        Some(Line { tty: found.tty, conversation: found.conversation, place })
    }

    /// The running turns with their lines, from the store: the turn `only`, or every
    /// running turn without it. A turn that the store does not know, that runs no more
    /// or that has no place has no line. `None` when the store cannot be read.
    ///
    /// For each turn it reads the terminal of the prompt that queued it, or of its
    /// conversation for a turn of job notices, and the scope and the working directory
    /// of its conversation, which its `turn_started` set.
    async fn running(&self, only: Option<TurnId>) -> Option<Vec<(TurnId, Line)>> {
        let read = self
            .readers
            .with(move |conn| {
                let turns = match only {
                    Some(id) => efr_store::conversations::turn(conn, id)?.into_iter().collect(),
                    None => efr_store::conversations::unfinished_turns(conn)?,
                };
                let mut running = Vec::new();
                for turn in turns.into_iter().filter(|turn| turn.status == TurnStatus::Running) {
                    let conversation = turn.conversation_id;
                    let Some(summary) = efr_store::conversations::get(conn, conversation)? else {
                        continue;
                    };
                    let tty = if turn.wake {
                        summary.tty
                    } else {
                        let at = turn.queued_seq;
                        let queued =
                            efr_store::events::read_turn_range(conn, conversation, at, at)?;
                        queued.into_iter().find_map(|envelope| match envelope.event {
                            Event::PromptQueued { context, .. } => context?.tty,
                            _ => None,
                        })
                    };
                    let (scope, cwd) = (summary.scope, summary.cwd);
                    running.push((turn.id, Found { tty, conversation, scope, cwd }));
                }
                Ok(running)
            })
            .await;
        match read {
            Ok(running) => Some(
                running
                    .into_iter()
                    .filter_map(|(turn, found)| Some((turn, self.line(found)?)))
                    .collect(),
            ),
            Err(error) => {
                tracing::warn!(error = %error, "the running turns could not be read");
                None
            }
        }
    }
}

/// The running turns as the task knows them, and the text that it wrote last.
#[derive(Default)]
struct Running {
    by_turn: BTreeMap<TurnId, Line>,
    written: Option<Vec<u8>>,
}

impl Running {
    /// Takes in the starts and the ends of the turns of `events`.
    async fn see(&mut self, parts: &Parts, events: &[EventEnvelope]) {
        for envelope in events {
            match &envelope.event {
                Event::TurnStarted { turn_id, .. } => {
                    self.by_turn.extend(parts.running(Some(*turn_id)).await.unwrap_or_default());
                }
                Event::TurnCompleted { turn_id, .. }
                | Event::TurnFailed { turn_id, .. }
                | Event::TurnInterrupted { turn_id, .. }
                | Event::TurnCancelled { turn_id } => {
                    self.by_turn.remove(turn_id);
                }
                _ => {}
            }
        }
    }

    /// Takes in what the broadcast of the commits gave: a batch, or a lag, after which
    /// the store is read again. The end of the broadcast changes nothing.
    async fn take(&mut self, parts: &Parts, received: Result<Committed, RecvError>) {
        match received {
            Ok(batch) => self.see(parts, batch.events()).await,
            Err(RecvError::Lagged(missed)) => {
                tracing::debug!(missed, "the running turns fell behind; they are read again");
                self.reread(parts).await;
            }
            Err(RecvError::Closed) => {}
        }
    }

    /// Reads the running turns from the store again. A store that cannot be read keeps
    /// what the task knew.
    async fn reread(&mut self, parts: &Parts) {
        if let Some(running) = parts.running(None).await {
            self.by_turn = running.into_iter().collect();
        }
    }

    /// Writes the file when its text changed since the last write, and then wakes the
    /// prompts. A failed write is logged and tried again at the next change.
    async fn write(&mut self, parts: &Parts) {
        let text = text(self.by_turn.values());
        if self.written.as_ref() == Some(&text) {
            return;
        }
        let file = path(&parts.runtime);
        let notices = parts.runtime.join(NOTICES_DIR);
        let bytes = text.clone();
        let written = tokio::task::spawn_blocking(move || publish(&file, &notices, &bytes)).await;
        match written {
            Ok(Ok(_)) => self.written = Some(text),
            Ok(Err(error)) => {
                tracing::warn!(error = %error, "the running turns could not be written for the zsh plugin");
            }
            Err(_) => tracing::warn!("writing the running turns panicked"),
        }
    }
}

/// Writes `text` to `file` unless it holds it already, and then wakes the prompt of
/// each terminal whose FIFO is in `notices`. Returns whether it wrote. Blocks.
pub(crate) fn publish(
    file: &Path,
    notices: &Path,
    text: &[u8],
) -> Result<bool, efr_stdx::StdxError> {
    let wrote = crate::projects_file::sync(file, text)?;
    if wrote {
        let woken = wake_fifo::send_all(notices);
        tracing::debug!(woken, "wrote the running turns for the zsh plugin");
    }
    Ok(wrote)
}

/// Keeps the file of `state`'s runtime root true until `stop`, and then writes it
/// empty.
pub(crate) async fn follow(state: Arc<State>, stop: CancellationToken) {
    let committed = state.writer.subscribe();
    follow_with(Parts::of(&state), committed, stop).await;
}

/// [`follow`] with the parts `parts` and the commits of `committed`.
pub(crate) async fn follow_with(
    parts: Parts,
    mut committed: broadcast::Receiver<Committed>,
    stop: CancellationToken,
) {
    let mut running = Running::default();
    // NOTE: read after the subscription, so a turn that starts between the two is in
    // the store or in a batch, never in neither.
    running.reread(&parts).await;
    running.write(&parts).await;
    loop {
        let received = tokio::select! {
            () = stop.cancelled() => break,
            received = committed.recv() => received,
        };
        if matches!(received, Err(RecvError::Closed)) {
            break;
        }
        running.take(&parts, received).await;
        running.write(&parts).await;
    }
    running.by_turn.clear();
    running.write(&parts).await;
}

#[cfg(test)]
mod tests;
