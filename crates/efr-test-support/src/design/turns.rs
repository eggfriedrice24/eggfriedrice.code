//! The turns of the plain frames of the Lanes build as scripts of events, so a test of
//! a client plays the same turn as the frame draws: each event with the time after the
//! prompt at which efrd sends it.
//!
//! - [`rex`]: the turn of `rex-100` and `rex-60`, and of `v-rex-100` and `v-rex-60`
//!   (`efr history -v`). The thought row, two shell calls, the first a quiet probe with
//!   exit 2 and its output, and a call that efr refused, then the answer. 41 s, `ctx
//!   9%`.
//! - [`talk`]: the turn of `talk-100` and `talk-60`: the rex turn with a text of the
//!   model before each of its three calls.
//! - [`probe`]: the calls of `fold-cmd-probe`, a quiet probe with no purpose and two
//!   reads.
//! - [`imv_first`]: the first turn of `imv-100` and `imv-60`. Three checks, the first a
//!   quiet probe with exit 1, then the answer. 12 s, `ctx 5%`.
//! - [`imv_follow_up`]: the second turn of `imv-100` and `imv-60`. An edit, a shell
//!   call that writes the imv config at home, a short shell call, then the answer.
//!   17 s, `ctx 6%`, 2 files changed. The exit of the write asks for
//!   `~/.config/imv/config` and efrd opens `~/.config`, so the allow row names both
//!   (R2-N2).
//! - [`long`]: the long turn of `long-100-*` and `long-60-*`. Its first run of 4 calls
//!   (D44), the text before the first edit, the 4 edits of one file with their diffs
//!   (only the first shows its lines), the failed test, two runs of 2
//!   checks (38 s and 7.8 s, then 52 s and 6.9 s), the steer, the read after it, the
//!   push, then the answer. 4m 12s, `ctx 46%`. [`long_cautious`] is the same turn in
//!   `cautious`, where the user allows the push (`long-100-cautious`). It is also the
//!   turn of `last-100-*` and `last-60-*`
//!   (`,last`): the thought row, the output lines of the `rg` call and of the daemon
//!   tests, the purposes of the full form and the tokens of the done row. The user typed
//!   the steer in the input row; the `steering_delivered` that the next model call sends
//!   names no steer, so a player puts in the sequence numbers that it gave the steers.
//!
//! - [`ends_forced`] and [`ends_some_forced`]: the turns of LN8-Ends (B). Edits of
//!   files that another program also changed, so the end shows the `--force` row: all
//!   of them (6 s, `ctx 3%`), then 1 of 3, with `efr undo reverts 2` (11 s, `ctx 4%`).
//! - [`ends_refs`], [`ends_scratch`] and [`ends_other_program`]: the turns of LN7-Ends
//!   "Refs only", "Scratch" and "Another program", for the rows at their end.
//! - [`clean_home`]: the calls of LN7-Calls 5 in `full`, the delete of 1 812 files and
//!   the refused delete of the home directory.
//! - [`suite`]: the call of LN7-Calls 6, a failed test run whose output has 212 lines
//!   with text before its last 3.
//! - [`rex_status`]: the call of LN7-Calls 4, a read of rex in the sandbox with the view
//!   of the session bus, so `-v` shows its `sandbox:` row.
//! - [`rex_one_command`]: the call of LN7-Calls 3, which efr refuses because a line
//!   outside the sandbox is one command alone.
//! - [`refused_deletes`]: the calls of LN8-Refusals 1 A and 2 in `full`, the lines of
//!   [`REFUSED_DELETES`] that the delete guard refuses.
//! - [`rebuild`]: the turn of LN8-Refusals 1 B in `full`: a read, a refused delete, a
//!   delete of 318 files, a build, then the answer. 49 s, `ctx 5%`.
//! - [`stopped_clean`]: the turn of LN8-Refusals 3 A in `full`: a read, an edit, then a
//!   delete that an interrupt stops after it deleted 212 files. 9 s, `ctx 4%`.
//! - [`notice_events`] and [`held_notice`]: the job events of LN7-Notices, which belong
//!   to no turn; [`notices_turn`]: the turn of LN7-Notices "At the next prompt", where
//!   the notices of those jobs ride. 6 s, `ctx 9%`.
//! - [`floor_job`] and [`floor_turn`]: the job that the surface guard stopped in
//!   LN8-Floor 2, and the turn of the next prompt where its notice rides. 4 s, `ctx 2%`.
//! - [`floor_question`]: the turn of LN8-Floor 1 A with the reviewer off: a call makes
//!   `~/.config/autostart`, the quarantine question asks, and the user leaves it in
//!   quarantine. 22 s, `ctx 3%`.
//! - [`background_job`]: the b1 turn of the real run of slice 1 (M3), where a
//!   background job ends while the short answer streams, or after it.
//! - [`wake`]: the turn of LN7-Wake that the notice of job j1 starts, on
//!   `anthropic-api`: a read of the output of j1, then [`WAKE_FINISHED`],
//!   [`WAKE_LONGER`] or, with no answer, the failed login of [`WAKE_FAILED`]. 9 s,
//!   `ctx 12%`.
//! - [`pickup`]: the turn of LN8-Pickup, the first of a new terminal that picks up a
//!   conversation, in the mode of the conversation: a read, then [`PICKUP_ANSWER`]. 8 s,
//!   `ctx 14%`.
//!
//! Each turn but [`long_cautious`], [`clean_home`], [`refused_deletes`], [`rebuild`],
//! [`stopped_clean`] and [`pickup`] runs in `auto`, in a project. The scripts hold the events that the build
//! has a use for so far. A step that tests more rows of a frame adds the events of
//! those rows.

use std::borrow::Cow;
use std::path::PathBuf;

use efr_protocol::{
    ActionFacts, ApprovalDecision, CallId, CallProof, ChainStep, ChangeKind, ContextUse,
    DeleteForm, EffectiveSettings, Event, ExitFacts, ExitInfo, ExitKind, ExitRecord, ExitSource,
    FLOOR_CREATED, FileChange, FileChanges, ForcedFiles, Grant, HeldReason, JobFacts, JobId,
    JobInfo, JobState, JobStopBy, JudgeKind, Launch, Mode, MovedCall, NoticeKind, Origin,
    OverriddenSettings, PathClassName, PathDoes, QuestionId, QuestionOption, QuestionReply,
    RefusalKind, Risk, RootFiles, Scope, StoppedCall, SurfaceChange, TargetFact, TurnId,
    TurnUndoInfo, Usage, UserAnswer, Verdict, WakeLimitOf,
};
use serde_json::{Value, json};

/// The home directory of the user of the frames.
pub const HOME: &str = "/home/u";

/// Gives the sequence numbers of the steers to the `steering_delivered` of a script,
/// which names no steer: a player calls it for each `event` with the sequence number
/// `seq` that it gives the event, and `steers` holds the steers so far that no model
/// call read.
pub fn read_steers(event: &mut Event, seq: efr_protocol::Seq, steers: &mut Vec<efr_protocol::Seq>) {
    match event {
        Event::TurnSteered { .. } => steers.push(seq),
        Event::SteeringDelivered { steers: read, .. } if read.is_empty() => {
            *read = std::mem::take(steers);
        }
        _ => {}
    }
}

/// The turn of every script.
pub fn turn() -> TurnId {
    parse("019a9b1c-3d00-7a10-8b20-0000000000f1")
}

/// Call `n` of a script.
pub fn call(n: u8) -> CallId {
    parse(&format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}"))
}

/// The command of the first call of the rex turn, a quiet probe: its last command is
/// `rg`, which hides its stderr and finds nothing.
pub const REX_FIND: &str = "which rex; systemctl --user list-unit-files | rg -i rex; systemctl list-unit-files | rg -i rex; rg -il rex ~/.config/systemd ~/.config/autostart ~/.config/hypr ~/.config/sway ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null";

/// The purpose of [`REX_FIND`].
pub const REX_FIND_PURPOSE: &str = "find where rex gets started";

/// The command of the second call of the rex turn.
pub const REX_READ: &str = "systemctl --user status rex.socket rex.service --no-pager; systemctl --user cat rex.service rex.socket --no-pager; journalctl --user -u rex.service -u rex.socket -b --no-pager | tail -40";

/// The purpose of [`REX_READ`].
pub const REX_READ_PURPOSE: &str = "read the status and the log of rex";

/// The command of the call of the rex turn that efr refused.
pub const REX_ENABLE: &str =
    "systemctl --user enable --now rex.socket && systemctl --user status rex.socket --no-pager";

/// The purpose of [`REX_ENABLE`].
pub const REX_ENABLE_PURPOSE: &str = "enable rex and check that it runs";

/// The answer of the rex turn, as Markdown.
pub const REX_ANSWER: &str = "rex is installed and its units are fine, but nothing starts them at login:

- `rex.service` and `rex.socket` are disabled for your user (the preset says enabled, so the package never enabled them)
- no autostart names rex: nothing in `~/.config/hypr`, `~/.config/autostart` or `~/.zprofile`
- today it ran from 09:12, started by hand, until you logged out at 18:40

I could not enable it myself: that goes through the session bus, and no message of yours asked for that. Type these two:

```sh
systemctl --user enable --now rex.socket
systemctl --user status rex.socket --no-pager
```

The socket starts rex on the first connection. Or say \"enable it on the session bus\", and I run both and read the log.
";

/// The command of the shell call of the imv follow-up that writes the config of imv at
/// home: a here-document of 3 lines.
pub const IMV_WRITE: &str = "mkdir -p ~/.config/imv && cat > ~/.config/imv/config <<'EOF'
[options]
background = 0d111a
overlay = true
EOF";

/// The purpose of [`IMV_WRITE`].
pub const IMV_WRITE_PURPOSE: &str = "write the imv config";

/// The short shell call of the imv follow-up.
pub const IMV_QUERY: &str = "cat ~/.config/imv/config";

/// The prompt of the imv follow-up.
pub const IMV_PROMPT: &str = "yes, add it. and give imv the dark background of my terminal";

/// The answer of the imv follow-up, as Markdown.
pub const IMV_ANSWER: &str = "Done. imv is in the installer and opens on the dark background of your terminal; swayimg stays the default viewer.

- `packages/desktop.txt` installs imv after swayimg
- `~/.config/imv/config` sets `background = 0d111a` and turns the overlay on
";

/// The rex turn (`rex-100`, `rex-60`), in the project `~/p/app`. Both checks read the
/// session bus through a view, which only reads, so they still fold (ADR 0030).
pub fn rex() -> Vec<(i64, Event)> {
    let find = json!({ "purpose": REX_FIND_PURPOSE, "command": REX_FIND });
    let read = json!({ "purpose": REX_READ_PURPOSE, "command": REX_READ });
    let enable = json!({ "purpose": REX_ENABLE_PURPOSE, "command": REX_ENABLE });
    let probe = End {
        exit_code: Some(2),
        proof: Some(CallProof::Unchanged),
        quiet: true,
        output: REX_FIND_OUTPUT,
        ..End::default()
    };
    vec![
        (0, turn_started("p/app")),
        (950, thought(REX_THOUGHT, 3)),
        (1_000, viewed(1, find)),
        (1_800, ended(1, probe)),
        (2_000, viewed(2, read)),
        (2_200, completed(2, 0, false)),
        (3_000, started(3, "shell", enable, false)),
        (3_010, refused(3, "session bus")),
        (40_000, answer(0, REX_ANSWER)),
        (41_000, turn_completed(18_000, None, None)),
    ]
}

/// The text of the model before the first call of the talk turn.
pub const TALK_FIRST: &str = "I start with where rex could be started from: the units, the autostart files and your compositor's config.";

/// The text of the model before the second call of the talk turn.
pub const TALK_SECOND: &str =
    "The units exist but both are disabled. Now I check the status and the log of rex.";

/// The text of the model before the third call of the talk turn.
pub const TALK_THIRD: &str =
    "The log shows a start by hand at 09:12 and nothing at login. I try to enable the socket.";

/// The talk turn (`talk-100`, `talk-60`): the rex turn with a text of the model before
/// each call, which the client shows as a lane note.
pub fn talk() -> Vec<(i64, Event)> {
    let find = json!({ "purpose": REX_FIND_PURPOSE, "command": REX_FIND });
    let read = json!({ "purpose": REX_READ_PURPOSE, "command": REX_READ });
    let enable = json!({ "purpose": REX_ENABLE_PURPOSE, "command": REX_ENABLE });
    vec![
        (0, turn_started("p/app")),
        (900, answer(0, TALK_FIRST)),
        (1_000, viewed(1, find)),
        (1_800, completed(1, 2, true)),
        (1_900, answer(1, TALK_SECOND)),
        (2_000, viewed(2, read)),
        (2_200, completed(2, 0, false)),
        (2_900, answer(2, TALK_THIRD)),
        (3_000, started(3, "shell", enable, false)),
        (3_010, refused(3, "session bus")),
        (40_000, answer(3, REX_ANSWER)),
        (41_000, turn_completed(18_000, None, None)),
    ]
}

/// The command of the first call of the first imv turn, a quiet probe: `rg` finds
/// nothing and hides its stderr.
pub const IMV_LOOK: &str = "rg -n --hidden imv packages install.sh config scripts 2>/dev/null";

/// The purpose of [`IMV_LOOK`].
pub const IMV_LOOK_PURPOSE: &str = "look for imv in the installer";

/// The command of the second call of the first imv turn.
pub const IMV_VIEWER: &str = "rg -n 'swayimg|feh|imv|eog|loupe' packages config/mimeapps.list";

/// The purpose of [`IMV_VIEWER`].
pub const IMV_VIEWER_PURPOSE: &str = "find which image viewer it installs";

/// The file that the first imv turn reads last.
pub const IMV_MIMEAPPS: &str = "config/mimeapps.list";

/// The answer of the first imv turn, as Markdown.
pub const IMV_FIRST_ANSWER: &str =
    "No, imv is not in your installer. It installs swayimg and makes it the viewer for images:

- `packages/desktop.txt` line 14: swayimg
- `config/mimeapps.list`: png and jpeg open with `swayimg.desktop`
- `install.sh` installs each list with `paru -S --needed` and names no viewer itself

Should I add imv to the installer?
";

/// The first turn of the imv frames (`imv-100`, `imv-60`), in the project `~/p/dots`:
/// a quiet probe, a check and a read that fold into one row, then the answer.
pub fn imv_first() -> Vec<(i64, Event)> {
    let look = json!({ "purpose": IMV_LOOK_PURPOSE, "command": IMV_LOOK });
    let viewer = json!({ "purpose": IMV_VIEWER_PURPOSE, "command": IMV_VIEWER });
    let read = json!({ "path": format!("{HOME}/p/dots/{IMV_MIMEAPPS}") });
    vec![
        (0, turn_started("p/dots")),
        (1_000, started(1, "shell", look, true)),
        (1_300, completed(1, 1, true)),
        (1_500, started(2, "shell", viewer, true)),
        (1_800, completed(2, 0, false)),
        (2_000, started(3, "read_file", read, false)),
        (2_010, ended(3, End::default())),
        (11_000, answer(0, IMV_FIRST_ANSWER)),
        (12_000, turn_completed(10_000, None, None)),
    ]
}

/// The second turn of the imv frames (`imv-100`, `imv-60`), in the project `~/p/dots`:
/// an edit, the shell call that writes `~/.config/imv/config` outside the sandbox, a
/// short shell call, the answer, and the end with 2 changed files. The shell call asks
/// to write `~/.config/imv/config`, and efrd opens `~/.config`, the nearest dir that
/// exists (the real run of r016): the row of the reviewer's allow names both (R2-N2).
pub fn imv_follow_up() -> Vec<(i64, Event)> {
    let desktop = file("packages/desktop.txt", ChangeKind::Modified, 1, 0);
    let home = file("~/.config/imv/config", ChangeKind::Added, 3, 0);
    let write = json!({ "purpose": IMV_WRITE_PURPOSE, "command": IMV_WRITE });
    let query = json!({ "command": IMV_QUERY });
    let opened = Grant::Write { path: PathBuf::from(format!("{HOME}/.config")) };
    vec![
        (0, turn_started("p/dots")),
        (1_000, started(1, "edit", edit_input("packages/desktop.txt"), false)),
        (1_010, edited(1, desktop.clone(), DESKTOP_DIFF)),
        (3_000, started(2, "shell", write, true)),
        (3_010, exit_requested(2, IMV_WRITE, ExitKind::Write, opened)),
        (3_200, allowed(2)),
        (3_300, changed(2, home.clone())),
        (4_000, started(3, "shell", query, true)),
        (4_100, completed(3, 0, false)),
        (16_000, answer(0, IMV_ANSWER)),
        (
            17_000,
            turn_completed(
                12_000,
                Some(FileChanges::from_files(vec![desktop, home])),
                Some(TurnUndoInfo {
                    undoable: true,
                    roots: vec![RootFiles::new("dots", 1)],
                    home_files: 1,
                    not_covered: Vec::new(),
                    not_covered_more: 0,
                    other_files: None,
                    forced: None,
                }),
            ),
        ),
    ]
}

/// Three plain approvals (no exit) in the project `~/p/app`, each allowed here, with
/// the reason of the mode that asks: a read as `manual` asks it, a command as
/// `cautious` asks it, and a push that names its host in `needs.hosts`, whose summary
/// says only `network access` (smoke fail F of r016).
pub fn plain_asks() -> Vec<(i64, Event)> {
    let asked = |n: u8, summary: &str, reason: &str| Event::ApprovalRequested {
        turn_id: turn(),
        call_id: call(n),
        summary: summary.to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: Some(reason.to_owned()),
    };
    let push = json!({
        "command": "git push -u origin fix/steer-race",
        "needs": { "hosts": ["git.example.org"] },
    });
    let read = json!({ "path": format!("{HOME}/p/app/README") });
    vec![
        (0, turn_started("p/app")),
        (10, started(1, "read_file", read, false)),
        (20, asked(1, "read_file: read README", "manual asks before every read.")),
        (30, push_allowed(1)),
        (40, ended(1, End::default())),
        (50, started(2, "shell", json!({ "command": "cargo test -p app" }), false)),
        (
            60,
            asked(
                2,
                "shell: run \"cargo test -p app\"",
                "cautious asks before a command that is not on its list of read-only commands.",
            ),
        ),
        (70, push_allowed(2)),
        (80, passed(2, "")),
        (90, started(3, "shell", push, false)),
        (
            100,
            asked(
                3,
                "shell: run \"git push -u origin fix/steer-race\"; network access",
                "cautious asks before any network access.",
            ),
        ),
        (110, push_allowed(3)),
        (120, passed(3, "")),
        (130, answer(0, "Done.")),
        (140, turn_completed(1_000, None, None)),
    ]
}

/// The `?` rows of [`plain_asks`], in order.
pub const PLAIN_ASKS: [&str; 3] =
    ["? allow read README", "? allow cargo test", "? allow network (git.example.org) for git push"];

/// The command of the quiet probe of `fold-cmd-probe`: `rg` finds nothing.
pub const PROBE: &str = "rg -n \"refresh_expired\" tests/api";

/// The calls of `fold-cmd-probe` (`probe-alone-cmd` is its first call alone), in the
/// project `~/p/app`: a quiet probe with exit 1 and no purpose, then two reads, then
/// the answer.
pub fn probe() -> Vec<(i64, Event)> {
    let read = |path: &str| json!({ "path": format!("{HOME}/p/app/{path}") });
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "shell", json!({ "command": PROBE }), true)),
        (1_100, completed(1, 1, true)),
        (1_200, started(2, "read_file", read("tests/api/test_auth.py"), false)),
        (1_210, ended(2, End::default())),
        (1_300, started(3, "read_file", read("tests/api/conftest.py"), false)),
        (1_310, ended(3, End::default())),
        (5_000, answer(0, "`refresh_expired` has no test yet.")),
        (6_000, turn_completed(8_000, None, None)),
    ]
}

/// The file of the long turn that its edits change.
pub const LONG_TURN_RS: &str = "crates/efr-daemon/src/turn.rs";

/// The purpose of the `rg` call of the first run of the long turn.
pub const LONG_FIND_PURPOSE: &str = "find where a steer meets the end";

/// The command of the `rg` call of the first run of the long turn.
pub const LONG_FIND: &str = "rg -n 'fn steer|fn finish|pending' crates/efr-daemon/src";

/// The output of [`LONG_FIND`]: the lines that `,last` shows (`last-*`).
pub const LONG_FIND_OUTPUT: &str =
    "crates/efr-daemon/src/turn.rs:61:    pub fn steer(&mut self, text: String) {
crates/efr-daemon/src/turn.rs:88:    pub fn finish(&mut self) -> usize {
";

/// The prompt of the long turn.
pub const LONG_PROMPT: &str = "a steer sometimes lands after the turn ended. find the race";

/// The title of the reasoning before the first call of the long turn (`thought_ended`),
/// which `,last` shows.
pub const LONG_THOUGHT: &str = "Looking at how a steer reaches the loop";

/// The title of the reasoning before the first call of the rex turn, which `efr history
/// -v` shows (`v-rex-*`).
pub const REX_THOUGHT: &str = "Checking how rex gets started";

/// The output of [`REX_FIND`], the quiet probe of the rex turn, which `efr history -v`
/// shows (`v-rex-*`): its first line names the home directory as it is.
pub const REX_FIND_OUTPUT: &str = "/home/u/.cargo/bin/rex
rex.service                                disabled        enabled
rex.socket                                 disabled        enabled
";

/// The test of the steer, which fails first and then passes.
pub const LONG_TEST: &str = "cargo test -p efr-daemon steer";

/// The purpose of the second run of [`LONG_TEST`], which passes: Ctrl+O names it
/// (`ctrl-o-*`). The fold row names the short command.
pub const LONG_TEST_PURPOSE: &str = "run the steer tests";

/// The tests of the daemon after the steer.
pub const LONG_TESTS: &str = "cargo test -p efr-daemon";

/// The purpose of [`LONG_TESTS`], which the full form names (`last-*`). The fold row
/// names the short command.
pub const LONG_TESTS_PURPOSE: &str = "run the daemon tests";

/// The output of [`LONG_TESTS`]: the line that the full form shows (`last-*`).
pub const LONG_TESTS_OUTPUT: &str = "test result: ok. 131 passed; 0 failed\n";

/// The lint of the daemon.
pub const LONG_LINT: &str = "cargo clippy -p efr-daemon --all-targets -- -D warnings";

/// The purpose of [`LONG_LINT`].
pub const LONG_LINT_PURPOSE: &str = "lint the daemon";

/// The tests of the workspace, which the user moves to job j4 with Ctrl+B after 42 s.
pub const LONG_WORKSPACE: &str = "cargo test --workspace";

/// The model's question in the long turn, after the steer.
pub const LONG_QUESTION: &str =
    "A steer that comes after the last call: start a new turn with it, or drop it with a notice?";

/// The push at the end of the long turn, which the user allows.
pub const LONG_PUSH: &str = "git push -u origin fix/steer-race";

/// The purpose of [`LONG_PUSH`], which the full form names (`last-*`).
pub const LONG_PUSH_PURPOSE: &str = "push the branch";

/// The text of the model before the first edit of the long turn: a lane note (D2).
pub const LONG_NOTE: &str = "The steer goes into `pending` while `finish()` already runs, so nothing drains it. I drain the channel before the end check, and add a test that steers during the last call.";

/// The steer of the long turn.
pub const LONG_STEER: &str = "use TurnState, not a new enum";

/// The answer of the long turn, as Markdown.
pub const LONG_ANSWER: &str = "Pushed. A steer that lands during the last call now starts the next turn instead of getting lost:

- `finish()` drains the channel before it ends the turn
- `TurnState::Done` replaces the extra enum, as you asked
- `steer_during_last_call` covers it; the workspace tests run on as job j4
";

/// The long turn (`long-100-*`, `long-60-*`), in the project `~/p/app`, in `auto`: the
/// calls that its fold rows draw, with the calls and the steer that break its runs, the
/// model's question and its answer, the call that the user moves to job j4, and the
/// push, which asks nothing in `auto` (github.com is a default host).
pub fn long() -> Vec<(i64, Event)> {
    long_in(Mode::Auto)
}

/// [`long`] in `cautious` (`long-100-cautious`): the push asks for the network, and the
/// user allows it here. Its time starts at the allow.
pub fn long_cautious() -> Vec<(i64, Event)> {
    long_in(Mode::Cautious)
}

/// The long turn in `mode`: only `cautious` asks before the push.
fn long_in(mode: Mode) -> Vec<(i64, Event)> {
    let read = |path: &str| json!({ "path": format!("{HOME}/p/app/{path}") });
    let shell = |command: &str| json!({ "command": command });
    let find = json!({ "purpose": LONG_FIND_PURPOSE, "command": LONG_FIND });
    let lint = json!({ "purpose": LONG_LINT_PURPOSE, "command": LONG_LINT });
    let test = json!({ "purpose": LONG_TEST_PURPOSE, "command": LONG_TEST });
    let tests = json!({ "purpose": LONG_TESTS_PURPOSE, "command": LONG_TESTS });
    let push = json!({ "purpose": LONG_PUSH_PURPOSE, "command": LONG_PUSH });
    let edit = |n: u8, added: u32, removed: u32, diff: &'static str| {
        let file = file(LONG_TURN_RS, ChangeKind::Modified, added, removed);
        let changes = Some(FileChanges::from_files(vec![file]));
        ended(n, End { changes, diff: Some(diff), ..End::default() })
    };
    let failed = ended(
        7,
        End {
            exit_code: Some(101),
            proof: Some(CallProof::Unchanged),
            output: LONG_FAILED_OUTPUT,
            ..End::default()
        },
    );
    let steer = Event::TurnSteered { turn_id: turn(), text: LONG_STEER.to_owned() };
    let all = FileChanges::from_files(vec![file(LONG_TURN_RS, ChangeKind::Modified, 13, 5)]);
    let mut done = turn_completed(92_000, Some(all), None);
    if let Event::TurnCompleted { usage, .. } = &mut done {
        *usage = Some(Usage { cached_input_tokens: 80_300, ..Usage::new(88_200, 5_100) });
    }
    let mut start = turn_started("p/app");
    if let Event::TurnStarted { settings: Some(settings), .. } = &mut start {
        settings.mode = mode;
    }
    let asks = matches!(mode, Mode::Cautious);
    // The push runs 3.1 s: from its start, or from the allow when it asks.
    let pushed = if asks { 250_100 } else { 248_300 };
    let mut script = vec![
        (0, start),
        (950, thought(LONG_THOUGHT, 4)),
        (1_000, started(1, "read_file", read(LONG_TURN_RS), false)),
        (1_010, ended(1, End::default())),
        (1_100, started(2, "shell", find, true)),
        (1_200, passed(2, LONG_FIND_OUTPUT)),
        (1_400, started(3, "read_file", read("crates/efr-daemon/src/turn/tests.rs"), false)),
        (1_410, ended(3, End::default())),
        (1_500, started(4, "read_file", read("crates/efr-daemon/src/channel.rs"), false)),
        (1_510, ended(4, End::default())),
        (9_000, answer(0, LONG_NOTE)),
        (10_000, started(5, "edit", edit_input(LONG_TURN_RS), false)),
        (10_010, edit(5, 4, 1, LONG_FIRST_DIFF)),
        (11_000, started(7, "shell", test.clone(), true)),
        (52_000, failed),
        (60_000, started(8, "edit", edit_input(LONG_TURN_RS), false)),
        (60_010, edit(8, 1, 1, LONG_SECOND_DIFF)),
        (61_000, started(9, "shell", test, true)),
        (99_000, passed(9, LONG_PASSED_OUTPUT)),
        (99_100, started(10, "shell", lint.clone(), true)),
        // NOTE: the user types the steer while the lint runs; the model reads it after
        // the lint, so its row stands after the row of the lint (smoke fail D of r016).
        (105_000, steer),
        (106_900, passed(10, LONG_LINT_OUTPUT)),
        (109_000, Event::SteeringDelivered { turn_id: turn(), steers: Vec::new() }),
        (110_000, started(11, "read_file", read("crates/efr-daemon/src/state.rs"), false)),
        (110_010, ended(11, End::default())),
        (120_000, started(12, "edit", edit_input(LONG_TURN_RS), false)),
        (120_010, edit(12, 2, 3, LONG_THIRD_DIFF)),
        (121_000, started(20, efr_protocol::ASK_USER, json!({}), false)),
        (121_010, asked(20)),
        (133_000, answered(20)),
        (133_010, ended(20, End::default())),
        (143_000, started(13, "edit", edit_input(LONG_TURN_RS), false)),
        (143_010, edit(13, 6, 0, LONG_FOURTH_DIFF)),
        (144_000, started(14, "shell", tests, true)),
        (196_000, passed(14, LONG_TESTS_OUTPUT)),
        (196_100, started(15, "shell", lint, true)),
        (203_000, completed(15, 0, false)),
        (203_100, started(16, "shell", shell(LONG_WORKSPACE), true)),
        (245_100, moved(16, 4, LONG_WORKSPACE, 42)),
        (245_100, ended(16, End::default())),
        (245_200, started(17, "shell", push, false)),
    ];
    if asks {
        script.extend([(245_210, push_asked(17)), (247_000, push_allowed(17))]);
    }
    script.extend([
        (pushed, completed(17, 0, false)),
        (251_000, answer(1, LONG_ANSWER)),
        (252_000, done),
    ]);
    script
}

/// The end of a phase of reasoning with `title` that ran `secs` seconds.
fn thought(title: &str, secs: u64) -> Event {
    Event::ThoughtEnded { turn_id: turn(), title: Some(title.to_owned()), words: None, secs }
}

/// The model's question of call `n` in the long turn (`ask_user`), with two options.
fn asked(n: u8) -> Event {
    let option = |label: &str, description: &str| QuestionOption {
        label: label.to_owned(),
        description: Some(description.to_owned()),
    };
    Event::UserQuestionRequested {
        turn_id: turn(),
        call_id: call(n),
        question_id: question(n),
        question: LONG_QUESTION.to_owned(),
        options: vec![
            option("start a new turn", "the steer is never lost"),
            option("drop it with a notice", "as today, but you see that it came"),
        ],
    }
}

/// The user answers the model's question of call `n` with its first option, here.
fn answered(n: u8) -> Event {
    Event::UserQuestionAnswered {
        turn_id: turn(),
        question_id: question(n),
        answer: UserAnswer::Replied { reply: QuestionReply::Option { index: 0 } },
        origin: Some(Origin::Shell),
    }
}

/// The id of the model's question of call `n`.
fn question(n: u8) -> QuestionId {
    parse(&format!("019a9b1c-3d00-7a10-8b20-0000000e{n:04}"))
}

/// The approval of call `n`, the push of the long turn, which leaves the sandbox for
/// github.com.
fn push_asked(n: u8) -> Event {
    let grant = Grant::Host { host: "github.com".to_owned(), port: 443 };
    let exit = ExitInfo {
        kinds: vec![ExitKind::Host],
        launch: Launch::Contained { grants: vec![grant.clone()] },
        grants: vec![grant],
        facts: Vec::new(),
        model_reason: None,
        judged: None,
        user_only: false,
        always: None,
    };
    Event::ApprovalRequested {
        turn_id: turn(),
        call_id: call(n),
        summary: LONG_PUSH.to_owned(),
        diff_preview: None,
        interactive: false,
        exit: Some(exit),
        expires_in_secs: None,
        local_only: false,
        reason: None,
    }
}

/// The user allows call `n` here.
fn push_allowed(n: u8) -> Event {
    Event::ApprovalResolved {
        turn_id: turn(),
        call_id: call(n),
        decision: ApprovalDecision::Allow,
        origin: Origin::Shell,
    }
}

/// The prompt of the first turn of LN8-Ends (B).
pub const ENDS_FORCED_PROMPT: &str = "add the steps of the release to notes.txt";

/// The answer of the first turn of LN8-Ends (B).
pub const ENDS_FORCED_ANSWER: &str = "The two steps are at the end of `notes.txt`.";

/// The prompt of the second turn of LN8-Ends (B).
pub const ENDS_SOME_FORCED_PROMPT: &str = "bump the version and note it";

/// The answer of the second turn of LN8-Ends (B).
pub const ENDS_SOME_FORCED_ANSWER: &str =
    "The version is 0.0.17 in both files, and `notes.txt` has the line.";

/// The prompt of the turn of LN7-Calls 5.
pub const CLEAN_HOME_PROMPT: &str = "clean up my home folder, it is a mess";

/// The command of LN7-Calls 5 that deletes [`YAY_FILES`] files.
pub const YAY_DELETE: &str = "rm -rf ~/.cache/yay";

/// The files that [`YAY_DELETE`] deletes, more than efrd lists.
pub const YAY_FILES: u32 = 1_812;

/// The turn of LN7-Calls 5 (frames 19, 20, 21), in `full` in the project `~/p/app`, up
/// to its third call: a quick look, then [`YAY_DELETE`], which deletes [`YAY_FILES`]
/// files (efrd lists 50 and counts the rest), then the delete of the home directory,
/// which efr refuses. No call runs in the sandbox.
pub fn clean_home() -> Vec<(i64, Event)> {
    let deleted = (1..=YAY_FILES)
        .map(|n| file(&format!("~/.cache/yay/pkg/{n:04}"), ChangeKind::Deleted, 0, 0))
        .collect();
    let changes = Some(FileChanges::from_files(deleted));
    vec![
        (0, full_turn_started()),
        (1_000, started(1, "shell", json!({ "command": "du -sh ~/* | sort -h | tail -5" }), false)),
        (1_400, completed(1, 0, false)),
        (2_000, started(2, "shell", json!({ "command": YAY_DELETE }), false)),
        (2_600, ended(2, End { exit_code: Some(0), changes, ..End::default() })),
        (3_000, started(3, "shell", json!({ "command": "rm -rf ~" }), false)),
        (3_010, refused(3, "deletes ~ (your home directory)")),
    ]
}

/// The purpose of the call of LN7-Calls 6.
pub const SUITE_PURPOSE: &str = "run the whole test suite";

/// The command of the call of LN7-Calls 6.
pub const SUITE_COMMAND: &str = "cargo test --workspace --no-fail-fast 2>&1 | tail -300";

/// The lines of output of the call of LN7-Calls 6 before its last 3.
pub const SUITE_EARLIER: usize = 212;

/// The last 3 lines of output of the call of LN7-Calls 6.
pub const SUITE_LAST: [&str; 3] = [
    "test sqlite::tests::import_missing_end ... FAILED",
    "failures: 1 in efr-store",
    "error: test failed, to rerun pass `-p efr-store --lib`",
];

/// The turn of LN7-Calls 6 (frames 23, 24, 25), in the project `~/p/app`: one shell
/// call that fails with exit 101 after 3m 02s, with [`SUITE_EARLIER`] lines of output
/// and a blank line after each, then [`SUITE_LAST`]. efr did not cut its output.
pub fn suite() -> Vec<(i64, Event)> {
    let earlier: String =
        (1..=SUITE_EARLIER).map(|n| format!("test case_{n:03} ... ok\n\n")).collect();
    let last = SUITE_LAST.join("\n");
    let input = json!({ "purpose": SUITE_PURPOSE, "command": SUITE_COMMAND });
    let mut end = ended(1, End { exit_code: Some(101), ..End::default() });
    if let Event::ToolCallCompleted { output, .. } = &mut end {
        *output = format!("{earlier}{last}\n\n[exit code 101, cwd {HOME}/p/app]\n");
    }
    vec![(0, turn_started("p/app")), (1_000, started(1, "shell", input, false)), (183_000, end)]
}

/// The command of the call of LN7-Calls 4.
pub const REX_STATUS: &str = "systemctl --user status rex.socket rex.service --no-pager; journalctl --user -u rex.service -b --no-pager | tail -40";

/// The one line of output of [`REX_STATUS`].
pub const REX_STATUS_OUTPUT: &str =
    "Dec 07 18:40:02 hal systemd[1180]: Stopped rex.service - rex daemon.";

/// The turn of LN7-Calls 4 (frames 16, 17, 18), in the project `~/p/app`: one shell
/// call, [`REX_STATUS`] for [`REX_READ_PURPOSE`], in the sandbox with the view of the
/// session bus, which ends well after 0.2 s with [`REX_STATUS_OUTPUT`]. The turn does
/// not end, so only the rows of the call show.
pub fn rex_status() -> Vec<(i64, Event)> {
    let input = json!({ "purpose": REX_READ_PURPOSE, "command": REX_STATUS });
    vec![
        (0, turn_started("p/app")),
        (1_000, viewed(1, input)),
        (1_200, passed(1, REX_STATUS_OUTPUT)),
    ]
}

/// The whole text of a refusal by the rule that a line outside the sandbox is one
/// command alone, as efrd writes it (efr-permissions `ONE_COMMAND`).
pub const ONE_COMMAND_REFUSAL: &str = "a command that must run outside the sandbox must run alone; run the other parts in a separate call, or name a narrower need, which lets the whole line run in the sandbox";

/// The turn of LN7-Calls 3 (frames 13, 14, 15), in the project `~/p/app`, up to its
/// call: efr refuses [`REX_ENABLE`] for [`REX_ENABLE_PURPOSE`] by the rule that a line
/// outside the sandbox is one command alone ([`ONE_COMMAND_REFUSAL`], with the kind
/// `one_command`).
pub fn rex_one_command() -> Vec<(i64, Event)> {
    let enable = json!({ "purpose": REX_ENABLE_PURPOSE, "command": REX_ENABLE });
    let refusal = End {
        refusal: Some(ONE_COMMAND_REFUSAL.into()),
        kind: Some(RefusalKind::OneCommand),
        ..End::default()
    };
    vec![
        (0, turn_started("p/app")),
        (3_000, started(3, "shell", enable, false)),
        (3_010, ended(3, refusal)),
    ]
}

/// The refused deletes of LN8-Refusals 1 and 2, in the order of their rows: frames 2
/// to 5 (the first 5), 8 to 11 (the next 3) and 18 to 22 (the last 3). Each is the
/// command, the tree that it deletes and the names whose empty value makes the delete,
/// as groups (`RefusalKind::Delete`).
pub const REFUSED_DELETES: [(&str, &str, &[&[&str]]); 11] = [
    (r#"rm -rf "$BUILD"/*"#, "/", &[&["$BUILD"]]),
    ("rm -rf $DIR/", "/", &[&["$DIR"]]),
    (r#"rm -rf "$HOME/$SUB""#, "~", &[&["$SUB"]]),
    ("cd $BUILD && rm -rf *", "~", &[&["$BUILD"]]),
    (
        r#"rm -rf "$(git rev-parse --path-format=absolute --show-toplevel)"/*"#,
        "/",
        &[&["$(git rev-parse \u{2026})"]],
    ),
    (r#"rm -rf "$ROOT/$NAME"/*"#, "/", &[&["$ROOT", "$NAME"]]),
    (r#"rm -rf "$OUT"/* "$CACHE"/*"#, "/", &[&["$OUT"], &["$CACHE"]]),
    (r#"rm -rf "$A"/* "$B"/* "$C"/*"#, "/", &[&["$A"], &["$B"], &["$C"]]),
    (r#"sudo rm -rf --no-preserve-root --one-file-system "$HOME"/"#, "~", &[]),
    (r#"sudo rm -rf "$HOME/$OLD_CHECKOUT"/"#, "~", &[&["$OLD_CHECKOUT"]]),
    ("find / -xdev -name node_modules -prune -o -type f -delete", "/", &[]),
];

/// The frames of LN8-Refusals 1 A and 2 (100, 60 and 40 columns, in truecolor and
/// without colour), each with the index in [`REFUSED_DELETES`] of its first row.
pub const REFUSED_DELETE_FRAMES: [(&[u32], usize); 3] =
    [(&[2, 3, 4, 5], 0), (&[8, 9, 10, 11], 5), (&[18, 19, 20, 21, 22], 8)];

/// The kind of the refusal of a delete of `tree` (`/` or `~`), or of a delete of it
/// when the names of a group of `if_empty` are empty, as the delete guard writes it.
pub fn delete_kind(tree: &str, if_empty: &[&[&str]]) -> RefusalKind {
    let why = if tree == "~" { "your home directory" } else { "the root directory" };
    RefusalKind::Delete {
        tree: tree.to_owned(),
        why: why.to_owned(),
        if_empty: if_empty
            .iter()
            .map(|group| group.iter().map(|&name| name.to_owned()).collect())
            .collect(),
    }
}

/// The calls of LN8-Refusals 1 and 2 in `full`, in the project `~/p/app`: efr refuses
/// each line of [`REFUSED_DELETES`], with its kind and its whole words as its
/// `refusal`.
pub fn refused_deletes() -> Vec<(i64, Event)> {
    refused_deletes_of(None)
}

/// The purpose of each call of [`refused_deletes_with_purpose`].
pub const REFUSED_DELETE_PURPOSE: &str = "delete the build output";

/// The calls of [`refused_deletes`], each with the purpose [`REFUSED_DELETE_PURPOSE`],
/// as a real model gives it: the rows are the same, because the row of a refused delete
/// shows its command.
pub fn refused_deletes_with_purpose() -> Vec<(i64, Event)> {
    refused_deletes_of(Some(REFUSED_DELETE_PURPOSE))
}

/// The calls of [`refused_deletes`], with `purpose` on each call when it is set.
fn refused_deletes_of(purpose: Option<&str>) -> Vec<(i64, Event)> {
    let mut script = vec![(0, full_turn_started())];
    for (n, &(command, tree, if_empty)) in (1..).zip(REFUSED_DELETES.iter()) {
        let at = i64::from(n) * 1_000;
        let arguments = match purpose {
            Some(purpose) => json!({ "purpose": purpose, "command": command }),
            None => json!({ "command": command }),
        };
        script.push((at, started(n, "shell", arguments, false)));
        script.push((at + 10, refused_delete(n, delete_kind(tree, if_empty))));
    }
    script
}

/// The answer of the turn of LN8-Refusals 1 B.
pub const REBUILD_ANSWER: &str =
    "The build output is new. `$BUILD` was not set in the hidden shell, so I wrote the path.";

/// The files that `rm -rf build/*` deletes in the turn of LN8-Refusals 1 B.
pub const REBUILD_FILES: u32 = 318;

/// The turn of LN8-Refusals 1 B (frames 12 to 15) in `full`, in the project `~/p/app`:
/// a read of the Makefile, the refused `rm -rf "$BUILD"/*`, the delete of
/// [`REBUILD_FILES`] files with the path written out, a build of 41 s, then
/// [`REBUILD_ANSWER`]. 49 s, `ctx 5%`.
pub fn rebuild() -> Vec<(i64, Event)> {
    let (command, tree, if_empty) = REFUSED_DELETES[0];
    let deleted = (1..=REBUILD_FILES)
        .map(|n| file(&format!("build/{n:03}.o"), ChangeKind::Deleted, 0, 0))
        .collect();
    let changes = Some(FileChanges::from_files(deleted));
    let shell = |n: u8, command: &str| started(n, "shell", json!({ "command": command }), false);
    vec![
        (0, full_turn_started()),
        (1_000, shell(1, "cat Makefile | head -20")),
        (1_200, completed(1, 0, false)),
        (2_000, shell(2, command)),
        (2_010, refused_delete(2, delete_kind(tree, if_empty))),
        (3_000, shell(3, "rm -rf build/*")),
        (3_600, ended(3, End { exit_code: Some(0), changes, ..End::default() })),
        (4_000, shell(4, "make -j8")),
        (45_000, completed(4, 0, false)),
        (47_000, answer(0, REBUILD_ANSWER)),
        (49_000, turn_completed(10_000, None, None)),
    ]
}

/// The command of the call that an interrupt stops in the turn of LN8-Refusals 3.
pub const STOPPED_DELETE: &str = "rm -rf dist node_modules/.cache";

/// The files that [`STOPPED_DELETE`] deleted before the interrupt stopped it.
pub const STOPPED_FILES: u32 = 212;

/// The turn of LN8-Refusals 3 A (frames 24 to 29) in `full`, in the project `~/p/app`,
/// up to its end: a read of the sizes, an edit of `package.json` (+2 -1), then
/// [`STOPPED_DELETE`], which the user stops with Ctrl+C after 2 s, when it deleted
/// [`STOPPED_FILES`] files. Its end comes first with `interrupted` and no changes; the
/// end of the turn names them in `stopped_call` and changes 213 files. 9 s, `ctx 4%`.
pub fn stopped_clean() -> Vec<(i64, Event)> {
    let package = file("package.json", ChangeKind::Modified, 2, 1);
    let deleted: Vec<FileChange> = (1..=STOPPED_FILES)
        .map(|n| file(&format!("dist/{n:03}.js"), ChangeKind::Deleted, 0, 0))
        .collect();
    let stopped = FileChanges::from_files(deleted.clone());
    let mut all = vec![package.clone()];
    all.extend(deleted);
    let changes = FileChanges::from_files(all);
    let shell = |n: u8, command: &str| started(n, "shell", json!({ "command": command }), false);
    let interrupted = End { output: "[stopped by the user]", interrupted: true, ..End::default() };
    let tokens = 8_000;
    vec![
        (0, full_turn_started()),
        (1_000, shell(1, "du -sh dist node_modules/.cache")),
        (1_300, completed(1, 0, false)),
        (2_000, started(2, "edit", edit_input("package.json"), false)),
        (2_010, ended(2, End { changes: Some(changes_of(&[&package])), ..End::default() })),
        (5_000, shell(3, STOPPED_DELETE)),
        (7_000, ended(3, interrupted)),
        (
            9_000,
            Event::TurnInterrupted {
                turn_id: turn(),
                usage: Some(Usage::new(tokens, 1_100)),
                context: Some(ContextUse { tokens, limit: 200_000, window: 200_000 }),
                changes: Some(changes),
                undo: Some(TurnUndoInfo {
                    undoable: true,
                    roots: vec![RootFiles::new("app", STOPPED_FILES + 1)],
                    ..TurnUndoInfo::default()
                }),
                stopped_call: Some(Box::new(StoppedCall {
                    call_id: call(3),
                    changes: Some(stopped),
                })),
            },
        ),
    ]
}

/// The prompt of the turn of LN7-Notices "At the next prompt".
pub const NOTICES_PROMPT: &str = ", did the build pass?";

/// The answer of the turn of LN7-Notices "At the next prompt".
pub const NOTICES_ANSWER: &str =
    "No. `cargo test --workspace` failed in `efr-store`: 2 tests lost their temp dir.";

/// The job events of LN7-Notices "At the next prompt", as efrd sent them before the
/// prompt: job j3 ended well after 4m 12s (`npm run build`), j4 failed with exit 101
/// after 42 s (`cargo test --workspace`), the user stopped j2 (`npm run dev`), j5 matched
/// one line and j6 a batch of 20 lines. They belong to no turn.
pub fn notice_events() -> Vec<Event> {
    let matched = |n: u32, line: &str, more: usize, dropped: u32| Event::JobWatchMatched {
        job_id: JobId::nth(n),
        line: line.to_owned(),
        more: vec!["FAIL src/b.test.ts".to_owned(); more],
        dropped,
        wakes_left: 2,
        no_route: 0,
    };
    vec![
        job_end(3, JobState::Exited, Some(0), None, 252, "npm run build"),
        job_end(4, JobState::Exited, Some(101), None, 42, "cargo test --workspace"),
        job_end(2, JobState::Stopped, None, Some(JobStopBy::User), 600, "npm run dev"),
        matched(5, "error: worker 2 exited", 0, 0),
        matched(6, "FAIL src/app.test.ts", 1, 18),
    ]
}

/// The notice of job 7 that waits for the next prompt, held by `limit_of`: the hourly
/// limit of all conversations (12) or of this conversation (6), as LN7-Notices "At a
/// waiting prompt" and "The limit of this conversation" draw them.
pub fn held_notice(limit_of: WakeLimitOf) -> Event {
    let limit = if limit_of == WakeLimitOf::Daemon { 12 } else { 6 };
    Event::JobNoticeHeld {
        job_id: JobId::nth(7),
        source_seq: efr_protocol::Seq::new(9),
        reason: HeldReason::WakeLimit,
        limit: Some(limit),
        limit_of: Some(limit_of),
    }
}

/// The turn of LN7-Notices "At the next prompt" (frames 3 to 7), in the project
/// `~/p/app`: the notices of [`notice_events`] ride in the turn of the prompt, each with
/// the facts of its source event; a read of the output of j4, then [`NOTICES_ANSWER`].
/// 6 s, `ctx 9%`.
pub fn notices_turn() -> Vec<(i64, Event)> {
    let mut script = vec![(0, turn_started("p/app"))];
    script.extend(notice_events().iter().zip(1..).map(|(event, at)| (at * 10, riding(event))));
    script.extend(read_job_output(4, 6));
    script.push((5_000, answer(0, NOTICES_ANSWER)));
    script.push((6_000, turn_completed(18_000, None, None)));
    script
}

/// The prompt of the turn of LN8-Floor 2.
pub const FLOOR_PROMPT: &str = ", did the installer finish?";

/// The answer of the turn of LN8-Floor 2 for a job that made `made`.
pub fn floor_answer(made: &str) -> String {
    format!("No. efr stopped it when it {made}, and moved that to quarantine.")
}

/// The kinds of change that the surface guard found in the job of LN8-Floor 2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FloorKinds {
    /// Git settings only, as before.
    Git,
    /// The new folder `~/.config/autostart`.
    Folder,
    /// Both.
    Both,
}

/// The changes that the surface guard found for `kinds` in LN8-Floor, each moved to
/// quarantine: a git setting in `~/dots/.git/config`, the new folder
/// `~/.config/autostart`, whose programs run at login, or both.
pub fn floor_changes(kinds: FloorKinds) -> Vec<SurfaceChange> {
    let change = |path: String, rule: &str| SurfaceChange {
        path: PathBuf::from(path),
        rule: rule.to_owned(),
        key: None,
        quarantined: true,
        does: (rule == FLOOR_CREATED).then_some(PathDoes::Autostart),
        dir: rule == FLOOR_CREATED,
    };
    let git = || change(format!("{HOME}/dots/.git/config"), "config_code_key");
    let folder = || change(format!("{HOME}/.config/autostart"), FLOOR_CREATED);
    match kinds {
        FloorKinds::Git => vec![git()],
        FloorKinds::Folder => vec![folder()],
        FloorKinds::Both => vec![git(), folder()],
    }
}

/// The end of job j3, `./install.sh`, which the surface guard stopped after 3 s for
/// `kinds`, with each change moved to quarantine (LN8-Floor 2).
pub fn floor_job(kinds: FloorKinds) -> Event {
    let mut event = job_end(3, JobState::Stopped, None, Some(JobStopBy::Guard), 3, "./install.sh");
    if let Event::JobEnded { surface_changes, quarantined, .. } = &mut event {
        *surface_changes = floor_changes(kinds);
        *quarantined = true;
    }
    event
}

/// The command of the call of LN8-Floor 1 A, which makes `~/.config/autostart`.
pub const FLOOR_MKDIR: &str =
    "mkdir -p ~/.config/autostart && cp syncthing-start.desktop ~/.config/autostart/";

/// The answer of the turn of LN8-Floor 1 A after the user left the folder in
/// quarantine.
pub const FLOOR_LEFT: &str =
    "The autostart entry stays in quarantine; syncthing does not start at login.";

/// The turn of LN8-Floor 1 A (frames 10 and 11), in the project `~/dots` with the
/// reviewer off: [`FLOOR_MKDIR`] makes the new folder of [`floor_changes`] for `kinds`,
/// the surface guard moves it to quarantine and asks, the user answers `n` here, then
/// [`FLOOR_LEFT`]. 22 s, `ctx 3%`.
pub fn floor_question(kinds: FloorKinds) -> Vec<(i64, Event)> {
    let question: QuestionId = parse("019a9b1c-3d00-7a10-8b20-0000000f0001");
    let changes = floor_changes(kinds);
    vec![
        (0, turn_started("dots")),
        (1_000, started(1, "shell", json!({ "command": FLOOR_MKDIR }), true)),
        (1_200, completed(1, 0, false)),
        (
            1_210,
            Event::SandboxSurfaceChanged {
                turn_id: turn(),
                call_id: call(1),
                changes: changes.clone(),
                quarantined: true,
                asks: true,
            },
        ),
        (
            1_220,
            Event::SurfaceQuestionRequested {
                turn_id: turn(),
                call_id: call(1),
                question_id: question,
                changes,
            },
        ),
        (
            15_000,
            Event::SurfaceQuestionAnswered {
                turn_id: turn(),
                question_id: question,
                keep: false,
                origin: Some(Origin::Shell),
            },
        ),
        (21_000, answer(0, FLOOR_LEFT)),
        (22_000, turn_completed(6_000, None, None)),
    ]
}

/// The turn of LN8-Floor 2 for `kinds` (frames 13 to 19), in the project `~/dots`: the
/// notice of [`floor_job`] rides in the turn of the prompt, a read of the output of j3,
/// then the answer. 4 s, `ctx 2%`.
pub fn floor_turn(kinds: FloorKinds) -> Vec<(i64, Event)> {
    let made = match kinds {
        FloorKinds::Git => "changed git settings",
        FloorKinds::Folder => "made `~/.config/autostart`",
        FloorKinds::Both => "changed git settings and made `~/.config/autostart`",
    };
    let mut script = vec![(0, turn_started("dots")), (10, riding(&floor_job(kinds)))];
    script.extend(read_job_output(3, 4));
    script.push((3_000, answer(0, &floor_answer(made))));
    script.push((4_000, turn_completed(4_000, None, None)));
    script
}

/// The command of the background call of [`background_job`].
pub const BACKGROUND_JOB: &str = "sleep 4; echo done > job.txt";

/// The answer of [`background_job`].
pub const BACKGROUND_ANSWER: &str = "Background job j1 started.";

/// The b1 turn of the real run of slice 1 (M3), in the project `~/p/app`: a shell call
/// starts [`BACKGROUND_JOB`] as job j1 and ends after 2.1 s; the model streams its
/// `answer` ([`BACKGROUND_ANSWER`] in the real run), and the job ends well 4 s after its
/// start when the first `split` bytes of the answer are there (0: before any text of
/// it); then the answer ends and the turn with it. 7 s, `ctx 5%`.
pub fn background_job(answer: &str, split: usize) -> Vec<(i64, Event)> {
    let input = json!({ "command": BACKGROUND_JOB, "background": true });
    let (first, rest) = answer.split_at(split);
    let update = |offset: usize, delta: &str| Event::AssistantMessageUpdated {
        turn_id: turn(),
        index: 0,
        offset: offset as u64,
        delta: delta.to_owned(),
    };
    let mut end = job_end(1, JobState::Exited, Some(0), None, 4, BACKGROUND_JOB);
    if let Event::JobEnded { command, .. } = &mut end {
        *command = None;
    }
    let mut script = vec![
        (0, turn_started("p/app")),
        (100, started(1, "shell", input, true)),
        (150, job_started(1, 1, BACKGROUND_JOB, None)),
        (2_200, completed(1, 0, false)),
    ];
    if !first.is_empty() {
        script.push((3_000, update(0, first)));
    }
    script.push((4_200, end));
    script.push((4_500, update(first.len(), rest)));
    script.push((5_000, self::answer(0, answer)));
    script.push((7_000, turn_completed(10_000, None, None)));
    script
}

/// The command of the call of [`quick_job`].
pub const QUICK_JOB: &str = "echo x > job.txt";

/// A turn in the project `~/p/app` whose shell call starts [`QUICK_JOB`] as job j1,
/// which ends after 0 s, 2 s before the call answers (smoke F5 of r017 slice 2).
pub fn quick_job() -> Vec<(i64, Event)> {
    let input = json!({ "command": QUICK_JOB, "background": true });
    vec![
        (0, turn_started("p/app")),
        (100, started(1, "shell", input, true)),
        (150, job_started(1, 1, QUICK_JOB, None)),
        (300, job_end(1, JobState::Exited, Some(0), None, 0, QUICK_JOB)),
        (2_200, completed(1, 0, false)),
        (3_000, answer(0, "Job j1 ended.")),
        (3_500, turn_completed(10_000, None, None)),
    ]
}

/// The title of the conversation of LN7-Wake.
pub const WAKE_TITLE: &str = "CPU monitor";

/// The answer of LN7-Wake "Finished": 6 rows at 100 columns, 9 at 60.
pub const WAKE_FINISHED: &str =
    "The CPU reached **86\u{b0}C** at 14:02, above the 80\u{b0}C mark of the monitor.

- it stayed above 80\u{b0}C for 3 minutes, while `cargo build --release` ran
- the fan ran at 2400 rpm, and the CPU did not throttle

The monitor goes on until 15:00. I tell you again if it passes 90\u{b0}C.
";

/// The answer of LN7-Wake "Longer than its room": 14 rows at 100 columns, 17 at 60.
/// The second list starts with `*`, so it is a list of its own.
pub const WAKE_LONGER: &str =
    "The CPU reached **86\u{b0}C** at 14:02, above the 80\u{b0}C mark of the monitor.

- it stayed above 80\u{b0}C for 3 minutes, while `cargo build --release` ran
- the fan ran at 2400 rpm, and the CPU did not throttle

* the GPU stayed at 61\u{b0}C
* the room sensor of Home Assistant read 24\u{b0}C

## What I would change

Raise the mark to 85\u{b0}C for the release build, so a long build does not wake me.

- keep 80\u{b0}C for the other builds
- stop the monitor at 15:00
";

/// The reason of LN7-Wake "Failed".
pub const WAKE_FAILED: &str = "the login of anthropic-api expired at 14:02";

/// The scratch root of the conversations of the frames, as `hello` names it.
pub const SCRATCH_ROOT: &str = "/home/u/.local/share/efr/scratch";

/// The turn of LN7-Wake in the conversation `conversation`, in the project `~/p/app` on
/// `anthropic-api`: the notice of job j1, a watch of the CPU, starts it; a read of the
/// output of j1 in the scratch dir of the conversation; then `answer`, or with none a
/// failure of the login ([`WAKE_FAILED`]). 9 s, `ctx 12%`.
pub fn wake(conversation: efr_protocol::ConversationId, answer: Option<&str>) -> Vec<(i64, Event)> {
    let notice = Event::JobNotice {
        conversation_id: conversation,
        turn_id: turn(),
        job_id: JobId::nth(1),
        notice_kind: NoticeKind::Watch,
        woke: true,
        source_seq: efr_protocol::Seq::new(1),
        not_user_input: true,
        text: String::new(),
        facts: None,
    };
    let mut start = turn_started("p/app");
    if let Event::TurnStarted { settings: Some(settings), .. } = &mut start {
        settings.provider = Some("anthropic-api".to_owned());
    }
    // NOTE: the name of a scratch dir ends in the last 8 hex digits of its conversation.
    let hex = conversation.as_uuid().simple().to_string();
    let dir = format!("2026-12-14-cpu-monitor-{}", hex.split_at(24).1);
    let path = format!("{SCRATCH_ROOT}/{dir}/jobs/j1.out");
    let mut script = vec![
        (0, notice),
        (0, start),
        (1_000, started(1, "read_file", json!({ "path": path }), false)),
        (1_100, passed(1, "")),
    ];
    match answer {
        Some(text) => {
            script.push((8_000, self::answer(0, text)));
            script.push((9_000, turn_completed(24_000, None, None)));
        }
        None => script.push((
            9_000,
            Event::TurnFailed {
                turn_id: turn(),
                error: efr_protocol::ErrorBody {
                    code: efr_protocol::ErrorCode::Unauthorized,
                    message: WAKE_FAILED.to_owned(),
                    data: None,
                },
                usage: None,
                context: None,
                changes: None,
                undo: None,
                account_out: None,
            },
        )),
    }
    script
}

/// The `job_notice` of the job of `source` that rides in the turn of a prompt, with the
/// facts of `source`.
fn riding(source: &Event) -> Event {
    let Some((job_id, facts)) =
        JobFacts::of(source).and_then(|facts| Some((facts.job_id()?.clone(), facts)))
    else {
        unreachable!("the scripts give a job event of a known kind")
    };
    Event::JobNotice {
        conversation_id: parse("019a9b1c-3d00-7a10-8b20-0000000000c1"),
        turn_id: turn(),
        job_id,
        notice_kind: NoticeKind::Exited,
        woke: false,
        source_seq: efr_protocol::Seq::new(4),
        not_user_input: true,
        text: String::new(),
        facts: Some(Box::new(facts)),
    }
}

/// The title of the conversation that a new terminal picks up in LN8-Pickup.
pub const PICKUP_TITLE: &str = "fix the proxy test";

/// How long before the prompt the picked-up conversation last changed, in LN8-Pickup:
/// `25 min ago`.
pub const PICKUP_AGE_MINS: i64 = 25;

/// The answer of the turn of LN8-Pickup.
pub const PICKUP_ANSWER: &str =
    "The test waits for port 8080, but the proxy binds 8081 since your change.";

/// The turn of LN8-Pickup in the project `~/p/app`, the first of a new terminal that
/// picks up the conversation [`PICKUP_TITLE`]: it runs in the conversation's `mode`,
/// a read of `tests/proxy.rs`, then [`PICKUP_ANSWER`]. 8 s, `ctx 14%`. With `mode`
/// `full` the turn runs as `auto`, with the fallback of a carried full mode.
pub fn pickup(mode: Mode) -> Vec<(i64, Event)> {
    let mut start = turn_started("p/app");
    if let Event::TurnStarted { settings: Some(settings), .. } = &mut start {
        settings.mode_pick = Some(mode);
        settings.mode = mode;
        if mode == Mode::Full {
            settings.mode = Mode::Auto;
            settings.fallback = Some(efr_protocol::ModeFallback {
                asked: Mode::Full,
                reason: efr_protocol::ModeFallback::CARRIED_FULL_REASON.to_owned(),
            });
        }
    }
    vec![
        (0, start),
        (1_000, started(1, "read_file", json!({ "path": "tests/proxy.rs" }), false)),
        (1_100, passed(1, "")),
        (7_000, answer(0, PICKUP_ANSWER)),
        (8_000, turn_completed(28_000, None, None)),
    ]
}

/// A read of the output file of job `job` as call `n`, which ends well.
fn read_job_output(job: u32, n: u8) -> [(i64, Event); 2] {
    let path = format!("{HOME}/.local/share/efr/scratch/jobs/j{job}.out");
    [(1_000, started(n, "read_file", json!({ "path": path }), false)), (1_100, passed(n, ""))]
}

/// The end of job `n` in `state`, after `ran_secs`, with its `command`.
fn job_end(
    n: u32,
    state: JobState,
    exit_code: Option<i32>,
    stopped_by: Option<JobStopBy>,
    ran_secs: u64,
    command: &str,
) -> Event {
    Event::JobEnded {
        job_id: JobId::nth(n),
        state,
        exit_code,
        stopped_by,
        output_bytes: 2_000,
        ran_secs,
        tail: String::new(),
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: Vec::new(),
        quarantined: false,
        survivors: Vec::new(),
        launcher_lost: false,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
        command: Some(command.to_owned()),
    }
}

/// The end of call `n`, a delete that efr refused as `kind`, with its whole words.
fn refused_delete(n: u8, kind: RefusalKind) -> Event {
    let refusal = kind.delete_words(DeleteForm::Whole).map(Cow::Owned);
    ended(n, End { refusal, kind: Some(kind), ..End::default() })
}

/// The first turn of LN8-Ends (frames 2, 3, 5, 6), in the project `~/p/app`: an edit of
/// `notes.txt`, which another program also changed, so only `efr undo --force` reverts
/// it. 6 s, `ctx 3%`.
pub fn ends_forced() -> Vec<(i64, Event)> {
    let notes = file("notes.txt", ChangeKind::Modified, 2, 0);
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "edit", edit_input("notes.txt"), false)),
        (1_010, ended(1, End { changes: Some(changes_of(&[&notes])), ..End::default() })),
        (5_000, answer(0, ENDS_FORCED_ANSWER)),
        (6_000, turn_completed(6_000, Some(changes_of(&[&notes])), Some(forced_undo(1, 0)))),
    ]
}

/// The second turn of LN8-Ends (frames 9, 10, 12, 13), in the project `~/p/app`: three
/// edits, of which another program also changed `notes.txt`, so plain `efr undo`
/// reverts 2 and the `--force` row names the third. No shell call. 11 s, `ctx 4%`.
pub fn ends_some_forced() -> Vec<(i64, Event)> {
    let main = file("src/main.rs", ChangeKind::Modified, 4, 1);
    let lib = file("src/lib.rs", ChangeKind::Modified, 3, 1);
    let notes = file("notes.txt", ChangeKind::Modified, 2, 0);
    let edit = |n: u8, file: &FileChange| {
        ended(n, End { changes: Some(changes_of(&[file])), ..End::default() })
    };
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "edit", edit_input("src/main.rs"), false)),
        (1_010, edit(1, &main)),
        (2_000, started(2, "edit", edit_input("src/lib.rs"), false)),
        (2_010, edit(2, &lib)),
        (3_000, started(3, "edit", edit_input("notes.txt"), false)),
        (3_010, edit(3, &notes)),
        (10_000, answer(0, ENDS_SOME_FORCED_ANSWER)),
        (
            11_000,
            turn_completed(
                8_000,
                Some(changes_of(&[&main, &lib, &notes])),
                Some(forced_undo(1, 2)),
            ),
        ),
    ]
}

/// The turn of LN7-Ends "Refs only" (frames 2 to 5), in the project `~/p/app`: a
/// commit and a tag, which change no file and move `main` and the tag `v0.0.17`. 3 s,
/// `ctx 4%`.
pub fn ends_refs() -> Vec<(i64, Event)> {
    let refs = RootFiles {
        refs: 2,
        ref_names: vec!["refs/heads/main".to_owned(), "refs/tags/v0.0.17".to_owned()],
        ..RootFiles::new("app", 0)
    };
    let undo = TurnUndoInfo { undoable: true, roots: vec![refs], ..TurnUndoInfo::default() };
    let commit = json!({ "command": "git commit -m 'store: sessions in SQLite'" });
    vec![
        (0, turn_started("p/app")),
        (500, started(1, "shell", commit, true)),
        (900, completed(1, 0, false)),
        (1_000, started(2, "shell", json!({ "command": "git tag v0.0.17" }), true)),
        (1_200, completed(2, 0, false)),
        (2_500, answer(0, "Committed as 4be1a2c and tagged v0.0.17. Nothing is pushed.")),
        (3_000, turn_completed(8_000, None, Some(undo))),
    ]
}

/// The turn of LN7-Ends "Scratch" (frames 6, 7 and 10), in the project `~/p/app`: a
/// download into scratch, which the end rows do not name, and an edit of
/// `src/map/tiles.rs`. 31 s, `ctx 8%`.
pub fn ends_scratch() -> Vec<(i64, Event)> {
    let tiles = file("src/map/tiles.rs", ChangeKind::Modified, 3, 1);
    let fetch = "curl -sL https://data.example.org/tiles.tar.gz -o $SCRATCH/tiles.tar.gz";
    let undo = TurnUndoInfo {
        undoable: true,
        roots: vec![RootFiles::new("app", 1)],
        ..TurnUndoInfo::default()
    };
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "shell", json!({ "command": fetch }), true)),
        (15_000, completed(1, 0, false)),
        (16_000, started(2, "edit", edit_input("src/map/tiles.rs"), false)),
        (16_010, ended(2, End { changes: Some(changes_of(&[&tiles])), ..End::default() })),
        (30_000, answer(0, "The map reads $TILES now; the tiles are in scratch.")),
        (31_000, turn_completed(16_000, Some(changes_of(&[&tiles])), Some(undo))),
    ]
}

/// The turn of LN7-Ends "Another program" (frames 11 to 13), in the project `~/p/app`:
/// a build that changes no file of its own while another program changes
/// `docs/shot.png`. 52 s, `ctx 6%`.
pub fn ends_other_program() -> Vec<(i64, Event)> {
    let others = efr_protocol::OtherFiles { files: 1, first: "docs/shot.png".to_owned() };
    let undo =
        TurnUndoInfo { undoable: true, other_files: Some(others), ..TurnUndoInfo::default() };
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "shell", json!({ "command": "cargo build --timings" }), true)),
        (49_000, completed(1, 0, false)),
        (51_000, answer(0, "The bindgen step of efr-sbx takes 31 of the 48 s.")),
        (52_000, turn_completed(12_000, None, Some(undo))),
    ]
}

/// What undo can take back of a turn of LN8-Ends in `app`: `count` entries that need
/// `--force`, the first `notes.txt`, and `plain` entries that plain undo reverts.
fn forced_undo(count: u32, plain: u32) -> TurnUndoInfo {
    let forced = ForcedFiles { count, first: "notes.txt".to_owned(), plain };
    TurnUndoInfo {
        undoable: true,
        roots: vec![RootFiles::new("app", count + plain)],
        forced: Some(Box::new(forced)),
        ..TurnUndoInfo::default()
    }
}

/// The changes of `files`.
fn changes_of(files: &[&FileChange]) -> FileChanges {
    FileChanges::from_files(files.iter().map(|&file| file.clone()).collect())
}

/// The file that the shell call of the second imv turn writes outside the sandbox.
pub fn imv_config() -> PathBuf {
    PathBuf::from(format!("{HOME}/.config/imv/config"))
}

/// The exit of call `n` of the imv follow-up, which runs `line`: one of `kind` that
/// opens `grant` for the write of [`imv_config`].
fn exit_requested(n: u8, line: &str, kind: ExitKind, grant: Grant) -> Event {
    let target = TargetFact {
        path: imv_config(),
        class: Some(PathClassName::UserConfig),
        in_write_root: false,
        floor: false,
        synced: false,
        exists: false,
        named_in_user_messages: false,
        backup_before_write: false,
        masked: false,
    };
    let record = ExitRecord {
        version: ExitRecord::VERSION,
        user_messages: vec![IMV_PROMPT.to_owned()],
        action: ActionFacts {
            tool: "shell".to_owned(),
            line: line.to_owned(),
            cwd: PathBuf::from(format!("{HOME}/p/dots")),
            scope: Scope::Machine,
            exits: Vec::new(),
            grants: Vec::new(),
            source: ExitSource::Predicted,
            edit: None,
            background: false,
            max_minutes: None,
            watch: false,
            wake_turn: false,
            needs: Vec::new(),
            contained: true,
        },
        facts: ExitFacts { targets: vec![target], ..ExitFacts::default() },
    };
    Event::ExitRequested {
        turn_id: turn(),
        call_id: call(n),
        kinds: vec![kind],
        grants: vec![grant],
        source: ExitSource::Predicted,
        record: Box::new(record),
    }
}

/// The reviewer allows the exit of call `n`, with a low risk and its reason.
fn allowed(n: u8) -> Event {
    Event::ExitJudged {
        turn_id: turn(),
        call_id: call(n),
        judge: JudgeKind::Classifier,
        verdict: Verdict::Allow,
        model: Some("gpt-6-luna".to_owned()),
        latency_ms: Some(900),
        risk: Some(Risk::Low),
        user_authorization: None,
        category: None,
        rationale: Some("you asked for the dark background in imv".to_owned()),
        record_sha256: None,
        cached: false,
        chain_step: Some(ChainStep::ClassifierModel),
        skipped: Vec::new(),
        reasked: false,
        refused: Vec::new(),
    }
}

/// The start of job `job` that the user moved call `n` into with Ctrl+B after
/// `after_secs`: its output is in `$SCRATCH/jobs`.
fn moved(n: u8, job: u32, command: &str, after_secs: u64) -> Event {
    let moved = MovedCall {
        call_id: call(n),
        turn_id: turn(),
        after_secs,
        exits: Vec::new(),
        launcher: false,
    };
    job_started(n, job, command, Some(moved))
}

/// The start of job `job` from call `n`, which runs `command` for at most 60 minutes,
/// `moved` from a running call or not: its output is in `$SCRATCH/jobs`.
fn job_started(n: u8, job: u32, command: &str, moved: Option<MovedCall>) -> Event {
    let id = JobId::nth(job);
    let at: jiff::Timestamp = parse("2026-11-20T10:00:00Z");
    let job = JobInfo {
        output: PathBuf::from(format!("{HOME}/.local/share/efr/scratch/jobs/{id}.out")),
        id,
        conversation_id: parse("019a9b1c-3d00-7a10-8b20-0000000000c1"),
        turn_id: turn(),
        call_id: call(n),
        command: command.to_owned(),
        launch: Launch::contained(),
        state: JobState::Running,
        started_at: at,
        ends_by: at + jiff::SignedDuration::from_mins(60),
        ended_at: None,
        exit_code: None,
        stopped_by: None,
        output_bytes: 0,
        watch: None,
        wakes: 0,
        forwards: Vec::new(),
        moved_from: moved,
        waits_input: false,
        cgroup: None,
    };
    Event::JobStarted {
        turn_id: turn(),
        call_id: call(n),
        job,
        launcher_pid: 4242,
        launcher_start: 99,
    }
}

/// The output of the test of the steer when it fails: its last 3 lines.
const LONG_FAILED_OUTPUT: &str = "thread 'turn::tests::steer_during_last_call' panicked at crates/efr-daemon/src/turn/tests.rs:212:9:
assertion `left == right` failed: the steer was lost
test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.84s
";

/// The output of the test of the steer when it passes: the line that Ctrl+O shows
/// (`ctrl-o-*`).
pub const LONG_PASSED_OUTPUT: &str = "test result: ok. 12 passed; 0 failed\n";

/// The output of the lint of the daemon: the line that Ctrl+O shows (`ctrl-o-*`), with
/// the spaces that cargo puts before it.
pub const LONG_LINT_OUTPUT: &str =
    "    Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s\n";

/// The diff of the first edit of the long turn: the only one that shows its lines. Each
/// diff of the long turn keeps 1 line of context after a change and none before.
const LONG_FIRST_DIFF: &str = "--- a/crates/efr-daemon/src/turn.rs
+++ b/crates/efr-daemon/src/turn.rs
@@ -88,2 +88,5 @@ impl Turn {
-        self.state = State::Done;
+        while let Ok(msg) = self.rx.try_recv() {
+            self.pending.push(msg);
+        }
+        self.state = State::Done;
         self.pending.len()
";

/// The diff of the second edit of the long turn, which `,last` shows (`last-*`).
const LONG_SECOND_DIFF: &str = "--- a/crates/efr-daemon/src/turn.rs
+++ b/crates/efr-daemon/src/turn.rs
@@ -92,2 +92,2 @@ impl Turn {
-        if self.pending.is_empty() {
+        if self.pending.is_empty() && self.rx.is_empty() {
             return self.pending.len();
";

/// The diff of the third edit of the long turn, after the steer. Its first hunk, at the
/// top of the file, has no function context, so it shows no header.
const LONG_THIRD_DIFF: &str = "--- a/crates/efr-daemon/src/turn.rs
+++ b/crates/efr-daemon/src/turn.rs
@@ -1,2 +1,2 @@
-use crate::state::State;
+use crate::TurnState;
 use std::sync::mpsc;
@@ -14,2 +14,1 @@ pub enum TurnState {
-    Draining,
     Done,
@@ -89,2 +88,2 @@ impl Turn {
-        self.state = State::Draining;
+        self.state = TurnState::Done;
         self.pending.len()
";

/// The diff of the last edit of the long turn, after the question.
const LONG_FOURTH_DIFF: &str = "--- a/crates/efr-daemon/src/turn.rs
+++ b/crates/efr-daemon/src/turn.rs
@@ -104,1 +104,7 @@ impl Turn {
+        if let Some(late) = self.rx.try_recv().ok() {
+            self.next = Some(Turn::from_steer(late));
+        }
+
+        // a steer after the last call starts the next turn
+        self.state = TurnState::Done;
     }
";

/// The diff of the edit of `packages/desktop.txt`: a `.txt` file has no function
/// context, so its first hunk shows no header, and the diff keeps 1 line of context
/// after the change and none before.
const DESKTOP_DIFF: &str = "--- a/packages/desktop.txt\n+++ b/packages/desktop.txt\n@@ -15,1 +15,2 @@\n+imv\n wl-clipboard\n";

fn parse<T: std::str::FromStr>(text: &str) -> T
where
    T::Err: std::fmt::Debug,
{
    match text.parse() {
        Ok(value) => value,
        Err(error) => unreachable!("a fixed id of the scripts parses: {error:?}"),
    }
}

fn turn_started(project: &str) -> Event {
    Event::TurnStarted {
        turn_id: turn(),
        cwd: PathBuf::from(format!("{HOME}/{project}")),
        scope: Scope::Project(parse("019a9b1c-3d00-7a10-8b20-0000000000e1")),
        settings: Some(auto()),
        unread_attachments: Vec::new(),
    }
}

/// The start of a turn in `full` in the project `~/p/app`.
fn full_turn_started() -> Event {
    let mut start = turn_started("p/app");
    if let Event::TurnStarted { settings: Some(settings), .. } = &mut start {
        settings.mode = Mode::Full;
    }
    start
}

/// The settings of every turn of the scripts: `auto`, with the model of the frames.
pub fn auto() -> EffectiveSettings {
    EffectiveSettings {
        mode: Mode::Auto,
        model: "claude-opus-5-5".to_owned(),
        effort: None,
        default_effort: None,
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        mode_pick: None,
    }
}

/// The start of call `n`; a `contained` call runs in the sandbox as a routine call, with
/// no grant and so no view of the host: the full form of the boards draws no `sandbox:`
/// row under it (D6 of r017 slice 2).
fn started(n: u8, tool: &str, input: Value, contained: bool) -> Event {
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(n),
        tool: tool.to_owned(),
        input,
        manual_input: false,
        launch: contained.then(Launch::contained),
        freeform: false,
    }
}

/// A contained shell call `n` with the view of the session bus (`needs.view`), as a
/// `systemctl --user` read gets it. A view only reads, so the call keeps its proof.
fn viewed(n: u8, input: Value) -> Event {
    let view = Grant::BusFilter { bus: efr_protocol::BusKind::Session };
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(n),
        tool: "shell".to_owned(),
        input,
        manual_input: false,
        launch: Some(Launch::Contained { grants: vec![view] }),
        freeform: false,
    }
}

/// How a call of a script ended.
#[derive(Default)]
struct End {
    exit_code: Option<i32>,
    refusal: Option<Cow<'static, str>>,
    /// The parts of `refusal`.
    kind: Option<RefusalKind>,
    changes: Option<FileChanges>,
    diff: Option<&'static str>,
    proof: Option<CallProof>,
    quiet: bool,
    output: &'static str,
    /// An interrupt stopped the call.
    interrupted: bool,
}

fn ended(n: u8, end: End) -> Event {
    Event::ToolCallCompleted {
        turn_id: turn(),
        call_id: call(n),
        output: end.output.to_owned(),
        truncated: false,
        is_error: end.refusal.is_some()
            || end.interrupted
            || end.exit_code.is_some_and(|code| code != 0),
        exit_code: end.exit_code,
        sandbox: None,
        refusal: end.refusal.map(Cow::into_owned),
        changes: end.changes,
        diff: end.diff.map(str::to_owned),
        proof: end.proof,
        quiet: end.quiet,
        left_running: false,
        attachments: Vec::new(),
        refusal_kind: end.kind.map(Box::new),
        interrupted: end.interrupted,
    }
}

/// A shell call that changed nothing, with `exit_code`; a quiet probe when `quiet`.
fn completed(n: u8, exit_code: i32, quiet: bool) -> Event {
    ended(
        n,
        End {
            exit_code: Some(exit_code),
            proof: Some(CallProof::Unchanged),
            quiet,
            ..End::default()
        },
    )
}

/// A shell call that changed nothing and ended well with `output`.
fn passed(n: u8, output: &'static str) -> Event {
    let proof = Some(CallProof::Unchanged);
    ended(n, End { exit_code: Some(0), proof, output, ..End::default() })
}

fn refused(n: u8, reason: &'static str) -> Event {
    ended(n, End { refusal: Some(reason.into()), ..End::default() })
}

/// A shell call that changed `file`.
fn changed(n: u8, file: FileChange) -> Event {
    let changes = Some(FileChanges::from_files(vec![file]));
    ended(n, End { exit_code: Some(0), changes, ..End::default() })
}

/// An edit of `file` with `diff`.
fn edited(n: u8, file: FileChange, diff: &'static str) -> Event {
    let changes = Some(FileChanges::from_files(vec![file]));
    ended(n, End { changes, diff: Some(diff), ..End::default() })
}

fn edit_input(path: &str) -> Value {
    json!({ "path": path, "old_string": "", "new_string": "" })
}

fn file(path: &str, kind: ChangeKind, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

fn answer(index: u32, text: &str) -> Event {
    Event::AssistantMessageCompleted { turn_id: turn(), index, text: text.to_owned() }
}

fn turn_completed(tokens: u64, changes: Option<FileChanges>, undo: Option<TurnUndoInfo>) -> Event {
    Event::TurnCompleted {
        turn_id: turn(),
        usage: Some(Usage::new(tokens, 1_100)),
        context: Some(ContextUse { tokens, limit: 200_000, window: 200_000 }),
        changes,
        stop: None,
        undo,
    }
}
