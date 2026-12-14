//! Ctrl+Z and `fg`: the bytes that the view writes for a live zone with a wrapped line,
//! for the stop and for the frame after `fg`, as the fixture
//! `tests/fixtures/stop/ctrl_z_and_fg.bin` holds them. The tests of efr-screen-ghostty
//! play the fixture on libghostty-vt with the lines of the shell between its parts
//! (`tests/it/stop.rs` there) and check that no old row of the live zone stays.
//!
//! The fixture is 4 fields with a NUL byte between them: the size `<cols> <rows>`, the
//! frames up to the stop, the bytes of the stop, and the frame after `fg`.

use std::path::Path;

use efr_render::{ColourMode, RenderOptions};
use pretty_assertions::assert_eq;

use super::super::{Look, TurnView};
use super::{at, sent, turn_started, updated};
use crate::terminal::Size;
use crate::testing::screen::Screen;
use crate::testing::turn;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/stop/ctrl_z_and_fg.bin");

const BLESS: &str = "cargo test -p efr-cli --bin efr -- --ignored --exact \
                     follow::view::tests::stop::bless_the_stop_fixture";

/// The size of the screen of the fixture.
const SIZE: Size = Size { cols: 40, rows: 12 };

/// No motion, so the frames are the same at every run.
const LOOK: Look = Look { motion: false, summary: true, progress: true, bell: false, full: false };

/// The text of the answer: two rows at 40 columns with its mark.
const ANSWER: &str = "The build fails in the linker step of the release profile";

/// The fixture as the view writes it now.
fn fixture() -> Vec<u8> {
    let options = RenderOptions::new(SIZE.cols).with_colour(ColourMode::Ansi16);
    let mut view = TurnView::new(turn(), options).with_look(LOOK);
    view.start();
    let mut frames = view.envelope(&sent(11, 0, turn_started()), SIZE, false).out;
    frames.push_str(&view.event(&updated(0, ANSWER), SIZE, false).out);
    frames.push_str(&view.frame(SIZE, at(1_000)));
    let stop = view.suspend();
    view.continued();
    let after = view.frame(SIZE, at(9_000));
    let size = format!("{} {}", SIZE.cols, SIZE.rows);
    [size.as_str(), &frames, &stop, &after].join("\0").into_bytes()
}

#[test]
fn the_stop_fixture_is_what_the_view_writes() {
    let written = std::fs::read(FIXTURE)
        .unwrap_or_else(|error| panic!("cannot read {FIXTURE}: {error}; to create it run {BLESS}"));
    assert_eq!(
        String::from_utf8_lossy(&written),
        String::from_utf8_lossy(&fixture()),
        "the view writes other bytes now; if the change is deliberate, run {BLESS}"
    );
}

#[test]
fn the_stop_leaves_no_row_of_the_live_zone_and_fg_draws_it_below_the_shells_lines() {
    let fixture = fixture();
    let fields: Vec<&str> = std::str::from_utf8(&fixture).unwrap().split('\0').collect();
    let [_, frames, stop, after] = fields[..] else {
        panic!("4 fields: {fields:?}");
    };
    let method = RenderOptions::new(SIZE.cols).width_method();
    let mut screen = Screen::new(SIZE.cols, SIZE.rows, method);
    screen.write("$ , why does the build fail\n");
    screen.write(frames);
    assert!(screen.lines().iter().any(|line| line.contains("The build fails")));
    screen.write(stop);
    assert_eq!(screen.lines(), ["$ , why does the build fail"]);
    screen.write("zsh: suspended (signal)  efr\n$ fg\n");
    screen.write(after);
    let lines = screen.lines();
    let answer = lines.iter().position(|line| line.contains("The build fails")).unwrap();
    assert_eq!(
        &lines[..3],
        ["$ , why does the build fail", "zsh: suspended (signal)  efr", "$ fg"]
    );
    assert!(answer > 2, "{lines:#?}");
    assert_eq!(lines.iter().filter(|line| line.contains("The build fails")).count(), 1);
}

/// Smoke F1 of r017 slice 2: after `fg` a tick can draw a frame before the loop takes
/// SIGCONT. That frame is the new live zone, and the frame after the signal updates it
/// in place, so the screen shows the zone once.
#[test]
fn a_frame_before_the_signal_of_fg_is_the_one_live_zone() {
    let options = RenderOptions::new(SIZE.cols).with_colour(ColourMode::Ansi16);
    let method = options.width_method();
    let mut view = TurnView::new(turn(), options).with_look(LOOK);
    view.start();
    let mut screen = Screen::new(SIZE.cols, SIZE.rows, method);
    screen.write("$ , why does the build fail\n");
    screen.write(&view.envelope(&sent(11, 0, turn_started()), SIZE, false).out);
    screen.write(&view.event(&updated(0, ANSWER), SIZE, false).out);
    screen.write(&view.frame(SIZE, at(1_000)));
    screen.write(&view.suspend());
    screen.write("zsh: suspended (signal)  efr\n$ fg\n");
    screen.write(&view.frame(SIZE, at(9_000)));
    view.continued();
    screen.write(&view.frame(SIZE, at(9_100)));

    let lines = screen.lines();
    assert_eq!(
        lines.iter().filter(|line| line.contains("The build fails")).count(),
        1,
        "{lines:#?}"
    );
    let answer = lines.iter().position(|line| line.contains("The build fails")).unwrap();
    assert!(answer > 2, "{lines:#?}");
}

/// Writes the fixture from what the view writes now.
#[test]
#[ignore = "rewrites tests/fixtures/stop/ctrl_z_and_fg.bin; run it on purpose"]
fn bless_the_stop_fixture() {
    let path = Path::new(FIXTURE);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, fixture()).unwrap();
}
