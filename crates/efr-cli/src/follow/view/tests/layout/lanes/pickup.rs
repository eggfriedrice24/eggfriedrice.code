//! The `↪` row of a pick-up (LN8-Pickup, r017 slice 2, D24): it names the mode that the
//! turn runs in when the corner showed another one, drops its parts in a narrow lane,
//! and keeps the fallback row of a conversation in full mode under it; cell by cell at
//! 100 and 60 columns, without colour and in ASCII, from the `↪` row to the done row.

use efr_protocol::{Mode, RouteLabel, RouteScope, Switch};
use efr_test_support::design::turns;
use efr_test_support::design::{Frame, assert_rows, soft_wrap};
use jiff::SignedDuration;

use super::{Act, LOOK, Played, acts, frame_options, played_at, row_of};
use crate::format::route::switch_line;
use crate::terminal::Size;

/// The project of the frames.
fn app() -> RouteLabel {
    RouteLabel {
        scope: RouteScope::Project("0192f0c1-7a00-7000-8000-0000000a4401".parse().unwrap()),
        name: Some("app".to_owned()),
        dir: format!("{}/p/app", turns::HOME).into(),
    }
}

/// Checks frame `number` of LN8-Pickup from its `↪` row to its done row: a new terminal
/// picks up the conversation, whose turn runs in `mode`, and the `↪` row names
/// `runs_as`.
fn assert_pickup(number: u32, mode: Mode, runs_as: Option<Mode>) {
    let frame = Frame::load("LN8-Pickup", number).unwrap();
    let options = frame_options(&frame);
    let ascii = options.glyphs().conversation == "=>";
    let now = crate::testing::now();
    let picked = Switch::PickedUp {
        title: Some(turns::PICKUP_TITLE.to_owned()),
        updated_at: now - SignedDuration::from_mins(turns::PICKUP_AGE_MINS),
    };
    let mut all = vec![Act::Route(switch_line(&picked, &app(), now, None, runs_as, &options))];
    all.extend(acts(turns::pickup(mode)));
    let size = Size { cols: frame.cols, rows: 60 };
    let Played { screen, .. } = played_at(turns::HOME, turns::turn(), LOOK, options, size, &all);
    let (first, done) =
        if ascii { ("=> picked up", "+ done") } else { ("\u{21aa} picked up", "\u{2713} done") };
    let rows = &screen.rows;
    let (from, to) = (row_of(rows, first), row_of(rows, done));
    let real: String = rows[from..=to].iter().map(|row| format!("{row}\n")).collect();
    let range = frame.row(first).unwrap()..=frame.row(done).unwrap();
    assert_rows(&frame, range, &soft_wrap(&real, frame.cols), frame.depth);
}

/// LN8-Pickup A (frames 3 to 7): the corner showed `auto`, and the turn runs in the
/// conversation's `cautious`, so the `↪` row says `runs as cautious`, in the text
/// colour; at 60 columns the row drops the age, `in app` and ` starts fresh`.
#[test]
fn a_pick_up_in_another_mode_names_it_in_the_row() {
    for number in 3..=7 {
        assert_pickup(number, Mode::Cautious, Some(Mode::Cautious));
    }
}

/// LN8-Pickup "Same mode" (frames 8 to 11): the corner and the conversation say `auto`,
/// so the row has no mode part.
#[test]
fn a_pick_up_in_the_same_mode_has_no_mode_part() {
    for number in 8..=11 {
        assert_pickup(number, Mode::Auto, None);
    }
}

/// LN8-Pickup "The conversation is in full mode" A (frames 12 to 14): the row has no
/// mode part, and the fallback row under it names the mode and the command that brings
/// full mode back, in its short form at 60 columns.
#[test]
fn a_pick_up_of_a_full_conversation_keeps_the_fallback_row() {
    for number in 12..=14 {
        assert_pickup(number, Mode::Full, None);
    }
}
