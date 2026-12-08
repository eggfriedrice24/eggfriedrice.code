use std::time::{Duration, Instant};

use efr_protocol::{Seq, TurnId};
use efr_render::RenderOptions;
use efr_test_support::bench::Report;
use pretty_assertions::assert_eq;

use efr_render::Glyphs;

use super::{FOLD_HINT, FOLD_OPEN_HINT, Input, MAX_ROWS, first_line, hint, user_message};
use crate::keys::Key;
use crate::live::Cursor;
use crate::testing::readable;

fn plain() -> RenderOptions {
    RenderOptions::new(60).with_terminal(false)
}

fn turn(n: u8) -> TurnId {
    format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
}

fn typed(text: &str) -> Input {
    let mut input = Input::default();
    for byte in text.bytes() {
        input.line.key(Key::Byte(byte));
    }
    input
}

/// The key of Ctrl+O while the calls fold and the view is closed.
const ALL: Option<&str> = Some(FOLD_HINT);

/// The whole hint, with room for every key.
fn whole(background: bool, fold: Option<&str>) -> String {
    hint(background, fold, usize::MAX, &plain())
}

#[test]
fn the_hint_names_ctrl_b_only_while_a_call_can_move_and_the_row_is_empty() {
    let mut input = Input { background: true, ..Input::default() };
    let tail = input.row(&plain(), 80, ALL);
    assert_eq!(tail.text, format!("\u{203a}   {}\n", whole(true, ALL)));
    assert!(tail.text.starts_with("\u{203a}   ctrl+b background \u{b7} enter"), "{}", tail.text);
    input.background = false;
    assert_eq!(input.row(&plain(), 60, ALL).text, format!("\u{203a}   {}\n", whole(false, ALL)));
    // With text in the row, no hint shows, but Ctrl+B still moves the call.
    let mut typed = typed("a");
    typed.background = true;
    assert_eq!(typed.row(&plain(), 60, ALL).text, "\u{203a} a\n");
}

#[test]
fn an_empty_row_shows_the_hint_and_waits_after_the_mark() {
    let tail = Input::default().row(&plain(), 60, ALL);
    // The cursor waits on a blank cell and the hint starts one column after it, so a
    // block cursor covers no letter of the hint. Typed text starts at the cursor.
    assert_eq!(tail.text, format!("\u{203a}   {}\n", whole(false, ALL)));
    assert_eq!(tail.cursor, Some(Cursor { line: 0, column: 2 }));
    assert_eq!(tail.text.chars().nth(2), Some(' '), "the cell under the cursor is blank");
    assert_eq!(typed("a").row(&plain(), 60, ALL).text, "\u{203a} a\n");
    // In colour, the mark is in the accent role and the hint muted.
    let painted = Input::default().row(&RenderOptions::new(60), 60, ALL);
    let hint = whole(false, ALL);
    assert_eq!(readable(&painted.text), format!("\\e[33m\u{203a}\\e[0m   \\e[2m{hint}\\e[0m\n"));
}

#[test]
fn the_hint_names_ctrl_o_only_while_the_calls_fold() {
    let folded = "enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all";
    assert_eq!(whole(false, ALL), folded);
    // NOTE: `render.calls = "full"` folds nothing, so Ctrl+O has nothing to show.
    let full = "enter steer \u{b7} tab queue \u{b7} esc interrupt";
    assert_eq!(whole(false, None), full);
    assert_eq!(whole(true, None), format!("ctrl+b background \u{b7} {full}"));
    assert_eq!(Input::default().row(&plain(), 80, None).text, format!("\u{203a}   {full}\n"));
}

/// While Ctrl+O shows the calls in full, the key says `ctrl+o less`, in the same place
/// and with the same drop order as `ctrl+o all`.
#[test]
fn the_hint_says_less_while_the_calls_show_in_full() {
    let open = Some(FOLD_OPEN_HINT);
    assert_eq!(
        whole(false, open),
        "enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o less"
    );
    let row = |cols: u16| {
        let input = Input { background: true, ..Input::default() };
        input.row(&plain(), cols, open).text
    };
    assert_eq!(row(60), "\u{203a}   ctrl+b background \u{b7} esc interrupt \u{b7} ctrl+o less\n");
    assert_eq!(row(50), "\u{203a}   ctrl+b background \u{b7} ctrl+o less\n");
    assert_eq!(row(30), "\u{203a}   ctrl+o less\n");
    let ascii = plain().with_glyphs(&Glyphs::ASCII);
    assert_eq!(hint(false, open, 41, &ascii), "enter steer - esc interrupt - ctrl+o less");
    assert_eq!(hint(false, open, 40, &ascii), "esc interrupt - ctrl+o less");
}

/// r016 D43: a row too narrow for the whole hint drops Tab, then Enter, then Esc, then
/// Ctrl+B, and keeps `ctrl+o all` longest. The keys that stay keep their order.
#[test]
fn a_narrow_row_drops_the_keys_of_less_value_and_keeps_ctrl_o() {
    let row = |background: bool, cols: u16| {
        let input = Input { background, ..Input::default() };
        input.row(&plain(), cols, ALL).text.trim_end().to_owned()
    };
    let rows = [
        (
            true,
            100,
            "ctrl+b background \u{b7} enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all",
        ),
        (
            true,
            77,
            "ctrl+b background \u{b7} enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all",
        ),
        (true, 76, "ctrl+b background \u{b7} enter steer \u{b7} esc interrupt \u{b7} ctrl+o all"),
        (true, 64, "ctrl+b background \u{b7} esc interrupt \u{b7} ctrl+o all"),
        (true, 60, "ctrl+b background \u{b7} esc interrupt \u{b7} ctrl+o all"),
        (true, 50, "ctrl+b background \u{b7} ctrl+o all"),
        (true, 34, "ctrl+o all"),
        (false, 60, "enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all"),
        (false, 56, "enter steer \u{b7} esc interrupt \u{b7} ctrl+o all"),
        (false, 44, "esc interrupt \u{b7} ctrl+o all"),
        (false, 30, "ctrl+o all"),
        (false, 15, "ctrl+o all"),
    ];
    for (background, cols, hint) in rows {
        assert_eq!(row(background, cols), format!("\u{203a}   {hint}"), "{cols} columns");
    }
    // A row too narrow for the last key cuts it.
    assert_eq!(row(false, 14), "\u{203a}   ctrl+o a\u{2026}");
    // In the full form, Ctrl+B stays longest.
    let full = Input { background: true, ..Input::default() };
    assert_eq!(
        full.row(&plain(), 40, None).text,
        "\u{203a}   ctrl+b background \u{b7} esc interrupt\n"
    );
    assert_eq!(full.row(&plain(), 30, None).text, "\u{203a}   ctrl+b background\n");
}

#[test]
fn the_hint_fits_a_narrow_screen() {
    let tail = Input::default().row(&plain(), 20, ALL);
    assert_eq!(tail.text, "\u{203a}   ctrl+o all\n");
}

#[test]
fn a_long_text_goes_on_in_the_next_rows_under_the_mark() {
    let tail = typed("a prompt that is too long for one row of this screen").row(&plain(), 20, ALL);
    assert_eq!(
        tail.text,
        "\u{203a} a prompt that is \n  too long for one \n  row of this scree\n  n\n"
    );
    assert_eq!(tail.cursor, Some(Cursor { line: 3, column: 3 }));
}

#[test]
fn at_most_five_rows_show_and_the_cursor_row_is_one_of_them() {
    let text = (1..=8).map(|n| format!("line {n}")).collect::<Vec<_>>().join("\n");
    let mut input = typed(&text);
    let tail = input.row(&plain(), 40, ALL);
    assert_eq!(tail.text.lines().count(), MAX_ROWS);
    assert_eq!(tail.text.lines().next(), Some("  line 4"), "the rows up to the cursor show");
    assert_eq!(tail.cursor, Some(Cursor { line: 4, column: 8 }));
    // To the start of the first line: Ctrl+A, then Left over the newline before it.
    for _ in 0..7 {
        input.line.key(Key::Byte(0x01));
        for byte in b"\x1b[D" {
            input.line.key(Key::Byte(*byte));
        }
    }
    input.line.key(Key::Byte(0x01));
    let tail = input.row(&plain(), 40, ALL);
    assert_eq!(tail.text.lines().next(), Some("\u{203a} line 1"));
    assert_eq!(tail.cursor, Some(Cursor { line: 0, column: 2 }));
}

#[test]
fn unread_steers_and_queued_prompts_wait_above_the_status_row() {
    let mut input = Input::default();
    assert_eq!(input.pending(&plain(), 40), "");
    input.steered(Seq::new(20), "use the release build\nand log it".to_owned());
    input.queued(turn(1), "then update the changelog".to_owned(), false);
    input.queued(turn(2), "and the docs".to_owned(), true);
    input.queued(turn(2), "the same turn twice".to_owned(), false);
    assert_eq!(
        input.pending(&plain(), 80),
        "\u{21b3} steer  use the release build \u{2026} \u{b7} not read yet\n\
         \u{21b3} queued  then update the changelog\n\
         \u{21b3} queued  and the docs \u{b7} too late to steer, waits in the queue\n"
    );
    assert_eq!(input.queued_turns(), [turn(1), turn(2)]);
    assert_eq!(input.newest(), Some(turn(2)));
    // Cut to the width.
    let narrow = input.pending(&plain(), 20);
    assert!(narrow.lines().all(|line| line.chars().count() <= 20), "{narrow}");
}

#[test]
fn a_delivered_steer_leaves_the_list_and_a_resent_one_runs_first() {
    let mut input = Input::default();
    input.steered(Seq::new(20), "one".to_owned());
    input.steered(Seq::new(22), "two".to_owned());
    input.steered(Seq::new(24), "three".to_owned());
    input.queued(turn(1), "queued".to_owned(), false);
    assert_eq!(input.delivered(&[Seq::new(22), Seq::new(99)]), ["two"]);
    assert!(input.is_steer(Seq::new(20)) && !input.is_steer(Seq::new(22)));
    assert!(input.resent(turn(2), &[Seq::new(20), Seq::new(24)]));
    assert!(!input.resent(turn(3), &[Seq::new(20)]), "nothing left to resend");
    assert_eq!(input.unread(), []);
    assert_eq!(input.queued_turns(), [turn(2), turn(1)]);
    let next = input.next().unwrap();
    assert_eq!((next.turn, next.text.as_str()), (turn(2), "one\nthree"));
}

#[test]
fn the_followed_prompt_shows_as_queued_until_it_starts() {
    let input = Input { prompt: Some("from the row".to_owned()), ..Input::default() };
    assert_eq!(input.pending(&plain(), 40), "\u{21b3} queued  from the row\n");
}

#[test]
fn the_first_line_is_safe_to_print() {
    let glyphs = &Glyphs::UNICODE;
    assert_eq!(first_line("\n  first \x1b[2J\nsecond", glyphs), "first \u{241b}[2J \u{2026}");
    assert_eq!(first_line("", glyphs), "");
    assert_eq!(first_line("one\ntwo", &Glyphs::ASCII), "one ...");
}

#[test]
fn a_steer_reads_back_as_the_users_message() {
    assert_eq!(
        user_message("check the logs\nfirst\n", &plain()),
        "\u{203a} check the logs\n  first\n"
    );
    let painted = user_message("x", &RenderOptions::new(40));
    assert_eq!(readable(&painted), "\\e[33m\u{203a}\\e[0m \\e[1mx\\e[0m\n");
    let ascii = user_message("x", &plain().with_glyphs(&Glyphs::ASCII));
    assert_eq!(ascii, "> x\n");
}

#[test]
fn more_than_three_waiting_rows_end_in_a_count() {
    let mut input = Input::default();
    input.steered(Seq::new(20), "one".to_owned());
    for n in 1..=4 {
        input.queued(turn(n), format!("queued {n}"), false);
    }
    assert_eq!(
        input.pending(&plain(), 80),
        "\u{21b3} steer  one \u{b7} not read yet\n\
         \u{21b3} queued  queued 1\n\
         \u{21b3} queued  queued 2\n\
         \u{21b3} 2 more queued\n"
    );
}

#[test]
#[ignore = "bench: run by just bench-perf"]
fn bench_perf_input_row() {
    const DRAWS: usize = 600;
    let limit = Duration::from_secs(10);
    let options = RenderOptions::new(80);
    let mut report = Report::new("bench_perf_input_row");
    let mut points = Vec::new();
    for kb in [1_u64, 20, 256] {
        // A paste of one long line, the cursor at its end.
        let unit = "cargo test -p efr-cli -- --nocapture ";
        let text =
            unit.repeat(kb as usize * 1024 / unit.len() + 1)[..kb as usize * 1024].to_owned();
        let mut input = Input { shown: true, ..Input::default() };
        input.line.append(&text);
        assert_eq!(input.line.text().len(), text.len());
        let mut draws = Vec::with_capacity(DRAWS);
        let start = Instant::now();
        for _ in 0..DRAWS {
            let draw = Instant::now();
            let tail = input.row(&options, 80, ALL);
            draws.push(draw.elapsed());
            assert_eq!(tail.text.lines().count(), MAX_ROWS);
            if start.elapsed() > limit {
                break;
            }
        }
        let total = start.elapsed();
        report.time(&format!("{kb} KB: per draw"), &draws);
        report.time(&format!("{kb} KB: {} draws total", draws.len()), &[total]);
        if draws.len() < DRAWS {
            report.count("stopped_at_kb", kb);
            break;
        }
        points.push((kb, total));
    }
    report.slope("total slope over bytes", &points);
    report.finish();
}

mod design;
