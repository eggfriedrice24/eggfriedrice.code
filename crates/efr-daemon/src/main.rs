//! `efrd`: parses the flags, loads the config, sets up tracing and runs the daemon.
//!
//! `efrd --print-config` prints the effective configuration with the source of every
//! value and exits. Everything else is in the library's `run`.

use std::io::Write as _;
use std::process::ExitCode;

use clap::Parser;
use efr_daemon::{DaemonError, Deps, Flags};
use efr_stdx::env::Env;

/// The efr daemon. It runs as the systemd user unit `efrd.service`.
#[derive(Debug, Parser)]
#[command(name = "efrd", version, about)]
struct Args {
    /// The tracing filter, in EnvFilter syntax (overrides EFR_LOG and the config).
    #[arg(long, value_name = "FILTER")]
    log: Option<String>,
    /// The screen backend: auto, vt100 or ghostty (overrides EFR_SCREEN and the config).
    #[arg(long, value_name = "BACKEND")]
    screen: Option<String>,
    /// Print the effective configuration with the source of each value, then exit.
    #[arg(long)]
    print_config: bool,
    /// Print whether this build has the sandbox's test seams (on or off), then exit;
    /// `just install` refuses a build that has them.
    #[arg(long, hide = true)]
    test_seams: bool,
}

fn main() -> ExitCode {
    // NOTE: first of all, before the runtime starts a thread (ADR 0020).
    efr_daemon::init_malloc();
    let args = Args::parse();
    match daemon(args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            let mut stderr = std::io::stderr();
            let _ = match error.downcast_ref::<DaemonError>() {
                Some(DaemonError::AlreadyRunning { path }) => writeln!(
                    stderr,
                    "efrd: another efrd is running (it holds {}); exiting",
                    path.display()
                ),
                _ => writeln!(stderr, "efrd: {error:#}"),
            };
            ExitCode::FAILURE
        }
    }
}

fn daemon(args: Args) -> anyhow::Result<()> {
    // A panic inside the text rules of the search index or a search would quote a
    // secret or a query; this hook hides the message there.
    efr_stdx::panic::install_quiet_hook();
    if args.test_seams {
        let seams = if efr_daemon::TEST_SEAMS { "on\n" } else { "off\n" };
        std::io::stdout().write_all(seams.as_bytes())?;
        return Ok(());
    }
    let deps = Deps::from_process()?;
    let flags = Flags::new(args.log, args.screen);
    let config = efr_daemon::load_settings(deps.dirs.config(), &Env::process(), &flags)?;
    if args.print_config {
        std::io::stdout().write_all(config.effective().as_bytes())?;
        return Ok(());
    }
    let (_, log) = efr_daemon::init_telemetry(&config.log);
    // NOTE: `just install` and the release refuse such a build; this line tells a user
    // who started one in another way (r017 A13).
    if efr_daemon::TEST_SEAMS {
        tracing::warn!("this efrd has the sandbox test seams; it is a test build");
    }
    let deps = deps.with_log_filter(log).with_process_flags();
    let runtime = efr_daemon::build_runtime()?;
    runtime.block_on(async {
        let shutdown = efr_daemon::shutdown_on_signals()?;
        Box::pin(efr_daemon::run(config, deps, shutdown)).await
    })?;
    Ok(())
}
