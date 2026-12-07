//! The thought row of the live zone (T9 of r016): the title bold after the accent mark,
//! the newest words in italic after the phase has run for 1 s, the mark alone before
//! them, a cut at the width, and no row once the phase ends.

use efr_render::{ColourMode, RenderOptions};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::Reasoning;
use crate::testing::readable;

fn options(cols: u16) -> RenderOptions {
    RenderOptions::new(cols).with_colour(ColourMode::Ansi16)
}

fn now(millis: i64) -> Timestamp {
    Timestamp::UNIX_EPOCH + SignedDuration::from_millis(millis)
}

#[test]
fn a_title_is_bold_after_the_accent_mark() {
    let mut reasoning = Reasoning::default();
    reasoning.take(0, "words", Some("Looking at how a steer reaches the loop".to_owned()));
    reasoning.at(now(0));
    let row = reasoning.row(&options(60)).unwrap();
    assert_eq!(
        readable(&row),
        "\\e[33m\u{25b8}\\e[0m \\e[1mLooking at how a steer reaches the loop\\e[0m\n"
    );
    // A narrow row cuts the title.
    let row = reasoning.row(&options(20)).unwrap();
    assert_eq!(readable(&row), "\\e[33m\u{25b8}\\e[0m \\e[1mLooking at how a\u{2026}\\e[0m\n");
}

#[test]
fn the_newest_words_are_italic_after_a_second_and_the_mark_stands_alone_before() {
    let mut reasoning = Reasoning::default();
    reasoning.take(0, "The steer goes into pending while finish runs.", None);
    reasoning.at(now(0));
    assert_eq!(readable(&reasoning.row(&options(60)).unwrap()), "\\e[33m\u{25b8}\\e[0m\n");
    reasoning.at(now(1_500));
    let row = readable(&reasoning.row(&options(60)).unwrap());
    assert!(row.starts_with("\\e[33m\u{25b8}\\e[0m \\e[3m"), "{row}");
    assert!(row.contains("finish runs."), "{row}");
}

#[test]
fn an_ended_phase_has_no_row() {
    let mut reasoning = Reasoning::default();
    assert_eq!(reasoning.row(&options(60)), None);
    reasoning.take(0, "words", None);
    assert!(reasoning.running());
    reasoning.end();
    assert!(!reasoning.running());
    assert_eq!(reasoning.row(&options(60)), None);
}
