//! The project registry as efrd uses it, and the part of the config hold that covers it
//! (full mode, efr's r017 slice 2 plan, D26).
//!
//! A registered project is a write root of `auto`, so `projects.toml` loosens
//! permissions as `config.toml` does. A command of a full turn runs as the user and can
//! add a project to the file. So no part of efrd reads the file itself: the engine,
//! routing, `projects.list`, `projects.tsv`, the sandbox, the scope of a turn, the
//! notices, search and watch all take the registry from [`ProjectRegistry`]. A test
//! checks that no other file of efrd reads the registry file.
//!
//! The registry keeps the registry that runs: the one of the start, or of the last
//! reload that applied the file ([`ProjectRegistry::settle`]). A file that has a root
//! that the running registry does not have loosens: a new project, or a project that
//! moved or got a wider root ([`adds_root`]). A removed project, a new name or a new
//! icon does not. While the config hold keeps a change back, and while full work runs
//! or ran in the last [`FULL_END_GRACE`], a reader of a file that loosens gets the
//! registry that runs. Every other read gives the file as it is, so a hand edit with no
//! full work shows at once, as before.
//!
//! The reload task alone decides what runs (`reload.rs`): a change that adds a root
//! is the entry [`efr_protocol::HELD_PROJECTS`] of the keys that loosen, and the hold
//! keeps it as it keeps a key of `config.toml`. While a change is held, the registry
//! that runs is kept next to the settings in the state dir (`reload/kept.rs`), so a
//! restart keeps the hold.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use async_trait::async_trait;
use efr_conversation::ProjectsSource;
use efr_scope::{Registry, ScopeError};
use efr_stdx::time::Clock;

use crate::DaemonError;
use crate::full::FullTurns;
use crate::reload::watcher::FULL_END_GRACE;

/// The project registry that efrd uses. Cheap to clone; clones share the registry that
/// runs.
#[derive(Clone)]
pub(crate) struct ProjectRegistry {
    inner: Arc<Inner>,
}

struct Inner {
    /// `projects.toml`.
    file: PathBuf,
    /// The full work that runs.
    full: FullTurns,
    clock: Arc<dyn Clock>,
    running: Mutex<Running>,
}

/// What runs, as the last reload left it.
#[derive(Debug)]
struct Running {
    /// The registry of the start, or of the last reload that applied the file.
    registry: Registry,
    /// True while the config hold keeps a change back.
    held: bool,
}

/// The file as a reload reads it, against the registry that runs.
#[derive(Debug)]
pub(crate) struct Change {
    /// The file as it is; a file that cannot be read registers no project.
    pub(crate) file: Registry,
    /// The registry that runs.
    pub(crate) running: Registry,
    /// True when the file has a root that the running registry does not have.
    pub(crate) adds: bool,
}

impl Change {
    /// The registry to run with while the hold keeps a change: the running one when the
    /// file adds a root, else the file.
    pub(crate) fn while_held(self) -> Registry {
        if self.adds { self.running } else { self.file }
    }
}

impl std::fmt::Debug for ProjectRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ProjectRegistry").field("file", &self.inner.file).finish_non_exhaustive()
    }
}

impl ProjectRegistry {
    /// The registry of the file `file` that runs `running`, held when `held`, while
    /// `full` counts the full work on `clock`.
    pub(crate) fn new(
        file: PathBuf,
        running: Registry,
        held: bool,
        full: FullTurns,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let running = Mutex::new(Running { registry: running, held });
        ProjectRegistry { inner: Arc::new(Inner { file, full, clock, running }) }
    }

    /// The registry of the file `file` with no hold and no full work, for a test: every
    /// read gives the file as it is.
    #[cfg(test)]
    pub(crate) fn of_file(file: PathBuf) -> Self {
        let clock = Arc::new(efr_stdx::time::SystemClock);
        ProjectRegistry::new(file, Registry::empty(), false, FullTurns::default(), clock)
    }

    /// The registry file, for the methods that write it and for `projects.list`.
    pub(crate) fn file(&self) -> &Path {
        &self.inner.file
    }

    /// The registry that a reader uses now (see the module doc). It blocks on the file
    /// system; async callers use [`read`](Self::read) or [`current`](Self::current).
    pub(crate) fn read_now(&self) -> Result<Registry, ScopeError> {
        let file = Registry::load(&self.inner.file)?;
        let running = self.lock();
        let holds =
            running.held || self.inner.full.ran_within(FULL_END_GRACE, self.inner.clock.now());
        if holds && adds_root(&running.registry, &file) {
            return Ok(running.registry.clone());
        }
        Ok(file)
    }

    /// [`read_now`](Self::read_now) off the async workers.
    pub(crate) async fn read(&self) -> Result<Registry, DaemonError> {
        let registry = self.clone();
        tokio::task::spawn_blocking(move || registry.read_now())
            .await
            .map_err(|_| DaemonError::TaskPanicked { task: "project registry" })?
            .map_err(|source| DaemonError::Registry { source })
    }

    /// [`read`](Self::read); a registry that cannot be read registers no project and
    /// costs a warning.
    pub(crate) async fn current(&self) -> Registry {
        or_empty(self.read().await)
    }

    /// The registry that runs, which the engine is built from.
    pub(crate) fn running(&self) -> Registry {
        self.lock().registry.clone()
    }

    /// The file as it is, against the registry that runs, for a reload.
    pub(crate) async fn change(&self) -> Change {
        let path = self.inner.file.clone();
        let file = tokio::task::spawn_blocking(move || file_as_it_is(&path))
            .await
            .unwrap_or_else(|_| Registry::empty());
        let running = self.running();
        let adds = adds_root(&running, &file);
        Change { file, running, adds }
    }

    /// Marks `registry` as the one that runs, after a reload installed it; `held` is
    /// true while the config hold keeps a change back.
    pub(crate) fn settle(&self, registry: Registry, held: bool) {
        *self.lock() = Running { registry, held };
    }

    fn lock(&self) -> MutexGuard<'_, Running> {
        // The value is replaced whole, so a poisoned lock still holds a usable one.
        self.inner.running.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[async_trait]
impl ProjectsSource for ProjectRegistry {
    async fn registry(&self) -> Registry {
        self.current().await
    }
}

/// The registry file at `path` as it is, with no hold: for a reload and for the start,
/// which decide what runs. A file that cannot be read registers no project and costs a
/// warning. It blocks on the file system.
pub(crate) fn file_as_it_is(path: &Path) -> Registry {
    or_empty(Registry::load(path).map_err(|source| DaemonError::Registry { source }))
}

/// The registry of `read`, or none with a warning when it failed.
fn or_empty(read: Result<Registry, DaemonError>) -> Registry {
    read.unwrap_or_else(|error| {
        tracing::warn!(error = %error, "the project registry could not be read; no project is registered");
        Registry::empty()
    })
}

/// True when `next` has a root that `running` does not have: it adds a project, or a
/// project moved or got a wider root. A removed project, a new name or a new icon is
/// no new root.
pub(crate) fn adds_root(running: &Registry, next: &Registry) -> bool {
    next.projects()
        .iter()
        .any(|project| !running.projects().iter().any(|known| known.root() == project.root()))
}

#[cfg(test)]
mod tests;
