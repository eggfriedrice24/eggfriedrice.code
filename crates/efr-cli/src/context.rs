//! Everything a command needs from the world, gathered once: the directories, the
//! environment, the terminal, time, randomness, keys, Ctrl+C, `Ctrl+\`, window resizes,
//! Ctrl+Z and the return from a stop, the browser and where an API key comes from.
//!
//! Commands take a [`Context`] instead of reaching for process state themselves, so a
//! test can run a whole command against a fake daemon with a fixed screen, scripted
//! keys and a Ctrl+C it triggers.

use std::fmt;
use std::io::{self, Read as _};
use std::os::unix::ffi::OsStringExt as _;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::Stdio;
use std::sync::Arc;

use efr_protocol::{CommandId, DesktopEnv, Origin};
use efr_render::RenderOptions;
use efr_stdx::env::{Env, Var};
use efr_stdx::paths::{Dirs, RootSources};
use efr_stdx::rng::{Rng, SystemRng};
use efr_stdx::time::{Clock, SystemClock};
use efr_transport::client::{Client, ConnectOptions, Discovered};
use futures::{Stream, stream};
use jiff::tz::TimeZone;
use tokio::signal::unix::{SignalKind, signal};
use zeroize::Zeroizing;

use crate::armed::ArmedSignal;
use crate::error::CliError;
use crate::keys::{Keys, TtyKeys};
use crate::picker::{Picker, ProcessFzf};
use crate::quit::{CtrlBackslash, Quit};
use crate::settings::Settings;
use crate::terminal::{self, Screen, StdoutScreen, TermFacts};

/// The tracing filter when `EFR_LOG` is unset: only warnings and errors, because
/// stderr shares the terminal with the reply.
pub(crate) const DEFAULT_LOG_FILTER: &str = "warn";

/// A future that resolves when the user asks to stop.
pub(crate) type Stop = Pin<Box<dyn Future<Output = ()> + Send>>;

/// Where Ctrl+C comes from.
pub(crate) trait Interrupt: Send + Sync + fmt::Debug {
    /// Resolves at the next Ctrl+C.
    fn wait(&self) -> Stop;
}

/// Ctrl+C from the terminal, as SIGINT.
#[derive(Debug, Clone, Copy)]
pub(crate) struct CtrlC;

impl Interrupt for CtrlC {
    fn wait(&self) -> Stop {
        Box::pin(async {
            // NOTE: the handler is installed on the first call, so only the commands
            // that follow a stream stop the default SIGINT exit. When it cannot be
            // installed, the default exit stays, which also ends the command.
            if tokio::signal::ctrl_c().await.is_err() {
                std::future::pending::<()>().await;
            }
        })
    }
}

/// A future that resolves with the number of a signal that asks the process to end.
pub(crate) type Ending = Pin<Box<dyn Future<Output = i32> + Send>>;

/// Where the requests to end the process come from.
pub(crate) trait Terminate: Send + Sync + fmt::Debug {
    /// Resolves with the signal of the next request to end the process.
    fn wait(&self) -> Ending;
}

/// SIGTERM (`kill`, `timeout`) and SIGHUP (the terminal closes).
#[derive(Debug, Clone, Copy)]
pub(crate) struct TermOrHangup;

impl Terminate for TermOrHangup {
    fn wait(&self) -> Ending {
        // NOTE: the handlers are installed here, when a command starts to follow a
        // turn, so only such a command stops the default action, and `main` takes that
        // action itself after the last frame. Each signal whose handler cannot be
        // installed keeps its default action.
        let terminate = next_signal(SignalKind::terminate());
        let hangup = next_signal(SignalKind::hangup());
        Box::pin(async {
            tokio::select! {
                signal = terminate => signal,
                signal = hangup => signal,
            }
        })
    }
}

/// Installs the handler of `kind` now; the future resolves with its number when it
/// next comes, and never when the handler cannot be installed.
fn next_signal(kind: SignalKind) -> impl Future<Output = i32> + Send {
    let signals = signal(kind)
        .inspect_err(|error| tracing::debug!(%error, "a signal handler could not be installed"));
    async move {
        if let Ok(mut signals) = signals
            && signals.recv().await.is_some()
        {
            return kind.as_raw_value();
        }
        std::future::pending().await
    }
}

/// A signal that may come again and again, one item each time it comes.
pub(crate) type Signals = Pin<Box<dyn Stream<Item = ()> + Send>>;

/// Where window resizes come from.
pub(crate) trait Resize: Send + Sync + fmt::Debug {
    /// The resizes from now on. A source that cannot report them never ends and never
    /// yields.
    fn resizes(&self) -> Signals;
}

/// Resizes of the terminal's window, as SIGWINCH.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sigwinch;

impl Resize for Sigwinch {
    fn resizes(&self) -> Signals {
        // NOTE: without the handler, a resize shows at the next frame instead.
        signals(SignalKind::window_change(), "SIGWINCH")
    }
}

/// Where the news comes from that the process runs again after a stop.
pub(crate) trait Resume: Send + Sync + fmt::Debug {
    /// Each time the process runs again after a stop (Ctrl+Z, then `fg`), from now on.
    /// A source that cannot report it never ends and never yields.
    fn resumes(&self) -> Signals;
}

/// The process runs again after a stop, as SIGCONT.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Sigcont;

impl Resume for Sigcont {
    fn resumes(&self) -> Signals {
        // NOTE: a handler does not change what SIGCONT does: the process runs again in
        // any case. Without the handler, the next frame draws over the shell's lines.
        signals(SignalKind::from_raw(rustix::process::Signal::CONT.as_raw()), "SIGCONT")
    }
}

/// Where Ctrl+Z comes from, and how the process stops for it.
pub(crate) trait Suspend: Send + Sync + fmt::Debug {
    /// Resolves at the next Ctrl+Z while the returned future lives. The first wait of the
    /// process installs the handler; from then on a Ctrl+Z while no wait lives stops the
    /// process at once, as it did before.
    fn wait(&self) -> Stop;

    /// Stops the process as Ctrl+Z does without a handler; returns when it runs again
    /// (`fg`).
    fn stop(&self);
}

/// Ctrl+Z from the terminal, as SIGTSTP.
#[derive(Debug, Clone)]
pub(crate) struct CtrlZ(ArmedSignal);

impl CtrlZ {
    pub(crate) fn new() -> Self {
        // NOTE: the follow loop makes the first wait, so a command that follows no turn
        // (`efr history`, a read of stdin) keeps the default action of SIGTSTP.
        let kind = SignalKind::from_raw(rustix::process::Signal::TSTP.as_raw());
        CtrlZ(ArmedSignal::new(kind, "SIGTSTP", stop_process))
    }
}

impl Suspend for CtrlZ {
    fn wait(&self) -> Stop {
        self.0.wait()
    }

    fn stop(&self) {
        stop_process();
    }
}

/// What SIGTSTP does without a handler: the process stops until SIGCONT.
fn stop_process() {
    // NOTE: the handler of SIGTSTP cannot be removed, so this raises SIGSTOP, which has
    // the same effect. A shell names it as a stop by a signal, such as zsh's
    // `suspended (signal)`.
    if let Err(error) =
        signal_hook::low_level::emulate_default_handler(signal_hook::consts::SIGTSTP)
    {
        tracing::warn!(%error, "SIGTSTP could not take its default action");
    }
}

/// Each `kind` signal from now on; never one when its handler cannot be installed.
fn signals(kind: SignalKind, name: &'static str) -> Signals {
    match signal(kind) {
        Ok(signals) => Box::pin(stream::unfold(signals, |mut signals| async move {
            signals.recv().await.map(|()| ((), signals))
        })),
        Err(error) => {
            tracing::debug!(%error, signal = name, "a signal handler could not be installed");
            Box::pin(stream::pending())
        }
    }
}

/// How a URL reaches a browser.
pub(crate) trait Browser: Send + Sync + fmt::Debug {
    /// Opens `url` without waiting for the browser.
    fn open(&self, url: &str) -> io::Result<()>;
}

/// `xdg-open`, the desktop's choice of browser.
#[derive(Debug, Clone, Copy)]
pub(crate) struct XdgOpen;

impl Browser for XdgOpen {
    fn open(&self, url: &str) -> io::Result<()> {
        let mut command = efr_stdx::process::command("xdg-open", "/");
        command.arg(url).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        // The child is not awaited: the login waits for the daemon, not the browser.
        command.spawn().map(drop)
    }
}

/// Where an API key comes from when no terminal asks for it: stdin, or a variable of
/// this process for `--from-env`. Each buffer that held the key is zeroed when it is
/// dropped.
pub(crate) trait KeyInput: Send + Sync + fmt::Debug {
    /// The value of the variable `name` of this process; `None` when it is unset or
    /// not UTF-8.
    fn var(&self, name: &str) -> Option<Zeroizing<String>>;

    /// Stdin to its end, but at most `limit` bytes and one more, so a caller can tell
    /// that there was more. It blocks.
    fn stdin(&self, limit: usize) -> io::Result<Zeroizing<Vec<u8>>>;
}

/// The variables and the stdin of this process.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ProcessKeyInput;

impl KeyInput for ProcessKeyInput {
    fn var(&self, name: &str) -> Option<Zeroizing<String>> {
        // NOTE: OPENAI_API_KEY and ANTHROPIC_API_KEY are the providers' conventions, not
        // efr settings, so they are read here and not through efr_stdx::env::Var, and
        // only when `--from-env` asks for one.
        let bytes = Zeroizing::new(std::env::var_os(name)?.into_vec());
        let text = std::str::from_utf8(&bytes).ok()?;
        Some(Zeroizing::new(text.to_owned()))
    }

    fn stdin(&self, limit: usize) -> io::Result<Zeroizing<Vec<u8>>> {
        let mut bytes = Zeroizing::new(Vec::with_capacity(limit.saturating_add(1)));
        let cap = u64::try_from(limit).unwrap_or(u64::MAX).saturating_add(1);
        io::stdin().lock().take(cap).read_to_end(&mut bytes)?;
        Ok(bytes)
    }
}

/// The desktop variables that `var` gives: only the six names of [`DesktopEnv`], never
/// another variable, an empty one counts as unset, and whether `$XAUTHORITY` is set,
/// never its path; `None` when none of the six is set.
pub(crate) fn desktop_env(var: impl Fn(&str) -> Option<String>) -> Option<Box<DesktopEnv>> {
    let get = |name: &str| var(name).filter(|value| !value.is_empty());
    let env = DesktopEnv {
        wayland_display: get("WAYLAND_DISPLAY"),
        display: get("DISPLAY"),
        hyprland_instance_signature: get("HYPRLAND_INSTANCE_SIGNATURE"),
        swaysock: get("SWAYSOCK"),
        i3sock: get("I3SOCK"),
        niri_socket: get("NIRI_SOCKET"),
        has_xauthority: get("XAUTHORITY").is_some(),
    };
    (!env.is_empty()).then(|| Box::new(env))
}

/// The directory that a leading `~` stands for: `home`, or without one `~` itself, so
/// such a path stays as it is written and its error names it.
fn tilde(home: &Option<PathBuf>) -> &Path {
    home.as_deref().unwrap_or_else(|| Path::new("~"))
}

/// The query that fzf exports in `FZF_QUERY` to the commands of the picker of
/// `,resume`: text that the user typed, so `Debug` shows only its length.
#[derive(Clone, Default, PartialEq, Eq)]
pub(crate) struct FzfQuery(pub(crate) String);

impl fmt::Debug for FzfQuery {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "FzfQuery(<{} bytes>)", self.0.len())
    }
}

/// What every command runs with.
#[derive(Debug)]
pub(crate) struct Context {
    pub(crate) dirs: Dirs,
    /// Where each root in `dirs` came from.
    pub(crate) sources: RootSources,
    pub(crate) env: Env,
    /// The editor of `efr config edit`: `$VISUAL`, else `$EDITOR`; `None` uses `vi`.
    pub(crate) editor: Option<String>,
    pub(crate) term: TermFacts,
    pub(crate) settings: Settings,
    pub(crate) clock: Arc<dyn Clock>,
    /// The time zone of the times that `efr` prints, such as the start of the daemon in
    /// `efr status`: the system's, so tests set their own.
    pub(crate) time_zone: TimeZone,
    pub(crate) rng: Arc<dyn Rng>,
    pub(crate) screen: Arc<dyn Screen>,
    pub(crate) keys: Arc<dyn Keys>,
    pub(crate) interrupt: Arc<dyn Interrupt>,
    /// Resizes of the window, which redraw the live zone at the new width.
    pub(crate) resize: Arc<dyn Resize>,
    /// The process runs again after a stop: the live zone starts again below the
    /// shell's lines.
    pub(crate) resume: Arc<dyn Resume>,
    /// Ctrl+Z: the follow erases the live zone before the process stops.
    pub(crate) suspend: Arc<dyn Suspend>,
    /// SIGTERM and SIGHUP, which end a followed turn with a last frame.
    pub(crate) terminate: Arc<dyn Terminate>,
    /// `Ctrl+\`, which asks to type an input for a command that prints nothing.
    pub(crate) quit: Arc<dyn Quit>,
    pub(crate) browser: Arc<dyn Browser>,
    /// Where `efr login openai-api` and `efr login anthropic` read a key when no
    /// terminal asks for it.
    pub(crate) key_input: Arc<dyn KeyInput>,
    /// The working directory, for a prompt sent without the plugin's context.
    pub(crate) cwd: Option<PathBuf>,
    /// The terminal on stdin, for a prompt sent without the plugin's context.
    pub(crate) tty: Option<String>,
    /// The home directory, which the sandbox's lines print as `~`.
    pub(crate) home: Option<PathBuf>,
    /// The desktop variables of the shell that runs `efr`, which a prompt sends so that
    /// a desktop grant reaches the session of this terminal; `None` without any.
    pub(crate) desktop: Option<Box<DesktopEnv>>,
    /// The query of the picker of `,resume`, which fzf exports in `FZF_QUERY` to
    /// `efr search --picker` and `--preview`; `None` when it is unset.
    pub(crate) fzf_query: Option<FzfQuery>,
    /// The width of fzf's preview window, from `FZF_PREVIEW_COLUMNS`, for
    /// `efr search --preview`; `None` when it is unset or not a width.
    pub(crate) preview_columns: Option<u16>,
    /// The fzf picker of `efr resume`: fzf on the `PATH`, or a script in the tests.
    pub(crate) picker: Arc<dyn Picker>,
}

impl Context {
    /// The context of this process.
    pub(crate) async fn from_process(term: TermFacts) -> Result<Context, CliError> {
        let (dirs, sources) =
            Dirs::resolve_with_sources().map_err(|source| CliError::Dirs { source })?;
        let env = Env::process();
        // NOTE: HOME is a POSIX convention, not an efr setting; it only shortens the
        // paths that the sandbox's lines print and expands a leading ~ in the paths of
        // the theme file.
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute() && home != Path::new("/"));
        // NOTE: a variable that is not UTF-8 counts as unset, as for the other EFR_*
        // variables that efr only reads.
        let background = env.var(Var::TerminalBg).ok().flatten();
        let settings = Settings::load(dirs.config(), background.as_deref(), tilde(&home)).await;
        let rng = SystemRng::new().map_err(|source| CliError::Random { source })?;
        let keys = TtyKeys { available: term.stdin_tty };
        // NOTE: VISUAL and EDITOR are POSIX conventions, not efr settings, so they are
        // read here and not through efr_stdx::env::Var.
        let editor = ["VISUAL", "EDITOR"]
            .into_iter()
            .filter_map(std::env::var_os)
            .filter_map(|value| value.into_string().ok())
            .find(|value| !value.trim().is_empty());
        let clock: Arc<dyn Clock> = Arc::new(SystemClock);
        // NOTE: PATH is a POSIX convention, not an efr setting; efr walks it only to
        // find fzf for the picker of `,resume`.
        let picker = Arc::new(ProcessFzf::new(std::env::var_os("PATH"), Arc::clone(&clock)));
        Ok(Context {
            dirs,
            sources,
            env,
            editor,
            settings,
            clock,
            time_zone: TimeZone::system(),
            rng: Arc::new(rng),
            screen: Arc::new(StdoutScreen),
            keys: Arc::new(keys),
            interrupt: Arc::new(CtrlC),
            resize: Arc::new(Sigwinch),
            resume: Arc::new(Sigcont),
            suspend: Arc::new(CtrlZ::new()),
            terminate: Arc::new(TermOrHangup),
            quit: Arc::new(CtrlBackslash::new()),
            browser: Arc::new(XdgOpen),
            key_input: Arc::new(ProcessKeyInput),
            cwd: std::env::current_dir().ok(),
            tty: if term.stdin_tty { terminal::stdin_tty_name() } else { None },
            home,
            // NOTE: WAYLAND_DISPLAY and the others are the desktops' conventions, not
            // efr settings, so they are read here and not through efr_stdx::env::Var.
            desktop: desktop_env(|name| std::env::var_os(name)?.into_string().ok()),
            // NOTE: FZF_QUERY and FZF_PREVIEW_COLUMNS are fzf's, not efr settings, so they
            // are read here and not through efr_stdx::env::Var. fzf exports them to the
            // commands of the picker, and the query stays out of every command line.
            fzf_query: std::env::var_os("FZF_QUERY")
                .and_then(|value| value.into_string().ok())
                .map(FzfQuery),
            preview_columns: std::env::var_os("FZF_PREVIEW_COLUMNS")
                .and_then(|value| value.into_string().ok())
                .and_then(|value| value.trim().parse().ok())
                .filter(|columns| *columns > 0),
            picker,
            term,
        })
    }

    /// Finds the daemon and connects as `origin`, naming `tty` in hello.
    pub(crate) async fn connect(
        &self,
        origin: Origin,
        tty: Option<&str>,
    ) -> Result<Client, CliError> {
        let Discovered { socket, .. } = efr_transport::client::discover(&self.dirs).await?;
        let mut options = ConnectOptions::new(origin, Arc::clone(&self.clock))
            .with_client(concat!("efr ", env!("CARGO_PKG_VERSION")));
        if let Some(tty) = tty {
            options = options.with_tty(tty);
        }
        Ok(Client::connect(&socket, options).await?)
    }

    /// The options for rendering on a terminal `width` columns wide: the terminal's
    /// facts with the colours and themes of the settings.
    pub(crate) fn render_options(&self, width: u16) -> RenderOptions {
        self.term.render_options(width, &self.settings)
    }

    /// The directory that a leading `~` of a path in the config stands for.
    pub(crate) fn tilde_home(&self) -> &Path {
        tilde(&self.home)
    }

    /// The socket that [`connect`](Self::connect) would use.
    pub(crate) async fn socket(&self) -> Result<PathBuf, CliError> {
        Ok(efr_transport::client::discover(&self.dirs).await?.socket)
    }

    /// A new command id, which makes a write idempotent.
    pub(crate) fn command_id(&self) -> CommandId {
        CommandId::from_uuid(efr_stdx::id::uuid_v7(&*self.clock, &*self.rng))
    }

    /// True when `EFR_OPEN_BROWSER` asks `efr login` to open the URL.
    pub(crate) fn open_browser(&self) -> Result<bool, CliError> {
        self.env.flag(Var::OpenBrowser).map_err(|source| CliError::Environment { source })
    }
}
