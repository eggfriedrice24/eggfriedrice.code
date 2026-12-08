use std::time::Duration;

use efr_protocol::{ContextUse, ErrorBody, ErrorCode, StopReason, TurnStop, Usage};
use efr_render::Glyphs;
use efr_test_support::design::{Depth, Frame, assert_rows};
use pretty_assertions::assert_eq;

use super::{
    UNDER, done_line, failed_line, failure_rows, interrupted_line, plain, resent_row, rows,
    stop_line, usage_line,
};
use crate::error::turn_failure;
use crate::format::Tone;
use crate::format::route::Pieces;
use crate::testing::design_options;

const G: &Glyphs = &Glyphs::UNICODE;

fn secs(seconds: u64) -> Option<Duration> {
    Some(Duration::from_secs(seconds))
}

fn ctx(percent: u64) -> ContextUse {
    ContextUse { tokens: percent * 1_000, limit: 100_000, window: 272_000 }
}

fn usage(input: u64, cached: u64, output: u64) -> Usage {
    let mut usage = Usage::new(input, output);
    usage.cached_input_tokens = cached;
    usage
}

fn stop(reason: StopReason) -> TurnStop {
    TurnStop { reason, empty: false }
}

/// The rows of `lines` at their indents, as the view writes them.
fn written(lines: &[(usize, Pieces)], depth: Depth, cols: u16) -> String {
    let options = design_options(depth, cols);
    lines.iter().map(|(indent, line)| rows(line, *indent, &options)).collect()
}

/// Checks rows `range` of TM-Endings `number` against `lines`, in the three depths.
fn endings(number: u32, range: std::ops::RangeInclusive<usize>, lines: &[(usize, Pieces)]) {
    let frame = Frame::load("TM-Endings", number).unwrap();
    for depth in Depth::ALL {
        assert_rows(&frame, range.clone(), &written(lines, depth, frame.cols), depth);
    }
}

/// The done row of `efr history --verbose` (the spec row "The end of a turn", LN6-Full 5
/// and 2): `✓` in `success`, `done` in `text`, then the time, the context and the
/// tokens muted after two spaces, in the lane. It replaces the done rows of TM-Endings
/// 15 to 19, TM-Web 13, TM-Legend 35, TM-BeforeAfter 3 and 4, TM-Sequence 13,
/// TM-LongTurn 3 and TM-Scope 21, which have no input tokens.
#[test]
fn a_done_turn_is_the_lanes_board() {
    let tokens = usage(88_200, 80_300, 5_100);
    let line = done_line(secs(252), Some(&tokens), Some(&ctx(46)), true, G);
    for (number, cols) in [(5, 100), (2, 60)] {
        let frame = Frame::load("LN6-Full", number).unwrap();
        let row = frame.row("\u{2713} done").unwrap();
        for depth in Depth::ALL {
            let written = written(&[(UNDER, line.clone())], depth, cols);
            assert_rows(&frame, row..=row, &written, depth);
        }
    }
}

/// TM-Endings 18, 19: the stop reason right before the outcome line, `!` and `stopped:`
/// in `warning`, the sentence in `text`, the reason muted.
#[test]
fn a_stopped_answer_is_the_endings_board() {
    endings(18, 3..=3, &[(0, stop_line(&stop(StopReason::MaxTokens), G))]);
    endings(19, 1..=1, &[(0, stop_line(&stop(StopReason::Refusal), G))]);
}

/// TM-Endings 20: `■` in `warning`, `interrupted` in `text`, then what goes again, 2
/// columns in, muted.
#[test]
fn an_interrupted_turn_is_the_endings_board() {
    endings(
        20,
        3..=4,
        &[
            (0, interrupted_line(secs(12), Some(&ctx(43)), G)),
            (UNDER, resent_row("use TurnState", G.more)),
        ],
    );
}

/// TM-Endings 21, 22: `✗ failed` in `error` bold with its time, then the reason in
/// `text` and the command that fixes it in `code`, 2 columns in; `,compact or efr new`
/// with a muted `or`.
#[test]
fn a_failed_turn_is_the_endings_board() {
    let login =
        ErrorBody::new(ErrorCode::Unauthorized, "the login of anthropic-api expired at 14:02");
    let (reason, fix) = turn_failure(&login, "anthropic-api");
    let mut lines = vec![(0, failed_line(secs(9), G))];
    lines.extend(failure_rows(&reason, fix.as_ref()).into_iter().map(|row| (UNDER, row)));
    endings(21, 1..=3, &lines);

    let full = ErrorBody::new(
        ErrorCode::Internal,
        "the context is full: compaction did not free enough room (still 240k); run ,compact \
         or start a new conversation",
    )
    .with_data(serde_json::json!({ "cause": "context_overflow" }));
    let (reason, fix) = turn_failure(&full, "anthropic-api");
    let mut lines = vec![(0, failed_line(secs(31), G))];
    lines.extend(failure_rows(&reason, fix.as_ref()).into_iter().map(|row| (UNDER, row)));
    endings(22, 1..=3, &lines);
}

/// TM-Legend 36: the fix alone on its row, 2 columns in, in `code`.
#[test]
fn the_fix_is_the_legend() {
    let body = ErrorBody::new(ErrorCode::Unauthorized, "no key");
    let (_, fix) = turn_failure(&body, "anthropic-api");
    let frame = Frame::load("TM-Legend", 36).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, .., &rows(&fix.as_ref().unwrap().pieces(), UNDER, &options), depth);
    }
}

#[test]
fn the_cost_leaves_out_what_is_not_known() {
    assert_eq!(plain(&done_line(None, None, None, true, G)), "✓ done");
    assert_eq!(plain(&done_line(secs(64), None, None, true, G)), "✓ done  1m 04s");
    assert_eq!(
        plain(&done_line(None, Some(&usage(900, 0, 1_234)), None, true, &Glyphs::ASCII)),
        "+ done  900 in - 1.2k out"
    );
    assert_eq!(plain(&interrupted_line(None, None, G)), "■ interrupted");
    assert_eq!(plain(&interrupted_line(None, None, &Glyphs::ASCII)), "# interrupted");
    assert_eq!(plain(&failed_line(None, &Glyphs::ASCII)), "x failed");
    // The tenths of a count of tokens show unless they are 0.
    let big = usage(10_000, 0, 32_050);
    assert_eq!(
        plain(&done_line(None, Some(&big), None, true, G)),
        "✓ done  10k in \u{b7} 32k out \u{b7} cache 0%"
    );
}

/// The done row of the Lanes build: the time and the context, with no tokens; `efr
/// history --verbose` shows them. The boards of TM-Endings draw the verbose form.
#[test]
fn the_done_row_shows_the_time_and_the_context_and_no_tokens() {
    let tokens = usage(18_000, 16_000, 1_100);
    let row = done_line(secs(41), Some(&tokens), Some(&ctx(9)), false, G);
    assert_eq!(plain(&row), "✓ done  41s \u{b7} ctx 9%");
    let verbose = done_line(secs(41), Some(&tokens), Some(&ctx(9)), true, G);
    assert_eq!(
        plain(&verbose),
        "✓ done  41s \u{b7} ctx 9% \u{b7} 18k in \u{b7} 1.1k out \u{b7} cache 88%"
    );
}

#[test]
fn the_cache_share_shows_from_a_large_enough_input_and_is_rounded_down() {
    let share = |input, cached| {
        let line = plain(&done_line(None, Some(&usage(input, cached, 1_100)), None, true, G));
        line.split_once("1.1k out").unwrap().1.to_owned()
    };
    assert_eq!(share(18_250, 16_700), " \u{b7} cache 91%");
    // Rounded down, never up to a full cache.
    assert_eq!(share(10_000, 9_999), " \u{b7} cache 99%");
    assert_eq!(share(10_000, 10_000), " \u{b7} cache 100%");
    // A count that says more was cached than sent stays at 100%.
    assert_eq!(share(4_000, 9_000), " \u{b7} cache 100%");
    // From 2048 tokens on; below, no cache can form.
    assert_eq!(share(super::CACHE_SHOWN_FROM, 1_024), " \u{b7} cache 50%");
    assert_eq!(share(super::CACHE_SHOWN_FROM - 1, 1_024), "");
    // A turn whose input went to the cache only as a write read nothing from it.
    let mut written = usage(18_250, 0, 1_100);
    written.cache_write_tokens = 18_000;
    assert_eq!(
        plain(&done_line(None, Some(&written), None, true, G)),
        "✓ done  18.2k in \u{b7} 1.1k out \u{b7} cache 0%"
    );
}

#[test]
fn a_stop_says_why_in_words_and_keeps_the_reason_of_the_provider() {
    let empty = TurnStop { reason: StopReason::EndTurn, empty: true };
    assert_eq!(
        plain(&stop_line(&empty, G)),
        "! stopped: the model stopped with no answer (end_turn)"
    );
    assert_eq!(
        plain(&stop_line(&stop(StopReason::ContentFilter), G)),
        "! stopped: the provider stopped the answer for its content (content_filter)"
    );
}

#[test]
fn what_goes_again_names_the_first_line_of_the_steer() {
    let row = |text: &str| plain(&resent_row(text, G.more));
    assert_eq!(row("use TurnState"), "your steer \"use TurnState\" goes again as a new prompt");
    assert_eq!(row("first\nsecond"), "your steer \"first\u{2026}\" goes again as a new prompt");
    assert_eq!(row(""), "your steer goes again as a new prompt");
    assert_eq!(resent_row("x", G.more)[0].1, Tone::Dim);
}

#[test]
fn a_long_line_is_one_row_that_the_terminal_wraps() {
    let options = design_options(Depth::NoColor, 20).with_terminal(true);
    let line = vec![("one two three four five six".to_owned(), Tone::Text)];
    assert_eq!(rows(&line, UNDER, &options), "  one two three four five six\n");
    let piped = options.clone().with_terminal(false);
    assert_eq!(rows(&line, UNDER, &piped), "  one two three four five six\n");
}

#[test]
fn the_tokens_of_history_keep_their_form() {
    let mut usage = usage(18_200, 16_562, 1_100);
    usage.cache_write_tokens = 1_200;
    usage.cache_write_1h_tokens = 1_200;
    assert_eq!(usage_line(&usage), "18.2k in, 1.1k out, cache 91%, wrote 1.2k (1h)");
}

/// TM-Endings 17, row 4: a file at home that undo reverts has its own muted line, its
/// parts apart by the separator.
#[test]
fn a_file_at_home_is_the_endings_board() {
    use std::path::Path;

    let line = crate::format::sandbox::home_undo_line(
        Path::new("/home/u/.zshrc"),
        None,
        true,
        true,
        None,
        Some(Path::new("/home/u")),
        G.separator,
    )
    .unwrap();
    endings(17, 4..=4, &[(0, vec![(line, Tone::Dim)])]);
}
