//! The wake of a waiting prompt (`TM-Endings` 7.2, frames 2 and 3): efrd writes a line
//! to the terminal's FIFO `notices/<tty>.wake` after each notice line, and the plugin
//! prints the rows above the prompt at once and sends the desktop notice (OSC 777) of
//! each body. No efrd runs here: the tests make the FIFO and write the lines as efrd
//! does (`crates/efr-daemon/src/notices/wake_fifo.rs`).

use std::os::fd::OwnedFd;
use std::os::unix::fs::FileTypeExt as _;
use std::path::{Path, PathBuf};

use efr_protocol::{Event, PromptSendResult};
use efr_test_daemon::{Client, ResponsesAnswer, ResponsesServer, TTY, TestDaemon, events_until};
use efr_test_support::Wait;
use pretty_assertions::assert_eq;
use rustix::fs::{Mode, OFlags};

use super::{Home, args, notice, plugin, zsh_tests_enabled};
use crate::fake_daemon::Conn;

/// Sends prompt `n` from the terminal [`TTY`] and follows its turn to the end with
/// `client`, which has no terminal: so the daemon leaves the terminal a notice.
async fn prompt_to_its_end(daemon: &TestDaemon, client: &Client, n: u128) {
    let sent: PromptSendResult = client.call(daemon.prompt(n, "say hello", TTY)).await.unwrap();
    let mut follow = daemon.follow(client, sent.conversation_id).await.unwrap();
    events_until(&mut follow, |event| matches!(event, Event::TurnCompleted { .. })).await.unwrap();
}

/// What waits in the FIFO of `fd` now.
fn drained(fd: &OwnedFd) -> String {
    let mut text = Vec::new();
    let mut buf = [0_u8; 4096];
    while let Ok(read @ 1..) = rustix::io::read(fd, &mut buf) {
        text.extend_from_slice(&buf[..read]);
    }
    String::from_utf8(text).unwrap()
}

/// efrd makes the wake FIFO of the terminal of a prompt, and after a notice line for
/// that terminal it writes a line to the FIFO: an empty one for the end of a turn that
/// a prompt started, which needs no desktop notice.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_the_daemon_makes_the_fifo_and_wakes_the_prompt_after_a_notice() {
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("Hello."));
    server.push(ResponsesAnswer::text("Hello again."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let notices = daemon.dirs().dirs().runtime().join("notices");
    let name = TTY.trim_start_matches("/dev/").replace('/', "-");
    let (file, fifo) = (notices.join(&name), notices.join(format!("{name}.wake")));
    let client = daemon.client().await.unwrap();
    prompt_to_its_end(&daemon, &client, 1).await;
    // NOTE: efrd makes the FIFO on its blocking pool and does not wait for it.
    Wait::new("the wake FIFO of the terminal")
        .until(|| std::fs::metadata(&fifo).is_ok_and(|meta| meta.file_type().is_fifo()))
        .await
        .unwrap();
    Wait::new("the notice of the first turn")
        .until(|| std::fs::read(&file).is_ok_and(|text| text.ends_with(b"\n")))
        .await
        .unwrap();
    std::fs::remove_file(&file).unwrap();
    // The plugin's open: read and write, so the FIFO never ends, and without blocking.
    let reader = rustix::fs::open(&fifo, OFlags::RDWR | OFlags::NONBLOCK, Mode::empty()).unwrap();

    prompt_to_its_end(&daemon, &client, 2).await;

    // NOTE: the start and the end of the turn change `turns.tsv`, which wakes the prompt
    // too, with an empty line.
    let mut woke = String::new();
    Wait::new("the notice and a line in the FIFO")
        .until(|| {
            woke.push_str(&drained(&reader));
            file.exists() && !woke.is_empty()
        })
        .await
        .unwrap();
    assert!(woke.chars().all(|c| c == '\n'), "no desktop notice for a prompt's turn: {woke:?}");
    let text = std::fs::read_to_string(&file).unwrap();
    assert!(text.starts_with("efr: turn finished: "), "the line came first: {text:?}");
    daemon.stop().await.unwrap();
}

/// The desktop notice that a body gives, as the terminal gets it.
fn osc(body: &str) -> String {
    format!("\x1b]777;notify;efr;{body}\x1b\\")
}

/// Makes the wake FIFO of `/dev/pts/77` under the runtime root `runtime`, as efrd does.
pub(super) fn wake_fifo(runtime: &Path) -> PathBuf {
    let dir = runtime.join("notices");
    std::fs::create_dir_all(&dir).unwrap();
    let fifo = dir.join("pts-77.wake");
    rustix::fs::mkfifoat(rustix::fs::CWD, &fifo, Mode::from_raw_mode(0o600)).unwrap();
    fifo
}

/// Runs `script` after the plugin in `zsh -f -i -c` at the terminal `/dev/pts/77`, with
/// the runtime root `runtime` and the variables `env`; returns stdout and stderr.
pub(super) fn run_at_pts_77(
    home: &Home,
    runtime: &Path,
    env: &[(&str, &str)],
    script: &str,
) -> [String; 2] {
    let full = format!("source {}\nTTY=/dev/pts/77\n{script}\n", plugin().display());
    let output = home
        .zsh()
        .env("EFR_RUNTIME_DIR", runtime)
        .envs(env.iter().copied())
        .args(["-f", "-i", "-c", &full])
        .output()
        .unwrap();
    let [stdout, stderr] =
        [output.stdout, output.stderr].map(|bytes| String::from_utf8(bytes).unwrap());
    assert!(output.status.success(), "zsh failed: {stderr}");
    [stdout, stderr]
}

#[test]
fn e2e_precmd_empties_the_fifo_shows_the_notices_and_sends_no_desktop_notice() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("runtime");
    let fifo = wake_fifo(&runtime);
    std::fs::write(runtime.join("prompt.tsv"), "mode\tauto\nnotify\ton\n").unwrap();
    let script = format!(
        "_efr_precmd\nprint -r -- \"open=[${{+_efr_wake_fd}}${{_efr_wake_fd:+yes}}]\"\n\
         print -r -- 'app: a question waits' > {fifo}\n_efr_precmd\n\
         _efr_drain_wake\nprint -r -- \"left=[$REPLY]\"",
        fifo = fifo.display()
    );
    notice(&runtime, "warning\tefr: a question waits in a conversation");

    let [shown, stderr] = run_at_pts_77(&home, &runtime, &[("TERM_PROGRAM", "ghostty")], &script);

    // NOTE: the first precmd shows the row; the second empties the FIFO with no
    // desktop notice, because the user is at the terminal.
    assert_eq!(shown, "efr: a question waits in a conversation\nopen=[1yes]\nleft=[]\n");
    assert_eq!(stderr, "");
}

#[test]
fn e2e_the_plugin_loads_without_a_fifo_and_with_an_old_prompt_file() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let script = "_efr_precmd\n_efr_precmd\n_efr_read_prompt_file\n\
                  print -r -- \"fd=[$_efr_wake_fd] notify=[$_efr_notify]\"";
    let cases = [
        // The prompt file of efrd 0.0.11 has no notify line.
        ("mode\tcautious\n", "auto"),
        ("mode\tcautious\nnotify\toff\n", "off"),
        ("mode\tcautious\nnotify\ton\n", "on"),
        ("mode\tcautious\nnotify\tloud\n", "auto"),
    ];
    for (file, notify) in cases {
        std::fs::write(runtime.join("prompt.tsv"), file).unwrap();

        let [shown, stderr] = run_at_pts_77(&home, &runtime, &[], script);

        assert_eq!(shown, format!("fd=[] notify=[{notify}]\n"), "{file:?}");
        assert_eq!(stderr, "", "{file:?}");
    }
}

#[test]
fn e2e_no_program_that_the_shell_starts_keeps_the_fifo() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("runtime");
    let fifo = wake_fifo(&runtime);
    let script = "_efr_precmd\nzstat -L +link -- /proc/$$/fd/$_efr_wake_fd\n\
                  print -r -- children:\nls -l /proc/self/fd/";

    let [shown, _] = run_at_pts_77(&home, &runtime, &[], script);

    let (shell, child) = shown.split_once("children:\n").unwrap();
    assert_eq!(shell.trim_end(), fifo.display().to_string(), "the shell reads the FIFO");
    assert!(!child.contains("pts-77.wake"), "a child holds no descriptor of it:\n{child}");
}

#[test]
fn e2e_a_nested_zsh_leaves_the_fifo_to_its_shell_and_exec_zsh_opens_it() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("runtime");
    wake_fifo(&runtime);
    let inner = |word: &str| {
        format!(
            "zsh -f -i -c 'source {}; TTY=/dev/pts/77; _efr_precmd; \
             print -r -- \"{word}=[${{_efr_wake_fd:+open}}]\"'",
            plugin().display()
        )
    };
    let script = format!(
        "_efr_precmd\nprint -r -- \"outer=[${{_efr_wake_fd:+open}}] $EFR_WAKE_TTY\"\n\
         {}\nexec {}",
        inner("nested"),
        inner("exec")
    );

    let [shown, _] = run_at_pts_77(&home, &runtime, &[], &script);

    let lines: Vec<&str> = shown.lines().collect();
    assert_eq!(lines.len(), 3, "{shown}");
    assert!(lines[0].starts_with("outer=[open] /dev/pts/77:"), "{shown}");
    assert_eq!(lines[1..], ["nested=[]", "exec=[open]"]);
}

/// Drives an interactive zsh on a pseudo-terminal with a real ZLE: it sources
/// `$EFR_SETUP` (the plugin, then the FIFO of the terminal, as efrd makes it), types a
/// half command at the waiting prompt, then writes `$EFR_ROW` to the terminal's notice
/// file and `$EFR_BODY` to its FIFO, as efrd does, waits for the row and the redrawn
/// line, and prints what the terminal showed.
const DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zpty user "TERM=xterm zsh -f -i"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
zpty -w -n user "source $EFR_SETUP"$'\r'
zpty -r user screen '*P> *' || exit 92
print -rn -- "$screen"
zpty -w -n user 'git commit -m half'
zpty -r user screen '*half*' || exit 93
print -rn -- "$screen"
name=$(<$EFR_RUNTIME_DIR/tty)
print -r -- "$EFR_ROW" >> $EFR_RUNTIME_DIR/notices/$name
print -r -- "$EFR_BODY" > $EFR_RUNTIME_DIR/notices/$name.wake
zpty -r user screen '*a question waits in*' || exit 94
print -rn -- "$screen"
zpty -r user screen '*half*' || exit 95
print -rn -- "$screen"
zpty -w -n user $'\x15exit\r'
while zpty -r user chunk; do print -rn -- "$chunk"; done
"#;

/// What the setup line of [`DRIVER`] runs in the terminal: the plugin, the terminal's
/// FIFO (zsh cannot make one, so the test runs mkfifo) and a short prompt.
const SETUP: &str = r#"source $EFR_PLUGIN
name=${${TTY#/dev/}//\//-}
mkdir -p $EFR_RUNTIME_DIR/notices
mkfifo -m 600 $EFR_RUNTIME_DIR/notices/$name.wake
print -r -- $name > $EFR_RUNTIME_DIR/tty
PS1='P> '
"#;

/// The row of a question that waits, as efrd writes it.
const QUESTION_ROW: &str =
    "warning\tefr: a question waits in \"deploy the app\" (/dev/pts/4) \u{b7} ,resume 019a9b11";

/// Variables of a terminal's environment.
type Env<'a> = &'a [(&'a str, &'a str)];

/// What a terminal showed when a notice with the body `body` came to its waiting prompt,
/// with `notify` in `prompt.tsv` (none for the default) and the variables `env`.
fn woken(notify: Option<&str>, env: Env<'_>, body: &str) -> String {
    let home = Home::new();
    let runtime = home.path().join("runtime");
    std::fs::create_dir_all(&runtime).unwrap();
    let mut prompt_file = String::from("mode\tauto\n");
    if let Some(notify) = notify {
        prompt_file.push_str(&format!("notify\t{notify}\n"));
    }
    std::fs::write(runtime.join("prompt.tsv"), prompt_file).unwrap();
    let setup = home.path().join("setup.zsh");
    std::fs::write(&setup, SETUP).unwrap();
    let output = home
        .zsh()
        .env("LANG", "C.UTF-8")
        // NOTE: set, so the plugin asks the terminal nothing at load.
        .env("EFR_TERMINAL_BG", "dark")
        .env("EFR_RUNTIME_DIR", &runtime)
        .env("EFR_PLUGIN", plugin())
        .env("EFR_SETUP", &setup)
        .env("EFR_ROW", QUESTION_ROW)
        .env("EFR_BODY", body)
        .envs(env.iter().copied())
        .args(["-f", "-c", DRIVER])
        .output()
        .unwrap();
    let screen = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}\n{screen}");
    screen
}

#[test]
fn e2e_a_notice_shows_above_the_waiting_prompt_and_the_typed_text_stays() {
    if !zsh_tests_enabled() {
        return;
    }
    let body = "app: a question waits";

    // Two questions in one wake, and the empty line of a row that needs no notice.
    let screen = woken(Some("on"), &[], &format!("{body}\n\n{body}"));

    let half = screen.find("git commit -m half").unwrap();
    let row = screen.find("efr: a question waits in \"deploy the app\"").unwrap();
    let sent = screen.find(&osc(body)).unwrap_or_else(|| panic!("no notice: {screen:?}"));
    let again = screen.rfind("P> git commit -m half").unwrap();
    assert!(half < row && row < sent && sent < again, "{screen:?}");
    // The row keeps its warning colour (16 colours: slot 3).
    assert!(screen[..sent].contains("\x1b[33mefr: a question waits in"), "{screen:?}");
    assert_eq!(screen.matches("\x1b]777;").count(), 1, "each body once: {screen:?}");
}

#[test]
fn e2e_the_desktop_notice_follows_notify_terminal() {
    if !zsh_tests_enabled() {
        return;
    }
    let body = "app: job notice turn finished";
    let ghostty = ("TERM_PROGRAM", "ghostty");
    let cases: [(&str, Option<&str>, Env<'_>, bool); 6] = [
        ("off", Some("off"), &[ghostty], false),
        ("on outside Ghostty", Some("on"), &[], true),
        ("auto in Ghostty", None, &[ghostty], true),
        ("auto outside Ghostty", None, &[], false),
        ("auto in tmux", None, &[ghostty, ("TMUX", "/tmp/tmux-1000/default,1,0")], false),
        ("auto in zellij", None, &[ghostty, ("ZELLIJ", "0")], false),
    ];
    for (case, notify, env, sends) in cases {
        let screen = woken(notify, env, body);

        assert!(screen.contains("efr: a question waits in"), "{case}: {screen:?}");
        assert_eq!(screen.contains(&osc(body)), sends, "{case}: {screen:?}");
    }
}

#[test]
fn e2e_a_body_from_the_fifo_cannot_send_an_escape() {
    if !zsh_tests_enabled() {
        return;
    }
    let long = "x".repeat(300);
    let body = format!("app: a\x1b]0;pwned\x07 question\x7f waits {long}");

    let screen = woken(Some("on"), &[], &body);

    let clean: String = format!("app: a]0;pwned question waits {long}").chars().take(200).collect();
    assert!(screen.contains(&osc(&clean)), "{screen:?}");
    assert!(!screen.contains("\x1b]0;"), "{screen:?}");
}

// --- the marked lines of efr notice (D1 of r017 slice 2, ADR 0032) -----------------

/// The conversation of the marked lines.
const MARKED: &str = "019a9b11-3d00-7a10-8b20-000000000001";

/// The plain text of the end of the job notice turn of LN7-Wake, as efrd writes it.
const WAKE_TEXT: &str = "efr: job notice turn finished (job j1): CPU monitor; ,last shows it";

/// A marked line of the notice file for the events `first` to `last`, with `text` as its
/// muted piece.
fn marked(first: u64, last: u64, text: &str) -> String {
    format!("view:{MARKED}:{first}-{last}\t\tmuted\t{text}")
}

/// The notice file of `/dev/pts/77` under the runtime root of `home` with `lines`, then
/// `_efr_print_notices` with the variables `env`: what it printed, and each `efr` call.
fn printed(home: &Home, env: &[(&str, &str)], lines: &[&str], script: &str) -> String {
    let runtime = home.path().join("runtime");
    notice(&runtime, &lines.join("\n"));
    let [shown, stderr] =
        run_at_pts_77(home, &runtime, env, &format!("{script}\n_efr_print_notices"));
    assert_eq!(stderr, "");
    shown
}

#[test]
fn e2e_marked_lines_that_follow_one_another_run_efr_notice_once() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    home.output("notice", "ROWS\n");
    let lines = [
        "efr: turn finished: deploy the app".to_owned(),
        marked(12, 17, WAKE_TEXT),
        marked(18, 18, "efr: job j2 ended"),
        marked(19, 19, "efr: job j3 ended"),
        "muted\tefr: a later line".to_owned(),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    let shown = printed(&home, &[], &lines, "");

    assert_eq!(shown, "efr: turn finished: deploy the app\nROWS\nefr: a later line\n");
    let first = format!("{MARKED}:12-17");
    let (second, third) = (format!("{MARKED}:18-18"), format!("{MARKED}:19-19"));
    assert_eq!(args(&home.calls()), [vec!["notice", &first, &second, &third]]);
}

#[test]
fn e2e_a_failed_efr_notice_prints_the_plain_text_of_each_marked_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let lines = [marked(12, 17, WAKE_TEXT), marked(18, 18, "efr: job j2 ended")];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    let shown = printed(&home, &[("FAKE_EXIT", "1")], &lines, "");

    assert_eq!(shown, format!("{WAKE_TEXT}\nefr: job j2 ended\n"));
    assert_eq!(home.calls().len(), 1);
}

#[test]
fn e2e_a_line_with_no_mark_starts_no_program() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let lines = [
        "efr: turn finished: deploy the app".to_owned(),
        "warning\tefr: a question waits".to_owned(),
        // A field that looks like a mark, with a text after it, is no mark.
        format!("view:{MARKED}:12-17\tmuted\tefr: text after the mark"),
        // Not an id, and not a range.
        "view:$(touch x):12-17\t\tmuted\tefr: no id".to_owned(),
        format!("view:{MARKED}:12-x\t\tmuted\tefr: no range"),
        format!("view:{MARKED}:12-17"),
    ];
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();

    let shown = printed(&home, &[], &lines, "");

    assert!(home.calls().is_empty(), "{:?}", args(&home.calls()));
    assert!(shown.starts_with("efr: turn finished: deploy the app\nefr: a question waits\n"));
    assert!(!home.path().join("x").exists());
}

/// `_efr_print_notices` and `_efr_print_painted` of the plugin of 0.0.16, which a shell
/// that runs it has: a line with tabs is pieces `<role><tab><text>`.
const PRINT_OF_0_0_16: &str = r#"
_efr_print_painted() {
  emulate -L zsh
  local out= REPLY
  while (( $# >= 2 )); do
    _efr_term_style $1
    if [[ -n $REPLY ]]; then
      out+=$REPLY$2$'\e[0m'
    else
      out+=$2
    fi
    shift 2
  done
  print -r -- "$out"
}
_efr_print_notices() {
  local REPLY
  _efr_notice_file || return 0
  local file=$REPLY
  [[ -s $file ]] || return 0
  local shown="$file.shown.$$"
  zf_mv -f -- "$file" "$shown" 2>/dev/null || return 0
  local -a mtime
  if (( _efr_shell_start > 0 )) && zstat -A mtime +mtime -- "$shown" 2>/dev/null \
      && (( mtime[1] < _efr_shell_start )); then
    zf_rm -f -- "$shown" 2>/dev/null
    return 0
  fi
  local line
  for line in "${(@f)$(<$shown)}"; do
    if [[ $line == *$'\t'* ]]; then
      _efr_print_painted "${(@ps:\t:)line}"
    else
      _efr_print_painted muted "$line"
    fi
  done
  zf_rm -f -- "$shown" 2>/dev/null
}
"#;

/// A shell with the plugin of 0.0.16 prints a marked line as its plain pieces: the mark
/// is a role with no text, so no id and no seq shows.
#[test]
fn e2e_the_plugin_of_0_0_16_prints_a_marked_line_as_its_plain_text() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let line = marked(12, 17, WAKE_TEXT);

    let shown = printed(&home, &[], &[&line], PRINT_OF_0_0_16);

    assert_eq!(shown, format!("{WAKE_TEXT}\n"));
    assert!(home.calls().is_empty());
}

/// Drives an interactive zsh on a pseudo-terminal of 24 rows and 60 columns, as
/// [`DRIVER`] does, with the built `efr` on `PATH`: it types a half command, writes
/// `$EFR_ROW` to the notice file and an empty line to the FIFO, waits for `$EFR_SEEN`
/// and the redrawn line, and prints what the terminal showed.
const NOTICE_DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zpty user "TERM=xterm zsh -f -i"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
zpty -w -n user "stty rows 24 columns 60; source $EFR_SETUP"$'\r'
zpty -r user screen '*P> *' || exit 92
print -rn -- "$screen"
zpty -w -n user 'git commit -m half'
zpty -r user screen '*half*' || exit 93
print -rn -- "$screen"
name=$(<$EFR_RUNTIME_DIR/tty)
print -r -- "$EFR_ROW" >> $EFR_RUNTIME_DIR/notices/$name
print -r -- > $EFR_RUNTIME_DIR/notices/$name.wake
zpty -r user screen "*$EFR_SEEN*" || exit 94
print -rn -- "$screen"
zpty -r user screen '*half*' || exit 95
print -rn -- "$screen"
zpty -w -n user $'\x15exit\r'
while zpty -r user chunk; do print -rn -- "$chunk"; done
"#;

/// The events of the turn of LN7-Wake "Finished" from seq 12 on.
fn wake_events() -> Vec<efr_protocol::EventEnvelope> {
    let start: jiff::Timestamp = "2026-12-14T14:02:00Z".parse().unwrap();
    efr_test_support::design::turns::wake(
        MARKED.parse().unwrap(),
        Some(efr_test_support::design::turns::WAKE_FINISHED),
    )
    .into_iter()
    .zip(12..)
    .map(|((millis, event), seq)| efr_protocol::EventEnvelope {
        seq: efr_protocol::Seq::new(seq),
        conversation_id: None,
        at: start + jiff::SignedDuration::from_millis(millis),
        event,
    })
    .collect()
}

/// The conversations of `conversations.recent`: the one of the marked lines, titled.
fn recent_rows() -> efr_protocol::ConversationsRecentResult {
    use efr_protocol::{
        ConversationStatus, ConversationSummary, ConversationsRecentResult, RecentConversation,
        RouteScope, Seq,
    };
    let at: jiff::Timestamp = "2026-12-14T14:02:00Z".parse().unwrap();
    let summary = ConversationSummary {
        id: MARKED.parse().unwrap(),
        title: Some("watch the CPU temperature while the release builds".to_owned()),
        status: ConversationStatus::Idle,
        attention: None,
        created_at: at,
        updated_at: at,
        last_seq: Seq::new(17),
        cwd: None,
        scope: None,
        tty: None,
    };
    let row = RecentConversation {
        summary,
        route: RouteScope::Outside,
        project: None,
        turns: 2,
        open_in: None,
        here: false,
    };
    ConversationsRecentResult { scope: None, current: None, conversations: vec![row] }
}

/// What a terminal of 24 rows and 60 columns showed when the marked line of the turn of
/// LN7-Wake came to its waiting prompt, with the built `efr` and a fake daemon that
/// runs `serve` after its hello; waits for `seen` above the prompt.
fn woken_by_efr(seen: &str, serve: impl FnOnce(&mut Conn) + Send + 'static) -> String {
    let home = Home::new();
    let efr = home.path().join("bin/efr");
    std::fs::remove_file(&efr).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_efr"), &efr).unwrap();
    let root = |name: &str| {
        let dir = home.path().join(name);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    };
    let runtime = root("runtime");
    std::fs::write(runtime.join("prompt.tsv"), "mode\tauto\nnotify\toff\n").unwrap();
    let listener = std::os::unix::net::UnixListener::bind(runtime.join("daemon.sock")).unwrap();
    let daemon = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut conn = Conn::new(stream);
        conn.hello(&efr_protocol::HelloResult {
            daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
            protocol: efr_protocol::PROTOCOL_VERSION,
            version: "0.1.0".to_owned(),
            capabilities: efr_protocol::Capabilities::default(),
            paths: efr_protocol::DaemonPaths::default(),
            challenge: "AAAA".to_owned(),
            prove: None,
        });
        serve(&mut conn);
    });
    let setup = home.path().join("setup.zsh");
    std::fs::write(&setup, SETUP).unwrap();
    let output = home
        .zsh()
        .env("LANG", "C.UTF-8")
        .env("EFR_TERMINAL_BG", "dark")
        .env("EFR_RUNTIME_DIR", &runtime)
        .env("EFR_CONFIG_DIR", root("config"))
        .env("EFR_DATA_DIR", root("data"))
        .env("EFR_STATE_DIR", root("state"))
        .env("EFR_PLUGIN", plugin())
        .env("EFR_SETUP", &setup)
        .env("EFR_ROW", marked(12, 17, WAKE_TEXT))
        .env("EFR_SEEN", seen)
        .args(["-f", "-c", NOTICE_DRIVER])
        .output()
        .unwrap();
    daemon.join().unwrap();
    let screen = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}\n{screen}");
    screen
}

/// The rows above a waiting prompt come from `efr notice` on the terminal: the head row
/// cut to 60 columns, the answer rendered (bold, no `**`) and cut to 6 rows on 24 rows,
/// then the done row; the typed text stays on the prompt line.
#[test]
fn e2e_efr_notice_writes_the_turn_above_the_waiting_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let screen = woken_by_efr("more rows", |conn| {
        let (id, method) = conn.request();
        assert!(
            matches!(method, efr_protocol::Method::ConversationHistory(_)),
            "{}",
            method.name()
        );
        let page =
            efr_protocol::ConversationHistoryResult { events: wake_events(), next_cursor: None };
        conn.reply(id, &page);
        let (id, _) = conn.request();
        conn.reply(id, &recent_rows());
        conn.drain();
    });

    let half = screen.find("git commit -m half").unwrap();
    let head = screen.find("\u{21aa}").unwrap_or_else(|| panic!("no head row: {screen:?}"));
    let again = screen.rfind("P> git commit -m half").unwrap();
    assert!(half < head && head < again, "{screen:?}");
    let rows = &screen[head..again];
    assert!(rows.contains("job j1 (watch the CPU"), "{rows:?}");
    assert!(rows.contains("a job notice turn (not you)"), "{rows:?}");
    assert!(rows.contains("\x1b[1m86\u{b0}C"), "{rows:?}");
    assert!(!rows.contains("**"), "{rows:?}");
    assert!(rows.contains("3 more rows"), "{rows:?}");
    assert!(!rows.contains(WAKE_TEXT), "{rows:?}");
}

/// A daemon that does not answer: `efr notice` ends at its deadline of 1 s and writes
/// nothing, so the plugin prints the plain text; the typed text stays.
#[test]
fn e2e_a_slow_efr_notice_ends_at_its_deadline_with_the_plain_text() {
    if !zsh_tests_enabled() {
        return;
    }
    let started = std::time::Instant::now();
    // NOTE: the end of the plain text: `(job j1)` would be a group in the pattern of
    // the driver.
    let screen = woken_by_efr("CPU monitor; ,last shows it", |conn| {
        let _ = conn.request();
        conn.drain();
    });

    assert!(started.elapsed() < std::time::Duration::from_secs(10), "{:?}", started.elapsed());
    let row = screen.find(WAKE_TEXT).unwrap();
    let again = screen.rfind("P> git commit -m half").unwrap();
    assert!(row < again, "{screen:?}");
    assert!(!screen.contains("\u{21aa}"), "{screen:?}");
}
