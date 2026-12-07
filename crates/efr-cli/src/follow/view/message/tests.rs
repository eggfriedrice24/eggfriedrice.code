use std::sync::{Arc, Mutex};

use efr_render::{RenderOptions, render};
use pretty_assertions::assert_eq;
use proptest::prelude::{prop, proptest};

use super::Message;

fn message() -> Message {
    Message::new(0, RenderOptions::new(40))
}

#[test]
fn all_text_that_arrived_goes_into_the_renderer_at_once() {
    let mut message = message();
    message.receive("a");
    message.push_all();
    // A persisted update 200 ms later: no part of it waits for a later frame.
    message.receive(&format!("a{}", "b".repeat(120)));
    assert!(message.waiting());
    message.push_all();
    assert!(!message.waiting());
}

#[test]
fn a_held_text_keeps_its_blocks_until_it_is_released_or_finished() {
    let options = RenderOptions::new(40).with_colour(efr_render::ColourMode::None);
    let mut message = Message::new(0, options.clone());
    assert!(message.held());
    message.receive("one\n\ntwo");
    assert_eq!(message.push_all(), "", "a held text writes nothing");
    let marked = options.clone().with_answer_mark(true);
    assert_eq!(message.live(), render("one\n\ntwo", &marked));
    assert_eq!(message.held_rows(40, efr_render::WidthMethod::default()), 3);
    // The rows of a narrower screen count the wrap.
    message.receive(&format!("one\n\ntwo {}", "x".repeat(40)));
    message.push_all();
    assert_eq!(message.held_rows(20, efr_render::WidthMethod::default()), 5);
    let released = message.release();
    assert_eq!(released, render("one\n\n", &marked));
    assert!(!message.held());
    message.receive(&format!("one\n\ntwo {}\n\nthree", "x".repeat(40)));
    assert_eq!(message.push_all(), format!("\ntwo {}\n", "x".repeat(40)));
    // Off a terminal nothing is held and nothing is marked.
    let piped = Message::new(0, options.with_terminal(false));
    assert!(!piped.held());
}

#[test]
fn a_repeat_of_the_start_changes_nothing() {
    let mut message = message();
    message.receive("drafts ran ahead");
    message.receive("drafts ran");
    assert_eq!(message.received(), "drafts ran ahead");
    message.receive("drafts ran ahead of the update");
    assert_eq!(message.received(), "drafts ran ahead of the update");
}

/// What `f` logs at debug level and above.
fn logs(f: impl FnOnce()) -> String {
    let buffer = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&buffer);
    let subscriber = tracing_subscriber::fmt()
        .with_max_level(tracing::Level::DEBUG)
        .with_ansi(false)
        .with_writer(move || Sink(Arc::clone(&sink)))
        .finish();
    tracing::subscriber::with_default(subscriber, f);
    String::from_utf8(buffer.lock().unwrap().clone()).unwrap()
}

struct Sink(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[test]
fn an_update_behind_the_drafts_logs_nothing_and_a_rewrite_does() {
    let mut message = message();
    message.receive("drafts ran ahead");
    assert_eq!(logs(|| message.receive("drafts ran")), "");
    let rewrite = logs(|| message.receive("something else"));
    assert!(rewrite.contains("rewrote sent text"), "{rewrite}");
    assert_eq!(message.received(), "drafts ran ahead");
}

#[test]
fn a_delta_at_an_offset_adds_only_what_is_new() {
    let mut message = message();
    message.receive_at(0, "drafts ran");
    message.receive_at(7, "ran ahead");
    assert_eq!(message.received(), "drafts ran ahead");
    // An update behind the drafts.
    assert_eq!(logs(|| message.receive_at(0, "drafts")), "");
    assert_eq!(message.received(), "drafts ran ahead");
    let rewrite = logs(|| message.receive_at(7, "walked"));
    assert!(rewrite.contains("rewrote sent text"), "{rewrite}");
    assert_eq!(message.received(), "drafts ran ahead");
}

proptest! {
    /// A delta at an offset changes the text as the text up to the offset and the
    /// delta would, and it logs the same.
    #[test]
    fn a_delta_at_an_offset_is_the_text_before_it_and_the_delta(
        start in "[ab\u{e4}]{0,8}",
        deltas in prop::collection::vec(("[ab\u{e4}]{0,6}", 0_usize..12), 1..8),
    ) {
        let (mut by_delta, mut by_text) = (message(), message());
        by_delta.receive(&start);
        by_text.receive(&start);
        for (delta, back) in &deltas {
            let held = by_text.received();
            let mut offset = held.len().saturating_sub(*back);
            while !held.is_char_boundary(offset) {
                offset -= 1;
            }
            let text = format!("{}{delta}", &held[..offset]);
            let logged_text = logs(|| by_text.receive(&text));
            let logged_delta = logs(|| by_delta.receive_at(offset, delta));
            assert_eq!(by_delta.received(), by_text.received());
            assert_eq!(logged_delta.is_empty(), logged_text.is_empty());
        }
    }

    /// Pushed in any pieces, the committed output and the end are what `render` makes
    /// of the whole text.
    #[test]
    fn pushing_keeps_the_rendered_text(
        pieces in prop::collection::vec("[a-z #*`\\n-]{0,12}", 1..12),
    ) {
        let mut message = message();
        let mut text = String::new();
        let mut out = String::new();
        for piece in &pieces {
            text.push_str(piece);
            message.receive(&text);
            out.push_str(&message.push_all());
        }
        out.push_str(&message.finish());
        assert_eq!(out, render(&text, &RenderOptions::new(40).with_answer_mark(true)));
    }
}

/// The message off a terminal.
fn piped() -> Message {
    Message::new(0, RenderOptions::new(40).with_terminal(false))
}

/// What a message off a terminal writes of `text`, pushed in pieces split at `cuts`.
fn piped_out(text: &str, cuts: &[usize]) -> String {
    let mut message = piped();
    let mut out = String::new();
    for &cut in cuts.iter().chain([&text.len()]) {
        message.receive(&text[..cut]);
        out.push_str(&message.push_all());
    }
    out.push_str(&message.finish());
    out
}

#[test]
fn off_a_terminal_a_citation_mark_is_its_number() {
    let text = "It runs [[1]](<https://a.org/x%20y>) and [[12]](<https://b.org/>).\n";
    assert_eq!(piped_out(text, &[]), "It runs [1] and [12].\n");
}

#[test]
fn off_a_terminal_other_brackets_stay_as_they_are() {
    for text in [
        "a [[x]](<https://a.org/>) b",
        "a [[]](<https://a.org/>) b",
        "a [[1]](https://a.org/) b",
        "a [[1]](<https://a.org/ b>) b",
        "a [1](<https://a.org/>) b",
        "a [[1]](<https://a.org/>",
        "ends with [[1]](<",
        "ends with [",
    ] {
        assert_eq!(piped_out(text, &[]), text, "{text:?}");
    }
}

#[test]
fn off_a_terminal_a_mark_cut_by_a_draft_waits_for_its_end() {
    let text = "It runs [[1]](<https://a.org/>).";
    let mut message = piped();
    message.receive("It runs [[1]](<https://a.o");
    assert_eq!(message.push_all(), "It runs");
    message.receive(text);
    assert_eq!(message.push_all(), " [1].");
    assert_eq!(message.finish(), "");
}

proptest! {
    /// Off a terminal, the text cut in any pieces writes what the whole text writes.
    #[test]
    fn off_a_terminal_any_cut_writes_the_same(
        cuts in prop::collection::vec(0_usize..48, 0..6),
    ) {
        let text = "a [[1]](<https://a.org/>) b [[2]] c [[3]](<x>)\n";
        let mut cuts: Vec<usize> = cuts.into_iter().map(|cut| cut.min(text.len())).collect();
        cuts.sort_unstable();
        assert_eq!(piped_out(text, &cuts), "a [1] b [[2]] c [3]\n");
    }
}
