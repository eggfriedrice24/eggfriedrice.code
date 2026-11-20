//! Test fixtures: a throwaway tree with a home and a working directory, the context
//! of a call in it, a journal in memory, an output sink that ignores every update, and
//! a fake shell.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use efr_protocol::{ConversationId, InputWait};
use efr_scope::Home;
use efr_shell::{CommandResult, CommandRunner, OutputUpdate, RunProgress, RunRequest, ShellError};
use efr_test_support::TestClock;

use crate::patch::NearLine;
use crate::{CallIds, JournalEntry, ToolContext, ToolError, ToolOutputSink, WriteJournal};

/// The text of the file at `path`.
pub(crate) fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap()
}

/// The near lines of a failed seek, each as its number and text.
pub(crate) fn near(lines: &[(usize, &str)]) -> Vec<NearLine> {
    lines.iter().map(|&(number, text)| NearLine { number, text: text.to_owned() }).collect()
}

/// A journal in memory.
#[derive(Debug, Default)]
pub(crate) struct MemoryJournal {
    entries: Mutex<Vec<JournalEntry>>,
}

impl MemoryJournal {
    /// An empty journal.
    pub(crate) fn new() -> Self {
        MemoryJournal::default()
    }

    /// Every entry so far, oldest first.
    pub(crate) fn entries(&self) -> Vec<JournalEntry> {
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

#[async_trait]
impl WriteJournal for MemoryJournal {
    async fn record(&self, entry: JournalEntry) -> Result<(), ToolError> {
        // A push cannot leave the list half-changed, so a poisoned lock still guards a
        // whole list.
        self.entries.lock().unwrap_or_else(PoisonError::into_inner).push(entry);
        Ok(())
    }
}

/// A [`ToolOutputSink`] that ignores every update.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct NoOutput;

impl ToolOutputSink for NoOutput {
    fn update(&mut self, _tail: &str, _bytes: u64) {}
}

pub(crate) fn ids() -> CallIds {
    CallIds {
        conversation_id: "01920000-0000-7000-8000-000000000001".parse().unwrap(),
        turn_id: "01920000-0000-7000-8000-000000000002".parse().unwrap(),
        call_id: "01920000-0000-7000-8000-000000000003".parse().unwrap(),
    }
}

/// `root/home` and `root/work` in a temporary directory, with symbolic links
/// resolved, so a path built from them is real.
pub(crate) struct Fixture {
    /// Kept for its drop, which removes the tree.
    _dir: tempfile::TempDir,
    root: PathBuf,
    pub(crate) journal: Arc<MemoryJournal>,
}

impl Fixture {
    pub(crate) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(root.join("home")).unwrap();
        std::fs::create_dir(root.join("work")).unwrap();
        Fixture { _dir: dir, root, journal: Arc::new(MemoryJournal::new()) }
    }

    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    pub(crate) fn home(&self) -> PathBuf {
        self.root.join("home")
    }

    pub(crate) fn cwd(&self) -> PathBuf {
        self.root.join("work")
    }

    /// The context of a call whose user sits in `work`.
    pub(crate) fn context(&self) -> ToolContext {
        ToolContext::new(
            ids(),
            self.cwd(),
            self.root.join("scratch"),
            Home::new(self.home()).unwrap(),
            TestClock::new().shared(),
            Arc::clone(&self.journal) as Arc<dyn WriteJournal>,
        )
    }
}

/// A shell that answers every run with the next scripted outcome, reports scripted
/// progress and input waits first, and remembers the requests and what the listener
/// said when it was asked whether someone can answer.
#[derive(Debug, Default)]
pub(crate) struct FakeRunner {
    pub(crate) outcomes: Mutex<Vec<Result<CommandResult, ShellError>>>,
    pub(crate) requests: Mutex<Vec<(ConversationId, RunRequest)>>,
    pub(crate) progress: Vec<OutputUpdate>,
    /// Each wait with whether it looks like a prompt for a secret.
    pub(crate) inputs: Vec<(InputWait, bool)>,
    /// What the listener said, for each hidden wait, when it was asked whether someone
    /// can answer hidden input.
    pub(crate) answerable: Mutex<Vec<bool>>,
    /// What the listener said, at the end of each run, when it was asked whether
    /// someone who can answer follows it.
    pub(crate) followed: Mutex<Vec<bool>>,
    /// A clock that each run moves forward by the duration, as a command that runs
    /// that long would.
    pub(crate) runs_for: Option<(TestClock, Duration)>,
}

impl FakeRunner {
    pub(crate) fn answering(outcome: Result<CommandResult, ShellError>) -> Arc<Self> {
        Arc::new(FakeRunner { outcomes: Mutex::new(vec![outcome]), ..FakeRunner::default() })
    }

    pub(crate) fn with_progress(outcome: CommandResult, progress: Vec<OutputUpdate>) -> Arc<Self> {
        Arc::new(FakeRunner {
            outcomes: Mutex::new(vec![Ok(outcome)]),
            progress,
            ..FakeRunner::default()
        })
    }

    pub(crate) fn with_inputs(outcome: CommandResult, inputs: Vec<(InputWait, bool)>) -> Arc<Self> {
        Arc::new(FakeRunner {
            outcomes: Mutex::new(vec![Ok(outcome)]),
            inputs,
            ..FakeRunner::default()
        })
    }

    pub(crate) fn last_request(&self) -> RunRequest {
        self.requests.lock().unwrap().last().unwrap().1.clone()
    }
}

#[async_trait]
impl CommandRunner for FakeRunner {
    async fn run_command(
        &self,
        conversation: ConversationId,
        request: RunRequest,
        progress: &mut dyn RunProgress,
    ) -> Result<CommandResult, ShellError> {
        self.requests.lock().unwrap().push((conversation, request));
        for update in &self.progress {
            progress.update(update);
        }
        for (wait, looks_secret) in &self.inputs {
            progress.input_changed(*wait, *looks_secret);
            if *wait == InputWait::Hidden {
                let answerable = progress.can_answer_hidden();
                self.answerable.lock().unwrap().push(answerable);
            }
        }
        if let Some((clock, by)) = &self.runs_for {
            clock.advance(*by);
        }
        let followed = progress.can_answer();
        self.followed.lock().unwrap().push(followed);
        self.outcomes.lock().unwrap().remove(0)
    }
}
