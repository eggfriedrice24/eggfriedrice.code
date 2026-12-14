use std::time::Duration;

use efr_render::{Colour, ColourMode, Palette, RenderOptions, Role};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::{State, Status, band};
use crate::testing::{bare, now, readable};

/// The time `millis` after the first frame.
fn at(millis: i64) -> Timestamp {
    now() + SignedDuration::from_millis(millis)
}

fn options() -> RenderOptions {
    RenderOptions::new(60)
}

/// A row that started its turn at the first frame.
fn started(motion: bool) -> Status {
    let mut status = Status::new(motion);
    status.turn_started();
    status.at(at(0), false);
    status
}

#[test]
fn the_spinner_turns_one_frame_per_tick_and_the_time_shows_from_one_second() {
    let mut status = started(true);
    let rows: Vec<String> = [0, 100, 250, 999, 1_000, 12_400]
        .into_iter()
        .map(|millis| {
            status.at(at(millis), false);
            readable(&status.row(at(millis), &options()))
        })
        .collect();
    insta::assert_snapshot!(rows.join(""));
}

#[test]
fn without_motion_the_spinner_is_a_still_dot_and_no_band_moves() {
    let mut status = started(false);
    let first = status.row(at(300), &options());
    status.at(at(1_300), false);
    let later = status.row(at(1_300), &options());
    assert!(first.contains('•') && later.contains('•'), "{first:?} {later:?}");
    let still = "\x1b[2mwaiting for the model\x1b[0m";
    assert!(first.contains(still) && later.contains(still), "{first:?} {later:?}");
    assert!(later.ends_with("\x1b[2m1s\x1b[0m\n"), "{later:?}");
}

#[test]
fn the_band_crosses_the_state_one_character_per_tick_then_rests_a_second() {
    assert_eq!(band(0, 5), None);
    assert_eq!(band(1, 5), Some(0..1));
    assert_eq!(band(2, 5), Some(0..2));
    assert_eq!(band(3, 5), Some(0..3));
    assert_eq!(band(4, 5), Some(1..4));
    assert_eq!(band(7, 5), Some(4..5));
    assert_eq!(band(8, 5), None);
    assert_eq!(band(17, 5), None);
    assert_eq!(band(18, 5), None);
    assert_eq!(band(19, 5), Some(0..1));
}

#[test]
fn the_band_is_normal_intensity_inside_the_dim_state() {
    let status = started(true);
    let row = status.row(at(200), &options());
    assert_eq!(
        readable(&row),
        "\\e[33m\u{2839}\\e[0m \\e[2m\\e[0mwa\\e[0;2miting for the model\\e[0m\n"
    );
}

#[test]
fn the_band_leaves_a_muted_colour_for_the_text_role() {
    let status = started(true);
    let palette = Palette::new()
        .with(Role::Muted, Colour::Rgb(0xa8, 0xa3, 0x96))
        .with(Role::Text, Colour::Rgb(0xe8, 0xe2, 0xd4));
    let options = options().with_colour(ColourMode::TrueColor).with_palette(palette);
    assert_eq!(
        readable(&status.row(at(200), &options)),
        "\\e[33m\u{2839}\\e[0m \\e[38;2;168;163;150m\\e[0;38;2;232;226;212mwa\\e[0;38;2;168;163;150miting for the model\\e[0m\n"
    );
    // A muted colour without a text colour: the band is the terminal's own foreground.
    let palette = Palette::new().with(Role::Muted, Colour::Palette(8));
    let row = status.row(at(200), &self::options().with_palette(palette));
    assert!(readable(&row).contains("\\e[90m\\e[0mwa\\e[0;90miting"), "{row:?}");
}

#[test]
fn every_state_has_its_words() {
    let cases = [
        (State::Queued, "waiting for the running turn"),
        (State::Model, "waiting for the model"),
        (State::Thinking, "thinking"),
        (State::Writing, "writing"),
        (
            State::Preparing { call: 0, tool: "write_file".to_owned(), bytes: 0, words: None },
            "preparing write_file",
        ),
        (
            State::Preparing {
                call: 1,
                tool: "write_file".to_owned(),
                bytes: 3_250,
                words: Some("print(len(s.split()))".to_owned()),
            },
            "preparing write_file",
        ),
        (State::Reviewing("./scripts/gen.sh".to_owned()), "reviewer checks"),
        (State::Tool("shell".to_owned()), "running shell"),
        (State::Answer, "waiting for an answer"),
        (State::Connecting, "connecting"),
        (
            State::Retrying {
                attempt: 1,
                wait: Duration::from_secs(9),
                reason: "the provider answered 503".to_owned(),
            },
            "trying again in 4s (the provider answered 503)",
        ),
        (
            State::Retrying {
                attempt: 2,
                wait: Duration::from_secs(1),
                reason: "the connection failed".to_owned(),
            },
            "trying again (try 3, the connection failed)",
        ),
    ];
    for (state, words) in cases {
        assert_eq!(state.words(Duration::ZERO, Duration::from_secs(5)), words);
    }
}

#[test]
fn the_detail_is_the_size_and_the_words_of_a_tool_input() {
    let preparing = |bytes, words: Option<&str>| State::Preparing {
        call: 1,
        tool: "write_file".to_owned(),
        bytes,
        words: words.map(str::to_owned),
    };
    let cases = [
        // NOTE: the status row shows no words of the reasoning.
        (State::Thinking, None),
        (preparing(0, None), None),
        (preparing(3_250, None), Some("3.2 KB")),
        (preparing(3_250, Some("print(x)")), Some("3.2 KB  print(x)")),
        (State::Writing, None),
    ];
    for (state, detail) in cases {
        assert_eq!(state.detail().as_deref(), detail, "{state:?}");
    }
}

#[test]
fn twenty_seconds_without_data_while_waiting_or_writing_is_a_stall() {
    let mut status = started(false);
    status.set(State::Writing);
    status.at(at(41_000), false);
    let row = bare(&status.row(at(41_000), &RenderOptions::new(80).with_terminal(true)));
    // The note stands after the fields that stand still.
    assert_eq!(row, "\u{2022} waiting for the model   41s   no data for 41s\n");
    status.stir();
    status.at(at(42_000), false);
    assert!(status.row(at(42_000), &options()).contains("writing"));
    status.set(State::Thinking);
    status.at(at(70_000), false);
    assert!(status.row(at(70_000), &options()).contains("thinking"), "thinking is no stall");
}

#[test]
fn a_connect_that_gets_no_answer_for_twenty_seconds_is_a_stall() {
    let mut status = started(false);
    status.set(State::Connecting);
    status.at(at(1_000), false);
    status.at(at(5_000), false);
    assert!(status.row(at(5_000), &options()).contains("connecting"));
    status.at(at(60_000), false);
    let row = bare(&status.row(at(60_000), &options()));
    assert!(row.contains("waiting for the model   1m 00s   no data for 1m 00s"), "{row:?}");
}

#[test]
fn the_time_stops_while_the_user_is_asked() {
    let mut status = started(false);
    status.at(at(5_000), true);
    status.at(at(65_000), true);
    assert_eq!(status.elapsed(at(65_000)), Duration::from_secs(5));
    status.at(at(66_000), false);
    assert_eq!(status.elapsed(at(70_000)), Duration::from_secs(9));
}

#[test]
fn the_time_counts_from_the_start_of_the_turn() {
    let mut status = Status::new(true);
    status.at(at(0), false);
    assert_eq!(status.elapsed(at(3_000)), Duration::ZERO);
    status.turn_started();
    status.at(at(3_000), false);
    assert_eq!(status.elapsed(at(4_500)), Duration::from_millis(1_500));
}

/// A tool input whose newest words take 100 columns: a long detail at the end of the
/// row.
fn long_input() -> State {
    State::Preparing { call: 1, tool: "x".to_owned(), bytes: 0, words: Some("x".repeat(100)) }
}

#[test]
fn a_long_state_is_cut_so_the_row_fits_one_row() {
    let mut status = started(false);
    status.set(long_input());
    status.at(at(12_000), false);
    let row = status.row(at(12_000), &RenderOptions::new(30).with_colour(ColourMode::None));
    assert_eq!(
        efr_render::display_width(row.trim_end(), efr_render::WidthMethod::CodePoint),
        30,
        "{row:?}"
    );
    assert!(row.contains('\u{2026}'), "{row:?}");
}

#[test]
fn away_is_a_note_after_the_scope_and_full_follows_the_scope() {
    let palette = Palette::new()
        .with(Role::Error, Colour::Rgb(0xe0, 0x6c, 0x75))
        .with(Role::Warning, Colour::Palette(5));
    let options = RenderOptions::new(60).with_colour(ColourMode::TrueColor).with_palette(palette);
    let mut status = started(false);
    status.set_full(true);
    status.set_away(true);
    status.set_scope(Some("app".to_owned()));
    status.at(at(2_000), false);
    let row = status.row(at(2_000), &options);
    let full = "app\x1b[0m\x1b[2m \u{b7} \x1b[0m\x1b[38;2;224;108;117mfull\x1b[0m";
    let away = "   \x1b[35maway\x1b[0m\n";
    assert!(row.ends_with(&format!("{full}{away}")), "{}", readable(&row));
    // Without colour the tags stay, as the other roles do, and a turn that is not full
    // has none.
    let plain = RenderOptions::new(60).with_colour(ColourMode::None);
    let row = bare(&status.row(at(2_000), &plain));
    assert_eq!(row, "\u{2022} waiting for the model   2s   app \u{b7} full   away\n");
    status.set_full(false);
    status.set_scope(None);
    let row = bare(&status.row(at(2_000), &plain));
    assert_eq!(row, "\u{2022} waiting for the model   2s   away\n");
    // Full mode with no scope is `full` alone.
    status.set_full(true);
    assert!(bare(&status.row(at(2_000), &plain)).ends_with("2s   full   away\n"));
}

#[test]
fn the_full_tag_counts_in_the_width_of_the_row() {
    let mut status = started(false);
    status.set_full(true);
    status.set_away(true);
    status.set(long_input());
    status.at(at(12_000), false);
    let row = status.row(at(12_000), &RenderOptions::new(44).with_colour(ColourMode::None));
    assert_eq!(
        efr_render::display_width(row.trim_end(), efr_render::WidthMethod::CodePoint),
        44,
        "{row:?}"
    );
    // The note stands after `full`, and the detail of the state comes last.
    assert!(bare(&row).contains("preparing x   12s   full   away   xx"), "{row:?}");
    // Four columns less leave no room for a detail: the note stays.
    let row = status.row(at(12_000), &RenderOptions::new(40).with_colour(ColourMode::None));
    assert_eq!(bare(&row), "\u{2022} preparing x   12s   full   away\n");
}

/// A row at 4 s into the turn, thinking, with the context 43% full and `scope` at its
/// end, `width` columns wide and without colour.
fn scoped(scope: &str, width: u16) -> String {
    let mut status = started(false);
    status.set(State::Thinking);
    status.set_context(efr_protocol::ContextUse {
        tokens: 43_000,
        limit: 100_000,
        window: 272_000,
    });
    status.set_scope(Some(scope.to_owned()));
    status.at(at(4_000), false);
    bare(&status.row(at(4_000), &RenderOptions::new(width).with_colour(ColourMode::None)))
}

#[test]
fn status_row_names_the_project() {
    insta::assert_snapshot!(scoped("app", 60), @"• thinking   4s   ctx 43%   app");
}

#[test]
fn status_row_names_home_and_its_directory() {
    insta::assert_snapshot!(scoped("\u{2302} ~/notes", 60), @"• thinking   4s   ctx 43%   ⌂ ~/notes");
}

#[test]
fn the_scope_never_leaves_a_narrow_row_and_the_gauge_goes() {
    // 40 columns hold the state with its 10 columns, the time, the gauge and the scope.
    insta::assert_snapshot!(scoped("app", 40), @"• thinking   4s   ctx 43%   app");
    // Narrower, the gauge goes, and the scope stays.
    insta::assert_snapshot!(scoped("app", 30), @"• thinking   4s   app");
    // A directory is cut from the left, at a `/` when it can, and keeps 10 columns.
    insta::assert_snapshot!(
        scoped("\u{2302} /etc/nftables.d/rules", 40),
        @"• thinking   4s   ⌂ …/nftables.d/rules"
    );
    // A cut inside the last part keeps the `/` of the cut (TM-Live 28: `…/nftables.d`).
    insta::assert_snapshot!(scoped("\u{2302} /etc/nftables.d", 30), @"• thinking   4s   ⌂ …/tables.d");
    // The scope is muted, as every routing line is.
    let palette = Palette::new().with(Role::Muted, Colour::Palette(8));
    let options = RenderOptions::new(60).with_colour(ColourMode::TrueColor).with_palette(palette);
    let mut status = started(false);
    status.set_scope(Some("app".to_owned()));
    status.at(at(2_000), false);
    let row = status.row(at(2_000), &options);
    let muted = options.paint(Role::Muted, "app");
    assert!(row.ends_with(&format!("   {muted}\n")), "{}", readable(&row));
}

#[test]
fn the_model_names_its_account_and_effort_and_the_ascii_glyphs_stand_in() {
    use efr_protocol::EffectiveSettings;

    let settings: EffectiveSettings = serde_json::from_value(serde_json::json!({
        "mode": "auto",
        "model": "claude-opus-5-5",
        "effort": "high",
        "provider": "anthropic-api.work",
    }))
    .unwrap();
    let model = super::Model::of(&settings);
    assert_eq!(model.whole(), "work/claude-opus-5-5 high");
    let default: EffectiveSettings = serde_json::from_value(serde_json::json!({
        "mode": "auto",
        "model": "gpt-5.5",
        "provider": "openai-subscription",
    }))
    .unwrap();
    assert_eq!(super::Model::of(&default).whole(), "gpt-5.5");
    let mut status = started(false);
    status.set_model(Some(model));
    status.set_scope(Some("~ /etc".to_owned()));
    status.set_full(true);
    status.at(at(2_000), false);
    let ascii = RenderOptions::new(80)
        .with_colour(ColourMode::None)
        .with_glyphs(&efr_render::Glyphs::ASCII);
    assert_eq!(
        bare(&status.row(at(2_000), &ascii)),
        "* waiting for the model   2s   work/claude-opus-5-5 high   ~ /etc - full\n"
    );
}

/// TM-Accounts 10 to 12 and TM-Sequence 14: from 90 % the fullest window stands in the
/// notes slot after the model (the corner shows the scope), in `warning`; the time, the
/// gauge and the model stand still; when narrow, the detail and the account and the
/// effort go first, and the limit stays.
#[test]
fn the_limit_of_the_account_stands_after_the_model_from_90_percent() {
    let row = |state: State, limit: Option<&str>, width: u16, colour: ColourMode| {
        let mut status = started(false);
        status.set(state);
        status.stir();
        status.set_context(efr_protocol::ContextUse {
            tokens: 31_000,
            limit: 100_000,
            window: 272_000,
        });
        status.set_model(Some(super::Model {
            account: Some("openai".to_owned()),
            name: "gpt-6.1-sol".to_owned(),
            effort: Some("medium".to_owned()),
        }));
        status.set_limit(limit.map(str::to_owned));
        status.at(at(21_000), false);
        readable(&status.row(at(21_000), &RenderOptions::new(width).with_colour(colour)))
    };
    insta::assert_snapshot!(
        [
            row(State::Writing, None, 100, ColourMode::Ansi16),
            row(State::Writing, Some("5-hour 92%"), 100, ColourMode::Ansi16),
            row(State::Thinking, Some("weekly 96%"), 100, ColourMode::Ansi16),
            row(State::Writing, Some("5-hour 92%"), 100, ColourMode::None),
            row(State::Thinking, Some("5-hour 92%"), 60, ColourMode::Ansi16),
        ]
        .concat(),
        @r"
    \e[33m•\e[0m \e[2mwriting\e[0m   \e[2m21s\e[0m   \e[32mctx 31%\e[0m   \e[2mopenai/gpt-6.1-sol medium\e[0m
    \e[33m•\e[0m \e[2mwriting\e[0m   \e[2m21s\e[0m   \e[32mctx 31%\e[0m   \e[2mopenai/gpt-6.1-sol medium\e[0m   \e[33m5-hour 92%\e[0m
    \e[33m•\e[0m \e[2mthinking\e[0m   \e[2m21s\e[0m   \e[32mctx 31%\e[0m   \e[2mopenai/gpt-6.1-sol medium\e[0m   \e[33mweekly 96%\e[0m
    \e[1m•\e[0m \e[2mwriting\e[0m   \e[2m21s\e[0m   ctx 31%   \e[2mopenai/gpt-6.1-sol medium\e[0m   \e[1m5-hour 92%\e[0m
    \e[33m•\e[0m \e[2mthinking\e[0m   \e[2m21s\e[0m   \e[32mctx 31%\e[0m   \e[2mgpt-6.1-sol\e[0m   \e[33m5-hour 92%\e[0m
    "
    );
}

/// D8 of r017 slice 2: the note of a turn of another terminal stands after the other
/// notes. A row with no room for its long form shows the short form before the model
/// leaves it; a narrower row drops the note with the notes, and the detail goes before
/// the long form does.
#[test]
fn another_terminal_is_the_last_note_and_has_a_short_form() {
    let row = |width: u16, away: bool, another: bool, state: State| {
        let mut status = started(false);
        status.set(state);
        status.stir();
        status.set_context(efr_protocol::ContextUse {
            tokens: 43_000,
            limit: 100_000,
            window: 272_000,
        });
        status.set_model(Some(super::Model {
            account: Some("work".to_owned()),
            name: "claude-opus-5-5".to_owned(),
            effort: Some("high".to_owned()),
        }));
        status.set_scope(Some("app".to_owned()));
        status.set_away(away);
        status.set_another_turn(another);
        status.at(at(4_000), false);
        bare(&status.row(at(4_000), &RenderOptions::new(width).with_colour(ColourMode::None)))
    };
    let thinking = || State::Thinking;
    assert_eq!(
        row(100, false, true, thinking()),
        "\u{2022} thinking   4s   ctx 43%   work/claude-opus-5-5 high   app   \
         another terminal runs a turn here\n"
    );
    assert_eq!(
        row(60, false, true, thinking()),
        "\u{2022} thinking   4s   ctx 43%   app   another turn here\n"
    );
    assert_eq!(
        row(80, true, true, thinking()),
        "\u{2022} thinking   4s   ctx 43%   claude-opus-5-5   app   away   another turn here\n"
    );
    assert_eq!(
        row(45, false, true, thinking()),
        "\u{2022} thinking   4s   app   another turn here\n"
    );
    assert_eq!(row(40, false, true, thinking()), "\u{2022} thinking   4s   ctx 43%   app\n");
    // The detail of a state goes before the long form of the note: with no room for
    // both, the row has no detail and the short form.
    let input =
        || State::Preparing { call: 0, tool: "write".to_owned(), bytes: 3_250, words: None };
    assert_eq!(
        row(101, false, false, input()),
        "\u{2022} preparing write   4s   ctx 43%   work/claude-opus-5-5 high   app   3.2 KB\n"
    );
    assert_eq!(
        row(101, false, true, input()),
        "\u{2022} preparing write   4s   ctx 43%   work/claude-opus-5-5 high   app   \
         another turn here\n"
    );
}

/// The corner and the row of the plugin use the same words as the status row, from one
/// variable.
#[test]
fn the_plugin_says_the_same_words_while_another_terminal_runs_a_turn() {
    let plugin =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../shell/zsh/efr.plugin.zsh");
    let plugin = std::fs::read_to_string(plugin).unwrap();
    let quoted = format!("'{}'", super::ANOTHER_TURN);
    assert!(plugin.contains(&format!("typeset -g _efr_another_turn={quoted}")));
    assert_eq!(plugin.matches(&quoted).count(), 1, "the plugin quotes the words once");
}

mod design;
