//! The naming of a shell call (the spec row "Naming", T2 of the Lanes build): its
//! label, its command row, and the text of the model that a view reads.

use std::path::Path;
use std::time::{Duration, Instant};

use efr_render::{Glyphs, RenderOptions, WidthMethod, text_width};
use efr_test_support::bench::{self, Report};
use efr_test_support::design::Frame;
use efr_test_support::design::turns::{
    IMV_WRITE, REX_FIND, REX_FIND_PURPOSE, REX_READ, REX_READ_PURPOSE,
};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{
    Bases, CallText, LABEL_COLUMNS, Label, MODEL_TEXT, ScratchDir, call_text, plain_words, purpose,
};
use crate::format::{COMMAND, Tone, patch, row_room};
use crate::testing::conversation;

const METHOD: WidthMethod = WidthMethod::CodePoint;

fn shell(input: &Value) -> CallText {
    call_text("shell", input)
}

fn command(command: &str) -> CallText {
    shell(&json!({ "command": command }))
}

fn label(text: &CallText, glyphs: &Glyphs) -> Label {
    text.label(glyphs, METHOD).unwrap()
}

/// The command row of `text` at `cols` columns, as the frame shows it: 6 columns in.
fn command_row(text: &CallText, cols: u16, glyphs: &Glyphs) -> String {
    let room = row_room(&RenderOptions::new(cols)) - COMMAND;
    let row = text.command_row(room, glyphs, METHOD).unwrap();
    let joined: String = row.iter().map(|(text, _)| text.as_str()).collect();
    format!("{}{joined}", " ".repeat(COMMAND))
}

/// The row of the plain frame `name` that starts with `start`, without its spaces at
/// the end.
fn frame_row(name: &str, start: &str) -> String {
    let frame = Frame::plain(name).unwrap();
    let at = frame.row(start).unwrap();
    frame.rows[at].text.trim_end().to_owned()
}

/// The full form (T10, section 7): the command is cut after each top-level `;`, `&&`,
/// `||` and line break, the operator ends its row, a pipe and a quoted `;` stay in
/// theirs, the blanks at the ends of each row go, and the text is never rewritten.
#[test]
fn the_full_form_cuts_the_command_at_its_top_level_operators() {
    assert_eq!(
        command(REX_FIND).command_parts(),
        [
            "which rex;",
            "systemctl --user list-unit-files | rg -i rex;",
            "systemctl list-unit-files | rg -i rex;",
            "rg -il rex ~/.config/systemd ~/.config/autostart ~/.config/hypr ~/.config/sway \
             ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null",
        ]
    );
    assert_eq!(
        command("make  &&  make test || echo 'a; b'\ncd /home/u/src").command_parts(),
        ["make  &&", "make test ||", "echo 'a; b'", "cd /home/u/src"]
    );
    assert_eq!(
        command("cargo test -p efr-daemon steer").command_parts(),
        ["cargo test -p efr-daemon steer"]
    );
    assert_eq!(
        call_text("read_file", &json!({ "path": "a.rs" })).command_parts(),
        Vec::<String>::new()
    );
}

/// The full form names a shell call by its whole purpose, also over a short command,
/// and else as its row does.
#[test]
fn the_full_form_names_a_call_by_its_whole_purpose() {
    let glyphs = Glyphs::UNICODE;
    let long_purpose = "run the tests of the daemon and of the cli, then read the log";
    assert!(long_purpose.len() > LABEL_COLUMNS);
    let short = shell(&json!({ "command": "cargo test", "purpose": long_purpose }));
    assert_eq!(short.full_label(&glyphs, METHOD), Some(Label::Purpose(long_purpose.to_owned())));
    let bare = command("cargo test");
    assert_eq!(bare.full_label(&glyphs, METHOD), Some(Label::Command("cargo test".to_owned())));
    assert_eq!(
        command(REX_FIND).full_label(&glyphs, METHOD),
        command(REX_FIND).label(&glyphs, METHOD)
    );
    assert_eq!(
        call_text("read_file", &json!({ "path": "a.rs" })).full_label(&glyphs, METHOD),
        None
    );
}

#[test]
fn a_short_command_of_one_line_is_its_own_label() {
    let glyphs = Glyphs::UNICODE;
    assert_eq!(
        label(&command("xdg-mime query default image/png"), &glyphs),
        Label::Command("xdg-mime query default image/png".to_owned())
    );
    // 40 columns are the most; a purpose does not count for a short command.
    let forty = "x".repeat(LABEL_COLUMNS);
    let short = shell(&json!({ "command": forty, "purpose": "say x" }));
    assert_eq!(label(&short, &glyphs), Label::Command(forty));
    assert!(!label(&short, &glyphs).long());
    // A command of two short lines is no command of one line.
    assert!(label(&command("cd src\nmake"), &glyphs).long());
    // Another tool has no label.
    assert_eq!(call_text("read_file", &json!({ "path": "a.rs" })).label(&glyphs, METHOD), None);
}

#[test]
fn a_long_command_shows_by_its_purpose_cut_after_a_word() {
    let glyphs = Glyphs::UNICODE;
    // `purpose-cut`: the label of the fold item.
    let text = shell(&json!({
        "purpose": "find out how rex is started, which units exist and what the log says",
        "command": REX_FIND,
    }));
    let cut = label(&text, &glyphs);
    assert_eq!(cut, Label::Purpose("find out how rex is started, which\u{2026}".to_owned()));
    let Label::Purpose(words) = &cut else { unreachable!() };
    assert!(frame_row("purpose-cut", "\u{2713} 2 checks").contains(words.as_str()));
    // A purpose that fits stays whole.
    let text = shell(&json!({ "purpose": REX_FIND_PURPOSE, "command": REX_FIND }));
    assert_eq!(label(&text, &glyphs), Label::Purpose(REX_FIND_PURPOSE.to_owned()));
}

#[test]
fn a_purpose_loses_its_escape_sequences_and_control_characters() {
    let glyphs = Glyphs::UNICODE;
    // `purpose-stripped`: ESC [31m, BEL, a right-to-left mark and a run of blanks.
    let input = json!({
        "purpose": "\u{1b}[31mfind\u{1b}[0m where\u{7} rex\u{200f} gets \t\n started\u{1b}]8;;x\u{7}",
        "command": REX_FIND,
    });
    let text = shell(&input);
    assert_eq!(text.purpose.as_deref(), Some("find where rex gets started"));
    let Label::Purpose(words) = label(&text, &glyphs) else { unreachable!() };
    assert!(frame_row("purpose-stripped", "\u{2713} 2 checks").contains(words.as_str()));
    // A C1 control, an escape sequence of two characters (ESC c resets a terminal), a
    // lone ESC at the end and an OSC that ends with ST go too.
    assert_eq!(plain_words("a\u{9b}b \u{1b}c \u{1b}]0;title\u{1b}\\d\u{1b}", MODEL_TEXT), "ab d");
    // A purpose that starts with `$` is no command: the `$` goes.
    let input = json!({ "purpose": "$  rm -rf x", "command": REX_FIND });
    assert_eq!(purpose(&input).as_deref(), Some("rm -rf x"));
    for marks in ["$$ ls", "$ $ ls", " $ls"] {
        let input = json!({ "purpose": marks, "command": REX_FIND });
        assert_eq!(purpose(&input).as_deref(), Some("ls"), "{marks:?}");
    }
    assert_eq!(purpose(&json!({ "purpose": "$ $", "command": REX_FIND })), None);
    assert_eq!(label(&shell(&input), &glyphs), Label::Purpose("rm -rf x".to_owned()));
    // Nothing left, or no text, is no purpose.
    assert_eq!(purpose(&json!({ "purpose": " \u{1b}[0m $ " })), None);
    assert_eq!(purpose(&json!({ "purpose": 7 })), None);
    assert_eq!(purpose(&json!({})), None);
}

#[test]
fn a_view_reads_only_the_first_200_characters_of_a_purpose() {
    let long = format!("{} {}", "a".repeat(150), "b".repeat(1 << 20));
    let words = plain_words(&long, MODEL_TEXT);
    assert_eq!(words.chars().count(), MODEL_TEXT);
    assert!(words.ends_with(&"b".repeat(49)));
}

#[test]
fn a_long_command_with_no_purpose_shows_by_its_programs() {
    let glyphs = Glyphs::UNICODE;
    assert_eq!(
        label(&command(REX_FIND), &glyphs),
        Label::Programs("which, systemctl \u{d7}2, rg \u{d7}3".to_owned())
    );
    assert_eq!(
        label(&command(REX_READ), &glyphs),
        Label::Programs("systemctl \u{d7}2, journalctl, tail".to_owned())
    );
    // ASCII: `x2` (fold-programs-ascii-100).
    let row = frame_row("fold-programs-ascii-100", "+ 2 checks");
    let Label::Programs(ascii) = label(&command(REX_FIND), &Glyphs::ASCII) else { unreachable!() };
    assert_eq!(ascii, "which, systemctl x2, rg x3");
    assert!(row.contains(&ascii), "{row}");
    // A chain of 12 programs gives a label of 40 columns or less, cut after a word.
    let chain: Vec<String> = (1..=12).map(|n| format!("program{n} --flag")).collect();
    let Label::Programs(cut) = label(&command(&chain.join(" && ")), &glyphs) else {
        unreachable!()
    };
    assert!(text_width(&cut, METHOD) <= LABEL_COLUMNS, "{cut}");
    assert!(cut.starts_with("program1, program2,") && cut.ends_with('\u{2026}'), "{cut}");
    // A program name cannot drive the terminal.
    let Label::Programs(safe) = label(&command(&format!("ab\u{1b}c {}", "x".repeat(50))), &glyphs)
    else {
        unreachable!()
    };
    assert!(!safe.contains('\u{1b}'), "{safe:?}");
}

#[test]
fn a_long_command_with_no_program_shows_its_start() {
    let glyphs = Glyphs::UNICODE;
    let line = "for f in *.json; do jq . \"$f\" > /dev/null || echo \"bad $f\"; done";
    assert_eq!(
        label(&command(line), &glyphs),
        Label::Start("$ for f in *.json; do jq . \"$f\" >\u{2026}".to_owned())
    );
}

#[test]
fn the_command_row_is_a_plain_cut_from_the_start_with_its_count() {
    let glyphs = Glyphs::UNICODE;
    // The imv write at 60 and 100 (a here-document): exactly 59 columns at 60.
    let imv = command(IMV_WRITE);
    let at_60 = command_row(&imv, 60, &glyphs);
    assert_eq!(at_60, frame_row("imv-60", "$ mkdir"));
    assert_eq!(text_width(&at_60, METHOD), 59);
    assert_eq!(command_row(&imv, 100, &glyphs), frame_row("imv-100", "$ mkdir"));
    // The rex probe at 60 (4 commands); its text keeps the `~` of the model.
    assert_eq!(
        command_row(&command(REX_FIND), 60, &glyphs),
        "      $ which rex; systemctl --user\u{2026}  (4 commands)"
    );
    // A single long command has no count (`delete-fact`).
    let delete =
        "find tests/fixtures/old -maxdepth 1 -name \"*.json\" -mtime +7 -print -exec rm -f {} +";
    assert_eq!(command_row(&command(delete), 100, &glyphs), frame_row("delete-fact", "$ find"));
    // A here-document counts its lines.
    let body: Vec<String> = (1..=12).map(|n| format!("line {n}")).collect();
    let notes = format!("cat > notes.md <<'EOF'\n{}\nEOF", body.join("\n"));
    assert_eq!(
        command_row(&command(&notes), 100, &glyphs),
        "      $ cat > notes.md <<'EOF'  (here-doc, 12 lines)"
    );
    // A quoted home path keeps its text: it is the command as the model wrote it.
    let quoted = format!("rm -rf \"/home/u/x\" && ls {}", "y".repeat(30));
    assert!(
        command_row(&command(&quoted), 100, &glyphs).starts_with("      $ rm -rf \"/home/u/x\""),
        "the text after `$ ` is never rewritten"
    );
    // The row is muted.
    let row = imv.command_row(53, &glyphs, METHOD).unwrap();
    assert!(row.iter().all(|(_, tone)| *tone == Tone::Dim), "{row:?}");
    // ASCII.
    assert_eq!(
        command_row(&command(REX_FIND), 60, &Glyphs::ASCII),
        "      $ which rex; systemctl --user...  (4 commands)"
    );
}

#[test]
fn the_text_of_a_purpose_is_kept_once_for_every_surface() {
    let text = shell(&json!({ "purpose": REX_READ_PURPOSE, "command": REX_READ }));
    assert_eq!(text.purpose.as_deref(), Some(REX_READ_PURPOSE));
    assert_eq!(text.facts.as_ref().map(|facts| facts.commands), Some(3));
    // Another tool has neither.
    let read = call_text("read_file", &json!({ "path": "a.rs", "purpose": "x" }));
    assert_eq!((read.purpose, read.facts), (None, None));
}

const SCRATCH_ROOT: &str = "/home/user/.local/share/efr/scratch";

/// The scratch dir of the test conversation, whose id ends in `00000001`.
const OWN_SCRATCH: &str = "/home/user/.local/share/efr/scratch/2026-10-04-fix-tests-00000001";

fn written(path: &str, scratch: Option<&ScratchDir>, cwd: Option<&str>) -> String {
    let bases = Bases { scratch, cwd: cwd.map(Path::new), home: Some(Path::new("/home/user")) };
    call_text("write_file", &json!({ "path": path, "content": "x" }))
        .shortened(&bases)
        .lines
        .remove(0)
}

/// `path` below `/home/user` in the form of the home directory.
fn from_home(path: &str) -> String {
    format!("~/{}", path.strip_prefix("/home/user/").unwrap())
}

/// B4 (T9): a file tool's path in the conversation's own scratch dir shows as
/// `$SCRATCH/...`, also when the turn's directory is inside it; the dir of another
/// conversation, a path that leaves the dir and a turn with no scratch dir keep the
/// form of the home directory.
#[test]
fn a_path_in_the_conversations_scratch_dir_shows_as_scratch() {
    let own = ScratchDir::new(Path::new(SCRATCH_ROOT), conversation()).unwrap();
    let scratch = Some(&own);
    let plan = format!("{OWN_SCRATCH}/notes/plan.md");
    assert_eq!(written(&plan, scratch, Some("/home/user/p/app")), "$SCRATCH/notes/plan.md");
    assert_eq!(written(&plan, scratch, Some(OWN_SCRATCH)), "$SCRATCH/notes/plan.md");
    assert_eq!(written(&plan, None, None), from_home(&plan));

    let other = format!("{SCRATCH_ROOT}/2026-10-04-fix-tests-00000009/plan.md");
    assert_eq!(written(&other, scratch, None), from_home(&other));
    let left = format!("{OWN_SCRATCH}/../2026-10-04-fix-tests-00000009/plan.md");
    assert_eq!(written(&left, scratch, None), from_home(&left));
    // The dir itself is no file of it, and a relative path stays as it is.
    assert_eq!(written(OWN_SCRATCH, scratch, None), from_home(OWN_SCRATCH));
    assert_eq!(written("plan.md", scratch, None), "plan.md");
    // A connection that names no paths has no scratch dir.
    assert_eq!(ScratchDir::new(Path::new(""), conversation()), None);
}

/// D13 of plan r017 slice 2: a turn that runs in the home directory names a path from
/// `~`; a turn in a project names a path in it from the project; `$SCRATCH` still wins
/// in the home directory.
#[test]
fn a_turn_in_the_home_directory_names_a_path_from_home() {
    let readme = "/home/user/p/app/README";
    assert_eq!(written(readme, None, Some("/home/user")), "~/p/app/README");
    assert_eq!(written(readme, None, Some("/home/user/")), "~/p/app/README");
    assert_eq!(written(readme, None, Some("/home/user/p/app")), "README");
    assert_eq!(written(readme, None, Some("/home/user/p")), "app/README");
    // A relative input is below the turn's directory, so the home directory is its base.
    assert_eq!(written("p/app/README", None, Some("/home/user")), "~/p/app/README");
    assert_eq!(written("p/app/README", None, Some("/home/user/p")), "p/app/README");
    assert_eq!(written("../x/README", None, Some("/home/user")), "../x/README");
    assert_eq!(written("./README", None, Some("/home/user")), "./README");
    let own = ScratchDir::new(Path::new(SCRATCH_ROOT), conversation()).unwrap();
    let plan = format!("{OWN_SCRATCH}/plan.md");
    assert_eq!(written(&plan, Some(&own), Some("/home/user")), "$SCRATCH/plan.md");
}

/// The files of an `apply_patch` in the scratch dir show as `$SCRATCH/...` too, also
/// the new path of a move.
#[test]
fn a_patch_of_a_file_in_the_scratch_dir_shows_it_as_scratch() {
    let own = ScratchDir::new(Path::new(SCRATCH_ROOT), conversation()).unwrap();
    let bases = Bases { scratch: Some(&own), cwd: None, home: Some(Path::new("/home/user")) };
    let patch = format!(
        "*** Begin Patch\n*** Update File: {OWN_SCRATCH}/plan.md\n*** Move to: \
         {OWN_SCRATCH}/done.md\n@@\n-a\n+b\n*** Add File: {OWN_SCRATCH}/notes.md\n+x\n\
         *** End Patch\n"
    );
    let text = call_text("apply_patch", &json!({ "input": patch })).shortened(&bases);

    let files: Vec<(&str, &patch::Op)> =
        text.files.iter().map(|file| (file.path.as_str(), &file.op)).collect();
    assert_eq!(
        files,
        [
            ("$SCRATCH/plan.md", &patch::Op::Move("$SCRATCH/done.md".to_owned())),
            ("$SCRATCH/notes.md", &patch::Op::Add),
        ]
    );
}

#[test]
#[ignore = "bench: run by just bench-perf"]
fn bench_perf_purpose() {
    let mut report = Report::new("bench_perf_purpose");
    let mut points = Vec::new();
    for kb in [1_u64, 64, 1024] {
        let input = json!({ "purpose": "word ".repeat(kb as usize * 205), "command": REX_FIND });
        let start = Instant::now();
        let first = purpose(&input);
        let took = start.elapsed();
        assert_eq!(first.map(|words| words.chars().count()), Some(MODEL_TEXT - 1));
        let runs = if took > Duration::from_millis(500) { 0 } else { 20 };
        let mut samples = vec![took];
        samples.extend(bench::run(0, runs, || {
            std::hint::black_box(purpose(&input));
        }));
        let stats = report.time(&format!("{kb} KB"), &samples);
        points.push((kb, stats.p50));
    }
    let slope = report.slope("slope over the size of the purpose", &points);
    report.finish();
    // Budget: one pass over the first 200 characters, whatever the size.
    assert!(slope < 0.3, "slope {slope:.2} over the size of the purpose");
}
