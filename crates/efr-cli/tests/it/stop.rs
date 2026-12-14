//! Ctrl+Z (SIGTSTP) of the built `efr` before any follow. The handler of Ctrl+Z comes
//! with the first follow of a process, so a command that follows no turn keeps the
//! default action of SIGTSTP and stops at once, as it did before that handler.
//!
//! The process gets a cleared environment with every efr root in a temporary
//! directory, so it never sees the real home, config or runtime directory.

use std::os::unix::net::UnixListener;
use std::os::unix::process::CommandExt as _;
use std::process::Stdio;

use efr_test_support::Wait;
use pretty_assertions::assert_eq;
use rustix::process::{Pid, Signal, WaitOptions, kill_process, waitpid};

use crate::picker::Roots;

#[test]
fn efr_history_that_follows_no_turn_stops_by_the_default_action_of_sigtstp() {
    let roots = Roots::new();
    // A daemon that never answers holds `efr history` in its hello.
    let listener = UnixListener::bind(roots.socket()).unwrap();
    let mut command =
        efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), roots.path("home")).into_std();
    command
        .arg("history")
        .env_clear()
        .env("HOME", roots.path("home"))
        .env("EFR_CONFIG_DIR", roots.path("config"))
        .env("EFR_DATA_DIR", roots.path("data"))
        .env("EFR_STATE_DIR", roots.path("state"))
        .env("EFR_RUNTIME_DIR", roots.path("runtime"))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        // NOTE: a group of its own, whose parent is in another group of the same
        // session, is not an orphaned group, so the system does not discard SIGTSTP.
        .process_group(0);
    let mut child = command.spawn().unwrap();
    let pid = Pid::from_child(&child);
    let (_stream, _) = listener.accept().unwrap();

    kill_process(pid, Signal::TSTP).unwrap();
    // NOTE: a stop by the handler of efr would show as a stop by SIGSTOP.
    let mut stop = None;
    let stopped = Wait::new("the stop of efr history").until_blocking(|| {
        let waited = waitpid(Some(pid), WaitOptions::UNTRACED | WaitOptions::NOHANG);
        stop = waited.ok().flatten().and_then(|(_, status)| status.stopping_signal());
        stop.is_some()
    });
    kill_process(pid, Signal::KILL).unwrap();
    child.wait().unwrap();
    stopped.unwrap();
    assert_eq!(stop, Some(Signal::TSTP.as_raw()));
}
