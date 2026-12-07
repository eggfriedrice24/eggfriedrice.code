//! The turns of the plain frames of the Lanes build as scripts of events, so a test of
//! a client plays the same turn as the frame draws: each event with the time after the
//! prompt at which efrd sends it.
//!
//! - [`rex`]: the turn of `rex-100` and `rex-60`. Two shell calls, the first a quiet
//!   probe with exit 2, and a call that efr refused, then the answer. 41 s, `ctx 9%`.
//! - [`imv_follow_up`]: the second turn of `imv-100` and `imv-60`. Two edits, a shell
//!   call that writes a file at home, a short shell call, then the answer. 19 s, `ctx
//!   7%`, 3 files changed.
//!
//! The scripts hold the events that the build has a use for so far. A step that tests
//! more rows of a frame adds the events of those rows, such as the verdict of the
//! reviewer in the imv turn.

use std::path::PathBuf;

use efr_protocol::{
    CallId, CallProof, ChangeKind, ContextUse, Event, FileChange, FileChanges, Grant, Launch,
    RootFiles, Scope, TurnId, TurnUndoInfo, Usage,
};
use serde_json::{Value, json};

/// The home directory of the user of the frames.
pub const HOME: &str = "/home/u";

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

/// The command of the shell call of the imv follow-up that writes the desktop file at
/// home: 3 commands.
pub const IMV_WRITE: &str = "mkdir -p ~/.local/share/applications && printf '[Desktop Entry]\\nName=imv\\nExec=imv-dir %F\\nType=Application\\n' > ~/.local/share/applications/imv.desktop && update-desktop-database ~/.local/share/applications";

/// The purpose of [`IMV_WRITE`].
pub const IMV_WRITE_PURPOSE: &str = "write the imv desktop file";

/// The short shell call of the imv follow-up.
pub const IMV_QUERY: &str = "xdg-mime query default image/png";

/// The answer of the imv follow-up, as Markdown.
pub const IMV_ANSWER: &str = "Done. imv is in the installer and opens your images; swayimg stays installed.

- `packages/desktop.txt` installs imv after swayimg
- `config/mimeapps.list` opens png, jpeg, webp and gif with `imv.desktop`
- on this machine, `~/.local/share/applications/imv.desktop` runs `imv-dir %F`, so imv opens the whole folder
";

/// The rex turn (`rex-100`, `rex-60`), in the project `~/p/app`.
pub fn rex() -> Vec<(i64, Event)> {
    let find = json!({ "purpose": REX_FIND_PURPOSE, "command": REX_FIND });
    let read = json!({ "purpose": REX_READ_PURPOSE, "command": REX_READ });
    let enable = json!({ "purpose": REX_ENABLE_PURPOSE, "command": REX_ENABLE });
    vec![
        (0, turn_started("p/app")),
        (1_000, started(1, "shell", find, true)),
        (1_800, completed(1, 2, true)),
        (2_000, started(2, "shell", read, true)),
        (2_200, completed(2, 0, false)),
        (3_000, started(3, "shell", enable, false)),
        (3_010, refused(3, "session bus")),
        (40_000, answer(0, REX_ANSWER)),
        (41_000, turn_completed(18_000, None, None)),
    ]
}

/// The second turn of the imv frames (`imv-100`, `imv-60`), in the project `~/p/dots`:
/// two edits, the shell call that writes `~/.local/share/applications/imv.desktop`, a
/// short shell call, the answer, and the end with 3 changed files.
pub fn imv_follow_up() -> Vec<(i64, Event)> {
    let desktop = file("packages/desktop.txt", ChangeKind::Modified, 1, 0);
    let mimeapps = file("config/mimeapps.list", ChangeKind::Modified, 4, 2);
    let home = file("~/.local/share/applications/imv.desktop", ChangeKind::Added, 6, 0);
    let write = json!({ "purpose": IMV_WRITE_PURPOSE, "command": IMV_WRITE });
    let query = json!({ "command": IMV_QUERY });
    vec![
        (0, turn_started("p/dots")),
        (1_000, started(1, "edit", edit_input("packages/desktop.txt"), false)),
        (1_010, edited(1, desktop.clone(), DESKTOP_DIFF)),
        (2_000, started(2, "edit", edit_input("config/mimeapps.list"), false)),
        (2_010, edited(2, mimeapps.clone(), MIMEAPPS_DIFF)),
        (3_000, started(3, "shell", write, true)),
        (3_300, changed(3, home.clone())),
        (4_000, started(4, "shell", query, true)),
        (4_100, completed(4, 0, false)),
        (18_000, answer(0, IMV_ANSWER)),
        (
            19_000,
            turn_completed(
                14_000,
                Some(FileChanges::from_files(vec![mimeapps, desktop, home])),
                Some(TurnUndoInfo {
                    undoable: true,
                    roots: vec![RootFiles { shown: "dots".to_owned(), files: 2, refs: 0 }],
                    home_files: 1,
                    not_covered: Vec::new(),
                    not_covered_more: 0,
                }),
            ),
        ),
    ]
}

/// The diff of the edit of `packages/desktop.txt`.
const DESKTOP_DIFF: &str = "--- a/packages/desktop.txt\n+++ b/packages/desktop.txt\n@@ -13,2 +13,3 @@ desktop\n swayimg\n+imv\n";

/// The diff of the edit of `config/mimeapps.list`.
const MIMEAPPS_DIFF: &str = "--- a/config/mimeapps.list\n+++ b/config/mimeapps.list\n@@ -9,3 +9,5 @@ [Default Applications]\n-image/png=swayimg.desktop\n-image/jpeg=swayimg.desktop\n+image/png=imv.desktop\n+image/jpeg=imv.desktop\n+image/webp=imv.desktop\n+image/gif=imv.desktop\n";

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
        settings: None,
        unread_attachments: Vec::new(),
    }
}

fn started(n: u8, tool: &str, input: Value, contained: bool) -> Event {
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(n),
        tool: tool.to_owned(),
        input,
        manual_input: false,
        launch: contained.then(|| Launch::Contained { grants: vec![Grant::NetView] }),
        freeform: false,
    }
}

/// How a call of a script ended.
#[derive(Default)]
struct End {
    exit_code: Option<i32>,
    refusal: Option<&'static str>,
    changes: Option<FileChanges>,
    diff: Option<&'static str>,
    proof: Option<CallProof>,
    quiet: bool,
}

fn ended(n: u8, end: End) -> Event {
    Event::ToolCallCompleted {
        turn_id: turn(),
        call_id: call(n),
        output: String::new(),
        truncated: false,
        is_error: end.refusal.is_some() || end.exit_code.is_some_and(|code| code != 0),
        exit_code: end.exit_code,
        sandbox: None,
        refusal: end.refusal.map(str::to_owned),
        changes: end.changes,
        diff: end.diff.map(str::to_owned),
        proof: end.proof,
        quiet: end.quiet,
        left_running: false,
        attachments: Vec::new(),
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

fn refused(n: u8, reason: &'static str) -> Event {
    ended(n, End { refusal: Some(reason), ..End::default() })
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
