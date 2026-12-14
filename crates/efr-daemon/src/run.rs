//! Starting, serving and stopping the daemon, in the order ARCHITECTURE.md gives.
//!
//! [`start`] takes the lock, opens and migrates the database (with the backup copy),
//! reconciles what the last daemon left in flight, builds the providers, the tools,
//! the shells and the conversations, opens the socket and writes `daemon.json`.
//! [`Daemon::serve`] answers clients until the shutdown token is cancelled, then drains:
//! connections, background tasks, conversation actors, shells, recordings, the store,
//! and last the lock. [`run`] does both and tells systemd when the daemon is ready.
//!
//! Everything from the outside world arrives in [`Deps`], so an in-process daemon (the
//! `TestDaemon` of `efr-test-daemon`) runs the same code on temporary directories with
//! a manual clock, a seeded generator, its own PTY holder, screens and provider.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use efr_config::{RecordingSettings, Settings};
use efr_conversation::{
    ConversationDeps, ExitJudge, GitScopeResolver, HostInfo, PresenceReader, ProviderRouter,
    draft_channel,
};
use efr_credentials::{FileStore, SecretStore};
use efr_holder::PtyHolder;
use efr_http::{HttpClient, HttpConfig};
use efr_protocol::{DaemonId, DaemonRoots, Mode, PROTOCOL_VERSION, RootDir, RootSource};
use efr_scope::{Git, Home, Registry};
use efr_shell::ScreenFactory;
use efr_snapshot::{DEFAULT_SNAPSHOT_TIMEOUT, SNAPSHOTS_DIR, SnapshotParts, Snapshots};
use efr_stdx::env::Var;
use efr_stdx::paths::{Dirs, RootSource as StdxRootSource, RootSources};
use efr_stdx::rng::{Rng, SystemRng};
use efr_stdx::time::{Clock, SystemClock};
use efr_store::recording::{Recordings, Retention};
use efr_store::{Readers, Store, StoreConfig, WriterHandle};
use efr_transport::UnixListener;
use jiff::tz::TimeZone;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

use crate::connections::Connections;
use crate::conversations::{self, Conversations};
use crate::discovery::{self, DaemonInfo};
use crate::engine::{EngineParts, Probed};
use crate::full::FullTurns;
use crate::heap_trim::{self, GlibcTrimmer, HeapTrimParts};
use crate::jobs::{JobParts, JobTable, SpawnEnv};
use crate::judge::ClassifierJudge;
use crate::lock::DaemonLock;
use crate::methods::Methods;
use crate::methods::SearchRowHook;
use crate::pairing::Pairings;
use crate::presence::PresenceTable;
use crate::proc_view::{ProcView, SystemProcView};
use crate::providers::{ProviderFactory, ProviderParts, Providers};
use crate::ptys::Ptys;
use crate::registry::ProjectRegistry;
use crate::reload::{self, Reloads};
use crate::remote::Remote;
use crate::repo_hint::RepoHints;
use crate::sandbox::{self, HostFacts, SandboxService, Seams, ServiceParts, launcher};
use crate::search_index::{self, SearchIndexStatus};
use crate::settings::LiveSettings;
use crate::shells::{self, ShellNotices, ShellParts, StoreRecording};
use crate::state::{SCRATCH_DIR, State};
use crate::telemetry::LogFilter;
use crate::tools::{self, CallSnapshots, DaemonToolbox, SettingsTool};
use crate::trusted_programs::TrustedPrograms;
use crate::{DaemonError, backups, gc, home, notices, reconcile, screens, signals};

/// The recordings directory under the data directory.
const RECORDINGS_DIR: &str = "recordings";

/// How long the drain waits for the database to close.
const CLOSE_GRACE: Duration = Duration::from_secs(10);

/// How often the cache layers' collector of the sandbox looks.
const SANDBOX_GC_INTERVAL: Duration = Duration::from_secs(3600);

/// How often the snapshot collector looks.
const SNAPSHOT_GC_INTERVAL: Duration = Duration::from_secs(3600);

/// How often the recording collector looks.
const RECORDING_GC_INTERVAL: Duration = Duration::from_secs(3600);

/// What the daemon takes from the outside world.
#[non_exhaustive]
pub struct Deps {
    /// The four efr roots.
    pub dirs: Dirs,
    /// The user's home directory.
    pub home: PathBuf,
    /// Time.
    pub clock: Arc<dyn Clock>,
    /// Randomness.
    pub rng: Arc<dyn Rng>,
    /// The environment the hidden shells inherit (efr-shell removes the daemon's own).
    pub shell_env: BTreeMap<String, String>,
    /// The PTY holder; `None` uses the build's own.
    pub holder: Option<Arc<dyn PtyHolder>>,
    /// The screen factory and the backend name `admin.status` reports; `None` follows
    /// the config.
    pub screens: Option<(Arc<dyn ScreenFactory>, String)>,
    /// Builds the conversations' provider; `None` uses the stored credentials.
    pub providers: Option<Arc<dyn ProviderFactory>>,
    /// The authorization server of the subscription login and its token refresh;
    /// `None` is `https://auth.openai.com`. Tests point it at a local server.
    pub oauth_issuer: Option<String>,
    /// The machine facts of the preamble; `None` reads them from the system.
    pub host: Option<HostInfo>,
    /// The time zone of scratch directory names; `None` uses the system's.
    pub time_zone: Option<TimeZone>,
    /// Keep the database in memory instead of `efr.sqlite`.
    pub in_memory_store: bool,
    /// Run git for scope derivation without the system and global git configuration.
    pub isolated_git: bool,
    /// Where each root in `dirs` came from, for `admin.status`.
    pub root_sources: RootSources,
    /// The running log filter, which a config reload replaces; `None` leaves the logs
    /// to whoever set up tracing.
    pub log: Option<LogFilter>,
    /// Reload when `config.toml` changes on disk.
    pub watch_config: bool,
    /// Reload at each SIGHUP, which `systemctl --user reload efrd` sends.
    pub reload_on_hangup: bool,
    /// The test seams of the sandbox; empty unless the feature `test-sandbox-fake`
    /// sets them.
    pub(crate) seams: Seams,
    /// efrd's own `PATH`, where it finds `crontab` and `loginctl` for the state copies
    /// of cron and linger (`trusted_programs.rs`); `None` finds none, so those copies
    /// are off. Only [`Deps::from_process`] sets it, so a test daemon never runs a real
    /// one.
    pub(crate) programs_path: Option<std::ffi::OsString>,
    /// efrd's own cgroup when the systemd user unit runs it, for the peer check of
    /// `sandbox/peers.rs`; `None` turns that rule off. Only [`Deps::from_process`] sets
    /// it, so a test daemon never applies it.
    pub(crate) unit_cgroup: Option<String>,
    /// True when efrd may hold each background job in a cgroup of its own below its
    /// delegated cgroup (ADR 0021), which moves efrd itself into `<unit>/daemon` at
    /// start. Only [`Deps::from_process`] sets it, and only under the systemd unit
    /// (`unit_cgroup`), so a test daemon and a hand-started efrd never move.
    pub(crate) job_cgroups: bool,
    /// What routing reads about processes and terminals; `None` reads `/proc`.
    pub(crate) procs: Option<Arc<dyn ProcView>>,
    /// A test's hook in the row loop of each search; `None` has none.
    pub(crate) search_hook: Option<SearchRowHook>,
    /// True when efrd writes the streams of its model calls to private files below the
    /// state root (`EFR_RECORD_STREAMS`, `stream_record.rs`). Only
    /// [`Deps::from_process`] reads the variable; off otherwise.
    pub(crate) record_streams: bool,
    /// The base URL of the Expo push service in place of `https://exp.host`
    /// (`EFR_EXPO_PUSH_URL`), for a test's fake server. Only [`Deps::from_process`]
    /// reads the variable; `None` otherwise.
    pub(crate) expo_push_url: Option<String>,
}

impl fmt::Debug for Deps {
    // The shell environment can hold tokens, so only its names are shown.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Deps")
            .field("dirs", &self.dirs)
            .field("home", &self.home)
            .field("shell_env", &self.shell_env.keys().collect::<Vec<_>>())
            .field("holder", &self.holder.is_some())
            .field("screens", &self.screens.as_ref().map(|(_, name)| name))
            .field("providers", &self.providers.is_some())
            .field("oauth_issuer", &self.oauth_issuer)
            .field("host", &self.host)
            .field("in_memory_store", &self.in_memory_store)
            .field("isolated_git", &self.isolated_git)
            .field("root_sources", &self.root_sources)
            .field("log", &self.log.is_some())
            .field("watch_config", &self.watch_config)
            .field("reload_on_hangup", &self.reload_on_hangup)
            .field("seams", &self.seams)
            .field("programs_path", &self.programs_path)
            .field("unit_cgroup", &self.unit_cgroup)
            .field("job_cgroups", &self.job_cgroups)
            .field("procs", &self.procs)
            .field("search_hook", &self.search_hook)
            .field("record_streams", &self.record_streams)
            .field("expo_push_url", &self.expo_push_url)
            .finish_non_exhaustive()
    }
}

impl Deps {
    /// Dependencies on `dirs` and `home` with `clock` and `rng`, an empty shell
    /// environment, and the build's own holder, screens and providers. The roots count
    /// as named by their own variables, and nothing watches the config file or SIGHUP.
    pub fn new(
        dirs: Dirs,
        home: impl Into<PathBuf>,
        clock: Arc<dyn Clock>,
        rng: Arc<dyn Rng>,
    ) -> Self {
        Deps {
            dirs,
            home: home.into(),
            clock,
            rng,
            shell_env: BTreeMap::new(),
            holder: None,
            screens: None,
            providers: None,
            oauth_issuer: None,
            host: None,
            time_zone: None,
            in_memory_store: false,
            isolated_git: false,
            root_sources: RootSources::all(StdxRootSource::Variable(Var::DataDir)),
            log: None,
            watch_config: false,
            reload_on_hangup: false,
            seams: Seams::default(),
            programs_path: None,
            unit_cgroup: None,
            job_cgroups: false,
            procs: None,
            search_hook: None,
            record_streams: false,
            expo_push_url: None,
        }
    }

    /// The process's own: the XDG and `EFR_*` roots, `HOME`, the system clock, an
    /// OS-seeded generator and the process environment for the shells. The config
    /// reloads when the file changes and at each SIGHUP.
    pub fn from_process() -> Result<Self, DaemonError> {
        let (dirs, root_sources) =
            Dirs::resolve_with_sources().map_err(|source| DaemonError::Paths { source })?;
        // NOTE: HOME is a POSIX convention, not an efr setting, so it is read here and
        // not through efr_stdx::env::Var.
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute())
            .ok_or(DaemonError::HomeUnknown)?;
        let rng = SystemRng::new().map_err(|source| DaemonError::Random { source })?;
        let shell_env = std::env::vars_os()
            .filter_map(|(name, value)| Some((name.into_string().ok()?, value.into_string().ok()?)))
            .collect();
        let mut deps = Deps::new(dirs, home, Arc::new(SystemClock), Arc::new(rng));
        // NOTE: efrd's own PATH, never the hidden shell's (plan PB20).
        deps.programs_path = std::env::var_os("PATH");
        deps.unit_cgroup = sandbox::peers::unit_cgroup();
        // NOTE: efrd moves itself only below its own unit `efrd.service`, never below a
        // terminal's scope that happens to be delegated (ADR 0021).
        deps.job_cgroups = deps.unit_cgroup.is_some();
        Ok(deps
            .with_shell_env(shell_env)
            .with_root_sources(root_sources)
            .with_config_watch()
            .with_reload_on_hangup())
    }

    /// Reads `EFR_RECORD_STREAMS`, `EFR_EXPO_PUSH_URL` and, in a build with the test
    /// seams, the test hosts of the smoke from the process once. Their warnings must
    /// reach the log, so `main` calls it after the telemetry starts.
    #[must_use]
    pub fn with_process_flags(mut self) -> Self {
        self.seams = self.seams.with_process_env();
        self.record_streams = match efr_stdx::env::flag(Var::RecordStreams) {
            Ok(on) => on,
            Err(error) => {
                tracing::warn!(error = %error, "EFR_RECORD_STREAMS is not a flag; no stream is recorded");
                false
            }
        };
        self.expo_push_url = match efr_stdx::env::var(Var::ExpoPushUrl) {
            Ok(url) => url,
            Err(error) => {
                tracing::warn!(error = %error, "EFR_EXPO_PUSH_URL is not text; pushes go to exp.host");
                None
            }
        };
        if let Some(url) = &self.expo_push_url {
            tracing::warn!(url = %url, "EFR_EXPO_PUSH_URL is set: pushes go to this server, not to exp.host");
        }
        self
    }

    /// Says where each root came from.
    #[must_use]
    pub fn with_root_sources(mut self, sources: RootSources) -> Self {
        self.root_sources = sources;
        self
    }

    /// Replaces `filter` at each config reload that changes `log`.
    #[must_use]
    pub fn with_log_filter(mut self, filter: LogFilter) -> Self {
        self.log = Some(filter);
        self
    }

    /// Reloads the config when `config.toml` changes on disk.
    #[must_use]
    pub fn with_config_watch(mut self) -> Self {
        self.watch_config = true;
        self
    }

    /// Reloads the config at each SIGHUP.
    #[must_use]
    pub fn with_reload_on_hangup(mut self) -> Self {
        self.reload_on_hangup = true;
        self
    }

    /// Sets the hidden shells' environment.
    #[must_use]
    pub fn with_shell_env(mut self, env: BTreeMap<String, String>) -> Self {
        self.shell_env = env;
        self
    }

    /// Uses `holder` for the hidden shells' PTYs.
    #[must_use]
    pub fn with_holder(mut self, holder: Arc<dyn PtyHolder>) -> Self {
        self.holder = Some(holder);
        self
    }

    /// Uses `factory` for the shells' screens, reported as `backend`.
    #[must_use]
    pub fn with_screens(
        mut self,
        factory: Arc<dyn ScreenFactory>,
        backend: impl Into<String>,
    ) -> Self {
        self.screens = Some((factory, backend.into()));
        self
    }

    /// Uses `factory` for the conversations' provider.
    #[must_use]
    pub fn with_providers(mut self, factory: Arc<dyn ProviderFactory>) -> Self {
        self.providers = Some(factory);
        self
    }

    /// Uses `issuer` as the authorization server of the subscription login and its
    /// token refresh.
    #[must_use]
    pub fn with_oauth_issuer(mut self, issuer: impl Into<String>) -> Self {
        self.oauth_issuer = Some(issuer.into());
        self
    }

    /// Uses `host` as the machine facts.
    #[must_use]
    pub fn with_host(mut self, host: HostInfo) -> Self {
        self.host = Some(host);
        self
    }

    /// Uses `time_zone` for scratch directory names.
    #[must_use]
    pub fn with_time_zone(mut self, time_zone: TimeZone) -> Self {
        self.time_zone = Some(time_zone);
        self
    }

    /// Keeps the database in memory.
    #[must_use]
    pub fn with_in_memory_store(mut self) -> Self {
        self.in_memory_store = true;
        self
    }

    /// Runs git without the machine's and the user's git configuration, as a test
    /// daemon must.
    #[must_use]
    pub fn with_isolated_git(mut self) -> Self {
        self.isolated_git = true;
        self
    }

    /// Reads whether a shell runs and which terminal a peer runs on through `procs`,
    /// in place of `/proc`, as a routing test does.
    #[must_use]
    pub fn with_proc_view(mut self, procs: Arc<dyn ProcView>) -> Self {
        self.procs = Some(procs);
        self
    }

    /// Runs `hook` in the row loop of each search, so a test can hold a search while
    /// it moves the clock.
    #[must_use]
    pub fn with_search_hook(mut self, hook: SearchRowHook) -> Self {
        self.search_hook = Some(hook);
        self
    }

    /// Sends the pushes to the Expo push service at `url` in place of
    /// `https://exp.host`, as `EFR_EXPO_PUSH_URL` does: a test's fake server.
    #[must_use]
    pub fn with_expo_push_url(mut self, url: impl Into<String>) -> Self {
        self.expo_push_url = Some(url.into());
        self
    }
}

/// A started daemon: the socket is open and `daemon.json` written; nothing is served
/// until [`Daemon::serve`].
#[derive(Debug)]
pub struct Daemon {
    state: Arc<State>,
    listener: UnixListener,
    store: Store,
    recording: Arc<StoreRecording>,
    stop: CancellationToken,
    background: Vec<JoinHandle<()>>,
    shell_events: JoinHandle<()>,
    socket: PathBuf,
    lock: DaemonLock,
}

/// Starts the daemon, serves until `shutdown` is cancelled and drains. systemd hears
/// `READY=1` once the socket is open and `STOPPING=1` when the drain begins.
pub async fn run(
    config: Settings,
    deps: Deps,
    shutdown: CancellationToken,
) -> Result<(), DaemonError> {
    let daemon = start(config, deps).await?;
    notify(&[sd_notify::NotifyState::Ready]);
    tracing::info!(socket = %daemon.socket_path().display(), "ready");
    daemon.serve(shutdown).await
}

/// The programs that efrd runs for the state copies of cron and linger: from
/// `path`, efrd's own `PATH`, or from a test's own dir `test_dir`, never from a dir
/// below the home directory or efr's roots. It blocks for one stat of each entry.
async fn trusted_programs(
    dirs: &Dirs,
    home: &Path,
    path: Option<std::ffi::OsString>,
    test_dir: Option<&Path>,
) -> TrustedPrograms {
    let mut refused = vec![home.to_path_buf()];
    refused
        .extend([dirs.config(), dirs.data(), dirs.state(), dirs.runtime()].map(Path::to_path_buf));
    let test_dir = test_dir.map(Path::to_path_buf);
    let found = tokio::task::spawn_blocking(move || match (test_dir, path) {
        (Some(dir), _) => TrustedPrograms::in_test_dir(&dir, &refused),
        (None, Some(path)) => TrustedPrograms::resolve(&path, &refused),
        (None, None) => TrustedPrograms::none(),
    })
    .await;
    found.unwrap_or_else(|_| TrustedPrograms::none())
}

/// The cgroups of the jobs at efrd's start (ADR 0021). systemd's user manager marks no
/// delegated unit, so efrd may ask it through the trusted `systemctl` of its own `PATH`
/// (`path`), never a program of a write root.
async fn job_cgroups_at_start(
    dirs: &Dirs,
    home: &Path,
    path: Option<std::ffi::OsString>,
    clock: &Arc<dyn Clock>,
) -> crate::jobs::cgroup::Cgroups {
    let found = trusted_programs(dirs, home, path, None).await;
    let systemctl = found.command(crate::trusted_programs::Program::Systemctl);
    crate::jobs::cgroup::Cgroups::setup(systemctl, clock).await
}

/// Runs the startup sequence up to the open socket.
pub async fn start(config: Settings, deps: Deps) -> Result<Daemon, DaemonError> {
    let Deps {
        dirs,
        home,
        clock,
        rng,
        shell_env,
        holder,
        screens,
        providers,
        oauth_issuer,
        host,
        time_zone,
        in_memory_store,
        isolated_git,
        root_sources,
        log,
        watch_config,
        reload_on_hangup,
        seams,
        programs_path,
        unit_cgroup,
        job_cgroups,
        procs,
        search_hook,
        record_streams,
        expo_push_url,
    } = deps;
    // NOTE: checked first, so a runtime root deep below EFR_HOME fails with the fix
    // before anything else happens.
    let socket = dirs.checked_socket_path().map_err(|source| DaemonError::SocketPath { source })?;
    let lock = DaemonLock::acquire(&dirs.lock_path())?;
    // NOTE: before efrd starts any process: it moves itself into `<unit>/daemon`, so its
    // unit's cgroup can give its controllers to the job cgroups (ADR 0021).
    let job_cgroups = if job_cgroups {
        // NOTE: boxed, so the start future stays small.
        Box::pin(job_cgroups_at_start(&dirs, &home, programs_path.clone(), &clock)).await
    } else {
        crate::jobs::cgroup::Cgroups::off(crate::jobs::cgroup::NOT_A_UNIT)
    };
    if let Some(reason) = job_cgroups.reason() {
        tracing::info!(reason, "background jobs end by their session only, with no cgroup");
    }
    // NOTE: a change that the config hold kept back before this start stays held
    // (full mode, DF17), so a restart never applies it in silence. So does a held change
    // of the project registry (D26).
    let registry_path = Registry::path_in(dirs.config());
    // NOTE: taken apart at once: a struct that is moved out of in parts stays in the
    // start future across every later await.
    let reload::kept::Restored { settings, projects, held } =
        Box::pin(reload::kept::restore(dirs.state(), config, &registry_path)).await;
    let settings = Arc::new(settings);
    // NOTE: read once: a command of a full turn would run as root with no question, so
    // full mode is refused for the whole life of such an efrd (DF27).
    let runs_as_root = seams.runs_as_root().unwrap_or_else(|| rustix::process::geteuid().is_root());
    // NOTE: the full work that runs, which the toolbox and the job table count and a
    // reload and the project registry read (the config hold).
    let full = FullTurns::default();
    full.set_off(reload::full_refused(&settings, runs_as_root));
    let registry = ProjectRegistry::new(
        registry_path,
        projects,
        held.is_some(),
        full.clone(),
        Arc::clone(&clock),
    );
    let remote_listen = seams.remote_listen();
    crate::full::warn_default(&settings, runs_as_root);
    let daemon_id = discovery::daemon_id(dirs.data(), &*clock, &*rng)?;
    tracing::info!(%daemon_id, version = env!("CARGO_PKG_VERSION"), data = %dirs.data().display(), "starting");

    let store = if in_memory_store {
        Store::open_in_memory(Arc::clone(&clock)).await?
    } else {
        Store::open(StoreConfig::in_data_dir(dirs.data()), Arc::clone(&clock)).await?
    };
    let migration = store.migration();
    if migration.applied() {
        tracing::info!(
            from = migration.from,
            to = migration.to,
            backup = ?migration.backup,
            rebuilt = migration.rebuilt,
            "database migrated"
        );
    }
    if !migration.pruned.is_empty() {
        tracing::info!(pruned = ?migration.pruned, "old database backups removed");
    }
    if !migration.not_pruned.is_empty() {
        tracing::warn!(not_pruned = ?migration.not_pruned, "old database backups could not be removed");
    }
    let writer = store.writer().clone();
    let readers = store.readers().clone();
    // NOTE: the search indexer reads on a connection of its own, so a backfill never
    // takes one of the readers of the turns; an in-memory store reads on its writer.
    let index_reader = store.index_reader().clone();
    let (index_status, index_watch) = search_index::status_channel();
    let notices_dir = dirs.runtime().join(notices::NOTICES_DIR);
    let reconciled = reconcile::reconcile(&readers, &writer, &notices_dir).await?;
    tracing::info!(?reconciled, "reconciled");

    let ptys = Arc::new(Ptys::default());
    let recordings = Recordings::new(
        dirs.data().join(RECORDINGS_DIR),
        writer.clone(),
        readers.clone(),
        Arc::clone(&clock),
    );
    let recording = Arc::new(StoreRecording::new(recordings.clone(), Arc::clone(&ptys)));
    let (shell_notices, notice_queue) = ShellNotices::new(Arc::clone(&ptys));
    let (screens, screen_backend) = match screens {
        Some((factory, backend)) => (factory, backend),
        None => {
            let backend = screens::choose(settings.screen);
            (backend.factory(), backend.as_str().to_owned())
        }
    };
    // NOTE: an exit child job gets efrd's own roots, so an `efr` in it reaches this efrd
    // (DV47).
    let efr_roots = crate::jobs::launch::root_vars(&shell_env);
    let zsh = shells::zsh_program(&settings.shell, &shell_env);
    let mut host_facts = HostFacts::from_env(&shell_env, zsh);
    host_facts.ssh_control_paths = sandbox::ssh::control_paths(&home);
    let exe = std::env::current_exe().ok();
    if let Some(exe) = &exe {
        host_facts.binaries.push(exe.clone());
        if let Some(efr) = exe.parent().map(|dir| dir.join("efr")).filter(|efr| efr.is_file()) {
            host_facts.binaries.push(efr);
        }
    }
    let connections = Arc::new(Connections::default());
    let shells = shells::sessions(ShellParts {
        settings: settings.shell.clone(),
        integration_dir: shells::integration_dir(dirs.runtime()),
        sandbox_dir: dirs.runtime().join(sandbox::plan::SHELL_DIR),
        sandbox_launcher: dirs.runtime().join(launcher::BIN_DIR).join(launcher::LAUNCHER),
        env: shell_env,
        // NOTE: the cautious policy names the programs of every mode, because a turn in
        // any mode may run in this shell: auto contains every line and names no program
        // of its own.
        trusted_programs: shells::trusted_programs(&settings.permissions.policy(Mode::Cautious)),
        holder: holder.unwrap_or_else(shells::default_holder),
        screens,
        recording: Arc::clone(&recording),
        notices: shell_notices,
        followers: Arc::clone(&connections),
        clock: Arc::clone(&clock),
        rng: Arc::clone(&rng),
    })?;

    let mut http = HttpClient::new(&HttpConfig::default(), Arc::clone(&clock), Arc::clone(&rng))
        .map_err(|source| DaemonError::Http { source })?;
    if record_streams {
        // NOTE: a recording that cannot start never stops efrd; the model calls run
        // as without it.
        match crate::stream_record::StreamRecorder::start(dirs.state(), Arc::clone(&clock)) {
            Ok(recording) => {
                tracing::info!(
                    dir = %recording.dir.display(),
                    "EFR_RECORD_STREAMS is on: the bodies of model calls go to private files"
                );
                http = http.with_recorder(recording.recorder);
                // NOTE: the writer runs as long as the client lives, which is as long
                // as efrd; nothing waits for it.
                drop(recording.writer);
            }
            Err(error) => {
                tracing::warn!(error = %error, "the streams of model calls cannot be recorded");
            }
        }
    }
    let secrets = FileStore::in_data_dir(&dirs);
    let secret_root = secrets.dir().to_path_buf();
    let secrets: Arc<dyn SecretStore> = Arc::new(secrets);
    // NOTE: an account runs when its credential is stored, such as anthropic-api.work,
    // or when the config names it.
    let accounts = crate::providers::accounts_to_run(&settings, Arc::clone(&secrets)).await;
    let providers = Providers::build(
        &settings,
        secrets,
        ProviderParts {
            http: http.clone(),
            clock: Arc::clone(&clock),
            rng: Arc::clone(&rng),
            factory: providers,
            issuer: oauth_issuer,
            catalogs: crate::providers::catalog_starts(&settings, dirs.state(), &accounts).await,
            state: dirs.state().to_path_buf(),
        },
    )?;
    providers.load_logins().await;

    let home = Home::new(home).map_err(|source| DaemonError::Home { source })?;
    let engine_parts = EngineParts {
        home: home.clone(),
        secrets: secret_root,
        config: dirs.config().to_path_buf(),
        host: host_facts.clone(),
        runtime: dirs.runtime().to_path_buf(),
        data: dirs.data().to_path_buf(),
        state: dirs.state().to_path_buf(),
        launcher: exe.as_deref().and_then(launcher::find_source),
    };
    // NOTE: the probe has not run yet, so this engine supports neither view. The
    // rebuild after the first probe below gives the views before the socket opens.
    let engine =
        Arc::new(engine_parts.engine(&settings, Probed::default(), &registry.running()).await?);
    // NOTE: a disabled always rule costs one warning and never stops efrd (DE44).
    crate::always::warn_disabled(&engine, None);
    for warning in crate::engine::delete_warnings(&settings) {
        tracing::warn!("{warning}");
    }
    let (engine_sender, engine_receiver) = watch::channel(engine);
    // NOTE: a reload (`reload.rs`) sends new settings here and, when `[permissions]`
    // or the links in the config directory changed, a new engine on the channel
    // above. Turns read the settings when they start; tool calls read the engine. A
    // change of the mode alone needs no new engine: a turn passes its own.
    let (settings_sender, settings_receiver) = watch::channel(Arc::clone(&settings));
    let providers = providers.with_settings(settings_receiver.clone());
    let push = crate::push::Push::new(
        expo_push_url.as_deref(),
        http,
        settings_receiver.clone(),
        Arc::clone(&clock),
        Arc::clone(&rng),
    );
    let (reloads, reload_requests) = Reloads::new();
    reloads.held_at_start(held);
    let settings_tool = SettingsTool::new(
        dirs.config(),
        settings_receiver.clone(),
        engine_receiver.clone(),
        reloads.clone(),
        providers.catalogs(),
    );
    let git = Git::new(Arc::clone(&clock));
    let git = if isolated_git { git.isolated() } else { git };
    let mut programs =
        trusted_programs(&dirs, home.path(), programs_path, seams.trusted_programs()).await;
    if let Some(fake) = seams.bus_proxy_program().map(Path::to_path_buf) {
        let found = programs.clone();
        programs = tokio::task::spawn_blocking(move || {
            found.with_test_program(crate::trusted_programs::Program::XdgDbusProxy, &fake)
        })
        .await
        .unwrap_or_else(|_| TrustedPrograms::none());
    }
    let job_seams = seams.clone();
    let sandbox = SandboxService::new(ServiceParts {
        dirs: dirs.clone(),
        home: home.clone(),
        host: host_facts,
        source: exe.as_deref().and_then(launcher::find_source),
        seams,
        registry: registry.clone(),
        writer: writer.clone(),
        clock: Arc::clone(&clock),
        rng: Arc::clone(&rng),
        git: git.clone(),
        programs: Arc::new(programs.clone()),
    })
    .await;
    // NOTE: the config check refused a bad `[[dbus.allow]]` before efrd started.
    sandbox.bus().set_rules(Arc::from(settings.dbus.allow.clone()));
    sandbox.probe(&settings).await;
    sandbox.proxy().read_mirrors(true).await;
    sandbox.proxy().warn_fallback(&settings, &sandbox.current());
    // NOTE: the engine follows what the first probe found before any request can read
    // it. A build that fails here keeps the engine of before, which supports less. The
    // proxy reads the list of the engine that efrd sends.
    match engine_parts.engine(&settings, Probed::of(&sandbox), &registry.running()).await {
        Ok(probed) => {
            sandbox.proxy().set_hosts(probed.hosts());
            engine_sender.send_replace(Arc::new(probed));
        }
        Err(error) => {
            tracing::warn!(error = %error, "the permission engine does not follow the first probe");
        }
    }
    // NOTE: the jobs that the last efrd left running end before anything can start a
    // new one, so a pid or a dir of the old job never meets a new one.
    let (jobs, job_notices) = JobTable::new(JobParts {
        clock: Arc::clone(&clock),
        writer: writer.clone(),
        readers: readers.clone(),
        dirs: dirs.clone(),
        launcher: sandbox.launcher().to_path_buf(),
        spawn_env: SpawnEnv {
            path: sandbox.host().path.clone(),
            home: home.path().to_path_buf(),
            user_runtime: sandbox.host().user_runtime.clone(),
            roots: efr_roots,
        },
        full: full.clone(),
        host_ports: job_seams.host_ports(),
        cgroups: job_cgroups,
    });
    let ended = jobs.recover().await?;
    // NOTE: a job that the last efrd left running ends now, before the notices task
    // starts: its end line goes to the terminal's file here (C1.7).
    crate::jobs::restart_notices(&readers, ended, &notices_dir, home.path()).await;
    // NOTE: boxed, so the start future stays small.
    let excludes_file =
        if isolated_git { None } else { Box::pin(user_excludes_file(&git, &home)).await };
    let snapshots = Snapshots::new(SnapshotParts {
        dir: dirs.data().join(SNAPSHOTS_DIR),
        git: git.clone().with_timeout(DEFAULT_SNAPSHOT_TIMEOUT),
        home: home.clone(),
        clock: Arc::clone(&clock),
        excludes_file,
        timeout: DEFAULT_SNAPSHOT_TIMEOUT,
        scratch: Some(dirs.data().join(SCRATCH_DIR)),
    });
    let call_snapshots = CallSnapshots::new(
        snapshots.clone(),
        engine_receiver.clone(),
        settings_receiver.clone(),
        home.clone(),
    )
    .with_state(dirs.state().to_path_buf());
    let toolbox = DaemonToolbox::new(
        tools::registry(&shells)?,
        shells.clone(),
        home.clone(),
        Arc::clone(&clock),
        Arc::clone(&connections),
        settings_receiver.clone(),
        settings_tool,
    )
    .with_sandbox(sandbox.clone(), engine_receiver.clone())
    .with_snapshots(call_snapshots)
    .with_undo_trash(dirs.data().join(home::UNDO_TRASH_DIR))
    .with_efr_roots(vec![
        dirs.config().to_path_buf(),
        dirs.data().to_path_buf(),
        dirs.state().to_path_buf(),
        dirs.runtime().to_path_buf(),
    ])
    .with_programs(programs)
    .with_jobs(jobs.clone(), job_seams.job_env())
    .with_job_answer_wait(job_seams.job_answer_wait())
    .with_full_turns(full.clone())
    .with_wake_starts(wake_starts(&readers, clock.now()).await);
    let resolver =
        GitScopeResolver::new(home.clone(), git.clone()).with_projects(Arc::new(registry.clone()));
    let host = match host {
        Some(host) => host,
        None => tokio::task::spawn_blocking(host_info).await.unwrap_or_default(),
    };
    let presence = Arc::new(
        PresenceTable::new(settings_receiver.clone(), Arc::clone(&clock), writer.clone())
            .with_connections(Arc::clone(&connections))
            .with_pushes(push.queue().clone()),
    );
    // NOTE: one router for the turns and the judge, which asks the provider of each
    // exit's turn; its company names the small model.
    let routes: Arc<dyn ProviderRouter> = Arc::new(providers.routes(settings_receiver.clone()));
    let judge: Arc<dyn ExitJudge> = Arc::new(ClassifierJudge::new(
        Arc::clone(&routes),
        settings_receiver.clone(),
        Arc::clone(&clock),
    ));
    let live_settings = LiveSettings::new(
        settings_receiver.clone(),
        dirs.data().join(SCRATCH_DIR),
        host,
        time_zone.unwrap_or_else(TimeZone::system),
        providers.catalogs(),
    )
    .with_root(runs_as_root);
    let drafts = draft_channel();
    // NOTE: an `a` answer saves its rule through the reload task, so the next call reads
    // the engine with the rule (phase E).
    let allow_writer = crate::always::RuleWriter::new(
        dirs.config(),
        engine_receiver.clone(),
        reloads.clone(),
        Arc::clone(&clock),
    );
    // NOTE: the actors count their idle trims here, and the heap trim follows it. It
    // follows the turns from here on, before any actor can start one.
    let (idle_trims, idle_trims_watch) = watch::channel(0);
    let heap_committed = writer.subscribe();
    let (attachments, uploads, attachment_cache) = crate::attachments::store(
        &dirs,
        settings_receiver.clone(),
        Arc::clone(&clock),
        readers.clone(),
    );
    let conversation_deps = ConversationDeps {
        providers: routes,
        toolbox: Arc::new(toolbox),
        attachments,
        engine: engine_receiver,
        scope: Arc::new(resolver),
        writer: writer.clone(),
        readers: readers.clone(),
        clock: Arc::clone(&clock),
        rng: Arc::clone(&rng),
        home,
        sandbox: sandbox.status(),
        judge: Some(judge),
        presence: Arc::clone(&presence) as Arc<dyn PresenceReader>,
        drafts: drafts.clone(),
        allow_writer: Some(Arc::new(allow_writer)),
        idle_trims,
    };
    let slots = conversations::load_slots(&readers).await?;
    let repo_hints = {
        let state_dir = dirs.state().to_path_buf();
        let now = clock.now();
        tokio::task::spawn_blocking(move || RepoHints::load(&state_dir, now))
            .await
            .map_err(|_| DaemonError::TaskPanicked { task: "repo hints" })?
    };
    let roots = roots(&dirs, root_sources);
    let pairings = Pairings::new(Arc::clone(&clock), Arc::clone(&rng));
    // NOTE: read before the socket opens, so the count of open deletes holds them from
    // the first request on; the task that ends them starts after the socket opens.
    let open_deletes = crate::deletes::pending(&readers).await;
    let (deletes, delete_queue) = crate::deletes::Queue::new(open_deletes.len());
    let state = Arc::new(State {
        settings: settings_sender,
        engine: engine_sender,
        engine_parts,
        registry,
        git,
        registry_writes: Arc::default(),
        log,
        reloads,
        roots,
        dirs,
        daemon_id,
        pid: std::process::id(),
        unit_cgroup,
        started_at: clock.now(),
        screen_backend,
        clock,
        rng,
        writer: writer.clone(),
        readers,
        drafts,
        recordings,
        recording: Arc::clone(&recording),
        conversations: Conversations::new(Arc::new(live_settings), conversation_deps, slots),
        connections,
        shells,
        ptys,
        providers,
        sandbox,
        snapshots,
        presence,
        jobs,
        runs_as_root,
        full,
        procs: procs.unwrap_or_else(|| Arc::new(SystemProcView)),
        repo_hints,
        search_index: index_watch,
        // NOTE: the search methods read on lanes of their own, so a burst of keys never
        // takes one of the readers of the turns.
        search_lanes: store.search_lanes().clone(),
        search_hook,
        remote: Remote::new(&writer, remote_listen),
        pairings,
        deletes,
        uploads,
        attachment_cache,
        push,
        scratch: crate::scratch::ScratchSizes::default(),
    });
    // NOTE: before the socket opens, so no upload of this efrd is open yet.
    state.uploads.sweep().await;
    // NOTE: written before the socket opens, so a shell that sees efrd also finds the
    // projects for its scope marker.
    crate::projects_file::refresh(&state.registry, state.dirs.runtime()).await;
    // NOTE: and the default mode for its prompt corner, from the same moment on.
    crate::prompt_file::refresh(&state).await;
    let peer_state = Arc::downgrade(&state);
    // NOTE: weak, so the probe that the seams keep never keeps the state alive.
    job_seams.fill_peer_probe(Arc::new(move |pid| {
        let Some(state) = peer_state.upgrade() else { return "unknown" };
        let shells = crate::methods::model_side_roots(&state);
        match sandbox::peers::side(Some(pid), &shells, state.pid, state.unit_cgroup.as_deref()) {
            sandbox::peers::PeerSide::User => "user",
            sandbox::peers::PeerSide::ModelSide => "model_side",
            sandbox::peers::PeerSide::Unknown => "unknown",
        }
    }));

    // The socket opens only now, after migrations and reconciliation.
    let listener =
        UnixListener::bind(&socket).await.map_err(|source| DaemonError::Transport { source })?;
    let info = DaemonInfo {
        pid: state.pid,
        socket: socket.clone(),
        protocol: PROTOCOL_VERSION,
        daemon_id,
        tailnet_endpoint: None,
    };
    discovery::write(&state.dirs.daemon_json_path(), &info)?;

    // NOTE: the tasks start last, so a startup that fails earlier leaves none behind.
    let stop = CancellationToken::new();
    let shell_events =
        tokio::spawn(shells::follow_notices(notice_queue, writer, Arc::clone(&recording)));
    // NOTE: the job tasks run under the job table's own token, never in `background`,
    // so the drain records each job's end before it cancels them.
    let undelivered = state.jobs.undelivered().await.unwrap_or_else(|error| {
        tracing::warn!(error = %error, "the job notices that no turn took could not be read");
        Vec::new()
    });
    tokio::spawn(crate::jobs::deliver(
        Arc::clone(&state),
        undelivered,
        job_notices,
        state.jobs.token(),
    ));
    tokio::spawn(state.jobs.clone().scan());
    tokio::spawn(state.jobs.clone().guard_schedule());
    let mut background = vec![
        tokio::spawn(notices::follow(Arc::clone(&state), stop.clone())),
        // NOTE: in `background`, so the drain waits for its empty file at shutdown.
        tokio::spawn(crate::turns_file::follow(Arc::clone(&state), stop.clone())),
        tokio::spawn(crate::push::serve(Arc::clone(&state), stop.clone())),
        tokio::spawn(gc::collect(Arc::clone(&state), stop.clone())),
        tokio::spawn(reload::serve(Arc::clone(&state), reload_requests, stop.clone())),
        // NOTE: every later probe (a reload, a failed launch, `efr sandbox check`)
        // reaches the engine through the reload task, the one sender on its watch.
        tokio::spawn(reload::follow_probes(
            state.reloads.clone(),
            state.sandbox.status(),
            state.settings.subscribe(),
            state.engine.subscribe(),
            stop.clone(),
        )),
        // NOTE: a prepare that read other pacman mirror hosts reaches the engine and the
        // proxy through the same task.
        tokio::spawn(reload::follow_mirrors(
            state.reloads.clone(),
            state.sandbox.proxy().mirror_changes(),
            stop.clone(),
        )),
        // NOTE: a reload's `[[dbus.allow]]` reaches the next call that starts a bus
        // filter, and a running call or job keeps the rules of its start (DE1); a reload
        // that turns `dbus.proxy` on runs the filter's self-test, and the engine follows
        // the filter's state (DE8).
        tokio::spawn(sandbox::bus::follow(
            state.sandbox.clone(),
            state.reloads.clone(),
            state.settings.subscribe(),
            state.sandbox.status(),
            state.engine.subscribe(),
            stop.clone(),
        )),
        tokio::spawn(collect_sandbox_layers(Arc::clone(&state), stop.clone())),
        tokio::spawn(collect_snapshots(Arc::clone(&state), stop.clone())),
        tokio::spawn(collect_recordings(Arc::clone(&state), stop.clone())),
        // NOTE: after the socket opens: the tombstone hides each deleted conversation,
        // so a start never waits for the purge of its search docs.
        tokio::spawn(crate::deletes::serve(
            Arc::clone(&state),
            open_deletes,
            delete_queue,
            stop.clone(),
        )),
        // NOTE: each provider's catalog has a fetch task of its own, also the one of an
        // account that a login adds later.
        tokio::spawn({
            let state = Arc::clone(&state);
            let stop = stop.clone();
            async move { state.providers.serve(stop).await }
        }),
        tokio::spawn(search_index::follow(
            state.writer.clone(),
            index_reader,
            Arc::clone(&state.clock),
            index_status,
            stop.clone(),
        )),
        tokio::spawn(heap_trim::follow(
            HeapTrimParts {
                actor_trims: idle_trims_watch,
                committed: heap_committed,
                readers: state.readers.clone(),
                clock: Arc::clone(&state.clock),
                status: heap_trim::status_channel().0,
                stop: stop.clone(),
            },
            Arc::new(GlibcTrimmer),
        )),
    ];
    if watch_config && let Some(watching) = reload::watcher::watch(&state).await {
        let follow = reload::watcher::follow(Arc::clone(&state), watching, stop.clone());
        background.push(tokio::spawn(follow));
    }
    if reload_on_hangup {
        let hangups = signals::hangups()?;
        background.push(tokio::spawn(reload::on_hangup(Arc::clone(&state), hangups, stop.clone())));
    }
    Ok(Daemon { state, listener, store, recording, stop, background, shell_events, socket, lock })
}

impl Daemon {
    /// The Unix socket clients connect to.
    pub fn socket_path(&self) -> &Path {
        &self.socket
    }

    /// The daemon's identity.
    pub fn daemon_id(&self) -> DaemonId {
        self.state.daemon_id
    }

    /// What the search indexer has done, for the tests that wait for the index.
    pub fn search_index(&self) -> watch::Receiver<SearchIndexStatus> {
        self.state.search_index.clone()
    }

    /// The number of conversation deletes that are not ended yet, for the tests that
    /// wait for the end of a delete.
    pub fn open_deletes(&self) -> watch::Receiver<usize> {
        self.state.deletes.open()
    }

    /// The connection table, for the tests that check what it keeps after a client
    /// left.
    #[cfg(test)]
    pub(crate) fn connections(&self) -> Arc<Connections> {
        Arc::clone(&self.state.connections)
    }

    /// The shared state, for the tests that compare the terminals' slots with the
    /// projection.
    #[cfg(test)]
    pub(crate) fn state(&self) -> Arc<State> {
        Arc::clone(&self.state)
    }

    /// The settings watch, for the tests that send new settings as a reload does.
    #[cfg(test)]
    pub(crate) fn settings(&self) -> watch::Sender<Arc<Settings>> {
        self.state.settings.clone()
    }

    /// The hidden shells, for the tests that check what a reload changes in them.
    #[cfg(test)]
    pub(crate) fn shells(&self) -> efr_shell::ShellSessions {
        self.state.shells.clone()
    }

    /// The engine watch, for the tests that check what a reload sends on it.
    #[cfg(test)]
    pub(crate) fn engine(&self) -> watch::Sender<Arc<efr_permissions::Engine>> {
        self.state.engine.clone()
    }

    /// The way to the reload task, for the tests that ask it for a rebuild.
    #[cfg(test)]
    pub(crate) fn reloads(&self) -> Reloads {
        self.state.reloads.clone()
    }

    /// The full work that runs, for the tests of the config hold.
    #[cfg(test)]
    pub(crate) fn full_turns(&self) -> FullTurns {
        self.state.full.clone()
    }

    /// The probe's status, for the tests that check that a rebuild never probes.
    #[cfg(test)]
    pub(crate) fn sandbox_status(&self) -> watch::Receiver<efr_protocol::SandboxStatus> {
        self.state.sandbox.status()
    }

    /// Answers clients until `shutdown` is cancelled, then drains and stops.
    pub async fn serve(self, shutdown: CancellationToken) -> Result<(), DaemonError> {
        let Daemon {
            state,
            listener,
            store,
            recording,
            stop,
            background,
            shell_events,
            socket,
            lock,
        } = self;
        let methods = Arc::new(Methods::new(Arc::clone(&state)));
        // NOTE: read once: every key of `[remote]` needs a restart.
        let remote_settings = state.settings.borrow().remote.clone();
        let remote = remote_settings.enabled.then(|| {
            let info = DaemonInfo {
                pid: state.pid,
                socket: socket.clone(),
                protocol: PROTOCOL_VERSION,
                daemon_id: state.daemon_id,
                tailnet_endpoint: None,
            };
            tokio::spawn(crate::remote::serve(
                Arc::clone(&state),
                Arc::clone(&methods),
                remote_settings,
                info,
                state.remote.listen,
                shutdown.child_token(),
            ))
        });
        listener.serve(methods, Arc::clone(&state.clock), shutdown.cancelled_owned()).await;
        // NOTE: the remote listener ends with the shutdown, before the drain, so no
        // phone request reaches an actor that stops.
        if let Some(remote) = remote
            && remote.await.is_err()
        {
            tracing::warn!("the remote listener panicked");
        }

        notify(&[sd_notify::NotifyState::Stopping]);
        tracing::info!("draining");
        stop.cancel();
        for task in background {
            if task.await.is_err() {
                tracing::warn!("a background task panicked");
            }
        }
        // NOTE: after the background tasks and before the actors: each job's end is
        // recorded while the writer runs, with no notice.
        state.jobs.stop_all().await;
        state.conversations.shutdown_all().await;
        state.shells.close_all().await;
        recording.close_all().await;
        drop(recording);
        discovery::remove(&state.dirs.daemon_json_path(), state.pid);
        let clock = Arc::clone(&state.clock);
        drop(state);
        // The shells' notices end once the last shell handle is gone with the state.
        if clock.timeout(CLOSE_GRACE, shell_events).await.is_err() {
            tracing::warn!("the shell events did not finish in time");
        }
        if clock.timeout(CLOSE_GRACE, store.close()).await.is_err() {
            tracing::warn!("the database did not close in time; something still holds it");
        }
        tracing::info!(lock = %lock.path().display(), "stopped");
        drop(lock);
        Ok(())
    }
}

/// Deletes idle cache layers of the sandbox every hour until `stop`, by the settings of
/// each look.
async fn collect_sandbox_layers(state: Arc<State>, stop: CancellationToken) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = state.clock.sleep(SANDBOX_GC_INTERVAL) => {}
        }
        let settings = Arc::clone(&state.settings.borrow());
        state.sandbox.gc(&settings).await;
    }
}

/// Keeps the snapshot store small, once an hour: the refs of the newest
/// `snapshot.keep_turns` turns of each conversation stay whole across every store, the
/// home store too, the mirrors of a store stay within four times
/// `snapshot.mirror_max_mib`, and a store without a snapshot for
/// `snapshot.max_age_days` goes. The undo trash and the legacy backups of phase A go by
/// the same age (plan PB27, PB28), and so does the scratch dir of a conversation with
/// no event (r017 B5). At the start, before the first hour, the stores of the scratch
/// dirs go, which an older efr took and nothing reads (r017 B2), and the scratch
/// collector runs once.
async fn collect_snapshots(state: Arc<State>, stop: CancellationToken) {
    // NOTE: the store logs each store that it deletes.
    state.snapshots.drop_scratch_stores().await;
    let scratch_age = scratch_max_age(&state.settings.borrow());
    crate::scratch::collect(&state, scratch_age).await;
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = state.clock.sleep(SNAPSHOT_GC_INTERVAL) => {}
        }
        let (keep_turns, max_age, mirror_max_bytes, scratch_age) = {
            let settings = state.settings.borrow();
            let days = u64::from(settings.snapshot.max_age_days);
            let mirror = u64::from(settings.snapshot.mirror_max_mib) * 1024 * 1024;
            let keep = settings.snapshot.keep_turns as usize;
            (keep, Duration::from_secs(days * 24 * 3600), mirror, scratch_max_age(&settings))
        };
        // NOTE: a job's files join the turn that started it at its end, so that turn
        // stays while the job runs.
        let keep: Vec<_> =
            state.jobs.running().iter().map(|job| (job.key.conversation, job.turn)).collect();
        let report = state.snapshots.gc_keeping(keep_turns, max_age, mirror_max_bytes, &keep).await;
        tracing::debug!(?report, "collected old snapshots");
        let now = SystemTime::from(state.clock.now());
        let trash = state.dirs.data().join(home::UNDO_TRASH_DIR);
        let removed =
            tokio::task::spawn_blocking(move || home::collect_trash(&trash, max_age, now)).await;
        match removed {
            Ok(0) => {}
            Ok(removed) => tracing::debug!(removed, "collected old undo trash"),
            Err(_) => tracing::warn!("collecting the undo trash panicked"),
        }
        let backups = state.dirs.data().join(backups::FILE_BACKUPS_DIR);
        backups::collect(&backups, keep_turns, max_age, now).await;
        let outputs = crate::jobs::retention::collect(&state.readers, state.clock.now()).await;
        if outputs > 0 {
            tracing::debug!(outputs, "removed the outputs of old jobs");
        }
        crate::scratch::collect(&state, scratch_age).await;
    }
}

/// `snapshot.max_age_days`: how long a conversation can have no event before its
/// scratch dir goes.
fn scratch_max_age(settings: &Settings) -> jiff::SignedDuration {
    jiff::SignedDuration::from_hours(24 * i64::from(settings.snapshot.max_age_days))
}

/// Keeps the recordings of the hidden shells small, once an hour: the recording of a
/// shell that exited more than `recording.max_age_days` ago goes, and while all
/// recordings pass `recording.max_gib`, the oldest segments go first. The newest
/// segment of each shell that can still write stays, with at least the last
/// [`MAX_REPLAY`](crate::methods::MAX_REPLAY) bytes, so a resume of a
/// running shell always finds what it replays. The pass costs one read of the index
/// and one listing of the files. The same pass deletes the rows that serve only a
/// while ([`collect_rows`]).
async fn collect_recordings(state: Arc<State>, stop: CancellationToken) {
    loop {
        tokio::select! {
            () = stop.cancelled() => return,
            () = state.clock.sleep(RECORDING_GC_INTERVAL) => {}
        }
        collect_rows(&state.writer, ROWS_PER_STEP).await;
        let retention = recording_retention(&state.settings.borrow().recording);
        match state.recordings.collect(retention).await {
            Ok(collected) if collected.failed > 0 => {
                tracing::warn!(
                    ?collected,
                    "some recording files could not be removed; the next pass tries again"
                );
            }
            Ok(collected) if collected.segments + collected.orphans > 0 => {
                tracing::debug!(?collected, "collected old recordings");
            }
            Ok(_) => {}
            Err(error) => {
                tracing::warn!(error = %efr_stdx::with_causes(&error), "the recordings could not be collected");
            }
        }
    }
}

/// The rows that one writer job of [`collect_rows`] deletes at most, so the first pass
/// over a long history holds the writer only for short jobs.
const ROWS_PER_STEP: u32 = 2_000;

/// Deletes the receipts older than 7 days (`efr_store::receipts::MAX_AGE`) and the
/// outbox items that ended more than a day ago (`efr_store::outbox::ENDED_MAX_AGE`),
/// at most `step` rows per writer job, and returns how many of each it deleted. A
/// failure ends the pass; the next pass tries again.
pub(crate) async fn collect_rows(writer: &WriterHandle, step: u32) -> (u64, u64) {
    let receipts = collect_steps("receipts", step, || writer.receipts_collect(step)).await;
    let outbox = collect_steps("outbox items", step, || writer.outbox_collect(step)).await;
    if receipts + outbox > 0 {
        tracing::debug!(receipts, outbox, "deleted old receipts and outbox items");
    }
    (receipts, outbox)
}

/// Runs `job` while it deletes `step` rows; the rows that it deleted.
async fn collect_steps<F, Job>(what: &'static str, step: u32, mut job: F) -> u64
where
    F: FnMut() -> Job,
    Job: Future<Output = Result<u64, efr_store::StoreError>>,
{
    let mut deleted = 0;
    loop {
        match job().await {
            Ok(rows) => {
                deleted += rows;
                if rows < u64::from(step) {
                    return deleted;
                }
            }
            Err(error) => {
                tracing::warn!(what, error = %efr_stdx::with_causes(&error), "old rows could not be deleted");
                return deleted;
            }
        }
    }
}

/// What the collector keeps by `settings`: 0 turns a limit off.
pub(crate) fn recording_retention(settings: &RecordingSettings) -> Retention {
    let days = u64::from(settings.max_age_days);
    let max_age = (days > 0).then(|| Duration::from_secs(days * 24 * 3600));
    let max_bytes = (settings.max_gib > 0).then(|| u64::from(settings.max_gib) << 30);
    Retention::new(max_age, max_bytes, crate::methods::MAX_REPLAY)
}

/// When the turns that job notices started began in the last hour before `now`, in
/// every conversation, from the store; none when it cannot be read.
async fn wake_starts(readers: &Readers, now: jiff::Timestamp) -> Vec<jiff::Timestamp> {
    let since = now - jiff::SignedDuration::from_hours(1);
    match readers.with(move |conn| efr_store::jobs::wake_starts_since(conn, None, since)).await {
        Ok(starts) => starts,
        Err(error) => {
            tracing::warn!(%error, "the wake turns of the last hour could not be read");
            Vec::new()
        }
    }
}

/// The user's own `core.excludesFile`, from the user's git config, read once at start:
/// the snapshot store's git reads no global config, so it gets the file by name.
/// `None` when the user set none; git then reads `$XDG_CONFIG_HOME/git/ignore` itself.
async fn user_excludes_file(git: &Git, home: &Home) -> Option<PathBuf> {
    let found =
        git.run(home.path(), home, ["config", "--global", "--path", "--get", "core.excludesFile"]);
    match found.await {
        Ok(Some(path)) if !path.is_empty() => {
            Some(PathBuf::from(std::ffi::OsString::from_vec(path)))
        }
        Ok(_) => None,
        Err(error) => {
            tracing::debug!(error = %efr_stdx::with_causes(&error), "the user's core.excludesFile could not be read");
            None
        }
    }
}

/// The roots in `dirs` with their `sources`, as `admin.status` reports them.
fn roots(dirs: &Dirs, sources: RootSources) -> DaemonRoots {
    let root = |path: &Path, source: StdxRootSource| RootDir {
        path: path.to_path_buf(),
        source: match source {
            StdxRootSource::EfrHome => RootSource::EfrHome,
            StdxRootSource::Xdg => RootSource::Xdg,
            StdxRootSource::RunUser => RootSource::RunUser,
            // NOTE: a source added to efr-stdx later reads as the root's own variable,
            // the one that names a path outright.
            _ => RootSource::DirVariable,
        },
    };
    DaemonRoots {
        config: root(dirs.config(), sources.config),
        data: root(dirs.data(), sources.data),
        state: root(dirs.state(), sources.state),
        runtime: root(dirs.runtime(), sources.runtime),
    }
}

/// The host name and the distribution, read once; a fact that cannot be read is left
/// out of the preamble.
fn host_info() -> HostInfo {
    let hostname = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|name| name.trim().to_owned())
        .filter(|name| !name.is_empty());
    let os = std::fs::read_to_string("/etc/os-release").ok().and_then(|text| os_name(&text));
    HostInfo::new(hostname, os)
}

/// `PRETTY_NAME`, else `NAME`, from the text of `/etc/os-release`.
pub(crate) fn os_name(text: &str) -> Option<String> {
    let fields: HashMap<&str, &str> = text
        .lines()
        .filter_map(|line| line.split_once('='))
        .map(|(key, value)| (key.trim(), value.trim().trim_matches('"')))
        .collect();
    fields
        .get("PRETTY_NAME")
        .or_else(|| fields.get("NAME"))
        .filter(|name| !name.is_empty())
        .map(|name| (*name).to_owned())
}

/// Tells systemd, when it supervises the daemon. A failure only costs the notice.
fn notify(states: &[sd_notify::NotifyState<'_>]) {
    if let Err(error) = sd_notify::notify(states) {
        tracing::warn!(error = %error, "could not notify systemd");
    }
}

#[cfg(test)]
mod tests;
