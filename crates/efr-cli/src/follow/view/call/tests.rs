use std::borrow::Cow;

use efr_protocol::{BlockReason, Blocked, JobId};
use efr_render::{Colour, ColourMode, Glyphs, Palette, RenderOptions, Role, WidthMethod};
use jiff::SignedDuration;
use pretty_assertions::assert_eq;
use serde_json::json;

use super::{
    Call, LastLines, Outcome, Refusal, blocked_rows, last_lines, note, notes, output_lines, tail,
};
use crate::format;
use crate::testing::{bare, call, now, readable};

fn shell(command: &str) -> Call {
    Call::new(call(), format::call_text("shell", &json!({ "command": command })), Some(now()))
}

/// A refusal with `text` and no parts.
fn refusal(text: &str) -> Refusal<'_> {
    Refusal { text, kind: None }
}

fn at(millis: i64) -> jiff::Timestamp {
    now() + SignedDuration::from_millis(millis)
}

/// The row of `call` that ended at `millis` as `outcome`, plain.
fn row(call: &Call, millis: Option<i64>, outcome: Outcome<'_>, columns: u16) -> String {
    let options = RenderOptions::new(columns).with_colour(ColourMode::None);
    bare(&call.row(millis.map(at), outcome, None, &options))
}

#[test]
fn a_call_that_went_well_is_one_muted_row_with_its_time() {
    let options = RenderOptions::new(80);
    let call = shell("make");
    assert_eq!(
        readable(&call.row(Some(at(6_200)), Outcome::Ran, None, &options)),
        "\\e[32m✓\\e[0m \\e[2m$\\e[0m \\e[2mmake\\e[0m  \\e[2m6.2s\\e[0m\n"
    );
    // A call of less than 2 s says nothing of its time (the spec row "Times"); from 2 s
    // on it does.
    assert_eq!(row(&call, Some(40), Outcome::Ran, 80), "✓ $ make\n");
    assert_eq!(row(&call, Some(1_900), Outcome::Ran, 80), "✓ $ make\n");
    assert_eq!(row(&call, Some(2_000), Outcome::Ran, 80), "✓ $ make  2s\n");
    // Without the daemon's times, no time shows.
    assert_eq!(row(&call, None, Outcome::Ran, 80), "✓ $ make\n");
    // A call that starts a job says so after its time.
    let background = shell("npm run dev").in_background();
    assert_eq!(row(&background, Some(400), Outcome::Ran, 80), "✓ $ npm run dev  (background)\n");
    assert_eq!(
        row(&background, Some(2_400), Outcome::Ran, 80),
        "✓ $ npm run dev  2.4s  (background)\n"
    );
}

/// A failure is loud and says its time from 0.1 s on. D14 of plan r017 slice 2: under
/// 0.1 s the time is `0.0s`, which tells nothing, so the row has none, in the folded
/// form and in the full form.
#[test]
fn a_failure_is_loud_and_says_its_time_from_a_tenth_of_a_second() {
    let options = RenderOptions::new(80);
    let call = shell("cargo test -p app");
    let exited = Outcome::Exited(101);
    assert_eq!(
        readable(&call.row(Some(at(6_200)), exited, None, &options)),
        "\\e[1;31m✗\\e[0m \\e[2m$\\e[0m cargo test -p app  \\e[31mexit 101\\e[0m \\e[2m· 6.2s\\e[0m\n"
    );
    assert_eq!(row(&call, Some(40), Outcome::Exited(2), 80), "✗ $ cargo test -p app  exit 2\n");
    assert_eq!(
        row(&call, Some(120), Outcome::Exited(2), 80),
        "✗ $ cargo test -p app  exit 2 · 0.1s\n"
    );
    assert_eq!(row(&call, Some(40), Outcome::Failed, 80), "✗ $ cargo test -p app  failed\n");
    assert_eq!(row(&call, None, Outcome::Failed, 80), "✗ $ cargo test -p app  failed\n");
    assert!(exited.failed() && Outcome::Failed.failed() && !Outcome::Ran.failed());
    let plain = RenderOptions::new(80).with_colour(ColourMode::None);
    let full = |millis: i64| {
        let none = LastLines::default();
        let full = call.full(Some(at(millis)), Outcome::Exited(2), None, &none, &plain);
        let written = format::full::full_call(&full, None, None, &plain);
        bare(&written.rows)
    };
    assert_eq!(full(40), "✗ $ cargo test -p app  exit 2\n");
    assert_eq!(full(120), "✗ $ cargo test -p app  exit 2 · 0.1s\n");
}

#[test]
fn a_refusal_says_why_after_its_word() {
    let options = RenderOptions::new(100);
    let call = shell("curl -sI https://example.com");
    let refused = Outcome::Refused(refusal("no network in the sandbox"));
    assert_eq!(
        readable(&call.row(Some(at(3_000)), refused, None, &options)),
        "\\e[33m!\\e[0m \\e[2m$\\e[0m \\e[2mcurl -sI https://example.com\\e[0m  \\e[33mrefused\\e[0m \\e[2m· no network in the sandbox\\e[0m\n"
    );
    assert!(!refused.failed());
    let not_started = Outcome::NotStarted("bwrap: no user namespaces");
    let why = "refused · the sandbox could not start: bwrap: no user namespaces; efr checks it \
               again";
    assert_eq!(
        row(&call, Some(3_000), not_started, 100),
        "! $ curl -sI https://example.com  refused \u{b7} the sandbox could not start: bwrap: no \
         user\u{2026}\n"
    );
    // NOTE: a row of work is cut at the room of the lane (D22): the reason after its last
    // whole word (D23), so the label stays whole; off a terminal nothing is cut (D18).
    let piped = RenderOptions::new(140).with_colour(ColourMode::None).with_terminal(false);
    assert_eq!(
        bare(&call.row(Some(at(3_000)), not_started, None, &piped)),
        format!("! $ curl -sI https://example.com  {why}\n")
    );
}

#[test]
fn a_denied_call_and_a_moved_one_are_muted() {
    let call = shell("cargo update -p rusqlite");
    assert_eq!(
        row(&call, Some(3_000), Outcome::Denied, 80),
        "\u{b7} $ cargo update -p rusqlite  did not run\n"
    );
    let job: JobId = "j4".parse().unwrap();
    assert_eq!(
        row(&shell("cargo test --workspace"), Some(42_000), Outcome::Moved(&job), 80),
        "\u{2192} $ cargo test --workspace  moved to job j4 after 42s\n"
    );
    // D35: a moved call names its command, cut to the row, with no purpose and no
    // command row.
    let long = shell_with(&json!({
        "purpose": "run every test",
        "command": "cargo test --workspace --all-features --no-fail-fast -- --include-ignored",
    }));
    assert_eq!(
        row(&long, Some(42_000), Outcome::Moved(&job), 60),
        "\u{2192} $ cargo test --workspace\u{2026}  moved to job j4 after 42s\n"
    );
    assert_eq!(
        row(&call, Some(1_000), Outcome::LeftRunning, 80),
        "\u{2192} $ cargo update -p rusqlite  still runs in the hidden shell\n"
    );
}

#[test]
fn the_rows_take_the_ascii_glyphs_outside_a_utf8_locale() {
    let options = RenderOptions::new(80).with_colour(ColourMode::None).with_glyphs(&Glyphs::ASCII);
    let call = shell("make");
    let rows: Vec<String> =
        [Outcome::Ran, Outcome::Exited(2), Outcome::Refused(refusal("no")), Outcome::Denied]
            .into_iter()
            .map(|outcome| bare(&call.row(Some(at(1_500)), outcome, None, &options)))
            .collect();
    assert_eq!(
        rows,
        [
            "+ $ make\n",
            "x $ make  exit 2 - 1.5s\n",
            "! $ make  refused - no\n",
            "- $ make  did not run\n"
        ]
    );
}

#[test]
fn the_rows_are_plain_when_the_output_is_not_a_terminal() {
    let options = RenderOptions::new(80).with_terminal(false);
    let call = shell("make\nmake install");
    let exited = Outcome::Exited(2);
    assert_eq!(
        call.row(Some(at(1_500)), exited, None, &options),
        "\u{2717} make \u{d7}2  exit 2 \u{b7} 1.5s\n    $ make  (2 commands)\n"
    );
    assert_eq!(
        notes(&[note("network: blocked a:443".to_owned())], &options),
        "  network: blocked a:443\n"
    );
}

/// A shell call with `input`.
fn shell_with(input: &serde_json::Value) -> Call {
    Call::new(call(), format::call_text("shell", input), Some(now()))
}

#[test]
/// The spec row "Naming" in place of TM-Narrow 19: a long command shows by its
/// programs, and its command row under the label is a plain cut from the start. The
/// live row is the label with its time, and the command stands under it in 4 rows at
/// most, the last with the mark of more (T9 of r016).
fn a_long_command_shows_by_its_programs_with_its_command_row() {
    let long = format!("cargo test {} --no-fail-fast", "x".repeat(100));
    let call = shell(&long);
    assert_eq!(
        row(&call, Some(4_100), Outcome::Ran, 60),
        "\u{2713} cargo  4.1s\n    $ cargo test\u{2026}\n"
    );
    for columns in [40_u16, 80] {
        let options = RenderOptions::new(columns).with_colour(ColourMode::None);
        let mut running = shell(&long);
        running.show(now());
        running.fit(&options);
        let live = bare(&running.running('⠋', at(12_000), false, None, false, &options));
        let rows: Vec<&str> = live.lines().collect();
        assert_eq!(rows[0], "\u{280b} cargo  12s", "{live}");
        assert_eq!(rows[1], "    $ cargo test", "{live}");
        // At 40 columns the command needs more than 4 rows: the 4th ends with the mark.
        // At 80 it fits in 3.
        let last = rows[rows.len() - 1];
        if columns == 40 {
            assert_eq!(rows.len(), 5, "{live}");
            assert!(last.starts_with("      x") && last.ends_with('\u{2026}'), "{live}");
        } else {
            assert_eq!(rows.len(), 4, "{live}");
            assert!(last.ends_with("x --no-fail-fast"), "{live}");
        }
        for row in rows {
            let width = efr_render::display_width(row, WidthMethod::CodePoint);
            assert!(width <= usize::from(columns), "{live}");
        }
    }
}

#[test]
fn a_long_command_shows_by_its_purpose_with_its_command_row() {
    use efr_test_support::design::turns::{IMV_WRITE, IMV_WRITE_PURPOSE};
    let call = shell_with(&json!({ "purpose": IMV_WRITE_PURPOSE, "command": IMV_WRITE }));
    assert_eq!(
        row(&call, Some(4_100), Outcome::Ran, 60),
        "\u{2713} write the imv config  4.1s\n    $ mkdir -p ~/.config/imv && cat >\u{2026}  (here-doc, 3 lines)\n"
    );
    // The purpose is muted and italic; the command row is muted.
    let painted = call.row(None, Outcome::Ran, None, &RenderOptions::new(100));
    assert!(
        readable(&painted).starts_with(
            "\\e[32m\u{2713}\\e[0m \\e[2;3mwrite the imv config\\e[0m\n    \\e[2m$ mkdir"
        ),
        "{}",
        readable(&painted)
    );
    // A real error has its purpose in the text role, in italic, and keeps its command row.
    let failed = call.row(Some(at(300)), Outcome::Exited(1), None, &RenderOptions::new(100));
    assert!(
        readable(&failed).starts_with(
            "\\e[1;31m\u{2717}\\e[0m \\e[3mwrite the imv config\\e[0m  \\e[31mexit 1\\e[0m"
        ),
        "{}",
        readable(&failed)
    );
    assert_eq!(bare(&failed).lines().count(), 2);
    // A refusal is one row: no command row.
    let refused = row(&call, None, Outcome::Refused(refusal("session bus")), 100);
    assert_eq!(refused, "! write the imv config  refused \u{b7} session bus\n");
}

/// The purpose of a label in each depth: muted and italic, dim and italic without colour.
#[test]
fn a_purpose_is_italic_in_each_depth() {
    use efr_test_support::design::Depth;
    use efr_test_support::design::turns::{REX_FIND, REX_FIND_PURPOSE};
    let call = shell_with(&json!({ "purpose": REX_FIND_PURPOSE, "command": REX_FIND }));
    let sgr = |depth: Depth| {
        let options = crate::testing::design_options(depth, 100);
        let painted = call.row(Some(at(800)), Outcome::Ran, None, &options);
        let start = painted.find(REX_FIND_PURPOSE).unwrap();
        let before = &painted[..start];
        before.rsplit("\x1b[").next().unwrap_or_default().trim_end_matches('m').to_owned()
    };
    assert_eq!(sgr(Depth::Ansi16), "2;3");
    assert_eq!(sgr(Depth::NoColor), "2;3");
    assert!(sgr(Depth::TrueColor).starts_with("3;38;2;"), "{}", sgr(Depth::TrueColor));
}

#[test]
fn the_end_of_a_row_follows_the_label_on_its_row() {
    // TM-Calls 16 at 60 columns: the command is longer than a label, so its programs
    // name it and the command row under it is cut from its start.
    let call =
        shell("cargo run -p efr-store --bin migrate -- --dry-run ~/.local/share/efr/sessions");
    assert_eq!(
        row(&call, Some(4_100), Outcome::Ran, 60),
        "\u{2713} cargo  4.1s\n    $ cargo run -p efr-store --bin migrate -- --dry-run\u{2026}\n"
    );
    // A long reason follows on the same row too, and the row is cut at the room of the
    // lane (D22): the reason, so the label keeps its room; with no room for a word of
    // the reason the row ends at `refused`.
    let refused =
        Outcome::Refused(refusal("a command that must run outside the sandbox must run alone"));
    let shown = row(&shell("cd ~/proj && find . -type f | sort"), None, refused, 40);
    assert_eq!(shown, "! $ cd ~/proj && find . -type\u{2026}  refused\n");
    let wide = row(&shell("cd ~/proj && find . -type f | sort"), None, refused, 60);
    assert_eq!(wide, "! $ cd ~/proj && find . -type f | sort  refused \u{b7} a\u{2026}\n");
    let room = format::lane_room(&RenderOptions::new(40));
    assert!(shown.trim_end().chars().count() <= room, "{shown}");
    // A command of several lines shows by its programs and counts its commands.
    let several = row(&shell("cd src\nmake"), None, Outcome::Ran, 40);
    assert_eq!(several, "\u{2713} cd, make\n    $ cd src  (2 commands)\n");
}

/// D38 of plan r017 slice 2: a one-command refusal keeps the first part of its reason
/// while the label keeps 16 columns, else its short words while the label keeps them
/// (the rows of G1), else today's cut. A short label is never cut for the reason, and a
/// pipe keeps the whole text.
#[test]
fn a_one_command_refusal_keeps_its_label_16_columns() {
    use efr_protocol::RefusalKind;
    use efr_test_support::design::turns::{ONE_COMMAND_REFUSAL, REX_ENABLE, REX_ENABLE_PURPOSE};
    let rex = shell_with(&json!({ "purpose": REX_ENABLE_PURPOSE, "command": REX_ENABLE }));
    let kind = RefusalKind::OneCommand;
    let refused = Outcome::Refused(Refusal { text: ONE_COMMAND_REFUSAL, kind: Some(&kind) });
    let first = "a command that must run outside the sandbox must run alone";
    assert_eq!(
        lane_row(&rex, refused, 100),
        format!("! enable rex and check\u{2026}  refused \u{b7} {first}\n")
    );
    assert_eq!(
        lane_row(&rex, refused, 60),
        "! enable rex and check that\u{2026}  refused \u{b7} one command only\n"
    );
    // At 40 columns even the short words leave the label 7 columns: today's cut.
    assert_eq!(lane_row(&rex, refused, 40), "! enable rex and check that\u{2026}  refused\n");
    // A label of 10 columns keeps its row whole with the short words.
    let short = shell("cd a; ls");
    assert_eq!(lane_row(&short, refused, 60), "! $ cd a; ls  refused \u{b7} one command only\n");
    assert_eq!(lane_row(&short, refused, 100), format!("! $ cd a; ls  refused \u{b7} {first}\n"));
    // Without the kind the reason is cut as before.
    let unknown = Outcome::Refused(refusal(ONE_COMMAND_REFUSAL));
    assert_eq!(
        lane_row(&rex, unknown, 60),
        "! enable rex and check that it runs  refused \u{b7} a command\u{2026}\n"
    );
    // A pipe keeps the whole text.
    let piped = RenderOptions::new(60).with_terminal(false);
    let whole = bare(&rex.row(None, refused, None, &piped));
    assert!(whole.ends_with(&format!("refused \u{b7} {ONE_COMMAND_REFUSAL}\n")), "{whole}");
}

/// D23 of plan r017 slice 2, the rows that no board draws: ASCII, a line with a group of
/// names and more groups (T13), a purpose for a label, a pipe.
#[test]
fn a_refused_delete_row_in_ascii_with_mixed_groups_and_with_a_purpose() {
    use efr_protocol::{DeleteForm, RefusalKind};
    use efr_test_support::design::turns::delete_kind;
    let build = delete_kind("/", &[&["$BUILD"]]);
    let words = build.delete_words(DeleteForm::Whole).unwrap();
    let refused = |kind| Outcome::Refused(Refusal { text: &words, kind: Some(kind) });
    let call = shell(r#"rm -rf "$BUILD"/*"#);
    let ascii = RenderOptions::new(60).with_colour(ColourMode::None).with_glyphs(&Glyphs::ASCII);
    assert_eq!(
        bare(&call.row(None, refused(&build), None, &format::lane_options(&ascii))),
        "! $ rm -rf...D\"/*  refused - deletes / if $BUILD is empty\n"
    );
    // T13: the row names the first group; a pipe keeps the whole words.
    let mixed: RefusalKind = delete_kind("/", &[&["$A", "$B"], &["$C"]]);
    let whole = mixed.delete_words(DeleteForm::Whole).unwrap();
    assert_eq!(whole, "deletes / if $A and $B are empty, or if $C is empty");
    let refused_mixed = Outcome::Refused(Refusal { text: &whole, kind: Some(&mixed) });
    let call = shell(r#"rm -rf "$A/$B"/* "$C"/*"#);
    assert_eq!(
        lane_row(&call, refused_mixed, 100),
        "! $ rm -rf \"$A/$B\"/* \"$C\"/*  refused \u{b7} deletes / if $A and $B are empty\n"
    );
    let piped = RenderOptions::new(100).with_terminal(false);
    let row = bare(&call.row(None, refused_mixed, None, &piped));
    assert!(row.ends_with(&format!("refused \u{b7} {whole}\n")), "{row}");
    // A call with a purpose shows its command too, so the words name what the row shows,
    // and the command gives way before the names.
    let home = delete_kind("~", &[&["$OLD_CHECKOUT"]]);
    let home_words = home.delete_words(DeleteForm::Whole).unwrap();
    let input = json!({
        "purpose": "remove the old checkout of the app",
        "command": r#"sudo rm -rf "$HOME/$OLD_CHECKOUT"/ && echo removed the old checkout"#,
    });
    let call = shell_with(&input);
    let refused_home = Outcome::Refused(Refusal { text: &home_words, kind: Some(&home) });
    assert_eq!(
        lane_row(&call, refused_home, 60),
        "! $ sudo\u{2026}  refused \u{b7} deletes ~ if $OLD_CHECKOUT is empty\n"
    );
}

/// The row of `call` that ended as `outcome`, plain, as the view writes it in the lane of
/// a window of `columns` columns.
fn lane_row(call: &Call, outcome: Outcome<'_>, columns: u16) -> String {
    let options = RenderOptions::new(columns).with_colour(ColourMode::None);
    bare(&call.row(None, outcome, None, &format::lane_options(&options)))
}

#[test]
fn the_running_rows_show_the_time_from_one_second_on_and_a_few_lines() {
    let options = RenderOptions::new(80);
    let mut call = shell("cargo build");
    call.show(at(0));
    assert_eq!(
        readable(&call.running('⠹', at(900), false, None, false, &options)),
        "\\e[33m\u{2839}\\e[0m \\e[2m$\\e[0m cargo build\n"
    );
    assert_eq!(
        readable(&call.running('⠹', at(12_300), false, None, false, &options)),
        "\\e[33m\u{2839}\\e[0m \\e[2m$\\e[0m cargo build  \\e[2m12s\\e[0m\n"
    );
    // An approval answered later starts the time again.
    call.approved(Some(at(20_000)));
    call.show(at(20_000));
    assert!(!call.running('⠹', at(20_500), false, None, false, &options).contains("s\u{1b}[0m\n"));
    // A command of several lines shows by its programs, each line on a row of its own
    // under it, 4 rows at most.
    let mut several = shell("cd src\nls\nmake\nmake test\nmake install");
    let plain = options.with_colour(ColourMode::None);
    several.fit(&plain);
    assert_eq!(
        bare(&several.running('⠹', at(0), false, None, false, &plain)),
        "\u{2839} cd, ls, make \u{d7}3\n    $ cd src\n      ls\n      make\n      make test \u{2026}\n"
    );
}

/// The running row asks for the name and the lines of its call on each frame of the
/// live zone. A shell call borrows them, so a frame never copies its whole command.
#[test]
fn a_frame_of_a_running_call_borrows_its_command() {
    let command = format!("{}\nmake", "printf x; ".repeat(10_000));
    let call = shell(&command);
    let (name, lines) = call.named();
    assert!(matches!(name, Cow::Borrowed(_)), "{name:?}");
    assert!(matches!(lines, Cow::Borrowed(_)), "the frame copied the command");
    assert!(std::ptr::eq(&*lines, call.text.lines.as_slice()));
}

/// D8 of r017 slice 2 (smoke F9): while a turn of another terminal runs here, the row of
/// a running command ends with the note of the status row in the warning colour: the
/// whole words at 100 columns, `another turn here` at 60, and no note when the command
/// would keep fewer than 10 columns.
#[test]
fn the_running_row_names_another_terminal_as_the_status_row_does() {
    let context = efr_protocol::ContextUse { tokens: 0, limit: 100_000, window: 200_000 };
    let mut call = shell("sleep 6");
    call.show(at(0));
    // In the lane, as the view writes the row.
    let row = |columns: u16, call: &Call| {
        let options = RenderOptions::new(columns).with_colour(ColourMode::None);
        let lane = format::lane_options(&options);
        bare(&call.running('⠋', at(2_000), false, Some(&context), true, &lane))
    };
    assert_eq!(
        row(100, &call),
        "\u{280b} $ sleep 6  2s   ctx 0%   another terminal runs a turn here\n"
    );
    assert_eq!(row(60, &call), "\u{280b} $ sleep 6  2s   ctx 0%   another turn here\n");
    assert_eq!(row(30, &call), "\u{280b} $ sleep 6  2s   ctx 0%\n");
    // The note takes the warning colour.
    let palette = Palette::new().with(Role::Warning, Colour::Rgb(0xe5, 0xc0, 0x7b));
    let options = RenderOptions::new(100).with_colour(ColourMode::TrueColor).with_palette(palette);
    let painted = call.running('⠋', at(2_000), false, Some(&context), true, &options);
    assert!(
        painted.contains("\x1b[38;2;229;192;123manother terminal runs a turn here\x1b[0m"),
        "{}",
        readable(&painted)
    );
}

#[test]
fn the_running_row_of_a_full_turn_shows_full_in_the_error_role() {
    let palette = Palette::new().with(Role::Error, Colour::Rgb(0xe0, 0x6c, 0x75));
    let options = RenderOptions::new(80).with_colour(ColourMode::TrueColor).with_palette(palette);
    let mut call = shell("cargo build");
    call.show(at(0));

    let row = call.running('⠹', at(12_300), true, None, false, &options);

    let full = "   \x1b[38;2;224;108;117mfull\x1b[0m\n";
    assert!(row.ends_with(full), "{}", readable(&row));
    assert!(readable(&row).contains("12s"), "{}", readable(&row));
    // The tag counts in the width: a long line is cut, and the row keeps the tag.
    let long = shell(&"x".repeat(200));
    let narrow = RenderOptions::new(40).with_colour(ColourMode::None);
    let row = long.running('⠹', at(0), true, None, false, &narrow);
    let width = efr_render::display_width(row.trim_end(), WidthMethod::CodePoint);
    assert_eq!(width, 40, "{row:?}");
    assert!(bare(&row).ends_with("\u{2026}   full\n"), "{row:?}");
    assert!(!call.running('⠹', at(0), false, None, false, &narrow).contains("full"));
}

#[test]
fn the_tail_is_the_last_three_lines_with_text_four_columns_in() {
    let lines = last_lines(
        "   Compiling app\n\n     Running tests\n test a ... ok\ntest b ... FAILED\n  \n",
    );
    assert_eq!(lines, ["     Running tests", " test a ... ok", "test b ... FAILED"]);
    let options = RenderOptions::new(20);
    insta::assert_snapshot!(readable(&tail(&lines, None, &options)));
    assert_eq!(tail(&lines, None, &options.clone().with_terminal(false)).lines().count(), 3);
    // A path under the home directory starts with `~` (D25, frame `live-command`).
    let home = std::path::Path::new("/home/u");
    let lines = ["/home/u/.cargo/bin/rex".to_owned()];
    assert_eq!(bare(&tail(&lines, Some(home), &options)), "  ~/.cargo/bin/rex\n");
    // A failed call keeps the spaces at the start of its lines, muted. The lines stand 2
    // columns under the text of the row, in the lane. With no room for the end that a
    // cut keeps, the line is cut at its end.
    let failed = super::failed_tail(&["   --> src/a.rs:9:9".to_owned()], None, &options);
    assert_eq!(bare(&failed), "     --> src/a.rs:\u{2026}\n");
}

/// An error line that does not fit is cut in its middle and keeps its last 18 columns
/// (the spec row "Errors"); a path under the home starts with `~` (D25). Through a pipe
/// the line stays whole.
#[test]
fn an_error_line_keeps_its_end_and_names_the_home_with_a_tilde() {
    let home = std::path::Path::new("/home/u");
    let line = "thread 'main' panicked at /home/u/p/app/crates/efr-daemon/src/turn/tests.rs:212:9:";
    let options = RenderOptions::new(60);
    let failed = super::failed_tail(&[line.to_owned()], Some(home), &options);
    assert_eq!(
        bare(&failed),
        "  thread 'main' panicked at ~/p/app/crat\u{2026}rn/tests.rs:212:9:\n"
    );
    assert_eq!(
        efr_render::text_width(bare(&failed).trim_end(), WidthMethod::CodePoint),
        format::lane_room(&options)
    );
    let piped = super::failed_tail(&[line.to_owned()], Some(home), &options.with_terminal(false));
    assert_eq!(bare(&piped), format!("  {}\n", line.replace("/home/u", "~")));
}

#[test]
fn the_output_for_the_model_loses_the_notes_of_efr_at_its_end() {
    let output =
        "error: no rule to make target\nmake: *** [all] Error 2\n[exit code 2, cwd /home/u/p]";
    assert_eq!(
        output_lines(output, false).lines,
        ["error: no rule to make target", "make: *** [all] Error 2"]
    );
    assert_eq!(output_lines("[exit code 1, cwd /]", false), LastLines::default());
    assert_eq!(last_lines("a\u{1b}[2Jb"), ["a\u{241b}[2Jb"]);
}

/// D4 of plan r017 slice 2 (LN7-Calls 6): the last lines of an output come with the
/// count of the lines with text before them; blank lines and efr's notes at the end do
/// not count. An output of exactly 3 lines has none before them, and an output that efr
/// cut counts none.
#[test]
fn the_last_lines_of_an_output_count_the_lines_before_them() {
    let output = "one\n\ntwo\n   \nthree\nfour\nfive\n\n[exit code 1, cwd /]\n";
    assert_eq!(
        output_lines(output, false),
        LastLines { lines: vec!["three".into(), "four".into(), "five".into()], earlier: 2 }
    );
    assert_eq!(output_lines("three\nfour\nfive\n", false).earlier, 0);
    assert_eq!(output_lines("four\nfive\n", false).earlier, 0);
    let cut = "one\ntwo\n[... 4096 bytes omitted ...]\nthree\nfour\nfive\n";
    assert_eq!(output_lines(cut, true).earlier, 0);
    // The lines that the updates showed while the call ran keep the count of the output
    // that holds them; efr's own text about the call has no count.
    let shown = vec!["four".to_owned(), "five".to_owned()];
    assert_eq!(super::settled_lines(&shown, output, false).earlier, 2);
    let still = "the command still runs in the hidden shell";
    assert_eq!(super::settled_lines(&shown, still, false), LastLines::only(&shown));
}

#[test]
fn a_finished_call_shows_whole_lines_when_its_last_update_stopped_in_a_line() {
    let shown = |lines: &[&str]| -> Vec<String> { lines.iter().map(|l| (*l).to_owned()).collect() };
    // The last update stopped in the middle of the line: the output has it whole.
    let output =
        "ls: cannot access '/no-such-dir': No such file or directory\n[exit code 2, cwd /]";
    let settled =
        |lines: &[&str], output: &str| super::settled_lines(&shown(lines), output, false).lines;
    assert_eq!(
        settled(&["ls: cannot access '/no-such-dir'"], output),
        ["ls: cannot access '/no-such-dir': No such file or directory"]
    );
    // The updates missed the last lines: the output has them.
    let output = "one\ntwo\nthree\nfour\n[exit code 1, cwd /]";
    assert_eq!(settled(&["one", "two"], output), ["two", "three", "four"]);
    // The output is efr's own text about the call: the lines that showed stay.
    let output = "the command still runs in the hidden shell";
    assert_eq!(settled(&["u@h's password:"], output), ["u@h's password:"]);
    // An output of only efr's notes: the lines that showed stay.
    assert_eq!(settled(&["partial"], "[exit code 1, cwd /]"), ["partial"]);
}

#[test]
fn a_blocked_connection_names_its_host_in_the_warning_role() {
    let options = RenderOptions::new(100);
    let blocked = Blocked {
        host: "registry.npmjs.org".into(),
        port: 443,
        reason: BlockReason::NotAllowed,
        count: 3,
    };
    let shown = notes(&blocked_rows(&[blocked], 2, &options), &options);
    assert_eq!(
        readable(&shown),
        "  \\e[2mnetwork: blocked \\e[0m\\e[33mregistry.npmjs.org:443\\e[0m\\e[2m (not on the allow list) · 3 times\\e[0m\n  \\e[2mnetwork: and 2 more refused\\e[0m\n"
    );
}

/// Replaces `a_note_of_one_long_url_is_one_row`: a note under a call is a row of work,
/// cut at the room of the lane (D22); off a terminal it stays whole (D18).
#[test]
fn a_note_of_one_long_url_is_cut_at_the_room_of_the_lane() {
    let url = format!("https://registry.example.com/{}", "a".repeat(40));
    let options = RenderOptions::new(30).with_colour(ColourMode::None);
    let shown = notes(&[note(url.clone())], &options).replace("\x1b[2m", "").replace("\x1b[0m", "");
    assert_eq!(shown, "  https://registry.example.c\u{2026}\n");
    let piped = options.with_terminal(false);
    assert_eq!(notes(&[note(url.clone())], &piped), format!("  {url}\n"));
}
