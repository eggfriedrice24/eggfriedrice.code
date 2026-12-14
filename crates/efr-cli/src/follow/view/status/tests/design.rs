//! The status row against the frames of the design (TM-Live, TM-Legend 30, TM-Scope 7
//! and 11): the text, the role and the attributes of each cell, in truecolor with the
//! palette of the design, in the 16 colours and without colour. Each frame shows the
//! band over the 3rd to the 5th character of the state, so each row is drawn at that
//! tick.

use std::time::Duration;

use efr_protocol::{ContextUse, EffectiveSettings, Mode, OverriddenSettings};
use efr_test_support::design::{Depth, Frame, assert_rows, check_rows_where, expect};
use jiff::SignedDuration;

use super::super::{Model, State, Status};
use crate::testing::{design_fixed, design_options, now};

/// What a row of a frame shows.
#[derive(Clone)]
struct Shown {
    state: State,
    motion: bool,
    /// The time the turn has run, in seconds.
    secs: u64,
    /// The seconds since the model sent something last.
    silent: Option<u64>,
    /// How full the context is, in percent.
    percent: Option<u64>,
    model: Option<Model>,
    scope: Option<&'static str>,
    full: bool,
    away: bool,
    /// A turn of another terminal runs in the same project or folder.
    another: bool,
    /// The tick of the band's cycle: the band ends after this character.
    band: i64,
    /// The state shows from the start of the `secs`, whose time it counts: a state of
    /// web search counts from its first step.
    early: bool,
}

impl Shown {
    fn new(state: State, secs: u64) -> Shown {
        Shown {
            state,
            motion: true,
            secs,
            silent: None,
            percent: None,
            model: Some(work()),
            scope: Some("app"),
            full: false,
            away: false,
            another: false,
            band: 5,
            early: false,
        }
    }

    fn ctx(mut self, percent: u64) -> Shown {
        self.percent = Some(percent);
        self
    }

    /// The row at the depth of `options`: the frame at the tick at which the band covers
    /// the 3rd to the 5th character of the state.
    fn row(&self, options: &efr_render::RenderOptions) -> String {
        let mut status = Status::new(self.motion);
        status.at(now(), false);
        let length = state_length(&self.state);
        // The frame of the boards: the band over characters 2..5, at the 5th tick of its
        // cycle.
        let secs = i64::try_from(self.secs).unwrap();
        let least = (secs + self.silent.map_or(0, |s| i64::try_from(s).unwrap())) * 10 + 1;
        let cycle = i64::try_from(length + 13).unwrap();
        let ticks = (least..).find(|t| t % cycle == self.band).unwrap();
        let frame = ticks * 100;
        let at = |millis: i64| now() + SignedDuration::from_millis(millis);
        status.turn_started();
        if self.early {
            status.set(self.state.clone());
        }
        status.at(at(frame - secs * 1_000), false);
        if let Some(silent) = self.silent {
            status.stir();
            status.at(at(frame - i64::try_from(silent).unwrap() * 1_000), false);
        }
        if self.silent.is_none() {
            status.stir();
        }
        status.set(self.state.clone());
        if let Some(percent) = self.percent {
            status.set_context(ContextUse {
                tokens: percent * 1_000,
                limit: 100_000,
                window: 200_000,
            });
        }
        status.set_model(self.model.clone());
        status.set_scope(self.scope.map(str::to_owned));
        status.set_full(self.full);
        status.set_away(self.away);
        status.set_another_turn(self.another);
        status.at(at(frame), false);
        board_spinner(&status.row(at(frame), options), options)
    }
}

/// The status row of a model that has thought for `secs`, with `ctx` % of its context.
fn thinking(secs: u64, ctx: u64) -> Shown {
    Shown::new(State::Thinking, secs).ctx(ctx)
}

/// `row` with the spinner frame that the boards draw, `⠼`. NOTE: a board draws one
/// frame of the animation, and the spinner and the band move with the same ticks, so no
/// tick shows `⠼` and the band of each frame at once. The test checks that the cell is
/// a frame of the spinner, then compares its role and its attributes with the board's.
fn board_spinner(row: &str, options: &efr_render::RenderOptions) -> String {
    let glyphs = options.glyphs();
    let drawn = glyphs.spinner[4];
    if row.contains(glyphs.still) {
        return row.to_owned();
    }
    let frame = glyphs.spinner.iter().find(|frame| row.contains(**frame)).unwrap();
    row.replacen(frame, drawn, 1)
}

/// The characters of the words of `state` as the row shows them.
fn state_length(state: &State) -> usize {
    state.words(Duration::ZERO, Duration::from_secs(5)).chars().count()
}

/// The model of the frames: `work/claude-opus-5-5 high`.
fn work() -> Model {
    Model {
        account: Some("work".to_owned()),
        name: "claude-opus-5-5".to_owned(),
        effort: Some("high".to_owned()),
    }
}

/// Checks the rows of frame `number` of `board`, each drawn from what `shown` gives, in
/// each depth.
fn check(board: &str, number: u32, shown: &[Shown]) {
    check_without(board, number, None, shown);
}

/// [`check`] of frame `number` of `board` without `detail` and the gap before it at the
/// end of a row, in each depth: the TM boards draw the title of the reasoning as the
/// detail of the status row, and the status row of the Lanes build shows no words of
/// the reasoning.
fn check_without(board: &str, number: u32, detail: Option<&str>, shown: &[Shown]) {
    let frame = Frame::load(board, number).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let rows: String = shown.iter().map(|shown| shown.row(&options)).collect();
        let mut expected = expect(&frame, depth).unwrap();
        if let Some(detail) = detail {
            strip(&mut expected, detail);
        }
        assert_rows(&expected, .., &rows, depth);
    }
}

/// `frame` without `detail` and the gap before it at the end of a row.
fn strip(frame: &mut Frame, detail: &str) {
    let gap = format!("   {detail}");
    for row in &mut frame.rows {
        let Some(at) = row.text.find(&gap) else { continue };
        row.text.truncate(at);
        let mut left = at;
        let mut kept = Vec::new();
        for mut segment in std::mem::take(&mut row.segments) {
            if left == 0 {
                break;
            }
            if segment.text.len() > left {
                segment.text.truncate(left);
            }
            left -= segment.text.len();
            kept.push(segment);
        }
        row.segments = kept;
    }
}

#[test]
fn waiting_for_the_model_is_live_1() {
    check("Live", 1, &[Shown::new(State::Model, 2).ctx(12)]);
}

/// TM-Live 1 in 16 colours with the palette of a theme file: each role keeps its own
/// slot (TM-Depths 5 to 8), so `muted` is dim and `text` the terminal's own colour, not
/// the slot nearest to the theme's colour.
#[test]
fn sixteen_colours_with_a_theme_file_are_the_roles_slots_live_1() {
    let frame = Frame::load("Live", 1).unwrap();
    let options =
        design_options(Depth::TrueColor, frame.cols).with_colour(efr_render::ColourMode::Ansi16);
    let row = Shown::new(State::Model, 2).ctx(12).row(&options);
    assert_rows(&frame, .., &row, Depth::Ansi16);
}

/// TM-Live 1 for a turn that sends no effort: the model's default effort shows, as
/// `,model` names it, so the field is always the model and its effort.
#[test]
fn a_turn_on_the_default_effort_names_that_effort_live_1() {
    let settings = EffectiveSettings {
        mode: Mode::Cautious,
        model: "claude-opus-5-5".to_owned(),
        effort: None,
        default_effort: Some("high".to_owned()),
        provider: Some("anthropic-api.work".to_owned()),
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        mode_pick: None,
    };
    let shown = Shown { model: Some(Model::of(&settings)), ..Shown::new(State::Model, 2).ctx(12) };
    check("Live", 1, &[shown]);
}

#[test]
fn twenty_seconds_without_data_is_a_warning_note_live_2() {
    let shown = Shown { silent: Some(25), ..Shown::new(State::Model, 47).ctx(12) };
    check("Live", 2, &[shown]);
}

#[test]
fn thinking_ends_the_row_at_the_scope_live_3() {
    // NOTE: the fixture moves the title of the reasoning to the end of the row, after
    // the scope; the status row of the Lanes build shows no words of the reasoning, so
    // the row ends at the scope.
    check_without("Live", 3, Some("planning the migration"), &[thinking(9, 12)]);
}

#[test]
fn writing_is_live_4() {
    check("Live", 4, &[Shown::new(State::Writing, 21).ctx(31)]);
}

#[test]
fn the_size_of_a_tool_input_is_the_detail_live_5() {
    let state = State::Preparing { call: 0, tool: "write".to_owned(), bytes: 3_250, words: None };
    check("Live", 5, &[Shown::new(state, 33).ctx(31)]);
}

#[test]
fn what_the_reviewer_reviews_is_the_note_live_6() {
    let state = State::Reviewing("write ~/.local/share/efr/sessions.db".to_owned());
    check("Live", 6, &[Shown::new(state, 40).ctx(31)]);
}

/// A5 of r017 slice 2: while the reviewer judges, the state names who decides,
/// `reviewer checks`, and what it reviews ends the row (LN7-Calls 1, frames 2, 3 and 4,
/// in the lane). The frames draw no model, and at 60 columns no scope and no detail.
/// NOTE: the fields of a narrow row follow TM-Live 27, where the detail goes when the
/// model is cut, so the row at 60 is checked with no model, no scope and nothing to
/// review. The board draws what the reviewer reviews muted, as its "Today" frame draws
/// it too, while TM-Live 6 gives it the text role: those cells compare by text.
#[test]
fn the_reviewer_checks_while_it_judges_ln7_calls_1() {
    let subject = "curl -LO https://example.com/x";
    for number in [2, 3, 4] {
        let board = Frame::load("LN7-Calls", number).unwrap();
        let options = crate::format::lane_options(&design_options(board.depth, board.cols));
        let wide = board.cols == 100;
        let reviewed = if wide { subject } else { "" };
        let shown = Shown {
            motion: false,
            model: None,
            scope: wide.then_some("app"),
            ..Shown::new(State::Reviewing(reviewed.to_owned()), 40).ctx(31)
        };
        let still = options.glyphs().still;
        let row = format!("  {}", shown.row(&options).replacen(still, "\u{283c}", 1));
        let at = board.row("\u{283c} reviewer checks").unwrap();
        let text = &board.rows[at].text;
        let from = text.find(subject).map(|byte| text[..byte].chars().count());
        let text_only = |_: usize, col: usize| from.is_some_and(|from| col >= from);
        check_rows_where(&board, at..=at, &row, board.depth, text_only)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
}

/// D8 of r017 slice 2: while a turn of another terminal runs in the same project, the
/// row ends with `another terminal runs a turn here` in the warning colour, after the
/// model; at 60 columns with `another turn here`, and the model goes (LN7-Status 1 to 4,
/// in the lane). The prompt line has the corner, so the row has no scope.
#[test]
fn another_terminal_is_a_warning_note_ln7_status() {
    for number in 1..=4 {
        let board = Frame::load("LN7-Status", number).unwrap();
        let options = crate::format::lane_options(&design_options(board.depth, board.cols));
        let shown = Shown { motion: false, scope: None, another: true, ..thinking(4, 43) };
        let still = options.glyphs().still;
        let row = format!("  {}", shown.row(&options).replacen(still, "\u{283c}", 1));
        let at = board.row("\u{283c} thinking").unwrap();
        assert_rows(&board, at..=at, &row, board.depth);
    }
}

#[test]
fn compacting_is_live_7() {
    check("Live", 7, &[Shown::new(State::Compacting, 62).ctx(100)]);
}

#[test]
fn a_queued_turn_shows_no_gauge_and_no_model_live_8() {
    check("Live", 8, &[Shown::new(State::Queued, 12).ctx(12)]);
}

#[test]
fn away_is_a_warning_note_live_10() {
    check("Live", 10, &[Shown { away: true, ..Shown::new(State::Writing, 130).ctx(43) }]);
}

#[test]
fn full_follows_the_scope_live_11() {
    check("Live", 11, &[Shown { full: true, ..Shown::new(State::Writing, 12).ctx(43) }]);
}

#[test]
fn home_and_its_directory_end_the_row_before_the_detail_live_12() {
    let shown = Shown { scope: Some("\u{2302} /etc/nftables.d"), ..thinking(3, 8) };
    check_without("Live", 12, Some("reading the ruleset"), &[shown]);
}

#[test]
fn without_motion_the_spinner_is_a_still_dot_live_14() {
    // NOTE: the frame names the project `efr`; the fixture writes `app` (spec 2.2
    // item 6).
    let shown = Shown { motion: false, ..thinking(9, 12) };
    check_without("Live", 14, Some("planning the migration"), &[shown]);
}

#[test]
fn every_field_shows_at_160_and_100_columns_live_25_26() {
    let title = "planning the migration";
    check_without("Live", 25, Some(title), &[thinking(9, 12)]);
    check_without("Live", 26, Some(title), &[thinking(9, 12)]);
}

#[test]
fn at_60_columns_the_detail_then_the_account_and_the_effort_go_live_27() {
    check("Live", 27, &[thinking(9, 12)]);
}

/// TM-Live 27 with a state of 21 columns and a model that fits: the state stays whole
/// and the effort goes. NOTE: the board draws `thinking`; the words of the state and
/// the model are this test's, to show the order of DECISIONS.md 2 ("the account and
/// the effort of the model" go before the state, which "never goes").
#[test]
fn at_60_columns_the_effort_goes_before_the_state_is_cut_live_27() {
    let frame = Frame::load("Live", 27).unwrap();
    let model =
        Model { account: None, name: "gpt-5.5".to_owned(), effort: Some("medium".to_owned()) };
    let shown = Shown { model: Some(model), ..Shown::new(State::Model, 9).ctx(12) };
    let fixes = [
        (0, "th", "wa"),
        (0, "ink", "iti"),
        (0, "ing", "ng for the model"),
        (0, "claude-opus-5-5", "gpt-5.5"),
    ];
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let fixed = design_fixed(&frame, depth, &fixes);
        assert_rows(&fixed, .., &shown.row(&options), depth);
    }
    // A model that does not fit beside the whole state goes, and the gauge stays.
    let options = design_options(Depth::NoColor, frame.cols);
    let row = Shown::new(State::Model, 9).ctx(12).row(&options);
    let text = efr_test_support::design::cells(&row)[0].text();
    assert_eq!(text.trim_end(), "\u{283c} waiting for the model   9s   ctx 12%   app");
}

#[test]
fn the_scope_and_full_never_go_and_a_directory_is_cut_from_the_left_live_28() {
    let full = Shown { full: true, ..Shown::new(State::Writing, 12).ctx(43) };
    let home = Shown { scope: Some("\u{2302} /etc/nftables.d"), ..thinking(3, 8) };
    check("Live", 28, &[full, home]);
}

/// TM-Live 28 at other widths: a directory cut from the left keeps the `/` of the cut,
/// as the frame's `⌂ …/nftables.d`, also where its last part is cut.
#[test]
fn a_directory_keeps_the_slash_of_its_cut_at_every_width_live_28() {
    let home = Shown { scope: Some("\u{2302} /etc/nftables.d"), full: true, ..thinking(3, 8) };
    for cols in [30, 40] {
        let options = design_options(Depth::NoColor, cols);
        let row = efr_test_support::design::cells(&home.row(&options))[0].text();
        assert!(row.contains("\u{2302} \u{2026}/"), "{cols}: {row:?}");
    }
}

#[test]
fn at_40_columns_the_model_then_the_gauge_go_live_30() {
    let full = Shown { full: true, ..Shown::new(State::Writing, 12).ctx(43) };
    check("Live", 30, &[thinking(9, 12), full]);
}

#[test]
fn the_status_row_is_the_legend_30() {
    // The Legend draws the row without a model and a scope, with the band one
    // character further.
    let shown = Shown { model: None, scope: None, band: 6, ..thinking(9, 12) };
    check("Legend", 30, &[shown]);
}

#[test]
fn the_first_frame_names_the_model_before_any_time_sequence_1() {
    // Sequence 1: the row before any event, with no time and no gauge yet. The rows of
    // the prompt line and of the input row are other slices' and the input row's own.
    let frame = Frame::load("Sequence", 1).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let shown = Shown::new(State::Model, 0);
        assert_rows(&frame, 1..2, &shown.row(&options), depth);
    }
}

#[test]
fn the_status_row_under_a_prompt_line_is_scope_7_and_11() {
    // The rows around it are the prompt lines and the event lines of other slices.
    let checks = [
        (7, thinking(2, 9)),
        (
            11,
            Shown {
                model: Some(Model {
                    account: None,
                    name: "claude-opus-5-5".to_owned(),
                    effort: Some("high".to_owned()),
                }),
                scope: Some("\u{2302} /etc/nftables.d"),
                ..thinking(3, 8)
            },
        ),
    ];
    for (number, shown) in checks {
        let frame = Frame::load("Scope", number).unwrap();
        let live = frame.rows.iter().position(|row| row.live).unwrap();
        for depth in Depth::ALL {
            let options = design_options(depth, frame.cols);
            assert_rows(&frame, live..=live, &shown.row(&options), depth);
        }
    }
}

/// The row while the provider runs web steps: the time counts from the first one, the
/// newest one is the detail, `+2` counts the others; `scope` and `model` as the frames
/// of TM-Web draw them (no prompt corner, so the scope shows).
fn web(
    step: &crate::format::web::Step,
    more: usize,
    secs: u64,
    percent: u64,
    model: Model,
) -> Shown {
    let state = State::Web { opening: step.opens(), detail: step.detail(), more };
    Shown {
        model: Some(model),
        scope: Some("\u{2302} ~"),
        early: true,
        ..Shown::new(state, secs).ctx(percent)
    }
}

fn web_search(query: &str) -> crate::format::web::Step {
    crate::format::web::Step {
        action: efr_protocol::WebAction::Search,
        query: Some(query.to_owned()),
        url: None,
        pattern: None,
    }
}

/// The model of the OpenAI frames of TM-Web: `work/gpt-5.5 high`.
fn gpt() -> Model {
    Model {
        account: Some("work".to_owned()),
        name: "gpt-5.5".to_owned(),
        effort: Some("high".to_owned()),
    }
}

/// TM-Web 6 and 7: one search, three at once (`+2`), an open (`opening` and its page)
/// and a find (`"<pattern>" in <host>`), at 100 columns; at 60 the detail goes first.
#[test]
fn the_row_while_the_provider_searches_is_the_web_board() {
    let url = "https://areweanticheatyet.com/game/rob-run";
    let open = crate::format::web::Step {
        action: efr_protocol::WebAction::Open,
        query: None,
        url: Some(url.to_owned()),
        pattern: None,
    };
    let find = crate::format::web::Step {
        action: efr_protocol::WebAction::Find,
        query: None,
        url: Some(url.to_owned()),
        pattern: Some("Easy Anti-Cheat".to_owned()),
    };
    let one = web(&web_search("\"ROB RUN\" Proton Easy Anti-Cheat"), 0, 5, 22, work());
    let three = web(&web_search("\"ROB RUN\" Steam Deck verified"), 2, 6, 22, work());
    let rows =
        [one.clone(), three.clone(), web(&open, 0, 2, 24, gpt()), web(&find, 0, 1, 24, gpt())];
    check("Web", 6, &rows);
    check("Web", 7, &[one, three]);
}

/// TM-Web 4, the status rows of its stages: three searches at once, the newest query
/// cut with `…` and `+2` kept, then the last one alone.
#[test]
fn the_row_of_three_searches_at_once_is_the_web_board() {
    let frame = Frame::load("TM-Web", 4).unwrap();
    let newest = web_search("Proton EasyAntiCheat Runtime install 2026");
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, 3..=3, &web(&newest, 2, 2, 22, work()).row(&options), depth);
        assert_rows(&frame, 9..=9, &web(&newest, 0, 6, 22, work()).row(&options), depth);
    }
}
