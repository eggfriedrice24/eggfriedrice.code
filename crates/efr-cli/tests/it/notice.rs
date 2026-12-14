//! The built `efr notice` (D1 of r017 slice 2, ADR 0032): on a pseudo-terminal it writes
//! the turn of a job notice rendered, and with stdout in a pipe it writes nothing and
//! exits 1, so the zsh plugin prints the plain text of the line.
//!
//! The process gets a cleared environment with every efr root in a temporary
//! directory, so it never sees the real home, config or runtime directory.

use std::os::unix::net::UnixListener;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use efr_protocol::{
    Capabilities, ConversationHistoryResult, ConversationsRecentResult, DaemonPaths, EventEnvelope,
    HelloResult, Method, PROTOCOL_VERSION, Seq,
};
use efr_test_support::design::turns;

use crate::fake_daemon::Conn;
use crate::picker::{pty_of, screen_of};

const CONVERSATION: &str = "019a9b11-3d00-7a10-8b20-000000000001";

/// Temporary efr roots, and `efr` on them.
struct Roots {
    dir: tempfile::TempDir,
}

impl Roots {
    fn new() -> Roots {
        let dir = tempfile::tempdir().unwrap();
        for name in ["home", "config", "data", "state", "runtime"] {
            std::fs::create_dir(dir.path().join(name)).unwrap();
        }
        Roots { dir }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    /// `efr notice <mark>` with only the variables of the roots and a terminal type,
    /// stdin from `/dev/null` as the plugin runs it.
    fn notice(&self, mark: &str) -> Command {
        let mut command =
            efr_stdx::process::command(env!("CARGO_BIN_EXE_efr"), self.dir.path()).into_std();
        command
            .args(["notice", mark])
            .env_clear()
            .env("HOME", self.path("home"))
            .env("TERM", "xterm-256color")
            .env("LANG", "C.UTF-8")
            .env("EFR_CONFIG_DIR", self.path("config"))
            .env("EFR_DATA_DIR", self.path("data"))
            .env("EFR_STATE_DIR", self.path("state"))
            .env("EFR_RUNTIME_DIR", self.path("runtime"))
            .stdin(Stdio::null())
            .stderr(Stdio::piped());
        command
    }
}

/// The events of the turn of LN7-Wake "Finished" from seq 12 on.
fn wake_events() -> Vec<EventEnvelope> {
    let start: jiff::Timestamp = "2026-12-14T14:02:00Z".parse().unwrap();
    turns::wake(CONVERSATION.parse().unwrap(), Some(turns::WAKE_FINISHED))
        .into_iter()
        .zip(12..)
        .map(|((millis, event), seq)| EventEnvelope {
            seq: Seq::new(seq),
            conversation_id: None,
            at: start + jiff::SignedDuration::from_millis(millis),
            event,
        })
        .collect()
}

#[test]
fn a_notice_on_a_terminal_is_the_rendered_turn() {
    let roots = Roots::new();
    let listener = UnixListener::bind(roots.path("runtime").join("daemon.sock")).unwrap();
    let daemon = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut conn = Conn::new(stream);
        conn.hello(&HelloResult {
            daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
            protocol: PROTOCOL_VERSION,
            version: "0.1.0".to_owned(),
            capabilities: Capabilities::default(),
            paths: DaemonPaths::default(),
            challenge: "AAAA".to_owned(),
            prove: None,
        });
        let (id, method) = conn.request();
        let Method::ConversationHistory(params) = method else { panic!("{}", method.name()) };
        assert_eq!((params.cursor, params.limit), (None, Some(26)));
        conn.reply(id, &ConversationHistoryResult { events: wake_events(), next_cursor: None });
        let (id, method) = conn.request();
        assert!(matches!(method, Method::ConversationsRecent(_)), "{}", method.name());
        conn.reply(id, &ConversationsRecentResult::default());
        conn.drain();
    });
    let (master, slave) = pty_of(24, 60);
    let output = roots.notice(&format!("{CONVERSATION}:12-17")).stdout(slave).output().unwrap();
    daemon.join().unwrap();
    let screen = screen_of(&master);
    assert_eq!(output.status.code(), Some(0), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
    // NOTE: the terminal turns each newline into a carriage return and a newline.
    assert!(screen.contains("\u{21aa}"), "{screen:?}");
    assert!(screen.contains("\x1b[1m86\u{b0}C"), "{screen:?}");
    assert!(!screen.contains("**"), "{screen:?}");
    assert!(screen.contains("3 more rows"), "{screen:?}");
}

#[test]
fn a_notice_in_a_pipe_writes_nothing_and_exits_one() {
    let roots = Roots::new();
    // NOTE: no daemon listens: efr notice never connects off a terminal.
    let output =
        roots.notice(&format!("{CONVERSATION}:12-17")).stdout(Stdio::piped()).output().unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty(), "{}", String::from_utf8_lossy(&output.stdout));
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
}
