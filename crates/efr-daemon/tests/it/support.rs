//! Helpers that more than one module of the test binary needs.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use async_trait::async_trait;
use efr_protocol::{ConversationId, Event, EventEnvelope, Launch};
use efr_provider::{
    Provider, ProviderError, ProviderEvent, ProviderId, ProviderStream, Request, StopReason,
};
use efr_sandbox::SandboxSpec;
use efr_test_daemon::{TestDaemon, events_until};
use efr_test_support::TestDirs;

/// The events of `conversation` from its start up to the first that `stop` accepts.
pub(crate) async fn until(
    daemon: &TestDaemon,
    conversation: ConversationId,
    stop: impl FnMut(&Event) -> bool,
) -> Vec<EventEnvelope> {
    let client = daemon.client().await.unwrap();
    let mut follow = daemon.follow(&client, conversation).await.unwrap();
    events_until(&mut follow, stop).await.unwrap()
}

/// A FIFO `name` below the test's root, which a job reads and the test writes.
pub(crate) fn fifo(dirs: &TestDirs, name: &str) -> PathBuf {
    let path = dirs.root().join(name);
    nix::unistd::mkfifo(&path, nix::sys::stat::Mode::from_bits_truncate(0o600)).unwrap();
    path
}

/// Writes one line to `fifo`, which a job reads; it waits for the reader.
pub(crate) async fn release(fifo: &Path) {
    let fifo = fifo.to_path_buf();
    tokio::task::spawn_blocking(move || std::fs::write(&fifo, b"go\n")).await.unwrap().unwrap();
}

/// The specs that the fake launcher kept in `dir`, one per call or job, in the order
/// of their calls.
pub(crate) fn launcher_specs(dir: &Path) -> Vec<SandboxSpec> {
    let mut specs: Vec<SandboxSpec> = std::fs::read_dir(dir)
        .unwrap()
        .flatten()
        .filter(|entry| entry.file_name().to_string_lossy().starts_with("spec-"))
        .map(|entry| SandboxSpec::from_json(&std::fs::read(entry.path()).unwrap()).unwrap())
        .collect();
    specs.sort_by_key(|spec| spec.call);
    specs
}

/// The launch of each `tool_call_started` of `events`.
pub(crate) fn launches(events: &[EventEnvelope]) -> Vec<Option<Launch>> {
    events
        .iter()
        .filter_map(|envelope| match &envelope.event {
            Event::ToolCallStarted { launch, .. } => Some(launch.clone()),
            _ => None,
        })
        .collect()
}

/// The launch of the job that `events` started.
pub(crate) fn job_launch(events: &[EventEnvelope]) -> Option<Launch> {
    events.iter().find_map(|envelope| match &envelope.event {
        Event::JobStarted { job, .. } => Some(job.launch.clone()),
        _ => None,
    })
}

/// A model that answers every request with `text` at once and ends the turn.
pub(crate) fn fixed_text(text: &'static str) -> Arc<dyn Provider> {
    Arc::new(FixedText { id: ProviderId::new("test").unwrap(), text })
}

/// The model of [`fixed_text`].
#[derive(Debug)]
struct FixedText {
    id: ProviderId,
    text: &'static str,
}

#[async_trait]
impl Provider for FixedText {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    async fn stream(&self, _request: Request) -> Result<ProviderStream, ProviderError> {
        Ok(Box::pin(futures::stream::iter([
            Ok(ProviderEvent::TextDelta { text: self.text.to_owned() }),
            Ok(ProviderEvent::Done { stop_reason: StopReason::EndTurn, provider_raw: None }),
        ])))
    }
}

/// The output of each finished tool call of `events`, with whether it failed.
pub(crate) fn outputs(events: &[EventEnvelope]) -> Vec<(String, bool)> {
    events
        .iter()
        .filter_map(|envelope| match &envelope.event {
            Event::ToolCallCompleted { output, is_error, .. } => Some((output.clone(), *is_error)),
            _ => None,
        })
        .collect()
}

/// Everything every span and event of this process logs, at every level.
pub(crate) fn logs() -> Arc<Mutex<Vec<u8>>> {
    static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();
    Arc::clone(LOGS.get_or_init(|| {
        let logs = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&logs);
        let subscriber = tracing_subscriber::fmt()
            .with_max_level(tracing::Level::TRACE)
            .with_ansi(false)
            .with_writer(move || LogWriter(Arc::clone(&sink)))
            .finish();
        // NOTE: nextest runs each test in a process of its own; under cargo test the
        // second test finds the subscriber already set, which is the same one.
        let _ = tracing::subscriber::set_global_default(subscriber);
        logs
    }))
}

/// What [`logs`] holds so far, as text.
pub(crate) fn logged() -> String {
    String::from_utf8_lossy(&logs().lock().unwrap()).into_owned()
}

/// Every regular file under `root` that holds `needle`. A FIFO, such as the wake FIFO
/// of a terminal's notices, is not read: a read of it waits for a writer.
pub(crate) fn files_holding(root: &Path, needle: &[u8]) -> Vec<String> {
    let mut found = Vec::new();
    let mut dirs = vec![root.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        // A directory or file that went away while the daemon stopped holds nothing.
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_symlink() {
                continue;
            }
            if path.is_dir() {
                dirs.push(path);
            } else if path.is_file()
                && let Ok(bytes) = std::fs::read(&path)
                && bytes.windows(needle.len()).any(|window| window == needle)
            {
                found.push(path.display().to_string());
            }
        }
    }
    found
}

struct LogWriter(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for LogWriter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).write(bytes)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// True when the tests that drive a real zsh may run (`EFR_TEST_ZSH=1`); otherwise
/// `test` says on stderr that it skips.
#[expect(clippy::print_stderr, reason = "a skipped test says why, as atuin's e2e tests do")]
pub(crate) fn zsh_enabled(test: &str) -> bool {
    let on = efr_stdx::env::flag(efr_stdx::env::Var::TestZsh).unwrap_or(false);
    if !on {
        eprintln!("skipping {test}: set EFR_TEST_ZSH=1 to run the tests that drive a real zsh");
    }
    on
}

/// True while a socket of this process listens on TCP port `port` of the host.
///
/// NOTE: the efrd of a test runs in the test's process, so this sees efrd's own
/// listener. A program that takes the port after efrd let it go does not count, so a
/// test that waits for a closed listener never waits on a port that another program
/// reused.
pub(crate) fn listens_here(port: u16) -> bool {
    let own: std::collections::BTreeSet<String> = std::fs::read_dir("/proc/self/fd")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| std::fs::read_link(entry.path()).ok())
        .filter_map(|target| {
            let target = target.to_string_lossy().into_owned();
            Some(target.strip_prefix("socket:[")?.strip_suffix(']')?.to_owned())
        })
        .collect();
    ["/proc/net/tcp", "/proc/net/tcp6"].iter().any(|table| {
        std::fs::read_to_string(table).unwrap_or_default().lines().skip(1).any(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let listens = fields.get(3) == Some(&"0A");
            let on_port = fields
                .get(1)
                .and_then(|local| local.rsplit_once(':'))
                .and_then(|(_, hex)| u16::from_str_radix(hex, 16).ok())
                == Some(port);
            listens && on_port && fields.get(9).is_some_and(|inode| own.contains(*inode))
        })
    })
}
