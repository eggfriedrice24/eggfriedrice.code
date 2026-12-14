//! The note that another terminal runs a turn here (LN7-Status, D8 of r017 slice 2):
//! efrd writes the running turns to `turns.tsv` in its runtime root and wakes each
//! waiting prompt when the file changed (`crates/efr-daemon/src/turns_file.rs`). The
//! plugin puts the note in front of the prompt corner, or prints one row above the
//! prompt without the corner. No efrd runs here: the tests write the file and the wake
//! as efrd does. The look of each frame is in `look.rs`.

use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;

use super::wake::{run_at_pts_77, wake_fifo};
use super::{Home, plugin, zsh_tests_enabled};

/// Another conversation, whose turn runs in another terminal.
const OTHER: &str = "019a9b11-3d00-7a10-8b20-0000000000aa";

/// The note at 80 columns or more.
const NOTE: &str = "another terminal runs a turn here";

/// A home with the project `app` at `~/p/app` (with its folder `src`) and the folder
/// `~/notes`, efrd's files of the projects and of the prompt in the runtime root, and
/// the wake FIFO of the terminal `/dev/pts/77`. Returns the runtime root and the home
/// with its links resolved, as efrd writes the places.
fn setup(home: &Home) -> (PathBuf, PathBuf) {
    let runtime = home.path().join("runtime");
    wake_fifo(&runtime);
    let real = std::fs::canonicalize(home.path()).unwrap();
    std::fs::create_dir_all(real.join("p/app/src")).unwrap();
    std::fs::create_dir_all(real.join("notes")).unwrap();
    std::fs::write(
        runtime.join("projects.tsv"),
        format!("{}\tapp\n", real.join("p/app").display()),
    )
    .unwrap();
    std::fs::write(runtime.join("prompt.tsv"), "mode\tauto\n").unwrap();
    (runtime, real)
}

/// The file of the running turns with `lines` of `(tty, place)`, as efrd writes it.
fn turns(runtime: &Path, lines: &[(&str, &Path)]) {
    let text: String =
        lines.iter().map(|(tty, place)| format!("{tty}\t{OTHER}\t{}\n", place.display())).collect();
    // NOTE: efrd replaces the file by a rename, so each write is a new inode.
    let next = runtime.join("turns.tsv.next");
    std::fs::write(&next, text).unwrap();
    std::fs::rename(next, runtime.join("turns.tsv")).unwrap();
}

/// What `script` prints after the plugin at `/dev/pts/77` in `dir` below the home, with
/// `columns` columns; `zle` is a function that prints its arguments but `-F` (the
/// registration of the FIFO), so the script can call the widget of the wake.
fn at_pts_77(home: &Home, runtime: &Path, dir: &str, columns: u16, script: &str) -> String {
    let script = format!(
        "zle() {{ [[ $1 == -F ]] || print -r -- \"zle $*\" }}\nCOLUMNS={columns}\ncd {}\n{script}",
        super::quoted(&home.path().join(dir).display().to_string())
    );
    let [shown, stderr] = run_at_pts_77(home, runtime, &[("LANG", "C.UTF-8")], &script);
    assert_eq!(stderr, "");
    shown
}

/// Runs precmd with the corner and prints the corner of the next prompt as text, with
/// no colours.
const CORNER: &str = r#"efr_corner
_efr_precmd
setopt extended_glob
corner=${(%)_efr_corner_text}
print -r -- "[${corner//$'\e'\[[0-9;]##m/}]""#;

#[test]
fn e2e_the_corner_names_a_turn_of_another_terminal_in_the_same_project() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    let app = real.join("p/app");
    let corner = |lines: &[(&str, &Path)], dir: &str, columns: u16| {
        turns(&runtime, lines);
        let shown = at_pts_77(&home, &runtime, dir, columns, CORNER);
        shown.lines().last().unwrap().to_owned()
    };
    let note = format!("[{NOTE} \u{b7} app \u{b7} auto]");
    assert_eq!(corner(&[("/dev/pts/4", &app)], "p/app", 100), note);
    // In a folder of the project the place is the root of the project too.
    assert_eq!(corner(&[("/dev/pts/4", &app)], "p/app/src", 100), note);
    // Below 80 columns the note is one word.
    assert_eq!(corner(&[("/dev/pts/4", &app)], "p/app", 60), "[busy \u{b7} app \u{b7} auto]");
    // A turn of this terminal, a turn with no terminal (the phone) and a turn in another
    // place do not count, and neither does no turn.
    let plain = "[app \u{b7} auto]";
    assert_eq!(corner(&[("/dev/pts/77", &app)], "p/app", 100), plain);
    assert_eq!(corner(&[("-", &app)], "p/app", 100), plain);
    assert_eq!(corner(&[("/dev/pts/4", &real.join("notes"))], "p/app", 100), plain);
    assert_eq!(corner(&[], "p/app", 100), plain);
}

#[test]
fn e2e_outside_projects_the_place_of_a_turn_is_its_folder() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    turns(&runtime, &[("/dev/pts/4", &real.join("notes"))]);
    let shown = at_pts_77(&home, &runtime, "notes", 100, CORNER);
    assert_eq!(shown.lines().last().unwrap(), format!("[{NOTE} \u{b7} \u{2302} \u{b7} auto]"));
    // The home is another folder.
    let shown = at_pts_77(&home, &runtime, "", 100, CORNER);
    assert_eq!(shown.lines().last().unwrap(), "[\u{2302} \u{b7} auto]");
}

/// efrd makes the wake FIFO of a terminal at its first prompt. A terminal with no FIFO
/// gets no wake when the other turn ends, so it shows no note.
#[test]
fn e2e_a_terminal_with_no_wake_shows_no_note() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    std::fs::remove_file(runtime.join("notices/pts-77.wake")).unwrap();
    turns(&runtime, &[("/dev/pts/4", &real.join("p/app"))]);
    let shown = at_pts_77(&home, &runtime, "p/app", 100, CORNER);
    assert_eq!(shown.lines().last().unwrap(), "[app \u{b7} auto]");
}

/// The wake of the prompt draws the corner again only when the note came or went, so
/// the typed line does not flicker at a wake that changes nothing.
#[test]
fn e2e_the_wake_draws_the_prompt_again_only_when_the_note_came_or_went() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    let app = real.join("p/app");
    turns(&runtime, &[]);
    let fifo = runtime.join("notices/pts-77.wake");
    let wake = |file: &str| {
        format!(
            "cp {file} {turns}\nprint -r -- '' >> {fifo}\nprint -r -- step\n_efr_notice_wake\n\
             print -r -- \"busy=[$_efr_busy]\"",
            turns = runtime.join("turns.tsv").display(),
            fifo = fifo.display()
        )
    };
    // The files of each step, written before zsh starts; `cp` writes them as efrd would.
    let other = home.path().join("other.tsv");
    let none = home.path().join("none.tsv");
    std::fs::write(&other, format!("/dev/pts/4\t{OTHER}\t{}\n", app.display())).unwrap();
    std::fs::write(&none, "").unwrap();
    let script = [
        "efr_corner\n_efr_precmd".to_owned(),
        wake(&other.display().to_string()),
        wake(&other.display().to_string()),
        wake(&none.display().to_string()),
        wake(&none.display().to_string()),
    ]
    .join("\n");
    let shown = at_pts_77(&home, &runtime, "p/app", 100, &script);
    let steps: Vec<&str> = shown.split("step\n").skip(1).collect();
    assert_eq!(
        steps,
        [
            "zle reset-prompt\nzle -R\nbusy=[/dev/pts/4]\n",
            "zle -R\nbusy=[/dev/pts/4]\n",
            "zle reset-prompt\nzle -R\nbusy=[]\n",
            "zle -R\nbusy=[]\n",
        ]
    );
}

/// Without the corner, one row above the prompt says so when the other turn starts,
/// with its terminal from 80 columns on, and not again while it runs.
#[test]
fn e2e_without_the_corner_one_row_says_so_when_the_note_comes() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    let app = real.join("p/app");
    turns(&runtime, &[("/dev/pts/4", &app)]);
    let script = "_efr_precmd\nprint -r -- next\n_efr_precmd\n_efr_busy=\nCOLUMNS=60\n_efr_precmd";
    let shown = at_pts_77(&home, &runtime, "p/app", 100, script);
    assert_eq!(
        shown,
        format!("  \u{283c} {NOTE} \u{b7} /dev/pts/4\nnext\n  \u{283c} {NOTE}\n"),
        "{shown:?}"
    );
    // `efr_corner export` leaves the corner to the theme: the row says it.
    let shown = at_pts_77(&home, &runtime, "p/app", 100, "efr_corner export\n_efr_precmd");
    assert_eq!(shown, format!("  \u{283c} {NOTE} \u{b7} /dev/pts/4\n"));
    // Inside the widget of the wake the row goes above the line that zle shows.
    turns(&runtime, &[]);
    let fifo = runtime.join("notices/pts-77.wake");
    let script = format!(
        "_efr_precmd\nprintf '/dev/pts/4\\t{OTHER}\\t%s\\n' {app} > {turns}\n\
         print -r -- '' >> {fifo}\n_efr_notice_wake",
        app = super::quoted(&app.display().to_string()),
        turns = runtime.join("turns.tsv").display(),
        fifo = fifo.display()
    );
    let shown = at_pts_77(&home, &runtime, "p/app", 100, &script);
    assert_eq!(shown, format!("zle -I\n  \u{283c} {NOTE} \u{b7} /dev/pts/4\nzle -R\n"));
}

/// Drives an interactive zsh on a pseudo-terminal of 100 columns with a real ZLE: it
/// sources `$EFR_SETUP` (the plugin, the corner and the terminal's FIFO, as efrd makes
/// it), types a command at the waiting prompt, then writes the running turns that
/// `$EFR_TURNS` names and wakes the prompt, as efrd does, and waits for the corner; then
/// the other turn ends. It prints what the terminal showed, with `\0` after each step.
const DRIVER: &str = r#"
zmodload zsh/zpty || exit 90
zmodload zsh/datetime || exit 90
# Reads what the terminal shows until it shows nothing more for 0.3 s, at most 10 s,
# and prints it.
settle() {
  local more quiet=$(( EPOCHREALTIME + 0.3 )) deadline=$(( EPOCHREALTIME + 10 ))
  while (( EPOCHREALTIME < quiet && EPOCHREALTIME < deadline )); do
    if zpty -r -t user more; then
      print -rn -- "$more"
      quiet=$(( EPOCHREALTIME + 0.3 ))
    else
      sleep 0.02
    fi
  done
}
zpty user "stty cols 100 rows 30 2>/dev/null; TERM=xterm exec zsh -f -i"
zpty -r user screen $'*\e\\[\\?2004h*' || exit 91
print -rn -- "$screen"
zpty -w -n user "source $EFR_SETUP"$'\r'
zpty -r user screen '*P> *' || exit 92
print -rn -- "$screen"
zpty -w -n user 'rm -rf target'
zpty -r user screen '*target*' || exit 93
print -rn -- "$screen"
settle
print -rn -- $'\0'
name=$(<$EFR_RUNTIME_DIR/tty)
cp $EFR_TURNS $EFR_RUNTIME_DIR/turns.tsv
print -r -- '' > $EFR_RUNTIME_DIR/notices/$name.wake
zpty -r user screen '*runs a turn here*' || exit 94
print -rn -- "$screen"
settle
print -rn -- $'\0'
: > $EFR_RUNTIME_DIR/turns.tsv.next
mv $EFR_RUNTIME_DIR/turns.tsv.next $EFR_RUNTIME_DIR/turns.tsv
print -r -- '' > $EFR_RUNTIME_DIR/notices/$name.wake
zpty -r user screen '*auto*' || exit 95
print -rn -- "$screen"
settle
print -rn -- $'\0'
zpty -w -n user $'\x15exit\r'
while zpty -r user chunk; do :; done
"#;

/// What the setup line of [`DRIVER`] runs in the terminal: the plugin, the corner, the
/// terminal's FIFO (zsh cannot make one, so the test runs mkfifo) and a short prompt.
const SETUP: &str = r#"source $EFR_PLUGIN
efr_corner
name=${${TTY#/dev/}//\//-}
mkdir -p $EFR_RUNTIME_DIR/notices
mkfifo -m 600 $EFR_RUNTIME_DIR/notices/$name.wake
print -r -- $name > $EFR_RUNTIME_DIR/tty
PS1='P> '
"#;

/// The note comes and goes at a waiting prompt while a command is typed there: the
/// corner shows it and the typed text stays.
#[test]
fn e2e_the_note_comes_and_goes_while_a_command_is_typed() {
    if !zsh_tests_enabled() {
        return;
    }
    let home = Home::new();
    let (runtime, real) = setup(&home);
    let turns_file = home.path().join("turns.tsv");
    std::fs::write(&turns_file, format!("/dev/pts/4\t{OTHER}\t{}\n", real.display())).unwrap();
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
        .env("EFR_TURNS", &turns_file)
        .args(["-f", "-c", DRIVER])
        .output()
        .unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "the driver failed: {stderr}");
    let mut parser = vt100::Parser::new(30, 100, 0);
    let mut rows = Vec::new();
    for step in output.stdout.split(|byte| *byte == 0).take(3) {
        parser.process(step);
        let screen = parser.screen().contents();
        let row = screen.lines().rfind(|row| row.starts_with("P> ")).unwrap_or_default();
        rows.push(row.trim_end().to_owned());
    }
    let corners: Vec<&str> = rows
        .iter()
        .map(|row| {
            let typed =
                row.strip_prefix("P> rm -rf target ").unwrap_or_else(|| panic!("{rows:#?}"));
            typed.trim_start()
        })
        .collect();
    let note = format!("{NOTE} \u{b7} \u{2302} \u{b7} auto");
    assert_eq!(corners, ["\u{2302} \u{b7} auto", note.as_str(), "\u{2302} \u{b7} auto"]);
}
