//! The sandbox service of the `auto` mode: the launcher's copy, the probe and its
//! status, the spec of each call, the plan lock, the turn-end report and the cache
//! layers' collector (efr's auto spec, sections 5, 12 and 15.2).
//!
//! At start efrd copies the installed `efr-sbx` to `$R/bin/efr-sbx` and checks its
//! SHA-256, then runs the probe; the status goes into a `watch` that the conversations
//! read when a prompt arrives and a turn starts, and an `auto` turn runs as `cautious`
//! while it says unavailable. The probe runs again after a reload that changes
//! `[sandbox]` or the projects, after a call whose sandbox could not start, before an
//! `auto` prompt while the last probe failed, and for `admin.sandbox_check`.
//!
//! [`SandboxService::prepare`] turns a call that the check point let through the
//! launcher into its call dir: `$R/sbx/<conversation>/<call>` (0700) with `spec.json`
//! and `nonce` (0600). It takes the plan lock of the call's projects, which the caller
//! holds until the launcher writes `started`. A call with a proxy plan also gets its
//! proxy socket `$CALL/proxy.sock` there, served by efrd's proxy (`proxy.rs`, phase D2).
//! A call with a filtered bus view gets one `xdg-dbus-proxy` for each bus in
//! `$CALL/bus/` (`bus.rs`, phase E); efrd drops a view of a bus that the machine lacks
//! before it writes the spec. A contained foreground call of a conversation with a job
//! whose ports efrd forwards gets a reach plan and its reach socket `$CALL/reach.sock`
//! (`jobs/forward/reach.rs`, v0.0.4 shell items DS34-DS42).

use std::borrow::Cow;
use std::collections::HashMap;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use efr_config::{Settings, WriteProjects};
use efr_conversation::CallContext;
use efr_permissions::{Engine, ExitNeed, WriteBind};
use efr_protocol::{
    BusKind, BusProxyOff, ConversationId, DesktopEnv, DesktopKind, Event, Grant, Launch,
    SandboxPaths, SandboxStatus, Scope,
};
use efr_sandbox::{
    DesktopSocket, JobPlan, NONCE_FILE, NetworkPlan, ProbeReport, SPEC_FILE, SpecLaunch,
    expand_home, nonce_hex, too_wide,
};
use efr_scope::{Git, Home};
use efr_shell::SandboxRun;
use efr_stdx::paths::Dirs;
use efr_stdx::rng::Rng;
use efr_stdx::time::{Clock, Stopwatch};
use efr_store::{Batch, WriterHandle};
use efr_tools::ProbeAsk;
use tokio::sync::{Semaphore, watch};

use crate::DaemonError;
use crate::jobs::forward::Forwards;
use crate::jobs::forward::reach::{self, ReachCall};
use crate::registry::ProjectRegistry;
use crate::trusted_programs::TrustedPrograms;

pub(crate) mod bus;
pub(crate) mod desktop;
mod explain;
pub(crate) mod facts;
pub(crate) mod fs;
pub(crate) mod gc;
pub(crate) mod launcher;
pub(crate) mod links;
pub(crate) mod lock;
pub(crate) mod mounts;
pub(crate) mod peers;
pub(crate) mod plan;
pub(crate) mod probe;
pub(crate) mod projects;
pub(crate) mod proxy;
pub(crate) mod quarantine;
pub(crate) mod report;
pub(crate) mod seams;
pub(crate) mod ssh;
pub(crate) mod units;

pub(crate) use lock::PlanGuard;
pub(crate) use plan::HostFacts;
pub(crate) use seams::Seams;

/// The reason of the status before the first probe.
pub(crate) const NOT_PROBED: &str = "the sandbox probe has not run yet";

/// The bubblewrap that the spec of an exit child job names when the probe found none:
/// the exit child never runs it, and the spec must name an absolute path.
const EXIT_CHILD_BWRAP: &str = "/usr/bin/bwrap";

/// The directory of the probe's fake call below efr's state root.
const PROBE_DIR: &str = "sandbox/probe";

/// The note of a call whose line runs `df` or `findmnt` when efrd could not take the
/// snapshot of the host's mounts (efr's auto spec, 13.7).
pub(crate) const MOUNT_VIEW_FAILED: &str = "the mount view failed; df shows the sandbox's mounts";

/// The file in a conversation's sandbox dir where its hidden shell writes its `PATH`.
const PATH_FILE: &str = "path";

/// The most bytes of a `PATH` that efrd reads from [`PATH_FILE`].
const MAX_PATH_BYTES: usize = 64 * 1024;

/// The bus filter's state as the status holds it: on, and the reason when it is off.
type BusState = (bool, Option<BusProxyOff>);

/// What the service is built from.
pub(crate) struct ServiceParts {
    pub(crate) dirs: Dirs,
    pub(crate) home: Home,
    pub(crate) host: HostFacts,
    /// The installed launcher; `None` when none was found.
    pub(crate) source: Option<PathBuf>,
    pub(crate) seams: Seams,
    /// The project registry that efrd uses.
    pub(crate) registry: ProjectRegistry,
    pub(crate) writer: WriterHandle,
    pub(crate) clock: Arc<dyn Clock>,
    pub(crate) rng: Arc<dyn Rng>,
    pub(crate) git: Git,
    /// The programs that efrd runs itself, with the trusted `xdg-dbus-proxy`.
    pub(crate) programs: Arc<TrustedPrograms>,
}

/// The sandbox service. Cheap to clone; clones share everything.
#[derive(Clone)]
pub(crate) struct SandboxService {
    inner: Arc<Inner>,
}

struct Inner {
    dirs: Dirs,
    home: Home,
    host: HostFacts,
    /// `$R/bin/efr-sbx`.
    copy: PathBuf,
    source: Option<PathBuf>,
    seams: Seams,
    registry: ProjectRegistry,
    status: watch::Sender<SandboxStatus>,
    /// The last probe's report, for `admin.sandbox_check`.
    last: Mutex<Option<ProbeReport>>,
    /// The bus filter's state from the last check that ran with `dbus.proxy` on, which
    /// the status keeps while a later check runs (DV40). `None` before the first one.
    bus_tested: Mutex<Option<BusState>>,
    /// Runs one probe at a time.
    probing: Semaphore,
    locks: lock::PlanLocks,
    turns: report::Turns,
    /// The calls through the launcher that run now, per conversation, so the cache
    /// collector leaves their layers alone.
    running: Mutex<HashMap<ConversationId, usize>>,
    /// The `PATH` that a hidden shell reported last.
    reported_path: Mutex<Option<String>>,
    /// The desktop variables of the terminal of each conversation's last prompt that
    /// sent any, for its desktop grants.
    desktops: Mutex<HashMap<ConversationId, DesktopEnv>>,
    /// True when efrd shares its parent's mount namespace, checked once at start.
    mount_view: bool,
    /// The snapshots of the host's mounts for the lines that run `df` or `findmnt`.
    mounts: mounts::MountView,
    /// The network proxy and the sockets of the calls (phase D2).
    proxy: proxy::ProxyService,
    /// The filtered bus proxies of the calls (phase E).
    bus: bus::BusService,
    /// The reach of each call past its timeout, with its call dir, until its launcher
    /// wrote the result or its dir went (DS42).
    reaches: Mutex<Vec<(PathBuf, ReachCall)>>,
    /// The snapshots of the pinned project git dirs' remotes, per conversation (DP22).
    remotes: facts::remotes::Snapshots,
    writer: WriterHandle,
    clock: Arc<dyn Clock>,
    rng: Arc<dyn Rng>,
    git: Git,
}

impl std::fmt::Debug for SandboxService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SandboxService")
            .field("copy", &self.inner.copy)
            .field("source", &self.inner.source)
            .field("status", &*self.inner.status.borrow())
            .finish_non_exhaustive()
    }
}

/// What [`SandboxService::prepare`] needs besides the call.
pub(crate) struct PrepareInput<'a> {
    pub(crate) settings: &'a Settings,
    pub(crate) engine: &'a Engine,
    /// The paths that the call names: where it starts and the paths of its
    /// `needs.write` (efr's r014 plan, 2.2).
    pub(crate) named_paths: Vec<PathBuf>,
    /// True when the call declares the mount view (`needs.view` with `mounts`): it gets
    /// the snapshot of the host's mounts.
    pub(crate) mount_view: bool,
    /// The forwards of efrd's jobs, for the reach of a contained foreground call
    /// (v0.0.4 shell items, DS34); `None` for a job, or without jobs.
    pub(crate) reach: Option<&'a Forwards>,
    /// What the quiet rule of a probe asks of the launcher; only a contained call that
    /// is no job gets it in its spec.
    pub(crate) probe: ProbeAsk,
}

/// A prepared call: the run for the shell, the plan lock, and what the tool result says.
#[derive(Debug)]
pub(crate) struct Prepared {
    pub(crate) run: SandboxRun,
    /// Held until the launcher writes `started`, or the call ends.
    pub(crate) guard: PlanGuard,
    /// `$CALL/started`.
    pub(crate) started: PathBuf,
    /// The project roots of the call, which the turn-end report reads.
    pub(crate) projects: Vec<PathBuf>,
    /// Notes for the model.
    pub(crate) notes: Vec<String>,
    /// The roots that the surface guard scans.
    pub(crate) guard_roots: Vec<PathBuf>,
    /// The write roots of the spec.
    pub(crate) write_roots: Vec<PathBuf>,
    /// The state dir of a job, `$SBX/jobs/<call>`.
    pub(crate) state_dir: PathBuf,
    /// True for a contained launch, false for the exit child.
    pub(crate) contained: bool,
    /// True for a contained launch in a network namespace of its own.
    pub(crate) own_network: bool,
    /// The proxy socket of a call with a proxy plan, served until the call ends.
    pub(crate) proxy: Option<proxy::ProxyCall>,
    /// The filtered bus proxies of a call with a bus view, until the call ends.
    pub(crate) bus: Option<bus::BusCall>,
    /// The reach socket of a call with a reach plan, served until the call ends (DS42).
    pub(crate) reach: Option<ReachCall>,
    /// The targets of write grants that efrd made for the call, which a call that does
    /// not start removes again ([`Prepared::not_started`]). A call that fails removes
    /// only the files: a directory stays for the next call.
    pub(crate) made: Vec<fs::Made>,
    /// Counts the call as running until it drops; `None` for a job.
    _running: Option<Running>,
}

impl Prepared {
    /// Cleans up after a prepared call that does not start: removes its call dir
    /// ([`remove_call_dir`]) and the targets that efrd made for its write grants
    /// ([`remove_made`]).
    pub(crate) async fn not_started(self) {
        remove_call_dir(self.run.dir.clone()).await;
        remove_made(self.made).await;
    }
}

/// Removes the dir of a sandboxed call that ended. A dir that cannot go stays in efr's
/// runtime root, which the next boot empties.
pub(crate) async fn remove_call_dir(dir: PathBuf) {
    let removed = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir)).await;
    if let Ok(Err(error)) = removed {
        tracing::debug!(error = %error, "a sandboxed call's dir stays");
    }
}

/// What [`SandboxService::prepare_job`] needs besides a call's input.
#[derive(Debug, Clone)]
pub(crate) struct JobInput<'a> {
    pub(crate) plan: JobPlan,
    /// The line, which efrd writes to `$CALL/line`.
    pub(crate) line: &'a str,
    /// The job's environment, the bytes of `$CALL/env`.
    pub(crate) env: &'a [u8],
}

/// The most bytes of one ssh drop-in file that efrd copies.
const MAX_DROP_IN_BYTES: u64 = 64 * 1024;

/// The files of ssh's drop-in dir `dir` that root owns, each with its bytes, sorted by
/// name, at most [`efr_sandbox::MAX_OWNED_COPIES`] (`SandboxSpec::owned_copies`). In the
/// sandbox's user namespace root shows as `nobody`, and ssh refuses an included config
/// file that neither root nor the user owns; the copy, which efrd writes as the user,
/// has the same bytes. A link counts by its target. A file over
/// [`MAX_DROP_IN_BYTES`], one that efrd cannot read, and one that the user owns stay as
/// they are. It blocks.
fn ssh_drop_ins(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    use std::os::unix::fs::MetadataExt as _;
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
        .into_iter()
        .filter_map(|path| {
            let meta = std::fs::metadata(&path).ok()?;
            let root_file = meta.is_file() && meta.uid() == 0 && meta.len() <= MAX_DROP_IN_BYTES;
            root_file.then(|| Some((path.clone(), std::fs::read(&path).ok()?))).flatten()
        })
        .take(efr_sandbox::MAX_OWNED_COPIES)
        .collect()
}

/// The bytes of efrd's copy of ssh's system config `config` for a call with a proxy
/// plan: the bytes of the file, then a block that sends ssh to every host through
/// `<launcher> connect %h %p`, the tunnel of efr's proxy (`SandboxSpec::owned_copies`).
/// The block is last, and ssh takes the first value of an option, so a `ProxyCommand`
/// or a `ProxyJump` of the user's config or of a drop-in file wins. `None` when
/// `config` is no regular file after links, is over [`MAX_DROP_IN_BYTES`] or cannot be
/// read, and when `launcher` holds a character that the block cannot carry as it is.
/// It blocks.
fn ssh_proxy_config(config: &Path, launcher: &Path) -> Option<Vec<u8>> {
    let launcher = launcher.to_str().filter(|launcher| {
        launcher.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte))
    })?;
    let meta = std::fs::metadata(config).ok()?;
    if !meta.is_file() || meta.len() > MAX_DROP_IN_BYTES {
        return None;
    }
    let mut bytes = std::fs::read(config).ok()?;
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(
        format!(
            "\n# efr: in the sandbox, ssh reaches a host only through the proxy of efr.\n\
             Host *\n    ProxyCommand {launcher} connect %h %p\n"
        )
        .as_bytes(),
    );
    Some(bytes)
}

/// True when `path` names a socket that exists, as a bus that a grant can bind.
fn is_socket(path: Option<&Path>) -> bool {
    path.and_then(desktop::lstat).is_some_and(|node| node.kind == desktop::NodeKind::Socket)
}

/// The variables of `names` in the `env` file bytes `env` (NUL-separated `NAME=value`
/// entries) whose value is an absolute path, of a name that does not look like a
/// secret ([`SandboxService::shell_variables`]).
fn path_variables(env: &[u8], names: &[String]) -> Vec<(String, PathBuf)> {
    env.split(|byte| *byte == 0)
        .filter_map(|entry| std::str::from_utf8(entry).ok()?.split_once('='))
        .filter(|(name, _)| names.iter().any(|wanted| wanted == name))
        .filter(|(name, _)| !efr_sandbox::secret_like(name))
        .map(|(name, value)| (name.to_owned(), PathBuf::from(value)))
        .filter(|(_, value)| value.is_absolute())
        .collect()
}

/// The bus views of a call ([`SandboxService::bus_views`]).
struct BusViews {
    /// The launch without the views that efrd cannot serve, and with the keyring as
    /// the filtered session bus.
    launch: Launch,
    /// The buses of the views that stay.
    buses: Vec<BusKind>,
    /// Their upstream sockets.
    upstream: bus::BusUpstream,
    /// The note of each dropped view.
    notes: Vec<String>,
    /// Whether the filter of the session bus also passes the Secret Service.
    keyring: bus::BusKeyring,
}

/// One running call of a conversation, counted until it drops.
#[derive(Debug)]
struct Running {
    service: SandboxService,
    conversation: ConversationId,
}

impl Drop for Running {
    fn drop(&mut self) {
        let mut running = self.service.running();
        if let Some(count) = running.get_mut(&self.conversation) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                running.remove(&self.conversation);
            }
        }
    }
}

impl SandboxService {
    /// The service, with the launcher copied; the status says [`NOT_PROBED`] until the
    /// first [`probe`](Self::probe).
    pub(crate) async fn new(parts: ServiceParts) -> SandboxService {
        let ServiceParts {
            dirs,
            home,
            mut host,
            source,
            seams,
            registry,
            writer,
            clock,
            rng,
            git,
            programs,
        } = parts;
        // NOTE: in a test build both buses come only from the seams (DE14), for a whole
        // bus grant and for the bus filter alike.
        host.system_bus = Some(seams.system_bus());
        host.session_bus = seams.session_bus(host.session_bus.take());
        let source = seams.launcher().map(Path::to_path_buf).or(source);
        let copy = dirs.runtime().join(launcher::BIN_DIR).join(launcher::LAUNCHER);
        if let Some(source) = &source {
            let (from, to) = (source.clone(), copy.clone());
            match tokio::task::spawn_blocking(move || launcher::install(&from, &to)).await {
                Ok(Ok(())) => {
                    tracing::info!(source = %source.display(), copy = %copy.display(), "sandbox launcher copied")
                }
                Ok(Err(error)) => {
                    tracing::warn!(error = %error, "the sandbox launcher could not be copied")
                }
                Err(_) => tracing::warn!("copying the sandbox launcher panicked"),
            }
            host.binaries.push(source.clone());
        }
        let (status, _) = watch::channel(SandboxStatus::unavailable(NOT_PROBED));
        let mount_view =
            tokio::task::spawn_blocking(mounts::same_mount_namespace).await.unwrap_or(false);
        let mounts = mounts::MountView::new(copy.clone(), Arc::clone(&clock));
        let proxy = proxy::ProxyService::new(&seams, Arc::clone(&clock));
        let bus = bus::BusService::new(Arc::clone(&clock), programs, copy.clone());
        SandboxService {
            inner: Arc::new(Inner {
                dirs,
                home,
                host,
                copy,
                source,
                seams,
                registry,
                status,
                last: Mutex::new(None),
                bus_tested: Mutex::new(None),
                probing: Semaphore::new(1),
                locks: lock::PlanLocks::default(),
                turns: report::Turns::default(),
                running: Mutex::new(HashMap::new()),
                reported_path: Mutex::new(None),
                desktops: Mutex::new(HashMap::new()),
                mount_view,
                mounts,
                proxy,
                bus,
                reaches: Mutex::new(Vec::new()),
                remotes: facts::remotes::Snapshots::default(),
                writer,
                clock,
                rng,
                git,
            }),
        }
    }

    /// The status that the conversations read.
    pub(crate) fn status(&self) -> watch::Receiver<SandboxStatus> {
        self.inner.status.subscribe()
    }

    /// The status now.
    pub(crate) fn current(&self) -> SandboxStatus {
        self.inner.status.borrow().clone()
    }

    /// The status now as `efr status` and `efr sandbox check` get it: with
    /// `netview_off` when `settings` turn the network view off, so the client does not
    /// show the view as on while the engine does not use it; with `network_mode` the
    /// proxy when `network.mode = "proxy"` and the self-test passed (DP15); with
    /// `bus_proxy` only when `dbus.proxy` is true and the bus filter's self-test passed,
    /// else the reason in `bus_proxy_off` (DE8); and with the warnings of a proxy that is
    /// off because its self-test failed, of a bus filter that is off while `dbus.proxy`
    /// is true ([`bus::warns`]), and of `sandbox.env_keep` entries that look like
    /// secrets (DP25).
    pub(crate) fn reported(&self, settings: &Settings) -> SandboxStatus {
        let current = self.current();
        let network_mode = if proxy::proxy_on(settings, &current) {
            efr_protocol::NetworkMode::Proxy
        } else {
            efr_protocol::NetworkMode::None
        };
        let mut warnings = current.warnings.clone();
        if proxy::falls_back(settings, &current) {
            warnings.push(proxy::PROXY_FALLBACK.to_owned());
        }
        warnings.extend(proxy::env_keep_warnings(settings));
        warnings.extend(crate::engine::delete_warnings(settings));
        let (bus_proxy, bus_proxy_off) =
            match (settings.dbus.proxy, current.bus_proxy, current.bus_proxy_off) {
                (false, _, _) => (false, Some(BusProxyOff::Config)),
                (true, true, _) => (true, None),
                // NOTE: the status still holds the answer for `dbus.proxy = false`, so
                // the check after the reload that turned it on runs now: the filter
                // keeps the state of its last check, and only a fresh efrd that never
                // checked it says `off` with no reason (DV40).
                (true, false, Some(BusProxyOff::Config)) => {
                    self.bus_tested().unwrap_or((false, None))
                }
                (true, false, off) => (false, off.or(Some(BusProxyOff::SelfTest))),
            };
        if let Some(off) =
            bus_proxy_off.filter(|off| settings.dbus.proxy && bus::warns(settings, *off))
        {
            warnings.push(bus::off_warning(off));
        }
        SandboxStatus {
            netview_off: !settings.network.netview,
            network_mode,
            warnings,
            bus_proxy,
            bus_proxy_off,
            ..current
        }
    }

    /// The network proxy and the sockets of the calls.
    pub(crate) fn proxy(&self) -> &proxy::ProxyService {
        &self.inner.proxy
    }

    /// The filtered bus proxies of the calls.
    pub(crate) fn bus(&self) -> &bus::BusService {
        &self.inner.bus
    }

    /// The git remotes of each of `dirs` for a fact request of `conversation` (DP22):
    /// one read per repository, with [`RemoteFact::project`] for the remotes of a pinned
    /// project git dir that match the conversation's snapshot. The first fact request
    /// of a conversation takes the stamps of the pinned git dirs' config files.
    ///
    /// [`RemoteFact::project`]: efr_permissions::RemoteFact::project
    pub(crate) async fn remote_facts(
        &self,
        conversation: ConversationId,
        dirs: &[PathBuf],
    ) -> Vec<(PathBuf, Vec<efr_permissions::RemoteFact>)> {
        let home = self.inner.home.path().to_path_buf();
        let snapshots = &self.inner.remotes;
        let pinned = if snapshots.has(conversation) && dirs.is_empty() {
            Vec::new()
        } else {
            self.pinned_git_dirs().await
        };
        if !snapshots.has(conversation) {
            let (stamped, home) = (pinned.clone(), home.clone());
            let service = self.clone();
            let begun = tokio::task::spawn_blocking(move || {
                service.inner.remotes.begin(conversation, &stamped, &home);
            })
            .await;
            if begun.is_err() {
                tracing::warn!("the snapshot of the project remotes panicked");
            }
            // NOTE: the URLs of each pinned project now, after the stamps: a change
            // through a file that has no stamp, such as an `[include]` file, must not
            // become the project's own URLs at a later first read (DP22).
            let reads = pinned.iter().map(|(root, _)| async move {
                let entries =
                    facts::remotes::config_entries(&self.inner.git, &self.inner.home, root).await;
                (root, entries)
            });
            for (root, entries) in futures::future::join_all(reads).await {
                if let Some(entries) = entries {
                    let remotes = facts::remotes::remotes(&entries, None, &[]);
                    snapshots.baseline(conversation, root, &remotes);
                }
            }
        }
        let git = &self.inner.git;
        let mut read: Vec<(Option<PathBuf>, Vec<efr_permissions::RemoteFact>)> = Vec::new();
        let mut found = Vec::new();
        for dir in dirs {
            let owned = dir.clone();
            let top = tokio::task::spawn_blocking(move || facts::remotes::work_tree(&owned))
                .await
                .ok()
                .flatten();
            if let Some((_, remotes)) =
                read.iter().find(|(known, _)| top.is_some() && *known == top)
            {
                found.push((dir.clone(), remotes.clone()));
                continue;
            }
            let Some((top, mut remotes)) = facts::remotes::read(git, &self.inner.home, dir).await
            else {
                continue;
            };
            if let Some(top) = &top
                && let Some((root, git_dir)) = pinned.iter().find(|(root, _)| root == top)
            {
                snapshots.mark(conversation, root, git_dir, &home, &mut remotes);
            }
            read.push((top, remotes.clone()));
            found.push((dir.clone(), remotes));
        }
        found
    }

    /// The pinned git dirs of the registered projects, each with its work tree: the top
    /// `.git` dir of a project, or the common dir of its worktree record when the
    /// record still matches.
    async fn pinned_git_dirs(&self) -> Vec<(PathBuf, PathBuf)> {
        let projects = self.projects().await;
        let state = self.inner.dirs.state().to_path_buf();
        tokio::task::spawn_blocking(move || {
            projects
                .into_iter()
                .filter_map(|root| {
                    let dot = root.join(".git");
                    if std::fs::symlink_metadata(&dot).is_ok_and(|meta| meta.is_dir()) {
                        return Some((root, dot));
                    }
                    match projects::check(&state, &root) {
                        efr_sandbox::WorktreeCheck::Matches(record) => {
                            Some((root, record.common_dir))
                        }
                        _ => None,
                    }
                })
                .collect()
        })
        .await
        .unwrap_or_default()
    }

    /// True when efrd's mount namespace is the one of its parent, so the mounts that
    /// efrd reads are the user's: `df` and `findmnt` then run in the sandbox with the
    /// snapshot. When false, they stay `outside` exits.
    pub(crate) fn mount_view(&self) -> bool {
        self.inner.mount_view
    }

    /// The plan locks, which `write_file` takes for its own write.
    pub(crate) fn locks(&self) -> &lock::PlanLocks {
        &self.inner.locks
    }

    /// The turns that the turn-end report follows.
    pub(crate) fn turns(&self) -> &report::Turns {
        &self.inner.turns
    }

    /// The `PATH` where a program word of the next call of `conversation` resolves.
    /// The user's startup files set it, so it is what the conversation's hidden shell
    /// reported last (its integration writes it at each prompt when it changed), else
    /// what any hidden shell reported last, since they all run the same startup files,
    /// else the environment that efrd starts them with.
    pub(crate) fn shell_path(&self, conversation: ConversationId) -> String {
        let file = self
            .inner
            .dirs
            .runtime()
            .join(plan::SHELL_DIR)
            .join(conversation.to_string())
            .join(PATH_FILE);
        let reported = fs::DaemonFs::read(&file, MAX_PATH_BYTES)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map(|text| text.trim_end_matches('\n').to_owned())
            .filter(|path| !path.is_empty());
        // NOTE: the value is replaced whole, so a poisoned lock still holds a usable one.
        let mut last = self.inner.reported_path.lock().unwrap_or_else(PoisonError::into_inner);
        match reported {
            Some(path) => {
                *last = Some(path.clone());
                path
            }
            None => last.clone().unwrap_or_else(|| self.inner.host.path.clone()),
        }
    }

    /// Keeps the desktop variables that a prompt of `conversation` sent with its shell
    /// context, `None` when its terminal has none of them; the desktop grants of its
    /// calls then use efrd's own start environment.
    pub(crate) fn set_desktop(&self, conversation: ConversationId, desktop: Option<&DesktopEnv>) {
        // NOTE: the value is replaced whole, so a poisoned lock still holds usable ones.
        let mut desktops = self.inner.desktops.lock().unwrap_or_else(PoisonError::into_inner);
        match desktop.filter(|env| !env.is_empty()) {
            Some(env) => {
                desktops.insert(conversation, env.clone());
            }
            None => {
                desktops.remove(&conversation);
            }
        }
    }

    /// The control sockets of the desktop grants of `call`, each found and checked now
    /// by [`desktop_socket`](Self::desktop_socket). A grant without a socket that a call
    /// may use refuses the call with
    /// [`SandboxError::NoDesktop`](efr_sandbox::SandboxError::NoDesktop).
    fn desktop_sockets(&self, call: &CallContext) -> Result<Vec<DesktopSocket>, DaemonError> {
        call.launch
            .grants()
            .iter()
            .filter_map(|grant| match grant {
                Grant::Desktop { desktop } => Some(*desktop),
                _ => None,
            })
            .map(|kind| {
                let socket = self
                    .desktop_socket(call.conversation_id, kind)
                    .map_err(|source| DaemonError::SandboxSpec { source })?;
                tracing::debug!(
                    desktop = kind.name(),
                    socket = %socket.path.display(),
                    "a desktop grant binds its socket"
                );
                Ok(socket)
            })
            .collect()
    }

    /// The control socket of the desktop `kind` for a call of `conversation`, found and
    /// checked now for the variables of the terminal of the conversation's last prompt,
    /// else efrd's own, or
    /// [`SandboxError::NoDesktop`](efr_sandbox::SandboxError::NoDesktop). The facts of
    /// a call read it before the review, and the prepare reads it again at the launch.
    pub(crate) fn desktop_socket(
        &self,
        conversation: ConversationId,
        kind: DesktopKind,
    ) -> Result<DesktopSocket, efr_sandbox::SandboxError> {
        let client = self
            .inner
            .desktops
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&conversation)
            .cloned();
        let host = &self.inner.host;
        let env = desktop::chosen(client.as_ref(), &host.desktop);
        let cookie = self.inner.home.path().join(".Xauthority");
        let facts = desktop::Facts {
            user_runtime: &host.user_runtime,
            uid: rustix::process::getuid().as_raw(),
            needs_cookie: desktop::needs_cookie(
                client.as_ref(),
                host.xauthority.is_some(),
                desktop::lstat(&cookie).is_some(),
            ),
        };
        desktop::find(kind, env, &facts, &desktop::lstat)
    }

    /// True when the machine has a session bus that a grant can bind: the fact of the
    /// shells' environment, or in a test build the seam's (DE14), names a socket that
    /// exists. An address of a socket that is gone counts as no bus (r017 A6).
    pub(crate) fn has_session_bus(&self) -> bool {
        is_socket(self.inner.host.session_bus.as_deref())
    }

    /// `$R/sbx/<conversation>`, where the conversation's hidden shell writes its `PATH`,
    /// its `env` and `snapshot.zsh`.
    pub(crate) fn shell_dir(&self, conversation: ConversationId) -> PathBuf {
        self.inner.dirs.runtime().join(plan::SHELL_DIR).join(conversation.to_string())
    }

    /// The variables of gh's config dir in the `env` file that the zsh integration of
    /// the conversation's hidden shell writes at a prompt. Before that shell's first
    /// prompt (the first call of a conversation opens it after the prepare), the newest
    /// `env` file of any hidden shell, since they all run the same startup files and no
    /// hook of the user; `None` when no hidden shell wrote one. A sandboxed call does not
    /// change them: the export filter returns only the names of `sandbox.promote_env`,
    /// never `XDG_*`.
    async fn shell_gh_env(
        &self,
        conversation: ConversationId,
    ) -> Option<std::collections::BTreeMap<String, String>> {
        self.shell_env_file(conversation)
            .await
            .map(|bytes| proxy::tokens::HelperFacts::gh_env(&bytes))
    }

    /// The values of the variables `names` in the conversation's hidden shell, from the
    /// same `env` file as [`shell_gh_env`](Self::shell_gh_env), for a path of `needs`
    /// that starts with one, such as `$SSH_AUTH_SOCK`, which the sandbox removes. Only a
    /// value that is an absolute path, of a name that does not look like a secret: a
    /// token must never become a path that a question, a record or the model shows.
    pub(crate) async fn shell_variables(
        &self,
        conversation: ConversationId,
        names: &[String],
    ) -> Vec<(String, PathBuf)> {
        if names.is_empty() {
            return Vec::new();
        }
        let Some(bytes) = self.shell_env_file(conversation).await else { return Vec::new() };
        path_variables(&bytes, names)
    }

    /// The bytes of the `env` file of the conversation's hidden shell, or before its
    /// first prompt the newest one of any hidden shell ([`shell_gh_env`](Self::shell_gh_env)).
    async fn shell_env_file(&self, conversation: ConversationId) -> Option<Vec<u8>> {
        let own = self.shell_dir(conversation).join(efr_sandbox::ENV_FILE);
        let shells = self.inner.dirs.runtime().join(plan::SHELL_DIR);
        tokio::task::spawn_blocking(move || {
            let read = |file: &Path| {
                fs::DaemonFs::read(file, efr_sandbox::MAX_ENV_BYTES)
                    .ok()
                    .filter(|bytes| !bytes.is_empty())
            };
            read(&own).or_else(|| {
                let newest = std::fs::read_dir(&shells)
                    .ok()?
                    .filter_map(Result::ok)
                    .map(|entry| entry.path().join(efr_sandbox::ENV_FILE))
                    .filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file)))
                    .max_by_key(|(modified, _)| *modified)?;
                read(&newest.1)
            })
        })
        .await
        .ok()
        .flatten()
    }

    /// The launcher's copy, `$R/bin/efr-sbx`, which starts every job.
    pub(crate) fn launcher(&self) -> &Path {
        &self.inner.copy
    }

    /// The machine facts of the hidden shells.
    pub(crate) fn host(&self) -> &HostFacts {
        &self.inner.host
    }

    /// The hardened git runner.
    pub(crate) fn git(&self) -> &Git {
        &self.inner.git
    }

    /// The home directory.
    pub(crate) fn home(&self) -> &Home {
        &self.inner.home
    }

    /// True while a launcher of `conversation` still runs: a call dir with `started`
    /// and no `result.json`, also of a call that answered at its timeout. It reads one
    /// small directory.
    pub(crate) fn launcher_runs(&self, conversation: ConversationId) -> bool {
        let dir = self.inner.dirs.runtime().join(plan::SHELL_DIR).join(conversation.to_string());
        gc::launcher_running(&dir)
    }

    /// efr's own programs that the probe found: efrd, efr and the launcher. Undo never
    /// writes them (plan PB14).
    pub(crate) fn host_binaries(&self) -> Vec<PathBuf> {
        self.inner.host.binaries.clone()
    }

    /// The masks of the machine that every contained call gets besides the engine's
    /// and the user's: a `$XAUTHORITY` and `$HISTFILE` outside their usual place. efrd
    /// never copies or writes them for undo either (plan PB14).
    pub(crate) fn host_masks(&self) -> Vec<PathBuf> {
        let host = &self.inner.host;
        [&host.xauthority, &host.histfile].into_iter().flatten().cloned().collect()
    }

    /// The registered project roots that may be write roots, and the user's extra
    /// roots: the probe checks that no program of the sandbox lies in one.
    async fn write_roots(&self, settings: &Settings) -> Vec<PathBuf> {
        let home = self.inner.home.path();
        let registry = self.inner.registry.current().await;
        let mut roots: Vec<PathBuf> = registry
            .projects()
            .iter()
            .map(|project| project.root().to_path_buf())
            .filter(|root| !too_wide(root, home))
            .collect();
        roots.extend(
            settings
                .sandbox
                .write_roots
                .iter()
                .map(|root| expand_home(root, home))
                .filter(|root| root.is_absolute() && !too_wide(root, home)),
        );
        roots
    }

    /// Runs the probe now with `settings`, keeps its report and sends the new status.
    /// A change to unavailable after an earlier probe is recorded as
    /// `sandbox_unavailable`.
    pub(crate) async fn probe(&self, settings: &Settings) -> ProbeReport {
        // NOTE: the semaphore is never closed, so the acquire cannot fail; without the
        // permit the probe still runs, only not alone.
        let _alone = self.inner.probing.acquire().await.ok();
        let report = self.run_probe(settings).await;
        let status = match self.inner.seams.probe() {
            // NOTE: a seam's status sets the bus filter's state too; no self-test runs.
            Some(status) => status.clone(),
            None => {
                let (bus_proxy, bus_proxy_off) = self.bus_state(settings).await;
                SandboxStatus { bus_proxy, bus_proxy_off, ..report.status() }
            }
        };
        let had_report = self.lock_last().replace(report.clone()).is_some();
        let previous = self.inner.status.send_replace(status.clone());
        if status.available {
            tracing::info!(
                cache_mode = status.cache_mode.as_str(),
                "the auto sandbox is available"
            );
        } else {
            let reason = status.reason.clone().unwrap_or_default();
            tracing::warn!(reason = %reason, "the auto sandbox is unavailable; auto turns run as cautious");
            if had_report && (previous.available || previous.reason != status.reason) {
                let event = Event::SandboxUnavailable { reason };
                if let Err(error) = self.inner.writer.append(Batch::new().global_event(event)).await
                {
                    tracing::warn!(error = %error, "sandbox_unavailable could not be recorded");
                }
            }
        }
        report
    }

    /// Runs the bus filter's self-test alone and sends its state with the status, as
    /// after a reload that turned `dbus.proxy` on (DE8). A seam's status stays.
    pub(crate) async fn bus_check(&self, settings: &Settings) {
        if self.inner.seams.probe().is_some() {
            return;
        }
        // NOTE: the semaphore is never closed, as in `probe`.
        let _alone = self.inner.probing.acquire().await.ok();
        let (bus_proxy, bus_proxy_off) = self.bus_state(settings).await;
        self.inner.status.send_if_modified(|status| {
            let changed = (status.bus_proxy, status.bus_proxy_off) != (bus_proxy, bus_proxy_off);
            status.bus_proxy = bus_proxy;
            status.bus_proxy_off = bus_proxy_off;
            changed
        });
    }

    /// The bus filter's state for `settings` (DE8): off with `config` while
    /// `dbus.proxy` is false, with no self-test; else the self-test's answer in a fresh
    /// dir below `$R/sbx/bus-test`, which [`reported`](Self::reported) keeps for the
    /// next check (DV40).
    async fn bus_state(&self, settings: &Settings) -> BusState {
        if !settings.dbus.proxy {
            return (false, Some(BusProxyOff::Config));
        }
        let state = self.self_test_state(settings).await;
        *self.inner.bus_tested.lock().unwrap_or_else(PoisonError::into_inner) = Some(state);
        state
    }

    /// The state of the last bus check that ran with `dbus.proxy` on.
    fn bus_tested(&self) -> Option<BusState> {
        // NOTE: the state is replaced whole, so a poisoned lock still holds a usable one.
        *self.inner.bus_tested.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The self-test's answer with `dbus.proxy` on.
    async fn self_test_state(&self, settings: &Settings) -> BusState {
        let bus = &self.inner.bus;
        if !bus.has_program() {
            if bus::warns(settings, BusProxyOff::NoProgram) {
                tracing::warn!(
                    "dbus.proxy is true, but xdg-dbus-proxy is not installed as a trusted program; the bus filter is off"
                );
            } else {
                tracing::info!(
                    "xdg-dbus-proxy is not installed as a trusted program; the bus filter is off"
                );
            }
            return (false, Some(BusProxyOff::NoProgram));
        }
        let id = efr_stdx::id::uuid_v7(&*self.inner.clock, &*self.inner.rng);
        let dir = self
            .inner
            .dirs
            .runtime()
            .join(plan::SHELL_DIR)
            .join(bus::SELF_TEST_DIR)
            .join(id.simple().to_string());
        match bus.self_test(&dir).await {
            Ok(()) => {
                tracing::info!(
                    "the bus filter passed its self-test; read-only bus queries run through it"
                );
                (true, None)
            }
            Err(error) => {
                let off = match &error {
                    DaemonError::BusProxy { problem: crate::BusProxyProblem::NoProgram } => {
                        BusProxyOff::NoProgram
                    }
                    DaemonError::BusProxy { problem: crate::BusProxyProblem::OldVersion } => {
                        BusProxyOff::OldVersion
                    }
                    _ => BusProxyOff::SelfTest,
                };
                if bus::warns(settings, off) {
                    tracing::warn!(error = %error, "the bus filter's self-test failed; the bus filter is off");
                } else {
                    tracing::info!(error = %error, "the bus filter is off");
                }
                (false, Some(off))
            }
        }
    }

    async fn run_probe(&self, settings: &Settings) -> ProbeReport {
        let inner = &self.inner;
        let input = probe::ProbeInput {
            enabled: settings.sandbox.enabled,
            source: inner.source.clone(),
            copy: inner.copy.clone(),
            dir: inner.dirs.state().join(PROBE_DIR),
            bwrap: settings.sandbox.bwrap.clone(),
            zsh: inner.host.zsh.clone(),
            home: inner.home.path().to_path_buf(),
            user_runtime: inner.host.user_runtime.clone(),
            cache_mode: settings.sandbox.cache_mode,
            write_roots: self.write_roots(settings).await,
            shell_path: inner.host.path.clone(),
        };
        if let Some(status) = inner.seams.probe() {
            // NOTE: a test that replaced the probe gets its status in the report too,
            // so admin.sandbox_check lists what the fallback reads.
            return ProbeReport {
                bwrap: status.bwrap.clone(),
                bwrap_version: status.bwrap_version.clone(),
                landlock_abi: status.landlock_abi,
                errata: status.errata,
                cache_mode: status.cache_mode,
                warnings: status.warnings.clone(),
                ..ProbeReport::default()
            };
        }
        let copy_matches = match &input.source {
            Some(source) => {
                let (source, copy) = (source.clone(), input.copy.clone());
                tokio::task::spawn_blocking(move || launcher::matches(&source, &copy))
                    .await
                    .unwrap_or(false)
            }
            None => false,
        };
        if let Some(report) = probe::own_checks(&input, copy_matches) {
            return report;
        }
        let report = probe::run_launcher(&input, &inner.clock).await;
        probe::with_own_checks(report, &input)
    }

    /// Runs the probe again in the background, as after a call whose sandbox could not
    /// start.
    pub(crate) fn reprobe(&self, settings: Arc<Settings>) {
        let service = self.clone();
        tokio::spawn(async move {
            service.probe(&settings).await;
        });
    }

    /// Where the sandbox keeps its files, for `admin.status` and `efr paths`.
    pub(crate) async fn paths(&self) -> SandboxPaths {
        let inner = &self.inner;
        let copy = inner.copy.clone();
        let source = inner.source.clone();
        let (exists, matches) = {
            let (copy, source) = (copy.clone(), source.clone());
            tokio::task::spawn_blocking(move || {
                let exists = copy.is_file();
                let matches =
                    source.as_deref().map(|source| exists && launcher::matches(source, &copy));
                (exists, matches)
            })
            .await
            .unwrap_or((false, None))
        };
        SandboxPaths {
            launcher: exists.then_some(copy),
            launcher_source: source,
            launcher_sha256_ok: matches,
            state: inner.dirs.state().join(plan::SANDBOX_DIR),
            runtime: inner.dirs.runtime().join(plan::SHELL_DIR),
        }
    }

    /// Keeps the worktree record of the project at `root`, when its `.git` is a file,
    /// after `efr project add` registered it. A record that cannot be written leaves
    /// the project's git dirs read-only in the sandbox, and costs a warning.
    pub(crate) async fn register_project(&self, root: &Path) {
        let (state, root) = (self.inner.dirs.state().to_path_buf(), root.to_path_buf());
        let written = tokio::task::spawn_blocking(move || projects::register(&state, &root)).await;
        match written {
            Ok(Ok(Some(record))) => {
                tracing::info!(root = %record.root.display(), git_dir = %record.git_dir.display(), "worktree project recorded")
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => {
                tracing::warn!(error = %error, "the worktree record could not be written")
            }
            Err(_) => tracing::warn!("writing the worktree record panicked"),
        }
    }

    /// The registered project roots, of the registry that efrd uses.
    pub(crate) async fn projects(&self) -> Vec<PathBuf> {
        self.inner
            .registry
            .current()
            .await
            .projects()
            .iter()
            .map(|project| project.root().to_path_buf())
            .collect()
    }

    /// Prepares `call` for the launcher: takes the plan lock of its projects, makes
    /// `$SCRATCH/jobs`, writes its call dir with `spec.json` and `nonce`, and makes the
    /// targets of its approved `MakeFile` and `MakeDir` grants last.
    pub(crate) async fn prepare(
        &self,
        call: &CallContext,
        input: &PrepareInput<'_>,
    ) -> Result<Prepared, DaemonError> {
        self.prepare_with(call, input, None).await
    }

    /// Prepares the background job of `call`, as [`prepare`](Self::prepare) does a
    /// call, with its job plan: its call dir is `$R/sbx/<conversation>/jobs/<call>`,
    /// and efrd writes `line` and `env` there itself. A job of a `manual` or `cautious`
    /// turn runs in the exit child, which needs no bubblewrap. The job does not count
    /// as a running call of the conversation: its layers are its own.
    pub(crate) async fn prepare_job(
        &self,
        call: &CallContext,
        input: &PrepareInput<'_>,
        job: JobInput<'_>,
    ) -> Result<Prepared, DaemonError> {
        self.prepare_with(call, input, Some(job)).await
    }

    async fn prepare_with(
        &self,
        call: &CallContext,
        input: &PrepareInput<'_>,
        job: Option<JobInput<'_>>,
    ) -> Result<Prepared, DaemonError> {
        let status = self.current();
        // NOTE: a job outside `auto` runs in the exit child: no bubblewrap, Landlock or
        // seccomp, only the launcher, which the spawn needs.
        let launch = match (&job, &call.launch) {
            (Some(_), Launch::Direct) => Launch::Unsandboxed,
            (_, launch) => launch.clone(),
        };
        let exit_child_job = job.is_some() && launch == Launch::Unsandboxed;
        // NOTE: before the spec is written: a view of a bus that efrd cannot serve goes,
        // so the plan never meets a missing socket (DE8), and the call runs with no bus.
        let BusViews { launch, buses, upstream, notes: bus_notes, keyring } =
            self.bus_views(launch, input.settings).await;
        if !status.available && !exit_child_job {
            return Err(DaemonError::SandboxUnavailable {
                reason: status.reason.clone().unwrap_or_else(|| NOT_PROBED.to_owned()),
            });
        }
        let bwrap = match status.bwrap.clone() {
            Some(bwrap) => bwrap,
            None if exit_child_job => PathBuf::from(EXIT_CHILD_BWRAP),
            None => {
                return Err(DaemonError::SandboxUnavailable {
                    reason: "no bubblewrap was found".to_owned(),
                });
            }
        };
        let desktops = self.desktop_sockets(call)?;
        let projects = self.projects().await;
        let turn_project = match &call.scope {
            Scope::Project(id) => input.engine.locations().project_root(id).map(Path::to_path_buf),
            _ => None,
        };
        let protected_config = {
            let dir = self.inner.dirs.config().to_path_buf();
            tokio::task::spawn_blocking(move || crate::engine::protected_config(&dir))
                .await
                .unwrap_or_default()
        };
        let secrets = input.engine.locations().secret_paths();
        let credentials = input.engine.locations().credential_paths();
        let plan_input = plan::PlanInput {
            conversation: call.conversation_id,
            call: call.call_id,
            launch: &launch,
            turn_project: turn_project.as_deref(),
            projects: &projects,
            named_paths: &input.named_paths,
            scratch: &call.scratch,
            settings: &input.settings.sandbox,
            secrets: &secrets,
            credentials: &credentials,
            protected_config: &protected_config,
            host: &self.inner.host,
            dirs: &self.inner.dirs,
            home: self.inner.home.path(),
            bwrap: &bwrap,
            cache_mode: status.cache_mode,
            launcher: &self.inner.copy,
            desktops: &desktops,
            job: job.as_ref().map(|job| job.plan.clone()),
            egress: input.engine.support().egress,
        };
        let roots: Vec<PathBuf> =
            plan::project_roots(&plan_input).into_iter().map(|root| root.path).collect();
        // NOTE: the snapshot runs beside the plan lock and the plan, so a mount that
        // hangs for its deadline never holds the lock of the call's projects.
        let snapshot = (input.mount_view && self.mount_view() && launch != Launch::Unsandboxed)
            .then(|| {
                let view = self.inner.mounts.clone();
                tokio::spawn(async move { view.snapshot().await })
            });
        let watch = Stopwatch::start();
        let guard = self.inner.locks.lock(&roots).await;
        tracing::debug!(phase = "plan_lock", elapsed_ms = %watch, "phase=plan_lock elapsed_ms={}", watch);
        // NOTE: the plan reads records, links and project dirs: a few small reads, done
        // here under the plan lock.
        let watch = Stopwatch::start();
        let planned = plan::build(&plan_input);
        tracing::debug!(phase = "plan_build", elapsed_ms = %watch, "phase=plan_build elapsed_ms={}", watch);
        let mut spec = planned.spec;
        let drop_ins = if spec.launch == SpecLaunch::Contained {
            // NOTE: only a call with a proxy plan gets efr's ProxyCommand; a call with
            // the whole network reaches each host itself.
            let proxied = matches!(spec.network, NetworkPlan::Proxy { .. });
            let launcher = spec.runtime.inside_launcher();
            tokio::task::spawn_blocking(move || {
                let config = Path::new(efr_sandbox::SSH_CONFIG);
                let mut copies: Vec<(PathBuf, Vec<u8>)> = proxied
                    .then(|| ssh_proxy_config(config, &launcher))
                    .flatten()
                    .map(|bytes| (config.to_path_buf(), bytes))
                    .into_iter()
                    .collect();
                copies.extend(ssh_drop_ins(Path::new(efr_sandbox::SSH_CONFIG_DROP_IN_DIR)));
                copies.truncate(efr_sandbox::MAX_OWNED_COPIES);
                copies
            })
            .await
            .unwrap_or_default()
        } else {
            Vec::new()
        };
        spec.owned_copies = drop_ins.iter().map(|(target, _)| target.clone()).collect();
        // NOTE: only the launcher of a contained foreground call counts its stderr and
        // reads the options of the child shell, and only for a line that ends in a probe,
        // whatever its stages do with their stderr (`ProbeAsk`; the build widened D9 of
        // efr's r016 plan): a job's stderr is its output file, and the exit child runs
        // with the user's full rights anyway.
        if spec.launch == SpecLaunch::Contained && job.is_none() {
            spec.count_stderr = input.probe.count_stderr;
            spec.check_options = input.probe.check_options;
        }
        // NOTE: a contained foreground call of a conversation with a forwarding job
        // reaches the forwarded ports in its own namespace (DS34); a job never does.
        let reach_forwards = input.reach.filter(|_| job.is_none());
        if let Some(forwards) = reach_forwards {
            spec.reach = reach::plan_of(&input.settings.jobs, forwards, &spec);
        }
        let mut notes: Vec<String> = planned.notes.iter().map(|note| (*note).to_owned()).collect();
        notes.extend(bus_notes);
        if spec.launch == SpecLaunch::Contained
            && let Some(note) = self.inner.proxy.fallback_note(input.settings, &status)
        {
            notes.push(note.to_owned());
        }
        let call_dir = spec.runtime.call_dir.clone();
        let mut nonce = [0_u8; 16];
        self.inner.rng.fill_bytes(&mut nonce);
        let bytes = spec.to_json().map_err(|source| DaemonError::SandboxSpec { source })?;
        let mut dirs =
            vec![self.inner.dirs.runtime().join(plan::SHELL_DIR), spec.runtime.shell_dir.clone()];
        if job.is_some() {
            dirs.push(spec.runtime.shell_dir.join(efr_sandbox::JOB_DIR));
        }
        dirs.extend([call_dir.clone(), spec.runtime.sandbox_dir.clone()]);
        if job.is_some() {
            dirs.push(spec.runtime.job_state_dir(call.call_id));
        }
        let mut files: Vec<(Cow<'static, str>, Vec<u8>)> =
            vec![(SPEC_FILE.into(), bytes), (NONCE_FILE.into(), nonce_hex(&nonce).into_bytes())];
        if let Some(job) = &job {
            files.push((efr_sandbox::LINE_FILE.into(), job.line.as_bytes().to_vec()));
            files.push((efr_sandbox::ENV_FILE.into(), job.env.to_vec()));
        }
        if let Some(snapshot) = snapshot {
            let mounts = mount_files(snapshot, &spec, &mut notes).await;
            files.extend(mounts.into_iter().map(|(name, bytes)| (name.into(), bytes)));
        }
        for (index, (_, bytes)) in drop_ins.into_iter().enumerate() {
            files.push((efr_sandbox::owned_copy_file(index).into(), bytes));
        }
        let dir = call_dir.clone();
        let stamp = spec.runtime.sandbox_dir.join(gc::LAST_CALL_FILE);
        let scratch = call.scratch.clone();
        let watch = Stopwatch::start();
        tokio::task::spawn_blocking(move || {
            write_call_dir(&dirs, &dir, &files)?;
            // NOTE: before any command of the call runs, so no command can make the dir
            // of the job outputs or of the attachments first and plant a file or a link
            // there.
            for name in [efr_sandbox::JOB_DIR, efr_sandbox::ATTACH_DIR] {
                crate::owned_dir::make(&scratch, name)
                    .map_err(|source| DaemonError::Io { path: scratch.join(name), source })?;
            }
            // The cache collector counts a conversation's idle days from this file.
            std::fs::write(&stamp, b"").map_err(|source| DaemonError::Io { path: stamp, source })
        })
        .await
        .map_err(|_| DaemonError::TaskPanicked { task: "sandbox call dir" })??;
        tracing::debug!(phase = "call_dir_write", elapsed_ms = %watch, "phase=call_dir_write elapsed_ms={}", watch);
        // NOTE: the reach socket exists before the launcher starts, as the proxy socket
        // below: the plan binds it into the call for the reach helper (DS42).
        let reach = match (&spec.reach, reach_forwards) {
            (Some(plan), Some(forwards)) => {
                self.sweep_reaches().await;
                match reach::bind(&call_dir).await {
                    Ok(listener) => Some(reach::serve(
                        forwards.clone(),
                        Arc::clone(&self.inner.clock),
                        call.conversation_id,
                        call.call_id,
                        listener,
                        &plan.ports,
                    )),
                    Err(error) => {
                        remove_dir(call_dir.clone()).await;
                        return Err(error);
                    }
                }
            }
            _ => None,
        };
        // NOTE: the socket exists before the launcher starts: the plan binds it into
        // the call, and the launcher refuses a proxy plan without it.
        let proxy = match &spec.network {
            NetworkPlan::Proxy { .. } => {
                gc::sweep_proxies(&self.inner.proxy).await;
                // NOTE: at most once a minute, and only when a pacman file changed (DP4);
                // other hosts reach the engine and the proxy through the reload task.
                self.inner.proxy.read_mirrors(false).await;
                let mut policy = call_policy(&spec, input.settings);
                // NOTE: a credential that a file of the call's projects holds would reach
                // its host through the proxy (DP25).
                let mut dirs = roots.clone();
                dirs.push(call.shell_cwd.clone().unwrap_or_else(|| call.cwd.clone()));
                let env = match &job {
                    Some(job) => Some(proxy::tokens::HelperFacts::gh_env(job.env)),
                    None => self.shell_gh_env(call.conversation_id).await,
                };
                let helpers = helper_facts(&spec, env);
                let denied =
                    proxy::tokens::denied(&self.inner.git, &self.inner.home, &dirs, &helpers).await;
                policy.deny = denied.hosts;
                notes.extend(denied.notes);
                let bound = self
                    .inner
                    .proxy
                    .bind(call.conversation_id, &call_dir, policy, job.is_some())
                    .await;
                match bound {
                    Ok(bound) => Some(bound),
                    Err(error) => {
                        remove_dir(call_dir.clone()).await;
                        return Err(error);
                    }
                }
            }
            _ => None,
        };
        // NOTE: the bus sockets exist before the launcher starts, as the proxy socket:
        // the plan binds them, and refuses a filtered bus without its socket. A start
        // failure fails the call; it never runs with the real bus.
        let bus = if buses.is_empty() {
            None
        } else {
            self.inner.bus.sweep().await;
            match self.inner.bus.start_keyring(&call_dir, &buses, &upstream, keyring).await {
                Ok(started) => Some(started),
                Err(error) => {
                    drop(proxy);
                    drop(reach);
                    remove_dir(call_dir.clone()).await;
                    return Err(error);
                }
            }
        };
        // NOTE: last of the steps that can fail, still under the plan lock, so a call
        // that does not start leaves no target that efrd made for it.
        let made = match make_targets(&call.exits).await {
            Ok(made) => made,
            Err(error) => {
                drop((proxy, bus, reach));
                remove_dir(call_dir.clone()).await;
                return Err(error);
            }
        };
        let running = match job {
            Some(_) => None,
            None => {
                self.running()
                    .entry(call.conversation_id)
                    .and_modify(|count| *count += 1)
                    .or_insert(1);
                Some(Running { service: self.clone(), conversation: call.conversation_id })
            }
        };
        let launch = match spec.launch {
            SpecLaunch::Unsandboxed => SpecLaunch::Unsandboxed,
            _ => SpecLaunch::Contained,
        };
        // NOTE: the shell tool names the grants of a failed call and the network mode of
        // a call whose sends found no route; both are the launch's own (r015).
        let run = match launch {
            SpecLaunch::Contained => SandboxRun::new(call_dir.clone(), call.call_id, nonce, launch)
                .with_launch_facts(
                    noted_grants(&spec, input.settings.sandbox.write_projects),
                    proxy.is_some(),
                ),
            _ => SandboxRun::new(call_dir.clone(), call.call_id, nonce, launch),
        };
        Ok(Prepared {
            run,
            guard,
            started: call_dir.join(efr_sandbox::STARTED_FILE),
            projects: roots,
            notes,
            guard_roots: spec.guard_roots.clone(),
            write_roots: spec.write_roots.iter().map(|root| root.path.clone()).collect(),
            state_dir: spec.runtime.job_state_dir(call.call_id),
            contained: spec.launch == SpecLaunch::Contained,
            own_network: spec.launch == SpecLaunch::Contained && spec.own_network(),
            proxy,
            bus,
            reach,
            made,
            _running: running,
        })
    }

    /// Keeps the reach of a call that passed its timeout until `result.json` appears in
    /// `call_dir` or the dir goes ([`gc::sweep_reaches`]), as the proxy socket (DS42).
    pub(crate) fn keep_reach(&self, reach: ReachCall, call_dir: PathBuf) {
        self.reaches().push((call_dir, reach));
    }

    /// Takes the reach of the call past its timeout in `call_dir`, whose command moved
    /// into a job (OQS16): a job gets no reach, so the caller ends it.
    pub(crate) fn take_reach(&self, call_dir: &Path) -> Option<ReachCall> {
        let mut reaches = self.reaches();
        let at = reaches.iter().position(|(dir, _)| dir == call_dir)?;
        Some(reaches.remove(at).1)
    }

    fn reaches(&self) -> std::sync::MutexGuard<'_, Vec<(PathBuf, ReachCall)>> {
        // NOTE: each change is whole, so a poisoned lock still holds a usable list.
        self.inner.reaches.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the reach of each call past its timeout whose `result.json` appeared or
    /// whose call dir went, and returns how many it ended. The gc pass and the prepare
    /// of a call with a reach call it.
    pub(crate) async fn sweep_reaches(&self) -> usize {
        let held: Vec<PathBuf> = self.reaches().iter().map(|(dir, _)| dir.clone()).collect();
        if held.is_empty() {
            return 0;
        }
        let ended = gc::ended_calls(held).await;
        let gone: Vec<(PathBuf, ReachCall)> = {
            let mut reaches = self.reaches();
            let (gone, kept) =
                std::mem::take(&mut *reaches).into_iter().partition(|(dir, _)| ended.contains(dir));
            *reaches = kept;
            gone
        };
        let count = gone.len();
        drop(gone);
        if count > 0 {
            tracing::debug!(count, "the reach of calls that ended after their timeout ended");
        }
        count
    }

    /// `launch` without the bus views that efrd cannot serve, the buses of the views
    /// that stay, their upstream sockets, and the note of each dropped view (DE8): a
    /// system view goes when the system bus is missing or refused, a session view when
    /// the host has no path session bus. The upstream is never in efr's dirs or a write
    /// root (DE7).
    ///
    /// A [`Grant::Keyring`] becomes the call's filtered session bus that also passes
    /// the Secret Service ([`bus::BusKeyring::Open`]), so the spec never holds it. A
    /// grant of the whole session bus serves it already; a machine with no
    /// `xdg-dbus-proxy` or no session bus cannot serve it, and the call runs without it
    /// and with a note.
    async fn bus_views(&self, launch: Launch, settings: &Settings) -> BusViews {
        let grants = launch.grants();
        let mut keyring = grants.contains(&Grant::Keyring)
            && !grants.contains(&Grant::Bus { bus: BusKind::Session });
        let mut notes = Vec::new();
        if keyring && !self.inner.bus.has_program() {
            tracing::info!("the keyring is dropped: efrd has no xdg-dbus-proxy");
            notes.push(bus::NO_KEYRING.to_owned());
            keyring = false;
        }
        let mut wanted: Vec<BusKind> = grants
            .iter()
            .filter_map(|grant| match grant {
                Grant::BusFilter { bus } => Some(*bus),
                _ => None,
            })
            .collect();
        if keyring && !wanted.contains(&BusKind::Session) {
            wanted.push(BusKind::Session);
        }
        let launch = match launch {
            Launch::Contained { grants } => {
                let mut grants: Vec<Grant> =
                    grants.into_iter().filter(|grant| *grant != Grant::Keyring).collect();
                let view = Grant::BusFilter { bus: BusKind::Session };
                if keyring && !grants.contains(&view) {
                    grants.push(view);
                }
                Launch::Contained { grants }
            }
            other => other,
        };
        if wanted.is_empty() {
            return BusViews {
                launch,
                buses: Vec::new(),
                upstream: bus::BusUpstream::default(),
                notes,
                keyring: bus::BusKeyring::Closed,
            };
        }
        let dirs = &self.inner.dirs;
        let mut refused = self.write_roots(settings).await;
        refused.extend(
            [dirs.config(), dirs.data(), dirs.state(), dirs.runtime()].map(Path::to_path_buf),
        );
        let host = &self.inner.host;
        let (system, session) = (host.system_bus.clone(), host.session_bus.clone());
        let upstream = tokio::task::spawn_blocking(move || {
            bus::BusUpstream::check(system.as_deref(), session.as_deref(), &refused)
        })
        .await
        .unwrap_or_default();
        let mut buses = Vec::new();
        for bus in wanted {
            if upstream.path(bus).is_some() {
                buses.push(bus);
            } else {
                tracing::info!(bus = ?bus, "a bus view is dropped: this machine has no such bus that efr accepts");
                let note =
                    if bus == BusKind::System { bus::NO_SYSTEM_BUS } else { bus::NO_SESSION_BUS };
                notes.push(note.to_owned());
            }
        }
        let launch = match launch {
            Launch::Contained { grants } => Launch::Contained {
                grants: grants
                    .into_iter()
                    .filter(|grant| match grant {
                        Grant::BusFilter { bus } => buses.contains(bus),
                        _ => true,
                    })
                    .collect(),
            },
            other => other,
        };
        let keyring = if keyring && buses.contains(&BusKind::Session) {
            bus::BusKeyring::Open
        } else {
            bus::BusKeyring::Closed
        };
        BusViews { launch, buses, upstream, notes, keyring }
    }

    /// Deletes idle cache layers by `settings`, leaving those of a conversation with a
    /// running call, and closes the proxy listeners and the bus filters of calls that
    /// ended after their timeout.
    pub(crate) async fn gc(&self, settings: &Settings) {
        gc::sweep_proxies(&self.inner.proxy).await;
        self.sweep_reaches().await;
        self.inner.bus.sweep().await;
        let root = self.inner.dirs.state().join(plan::SANDBOX_DIR);
        let now = std::time::SystemTime::from(self.inner.clock.now());
        let shells = self.inner.dirs.runtime().join(plan::SHELL_DIR);
        let max_idle = Duration::from_secs(u64::from(settings.sandbox.cache_days) * 24 * 3600);
        let max_bytes = u64::from(settings.sandbox.cache_max_gib) * 1024 * 1024 * 1024;
        let service = self.clone();
        let done = tokio::task::spawn_blocking(move || {
            let busy = |running: &HashMap<ConversationId, usize>, name: &str| {
                running.keys().any(|known| known.to_string() == name)
                    || gc::launcher_running(&shells.join(name))
            };
            let layers = gc::scan(&root, now, &|name| busy(&service.running(), name));
            let mut aside = gc::left_aside(&root);
            for dir in gc::pick(&layers, max_idle, max_bytes) {
                let Some(name) = dir.parent().and_then(Path::file_name) else { continue };
                let name = name.to_string_lossy();
                // NOTE: checked again and moved under the lock that each plan takes to
                // count its call: a call that started since the scan keeps its layers,
                // and one that starts later finds no layers to lose.
                let running = service.running();
                if busy(&running, &name) {
                    continue;
                }
                aside.extend(gc::set_aside(&dir, now));
                drop(running);
            }
            gc::remove(&aside);
        })
        .await;
        if done.is_err() {
            tracing::warn!("the cache layers' collector panicked");
        }
    }

    /// The quarantine of the call `call` of `conversation`, `$SBX/quarantine/<call>`.
    pub(crate) fn quarantine_dir(
        &self,
        conversation: ConversationId,
        call: efr_protocol::CallId,
    ) -> PathBuf {
        self.inner
            .dirs
            .state()
            .join(plan::SANDBOX_DIR)
            .join(conversation.to_string())
            .join("quarantine")
            .join(call.to_string())
    }

    fn running(&self) -> std::sync::MutexGuard<'_, HashMap<ConversationId, usize>> {
        // Counts only; a poisoned lock still holds usable ones.
        self.inner.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn lock_last(&self) -> std::sync::MutexGuard<'_, Option<ProbeReport>> {
        // The report is replaced whole, so a poisoned lock still holds a usable one.
        self.inner.last.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The `mounts` and `mounts.json` of a call from the snapshot that `task` takes, with
/// no sizes below the masks of `spec` ([`mount_masks`]). When the snapshot failed, no
/// file and the note [`MOUNT_VIEW_FAILED`]: the call's `df` then shows the sandbox's
/// mounts.
async fn mount_files(
    task: tokio::task::JoinHandle<Option<Arc<mounts::Taken>>>,
    spec: &efr_sandbox::SandboxSpec,
    notes: &mut Vec<String>,
) -> Vec<(&'static str, Vec<u8>)> {
    match snapshot_files(task, spec).await {
        Some((table, sizes)) => {
            vec![(efr_sandbox::MOUNTS_FILE, table), (efr_sandbox::SIZES_FILE, sizes)]
        }
        None => {
            tracing::warn!(call_id = %spec.call, "the mount view failed; df shows the sandbox's mounts");
            notes.push(MOUNT_VIEW_FAILED.to_owned());
            Vec::new()
        }
    }
}

async fn snapshot_files(
    task: tokio::task::JoinHandle<Option<Arc<mounts::Taken>>>,
    spec: &efr_sandbox::SandboxSpec,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let taken = task.await.ok()??;
    let (masks, below) = mount_masks(spec);
    tokio::task::spawn_blocking(move || {
        // NOTE: the plan masks the real target of a link, and a mount's target is a
        // real path, so each mask counts in both forms.
        let real = |paths: Vec<PathBuf>| -> Vec<PathBuf> {
            let mut all = Vec::with_capacity(paths.len());
            for path in paths {
                if let Ok(target) = std::fs::canonicalize(&path)
                    && target != path
                {
                    all.push(target);
                }
                all.push(path);
            }
            all
        };
        taken.files(&real(masks), &real(below))
    })
    .await
    .ok()?
}

/// The masks of the mount view of a call: its read masks but those that an `Unmask`
/// grant opens, at or below which a mount gets no sizes; and the dirs that the sandbox
/// replaces with its own (the runtime dirs, efr's data and state roots), strictly below
/// which a mount gets none.
fn mount_masks(spec: &efr_sandbox::SandboxSpec) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let unmasked: Vec<&PathBuf> = spec
        .grants
        .iter()
        .filter_map(|grant| match grant {
            Grant::Unmask { path } => Some(path),
            _ => None,
        })
        .collect();
    let masks = spec
        .masks
        .iter()
        .filter(|mask| !unmasked.contains(&&mask.path))
        .map(|mask| mask.path.clone())
        .collect();
    let runtime = &spec.runtime;
    let below = vec![
        runtime.user_runtime.clone(),
        runtime.runtime.clone(),
        runtime.data.clone(),
        runtime.state.clone(),
    ];
    (masks, below)
}

/// The grants of the call of `spec` for the model's note of a failed call and the start
/// answer of a job: its grants, and with `sandbox.write_projects = "named"` a write of
/// each registered project that the call named, so the model knows that it could write
/// there. With `"all"` every project is open for every call, so none is named.
fn noted_grants(spec: &efr_sandbox::SandboxSpec, write_projects: WriteProjects) -> Vec<Grant> {
    let mut grants = spec.grants.clone();
    if write_projects == WriteProjects::Named {
        grants.extend(
            spec.write_roots
                .iter()
                .filter(|root| root.kind == efr_sandbox::WriteRootKind::NamedProject)
                .map(|root| Grant::Write { path: root.path.clone() }),
        );
    }
    grants
}

/// The proxy policy of the call of `spec`, frozen at its bind (DP24): its host grants,
/// and the upload limit of `settings`.
fn call_policy(spec: &efr_sandbox::SandboxSpec, settings: &Settings) -> efr_proxy::CallPolicy {
    let grants = spec
        .grants
        .iter()
        .filter_map(|grant| match grant {
            Grant::Host { host, port } => Some((host.clone(), *port)),
            _ => None,
        })
        .collect();
    efr_proxy::CallPolicy {
        call: spec.call,
        grants,
        deny: Vec::new(),
        max_upload_bytes: settings.network.max_upload_bytes,
    }
}

/// What tells whether the call of `spec` can reach gh's token (v0.0.4, DV15): `env`,
/// the variables of gh's config dir in the hidden shell (`None` when unknown), the
/// environment lists of the spec, its masks but those that a grant opens, and whether
/// it has the whole session bus.
fn helper_facts(
    spec: &efr_sandbox::SandboxSpec,
    env: Option<std::collections::BTreeMap<String, String>>,
) -> proxy::tokens::HelperFacts {
    proxy::tokens::HelperFacts {
        env,
        keep: spec.env.keep.clone(),
        deny: spec.env.deny.clone(),
        masks: mount_masks(spec).0,
        session_bus: spec.grants.contains(&Grant::Bus { bus: BusKind::Session }),
    }
}

/// Removes the call dir `dir` of a call that does not start, off the async workers.
async fn remove_dir(dir: PathBuf) {
    let removed = tokio::task::spawn_blocking(move || std::fs::remove_dir_all(&dir)).await;
    if !matches!(removed, Ok(Ok(()))) {
        tracing::debug!("the call dir of a call that did not start could not be removed");
    }
}

/// Makes the targets that approved write grants bind and that their program would
/// make: an empty file or directory, through its parent with no link on the way. For a
/// path of `needs.write` below a missing directory, it makes the first missing
/// directory ([`WriteBind::MakeFirstDir`]). Returns what it made; when one target
/// fails, it removes the ones that it made before.
async fn make_targets(exits: &[ExitNeed]) -> Result<Vec<fs::Made>, DaemonError> {
    let targets: Vec<(PathBuf, bool)> = exits
        .iter()
        .filter_map(|need| match (&need.bind, &need.target) {
            (Some(WriteBind::MakeFile), Some(target)) => Some((target.clone(), false)),
            (Some(WriteBind::MakeDir), Some(target)) => Some((target.clone(), true)),
            (Some(WriteBind::MakeFirstDir(dir)), _) => Some((dir.clone(), true)),
            _ => None,
        })
        .collect();
    if targets.is_empty() {
        return Ok(Vec::new());
    }
    tokio::task::spawn_blocking(move || {
        let mut made = Vec::new();
        for (target, dir) in &targets {
            match fs::DaemonFs::make(target, *dir) {
                Ok(entry) => made.extend(entry),
                Err(source) => {
                    remove_made_now(&made);
                    return Err(DaemonError::Io { path: target.clone(), source });
                }
            }
        }
        Ok(made)
    })
    .await
    .map_err(|_| DaemonError::TaskPanicked { task: "sandbox grant targets" })?
}

/// Removes each target of `made` that is still empty and as efrd made it
/// ([`fs::DaemonFs::remove_made`]), off the async workers, for a call that failed or
/// did not start (efr's r017 plan, 5.2). Returns the files that it removed.
pub(crate) async fn remove_made(made: Vec<fs::Made>) -> Vec<PathBuf> {
    if made.is_empty() {
        return Vec::new();
    }
    tokio::task::spawn_blocking(move || remove_made_now(&made)).await.unwrap_or_default()
}

/// [`remove_made`], the last target first, so a directory goes after what efrd made in
/// it. It blocks.
fn remove_made_now(made: &[fs::Made]) -> Vec<PathBuf> {
    let mut files = Vec::new();
    for target in made.iter().rev() {
        match fs::DaemonFs::remove_made(target) {
            Ok(true) if !target.dir => files.push(target.path.clone()),
            Ok(_) => {}
            Err(error) => {
                tracing::debug!(%error, path = %target.path.display(), "a target that efrd made for a write grant stays");
            }
        }
    }
    files
}

/// Makes `dirs` (0700, in order) and writes `files` (0600, new files) into `call_dir`:
/// `spec.json` and `nonce`, and for a job `line` and `env`. It blocks.
fn write_call_dir(
    dirs: &[PathBuf],
    call_dir: &Path,
    files: &[(Cow<'static, str>, Vec<u8>)],
) -> Result<(), DaemonError> {
    for dir in dirs {
        efr_stdx::fs::create_private_dir_all(dir)
            .map_err(|source| DaemonError::Io { path: dir.clone(), source })?;
    }
    for (name, bytes) in files {
        let path = call_dir.join(name.as_ref());
        let mut file = efr_stdx::fs::create_private(&path).map_err(|source| DaemonError::Io {
            path: path.clone(),
            source: std::io::Error::other(source),
        })?;
        file.write_all(bytes)
            .and_then(|()| file.sync_all())
            .map_err(|source| DaemonError::Io { path: path.clone(), source })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests;
