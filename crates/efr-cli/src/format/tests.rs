use std::path::Path;
use std::time::{Duration, Instant};

use efr_protocol::Usage;
use efr_render::{Colour, ColourMode, Glyphs, Palette, RenderOptions, Role, WidthMethod};
use efr_test_support::bench::{self, Report};
use efr_test_support::design::Frame;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use proptest::prelude::{prop, proptest};
use serde_json::json;

use super::{
    Block, COMMAND, DETAIL, LANE, Piece, Spacing, Tone, Wrapped, ago, approval_heading,
    approval_summary, call_text, code_block, cut, cut_middle, cut_middle_words, cut_path_middle,
    cut_pieces, cut_pieces_at_words, cut_words, files, grouped, lane_rows, lines, local_time,
    markdown_words, one_line, paint, path_cut, row_room, run_heading, size, tilde_in, tokens, took,
    tool_result, until, usage_line, wrap_command, wrap_spans, wrap_words,
};
use crate::testing::{FAILED_UNITS, FROM_SRC, now};

/// The mark of more text in a UTF-8 locale.
const MORE: &str = Glyphs::UNICODE.more;

fn before(seconds: i64) -> Timestamp {
    now() - SignedDuration::from_secs(seconds)
}

fn after(seconds: i64) -> Timestamp {
    now() + SignedDuration::from_secs(seconds)
}

#[test]
fn one_line_flattens_and_shows_control_characters() {
    assert_eq!(one_line("a\nb\tc\rd"), "a b c d");
    assert_eq!(one_line("x\u{1b}[2Jy"), "x\u{241b}[2Jy");
    assert_eq!(one_line("bell\u{7}del\u{7f}c1\u{9b}"), "bell\u{2407}del\u{2421}c1\u{fffd}");
}

#[test]
fn lines_keep_newlines_but_not_escapes() {
    assert_eq!(lines("plain\ntext"), "plain\ntext");
    assert_eq!(lines("a\u{1b}]0;title\u{7}\nb\tc"), "a\u{241b}]0;title\u{2407}\nb c");
}

#[test]
fn paint_styles_only_on_a_terminal() {
    let terminal = RenderOptions::new(80);
    assert_eq!(paint("note", Tone::Dim, &terminal), "\x1b[2mnote\x1b[0m");
    assert_eq!(paint("you", Tone::Bold, &terminal), "\x1b[1myou\x1b[0m");
    assert_eq!(paint("wait", Tone::Attention, &terminal), "\x1b[33mwait\x1b[0m");
    let no_colour = RenderOptions::new(80).with_colour(ColourMode::None);
    assert_eq!(paint("wait", Tone::Attention, &no_colour), "\x1b[1mwait\x1b[0m");
    let pipe = RenderOptions::new(80).with_terminal(false);
    assert_eq!(paint("note", Tone::Dim, &pipe), "note");
    assert_eq!(paint("fact", Tone::Plain, &terminal), "fact");
    assert_eq!(paint("exit 2", Tone::Failure, &terminal), "\x1b[31mexit 2\x1b[0m");
    assert_eq!(paint("exit 2", Tone::Failure, &no_colour), "\x1b[1mexit 2\x1b[0m");
}

#[test]
fn the_tones_of_the_legend_add_their_attributes_to_the_role() {
    let terminal = RenderOptions::new(80);
    assert_eq!(paint("app", Tone::Text, &terminal), "app");
    assert_eq!(paint("title", Tone::TextBold, &terminal), "\x1b[1mtitle\x1b[0m");
    assert_eq!(paint("words", Tone::TextItalic, &terminal), "\x1b[3mwords\x1b[0m");
    assert_eq!(paint("\u{2717}", Tone::FailureBold, &terminal), "\x1b[1;31m\u{2717}\x1b[0m");
    assert_eq!(paint("allow", Tone::AttentionBold, &terminal), "\x1b[1;33mallow\x1b[0m");
    assert_eq!(paint(" ? ", Tone::Badge, &terminal), "\x1b[1;7;33m ? \x1b[0m");
    // Without colour the attributes stay, and the badge is a bold `?`.
    let none = RenderOptions::new(80).with_colour(ColourMode::None);
    assert_eq!(paint(" ? ", Tone::Badge, &none), "\x1b[1m ? \x1b[0m");
    assert_eq!(paint("words", Tone::TextItalic, &none), "\x1b[3mwords\x1b[0m");
    assert_eq!(paint("app", Tone::Text, &none), "app");
    // The text role takes the palette's colour; plain and bold do not.
    let text = Palette::new().with(Role::Text, Colour::Rgb(0xd8, 0xd3, 0xc3));
    let truecolor = RenderOptions::new(80).with_colour(ColourMode::TrueColor).with_palette(text);
    assert_eq!(paint("note", Tone::Text, &truecolor), "\x1b[38;2;216;211;195mnote\x1b[0m");
    assert_eq!(paint("you", Tone::Bold, &truecolor), "\x1b[1myou\x1b[0m");
    assert_eq!(paint("fact", Tone::Plain, &truecolor), "fact");
}

#[test]
fn tones_take_the_colours_of_their_roles_from_the_palette() {
    let palette = Palette::new()
        .with(Role::Warning, Colour::Rgb(0xf2, 0xc1, 0x4e))
        .with(Role::Muted, Colour::Palette(8));
    let truecolor =
        RenderOptions::new(80).with_colour(ColourMode::TrueColor).with_palette(palette.clone());
    assert_eq!(paint("wait", Tone::Attention, &truecolor), "\x1b[38;2;242;193;78mwait\x1b[0m");
    // A muted role with its own colour is not dim.
    assert_eq!(paint("note", Tone::Dim, &truecolor), "\x1b[90mnote\x1b[0m");
    // In 16 colours a hex colour takes the nearest slot; without colour, plain bold.
    let sixteen = RenderOptions::new(80).with_palette(palette.clone());
    assert_eq!(paint("wait", Tone::Attention, &sixteen), "\x1b[33mwait\x1b[0m");
    let none = RenderOptions::new(80).with_colour(ColourMode::None).with_palette(palette);
    assert_eq!(paint("wait", Tone::Attention, &none), "\x1b[1mwait\x1b[0m");
    assert_eq!(paint("note", Tone::Dim, &none), "\x1b[2mnote\x1b[0m");
}

#[test]
fn a_cut_counts_widths_as_the_terminal_does() {
    // A family emoji: three wide code points joined, one wide cluster in Ghostty.
    let family = "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{1f467}";
    let text = format!("{family} ok");
    assert_eq!(cut(&text, 5, MORE, WidthMethod::Grapheme), text);
    assert_eq!(
        cut(&text, 5, MORE, WidthMethod::CodePoint),
        "\u{1f468}\u{200d}\u{1f469}\u{200d}\u{2026}"
    );
    // A cluster is never cut in two.
    assert_eq!(
        cut(&format!("{family}{family}"), 3, MORE, WidthMethod::Grapheme),
        format!("{family}\u{2026}")
    );
}

#[test]
fn blocks_are_separated_by_blank_lines_and_notes_stay_together() {
    let mut spacing = Spacing::default();
    let separators = [
        spacing.before(Block::Prompt),
        spacing.before(Block::Message),
        spacing.before(Block::Note),
        spacing.before(Block::Note),
        spacing.before(Block::Question),
        spacing.before(Block::Settled),
        spacing.before(Block::Call),
        spacing.before(Block::Call),
        spacing.before(Block::Question),
        spacing.before(Block::Answer),
        spacing.before(Block::Call),
        spacing.before(Block::Message),
    ];
    // An answer follows its question, and the call it settled follows the answer.
    assert_eq!(separators, ["", "\n", "\n", "", "\n", "", "", "\n", "\n", "", "\n", "\n"]);
}

/// The spacing of the design, as BeforeAfter 4 and the notes of the Calls and Endings
/// boards give it: rows stick together, prose stands apart, a steer has a blank line
/// above and below, the end lines stick together after one blank line, and nothing
/// stands between the prompt line and what follows it.
#[test]
fn the_rows_of_the_design_stick_together_and_prose_stands_apart() {
    let mut spacing = Spacing::default();
    let kinds = [
        Block::Prompt,
        Block::Row,
        Block::Row,
        Block::Message,
        Block::Row,
        Block::Row,
        Block::Steer,
        Block::Row,
        Block::Message,
        Block::End,
        Block::End,
    ];
    let separators: Vec<&str> = kinds.into_iter().map(|kind| spacing.before(kind)).collect();
    assert_eq!(separators, ["", "", "", "\n", "\n", "", "\n", "\n", "\n", "\n", ""]);
    // The end lines stand one blank line after a row too, and nothing after a prompt.
    let mut spacing = Spacing::default();
    assert_eq!(
        [Block::Row, Block::End, Block::End].map(|kind| spacing.before(kind)),
        ["", "\n", ""]
    );
    let mut spacing = Spacing::default();
    assert_eq!([Block::Prompt, Block::Row].map(|kind| spacing.before(kind)), ["", ""]);
    // Today's notes and calls are rows next to a row of the design.
    let mut spacing = Spacing::default();
    let mixed = [Block::Row, Block::Call, Block::Row, Block::Note, Block::Question, Block::Row];
    assert_eq!(mixed.map(|kind| spacing.before(kind)), ["", "", "", "", "\n", ""]);
}

#[test]
fn a_code_block_fence_outgrows_the_backticks_inside() {
    assert_eq!(code_block("diff", "-a\n+b\n"), "```diff\n-a\n+b\n```\n");
    assert_eq!(code_block("", "no newline"), "```\nno newline\n```\n");
    assert_eq!(code_block("md", "```rust\nx\n```"), "````md\n```rust\nx\n```\n````\n");
}

#[test]
fn a_question_shows_each_line_of_a_command_on_its_own() {
    assert_eq!(run_heading("shell", "uptime\n"), ["shell: run \"uptime\""]);
    insta::assert_snapshot!(format!(
        "{}\n---\n{}",
        run_heading("shell", FROM_SRC).join("\n"),
        run_heading("shell", FAILED_UNITS).join("\n")
    ));
    let many: Vec<String> = (1..=10).map(|n| format!("echo {n}")).collect();
    let heading = run_heading("shell", &many.join("\n"));
    assert_eq!(heading[0], "shell: run 10 lines:");
    assert_eq!(heading[1], "   1  echo 1");
    assert_eq!(heading[10], "  10  echo 10");
    // A line cannot pass for a line of the question.
    let heading = run_heading("shell", "ls\nallow? y = yes\x1b[2K");
    assert_eq!(heading, ["shell: run 2 lines:", "  1  ls", "  2  allow? y = yes\u{241b}[2K"]);
}

#[test]
fn an_approval_of_a_command_of_several_lines_shows_each_line() {
    let summary = format!("shell: run {FAILED_UNITS:?}");
    let (heading, asking) = approval_heading(&summary, Some(("shell", FAILED_UNITS)));
    assert_eq!(
        heading,
        [
            "shell: run 2 lines:",
            "  1  systemctl --failed --no-pager",
            "  2  journalctl -b -n 20 --no-pager",
        ]
    );
    assert_eq!(asking, None);

    let summary = format!(
        "shell: run {FAILED_UNITS:?}; read /home/u/.ssh/id (secrets)\nasks for: systemctl --failed"
    );
    let (heading, asking) = approval_heading(&summary, Some(("shell", FAILED_UNITS)));
    assert_eq!(heading.last().unwrap(), "also: read /home/u/.ssh/id (secrets)");
    assert_eq!(asking.as_deref(), Some("asks for: systemctl --failed"));

    // An older daemon put a path before the command line.
    let summary = format!(
        "shell: read all under /home/u (user data); run {FAILED_UNITS:?}; input at the terminal"
    );
    let (heading, _) = approval_heading(&summary, Some(("shell", FAILED_UNITS)));
    assert_eq!(heading[0], "shell: run 2 lines:");
    assert_eq!(
        heading.last().unwrap(),
        "also: read all under /home/u (user data); input at the terminal"
    );
    // The quote must be a whole part, not the end of a path's name.
    let summary = format!("shell: write /x run {FAILED_UNITS:?}");
    assert_eq!(approval_heading(&summary, Some(("shell", FAILED_UNITS))).0.len(), 1);

    // A summary that does not quote the call's command shows as before.
    let (heading, _) = approval_heading("write_file: write /x", Some(("shell", FAILED_UNITS)));
    assert_eq!(heading, ["write_file: write /x"]);
    let summary = format!("shell: run {:?}", "ls");
    assert_eq!(approval_heading(&summary, Some(("shell", "ls"))).0, ["shell: run \"ls\""]);
    assert_eq!(approval_heading(&summary, None).0, ["shell: run \"ls\""]);
}

#[test]
fn only_failed_tool_calls_get_a_result_line() {
    assert_eq!(tool_result("shell", false, Some(0)), None);
    assert_eq!(tool_result("shell", false, None), None);
    assert_eq!(tool_result("shell", true, Some(2)).as_deref(), Some("shell exited with 2"));
    assert_eq!(tool_result("shell", false, Some(1)).as_deref(), Some("shell exited with 1"));
    assert_eq!(tool_result("write_file", true, None).as_deref(), Some("write_file failed"));
}

#[test]
fn ages_use_their_two_largest_units() {
    assert_eq!(ago(now(), now()), "just now");
    assert_eq!(ago(before(45), now()), "45s ago");
    assert_eq!(ago(before(5 * 60 + 3), now()), "5m 3s ago");
    assert_eq!(ago(before(2 * 3_600 + 5 * 60), now()), "2h 5m ago");
    assert_eq!(ago(before(3 * 86_400 + 4 * 3_600), now()), "3d 4h ago");
    // A clock that runs behind the daemon's must not print a negative age.
    assert_eq!(ago(now() + SignedDuration::from_secs(10), now()), "just now");
}

#[test]
fn a_future_time_counts_down_and_a_past_one_up() {
    assert_eq!(until(after(52 * 60), now()), "in 52m 0s");
    assert_eq!(until(before(90), now()), "1m 30s ago");
}

#[test]
fn a_local_time_reads_to_the_second() {
    assert_eq!(local_time(now(), &TimeZone::UTC), "2026-10-04 12:00:00 UTC");
    let berlin = TimeZone::posix("CET-1CEST,M3.5.0,M10.5.0/3").unwrap();
    assert_eq!(local_time(now(), &berlin), "2026-10-04 14:00:00 CEST");
}

#[test]
fn an_approval_summary_splits_off_the_parts_that_ask() {
    assert_eq!(
        approval_summary("shell: run \"uptime; hostnamectl\"\nasks for: hostnamectl"),
        ("shell: run \"uptime; hostnamectl\"".to_owned(), Some("asks for: hostnamectl".to_owned()))
    );
    assert_eq!(approval_summary("write /etc/hosts"), ("write /etc/hosts".to_owned(), None));
}

#[test]
fn an_approval_summary_keeps_a_line_that_is_not_a_list_of_names() {
    for summary in
        ["write /a\nasks for: x (user data)", "run x\nasks for: \u{1b}[31mx", "x\nasks for: "]
    {
        let (first, asking) = approval_summary(summary);
        assert_eq!(asking, None, "{summary:?}");
        assert_eq!(first, one_line(summary));
    }
}

#[test]
fn format_characters_show_as_a_stand_in_in_every_line() {
    let line = "ls \u{202e}gpj.exe\u{202c} \u{2067}x\u{2069}\u{200d}\u{feff}";
    for shown in [
        one_line(line),
        lines(&format!("{line}\nnext")).into_owned(),
        call_text("shell", &json!({ "command": line })).lines.join("\n"),
        run_heading("shell", &format!("{line}\nls")).join("\n"),
        approval_summary(&format!("shell: write /home/u/{line}")).0,
    ] {
        assert!(
            !shown.chars().any(|c| matches!(
                c,
                '\u{202c}' | '\u{202e}' | '\u{2067}' | '\u{2069}' | '\u{200d}' | '\u{feff}'
            )),
            "{shown:?}"
        );
        assert!(shown.contains("\u{fffd}gpj.exe\u{fffd}"), "{shown:?}");
    }
    // Text without one stays as it is.
    assert!(matches!(lines("plain\ntext"), std::borrow::Cow::Borrowed(_)));
    assert_eq!(one_line("naïve 日本 \u{1f600}"), "naïve 日本 \u{1f600}");
}

#[test]
fn a_turn_under_ten_seconds_shows_tenths() {
    assert_eq!(took(Duration::from_millis(420)), "0.4s");
    assert_eq!(took(Duration::from_millis(9_990)), "9.9s");
    assert_eq!(took(Duration::from_secs(42)), "42s");
    assert_eq!(took(Duration::from_secs(66)), "1m 06s");
}

#[test]
fn token_counts_are_short_and_never_round_up() {
    let cases = [
        (0, "0"),
        (999, "999"),
        (1_000, "1.0k"),
        (1_234, "1.2k"),
        (18_250, "18.2k"),
        (99_999, "99.9k"),
        (120_000, "120k"),
        (999_999, "999k"),
        (1_200_000, "1.2M"),
    ];
    for (count, shown) in cases {
        assert_eq!(tokens(count), shown, "{count}");
    }
}

/// D21 of plan r017 slice 2 (LN7-Calls 5): a count of files groups its thousands with a
/// space, `deleted 1 812 files`.
#[test]
fn a_count_of_files_groups_its_thousands() {
    let cases =
        [(0, "0"), (7, "7"), (212, "212"), (999, "999"), (1_812, "1 812"), (20_000, "20 000")];
    for (count, shown) in cases {
        assert_eq!(grouped(count), shown, "{count}");
    }
    assert_eq!(grouped(1_234_567), "1 234 567");
    assert_eq!(files(1), "1 file");
    assert_eq!(files(2), "2 files");
    assert_eq!(files(1_812), "1 812 files");
}

#[test]
fn sizes_count_in_thousands() {
    assert_eq!(size(0), "0 B");
    assert_eq!(size(999), "999 B");
    assert_eq!(size(3_250), "3.2 KB");
    assert_eq!(size(1_450_000), "1.4 MB");
    assert_eq!(size(2_180_000_000), "2.1 GB");
}

#[test]
fn usage_line_holds_numbers_only() {
    let usage = Usage {
        cached_input_tokens: 16_600,
        cache_write_tokens: 1_200,
        cache_write_1h_tokens: 1_200,
        reasoning_tokens: 400,
        context_tokens: 19_300,
        ..Usage::new(18_200, 1_100)
    };
    assert_eq!(usage_line(&usage), "18.2k in, 1.1k out, cache 91%, wrote 1.2k (1h)");

    let five_minutes = Usage { cache_write_1h_tokens: 0, ..usage };
    assert_eq!(usage_line(&five_minutes), "18.2k in, 1.1k out, cache 91%, wrote 1.2k");
    let both = Usage { cache_write_1h_tokens: 800, ..usage };
    assert_eq!(usage_line(&both), "18.2k in, 1.1k out, cache 91%, wrote 1.2k (800 1h)");

    // Below the cache's minimum the share says nothing; an answer with no cache use
    // has only its two counts.
    assert_eq!(usage_line(&Usage::new(1_500, 20)), "1.5k in, 20 out");
    let line = usage_line(&usage);
    assert!(
        line.chars().all(|c| c.is_ascii_digit() || " .,%()kMinoutcachewr1h".contains(c)),
        "{line}"
    );
}

/// A command line of `bytes` bytes: words of options and paths between spaces, or one
/// word without a space, as a long base64 argument is.
fn long_command(bytes: usize, spaces: bool) -> String {
    let unit = if spaces { "--flag=src/x.rs " } else { "QWxhZGRpbjpvcGVu" };
    unit.repeat(bytes / unit.len() + 1)[..bytes].to_owned()
}

#[test]
#[ignore = "bench: run by just bench-perf"]
fn bench_perf_wrap_command() {
    let mut report = Report::new("bench_perf_wrap_command");
    let mut slopes = Vec::new();
    for method in [WidthMethod::CodePoint, WidthMethod::Grapheme] {
        for spaces in [true, false] {
            let kind = format!(
                "{} {}",
                if method == WidthMethod::Grapheme { "grapheme" } else { "code point" },
                if spaces { "spaces" } else { "no spaces" }
            );
            let mut points = Vec::new();
            for kb in [1_u64, 10, 100] {
                let line = long_command(kb as usize * 1024, spaces);
                let start = Instant::now();
                let rows = wrap_command(&line, 80, 4, method);
                let first = start.elapsed();
                let joined: String = rows.iter().map(|row| row.text.as_str()).collect();
                assert_eq!(joined, line);
                let runs = if first > Duration::from_millis(500) { 0 } else { 4 };
                let mut samples = vec![first];
                samples.extend(bench::run(0, runs, || {
                    std::hint::black_box(wrap_command(&line, 80, 4, method));
                }));
                let stats = report.time(&format!("{kind} {kb} KB"), &samples);
                report.count(&format!("{kind} {kb} KB: rows"), rows.len() as u64);
                points.push((kb, stats.p50));
            }
            slopes.push((kind.clone(), report.slope(&format!("{kind} slope over bytes"), &points)));
            // The live form of a running call (r016 T9): its command in 4 rows at most.
            let live = format!("live {kind}");
            let mut points = Vec::new();
            for kb in [1_u64, 10, 100] {
                let line = format!("$ {}", long_command(kb as usize * 1024, spaces));
                let start = Instant::now();
                let wrapped = wrap_words(&line, 76, 2, 4, method);
                let first = start.elapsed();
                assert_eq!(wrapped.rows.len(), 4);
                assert!(wrapped.rest);
                let runs = if first > Duration::from_millis(500) { 0 } else { 4 };
                let mut samples = vec![first];
                samples.extend(bench::run(0, runs, || {
                    std::hint::black_box(wrap_words(&line, 76, 2, 4, method));
                }));
                let stats = report.time(&format!("{live} {kb} KB"), &samples);
                points.push((kb, stats.p50));
            }
            slopes.push((live.clone(), report.slope(&format!("{live} slope over bytes"), &points)));
        }
    }
    report.finish();
    // Budget: the cost grows with the line, not with its square (it was 1.9). The live
    // form wraps 4 rows only: its cost stays near flat (it was 0.98 with no spaces, when
    // a word counted its whole width).
    for (kind, slope) in slopes {
        let budget = if kind.starts_with("live") { 0.7 } else { 1.3 };
        assert!(slope < budget, "{kind}: slope {slope:.2} over bytes");
    }
}

#[test]
fn a_piece_wider_than_the_row_shows_once() {
    let spans = [("\u{65e5}".to_owned(), Tone::Plain), (" ok".to_owned(), Tone::Plain)];
    assert_eq!(
        wrap_spans(&spans, 1, 1, WidthMethod::CodePoint),
        [
            vec![("\u{65e5}".to_owned(), Tone::Plain)],
            vec![("o".to_owned(), Tone::Plain)],
            vec![("k".to_owned(), Tone::Plain)]
        ]
    );
}

/// The code of `wrap_command`, `wrap_spans` and `cut` before `pieces` became an
/// iterator and the width checks stopped at a full row: the reference of the property
/// tests below. `wrap_spans` has the fix of `a_piece_wider_than_the_row_shows_once`.
mod before {
    use efr_render::{WidthMethod, text_width};
    use unicode_segmentation::UnicodeSegmentation as _;

    use super::super::{CommandRow, RowEnd, Tone, WORD_MARK, WRAP_MARK, push_span, runs};

    fn pieces(text: &str, method: WidthMethod) -> Vec<&str> {
        match method {
            WidthMethod::Grapheme => text.graphemes(true).collect(),
            _ => text.split_inclusive(|_| true).collect(),
        }
    }

    pub(super) fn wrap_command(
        line: &str,
        room: usize,
        indent: usize,
        method: WidthMethod,
    ) -> Vec<CommandRow> {
        let mark = text_width(WRAP_MARK, method).max(text_width(WORD_MARK, method));
        let mut rows = Vec::new();
        let mut left = line;
        let mut indented = false;
        loop {
            let here = if indented { room.saturating_sub(indent) } else { room }.max(1);
            if text_width(left, method) <= here {
                rows.push(CommandRow { text: left.to_owned(), indented, end: RowEnd::Last });
                return rows;
            }
            let budget = here.saturating_sub(mark);
            let (mut end, mut used, mut after_space, mut word) = (0, 0, None, false);
            for piece in pieces(left, method) {
                let width = text_width(piece, method);
                if end > 0 && used + width > budget {
                    break;
                }
                end += piece.len();
                used += width;
                if piece == " " {
                    if word {
                        after_space = Some(end);
                    }
                } else {
                    word = true;
                }
            }
            let (cut, kind) = match after_space {
                Some(at) if at == end || text_width(&left[..at], method) * 2 >= here => {
                    (at, RowEnd::Space)
                }
                _ => (end, RowEnd::Word),
            };
            if cut >= left.len() {
                rows.push(CommandRow { text: left.to_owned(), indented, end: RowEnd::Last });
                return rows;
            }
            let (row, after) = left.split_at(cut);
            rows.push(CommandRow { text: row.to_owned(), indented, end: kind });
            left = after;
            indented |= kind == RowEnd::Space;
        }
    }

    pub(super) fn wrap_spans(
        spans: &[(String, Tone)],
        first: usize,
        rest: usize,
        method: WidthMethod,
    ) -> Vec<Vec<(String, Tone)>> {
        let mut rows: Vec<Vec<(String, Tone)>> = vec![Vec::new()];
        let mut used = 0;
        let mut room = first;
        for (text, tone) in spans {
            for token in runs(text) {
                let width = text_width(token, method);
                let space = token.starts_with(' ');
                if space && used == 0 && rows.len() > 1 {
                    continue;
                }
                if used + width <= room {
                    push_span(&mut rows, token, *tone);
                    used += width;
                    continue;
                }
                if used > 0 {
                    rows.push(Vec::new());
                    used = 0;
                    room = rest;
                }
                if space {
                    continue;
                }
                let mut left = token;
                while text_width(left, method) > room {
                    let mut end = 0;
                    let mut taken = 0;
                    for piece in pieces(left, method) {
                        let width = text_width(piece, method);
                        if end > 0 && taken + width > room {
                            break;
                        }
                        end += piece.len();
                        taken += width;
                    }
                    // The one change: a piece wider than the row showed twice.
                    if end == left.len() {
                        break;
                    }
                    let (row, after) = left.split_at(end);
                    push_span(&mut rows, row, *tone);
                    rows.push(Vec::new());
                    room = rest;
                    left = after;
                }
                push_span(&mut rows, left, *tone);
                used = text_width(left, method);
            }
        }
        for row in &mut rows {
            if let Some((text, _)) = row.last_mut() {
                let kept = text.trim_end_matches(' ').len();
                text.truncate(kept);
            }
            row.retain(|(text, _)| !text.is_empty());
        }
        while rows.len() > 1 && rows.last().is_some_and(Vec::is_empty) {
            rows.pop();
        }
        rows
    }

    pub(super) fn cut(text: &str, columns: usize, method: WidthMethod) -> String {
        if text_width(text, method) <= columns {
            return text.to_owned();
        }
        let mut out = String::new();
        let mut used = 0;
        for piece in pieces(text, method) {
            let w = text_width(piece, method);
            if used + w + 1 > columns {
                break;
            }
            out.push_str(piece);
            used += w;
        }
        out.push('\u{2026}');
        out
    }
}

/// Text of the kinds that make a cut hard: words and runs of spaces, wide characters,
/// combining marks, a zero width joiner in an emoji, flags, a variation selector and a
/// zero width space.
const HARD_TEXT: &str = "(a|bc|--flag=x|  | |\u{65e5}\u{672c}|e\u{301}|\u{1f468}\u{200d}\u{1f469}|\u{1f1e9}\u{1f1ea}|\u{2764}\u{fe0f}|\u{200b}){0,40}";

proptest! {
    /// The rows of a command are the ones that the code before the fix gave.
    #[test]
    fn wrap_command_keeps_the_rows_it_had(
        line in HARD_TEXT,
        room in 1_usize..24,
        indent in 0_usize..8,
        grapheme in proptest::bool::ANY,
    ) {
        let method = if grapheme { WidthMethod::Grapheme } else { WidthMethod::CodePoint };
        assert_eq!(
            wrap_command(&line, room, indent, method),
            before::wrap_command(&line, room, indent, method)
        );
    }

    /// The rows of spans and a cut text are the ones that the code before the fix gave.
    #[test]
    fn wrap_spans_and_cut_keep_what_they_gave(
        texts in prop::collection::vec(HARD_TEXT, 1..4),
        first in 0_usize..24,
        rest in 1_usize..24,
        grapheme in proptest::bool::ANY,
    ) {
        let method = if grapheme { WidthMethod::Grapheme } else { WidthMethod::CodePoint };
        let spans: Vec<(String, Tone)> = texts
            .iter()
            .enumerate()
            .map(|(at, text)| (text.clone(), if at % 2 == 0 { Tone::Plain } else { Tone::Dim }))
            .collect();
        assert_eq!(
            wrap_spans(&spans, first, rest, method),
            before::wrap_spans(&spans, first, rest, method)
        );
        for text in &texts {
            assert_eq!(cut(text, rest, MORE, method), before::cut(text, rest, method));
        }
    }
}

// --- the lanes (r016) -------------------------------------------------------------

const ASCII: &str = Glyphs::ASCII.more;

/// The row of the plain frame `name` that starts with `start`, without its spaces at
/// the end.
fn frame_row(name: &str, start: &str) -> String {
    let frame = Frame::plain(name).unwrap();
    let at = frame.row(start).unwrap();
    frame.rows[at].text.trim_end().to_owned()
}

/// The columns of `text` in a UTF-8 terminal.
fn width(text: &str) -> usize {
    efr_render::text_width(text, WidthMethod::CodePoint)
}

/// The room of a row of a lane in a window of `cols` columns.
fn room(cols: u16) -> usize {
    row_room(&RenderOptions::new(cols))
}

#[test]
fn a_row_of_a_lane_ends_before_the_last_column_and_at_most_at_99() {
    assert_eq!((room(60), room(100), room(140)), (59, 99, 99));
    assert_eq!((LANE, DETAIL, COMMAND), (2, 4, 6));
}

#[test]
fn the_words_of_markdown_keep_globs_code_and_names_with_underscores() {
    let words = markdown_words;
    assert_eq!(words("check `*.rs` and `__init__.py`"), "check *.rs and __init__.py");
    assert_eq!(words("a * b and 2*3"), "a * b and 2*3");
    assert_eq!(words("edit __init__ and src/* or *.toml"), "edit __init__ and src/* or *.toml");
    // The marks of emphasis at the limits of a word go.
    assert_eq!(words("**Note:** the *new* rule, **all of it**."), "Note: the new rule, all of it.");
    assert_eq!(words("(**bold**) and **`code`**"), "(bold) and code");
    // A code span with spaces keeps its text.
    assert_eq!(words("run `rg *foo* src` now"), "run rg *foo* src now");
    // The marks at the start of a line go.
    assert_eq!(words("## Plan\n- **first** step\n1. next"), "Plan first step next");
}

#[test]
fn a_path_is_cut_in_its_middle_only_when_that_fits() {
    let method = WidthMethod::CodePoint;
    let text = "write ~/.local/share/applications/imv.desktop";
    assert_eq!(
        path_cut(text, 36, MORE, method).as_deref(),
        Some("write ~/\u{2026}/applications/imv.desktop")
    );
    assert_eq!(
        cut_path_middle(text, 36, MORE, method),
        "write ~/\u{2026}/applications/imv.desktop"
    );
    // No cut of the path fits: no middle cut, also when a directory of the path is the
    // mark itself, and `cut_path_middle` cuts the end.
    let marked = "write ~/\u{2026}/share/applications/imv.desktop";
    assert_eq!(path_cut(marked, 12, MORE, method), None);
    assert_eq!(cut_path_middle(marked, 12, MORE, method), "write ~/\u{2026}/s\u{2026}");
    assert_eq!(path_cut("write a/b", 5, MORE, method), None);
}

#[test]
fn a_cut_in_the_middle_keeps_the_end_of_a_line_of_output() {
    let detail = " ".repeat(DETAIL);
    let line = |text: &str, more: &str| {
        format!(
            "{detail}{}",
            cut_middle(text, room(100) - DETAIL, 18, more, WidthMethod::CodePoint)
        )
    };
    let panic = "thread 'turn::tests::steer_during_last_call' panicked at \
                 crates/efr-daemon/src/turn/tests.rs:212:9:";
    let row = line(panic, MORE);
    assert_eq!(row, frame_row("long-100-note", "thread"));
    assert!(row.ends_with("panicked at crates/efr-daemon/s\u{2026}rn/tests.rs:212:9:"), "{row}");
    assert_eq!(width(&row), 99);
    // A space at the end of the start goes: no space stands before the mark.
    let result = "test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered \
                  out; finished in 0.84s";
    let row = line(result, MORE);
    assert_eq!(row, frame_row("long-100-note", "test result"));
    assert!(row.ends_with("0 filtered\u{2026} finished in 0.84s"), "{row}");
    // ASCII.
    let row = line(panic, ASCII);
    assert!(row.ends_with("panicked at crates/efr-daemon...rn/tests.rs:212:9:"), "{row}");
    assert_eq!(width(&row), 99);
    // A line that fits stays whole; no room for the end gives the cut of the start.
    assert_eq!(cut_middle("short", 10, 18, MORE, WidthMethod::CodePoint), "short");
    assert_eq!(cut_middle(panic, 12, 18, MORE, WidthMethod::CodePoint), "thread 'tur\u{2026}");
}

/// The cut in the middle at words (the title of a pick-up, LN8-Pickup): the last words
/// in at most half of the room, the first words in the rest; whole when it fits; the
/// cut of `cut_middle` when a side keeps no whole word.
#[test]
fn a_middle_cut_at_words_keeps_whole_words_on_both_sides() {
    let cut = |text: &str, room: usize, more: &str| {
        cut_middle_words(text, room, more, WidthMethod::CodePoint)
    };
    assert_eq!(cut("fix the proxy test", 18, MORE), "fix the proxy test");
    assert_eq!(cut("fix the proxy test", 16, MORE), "fix the\u{2026}test");
    assert_eq!(cut("fix the proxy test", 16, "..."), "fix the...test");
    assert_eq!(cut("fix the proxy test", 17, MORE), "fix the\u{2026}test");
    assert_eq!(cut("make the proxy test wait for the port", 22, MORE), "make the\u{2026}the port");
    // One long word: the cut of `cut_middle`.
    assert_eq!(cut("abcdefghijklmnop", 9, MORE), "abcd\u{2026}mnop");
}

/// The cut of a command (LN8-Refusals 2): 3/5 of what stays is its start, the rest its
/// end, with no space before the mark; whole when it fits.
#[test]
fn a_command_keeps_more_of_its_start_than_of_its_end() {
    let cut = |text: &str, room: usize, more: &str| {
        super::cut_command(text, room, more, WidthMethod::CodePoint)
    };
    let sudo = r#"sudo rm -rf --no-preserve-root --one-file-system "$HOME"/"#;
    assert_eq!(cut(sudo, 50, MORE), "sudo rm -rf --no-preserve-roo\u{2026}file-system \"$HOME\"/");
    assert_eq!(cut(sudo, 32, MORE), "sudo rm -rf --no-p\u{2026}stem \"$HOME\"/");
    assert_eq!(cut(sudo, 12, MORE), "sudo r\u{2026}OME\"/"); // spellchecker:disable-line
    // The space at the end of the start goes: 7 columns of the start keep 6.
    assert_eq!(cut(r#"rm -rf "$BUILD"/*"#, 13, MORE), "rm -rf\u{2026}LD\"/*");
    assert_eq!(cut(r#"rm -rf "$BUILD"/*"#, 13, ASCII), "rm -rf...D\"/*");
    assert_eq!(cut("rm -rf $DIR/", 12, MORE), "rm -rf $DIR/");
}

#[test]
fn a_cut_after_a_word_ends_the_command_row_and_the_purpose() {
    let words = |text: &str, room: usize| cut_words(text, room, MORE, WidthMethod::CodePoint);
    // The command row: `$ `, the first line cut, then the count of the commands.
    let command_row = |command: &str, count: &str, cols: u16| {
        let room = room(cols) - COMMAND - "$ ".len() - count.len();
        format!("{}$ {}{count}", " ".repeat(COMMAND), words(command, room))
    };
    let rex = "which rex; systemctl --user list-unit-files | rg -i rex; systemctl \
               list-unit-files | rg -i rex; rg -il rex ~/.config/systemd ~/.config/autostart \
               ~/.config/hypr ~/.config/sway ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null";
    assert_eq!(
        command_row(rex, "  (4 commands)", 60),
        "      $ which rex; systemctl --user\u{2026}  (4 commands)"
    );
    assert_eq!(
        command_row(rex, "  (4 commands)", 100),
        "      $ which rex; systemctl --user list-unit-files | rg -i rex; systemctl\u{2026}  (4 \
         commands)"
    );
    // The first line of the imv write, a here-document.
    let imv = "mkdir -p ~/.config/imv && cat > ~/.config/imv/config <<'EOF'";
    let row = command_row(imv, "  (here-doc, 3 lines)", 60);
    assert_eq!(row, frame_row("imv-60", "$ mkdir"));
    assert_eq!(width(&row), 59);
    assert_eq!(command_row(imv, "  (here-doc, 3 lines)", 100), frame_row("imv-100", "$ mkdir"));
    // A purpose cut at 40 columns.
    let purpose = "find out how rex is started, which units exist and what the log says";
    assert_eq!(words(purpose, 40), "find out how rex is started, which\u{2026}");
    // The first note of the talk turn at 60 (F4).
    let note = "I start with where rex could be started from: the units, the autostart files \
                and your compositor config.";
    let row = format!("{}{}", " ".repeat(LANE), words(note, room(60) - LANE));
    assert_eq!(row, frame_row("talk-60", "I start"));
    assert_eq!(width(&row), 59);
    // A first word wider than the room is cut inside, as `cut` does.
    assert_eq!(words("supercalifragilistic is long", 8), "superca\u{2026}");
    assert_eq!(cut_words("supercalifragilistic", 8, ASCII, WidthMethod::CodePoint), "super...");
    assert_eq!(words("fits whole", 10), "fits whole");
}

#[test]
fn cut_pieces_keep_the_mark_when_a_piece_fills_the_room_and_text_follows() {
    let pieces = |texts: &[&str]| -> Vec<(String, Tone)> {
        texts.iter().map(|text| ((*text).to_owned(), Tone::Dim)).collect()
    };
    let cut = |texts: &[&str], room| cut_pieces(&pieces(texts), room, MORE, WidthMethod::CodePoint);
    // The first piece fills the room: the grants after it are lost, so the mark shows.
    assert_eq!(cut(&["allowed: net", ": github.com"], 12), pieces(&["allowed: ne\u{2026}"]));
    // Only spaces follow: nothing is lost and no mark shows.
    assert_eq!(cut(&["allowed: net", "  "], 12), pieces(&["allowed: net"]));
    assert_eq!(cut(&["a", "bcdef"], 4), pieces(&["a", "bc\u{2026}"]));
    // The cut of a label ends after its last whole word (D23).
    let words = |texts: &[&str], room| {
        cut_pieces_at_words(&pieces(texts), room, MORE, WidthMethod::CodePoint)
    };
    assert_eq!(
        words(&["enable rex and check that it runs"], 28),
        pieces(&["enable rex and check that\u{2026}"])
    );
    assert_eq!(words(&["allowed: net", ": github.com"], 12), pieces(&["allowed:\u{2026}"]));
}

#[test]
fn a_word_wrap_breaks_at_spaces_and_keeps_the_column() {
    let wrap = |text: &str, room: usize| wrap_words(text, room, 0, 10, WidthMethod::CodePoint);
    let indented = |rows: &[String]| -> Vec<String> {
        rows.iter().map(|row| format!("{}{row}", " ".repeat(DETAIL))).collect()
    };
    // The panic line of `,last` at 100 breaks after `panicked at`.
    let frame = Frame::plain("last-100-note").unwrap();
    let at = frame.row("thread").unwrap();
    let want: Vec<String> =
        frame.rows[at..at + 2].iter().map(|row| row.text.trim_end().to_owned()).collect();
    let panic = "thread 'turn::tests::steer_during_last_call' panicked at \
                 crates/efr-daemon/src/turn/tests.rs:212:9:";
    let wrapped = wrap(panic, room(100) - DETAIL);
    assert_eq!(indented(&wrapped.rows), want);
    assert!(want[0].ends_with("panicked at") && !wrapped.rest);
    // The unit row of `-v` at 60: `enabled` goes to the next row, at the same column.
    let unit = frame_row("v-rex-100", "rex.service");
    let frame = Frame::plain("v-rex-60").unwrap();
    let at = frame.row("rex.service").unwrap();
    let want: Vec<String> =
        frame.rows[at..at + 2].iter().map(|row| row.text.trim_end().to_owned()).collect();
    assert_eq!(indented(&wrap(unit.trim_start(), room(60) - DETAIL).rows), want);
    assert_eq!(want[1], "    enabled");
    // A row of exactly 60 columns does not break.
    let sixty = format!("{} end", "x".repeat(56));
    assert_eq!(wrap(&sixty, 60).rows, std::slice::from_ref(&sixty));
    assert_eq!(wrap(&format!("{sixty}!"), 60).rows, ["x".repeat(56), "end!".to_owned()]);
}

#[test]
fn a_word_wrap_hangs_breaks_long_words_and_stops_at_its_limit() {
    let wrap = |text: &str, room: usize, hang: usize, limit: usize| {
        wrap_words(text, room, hang, limit, WidthMethod::CodePoint)
    };
    let rows = |rows: &[&str], rest: bool| Wrapped {
        rows: rows.iter().map(|row| (*row).to_owned()).collect(),
        rest,
    };
    // The next rows have the room less the hang; the spaces at a break go.
    assert_eq!(wrap("aaa bbb ccc ddd", 7, 2, 9), rows(&["aaa bbb", "ccc", "ddd"], false));
    // A word wider than a row breaks inside it.
    assert_eq!(wrap("abcdefghij kl", 4, 0, 9), rows(&["abcd", "efgh", "ij", "kl"], false));
    // The indent of the first row and the spaces inside a row stay.
    assert_eq!(wrap("  a    b  ", 10, 0, 9), rows(&["  a    b"], false));
    // The wrap stops at its limit and says that text is left.
    assert_eq!(wrap("one two three four", 5, 0, 2), rows(&["one", "two"], true));
    assert_eq!(wrap("one", 5, 0, 1), rows(&["one"], false));
    assert_eq!(wrap("one", 5, 0, 0), rows(&[], true));
    assert_eq!(wrap("", 5, 0, 3), rows(&[], false));
}

#[test]
fn the_rows_under_a_row_of_a_lane_take_its_indent() {
    assert_eq!(lane_rows("a\n\nb\n", LANE), "  a\n\n  b\n");
    assert_eq!(lane_rows("x", DETAIL), "    x");
}

#[test]
fn a_path_below_home_in_a_sentence_shows_with_a_tilde() {
    let home = Path::new("/home/u");
    let short = |text: &str| tilde_in(text, home);
    assert_eq!(short("/home/u/.cargo/bin/rex"), "~/.cargo/bin/rex");
    assert_eq!(short("/home/u2"), "/home/u2");
    assert_eq!(
        short("write /home/u/look-test.txt (user data)"),
        "write ~/look-test.txt (user data)"
    );
    assert_eq!(short("write /home/u (user data)"), "write ~ (user data)");
    assert_eq!(short("read '/home/u/a b' and /home/u/c"), "read '~/a b' and ~/c");
    // Another user's home, a longer name and a path inside another path stay.
    assert_eq!(short("write /home/user2/x"), "write /home/user2/x");
    assert_eq!(short("write /mnt/home/u/x"), "write /mnt/home/u/x");
    assert_eq!(short("network (github.com)"), "network (github.com)");
    // No home to shorten by.
    assert_eq!(tilde_in("write /x", Path::new("/")), "write /x");
}

/// The table of the depths: the SGR of each piece in 16 colours and without colour.
#[test]
fn each_piece_of_a_lane_has_the_look_of_the_depth_table() {
    let sixteen = RenderOptions::new(80).with_colour(ColourMode::Ansi16);
    let none = RenderOptions::new(80).with_colour(ColourMode::None);
    let sgr = |piece: Piece, options: &RenderOptions| {
        let painted = paint("x", piece.tone(), options);
        painted
            .strip_prefix("\x1b[")
            .and_then(|rest| rest.split_once('m'))
            .map_or_else(String::new, |(params, _)| params.to_owned())
    };
    let table: Vec<(Piece, String, String)> = [
        Piece::Answer,
        Piece::Work,
        Piece::Purpose,
        Piece::Done,
        Piece::Failed,
        Piece::FailedLabel,
        Piece::FailedPurpose,
        Piece::FailedExit,
        Piece::Probe,
        Piece::Warning,
        Piece::Mark,
        Piece::Text,
        Piece::Reply,
    ]
    .into_iter()
    .map(|piece| (piece, sgr(piece, &sixteen), sgr(piece, &none)))
    .collect();
    let want = |piece, ansi: &str, plain: &str| (piece, ansi.to_owned(), plain.to_owned());
    assert_eq!(
        table,
        [
            want(Piece::Answer, "33", "1"),
            want(Piece::Work, "2", "2"),
            want(Piece::Purpose, "2;3", "2;3"),
            want(Piece::Done, "32", ""),
            want(Piece::Failed, "1;31", "1"),
            want(Piece::FailedLabel, "", ""),
            want(Piece::FailedPurpose, "3", "3"),
            want(Piece::FailedExit, "31", "1"),
            want(Piece::Probe, "2", "2"),
            want(Piece::Warning, "33", "1"),
            want(Piece::Mark, "33", "1"),
            want(Piece::Text, "", ""),
            want(Piece::Reply, "1", "1"),
        ]
    );
}

/// The two tones of the Lanes build in a light terminal, whose palette gives the muted
/// role a colour of its own: the colour replaces the dim, and the italic stays.
#[test]
fn a_purpose_keeps_its_italic_in_the_palette_of_a_light_terminal() {
    let light = Palette::new().with(Role::Muted, Colour::Rgb(0x6a, 0x6f, 0x7a));
    let truecolor = RenderOptions::new(80).with_colour(ColourMode::TrueColor).with_palette(light);
    assert_eq!(paint("why", Tone::DimItalic, &truecolor), "\x1b[3;38;2;106;111;122mwhy\x1b[0m");
    assert_eq!(paint("\u{25cf}", Piece::Answer.tone(), &truecolor), "\x1b[33m\u{25cf}\x1b[0m");
}
