//! The log lines of a test, as plain text.

use std::sync::{Arc, Mutex};

use tracing::subscriber::DefaultGuard;

/// The lines of the log of a test, as plain text.
#[derive(Debug, Clone, Default)]
pub(crate) struct LogText(Arc<Mutex<Vec<u8>>>);

impl LogText {
    /// A log up to `level` for the test's thread, and the guard that keeps it.
    pub(crate) fn at(level: tracing::Level) -> (LogText, DefaultGuard) {
        let log = LogText::default();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(log.clone())
            .with_ansi(false)
            .with_max_level(level)
            .finish();
        // NOTE: the test's runtime has one thread, so the actor's task logs here too.
        (log, tracing::subscriber::set_default(subscriber))
    }

    /// Everything that the log holds.
    pub(crate) fn text(&self) -> String {
        String::from_utf8(self.0.lock().unwrap().clone()).unwrap()
    }

    /// The lines that contain `needle`.
    pub(crate) fn lines(&self, needle: &str) -> Vec<String> {
        self.text().lines().filter(|line| line.contains(needle)).map(str::to_owned).collect()
    }
}

impl std::io::Write for LogText {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl<'a> tracing_subscriber::fmt::MakeWriter<'a> for LogText {
    type Writer = LogText;

    fn make_writer(&'a self) -> LogText {
        self.clone()
    }
}
