//! The facts of a probe (efr's r016 plan, W4): the count of a call's stderr, which the
//! launcher copies through a pipe, and the strict options of the snapshot that the
//! child shell replays.

use std::fs;
use std::io::Read as _;
use std::os::unix::fs::PermissionsExt as _;
use std::process::Stdio;

use crate::support::{Fixture, pty, sandbox_or_skip, write};

const LINE: &str = "[[ -t 2 ]] && print tty-2 || print no-tty-2; print -u2 -r -- said-no; exit 1";

fn snapshot(fixture: &Fixture, text: &str) {
    let path = fixture.spec.runtime.shell_dir.join("snapshot.zsh");
    write(&path, text);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn a_counted_call_gives_the_count_and_the_same_stderr() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let plain = fixture.run(LINE);
    plain.expect_status(1);
    assert_eq!(plain.result().stderr_bytes, None, "no count unless asked: {plain:#?}");

    fixture.spec.count_stderr = true;
    let counted = fixture.run(LINE);
    counted.expect_status(1);
    assert_eq!(counted.stdout, plain.stdout, "{counted:#?}");
    assert_eq!(counted.stderr, plain.stderr, "the same text reaches the terminal");
    assert!(counted.stderr.contains("said-no\n"), "{counted:#?}");
    let bytes = u64::try_from(counted.stderr.len()).unwrap();
    assert_eq!(counted.result().stderr_bytes, Some(bytes), "{counted:#?}");

    let silent = fixture.run("print -r -- out; exit 1");
    assert_eq!(silent.result().stderr_bytes, Some(0), "{silent:#?}");
}

/// zsh writes its own errors to the shell's stderr, past the `2>/dev/null` of the
/// command, and exits 1 without running it: the count holds them, so efr does not take
/// the line for a quiet probe. A probe that ran and hid its stderr counts 0.
#[test]
fn the_count_holds_the_errors_of_zsh_past_a_hidden_stderr() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.spec.count_stderr = true;
    for line in ["grep x *.nomatch 2>/dev/null", "grep x <nofile 2>/dev/null"] {
        let run = fixture.run(line);
        run.expect_status(1);
        let bytes = run.result().stderr_bytes;
        assert!(bytes.is_some_and(|bytes| bytes > 0), "{line}: {run:#?}");
    }
    let run = fixture.run("grep x /dev/null 2>/dev/null");
    run.expect_status(1);
    assert_eq!(run.result().stderr_bytes, Some(0), "{run:#?}");
}

#[test]
fn a_counted_call_has_no_terminal_on_its_stderr() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let on_a_terminal = |fixture: &Fixture| {
        let (master, slave) = pty();
        let slave = fs::OpenOptions::new().read(true).write(true).open(&slave).unwrap();
        let run = fixture.call(LINE, &fixture.project, |command| {
            command.stderr(Stdio::from(slave));
        });
        rustix::fs::fcntl_setfl(&master, rustix::fs::OFlags::NONBLOCK).unwrap();
        let mut screen = Vec::new();
        let _ = fs::File::from(master).read_to_end(&mut screen);
        (run, String::from_utf8_lossy(&screen).into_owned())
    };

    // Without the count the line writes to the terminal itself.
    let (run, screen) = on_a_terminal(&fixture);
    run.expect_status(1);
    assert_eq!(run.stdout, "tty-2\n", "{run:#?}");
    assert!(screen.contains("said-no"), "{screen:?}");

    // With it, the launcher copies a pipe to the terminal.
    fixture.spec.count_stderr = true;
    let (run, screen) = on_a_terminal(&fixture);
    run.expect_status(1);
    assert_eq!(run.stdout, "no-tty-2\n", "{run:#?}");
    assert!(screen.contains("said-no"), "{screen:?}");
    assert_eq!(run.result().stderr_bytes, Some(8), "{run:#?}");
}

#[test]
fn a_line_of_the_child_shell_counts() {
    // D30: the count is the stderr of the whole call, the snapshot's lines too.
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.spec.count_stderr = true;
    snapshot(&fixture, "builtin print -u2 -r -- from-the-snapshot\n");
    let run = fixture.run("exit 1");
    run.expect_status(1);
    assert!(run.stderr.contains("from-the-snapshot"), "{run:#?}");
    assert_eq!(run.result().stderr_bytes, Some(18), "{run:#?}");
}

#[test]
fn a_spec_of_version_4_is_refused_and_its_line_never_runs() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    fixture.spec.version = 4;
    let marker = fixture.project.join("ran");
    let run = fixture.run(&format!(": > {}", crate::support::q(&marker)));
    assert_eq!(run.status, 125, "{run:#?}");
    assert!(run.stderr.contains("version"), "{run:#?}");
    assert!(!marker.exists(), "{run:#?}");
}

#[test]
fn the_launcher_reads_the_strict_options_of_the_snapshot_only_when_asked() {
    let ready = sandbox_or_skip!();
    let mut fixture = Fixture::new(&ready);
    let run = fixture.run("exit 1");
    assert_eq!(run.result().strict_options, None, "not asked: {run:#?}");

    fixture.spec.check_options = true;
    let run = fixture.run("exit 1");
    assert_eq!(run.result().strict_options, Some(false), "no snapshot: {run:#?}");

    snapshot(&fixture, "builtin setopt extended_glob no_err_exit 2>/dev/null\n");
    let run = fixture.run("exit 1");
    assert_eq!(run.result().strict_options, Some(false), "{run:#?}");

    snapshot(&fixture, "builtin setopt extended_glob pipe_fail 2>/dev/null\n");
    let run = fixture.run("false | true");
    assert_eq!(run.status, 1, "the child replays pipefail: {run:#?}");
    assert_eq!(run.result().strict_options, Some(true), "{run:#?}");
}
