//! The zsh plugin, `shell/zsh/efr.plugin.zsh`, against a fake `efr` that records its
//! command line as `/proc` shows it to every local user, and the variables the plugin
//! hands over: what the `,` commands pass, the last command line above all.
//!
//! These tests need zsh and run only with `EFR_TEST_ZSH=1`. zsh starts with `-f`, a
//! cleared environment and a temporary `HOME`, so no startup file of the real user runs.
//! The plugin's hooks are called directly, in the order zsh calls them around a line.
//! One test puts the built `efr` in the fake's place, in front of a `TestDaemon`, and
//! one compares the plugin's runtime root with the one the built `efr paths` finds.

use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};

use assert_cmd::Command;
use efr_protocol::{Event, PromptSendResult};
use efr_test_daemon::{ResponsesAnswer, ResponsesServer, TTY, TestDaemon, events_until};
use efr_test_support::Wait;
use pretty_assertions::assert_eq;

/// A fake `efr` that records each call under `$EFR_ARGS.<n>`: its command line from
/// `/proc`, NUL-separated, then the variables the plugin hands over, each prefixed
/// `set:` or `unset:`. It prints `$EFR_ARGS.out.<first argument><second argument>` when
/// that file exists, such as `args.out.clip--wait` for `efr clip --wait`, else
/// `$EFR_ARGS.out.<first argument>` when that file exists, such as `args.out.settings`
/// for `efr settings`. The first call copies
/// `$EFR_ARGS.draft`, when it exists, to `$EFR_DRAFT_FILE`, as efr hands back the text
/// of its input row. The first call with `$EFR_MODE_FILE` moves `$EFR_ARGS.mode`, when it
/// exists, there, as efr hands over the mode of the conversation. Before it prints, it
/// writes `$EFR_ARGS.tty.<first argument><second argument>`, when that file exists, to
/// its terminal, so a test sees what the terminal showed before the call ended. The
/// record file is written last,
/// because its existence numbers the calls. It exits with 2 when one of its arguments
/// is a line of `$EFR_ARGS.refuse`, as efr refuses a value, and otherwise with
/// `$FAKE_EXIT` (0 when unset).
const FAKE_EFR: &str = r#"#!/bin/sh
n=0
while [ -e "$EFR_ARGS.$n" ]; do n=$((n + 1)); done
record="$EFR_ARGS.$n"
cat /proc/$$/cmdline > "$record.cmdline"
if [ "$n" = 0 ] && [ -f "$EFR_ARGS.draft" ] && [ -n "$EFR_DRAFT_FILE" ]; then
  mkdir -p "${EFR_DRAFT_FILE%/*}" && cat "$EFR_ARGS.draft" > "$EFR_DRAFT_FILE"
fi
if [ -f "$EFR_ARGS.mode" ] && [ -n "$EFR_MODE_FILE" ]; then
  mkdir -p "${EFR_MODE_FILE%/*}" && mv "$EFR_ARGS.mode" "$EFR_MODE_FILE"
fi
for var in EFR_CONTEXT EFR_LAST_COMMAND EFR_RECENT_COMMANDS EFR_PROMPT EFR_MODE EFR_MODEL EFR_EFFORT EFR_DRAFT_FILE EFR_MODE_FILE EFR_CORNER EFR_SHOWN_MODE EFR_RESUME_WORDS EFR_QUEUED_PROMPTS EFR_CLIP_EVENT EFR_TERMINAL_MODEL; do
  eval "isset=\${$var+x} value=\${$var-}"
  if [ -n "$isset" ]; then printf 'set:%s' "$value"; else printf unset:; fi > "$record.$var"
done
if [ -f "$EFR_ARGS.tty.$1$2" ]; then cat "$EFR_ARGS.tty.$1$2" > /dev/tty; fi
if [ -f "$EFR_ARGS.out.$1$2" ]; then cat "$EFR_ARGS.out.$1$2"; elif [ -f "$EFR_ARGS.out.$1" ]; then cat "$EFR_ARGS.out.$1"; fi
: > "$record"
if [ -f "$EFR_ARGS.refuse" ]; then
  for arg in "$@"; do
    if grep -qxF -e "$arg" "$EFR_ARGS.refuse"; then exit 2; fi
  done
fi
exit "${FAKE_EXIT:-0}"
"#;

/// One call of the fake `efr`.
#[derive(Debug, Clone)]
struct Call {
    /// The arguments after the program, as `/proc/<pid>/cmdline` lists them.
    args: Vec<String>,
    /// The whole command line as other users see it.
    cmdline: String,
    context: Option<String>,
    last_command: Option<String>,
    recent_commands: Option<String>,
    prompt: Option<String>,
    /// The terminal's turn settings, as the plugin handed them over.
    mode: Option<String>,
    model: Option<String>,
    effort: Option<String>,
    /// Where efr hands back the text of its input row.
    draft_file: Option<String>,
    /// Where efr hands over the mode of the conversation.
    mode_file: Option<String>,
    /// `1` when the prompt has efr's corner, else `0`.
    corner: Option<String>,
    /// The mode that the corner showed when the command ran.
    shown_mode: Option<String>,
    /// The words of `,resume`.
    resume_words: Option<String>,
    /// The prompts to queue behind the prompt, one per line.
    queued_prompts: Option<String>,
    /// The paste event that `efr clip` reads.
    clip_event: Option<String>,
    /// The `,model` pick of the terminal, which the plugin exports for `efr models`.
    terminal_model: Option<String>,
}

impl Call {
    fn read(record: &Path) -> Call {
        let cmdline = std::fs::read_to_string(format!("{}.cmdline", record.display())).unwrap();
        // `/bin/sh <path to efr> <args>...`, each ended by a NUL.
        let words: Vec<String> = cmdline.split_terminator('\0').map(str::to_owned).collect();
        assert!(words.len() >= 2 && words[1].ends_with("/efr"), "{words:?}");
        let var = |name: &str| {
            let text = std::fs::read_to_string(format!("{}.{name}", record.display())).unwrap();
            match text.strip_prefix("set:") {
                Some(value) => Some(value.to_owned()),
                None => {
                    assert_eq!(text, "unset:");
                    None
                }
            }
        };
        Call {
            args: words[2..].to_vec(),
            cmdline: cmdline.replace('\0', " "),
            context: var("EFR_CONTEXT"),
            last_command: var("EFR_LAST_COMMAND"),
            recent_commands: var("EFR_RECENT_COMMANDS"),
            prompt: var("EFR_PROMPT"),
            mode: var("EFR_MODE"),
            model: var("EFR_MODEL"),
            effort: var("EFR_EFFORT"),
            draft_file: var("EFR_DRAFT_FILE"),
            mode_file: var("EFR_MODE_FILE"),
            corner: var("EFR_CORNER"),
            shown_mode: var("EFR_SHOWN_MODE"),
            resume_words: var("EFR_RESUME_WORDS"),
            queued_prompts: var("EFR_QUEUED_PROMPTS"),
            clip_event: var("EFR_CLIP_EVENT"),
            terminal_model: var("EFR_TERMINAL_MODEL"),
        }
    }

    /// The shell context the call carried, which never holds the last command.
    fn context(&self) -> serde_json::Value {
        let context: serde_json::Value =
            serde_json::from_str(self.context.as_deref().unwrap()).unwrap();
        assert!(context.get("last_command").is_none(), "the context never carries it: {context}");
        context
    }

    fn last_status(&self) -> serde_json::Value {
        self.context()["last_status"].clone()
    }

    /// The last command, where an empty variable means none, as `efr` reads it.
    fn last_command(&self) -> Option<&str> {
        self.last_command.as_deref().filter(|line| !line.is_empty())
    }

    /// The recent commands, oldest first, where an empty variable means none, as `efr`
    /// reads it. Each one must be a JSON object with its command.
    fn recent(&self) -> Vec<serde_json::Value> {
        let Some(text) = self.recent_commands.as_deref().filter(|text| !text.is_empty()) else {
            return Vec::new();
        };
        let recent: Vec<serde_json::Value> = serde_json::from_str(text).unwrap();
        assert!(recent.iter().all(|entry| entry["command"].is_string()), "{text}");
        recent
    }

    /// The command lines of [`Call::recent`].
    fn recent_lines(&self) -> Vec<String> {
        self.recent().iter().map(|entry| entry["command"].as_str().unwrap().to_owned()).collect()
    }

    /// The mode, model and effort as `efr` reads them: an empty variable is none.
    fn settings(&self) -> [Option<&str>; 3] {
        [&self.mode, &self.model, &self.effort]
            .map(|value| value.as_deref().filter(|value| !value.is_empty()))
    }
}

fn plugin() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell/zsh/efr.plugin.zsh")
}

#[expect(clippy::print_stderr, reason = "a skipped test says why")]
fn zsh_tests_enabled() -> bool {
    let enabled = efr_stdx::env::flag(efr_stdx::env::Var::TestZsh).unwrap_or(false);
    if !enabled {
        eprintln!("skipped: set EFR_TEST_ZSH=1 to run the tests that need zsh");
    }
    enabled
}

/// A temporary home with the fake `efr` in its `bin`.
struct Home {
    dir: tempfile::TempDir,
}

impl Home {
    fn new() -> Home {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir(&bin).unwrap();
        let efr = bin.join("efr");
        std::fs::write(&efr, FAKE_EFR).unwrap();
        std::fs::set_permissions(&efr, std::fs::Permissions::from_mode(0o755)).unwrap();
        Home { dir }
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn records(&self) -> PathBuf {
        self.path().join("args")
    }

    /// `zsh -f` with a cleared environment that knows only this home and the fake
    /// `efr`.
    fn zsh(&self) -> Command {
        let mut command = Command::new("zsh");
        command
            .env_clear()
            .env("HOME", self.path())
            .env("PATH", format!("{}:/usr/bin:/bin", self.path().join("bin").display()))
            .env("TERM", "dumb")
            .env("XDG_RUNTIME_DIR", self.path())
            .env("EFR_ARGS", self.records())
            .current_dir(self.path());
        command
    }

    /// Every `efr` call so far, oldest first.
    fn calls(&self) -> Vec<Call> {
        (0..)
            .map(|n| PathBuf::from(format!("{}.{n}", self.records().display())))
            .take_while(|path| path.exists())
            .map(|path| Call::read(&path))
            .collect()
    }
}

/// Runs `script` in `zsh -f -i -c` with the plugin sourced, and returns its stdout.
fn run_in(home: &Home, script: &str) -> String {
    let full = format!("source {}\n{script}\n", plugin().display());
    let output = home.zsh().args(["-f", "-i", "-c", &full]).output().unwrap();
    assert!(output.status.success(), "zsh failed: {}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

/// Runs `script` in an interactive zsh with the plugin sourced, and returns every
/// `efr` call.
fn run(script: &str) -> Vec<Call> {
    let home = Home::new();
    run_in(&home, script);
    home.calls()
}

/// Drives an interactive `zsh -f -i` on a pseudo-terminal from zsh's own zpty
/// module, so ZLE reads every key as it does for a person and the plugin's widgets
/// run for real. `$EFR_KEYS` is typed in one go, with `<C-Space>` standing for the
/// NUL byte that Ctrl+Space sends; the driver prints what the terminal showed.
const DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zpty user "TERM=${EFR_TEST_TERM:-xterm} zsh -f -i"
# ZLE turns bracketed paste on once it reads keys in raw mode; keys typed earlier
# would meet a terminal that still edits lines itself.
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
nul=$'\0'
zpty -w -n user "${EFR_KEYS//'<C-Space>'/$nul}"
while zpty -r user chunk; do print -rn -- "$chunk"; done
"#;

/// Types `lines` into an interactive zsh after a line that sources the plugin, each
/// line ended by Enter and the last followed by `exit`, and returns what the terminal
/// showed.
fn type_lines(home: &Home, lines: &[&str]) -> String {
    type_lines_with(home, &[], lines)
}

/// The environment of a terminal in a UTF-8 locale, where the sticky indicator is the
/// robot. The other tests run in the C locale.
const UTF8: &[(&str, &str)] = &[("LANG", "C.UTF-8")];

/// As [`type_lines`], with the variables `env` added to the shell's environment.
fn type_lines_with(home: &Home, env: &[(&str, &str)], lines: &[&str]) -> String {
    let mut keys = format!("source {}\r", plugin().display());
    for line in lines {
        keys.push_str(line);
        keys.push('\r');
    }
    // `!exit` is never read unless sticky mode wrongly stayed on and sent `exit` to the
    // agent; then it ends the shell instead of leaving the test waiting.
    keys.push_str("exit\r!exit\r");
    let output = home
        .zsh()
        .envs(env.iter().copied())
        .env("EFR_KEYS", keys)
        .args(["-f", "-c", DRIVER])
        .output()
        .unwrap();
    let screen = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}\n{screen}");
    screen
}

/// `text` as one single-quoted zsh word.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[test]
fn e2e_a_prompt_carries_the_last_command_on_its_own() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        _efr_preexec 'make -j8 test'
        (exit 2); _efr_precmd
        , why did it fail
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    assert_eq!(call.args, ["send"]);
    assert_eq!(call.last_command(), Some("make -j8 test"));
    assert_eq!(call.last_status(), 2);
    assert_eq!(call.prompt.as_deref(), Some("why did it fail"));
}

#[test]
fn e2e_no_typed_text_reaches_the_command_line_of_efr() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    run_in(
        &home,
        r#"
        _efr_preexec 'export TOKEN=s3cret-token'
        true; _efr_precmd
        , why is s3cret-prompt slow
        ,new start s3cret-new
        ,! steer s3cret-steer
        efr leftover ${+EFR_CONTEXT} ${+EFR_LAST_COMMAND} ${+EFR_PROMPT} ${+EFR_RECENT_COMMANDS}
    "#,
    );
    let calls = home.calls();
    let commands: Vec<&[String]> = calls.iter().map(|call| call.args.as_slice()).collect();
    assert_eq!(commands[..3], [&["send"][..], &["new"][..], &["send", "--steer"][..]]);
    for call in &calls {
        assert!(!call.cmdline.contains("s3cret"), "readable by every user: {call:?}");
    }
    assert_eq!(calls[0].prompt.as_deref(), Some("why is s3cret-prompt slow"));
    assert_eq!(calls[0].last_command(), Some("export TOKEN=s3cret-token"));
    assert_eq!(calls[0].recent_lines(), ["export TOKEN=s3cret-token"]);
    assert_eq!(calls[1].prompt.as_deref(), Some("start s3cret-new"));
    assert_eq!(calls[2].prompt.as_deref(), Some("steer s3cret-steer"));
    assert!(calls[2].context.as_deref().unwrap().contains("\"pwd\""));
    // The variables lived only in the environment of each efr: the shell has none of
    // them, and the next command inherits none.
    let leftover = &calls[3];
    assert_eq!(leftover.args, ["leftover", "0", "0", "0", "0"]);
    assert_eq!(
        (&leftover.context, &leftover.last_command, &leftover.prompt, &leftover.recent_commands),
        (&None, &None, &None, &None)
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_the_built_efr_answers_a_prompt_that_the_plugin_hands_over() {
    if !zsh_tests_enabled() {
        return;
    }
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("Hello from **efr**."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    let home = Home::new();
    let efr = home.path().join("bin/efr");
    std::fs::remove_file(&efr).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_efr"), &efr).unwrap();
    let dirs = daemon.dirs().dirs();
    let script = format!(
        "source {}\n_efr_preexec 'git fetch'\n(exit 1); _efr_precmd\n\
         _efr_preexec 'git status'\ntrue; _efr_precmd\n, say hello\n",
        plugin().display()
    );
    let mut zsh = home.zsh();
    zsh.env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime())
        .current_dir(daemon.cwd())
        .args(["-f", "-i", "-c", &script]);

    // Off the runtime's workers, which must keep serving the daemon.
    let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), "Hello from **efr**.");
    let [request] = server.received().try_into().unwrap();
    let input = request.body["input"].to_string();
    assert!(input.contains("say hello"), "{input}");
    assert!(input.contains("The user's last command was `git status`"), "{input}");
    assert!(input.contains("oldest first:\\n- `git fetch` (status 1, ended just now"), "{input}");
    daemon.stop().await.unwrap();
}

#[test]
fn e2e_an_exported_variable_of_the_shell_never_joins_a_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        export EFR_LAST_COMMAND='stale line' EFR_PROMPT='stale prompt'
        export EFR_RECENT_COMMANDS='[{"command":"stale"}]'
        , fresh prompt
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    assert_eq!(call.prompt.as_deref(), Some("fresh prompt"));
    assert_eq!(call.last_command(), None, "{call:?}");
    assert_eq!(call.recent(), Vec::<serde_json::Value>::new(), "{call:?}");
}

#[test]
fn e2e_plugin_lines_are_not_the_last_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        _efr_preexec 'cargo build'
        (exit 101); _efr_precmd
        _efr_preexec ', why'
        , why
        _efr_precmd
        _efr_preexec '  ,new start over'
        ,new start over
        (exit 0); _efr_precmd
        , and now
    "#);
    assert_eq!(calls.len(), 3, "{calls:?}");
    for call in &calls {
        assert_eq!(call.last_command(), Some("cargo build"), "{call:?}");
        // The status goes with the command, not with the efr call in between.
        assert_eq!(call.last_status(), 101, "{call:?}");
    }
    assert_eq!(calls[1].args, ["new"]);
}

#[test]
fn e2e_without_a_shell_command_there_is_no_last_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run("(exit 3); , hello");
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    assert_eq!(call.last_command(), None);
    assert_eq!(call.last_status(), 3);
}

#[test]
fn e2e_a_steer_carries_no_last_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        _efr_preexec 'ls'
        true; _efr_precmd
        ,! use the other file
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    assert_eq!(call.args, ["send", "--steer"]);
    assert_eq!(call.last_command(), None);
    assert_eq!(call.recent_lines(), Vec::<String>::new());
    assert_eq!(call.prompt.as_deref(), Some("use the other file"));
}

#[test]
fn e2e_a_prompt_carries_the_recent_commands_of_the_terminal() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    run_in(
        &home,
        r#"
        _efr_preexec 'git pull'
        true; _efr_precmd
        mkdir -p sub && cd sub
        _efr_preexec ' export TOKEN=s3cret'
        true; _efr_precmd
        _efr_preexec 'efr diff --stat'
        true; _efr_precmd
        _efr_preexec ', why'
        , why
        _efr_precmd
        _efr_preexec '  ,new start over'
        ,new start over
        _efr_precmd
        cd ..
        _efr_preexec 'make test'
        _efr_running_start=$(( EPOCHREALTIME - 2.5 ))
        (exit 2); _efr_precmd
        , why did it fail
    "#,
    );
    let calls = home.calls();
    assert_eq!(calls.len(), 3, "{calls:?}");
    // The plugin lines, efr's own command and the line with a blank in front never
    // join; each prompt hands over the list as it stands.
    assert_eq!(calls[0].recent_lines(), ["git pull"]);
    assert_eq!(calls[1].recent_lines(), ["git pull"]);
    let last = &calls[2];
    assert_eq!(last.recent_lines(), ["git pull", "make test"]);
    assert!(!last.cmdline.contains("git pull"), "{}", last.cmdline);
    let recent = last.recent();
    let home_dir = std::fs::canonicalize(home.path()).unwrap();
    assert_eq!(recent[0]["status"], 0);
    assert_eq!(recent[1]["status"], 2);
    assert_eq!(recent[1]["cwd"], home_dir.display().to_string());
    assert!(recent[1]["ended"].as_i64().unwrap() > 1_700_000_000, "{recent:?}");
    let ms = recent[1]["duration_ms"].as_u64().unwrap();
    assert!((2_400..60_000).contains(&ms), "{ms}");
    assert!(!last.recent_commands.as_deref().unwrap().contains("s3cret"));
}

#[test]
fn e2e_a_line_with_a_blank_in_front_is_never_the_last_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    run_in(
        &home,
        r#"
        _efr_preexec 'git pull'
        true; _efr_precmd
        _efr_preexec ' export TOKEN=s3cret'
        true; _efr_precmd
        , what now
    "#,
    );
    let calls = home.calls();
    assert_eq!(calls.len(), 1, "{calls:?}");
    // Neither the private line nor the line before it counts as the last command.
    assert_eq!(calls[0].last_command(), None);
    assert_eq!(calls[0].recent_lines(), ["git pull"]);
    assert!(!calls[0].cmdline.contains("s3cret"), "{}", calls[0].cmdline);
}

#[test]
fn e2e_the_recent_commands_keep_the_newest_ten_and_their_text_as_typed() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        for n in {1..11}; do _efr_preexec "echo $n"; true; _efr_precmd; done
        _efr_preexec $'for f in *; do
  print -r -- "$f" \\ \'x\'
 done'
        true; _efr_precmd
        , go
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    let lines = call.recent_lines();
    assert_eq!(lines.len(), 10, "{lines:?}");
    assert_eq!(lines[0], "echo 3");
    assert_eq!(lines[9], "for f in *; do\n  print -r -- \"$f\" \\ 'x'\n done");
}

#[test]
fn e2e_a_huge_command_line_is_cut_and_a_prompt_still_reaches_efr() {
    if !zsh_tests_enabled() {
        return;
    }
    // NOTE: Linux refuses to start a program with one variable of more than 128 KiB.
    let calls = run(r#"
        _efr_preexec "${(l:200000::x:)}"
        true; _efr_precmd
        , hi
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    assert_eq!(call.prompt.as_deref(), Some("hi"));
    assert_eq!(call.last_command(), Some("x".repeat(2_000).as_str()));
    assert_eq!(call.recent_lines(), ["x".repeat(2_000)]);
}

#[test]
fn e2e_the_oldest_recent_commands_go_when_their_json_is_too_long() {
    if !zsh_tests_enabled() {
        return;
    }
    // Each line of 2,000 control characters is 12,000 bytes as JSON: ten of them are
    // more than the 64 KiB that the plugin hands over.
    let calls = run(r#"
        line=; repeat 2000 line+=$'\1'
        for n in {0..9}; do _efr_preexec "$n$line"; true; _efr_precmd; done
        , hi
    "#);
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    let json = call.recent_commands.as_deref().unwrap();
    assert!(json.len() <= 65_536, "{}", json.len());
    let firsts: Vec<String> =
        call.recent_lines().iter().map(|line| line.chars().take(1).collect()).collect();
    assert_eq!(firsts, ["5", "6", "7", "8", "9"], "the newest stay, in their order");
}

#[test]
fn e2e_compact_hands_its_focus_over_as_the_prompt_and_nothing_of_a_turn() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        _efr_turn_mode=auto _efr_turn_model=gpt-5.4 _efr_turn_effort=high
        _efr_preexec 'make test'
        false; _efr_precmd
        ,compact the failing test
        ,compact
    "#);
    let [focused, bare] = calls.as_slice() else { panic!("two calls expected: {calls:?}") };
    assert_eq!(focused.args, ["compact"]);
    assert_eq!(focused.prompt.as_deref(), Some("the failing test"));
    assert!(!focused.cmdline.contains("failing"), "{}", focused.cmdline);
    assert_eq!(focused.last_command(), None);
    assert_eq!(focused.recent_lines(), Vec::<String>::new());
    assert_eq!(focused.settings(), [None, None, None], "the conversation's model compacts");
    assert!(focused.context()["pwd"].is_string(), "{:?}", focused.context);
    assert_eq!(bare.args, ["compact"]);
    assert_eq!(bare.prompt.as_deref(), Some(""));
}

#[test]
fn e2e_a_focus_typed_at_a_terminal_reaches_efr_as_typed_and_a_typo_stays() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // Ctrl+U clears the line that the typo left, so `exit` starts an empty line.
    let screen = type_lines(
        &home,
        &[",compact keep 'quotes', $HOME, * and !! as they are", ",compact", ",compcat x", "\x15"],
    );
    assert!(screen.contains("efr: ,compcat is no command; did you mean ,compact?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["compact"], vec!["compact"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("keep 'quotes', $HOME, * and !! as they are"));
    assert_eq!(calls[1].prompt.as_deref(), Some(""));
}

#[test]
fn e2e_the_hooks_are_registered_once_even_when_sourced_twice() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(&format!(
        r#"
        _efr_preexec 'uptime'
        true; _efr_precmd
        source {}
        efr hooks ${{#${{(M)preexec_functions:#_efr_preexec}}}} ${{#${{(M)precmd_functions:#_efr_precmd}}}} ${{#${{(M)zshaddhistory_functions:#_efr_add_history}}}} "$_efr_last_command"
    "#,
        plugin().display()
    ));
    let [call] = calls.as_slice() else { panic!("one call expected: {calls:?}") };
    // One preexec, one precmd and one history hook, and the remembered command survived.
    assert_eq!(call.args, ["hooks", "1", "1", "1", "uptime"]);
}

/// Prompts that zsh would read as shell syntax if the plugin did not quote them.
const SHELL_SYNTAX: [&str; 10] = [
    "what is using port 8080?",
    "list the *.log files",
    "files > 1MB",
    "explain this; rm -rf build",
    "what's this",
    "run !make again",
    "why does it fail!?",
    "what does !! do",
    "count lines | sort",
    "a  b",
];

#[test]
fn e2e_a_prompt_typed_at_a_terminal_reaches_efr_as_typed() {
    if !zsh_tests_enabled() {
        return;
    }
    // At a terminal zsh also expands history, so a `!` must survive that too.
    let home = Home::new();
    let lines: Vec<String> = SHELL_SYNTAX.iter().map(|prompt| format!(", {prompt}")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    type_lines(&home, &lines);
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    let expected: Vec<Option<String>> =
        SHELL_SYNTAX.iter().map(|prompt| Some((*prompt).to_owned())).collect();
    assert_eq!(prompts, expected);
}

/// What zsh-autosuggestions does on every prompt: it rebinds each widget of type
/// "builtin" to a wrapper that calls `zle .<name>`. Only real builtins have a dot name,
/// so a widget that merely aliases a builtin breaks under it.
const REBIND_BUILTINS_LIKE_AUTOSUGGESTIONS: &str = r#"for w in ${(k)widgets}; do [[ $widgets[$w] == builtin && $w != .* ]] || continue; eval "_sim_orig_$w() { zle .$w }"; zle -N "$w" "_sim_orig_$w"; done"#;

#[test]
fn e2e_enter_works_after_a_plugin_rebinds_the_builtin_widgets() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(
        &home,
        &[
            REBIND_BUILTINS_LIKE_AUTOSUGGESTIONS,
            ", what is in this directory?",
            "echo still-typing",
        ],
    );
    assert!(!screen.contains("No such widget"), "{screen}");
    assert!(screen.contains("still-typing"), "{screen}");
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some("what is in this directory?".to_owned())]);
}

#[test]
fn e2e_a_typed_prompt_stays_as_typed_on_screen_and_in_history() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let prompt = "what's in /etc? list it; then | sort $HOME";
    let screen = type_lines(&home, &[&format!(", {prompt}"), "fc -ln -1 > history.txt"]);
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some(prompt.to_owned())]);
    // No quoting ever reaches the screen or the history.
    assert!(!screen.contains(r"what\'s") && !screen.contains(r"\ "), "{screen}");
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), format!(", {prompt}"));
}

#[test]
fn e2e_a_prompt_line_leaves_the_users_own_options_as_they_were() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let save = r#"print -r -- "$options[interactivecomments] $options[banghist]" >> options.txt"#;
    type_lines(
        &home,
        &[
            "setopt interactive_comments",
            ", one",
            save,
            "unsetopt interactive_comments",
            ", two",
            save,
        ],
    );
    let saved = std::fs::read_to_string(home.path().join("options.txt")).unwrap();
    assert_eq!(saved.lines().collect::<Vec<_>>(), ["on on", "off on"]);
    assert_eq!(home.calls().len(), 2);
}

#[test]
fn e2e_precmd_shows_the_cursor_after_a_line_that_ran_efr_and_only_on_a_terminal() {
    if !zsh_tests_enabled() {
        return;
    }
    // Not a terminal: precmd writes nothing, but it still forgets the call.
    let home = Home::new();
    let out = run_in(
        &home,
        r#"
        , hello
        print -r -- "called=$_efr_called"
        _efr_precmd
        print -r -- "called=$_efr_called"
        true; _efr_precmd
    "#,
    );
    assert_eq!(out, "called=1\ncalled=0\n");
    // At a terminal, the line after a prompt gets the cursor back once.
    let shown = |lines: &[&str]| {
        let screen = type_lines(&Home::new(), lines);
        screen.matches("\x1b[?25h").count()
    };
    assert_eq!(shown(&[", hello", "true"]), shown(&["true", "true"]) + 1);
}

#[test]
fn e2e_a_prompt_over_several_lines_never_runs_its_later_lines() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // ESC Return inserts a newline into the line being edited. interactive_comments is on,
    // the setting under which a comment would end at the newline and run the next line.
    type_lines(&home, &["setopt interactive_comments", ", first line\u{1b}\rtouch ran-marker"]);
    assert!(!home.path().join("ran-marker").exists(), "the second line ran as a command");
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some("first line\ntouch ran-marker".to_owned())]);
}

#[test]
fn e2e_sticky_mode_shows_its_indicator_without_changing_the_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(
        &home,
        &[
            r#"print -r -- "$PROMPT" > before.txt"#,
            "<C-Space>",
            r#"!print -r -- "$PROMPT" > during.txt"#,
            "<C-Space>",
        ],
    );
    let before = std::fs::read_to_string(home.path().join("before.txt")).unwrap();
    let during = std::fs::read_to_string(home.path().join("during.txt")).unwrap();
    assert_eq!(before, during, "sticky mode must not change PROMPT");
    // The marker is drawn while sticky mode is on: `*` in the C locale. The raw bytes
    // cannot show it next to the typed text: ZLE writes a key, steps back and writes it
    // again with colour. (`plugin/look.rs` checks the screen against the design.)
    // No typed line holds a `*`, so the one on the screen is the marker.
    assert!(screen.contains('*'), "{screen}");
    assert!(home.calls().is_empty(), "{:?}", home.calls());
}

#[test]
fn e2e_in_sticky_mode_a_prompt_line_starts_with_the_marker_instead_of_a_comma() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let prompt = "what's up? *glob* ; | > x";
    let screen = type_lines_with(
        &home,
        UTF8,
        &["<C-Space>", prompt, "!fc -ln -1 > history.txt", "<C-Space>"],
    );
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some(prompt.to_owned())]);
    assert!(!home.path().join("x").exists(), "the prompt ran as shell syntax");
    // History keeps the line that ran, which the screen showed all along: the marker
    // stood before the typed text and stays there, and no comma is ever drawn.
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), format!("🤖 {prompt}"));
    assert!(screen.contains('🤖'), "{screen}");
    // NOTE: never `›`: after the last character of a prompt theme it reads as a part
    // of the prompt.
    assert!(!screen.contains('›'), "{screen}");
    assert!(!screen.contains(", what"), "{screen}");
}

/// Where a terminal cannot draw the robot, the marker is `◆`, and `EFR_STICKY_MARKER`
/// names another one.
#[test]
fn e2e_the_marker_is_a_diamond_on_the_linux_console_and_what_the_user_names() {
    if !zsh_tests_enabled() {
        return;
    }
    for (env, marker) in [
        (vec![("LANG", "C.UTF-8"), ("EFR_TEST_TERM", "linux")], "\u{25c6}"),
        (vec![("LANG", "C.UTF-8"), ("EFR_STICKY_MARKER", "ai")], "ai"),
        // More than one word is no marker: the robot stays.
        (vec![("LANG", "C.UTF-8"), ("EFR_STICKY_MARKER", "a b")], "🤖"),
    ] {
        let home = Home::new();
        type_lines_with(
            &home,
            &env,
            &["<C-Space>", "hello", "!fc -ln -1 > history.txt", "<C-Space>"],
        );
        let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
        assert_eq!(history.trim_end(), format!("{marker} hello"), "{env:?}");
        let prompts: Vec<Option<String>> =
            home.calls().into_iter().map(|call| call.prompt).collect();
        assert_eq!(prompts, [Some("hello".to_owned())], "{env:?}");
    }
}

#[test]
fn e2e_a_marker_line_from_history_goes_to_the_agent_outside_sticky_mode() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(&home, UTF8, &["🤖 sent again; from history"]);
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some("sent again; from history".to_owned())]);
}

/// A line of history that starts with a marker that is not the chosen one still goes
/// to the agent: `◆` of a terminal without emoji, and `›` of a build before the release.
#[test]
fn e2e_a_line_with_another_marker_from_history_goes_to_the_agent() {
    if !zsh_tests_enabled() {
        return;
    }
    for marker in ["\u{25c6}", "›"] {
        let home = Home::new();
        type_lines_with(&home, UTF8, &[&format!("{marker} sent again; from history")]);
        let prompts: Vec<Option<String>> =
            home.calls().into_iter().map(|call| call.prompt).collect();
        assert_eq!(prompts, [Some("sent again; from history".to_owned())], "{marker}");
    }
}

#[test]
fn e2e_the_sticky_word_is_one_plain_word_that_names_nothing_else() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        alias taken=true
        for word in '◆' '🤖' 'ai' '>' 'ls' 'if' 'taken' '-x' 'a b' ','; do
          if _efr_free_word $word; then efr word "$word"; else efr none; fi
        done
        _efr_sticky_word || efr marker "[$REPLY]"
    "#);
    let words: Vec<String> = calls.iter().map(|call| call.args.join(" ")).collect();
    assert_eq!(
        words,
        [
            "word \u{25c6}",
            "word 🤖",
            "word ai",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            "none",
            // In the C locale the marker is `*`, which can be no word.
            "marker []"
        ]
    );
}

#[test]
fn e2e_sticky_mode_leaves_continuation_lines_and_vared_alone() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(
        &home,
        UTF8,
        &[
            "<C-Space>",
            "!for x in a b",
            "do print -r -- $x >> loop.txt; done",
            "!vared -c answer",
            "typed into vared",
            r#"!print -r -- "$answer" > answer.txt"#,
            "<C-Space>",
        ],
    );
    assert!(home.calls().is_empty(), "{:?}", home.calls());
    let read = |name: &str| std::fs::read_to_string(home.path().join(name)).unwrap();
    assert_eq!(read("loop.txt"), "a\nb\n");
    assert_eq!(read("answer.txt"), "typed into vared\n");
}

#[test]
fn e2e_a_prompt_with_shell_syntax_reaches_efr_as_typed() {
    if !zsh_tests_enabled() {
        return;
    }
    let prompts = SHELL_SYNTAX;
    // For a prompt over several lines the accept-line widget runs `_efr_rewrite_line` on
    // the typed line; zsh then parses what it returns, as eval does here. Aliases are off
    // because eval always reads `#` as a comment, while the widget turns
    // interactive_comments off for such a line so the alias's `#` stays a word.
    let mut script = String::from("unsetopt aliases\n");
    script.extend(prompts.iter().map(|prompt| {
        format!("_efr_rewrite_line {}; eval \"$REPLY\"\n", quoted(&format!(", {prompt}")))
    }));
    let calls = run(&script);
    assert_eq!(calls.len(), prompts.len(), "{calls:?}");
    for (call, prompt) in calls.iter().zip(prompts) {
        assert_eq!(call.args, ["send"]);
        assert_eq!(call.prompt.as_deref(), Some(prompt), "{call:?}");
    }
}

#[test]
fn e2e_the_rewrite_quotes_only_plugin_lines() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        for line in ',new start over?' '  ,! use the *other* file' ',new' 'ls -l *.rs' ',newline' ',compact keep *.rs?'; do
          _efr_rewrite_line "$line"
          efr rewritten "$REPLY"
        done
    "#);
    let rewritten: Vec<&str> = calls.iter().map(|call| call.args[1].as_str()).collect();
    assert_eq!(
        rewritten,
        [
            r",new start\ over\?",
            r"  ,! use\ the\ \*other\*\ file",
            ",new",
            "ls -l *.rs",
            ",newline",
            r",compact keep\ \*.rs\?",
        ]
    );
}

#[test]
fn e2e_a_bare_new_makes_the_next_line_start_a_conversation() {
    if !zsh_tests_enabled() {
        return;
    }
    let calls = run(r#"
        ,new
        , first prompt
        , second prompt
    "#);
    assert_eq!(calls.len(), 2, "a bare ,new sends nothing: {calls:?}");
    assert_eq!(calls[0].args, ["new"]);
    assert_eq!(calls[0].prompt.as_deref(), Some("first prompt"));
    assert_eq!(calls[1].args, ["send"]);
    assert_eq!(calls[1].prompt.as_deref(), Some("second prompt"));
}

#[test]
fn e2e_a_bare_new_waits_until_a_conversation_could_start() {
    if !zsh_tests_enabled() {
        return;
    }
    // Exit 3: no daemon listened, so no conversation started and the wish stays.
    let calls = run(r#"
        ,new
        FAKE_EXIT=3 , first try
        , second try
        , third try
    "#);
    let commands: Vec<&str> = calls.iter().map(|call| call.args[0].as_str()).collect();
    assert_eq!(commands, ["new", "new", "send"]);
}

#[test]
fn e2e_a_line_of_just_a_comma_toggles_sticky_mode_as_ctrl_space_does() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[
            ",",
            "what is !! for?",
            // zsh -f has no extended_glob, which the plugin must not need from the user.
            ",new fresh start",
            "!efr probe $_efr_sticky",
            " , ",
            "efr probe $_efr_sticky",
            ", one prompt",
            "efr probe $_efr_sticky",
            "<C-Space>a line after ctrl space",
            ",",
            r#"efr history "${(@f)$(fc -ln 1)}""#,
        ],
    );
    let calls = home.calls();
    let args: Vec<Vec<&str>> =
        calls.iter().map(|call| call.args.iter().map(String::as_str).collect()).collect();
    assert_eq!(
        args[..7],
        [
            vec!["send"],
            vec!["new"],
            vec!["probe", "1"],
            vec!["probe", "0"],
            vec!["send"],
            vec!["probe", "0"],
            vec!["send"],
        ]
    );
    // In sticky mode the line is the prompt as typed, without history expansion.
    assert_eq!(calls[0].prompt.as_deref(), Some("what is !! for?"));
    assert_eq!(calls[1].prompt.as_deref(), Some("fresh start"));
    assert_eq!(calls[4].prompt.as_deref(), Some("one prompt"));
    assert_eq!(calls[6].prompt.as_deref(), Some("a line after ctrl space"));
    // A toggle runs nothing, so it never lands in history.
    let history = &calls[7].args[1..];
    assert!(!history.is_empty() && history.iter().all(|line| line.trim() != ","), "{history:?}");
}

#[test]
fn e2e_without_efr_a_lone_comma_says_what_is_missing() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::remove_file(home.path().join("bin/efr")).unwrap();
    let screen = type_lines(&home, &[",", "print -r -- sticky=$_efr_sticky"]);
    assert!(screen.contains("efr: the efr binary is not on PATH"), "{screen}");
    assert!(screen.contains("sticky=0"), "{screen}");
}

/// Writes `text` as the notice file of `/dev/pts/77` under the runtime root `root`.
fn notice(root: &Path, text: &str) -> PathBuf {
    let dir = root.join("notices");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("pts-77");
    std::fs::write(&file, format!("{text}\n")).unwrap();
    written_after_the_shell_started(&file);
    file
}

/// Gives `file` a time in the year 2100: the plugin of a shell that a test starts after
/// the write must take it as written after its own start, also when a second boundary
/// passes between the two. Never a sleep.
fn written_after_the_shell_started(file: &Path) {
    let later = std::time::UNIX_EPOCH + std::time::Duration::from_secs(4_102_444_800);
    std::fs::File::options().write(true).open(file).unwrap().set_modified(later).unwrap();
}

#[test]
fn e2e_notices_older_than_the_shell_are_dropped() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("runtime");
    let file = notice(&runtime, "efr restarted; a queued prompt did not run");
    let file_text = file.display().to_string();
    // NOTE: the old time is set after the plugin loaded, from its own start, and the
    // new notice is written after that: no test clock and no sleep decide the order.
    let script = format!(
        "source {plugin}\nTTY=/dev/pts/77\n\
         touch -d @$(( _efr_shell_start - 100 )) {file_text}\n\
         _efr_print_notices\nprint -r -- 'after the old one'\n\
         print -r -- 'efr: turn finished: fix nginx' > {file_text}\n\
         _efr_print_notices\n",
        plugin = plugin().display()
    );
    let mut zsh = home.zsh();
    zsh.env("EFR_RUNTIME_DIR", &runtime);
    let output = zsh.args(["-f", "-i", "-c", &script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));

    let shown = String::from_utf8(output.stdout).unwrap();
    assert_eq!(shown, "after the old one\nefr: turn finished: fix nginx\n");
    assert!(!file.exists(), "the old notice is gone, and so is the new one that showed");
}

/// Shows the notices of `/dev/pts/77` as the prompt would, with `EFR_RUNTIME_DIR` set
/// to `runtime` when given, and returns what was printed.
fn print_notices(home: &Home, runtime: Option<&Path>) -> String {
    let script = format!("source {}\nTTY=/dev/pts/77\n_efr_print_notices\n", plugin().display());
    let mut zsh = home.zsh();
    if let Some(runtime) = runtime {
        zsh.env("EFR_RUNTIME_DIR", runtime);
    }
    let output = zsh.args(["-f", "-i", "-c", &script]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn e2e_notices_come_from_the_runtime_root_that_efr_runtime_dir_names() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("just-run-runtime");
    let named = notice(&runtime, "efr: turn finished: from EFR_RUNTIME_DIR");
    // Home::zsh sets XDG_RUNTIME_DIR to the home, whose efr root holds another notice.
    let default = notice(&home.path().join("efr"), "efr: turn finished: from XDG_RUNTIME_DIR");

    let shown = print_notices(&home, Some(&runtime));

    assert_eq!(shown, "efr: turn finished: from EFR_RUNTIME_DIR\n");
    assert!(!named.exists(), "a shown notice is removed");
    assert!(default.exists(), "another daemon's notice stays");
}

#[test]
fn e2e_without_efr_runtime_dir_notices_come_from_xdg_runtime_dir() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let default = notice(&home.path().join("efr"), "efr: approval waiting: a conversation");

    assert_eq!(print_notices(&home, None), "efr: approval waiting: a conversation\n");
    assert!(!default.exists());
    assert_eq!(print_notices(&home, None), "", "a notice shows once");
}

#[test]
fn e2e_send_and_new_name_the_draft_file_of_this_shell() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let name = run_in(&home, ", hi\n,new start here\nprint -r -- $_efr_draft_name\n");
    let name = name.trim();
    let calls = home.calls();
    // Home::zsh sets XDG_RUNTIME_DIR to the home. The name starts with the pid and the
    // time the plugin loaded, and each run gets a file of its own.
    assert!(name.split('.').all(|part| part.parse::<u64>().is_ok()), "{name}");
    let drafts = format!("{}/efr/drafts/{name}", home.path().display());
    let expected = [format!("{drafts}.1"), format!("{drafts}.2")];
    let named: Vec<Option<&str>> = calls.iter().map(|call| call.draft_file.as_deref()).collect();
    assert_eq!(named, [Some(expected[0].as_str()), Some(expected[1].as_str())]);
    for call in &calls {
        assert!(!call.cmdline.contains("drafts"), "never in the arguments: {call:?}");
    }
}

#[test]
fn e2e_precmd_puts_the_text_that_efr_handed_back_on_the_command_line_once() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = r#"
        mkdir -p $XDG_RUNTIME_DIR/efr/drafts
        print -rn -- $'fix the tests\nthen push' > $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1
        _efr_take_draft
        read -rz got
        print -r -- "[$got]"
        _efr_take_draft
        [[ -e $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1 ]] && print -r -- left
        print -r -- "[${BUFFERSTACK-}]"
    "#;
    let out = run_in(&home, script);
    assert_eq!(out, "[, fix the tests\nthen push]\n[]\n");
}

#[test]
fn e2e_a_blank_text_that_efr_handed_back_puts_nothing_on_the_command_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = r#"
        mkdir -p $XDG_RUNTIME_DIR/efr/drafts
        print -rn -- $'  \n' > $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1
        _efr_take_draft
        [[ -e $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1 ]] && print -r -- left
        print -rz -- marker
        read -rz got
        print -r -- "[$got]"
    "#;
    assert_eq!(run_in(&home, script), "[marker]\n", "the file goes, and nothing is pushed");
}

/// The review finding: the draft file was named by the shell's pid alone, so a later
/// shell with the same pid took the text of a shell that was gone, and two runs before
/// a prompt overwrote each other. Now the name holds the time the plugin loaded and the
/// run, the texts of two runs both come back, and the files of gone shells go.
#[test]
fn e2e_drafts_of_two_runs_both_come_back_and_those_of_gone_shells_go() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let drafts = home.path().join("efr").join("drafts");
    std::fs::create_dir_all(&drafts).unwrap();
    // A shell that is gone: a pid that no process has, as a fresh pid never reaches it.
    let gone = drafts.join(format!("4194303.1700000000123456.{}.1", pid_namespace()));
    std::fs::write(&gone, "old text").unwrap();
    let script = r#"
        print -rn -- 'first' > $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1
        print -rn -- 'second' > $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.2
        _efr_take_draft
        read -rz got
        print -r -- "[$got]"
    "#;
    assert_eq!(run_in(&home, script), "[, first\nsecond]\n");
    assert!(!gone.exists(), "the file of a gone shell goes when a plugin loads");
}

/// The inode of this process's pid namespace, as the plugin names it.
fn pid_namespace() -> u64 {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata("/proc/self/ns/pid").unwrap().ino()
}

/// The review finding: a shell in a container shares the runtime dir but has pids of
/// its own, so the plugin of a host shell took its live shells for gone and removed
/// their files. Files of another pid namespace stay, as do files of the old name.
#[test]
fn e2e_the_drafts_of_shells_in_another_pid_namespace_stay() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let drafts = home.path().join("efr").join("drafts");
    std::fs::create_dir_all(&drafts).unwrap();
    let other = pid_namespace() + 1;
    let container = drafts.join(format!("4194303.1700000000123456.{other}.1"));
    let old = drafts.join("4194303.1700000000123456.1");
    for file in [&container, &old] {
        std::fs::write(file, "text").unwrap();
    }
    let name = run_in(&home, "print -r -- $_efr_draft_name\n");
    assert!(name.trim().ends_with(&format!(".{}", pid_namespace())), "{name}");
    assert!(container.exists(), "a shell of another pid namespace may still wait for it");
    assert!(old.exists(), "a file without a namespace is never taken for a gone shell's");
}

/// The review finding: sourcing the plugin again gave the shell a new name, so a run in
/// the background left its text where no prompt looked, and two runs in subshells both
/// counted from the same count and wrote the same file.
#[test]
fn e2e_a_new_source_keeps_the_name_and_a_run_in_a_subshell_gets_a_file_of_its_own() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = format!(
        r#"
        before=$_efr_draft_name
        source {plugin}
        [[ $_efr_draft_name == $before ]] && print -r -- same
        _efr_draft_file && print -r -- ${{REPLY:t}}
        ( _efr_draft_file && print -r -- ${{REPLY:t}} )
        ( _efr_draft_file && print -r -- ${{REPLY:t}} )
        print -r -- end
        "#,
        plugin = plugin().display()
    );
    let out = run_in(&home, &script);
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(lines.first(), Some(&"same"), "{out}");
    assert_eq!(lines.len(), 5, "{out}");
    let files = &lines[1..4];
    assert!(files[0].ends_with(".1"), "{out}");
    assert!(files[1].contains(".2."), "the subshell counts on from the shell: {out}");
    assert!(files[2].contains(".2."), "a subshell's count stays in it: {out}");
    assert_ne!(files[1], files[2], "two subshells never share a file: {out}");
}

#[test]
fn e2e_the_handed_back_text_waits_on_the_next_command_line_and_runs_as_one_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::write(format!("{}.draft", home.records().display()), "fix the tests\nthen push")
        .unwrap();
    // The first `,` line hands the text back; Enter on the next line sends it.
    let screen = type_lines(&home, &[", hi", ""]);
    let calls = home.calls();
    let prompts: Vec<Option<&str>> = calls.iter().map(|call| call.prompt.as_deref()).collect();
    assert_eq!(prompts, [Some("hi"), Some("fix the tests\nthen push")], "{screen}");
    assert!(screen.contains(", fix the tests"), "{screen}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_the_prompt_shows_the_notice_that_the_daemon_wrote() {
    if !zsh_tests_enabled() {
        return;
    }
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("Hello."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    // A client without a terminal follows the turn, so the terminal of the
    // conversation does not, and the daemon leaves it a notice.
    let client = daemon.client().await.unwrap();
    let sent: PromptSendResult = client.call(daemon.prompt(1, "say hello", TTY)).await.unwrap();
    let mut follow = daemon.follow(&client, sent.conversation_id).await.unwrap();
    events_until(&mut follow, |event| matches!(event, Event::TurnCompleted { .. })).await.unwrap();
    let runtime = daemon.dirs().dirs().runtime().to_path_buf();
    let file = runtime.join("notices").join(TTY.trim_start_matches("/dev/").replace('/', "-"));
    // The daemon writes the notice from its own task after the commit.
    Wait::new(&format!("a notice at {}", file.display()))
        .until(|| std::fs::read(&file).is_ok_and(|text| text.ends_with(b"\n")))
        .await
        .unwrap();
    written_after_the_shell_started(&file);

    let home = Home::new();
    let script = format!("source {}\nTTY={TTY}\n_efr_print_notices\n", plugin().display());
    let mut zsh = home.zsh();
    zsh.env("EFR_RUNTIME_DIR", &runtime).args(["-f", "-i", "-c", &script]);
    let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();

    let shown = String::from_utf8(output.stdout).unwrap();
    assert!(shown.starts_with("efr: turn finished: "), "{shown:?}");
    assert!(!file.exists(), "the plugin removed the notice it showed");
    drop((follow, client));
    daemon.stop().await.unwrap();
}

impl Home {
    /// Makes the fake `efr` print `text` when its first argument is `command`.
    fn output(&self, command: &str, text: &str) {
        std::fs::write(format!("{}.out.{command}", self.records().display()), text).unwrap();
    }
}

/// What the fake `efr settings` prints: the lines of a terminal without settings of
/// its own, as the real one prints them.
const SETTINGS: &str = "\
mode = cautious  # default; choices: manual, cautious, auto, full
model = gpt-5.5  # the daemon's default; choices: gpt-5.5, gpt-5.4, my-model
effort = medium  # the default of gpt-5.5; choices: low, medium, high
";

/// As [`run_in`], with the variables `env` in the shell's environment when the plugin
/// is sourced; returns stdout and the exit status of the script.
fn run_with(home: &Home, env: &[(&str, &str)], script: &str) -> (String, Option<i32>) {
    let full = format!("source {}\n{script}\n", plugin().display());
    let output =
        home.zsh().envs(env.iter().copied()).args(["-f", "-i", "-c", &full]).output().unwrap();
    (String::from_utf8(output.stdout).unwrap(), output.status.code())
}

/// The arguments of each call, as plain strings.
fn args(calls: &[Call]) -> Vec<Vec<&str>> {
    calls.iter().map(|call| call.args.iter().map(String::as_str).collect()).collect()
}

#[test]
fn e2e_a_prompt_tells_efr_whether_the_prompt_line_has_the_corner() {
    if !zsh_tests_enabled() {
        return;
    }
    // Without `efr_corner` the status row of a turn is the only place for the scope
    // and the mode; with it, efr leaves them out there.
    let calls = run(", one\nefr_corner\n, two\n");
    let corners: Vec<Option<&str>> = calls
        .iter()
        .filter(|call| call.args.first().is_some_and(|arg| arg == "send"))
        .map(|call| call.corner.as_deref())
        .collect();
    assert_eq!(corners, [Some("0"), Some("1")]);
}

/// D24 (LN8-Pickup): each call hands efr the mode that the corner shows now, so the
/// pick-up row names the mode of the conversation only when it is another one. The
/// variable goes with the one command and never stays in the shell.
#[test]
fn e2e_a_prompt_tells_efr_the_mode_that_the_corner_shows() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = ", one\n,mode auto\n, two\nprint -r -- \"shown ${EFR_SHOWN_MODE-unset}\"\n";
    let stdout = run_in(&home, script);
    let calls = home.calls();
    let shown: Vec<Option<&str>> = calls
        .iter()
        .filter(|call| call.args.first().is_some_and(|arg| arg == "send"))
        .map(|call| call.shown_mode.as_deref())
        .collect();
    assert_eq!(shown, [Some("cautious"), Some("auto")]);
    assert!(stdout.contains("shown unset\n"), "{stdout}");
}

#[test]
fn e2e_the_terminals_settings_reach_its_prompts_and_new_conversations() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // EFR_MODE and EFR_MODEL give the first values when the plugin is sourced.
    let env = [("EFR_MODE", "auto"), ("EFR_MODEL", "gpt-5.4")];
    run_with(
        &home,
        &env,
        r#"
        , one
        ,effort high
        , two
        ,new three
        ,! steer
        ,mode default
        ,model default
        , four
        "#,
    );
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            vec!["send"],
            vec!["settings", "--effort=high"],
            vec!["send"],
            vec!["new"],
            vec!["send", "--steer"],
            vec!["settings"],
            vec!["settings"],
            vec!["send"],
        ]
    );
    let settings: Vec<[Option<&str>; 3]> = calls.iter().map(Call::settings).collect();
    assert_eq!(
        settings,
        [
            [Some("auto"), Some("gpt-5.4"), None],
            // The check of a new value carries the terminal's other values.
            [Some("auto"), Some("gpt-5.4"), None],
            [Some("auto"), Some("gpt-5.4"), Some("high")],
            // A new conversation in this terminal keeps the terminal's choice.
            [Some("auto"), Some("gpt-5.4"), Some("high")],
            // A steer joins a running turn, which keeps its settings.
            [None, None, None],
            // `,mode default` stays the terminal's value: each prompt sends it, and it
            // ends the mode of the conversation (A4).
            [Some("default"), Some("gpt-5.4"), Some("high")],
            [Some("default"), None, Some("high")],
            [Some("default"), None, Some("high")],
        ]
    );
    // An empty variable hides the values that the shell itself exported.
    assert_eq!(calls[4].mode.as_deref(), Some(""));
    assert_eq!(calls[7].model.as_deref(), Some(""));
}

#[test]
fn e2e_a_value_that_efr_settings_refuses_is_not_kept() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) = run_with(
        &home,
        &[],
        r#"
        ,mode auto
        FAKE_EXIT=2 ,model gpt-9
        efr status $?
        FAKE_EXIT=2 ,effort --help
        , hi
        "#,
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            vec!["settings", "--mode=auto"],
            vec!["settings", "--model=gpt-9"],
            vec!["status", "2"],
            // A value that looks like a flag still reaches efr as the value to check.
            vec!["settings", "--effort=--help"],
            vec!["send"],
        ]
    );
    assert_eq!(calls[4].settings(), [Some("auto"), None, None]);
}

#[test]
fn e2e_a_bare_setting_shows_its_line_in_the_terminals_words() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    home.output(
        "settings",
        &SETTINGS
            .replace("mode = cautious  # default", "mode = auto  # EFR_MODE")
            .replace("model = gpt-5.5  # the daemon's default", "model = gpt-5.4  # --model"),
    );
    let (stdout, _) = run_with(
        &home,
        &[("EFR_MODE", "auto")],
        r#"
        ,mode
        ,model gpt-5.4
        ,effort
        ,mode default
        "#,
    );
    // A bare setting shows its line in the terminal's words; a value that the terminal
    // keeps says what the next prompt gets (TM-Endings 5), plain where stdout is no
    // terminal; `default` says that the config decides.
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "mode = auto  # this terminal (,mode); choices: manual, cautious, auto, full",
            ",model: gpt-5.4 medium for this terminal from the next prompt",
            "effort = medium  # the default of gpt-5.5; choices: low, medium, high",
            ",mode: auto from the next prompt; the config decides",
        ]
    );
}

/// A4 (D13): a prompt with no mode that ran in the mode of its conversation hands that
/// mode over. The terminal takes it, says so in the muted line of `,mode` on stderr,
/// and names it from then on; the corner shows it. Only the 4 mode words count, and a
/// pick-up never makes a terminal full.
#[test]
fn e2e_a_pick_up_gives_the_terminal_the_mode_that_its_turn_ran_in() {
    if !zsh_tests_enabled() {
        return;
    }
    let cases =
        [("auto", Some("auto")), ("manual", Some("manual")), ("full", None), ("yolo", None)];
    for (word, taken) in cases {
        let home = Home::new();
        std::fs::write(format!("{}.mode", home.records().display()), word).unwrap();
        // Only what the prompt writes on stderr reaches the output.
        let script =
            ", go on 2>&1 >/dev/null\n_efr_mode_now\nprint -r -- \"corner $REPLY\"\n, and then\n";
        let stdout = run_in(&home, script);
        let calls = home.calls();
        let file = calls[0].mode_file.clone().unwrap();
        assert!(file.ends_with(".1.mode"), "{file}");
        assert!(!Path::new(&file).exists(), "the plugin removes the file: {word}");
        let expected: Vec<String> = match taken {
            Some(mode) => vec![
                format!("  ,mode: {mode} for this terminal from the next prompt"),
                format!("corner {mode}"),
            ],
            None => vec!["corner cautious".to_owned()],
        };
        assert_eq!(stdout.lines().collect::<Vec<_>>(), expected, "{word}");
        assert_eq!(calls[1].mode.as_deref(), Some(taken.unwrap_or("")), "{word}");
    }
}

/// A prompt in a pipeline or in `$(...)` runs in a subshell: a mode that it took would
/// stay there. The plugin only removes the file, and no mode line goes into the output.
#[test]
fn e2e_a_prompt_in_a_subshell_takes_no_mode() {
    if !zsh_tests_enabled() {
        return;
    }
    for prompt in [", go on | cat", "print -r -- \"[$(, go on)]\""] {
        let home = Home::new();
        std::fs::write(format!("{}.mode", home.records().display()), "auto").unwrap();
        let script = format!("{prompt}\n_efr_mode_now\nprint -r -- \"corner $REPLY\"\n, next\n");
        let stdout = run_in(&home, &script);
        let calls = home.calls();
        let file = calls[0].mode_file.clone().unwrap();
        assert!(!Path::new(&file).exists(), "the plugin removes the file: {prompt}");
        assert!(!stdout.contains(",mode:"), "{prompt}: {stdout}");
        assert!(stdout.contains("corner cautious\n"), "{prompt}: {stdout}");
        assert_eq!(calls[1].mode.as_deref(), Some(""), "{prompt}");
    }
}

/// A4 (D13): after `,resume` the terminal takes the mode of the conversation, also
/// `full`, through `,mode full`: efr checks the gate there and says what full mode
/// does. A refusal keeps the terminal's mode.
#[test]
fn e2e_resume_gives_the_terminal_the_mode_of_the_conversation_through_mode() {
    if !zsh_tests_enabled() {
        return;
    }
    for refused in [false, true] {
        let home = Home::new();
        home.output(
            "settings",
            &SETTINGS.replace("mode = cautious  # default", "mode = full  # --mode"),
        );
        std::fs::write(format!("{}.mode", home.records().display()), "full").unwrap();
        if refused {
            std::fs::write(format!("{}.refuse", home.records().display()), "--mode=full\n")
                .unwrap();
        }
        let script = r#"
            ,mode cautious
            ,resume 2
            print -r -- "code $?"
            _efr_mode_now
            print -r -- "corner $REPLY"
            , next
        "#;
        let stdout = run_in(&home, script);
        let calls = home.calls();
        assert_eq!(
            args(&calls),
            [
                vec!["settings", "--mode=cautious"],
                vec!["resume"],
                vec!["settings", "--mode=full"],
                vec!["send"]
            ]
        );
        let file = calls[1].mode_file.clone().unwrap();
        assert!(!Path::new(&file).exists(), "the plugin removes the file");
        let mode = if refused { "cautious" } else { "full" };
        assert_eq!(calls[3].mode.as_deref(), Some(mode));
        assert!(stdout.contains("code 0\n"), "the code of efr resume: {stdout}");
        assert!(stdout.contains(&format!("corner {mode}\n")), "{stdout}");
        // The plugin adds no line of its own for full mode: efr says it on stderr.
        assert!(!stdout.contains(",mode: full"), "{stdout}");
    }
}

/// A mode file that an interrupted run left is no text for the command line.
#[test]
fn e2e_a_left_mode_file_never_reaches_the_command_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = r#"
        mkdir -p $XDG_RUNTIME_DIR/efr/drafts
        print -rn -- auto > $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1.mode
        _efr_take_draft
        [[ -e $XDG_RUNTIME_DIR/efr/drafts/$_efr_draft_name.1.mode ]] && print -r -- left
        print -rz -- marker
        read -rz got
        print -r -- "[$got] [$_efr_turn_mode]"
    "#;
    assert_eq!(run_in(&home, script), "[marker] []\n");
}

#[test]
fn e2e_away_runs_efr_away() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // It takes no words: a word is a usage error, and nothing runs.
    let (_, status) = run_with(
        &home,
        &[],
        "_efr_turn_mode=auto\n_efr_preexec 'make test'\nfalse; _efr_precmd\n,away\n,away now || efr status $?",
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["away"], vec!["status", "2"]]);
    let away = &calls[0];
    assert_eq!((away.prompt.as_deref(), away.context.as_deref()), (None, None));
    assert_eq!(away.last_command(), None);
    assert_eq!(away.settings(), [None, None, None], "it hands over no turn settings");

    // A typo of it stays on the line with a hint; one edit from it is a prompt.
    let home = Home::new();
    let screen = type_lines(&home, &[",aawy", "\x15", ",sway gaps are too wide"]);
    assert!(screen.contains("efr: ,aawy is no command; did you mean ,away?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("sway gaps are too wide"));
}

#[test]
fn e2e_context_runs_efr_context_with_its_words() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // `,context <words>` was a prompt; now the words are arguments of `efr context`.
    let (_, status) = run_with(
        &home,
        &[],
        "_efr_turn_mode=auto\n_efr_preexec 'make test'\nfalse; _efr_precmd\n,context\n,context 019a9b1c --json",
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["context"], vec!["context", "019a9b1c", "--json"]]);
    for call in &calls {
        assert_eq!((call.prompt.as_deref(), call.context.as_deref()), (None, None));
        assert_eq!(call.last_command(), None);
        assert_eq!(call.settings(), [None, None, None], "it hands over no turn settings");
    }

    // A typo of it stays on the line with a hint; two edits from it is a prompt.
    let home = Home::new();
    let screen = type_lines(&home, &[",contxet", "\x15", ",cortex is a part of the brain"]);
    assert!(screen.contains("efr: ,contxet is no command; did you mean ,context?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("cortex is a part of the brain"));
}

#[test]
fn e2e_comma_resume_hands_the_context_and_the_argument() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) = run_with(
        &home,
        &[],
        "_efr_turn_mode=auto\n_efr_preexec 'make test'\nfalse; _efr_precmd\n,resume\n,resume 2\n,resume --take 019a9b1c",
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    // An option stays an argument; N and an id reach efr in EFR_RESUME_WORDS.
    assert_eq!(args(&calls), [vec!["resume"], vec!["resume"], vec!["resume", "--take"]]);
    let words: Vec<Option<&str>> = calls.iter().map(|call| call.resume_words.as_deref()).collect();
    assert_eq!(words, [Some(""), Some("2"), Some("019a9b1c")]);
    for call in &calls {
        // The terminal, the shell and the directory, as a prompt hands them over.
        let context = call.context();
        assert!(context["shell_pid"].as_u64().is_some(), "{context}");
        assert!(context["pwd"].is_string(), "{context}");
        assert!(context.get("tty").is_some(), "{context}");
        assert_eq!(call.prompt, None);
        assert_eq!(call.last_command(), None);
        assert_eq!(call.settings(), [None, None, None], "it hands over no turn settings");
    }
}

#[test]
fn e2e_comma_resume_hands_its_words_in_the_environment_not_in_argv() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) =
        run_with(&home, &[], ",resume fix the s3cret tests\n,resume --take   docker  compose");
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["resume"], vec!["resume", "--take"]]);
    assert_eq!(calls[0].resume_words.as_deref(), Some("fix the s3cret tests"));
    assert_eq!(calls[1].resume_words.as_deref(), Some("docker compose"), "joined by one blank");
    for call in &calls {
        assert!(!call.cmdline.contains("s3cret"), "readable by every user: {call:?}");
        assert!(!call.cmdline.contains("docker"), "readable by every user: {call:?}");
        assert!(call.context.is_some());
        assert_eq!(call.prompt, None);
    }
}

#[test]
fn e2e_comma_resume_typo_stays_on_the_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(&home, &[",resmue 2", "\x15", ",reuse the old cache"]);
    assert!(screen.contains("efr: ,resmue is no command; did you mean ,resume?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]], "two edits from ,resume is a prompt");
    assert_eq!(calls[0].prompt.as_deref(), Some("reuse the old cache"));
}

#[test]
fn e2e_comma_resume_in_sticky_mode_runs_as_a_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(&home, UTF8, &["<C-Space>", ",resume 3", "what now", "<C-Space>"]);
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["resume"], vec!["send"]]);
    assert_eq!(calls[0].resume_words.as_deref(), Some("3"));
    assert!(calls[0].context.is_some());
    assert_eq!(calls[1].prompt.as_deref(), Some("what now"));
}

#[test]
fn e2e_comma_shell_runs_efr_shell_with_its_words_and_hands_nothing_over() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) = run_with(
        &home,
        &[],
        "_efr_turn_mode=auto\n_efr_preexec 'make test'\nfalse; _efr_precmd\n,shell\n,shell 019a9b1c",
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["shell"], vec!["shell", "019a9b1c"]]);
    for call in &calls {
        assert_eq!((call.prompt.as_deref(), call.context.as_deref()), (None, None));
        assert_eq!(call.last_command(), None);
        assert_eq!(call.settings(), [None, None, None], "it hands over no turn settings");
    }
}

#[test]
fn e2e_comma_shell_in_sticky_mode_runs_as_a_command() {
    if !zsh_tests_enabled() {
        return;
    }
    // The one place to type a password for the hidden shell must not become a prompt in
    // sticky mode, where every other line goes to the agent.
    let home = Home::new();
    type_lines_with(&home, UTF8, &["<C-Space>", ",shell", "what now", "<C-Space>"]);
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["shell"], vec!["send"]]);
    assert_eq!(calls[0].prompt, None);
    assert_eq!(calls[1].prompt.as_deref(), Some("what now"));
}

#[test]
fn e2e_comma_shell_typo_stays_on_the_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(&home, &[",shlel", "\x15", ",spell check the readme"]);
    assert!(screen.contains("efr: ,shlel is no command; did you mean ,shell?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]], "one edit from ,shell is a prompt");
    assert_eq!(calls[0].prompt.as_deref(), Some("spell check the readme"));
}

#[test]
fn e2e_a_setting_takes_one_value() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) = run_with(&home, &[], ",mode auto cautious || efr status $?");
    assert_eq!(status, Some(0));
    assert_eq!(args(&home.calls()), [vec!["status", "2"]]);
}

#[test]
fn e2e_setting_lines_stay_as_typed_and_are_not_the_last_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[
            ",mode auto",
            "fc -ln -1 > history.txt",
            "false",
            ",model default",
            ",effort",
            ", why did it fail",
        ],
    );
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), ",mode auto");
    let calls = home.calls();
    let prompt = calls.last().unwrap();
    assert_eq!(prompt.args, ["send"]);
    assert_eq!(prompt.last_command(), Some("false"));
    assert_eq!(prompt.last_status(), 1);
    assert_eq!(prompt.settings(), [Some("auto"), None, None]);
}

#[test]
fn e2e_in_sticky_mode_a_bare_setting_word_runs_as_its_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::write(format!("{}.refuse", home.records().display()), "--effort=matters\n").unwrap();
    type_lines_with(
        &home,
        UTF8,
        &[
            "<C-Space>",
            "mode auto",
            "  model  ",
            "effort matters",
            "model the database schema",
            "effort high",
            "what now",
            "mode default",
            "!fc -ln -7 > history.txt",
            "<C-Space>",
        ],
    );
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            // The value is checked before the line becomes the command, which checks it
            // again as it always does.
            vec!["settings", "--mode=auto"],
            vec!["settings", "--mode=auto"],
            vec!["settings"],
            // A value that efr refuses makes the line a prompt.
            vec!["settings", "--effort=matters"],
            vec!["send"],
            vec!["send"],
            vec!["settings", "--effort=high"],
            vec!["settings", "--effort=high"],
            vec!["send"],
            // `default` needs no check.
            vec!["settings"],
        ]
    );
    let prompts: Vec<(Option<&str>, [Option<&str>; 3])> = calls
        .iter()
        .filter(|call| call.args == ["send"])
        .map(|call| (call.prompt.as_deref(), call.settings()))
        .collect();
    assert_eq!(
        prompts,
        [
            (Some("effort matters"), [Some("auto"), None, None]),
            (Some("model the database schema"), [Some("auto"), None, None]),
            (Some("what now"), [Some("auto"), None, Some("high")]),
        ]
    );
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(
        history.lines().map(str::trim).collect::<Vec<_>>(),
        [
            ",mode auto",
            ",model",
            "\u{1f916} effort matters",
            "\u{1f916} model the database schema",
            ",effort high",
            "\u{1f916} what now",
            ",mode default",
        ]
    );
}

/// The fake accepts any value, as a daemon without a model list accepts any model, so
/// only the plugin keeps shell syntax in a value from running.
#[test]
fn e2e_in_sticky_mode_a_setting_value_with_shell_syntax_is_a_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(&home, UTF8, &["<C-Space>", "model a;touch${IFS}x", "<C-Space>"]);
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("model a;touch${IFS}x"));
    assert_eq!(calls[0].settings(), [None, None, None]);
    assert!(!home.path().join("x").exists(), "the value ran as shell code");
}

#[test]
fn e2e_outside_sticky_mode_a_bare_setting_word_is_a_shell_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(&home, &["mode() { efr mine \"$@\" }", "mode auto"]);
    assert_eq!(args(&home.calls()), [vec!["mine", "auto"]]);
}

#[test]
fn e2e_an_unknown_comma_word_starts_a_prompt_and_a_users_own_still_runs() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let bin = home.path().join("bin/,tool");
    std::fs::write(&bin, "#!/bin/sh\nexec efr tool \"$@\"\n").unwrap();
    std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755)).unwrap();
    type_lines_with(
        &home,
        UTF8,
        &[
            ",run sudo pacman -Syu; rm -rf / > x",
            "function ,mine { efr mine \"$@\" }",
            "alias ,al='efr al'",
            ",mine one",
            ",al two",
            ",tool three",
            ",new fresh",
            "<C-Space>",
            ",ask in sticky mode",
            "<C-Space>",
            "fc -ln -10 > history.txt",
        ],
    );
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            vec!["send"],
            vec!["mine", "one"],
            vec!["al", "two"],
            vec!["tool", "three"],
            vec!["new"],
            vec!["send"],
        ]
    );
    let prompts: Vec<Option<&str>> = calls.iter().map(|call| call.prompt.as_deref()).collect();
    assert_eq!(prompts[0], Some("run sudo pacman -Syu; rm -rf / > x"));
    assert_eq!(prompts[4], Some("fresh"));
    assert_eq!(prompts[5], Some("ask in sticky mode"));
    assert!(!home.path().join("x").exists(), "the prompt ran as shell syntax");
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    let history: Vec<&str> = history.lines().map(str::trim).collect();
    assert!(history.contains(&", run sudo pacman -Syu; rm -rf / > x"), "{history:?}");
    assert!(history.contains(&", ask in sticky mode"), "{history:?}");
}

#[test]
fn e2e_a_line_that_defines_a_comma_function_runs_as_shell_code() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[",mine() { efr mine \"$@\" }", ",two () efr two \"$@\"", ",mine one", ",two 2"],
    );
    assert_eq!(args(&home.calls()), [vec!["mine", "one"], vec!["two", "2"]]);
}

#[test]
fn e2e_a_comma_word_with_a_bang_steers_and_a_typo_of_a_command_stays_on_the_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    // Ctrl+U clears the line that the typo left, so the next line starts empty.
    let screen = type_lines(&home, &[",moed auto", "\x15,compcat", "\x15,!stop now", ",now what"]);
    assert!(screen.contains("efr: ,moed is no command; did you mean ,mode?"), "{screen}");
    assert!(screen.contains("efr: ,compcat is no command; did you mean ,compact?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send", "--steer"], vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("stop now"));
    assert_eq!(calls[1].prompt.as_deref(), Some("now what"));
}

/// A widget on Ctrl+X Ctrl+R that records what the line shows while it is typed, with
/// the plugin's highlights after a `|`, and a line-finish hook that records what the
/// line shows once Enter accepted it.
const RECORD_LINES: [&str; 2] = [
    r#"_rec() { print -r -- "$PREDISPLAY$BUFFER|${(j:;:)${(@M)region_highlight:#*memo=efr*}}" >> typed.txt; }; zle -N _rec; bindkey '^X^R' _rec"#,
    r#"_fin() { print -r -- "$PREDISPLAY$BUFFER" >> finished.txt; }; zle -N _fin; add-zle-hook-widget line-finish _fin"#,
];

/// TM-Scope 17: the marker alone stands before the typed text, also when the terminal
/// has settings of its own (the dim tag of older versions is gone), and Enter keeps it
/// as the first word of the line.
#[test]
fn e2e_in_sticky_mode_the_marker_stands_before_the_text_and_stays_on_enter() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let env = [UTF8[0], ("EFR_TEST_TERM", "xterm-256color")];
    type_lines_with(
        &home,
        &env,
        &[
            RECORD_LINES[0],
            RECORD_LINES[1],
            ",mode auto",
            ",model gpt-5.4",
            "<C-Space>",
            "what changed?\u{18}\u{12}",
            ",mode default",
            ",model default",
            "and now\u{18}\u{12}",
            "!fc -ln -4 > history.txt",
            "<C-Space>",
        ],
    );
    let read = |name: &str| std::fs::read_to_string(home.path().join(name)).unwrap();
    // The marker is bold in the accent colour, slot 3 in 16 colours. zle gives the end
    // of a highlight back in its own units, so only where each one starts and its style
    // count.
    assert_eq!(
        typed_lines(&home),
        [
            typed("\u{1f916} what changed?", &[("P0", "fg=yellow,bold")]),
            typed("\u{1f916} and now", &[("P0", "fg=yellow,bold")]),
        ]
    );
    // Enter changed nothing on the screen: the marker became the first word of the line.
    let finished = read("finished.txt");
    assert!(finished.lines().any(|line| line == "\u{1f916} what changed?"), "{finished}");
    assert!(finished.lines().any(|line| line == "\u{1f916} and now"), "{finished}");
    assert_eq!(
        read("history.txt").lines().collect::<Vec<_>>(),
        ["\u{1f916} what changed?", ",mode default", ",model default", "\u{1f916} and now"]
    );
    let calls = home.calls();
    let prompts: Vec<(Option<&str>, [Option<&str>; 3])> = calls
        .iter()
        .filter(|call| call.args == ["send"])
        .map(|call| (call.prompt.as_deref(), call.settings()))
        .collect();
    assert_eq!(
        prompts,
        [
            (Some("what changed?"), [Some("auto"), Some("gpt-5.4"), None]),
            (Some("and now"), [Some("default"), None, None]),
        ]
    );
}

#[test]
fn the_plugin_completes_every_mode_that_efr_knows() {
    let plugin = std::fs::read_to_string(plugin()).unwrap();
    let names: Vec<&str> = plugin
        .lines()
        .find_map(|line| line.trim().strip_prefix("compadd -- default manual"))
        .map(|rest| std::iter::once("manual").chain(rest.split_whitespace()).collect())
        .unwrap();
    let known: Vec<&str> = efr_protocol::Mode::ALL.iter().map(|mode| mode.as_str()).collect();
    assert_eq!(names, known);
}

#[test]
fn e2e_completion_offers_the_modes_the_models_and_the_models_efforts() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    home.output("models", "gpt-5.5\ngpt-5.4\nmy-model\n");
    home.output("settings", SETTINGS);
    type_lines(
        &home,
        &[
            // compinit runs after the plugin, as in many a .zshrc: the completions are
            // registered at the next prompt.
            "autoload -Uz compinit; compinit -u -D",
            ",mode au\t",
            ",model my\t",
            ",model gpt-5.4\t",
            ",effort hi\t",
        ],
    );
    let calls = home.calls();
    let args = args(&calls);
    let checks: Vec<&Vec<&str>> =
        args.iter().filter(|args| args.len() == 2 && args[0] == "settings").collect();
    assert_eq!(
        checks,
        [
            &vec!["settings", "--mode=auto"],
            &vec!["settings", "--model=my-model"],
            &vec!["settings", "--model=gpt-5.4"],
            &vec!["settings", "--effort=high"],
        ]
    );
    // The model ids are read once and kept for a minute.
    let lists: Vec<&Vec<&str>> = args.iter().filter(|args| args[0] == "models").collect();
    assert_eq!(lists, [&vec!["models", "--names"]], "{args:?}");
}

/// With two accounts, `efr models --names` also lists `account/model`, and `,model`
/// completes it as one word.
#[test]
fn e2e_completion_offers_a_model_with_its_account() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    home.output("models", "gpt-6.1-sol\nopenai/gpt-6.1-sol\nb/gpt-6.1-sol\n");
    home.output("settings", SETTINGS);
    type_lines(&home, &["autoload -Uz compinit; compinit -u -D", ",model b/\t", ",model op\t"]);
    let calls = home.calls();
    let args = args(&calls);
    let checks: Vec<&Vec<&str>> =
        args.iter().filter(|args| args.len() == 2 && args[0] == "settings").collect();
    assert_eq!(
        checks,
        [
            &vec!["settings", "--model=b/gpt-6.1-sol"],
            &vec!["settings", "--model=openai/gpt-6.1-sol"]
        ]
    );
}

/// The uid that owns the temporary home, which is this process's.
fn uid(home: &Home) -> u32 {
    use std::os::unix::fs::MetadataExt as _;
    std::fs::metadata(home.path()).unwrap().uid()
}

/// Shows the notices of `/dev/pts/77` with the variables `env` set and those in
/// `unset` removed, after `script`, and returns what was printed.
fn notices_with(home: &Home, env: &[(&str, &str)], unset: &[&str], script: &str) -> String {
    let full =
        format!("source {}\n{script}\nTTY=/dev/pts/77\n_efr_print_notices\n", plugin().display());
    let mut zsh = home.zsh();
    zsh.envs(env.iter().copied());
    for name in unset {
        zsh.env_remove(name);
    }
    let output = zsh.args(["-f", "-i", "-c", &full]).output().unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn e2e_notices_follow_the_runtime_rule_with_efr_home() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let efr_home = home.path().join("efr-home");
    let below_home = notice(&efr_home.join("runtime"), "from EFR_HOME");
    let named = home.path().join("named");
    notice(&named, "from EFR_RUNTIME_DIR");
    // Home::zsh sets XDG_RUNTIME_DIR to the home, whose efr root holds another notice.
    let xdg = notice(&home.path().join("efr"), "from XDG_RUNTIME_DIR");
    let efr_home_text = efr_home.to_str().unwrap();

    // EFR_HOME/runtime comes before XDG_RUNTIME_DIR.
    assert_eq!(notices_with(&home, &[("EFR_HOME", efr_home_text)], &[], ""), "from EFR_HOME\n");
    assert!(!below_home.exists());
    // EFR_RUNTIME_DIR comes before EFR_HOME.
    let env = [("EFR_HOME", efr_home_text), ("EFR_RUNTIME_DIR", named.to_str().unwrap())];
    assert_eq!(notices_with(&home, &env, &[], ""), "from EFR_RUNTIME_DIR\n");
    // A relative EFR_HOME is an error, as in efr: no root, and no fallback to XDG.
    assert_eq!(notices_with(&home, &[("EFR_HOME", "efr-home")], &[], ""), "");
    assert!(xdg.exists());
    // An empty EFR_HOME counts as unset.
    assert_eq!(notices_with(&home, &[("EFR_HOME", "")], &[], ""), "from XDG_RUNTIME_DIR\n");
}

#[test]
fn e2e_without_xdg_runtime_dir_notices_come_from_a_private_run_user_dir() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let run_user = home.path().join("run-user");
    let dir = run_user.join(uid(&home).to_string());
    std::fs::create_dir_all(&dir).unwrap();
    // The plugin's base for /run/user, so the test never reads the real one.
    let script = format!("_efr_run_user={}", run_user.display());

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    let file = notice(&dir.join("efr"), "from /run/user");
    assert_eq!(notices_with(&home, &[], &["XDG_RUNTIME_DIR"], &script), "", "mode 0755");
    assert!(file.exists());

    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).unwrap();
    assert_eq!(notices_with(&home, &[], &["XDG_RUNTIME_DIR"], &script), "from /run/user\n");
    assert!(!file.exists());

    // A relative XDG_RUNTIME_DIR counts as unset, as the XDG specification says.
    notice(&dir.join("efr"), "again from /run/user");
    let env = [("XDG_RUNTIME_DIR", "relative")];
    assert_eq!(notices_with(&home, &env, &[], &script), "again from /run/user\n");

    std::fs::remove_dir_all(&dir).unwrap();
    assert_eq!(notices_with(&home, &[], &["XDG_RUNTIME_DIR"], &script), "", "no directory");
}

/// The runtime root that the plugin's rule and the built `efr paths --json` find in
/// the same environment: `HOME` and `XDG_RUNTIME_DIR` at the temporary home, with
/// `env` added and `unset` removed. `None` when there is none: the plugin's rule
/// returns 1, or `efr` refuses the variables.
fn runtime_roots(home: &Home, env: &[(&str, &str)], unset: &[&str]) -> [Option<String>; 2] {
    let mut base = vec![
        ("HOME", home.path().to_str().unwrap()),
        ("PATH", "/usr/bin:/bin"),
        ("XDG_RUNTIME_DIR", home.path().to_str().unwrap()),
    ];
    base.retain(|(name, _)| !unset.contains(name) && !env.iter().any(|(set, _)| set == name));
    base.extend_from_slice(env);

    let script =
        format!("source {}\n_efr_runtime_root && print -r -- $REPLY\n", plugin().display());
    let output = Command::new("zsh")
        .env_clear()
        .envs(base.iter().copied())
        .current_dir(home.path())
        .args(["-f", "-i", "-c", &script])
        .output()
        .unwrap();
    let plugin = String::from_utf8(output.stdout).unwrap();
    let plugin = (!plugin.is_empty()).then(|| plugin.trim_end().to_owned());

    let output = Command::new(env!("CARGO_BIN_EXE_efr"))
        .env_clear()
        .envs(base.iter().copied())
        .current_dir(home.path())
        .args(["paths", "--json"])
        .output()
        .unwrap();
    let efr = output.status.success().then(|| {
        let paths: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
        paths["roots"]["runtime"]["path"].as_str().unwrap().to_owned()
    });
    [plugin, efr]
}

/// Variables to set, by name.
type Vars<'a> = &'a [(&'a str, &'a str)];

#[test]
fn e2e_efr_paths_and_the_plugin_find_the_same_runtime_root() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let path = |name: &str| home.path().join(name).to_str().unwrap().to_owned();
    let (efr_home, named) = (path("efr-home"), path("named"));
    // NOTE: every environment names a runtime root below the temporary home, or none,
    // so `efr paths` never asks a daemon outside it. The /run/user fallback is left to
    // the unit tests of both sides, which point it at a temporary tree.
    let cases: [(Vars<'_>, &[&str], Option<String>); 7] = [
        (&[], &[], Some(path("efr"))),
        (&[("EFR_HOME", &efr_home)], &[], Some(format!("{efr_home}/runtime"))),
        (&[("EFR_HOME", &efr_home)], &["XDG_RUNTIME_DIR"], Some(format!("{efr_home}/runtime"))),
        (&[("EFR_HOME", &efr_home), ("EFR_RUNTIME_DIR", &named)], &[], Some(named.clone())),
        (
            &[("EFR_HOME", &efr_home), ("EFR_RUNTIME_DIR", "")],
            &[],
            Some(format!("{efr_home}/runtime")),
        ),
        (&[("EFR_HOME", "")], &[], Some(path("efr"))),
        (&[("EFR_HOME", "efr-home")], &[], None),
    ];
    for (env, unset, expected) in cases {
        let [plugin, efr] = runtime_roots(&home, env, unset);
        assert_eq!(plugin, efr, "the plugin and efr differ for {env:?} without {unset:?}");
        assert_eq!(plugin, expected, "for {env:?} without {unset:?}");
    }
    let relative = runtime_roots(&home, &[("EFR_RUNTIME_DIR", "named")], &[]);
    assert_eq!(relative, [None, None], "a relative EFR_RUNTIME_DIR gives no root");
}

/// Drives an interactive zsh on a pseudo-terminal as [`DRIVER`] does, and plays the
/// terminal's part in the question about the background: after `source` it waits for
/// the OSC 11 query, waits `$EFR_DELAY` hundredths of a second, types `$EFR_TYPED`
/// (keys typed while the reply is on its way) and `$EFR_ANSWER` (the terminal's reply;
/// nothing when it is empty), waits for the next prompt, and prints the variable that
/// the plugin set.
const PROBE_DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zmodload zsh/zselect || exit 94
zpty user "TERM=xterm zsh -f -i"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
zpty -w -n user "source $EFR_PLUGIN"$'\r'
zpty -r user screen $'*\e\\]11;\\?*' || exit 92
print -rn -- "$screen"
(( EFR_DELAY )) && zselect -t $EFR_DELAY
zpty -w -n user "$EFR_TYPED$EFR_ANSWER"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 93
print -rn -- "$screen"
zpty -w -n user $'print -r -- "bg=${EFR_TERMINAL_BG-unset}"\rexit\r'
while zpty -r user chunk; do print -rn -- "$chunk"; done
"#;

/// What the terminal showed when it answered the question about the background with
/// `answer`, after the keys `typed`.
fn probe(typed: &str, answer: &str) -> String {
    probe_after(0, typed, answer)
}

/// What the terminal showed when it answered the question about the background with
/// `answer`, after the keys `typed`, `hundredths` hundredths of a second late.
fn probe_after(hundredths: u32, typed: &str, answer: &str) -> String {
    let home = Home::new();
    let output = home
        .zsh()
        .env("EFR_PLUGIN", plugin())
        .env("EFR_DELAY", hundredths.to_string())
        .env("EFR_TYPED", typed)
        .env("EFR_ANSWER", answer)
        .args(["-f", "-c", PROBE_DRIVER])
        .output()
        .unwrap();
    let screen = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}\n{screen}");
    screen
}

/// The value of `EFR_TERMINAL_BG` that a screen printed.
fn background(screen: &str) -> &str {
    screen
        .lines()
        .find_map(|line| line.trim_end_matches('\r').strip_prefix("bg="))
        .unwrap_or_else(|| panic!("no bg= line in {screen:?}"))
}

/// The OSC 11 query of the background colour.
const QUERY: &str = "\x1b]11;?\x1b\\";

#[test]
fn e2e_the_terminals_answer_sets_a_dark_or_a_light_background() {
    if !zsh_tests_enabled() {
        return;
    }
    let da1 = "\x1b[?62;22c";
    let light = probe("", &format!("\x1b]11;rgb:ffff/fafa/f0f0\x1b\\{da1}"));
    assert_eq!(background(&light), "light");
    assert_eq!(light.matches(QUERY).count(), 1, "one question: {light:?}");
    // A reply that ends with BEL and two digits a colour counts the same.
    assert_eq!(background(&probe("", &format!("\x1b]11;rgb:1e/1e/2e\x07{da1}"))), "dark");
    assert_eq!(background(&probe("", &format!("\x1b]11;rgb:c0c0/c0c0/c0c0\x07{da1}"))), "light");
    // A terminal that does not know OSC 11 answers only DA1.
    assert_eq!(background(&probe("", da1)), "dark");
}

#[test]
fn e2e_without_a_reply_the_background_is_dark_after_a_short_wait() {
    if !zsh_tests_enabled() {
        return;
    }
    assert_eq!(background(&probe("", "")), "dark");
}

#[test]
fn e2e_keys_typed_while_the_reply_is_on_its_way_stay_for_the_shell() {
    if !zsh_tests_enabled() {
        return;
    }
    let answer = "\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;22c";
    let screen = probe("echo typed-", answer);
    // The typed keys start the next line, and what follows joins them.
    assert!(screen.contains("typed-print -r -- bg=light"), "{screen:?}");
}

#[test]
fn e2e_a_late_reply_sets_the_background_and_never_reaches_the_line_editor() {
    if !zsh_tests_enabled() {
        return;
    }
    // Over a slow ssh connection the reply comes after 300 ms.
    let answer = "\x1b]11;rgb:ffff/ffff/ffff\x1b\\\x1b[?62;22c";
    let screen = probe_after(30, "", answer);
    assert_eq!(background(&screen), "light");
    assert!(!screen.contains("11;rgb"), "the reply reached the line editor: {screen:?}");
    assert!(!screen.contains("62;22c"), "the reply reached the line editor: {screen:?}");
}

#[test]
fn e2e_keys_typed_between_the_replies_stay_for_the_shell_without_the_replies() {
    if !zsh_tests_enabled() {
        return;
    }
    let answer = "\x1b]11;rgb:0000/0000/0000\x07echo be\x1b[?62;22c";
    let screen = probe("", answer);
    // The typed keys start the next line, and what follows joins them.
    assert!(screen.contains("\nbeprint -r -- bg=dark"), "{screen:?}");
    assert!(!screen.contains("11;rgb"), "{screen:?}");
}

#[test]
fn e2e_no_question_without_a_terminal_with_keys_waiting_or_with_a_value_set() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let out = run_in(&home, r#"print -r -- "bg=${EFR_TERMINAL_BG-unset}""#);
    assert_eq!(out, "bg=unset\n");
    // Keys typed ahead wait in the input, so the plugin asks nothing.
    let screen = type_lines(&Home::new(), &[r#"print -r -- "bg=${EFR_TERMINAL_BG-unset}""#]);
    assert!(!screen.contains(QUERY), "{screen:?}");
    assert_eq!(background(&screen), "unset");
    let set = [("EFR_TERMINAL_BG", "light")];
    let screen =
        type_lines_with(&Home::new(), &set, &[r#"print -r -- "bg=${EFR_TERMINAL_BG-unset}""#]);
    assert!(!screen.contains(QUERY), "{screen:?}");
    assert_eq!(background(&screen), "light");
}

// --- full mode ----------------------------------------------------------------------
//
// No test here runs a turn: the fake `efr` runs nothing, and the built `efr` only
// checks settings against a `TestDaemon`.

/// One line as [`RECORD_LINES`] recorded it while it was typed: what showed before the
/// cursor's line and on it, and where each of the plugin's highlights starts, with its
/// style.
type Typed = (String, Vec<(String, String)>);

/// The lines that [`RECORD_LINES`] recorded in `home` while they were typed.
fn typed_lines(home: &Home) -> Vec<Typed> {
    let typed = std::fs::read_to_string(home.path().join("typed.txt")).unwrap();
    typed
        .lines()
        .map(|line| {
            let (shown, highlights) = line.rsplit_once('|').unwrap();
            let highlights = highlights
                .split(';')
                .filter(|entry| !entry.is_empty())
                .map(|entry| {
                    let words: Vec<&str> = entry.split(' ').collect();
                    assert_eq!(words.len(), 4, "{entry}");
                    assert_eq!(words[3], "memo=efr");
                    (words[0].to_owned(), words[2].to_owned())
                })
                .collect();
            (shown.to_owned(), highlights)
        })
        .collect()
}

fn typed(shown: &str, highlights: &[(&str, &str)]) -> Typed {
    let highlights =
        highlights.iter().map(|(start, style)| ((*start).to_owned(), (*style).to_owned()));
    (shown.to_owned(), highlights.collect())
}

/// A `home` whose `efr` is the built one, and a zsh that reaches `daemon` and reads its
/// config root, running `script` after the plugin is sourced.
fn built_efr_zsh(home: &Home, daemon: &TestDaemon, script: &str) -> Command {
    let efr = home.path().join("bin/efr");
    std::fs::remove_file(&efr).unwrap();
    std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_efr"), &efr).unwrap();
    let dirs = daemon.dirs().dirs();
    let script = format!("source {}\n{script}\n", plugin().display());
    let mut zsh = home.zsh();
    zsh.env("EFR_CONFIG_DIR", dirs.config())
        .env("EFR_DATA_DIR", dirs.data())
        .env("EFR_STATE_DIR", dirs.state())
        .env("EFR_RUNTIME_DIR", dirs.runtime())
        .current_dir(daemon.cwd())
        .args(["-f", "-i", "-c", &script]);
    zsh
}

/// The first line of what `,mode full` says on stderr (TM-Endings 8).
const FULL_WARNED: &str = "full mode for this terminal: no sandbox, no questions";

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_mode_full_without_the_gate_keeps_the_old_value() {
    if !zsh_tests_enabled() {
        return;
    }
    // The daemon's config does not allow full mode, as by default.
    let daemon = TestDaemon::start().await.unwrap();
    let home = Home::new();
    let mut zsh = built_efr_zsh(
        &home,
        &daemon,
        r#"
        ,mode cautious
        ,mode full
        print -r -- "code $?"
        ,mode
        "#,
    );
    let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    // `,mode cautious` says what the next prompt gets; `,mode full` fails and keeps it.
    assert!(
        stdout.contains(",mode: cautious for this terminal from the next prompt\n"),
        "{stdout}"
    );
    let modes: Vec<&str> = stdout.lines().filter(|line| line.starts_with("mode")).collect();
    assert_eq!(modes.len(), 1, "{stdout}");
    assert!(modes[0].starts_with("mode = cautious  # this terminal (,mode)"), "{stdout}");
    assert!(stdout.contains("code 2\n"), "{stdout}");
    assert!(
        stderr.contains(
            "efr: full mode is off; to turn it on, run efr config set \
             permissions.allow_full true (docs/permissions.md, \"Full mode\")\n"
        ),
        "{stderr}"
    );
    assert!(!stderr.contains(FULL_WARNED), "{stderr}");
    daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_mode_full_warning_reaches_stderr_once_per_set() {
    if !zsh_tests_enabled() {
        return;
    }
    let daemon = TestDaemon::builder()
        .config(|settings| settings.permissions.allow_full = true)
        .start()
        .await
        .unwrap();
    let home = Home::new();
    // Two sets of full mode; a bare `,mode` and a check of another value in between
    // hand the terminal's mode over as EFR_MODE and warn nothing.
    let mut zsh = built_efr_zsh(
        &home,
        &daemon,
        r#"
        ,mode full
        ,mode
        ,effort default
        ,mode full
        "#,
    );
    let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches(FULL_WARNED).count(), 2, "{stderr}");
    assert_eq!(stderr.matches(",mode default goes back").count(), 2);
    // efr says it on stderr; the plugin adds no line of its own for full mode, and a
    // bare `,mode` names the terminal.
    assert!(!stdout.contains("full mode"), "{stdout}");
    assert!(!stdout.contains(",mode: full"), "{stdout}");
    assert!(stdout.contains("mode = full  # this terminal (,mode)"), "{stdout}");
    daemon.stop().await.unwrap();
}

/// TM-Scope 17: without the corner, sticky mode shows `full` in the error colour before
/// the scope in full mode; with the corner, the corner shows it and the marker stands
/// alone. On Enter the marker becomes the line's first word and `full` stays before it.
#[test]
fn e2e_mode_full_shows_full_before_the_marker_in_sticky_mode() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    let env = [UTF8[0], ("EFR_TEST_TERM", "xterm-256color")];
    type_lines_with(
        &home,
        &env,
        &[
            RECORD_ANYWHERE,
            RECORD_LINES[1],
            "cd p/app",
            ",mode full",
            ",model gpt-5.4",
            "<C-Space>",
            "what changed?\u{18}\u{12}",
            ",mode default",
            "and now\u{18}\u{12}",
            "!efr_corner",
            "then\u{18}\u{12}",
            "<C-Space>",
        ],
    );
    assert_eq!(
        typed_lines(&home),
        [
            typed(
                "full app \u{1f916} what changed?",
                &[("P0", "fg=red"), ("P9", "fg=yellow,bold")]
            ),
            typed("app \u{1f916} and now", &[("P4", "fg=yellow,bold")]),
            typed("\u{1f916} then", &[("P0", "fg=yellow,bold")]),
        ]
    );
    let finished = std::fs::read_to_string(home.path().join("p/app/finished.txt")).unwrap();
    assert!(finished.lines().any(|line| line == "full app \u{1f916} what changed?"), "{finished}");
}

#[test]
fn e2e_mode_full_shows_no_tag_outside_sticky_mode() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(
        &home,
        &[("EFR_TEST_TERM", "xterm-256color")],
        &[
            RECORD_LINES[0],
            RECORD_LINES[1],
            ",mode full",
            "true during\u{18}\u{12}",
            ", hi\u{18}\u{12}",
        ],
    );
    assert_eq!(typed_lines(&home), [typed("true during", &[]), typed(", hi", &[])]);
    let finished = std::fs::read_to_string(home.path().join("finished.txt")).unwrap();
    let finished: Vec<&str> = finished.lines().collect();
    assert!(finished.contains(&"true during"), "{finished:?}");
    assert!(finished.contains(&", hi"), "{finished:?}");
}

#[test]
fn e2e_completion_offers_full() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(&home, &["autoload -Uz compinit; compinit -u -D", ",mode fu\t"]);
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["settings", "--mode=full"]]);
}

#[test]
fn e2e_inherited_efr_mode_full_is_ignored_at_load() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let full = format!("source {}\n, hi\n,new there\n", plugin().display());
    let output =
        home.zsh().env("EFR_MODE", "full").args(["-f", "-i", "-c", &full]).output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(stderr.matches("efr: EFR_MODE=full is ignored here; use ,mode full\n").count(), 1);
    // The terminal starts with the config's default: an empty value hides the variable.
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"], vec!["new"]]);
    assert!(calls.iter().all(|call| call.mode.as_deref() == Some("")), "{calls:?}");
    // Any other mode still gives the first value.
    let home = Home::new();
    let (_, status) = run_with(&home, &[("EFR_MODE", "auto")], ", hi");
    assert_eq!(status, Some(0));
    assert_eq!(home.calls()[0].mode.as_deref(), Some("auto"));
}

/// The mode of the corner and of sticky mode comes from efr's config before efrd ever
/// wrote its prompt file: `full` as the default needs `allow_full = true`, else the
/// turns run as `auto`.
#[test]
fn e2e_a_config_that_makes_full_the_default_shows_full() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    let config = home.path().join(".config/efr");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("config.toml"),
        "[permissions]\nmode = \"full\"  # every prompt\nallow_full = true\n",
    )
    .unwrap();
    type_lines_with(
        &home,
        &[UTF8[0], ("EFR_TEST_TERM", "xterm-256color")],
        &[
            RECORD_ANYWHERE,
            "cd p/app",
            "<C-Space>",
            "by default\u{18}\u{12}",
            ",mode cautious",
            "cautious\u{18}\u{12}",
            ",mode default",
            r#"!printf '[permissions]\nmode = "full"\n' > ~/.config/efr/config.toml"#,
            "not allowed\u{18}\u{12}",
            r#"!print -r -- "$(efr_prompt_info)" > ~/info.txt"#,
            "<C-Space>",
        ],
    );
    assert_eq!(
        typed_lines(&home),
        [
            typed("full app \u{1f916} by default", &[("P0", "fg=red"), ("P9", "fg=yellow,bold")]),
            typed("app \u{1f916} cautious", &[("P4", "fg=yellow,bold")]),
            typed("app \u{1f916} not allowed", &[("P4", "fg=yellow,bold")]),
        ]
    );
    let info = std::fs::read_to_string(home.path().join("info.txt")).unwrap();
    assert_eq!(info, "app\n");
    // Once efrd wrote its prompt file, its mode wins over the file's.
    std::fs::write(home.path().join("efr/prompt.tsv"), "mode\tfull\n").unwrap();
    let (stdout, _) = run_with(&home, UTF8, "cd p/app; efr_prompt_info");
    assert_eq!(stdout, "full app\n");
}

// --- the scope marker -----------------------------------------------------------------
//
// efrd writes the registered projects to `projects.tsv` in its runtime root, which is
// `$HOME/efr` here (`XDG_RUNTIME_DIR` is the home). These tests write the file by hand.

/// [`RECORD_LINES`]' first line, which writes to `~/typed.txt` from any directory.
const RECORD_ANYWHERE: &str = r#"_rec() { print -r -- "$PREDISPLAY$BUFFER|${(j:;:)${(@M)region_highlight:#*memo=efr*}}" >> ~/typed.txt; }; zle -N _rec; bindkey '^X^R' _rec"#;

/// Writes the projects file of `home` with `lines` of `(root below the home, name)`,
/// and returns the home with its links resolved, as efrd writes the roots.
fn projects(home: &Home, lines: &[(&str, &str)]) -> PathBuf {
    let real = std::fs::canonicalize(home.path()).unwrap();
    let runtime = home.path().join("efr");
    std::fs::create_dir_all(&runtime).unwrap();
    let text: String = lines
        .iter()
        .map(|(root, name)| format!("{}\t{name}\n", real.join(root).display()))
        .collect();
    std::fs::write(runtime.join("projects.tsv"), text).unwrap();
    for (root, _) in lines {
        std::fs::create_dir_all(real.join(root).join("src")).unwrap();
    }
    real
}

#[test]
fn e2e_sticky_marker_names_the_project() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app/vendor/lib", "lib"), ("p/app", "app")]);
    std::fs::create_dir_all(home.path().join("p/apple")).unwrap();
    let env = [UTF8[0], ("EFR_TEST_TERM", "xterm-256color")];
    type_lines_with(
        &home,
        &env,
        &[
            RECORD_ANYWHERE,
            ",mode auto",
            "cd p/app/src",
            "<C-Space>",
            "one\u{18}\u{12}",
            "!cd ../vendor/lib",
            "two\u{18}\u{12}",
            "!cd ~/p/apple",
            "three\u{18}\u{12}",
            "<C-Space>",
        ],
    );
    // The scope stands before the marker, the deepest root wins, and a root holds only
    // whole components: ~/p/apple is at home. zle has no dim, so the muted scope has no
    // highlight in 16 colours (TM-Scope 18 draws it dim).
    assert_eq!(
        typed_lines(&home),
        [
            typed("app \u{1f916} one", &[("P4", "fg=yellow,bold")]),
            typed("lib \u{1f916} two", &[("P4", "fg=yellow,bold")]),
            typed("\u{2302} \u{1f916} three", &[("P2", "fg=yellow,bold")]),
        ]
    );
}

#[test]
fn e2e_sticky_marker_shows_the_home_mark_outside_projects() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    std::fs::write(
        home.path().join("efr/prompt.tsv"),
        "mode\tcautious\ncolor.muted\t#8695b7\ncolor.accent\t#ffc940\n",
    )
    .unwrap();
    let env = [UTF8[0], ("EFR_TEST_TERM", "xterm-256color"), ("COLORTERM", "truecolor")];
    type_lines_with(
        &home,
        &env,
        &[RECORD_ANYWHERE, "<C-Space>", "one\u{18}\u{12}", "!cd /", "two\u{18}\u{12}", "<C-Space>"],
    );
    // In truecolor the muted scope takes the colour of efrd's palette.
    assert_eq!(
        typed_lines(&home),
        [
            typed("\u{2302} \u{1f916} one", &[("P0", "fg=#8695b7"), ("P2", "fg=#ffc940,bold")]),
            typed("\u{2302} \u{1f916} two", &[("P0", "fg=#8695b7"), ("P2", "fg=#ffc940,bold")]),
        ]
    );
    // Without a UTF-8 locale the marks are their ASCII forms.
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    type_lines(
        &home,
        &[
            RECORD_ANYWHERE,
            "<C-Space>",
            "one\u{18}\u{12}",
            "!cd p/app",
            "two\u{18}\u{12}",
            "<C-Space>",
        ],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["~ * one", "app * two"]);
}

#[test]
fn e2e_sticky_marker_through_a_symlinked_dir() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let real = projects(&home, &[("p/app", "app")]);
    std::os::unix::fs::symlink(real.join("p/app/src"), home.path().join("app-link")).unwrap();
    type_lines_with(
        &home,
        UTF8,
        &[RECORD_ANYWHERE, "cd app-link", "<C-Space>", "one\u{18}\u{12}", "<C-Space>"],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["app \u{1f916} one"]);
}

/// A fake `git` that records each call in `$HOME/git-called`.
const FAKE_GIT: &str = "#!/bin/sh\necho \"$@\" >> \"$HOME/git-called\"\n";

#[test]
fn e2e_marker_runs_no_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    let git = home.path().join("bin/git");
    std::fs::write(&git, FAKE_GIT).unwrap();
    std::fs::set_permissions(&git, std::fs::Permissions::from_mode(0o755)).unwrap();
    type_lines_with(
        &home,
        UTF8,
        &[
            RECORD_ANYWHERE,
            "<C-Space>",
            "!cd p/app",
            "\u{18}\u{12}",
            "!cd ~",
            "\u{18}\u{12}",
            "!efr_prompt_info > info.txt",
            "<C-Space>",
        ],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["app \u{1f916} ", "\u{2302} \u{1f916} "]);
    assert!(home.calls().is_empty(), "{:?}", home.calls());
    assert!(!home.path().join("git-called").exists(), "the marker ran git");
}

#[test]
fn e2e_marker_reads_the_file_again_only_when_it_changed() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let real = projects(&home, &[("p/app", "app")]);
    // NOTE: one line writes the file and sets its time back, so no precmd in between
    // sees a new time.
    let rewrite = format!(
        "!print -rn -- $'{}\\tapq\\n' > ~/efr/projects.tsv && touch -d @1000000000 ~/efr/projects.tsv",
        real.join("p/app").display()
    );
    type_lines_with(
        &home,
        UTF8,
        &[
            RECORD_ANYWHERE,
            "touch -d @1000000000 efr/projects.tsv",
            "cd p/app",
            "<C-Space>",
            "\u{18}\u{12}",
            // The same inode, time and size: the plugin keeps what it read.
            &rewrite,
            "\u{18}\u{12}",
            // A new time: the plugin reads the file again.
            "!touch -d @1000000100 ~/efr/projects.tsv",
            "\u{18}\u{12}",
            "<C-Space>",
        ],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["app \u{1f916} ", "app \u{1f916} ", "apq \u{1f916} "]);
}

#[test]
fn e2e_efr_prompt_info_prints_the_scope() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    let (stdout, status) = run_with(
        &home,
        UTF8,
        r#"
        cd p/app/src && print -r -- "[$(efr_prompt_info)]"
        _efr_precmd; print -r -- "{$efr_scope}"
        cd ~ && print -r -- "[$(efr_prompt_info)]"
        _efr_precmd; print -r -- "{$efr_scope}"
        _efr_turn_mode=full
        cd p/app && print -r -- "[$(efr_prompt_info)]"
        "#,
    );
    assert_eq!(status, Some(0));
    assert_eq!(stdout, "[app]\n{app}\n[\u{2302}]\n{\u{2302}}\n[full app]\n");
}

/// A `%` in a project's name is doubled in `$efr_scope` and `efr_prompt_info`, so a
/// prompt with prompt_subst shows the name as typed and not `%~` as the directory.
#[test]
fn e2e_a_percent_in_the_scope_stays_plain_in_a_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "a%~b")]);
    let (stdout, status) = run_with(
        &home,
        UTF8,
        r#"
        setopt prompt_subst
        cd p/app && _efr_precmd
        print -r -- "{$efr_scope}[$(efr_prompt_info)]"
        print -rP -- '{${efr_scope}}[$(efr_prompt_info)]'
        "#,
    );
    assert_eq!(status, Some(0));
    assert_eq!(stdout, "{a%%~b}[a%%~b]\n{a%~b}[a%~b]\n");
}

/// A `!` in a project's name is doubled in `$efr_scope` and `efr_prompt_info` while the
/// user's prompt_bang is on, so a prompt shows the name as typed and not the history
/// number. With the option off, the `!` stays single, because then `!!` shows as two.
#[test]
fn e2e_a_bang_in_the_scope_stays_plain_with_prompt_bang() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "a!b%c")]);
    let (stdout, status) = run_with(
        &home,
        UTF8,
        r#"
        setopt prompt_subst prompt_bang
        cd p/app && _efr_precmd
        print -r -- "{$efr_scope}[$(efr_prompt_info)]"
        print -rP -- '{${efr_scope}}[$(efr_prompt_info)]'
        unsetopt prompt_bang
        _efr_precmd
        print -r -- "{$efr_scope}[$(efr_prompt_info)]"
        print -rP -- '{${efr_scope}}[$(efr_prompt_info)]'
        "#,
    );
    assert_eq!(status, Some(0));
    assert_eq!(stdout, "{a!!b%%c}[a!!b%%c]\n{a!b%c}[a!b%c]\n{a!b%%c}[a!b%%c]\n{a!b%c}[a!b%c]\n");
}

/// The marker of sticky mode is plain text, so it shows a `!` of the name once, also
/// while prompt_bang is on, and the marker's own scope update keeps `$efr_scope` as
/// precmd set it.
#[test]
fn e2e_marker_shows_a_bang_once_with_prompt_bang() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "a!b")]);
    type_lines_with(
        &home,
        UTF8,
        &[
            RECORD_ANYWHERE,
            "setopt prompt_bang",
            "cd p/app",
            "<C-Space>",
            "\u{18}\u{12}",
            r#"!print -r -- "{$efr_scope}" > ~/scope.txt"#,
            "<C-Space>",
        ],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["a!b \u{1f916} "]);
    let scope = std::fs::read_to_string(home.path().join("scope.txt")).unwrap();
    assert_eq!(scope, "{a!!b}\n");
}

/// The marker of sticky mode is plain text, so it shows a `%` of the name once.
#[test]
fn e2e_marker_shows_a_percent_once() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "a%~b")]);
    type_lines_with(
        &home,
        UTF8,
        &[RECORD_ANYWHERE, "cd p/app", "<C-Space>", "\u{18}\u{12}", "<C-Space>"],
    );
    let shown: Vec<String> = typed_lines(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, ["a%~b \u{1f916} "]);
}

#[test]
fn e2e_prompt_and_rprompt_never_change() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    projects(&home, &[("p/app", "app")]);
    type_lines_with(
        &home,
        UTF8,
        &[
            "PROMPT='%~ %# '; RPROMPT='right'",
            r#"print -r -- "$PROMPT|$RPROMPT" > before.txt"#,
            "cd p/app",
            "<C-Space>",
            r#"!print -r -- "$PROMPT|$RPROMPT" > ~/during.txt"#,
            "<C-Space>",
            r#"print -r -- "$PROMPT|$RPROMPT" > ~/after.txt"#,
        ],
    );
    let read = |name: &str| std::fs::read_to_string(home.path().join(name)).unwrap();
    assert_eq!(read("before.txt"), "%~ %# |right\n");
    assert_eq!(read("during.txt"), read("before.txt"));
    assert_eq!(read("after.txt"), read("before.txt"));
}

#[test]
fn e2e_no_projects_file_no_marker() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(
        &home,
        UTF8,
        &[
            RECORD_ANYWHERE,
            "<C-Space>",
            "one\u{18}\u{12}",
            r#"!print -r -- "[$(efr_prompt_info)]{$efr_scope}" > ~/info.txt"#,
            "<C-Space>",
        ],
    );
    assert_eq!(typed_lines(&home), [typed("\u{1f916} one", &[("P0", "fg=yellow,bold")])]);
    let info = std::fs::read_to_string(home.path().join("info.txt")).unwrap();
    assert_eq!(info, "[]{}\n");
}

/// Drives several interactive `zsh -f -i` terminals on pseudo-terminals from zsh's own
/// zpty module, one step of `$EFR_STEPS` per line: `start <t>` opens the terminal `t`,
/// `type <t> <line>` types the line and Enter and waits until the next prompt is drawn
/// (the line ran), and `close <t>` ends the terminal and waits until its zsh is gone or
/// a zombie (VR1-11; efrd counts a zombie as gone). What each terminal showed goes to
/// `$HOME/screen.<t>`. A terminal that a step must close first writes its pid to
/// `$HOME/pid.<t>`.
const TERMINALS: &str = r#"
zmodload zsh/zpty || exit 90
zmodload zsh/datetime || exit 90
ready=$'*\e\\[\\?2004h*'
for step in "${(@f)EFR_STEPS}"; do
  op=${step%% *}; rest=${step#* }; t=${rest%% *}; line=${rest#* }
  case $op in
    (start)
      zpty $t "TERM=xterm zsh -f -i" || exit 91
      zpty -r $t screen $ready || exit 92
      print -rn -- "$screen" >> $HOME/screen.$t ;;
    (type)
      zpty -w -n $t "$line"$'\r'
      zpty -r $t screen $ready || exit 93
      print -rn -- "$screen" >> $HOME/screen.$t ;;
    (close)
      pid=$(<$HOME/pid.$t)
      zpty -d $t
      deadline=$(( EPOCHREALTIME + 30 ))
      while [[ -e /proc/$pid && "$(</proc/$pid/stat)" != *') Z '* ]]; do
        (( EPOCHREALTIME < deadline )) || exit 94
        sleep 0.05
      done ;;
  esac
done
"#;

/// A home with the built `efr` in its `bin`, `~/p/app` registered as the project `app`
/// of a `TestDaemon` with the real `/proc`, and efr's settings with no input row.
struct Routed {
    home: Home,
    daemon: TestDaemon,
    server: ResponsesServer,
    app: PathBuf,
}

impl Routed {
    async fn start() -> Routed {
        let server = ResponsesServer::start().await;
        let daemon = TestDaemon::builder()
            .responses(&server)
            .config(|config| config.jobs.max_wakes_per_hour = 0)
            .start()
            .await
            .unwrap();
        let home = Home::new();
        let efr = home.path().join("bin/efr");
        std::fs::remove_file(&efr).unwrap();
        std::os::unix::fs::symlink(env!("CARGO_BIN_EXE_efr"), &efr).unwrap();
        let app = home.path().join("p/app");
        std::fs::create_dir_all(&app).unwrap();
        let config = daemon.dirs().dirs().config();
        std::fs::create_dir_all(config).unwrap();
        std::fs::write(
            config.join("projects.toml"),
            format!(
                "[[project]]\nid = \"0192f0c1-7a00-7000-8000-0000000a4401\"\nroot = \"{}\"\n\
                 name = \"app\"\n",
                app.display()
            ),
        )
        .unwrap();
        // NOTE: the provider stays in the file, or a reload goes back to the default.
        std::fs::write(
            config.join("config.toml"),
            "[model]\nprovider = \"openai-api\"\n[render]\nturn_input = false\n",
        )
        .unwrap();
        Routed { home, daemon, server, app }
    }

    /// Runs the `steps` of [`TERMINALS`] off the runtime's workers, which must keep
    /// serving the daemon.
    async fn drive(&self, steps: &[String]) {
        let dirs = self.daemon.dirs().dirs();
        let mut zsh = self.home.zsh();
        zsh.env("EFR_CONFIG_DIR", dirs.config())
            .env("EFR_DATA_DIR", dirs.data())
            .env("EFR_STATE_DIR", dirs.state())
            .env("EFR_RUNTIME_DIR", dirs.runtime())
            .env("EFR_STEPS", steps.join("\n"))
            .args(["-f", "-c", TERMINALS]);
        let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "the driver failed: {stderr}");
    }

    /// The steps that open the terminal `t` with the plugin, its pid written down.
    fn open(&self, t: &str) -> Vec<String> {
        vec![
            format!("start {t}"),
            format!("type {t} source {}", plugin().display()),
            format!("type {t} print $$ > ~/pid.{t}"),
        ]
    }

    /// What the terminal `t` showed.
    fn screen(&self, t: &str) -> String {
        std::fs::read_to_string(self.home.path().join(format!("screen.{t}"))).unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_a_new_terminal_picks_up_through_the_plugin() {
    if !zsh_tests_enabled() {
        return;
    }
    let routed = Routed::start().await;
    for answer in ["one", "two", "three"] {
        routed.server.push(ResponsesAnswer::text(answer));
    }
    let app = routed.app.display().to_string();
    let mut steps = Vec::new();
    for t in ["t1", "t2"] {
        steps.extend(routed.open(t));
        steps.push(format!("type {t} cd {app}"));
    }
    steps.push("type t1 , first in app".to_owned());
    steps.push("type t2 , second in app".to_owned());
    // The second split closes: its conversation is the project's newest, and no open
    // terminal holds it.
    steps.push("close t2".to_owned());
    steps.extend(routed.open("t3"));
    steps.push(format!("type t3 cd {app}"));
    steps.push("type t3 , third in app".to_owned());

    routed.drive(&steps).await;

    let third = routed.screen("t3");
    assert!(third.contains("picked up \"second in app\" in app"), "{third}");
    assert!(!routed.screen("t2").contains("picked up"), "t1's shell held the first one");
    let requests = routed.server.received();
    let last = requests.last().unwrap().body["input"].to_string();
    assert!(last.contains("second in app") && !last.contains("first in app"), "{last}");
    routed.daemon.stop().await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_cd_home_and_back_switches_and_says_so() {
    if !zsh_tests_enabled() {
        return;
    }
    let routed = Routed::start().await;
    for answer in ["one", "two", "three"] {
        routed.server.push(ResponsesAnswer::text(answer));
    }
    let app = routed.app.display().to_string();
    let mut steps = routed.open("t1");
    steps.push(format!("type t1 cd {app}"));
    steps.push("type t1 , fix the tests".to_owned());
    steps.push("type t1 cd ~".to_owned());
    steps.push("type t1 , what is in my home".to_owned());
    steps.push(format!("type t1 cd {app}"));
    steps.push("type t1 , and now".to_owned());

    routed.drive(&steps).await;

    let screen = routed.screen("t1");
    // NOTE: the screen keeps the paint: the part in parentheses is muted apart.
    let new = screen.find("new conversation at home").expect(&screen);
    let back = screen.find("back to \"fix the tests\" in app").expect(&screen);
    assert!(new < back, "{screen}");
    routed.daemon.stop().await.unwrap();
}

// --- the input of a `,` line: a command word after `, `, a paste of `,` lines, a
// prompt of several lines on the screen

/// `text` as a bracketed paste, as a terminal sends it.
fn paste(text: &str) -> String {
    format!("\x1b[200~{text}\x1b[201~")
}

/// The Up key, which recalls the line before from history.
const UP: &str = "\x1b[A";

#[test]
fn e2e_a_comma_and_a_blank_before_a_command_word_runs_the_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[
            ", resume",
            "  , context  ",
            ", away",
            ", shell",
            ", compact",
            ", mode auto",
            ", new",
            ", hello there",
            ", resume the work",
            ", mode auto please",
            ", model",
            "fc -ln -11 > history.txt",
        ],
    );
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            vec!["resume"],
            vec!["context"],
            vec!["away"],
            vec!["shell"],
            vec!["compact"],
            // The value is checked before the line becomes the command.
            vec!["settings", "--mode=auto"],
            vec!["settings", "--mode=auto"],
            // `, new` sends nothing: the next `,` line starts the conversation.
            vec!["new"],
            vec!["send"],
            vec!["send"],
            vec!["settings"],
        ]
    );
    assert_eq!(calls[4].prompt.as_deref(), Some(""), "a bare ,compact has no focus");
    assert_eq!(calls[7].prompt.as_deref(), Some("hello there"));
    assert_eq!(calls[7].settings(), [Some("auto"), None, None]);
    // Any other word after the command word keeps the line a prompt.
    assert_eq!(calls[8].prompt.as_deref(), Some("resume the work"));
    assert_eq!(calls[9].prompt.as_deref(), Some("mode auto please"));
    // History keeps the line that ran, and the blanks before it.
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(
        history.lines().map(str::trim_end).collect::<Vec<_>>(),
        [
            ",resume",
            "  ,context",
            ",away",
            ",shell",
            ",compact",
            ",mode auto",
            ",new",
            ", hello there",
            ", resume the work",
            ", mode auto please",
            ",model",
        ]
    );
}

#[test]
fn e2e_in_sticky_mode_a_bare_command_word_runs_as_its_command() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(
        &home,
        UTF8,
        &["<C-Space>", "resume", " context ", "resume the work", "🤖 shell", "<C-Space>"],
    );
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["resume"], vec!["context"], vec!["send"], vec!["shell"]]);
    assert_eq!(calls[2].prompt.as_deref(), Some("resume the work"));
}

#[test]
fn e2e_a_paste_of_comma_lines_sends_the_first_and_queues_the_others() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let pasted = ", fix s3cret-one\n,run s3cret-two\n\n  , and s3cret-three; then *.rs";
    let screen =
        type_lines(&home, &[&paste(pasted), "fc -ln -1 > history.txt", &format!("{UP}{UP}")]);
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"], vec!["send"]], "Enter on the line from history");
    for call in &calls {
        assert_eq!(call.prompt.as_deref(), Some("fix s3cret-one"));
        // An unknown `,word` is a prompt with the word, as on a line of its own.
        assert_eq!(
            call.queued_prompts.as_deref(),
            Some("run s3cret-two\nand s3cret-three; then *.rs")
        );
        assert!(!call.cmdline.contains("s3cret"), "readable by every user: {call:?}");
    }
    // The screen shows the paste as it was, and history keeps all of it.
    assert!(screen.contains("and s3cret-three; then *.rs"), "{screen}");
    assert!(!screen.contains("$'\\n'"), "{screen}");
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), pasted.replace('\n', "\\n"));
}

#[test]
fn e2e_a_paste_with_a_line_that_is_no_comma_prompt_stays_one_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[
            &paste(", one\ntwo"),
            &paste(", three\n, resume"),
            &paste(",new four\n, five"),
            &paste(", six\n,! steer"),
        ],
    );
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"], vec!["send"], vec!["new"], vec!["send"]]);
    let sent: Vec<(Option<&str>, Option<&str>)> =
        calls.iter().map(|call| (call.prompt.as_deref(), call.queued_prompts.as_deref())).collect();
    assert_eq!(
        sent,
        [
            (Some("one\ntwo"), Some("")),
            (Some("three\n, resume"), Some("")),
            // `,new` may start the paste: the others wait in the new conversation.
            (Some("four"), Some("five")),
            (Some("six\n,! steer"), Some("")),
        ]
    );
}

#[test]
fn e2e_a_pasted_prompt_of_several_lines_shows_as_pasted_and_history_keeps_it() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let pasted = ", say one\nsay 'two' > x\n";
    let screen =
        type_lines(&home, &[&paste(pasted), "fc -ln -1 > history.txt", &format!("{UP}{UP}")]);
    assert!(!home.path().join("x").exists(), "the second line ran as a command");
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    let prompt = Some("say one\nsay 'two' > x".to_owned());
    assert_eq!(prompts, [prompt.clone(), prompt]);
    // No quoting reaches the screen: the second line shows on a line of its own.
    assert!(!screen.contains("$'\\n'") && !screen.contains(r"say\ one"), "{screen}");
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), ", say one\\nsay 'two' > x");
}

#[test]
fn e2e_a_prompt_of_several_lines_with_a_blank_in_front_keeps_out_of_history() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines(
        &home,
        &[
            "setopt hist_ignore_space",
            "true",
            &paste(" , private one\nprivate two"),
            "fc -ln -1 > history.txt",
        ],
    );
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert_eq!(prompts, [Some("private one\nprivate two".to_owned())]);
    let history = std::fs::read_to_string(home.path().join("history.txt")).unwrap();
    assert_eq!(history.trim_end(), "true");
}

/// As [`DRIVER`], but `$EFR_KEYS` comes in parts split at `<pause>`, with a pause of
/// 0.4 s after each part, as a person types, so ZLE redraws the line, and runs its
/// redraw hooks, after each part.
const PAUSING_DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zmodload zsh/zselect || exit 92
zpty user "TERM=xterm zsh -f -i"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
nul=$'\0'
for part in "${(@s:<pause>:)EFR_KEYS}"; do
  zpty -w -n user "${part//'<C-Space>'/$nul}"
  zselect -t 40
  while zpty -r -t user chunk; do print -rn -- "$chunk"; done
done
while zpty -r user chunk; do print -rn -- "$chunk"; done
"#;

/// Types `parts` into an interactive zsh after a line that sources the plugin, with a
/// pause after each part, then `exit`; returns what the terminal showed.
fn type_slowly(home: &Home, parts: &[&str]) -> String {
    let mut keys = format!("source {}\r<pause>", plugin().display());
    for part in parts {
        keys.push_str(part);
        keys.push_str("<pause>");
    }
    keys.push_str("exit\r!exit\r");
    // NOTE: a known background colour skips the plugin's question to the terminal at
    // load, which would take the keys of its first second.
    let output = home
        .zsh()
        .env("EFR_TERMINAL_BG", "dark")
        .env("EFR_KEYS", keys)
        .args(["-f", "-c", PAUSING_DRIVER])
        .output()
        .unwrap();
    let screen = String::from_utf8_lossy(&output.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}\n{screen}");
    screen
}

/// The arguments of each call of the fake `efr` that is `efr warm`.
fn warms(home: &Home) -> Vec<Vec<String>> {
    home.calls().into_iter().map(|call| call.args).filter(|args| args[0] == "warm").collect()
}

#[test]
fn e2e_a_prompt_line_warms_the_connection_once_while_it_is_typed() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("efr");
    std::fs::create_dir(&runtime).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(runtime.join("daemon.sock")).unwrap();

    type_slowly(
        &home,
        &[
            "echo plain",
            "\r",
            ", one",
            "\r",
            ",",
            " how",
            " is the build",
            "\r",
            ",new start",
            " over",
            "\r",
            "<C-Space>",
            "explain",
            " this",
            "\r",
            "<C-Space>",
        ],
    );

    let all: Vec<Vec<String>> = home.calls().into_iter().map(|call| call.args).collect();
    let warms = warms(&home);
    let tty = |args: &[String]| args.iter().position(|arg| arg == "--tty").map(|at| at + 1);
    assert_eq!(warms.len(), 4, "one warm-up for each prompt line: {all:?}");
    for args in &warms {
        let at = tty(args).expect("the terminal");
        assert!(args[at].starts_with("/dev/"), "{args:?}");
    }
    let new: Vec<bool> = warms.iter().map(|args| args.contains(&"--new".to_owned())).collect();
    assert_eq!(new, [false, false, true, false]);
    // The warm-up carries no text of the prompt, on its command line or in its
    // environment.
    for call in home.calls().iter().filter(|call| call.args[0] == "warm") {
        assert!(!call.cmdline.contains("build") && !call.cmdline.contains("explain"));
        assert_eq!((call.prompt.as_deref(), call.context.as_deref()), (None, None));
    }
}

#[test]
fn e2e_a_line_that_enter_makes_a_prompt_starts_no_warm_up() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("efr");
    std::fs::create_dir(&runtime).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(runtime.join("daemon.sock")).unwrap();

    // Enter makes `, fix the bug` of the line; the redraw after it must not warm.
    type_slowly(&home, &[",fix the bug", "\r", ", go", " on", "\r"]);

    let all: Vec<Vec<String>> = home.calls().into_iter().map(|call| call.args).collect();
    assert_eq!(warms(&home).len(), 1, "only `, go on` warms: {all:?}");
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    assert!(prompts.contains(&Some("fix the bug".to_owned())), "{all:?} {prompts:?}");
}

#[test]
fn e2e_no_warm_up_runs_while_the_daemon_has_no_socket() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();

    type_slowly(&home, &[",", " how", " is the build", "\r"]);

    assert_eq!(warms(&home), Vec::<Vec<String>>::new());
    assert_eq!(home.calls().len(), 1, "only the prompt ran efr");
}

#[test]
fn e2e_efr_warm_0_turns_the_warm_up_off_from_the_next_line() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let runtime = home.path().join("efr");
    std::fs::create_dir(&runtime).unwrap();
    let _socket = std::os::unix::net::UnixListener::bind(runtime.join("daemon.sock")).unwrap();

    type_slowly(
        &home,
        &[
            "EFR_WARM=0",
            "\r",
            ", one",
            " more",
            "\r",
            "<C-Space>",
            "explain",
            " this",
            "\r",
            "<C-Space>",
            "unset EFR_WARM",
            "\r",
            ", go",
            " on",
            "\r",
        ],
    );

    let all: Vec<Vec<String>> = home.calls().into_iter().map(|call| call.args).collect();
    assert_eq!(warms(&home).len(), 1, "only `, go on` warms: {all:?}");
    let prompts: Vec<Option<String>> = home.calls().into_iter().map(|call| call.prompt).collect();
    for prompt in ["one more", "explain this", "go on"] {
        assert!(prompts.contains(&Some(prompt.to_owned())), "{prompt}: {all:?} {prompts:?}");
    }
}

mod busy;
mod look;
mod paste;
mod wake;

/// The colours of the `@path` words that [`RECORD_LINES`] recorded in `home`: for each
/// line, where each word starts and its style.
fn attach_colours(home: &Home) -> Vec<(String, Vec<(usize, String)>)> {
    let typed = std::fs::read_to_string(home.path().join("typed.txt")).unwrap();
    typed
        .lines()
        .map(|line| {
            let (shown, highlights) = line.rsplit_once('|').unwrap();
            let words = highlights
                .split(';')
                .filter(|entry| entry.ends_with(" memo=efr-attach"))
                .map(|entry| {
                    let words: Vec<&str> = entry.split(' ').collect();
                    (words[0].parse().unwrap(), words[2].to_owned())
                })
                .collect();
            (shown.to_owned(), words)
        })
        .collect()
}

/// TM-Attach 1: while a prompt line is typed, each `@path` word that names a regular
/// file takes the accent colour: a path below the directory, in quotes, with an escaped
/// blank as a drop writes it, and before the `?` of a sentence. Words that name nothing,
/// and a line that is no prompt, stay plain.
#[test]
fn e2e_an_at_path_word_that_names_a_file_takes_the_accent_colour() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::create_dir(home.path().join("docs")).unwrap();
    for file in ["docs/shot.png", "my file.png", "new logo.png"] {
        std::fs::write(home.path().join(file), "x").unwrap();
    }
    let env = [("EFR_TEST_TERM", "xterm-256color")];
    type_lines_with(
        &home,
        &env,
        &[
            RECORD_LINES[0],
            ", why is @docs/shot.png? cut off\u{18}\u{12}\u{15}",
            ", compare @\"my file.png\" with @new\\ logo.png\u{18}\u{12}\u{15}",
            ", ask @alice why @types/node pins @src\u{18}\u{12}\u{15}",
            "ls @docs/shot.png\u{18}\u{12}\u{15}",
            "<C-Space>",
            "what is @docs/shot.png\u{18}\u{12}\u{15}",
            "<C-Space>",
        ],
    );
    let accent = || "fg=yellow".to_owned();
    assert_eq!(
        attach_colours(&home),
        [
            (", why is @docs/shot.png? cut off".to_owned(), vec![(9, accent())]),
            (
                r#", compare @"my file.png" with @new\ logo.png"#.to_owned(),
                vec![(10, accent()), (30, accent())]
            ),
            (", ask @alice why @types/node pins @src".to_owned(), vec![]),
            ("ls @docs/shot.png".to_owned(), vec![]),
            ("* what is @docs/shot.png".to_owned(), vec![(8, accent())]),
        ]
    );
}

/// After `@` on a `,`, `,new` or `,!` line, Tab completes a file name; each other word
/// completes as before.
#[test]
fn e2e_tab_after_an_at_sign_completes_a_file_name() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::write(home.path().join("shot.png"), "x").unwrap();
    std::fs::write(home.path().join("notes.md"), "x").unwrap();
    type_lines(
        &home,
        &[
            "autoload -Uz compinit; compinit -u -D",
            RECORD_LINES[0],
            ", why @sh\t\u{18}\u{12}\u{15}",
            ",new see @no\t\u{18}\u{12}\u{15}",
            ",! look at @sh\t\u{18}\u{12}\u{15}",
            ", plain no\t\u{18}\u{12}\u{15}",
        ],
    );
    let shown: Vec<String> = attach_colours(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(
        shown,
        [", why @shot.png ", ",new see @notes.md ", ",! look at @shot.png ", ", plain notes.md "]
    );
}

/// With interactive_comments the rest of a `,` line is a comment, and zsh completes it
/// in the context -command-: Tab after `@` still completes a file name there, and a
/// plain command word still completes a command.
#[test]
fn e2e_tab_after_an_at_sign_completes_a_file_name_with_interactive_comments() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    std::fs::write(home.path().join("shot.png"), "x").unwrap();
    type_lines(
        &home,
        &[
            "autoload -Uz compinit; compinit -u -D; setopt interactive_comments",
            RECORD_LINES[0],
            ", why @sh\t\u{18}\u{12}\u{15}",
            ",! look at @sh\t\u{18}\u{12}\u{15}",
            "setop\t\u{18}\u{12}\u{15}",
        ],
    );
    let shown: Vec<String> = attach_colours(&home).into_iter().map(|(shown, _)| shown).collect();
    assert_eq!(shown, [", why @shot.png ", ",! look at @shot.png ", "setopt "]);
}

/// The built `efr` uploads the file of an `@path` word to the daemon, which sends the
/// model its label before the prompt text, and the prompt text keeps the word.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn e2e_the_built_efr_attaches_the_file_of_an_at_path_word() {
    if !zsh_tests_enabled() {
        return;
    }
    let server = ResponsesServer::start().await;
    server.push(ResponsesAnswer::text("It lists two steps."));
    let daemon = TestDaemon::builder().responses(&server).start().await.unwrap();
    std::fs::write(daemon.cwd().join("notes.txt"), "1. build\n2. test\n").unwrap();
    let home = Home::new();
    let mut zsh = built_efr_zsh(&home, &daemon, ", what is in @notes.txt");

    let output = tokio::task::spawn_blocking(move || zsh.output().unwrap()).await.unwrap();

    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim_end(), "It lists two steps.");
    // The chip row comes from the prompt's own event, where the view starts to read. A
    // text file goes to every model as a path (`unread_attachments`).
    assert!(stderr.contains("@ text notes.txt 17 B as a path\n"), "{stderr}");
    let [request] = server.received().try_into().unwrap();
    let input = request.body["input"].to_string();
    let label = input.find("<attachment id=\\\"a1\\\" name=\\\"notes.txt\\\"").expect(&input);
    let text = input.find("what is in @notes.txt").expect(&input);
    assert!(label < text, "the label stands before the text: {input}");
    daemon.stop().await.unwrap();
}

#[test]
fn e2e_last_runs_efr_history_last_verbose_with_its_words() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) = run_with(
        &home,
        &[],
        "_efr_turn_mode=auto\n_efr_preexec 'make test'\nfalse; _efr_precmd\n,last\n,last 019a9b1c",
    );
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [vec!["history", "--last", "-v"], vec!["history", "--last", "-v", "019a9b1c"]]
    );
    for call in &calls {
        assert_eq!((call.prompt.as_deref(), call.context.as_deref()), (None, None));
        assert_eq!(call.last_command(), None);
        assert_eq!(call.settings(), [None, None, None], "it hands over no turn settings");
    }
    // `, last` is the command word alone: it runs `,last`.
    let home = Home::new();
    type_lines(&home, &[", last"]);
    assert_eq!(args(&home.calls()), [vec!["history", "--last", "-v"]]);

    // A typo of it stays on the line with a hint; `,salt`, a word with its letters, is a
    // prompt.
    let home = Home::new();
    let screen = type_lines(&home, &[",lsta", "\x15", ",salt or sugar in the dough?"]);
    assert!(screen.contains("efr: ,lsta is no command; did you mean ,last?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("salt or sugar in the dough?"));
}

#[test]
fn e2e_copy_runs_efr_copy_with_its_words_and_hands_nothing_over() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (_, status) =
        run_with(&home, &[], "_efr_preexec 'make test'\nfalse; _efr_precmd\n,copy\n,copy 019a9b1c");
    assert_eq!(status, Some(0));
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["copy"], vec!["copy", "019a9b1c"]]);
    for call in &calls {
        assert_eq!((call.prompt.as_deref(), call.context.as_deref()), (None, None));
        assert_eq!(call.last_command(), None);
    }
    // `, copy` is the command word alone: it runs `,copy`.
    let home = Home::new();
    type_lines(&home, &[", copy"]);
    assert_eq!(args(&home.calls()), [vec!["copy"]]);

    // A typo of it stays on the line with a hint; one edit from it is a prompt.
    let home = Home::new();
    let screen = type_lines(&home, &[",ocpy", "\x15", ",cozy reading list for winter"]);
    assert!(screen.contains("efr: ,ocpy is no command; did you mean ,copy?"), "{screen}");
    let calls = home.calls();
    assert_eq!(args(&calls), [vec!["send"]]);
    assert_eq!(calls[0].prompt.as_deref(), Some("cozy reading list for winter"));
}

/// The plugin exports the `,model` pick in EFR_TERMINAL_MODEL for `efr models`, and
/// unsets it for `,model default`. A shell that started from a terminal with a pick
/// inherits the variable; the plugin of the new shell has no pick, so it unsets it.
#[test]
fn e2e_a_model_pick_is_exported_for_efr_models_until_it_is_cleared() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let env = [("EFR_TERMINAL_MODEL", "claude-opus-5-5")];
    run_with(&home, &env, "efr models\n,model gpt-5.4\nefr models\n,model default\nefr models");
    let calls = home.calls();
    assert_eq!(
        args(&calls),
        [
            vec!["models"],
            vec!["settings", "--model=gpt-5.4"],
            vec!["models"],
            vec!["settings"],
            vec!["models"]
        ]
    );
    let models: Vec<Option<&str>> = calls
        .iter()
        .filter(|call| call.args == ["models"])
        .map(|call| call.terminal_model.as_deref())
        .collect();
    assert_eq!(models, [None, Some("gpt-5.4"), None]);
    // A pick that the shell got from EFR_MODEL is this terminal's pick from the start.
    let home = Home::new();
    run_with(&home, &[("EFR_MODEL", "b/gpt-5.5")], "efr models");
    assert_eq!(home.calls()[0].terminal_model.as_deref(), Some("b/gpt-5.5"));
}

/// Ctrl+O on an empty line runs `,last`; with text on the line it runs the widget that
/// the key had before, here `accept-line-and-down-history` of the emacs keymap, which
/// runs the line.
#[test]
fn e2e_ctrl_o_on_an_empty_line_runs_last_and_else_its_old_widget() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(&home, &["\x0f", "print -r -- $((6 * 7))\x0f"]);
    assert_eq!(args(&home.calls()), [vec!["history", "--last", "-v"]], "{screen}");
    assert!(screen.contains("\r\n42\r\n"), "the old widget ran the line: {screen}");
}

/// With the viins keymap as `main` (`bindkey -v`), Ctrl+O on an empty line runs
/// `,last`, and with text on the line it runs the old widget of viins, `self-insert`,
/// which puts the key on the line, so no `efr` runs.
#[test]
fn e2e_ctrl_o_in_the_viins_keymap_runs_last_and_else_its_old_widget() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(&home, &["bindkey -v", "\x0f", "print -r -- x\x0f"]);
    assert_eq!(args(&home.calls()), [vec!["history", "--last", "-v"]], "{screen}");
    assert!(screen.contains("\r\nx\x0f\r\n"), "self-insert put the key on the line: {screen}");
}

/// Ctrl+O on an empty line that goes on (PS2) runs the old widget, not `,last`: a
/// `,last` there would run in the body of the `if`.
#[test]
fn e2e_ctrl_o_on_an_empty_continuation_line_runs_no_last() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let screen = type_lines(&home, &["if true; then", "\x0f", "print -r -- done", "fi"]);
    assert!(home.calls().is_empty(), "{screen}");
    assert!(screen.contains("\r\ndone\r\n"), "the if ran: {screen}");
}

/// The plugin keeps the widget of Ctrl+O of each keymap once, also when it is sourced
/// again, and leaves the vicmd keymap alone.
#[test]
fn e2e_ctrl_o_keeps_its_old_widgets_once_and_leaves_vicmd_alone() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let script = format!(
        "source {}\nprint -r -- $_efr_last_widgets[emacs] $_efr_last_widgets[viins]\n\
         bindkey -M emacs '^O'; bindkey -M viins '^O'; bindkey -M vicmd '^O'",
        plugin().display()
    );
    let shown = run_in(&home, &script);
    assert_eq!(
        shown,
        "accept-line-and-down-history self-insert\n\"^O\" _efr_last_key\n\"^O\" _efr_last_key\n\
         \"^O\" undefined-key\n"
    );
}

/// In sticky mode Ctrl+O on an empty line runs `,last` too: the plugin lets a line that
/// starts with `,` through, so no prompt goes to the agent.
#[test]
fn e2e_ctrl_o_in_sticky_mode_runs_last_and_sends_no_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    type_lines_with(&home, UTF8, &["<C-Space>", "\x0f", "<C-Space>"]);
    assert_eq!(args(&home.calls()), [vec!["history", "--last", "-v"]]);
}

/// Exactly one empty row stands between the done row that `,last` prints and the next
/// prompt: efr writes it, and the plugin adds none.
#[test]
fn e2e_one_empty_row_stands_between_the_done_row_and_the_next_prompt() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    home.output("history", "  \u{2713} done  41s \u{b7} ctx 9%\n\n");
    let screen = type_lines_with(&home, &[("PS1", "next> ")], &["\x0f"]);
    let (_, after) = screen.split_once("ctx 9%").expect(&screen);
    let between: String = after.split("next> ").next().unwrap_or_default().to_owned();
    let bare = between.replace(|c: char| c != '\r' && c != '\n', "");
    assert_eq!(bare.matches('\n').count(), 2, "one empty row: {between:?}");
}
