use std::str::FromStr;

use efr_protocol::{Event, TurnId};
use efr_provider::{HostedAction, ProviderEvent};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::{LABEL_CHARS, Thoughts, label};

const TURN: &str = "019a9b1c-3d00-7a10-8b20-000000000002";

fn turn() -> TurnId {
    TurnId::from_str(TURN).unwrap()
}

fn start() -> Timestamp {
    Timestamp::from_second(1_800_000_000).unwrap()
}

fn after(millis: i64) -> Timestamp {
    start() + SignedDuration::from_millis(millis)
}

fn reasoning(text: &str) -> ProviderEvent {
    ProviderEvent::ReasoningDelta { text: text.to_owned() }
}

fn thought(title: Option<&str>, words: Option<&str>, secs: u64) -> Event {
    Event::ThoughtEnded {
        turn_id: turn(),
        title: title.map(str::to_owned),
        words: words.map(str::to_owned),
        secs,
    }
}

/// The event that `ender` gives at `at` after a phase of `deltas` that started at
/// [`start`].
fn ended(deltas: &[&str], ender: &ProviderEvent, at: Timestamp) -> Option<Event> {
    let mut thoughts = Thoughts::default();
    for delta in deltas {
        assert_eq!(thoughts.push(&reasoning(delta), start(), turn()), None);
    }
    thoughts.push(ender, at, turn())
}

#[rstest]
#[case::text(ProviderEvent::TextDelta { text: "The disk".to_owned() })]
#[case::tool_call(ProviderEvent::ToolCallStart {
    call_id: "call_1".to_owned(),
    name: "shell".to_owned(),
    freeform: false,
})]
#[case::web_step(ProviderEvent::HostedCallStart {
    call_id: "ws_1".to_owned(),
    action: HostedAction::Search { query: Some("rex".to_owned()) },
})]
fn text_a_tool_call_and_a_web_step_end_the_phase(#[case] ender: ProviderEvent) {
    let event = ended(&["**Reading the logs**\n\nThe journal is big."], &ender, after(3_400));

    assert_eq!(event, Some(thought(Some("Reading the logs"), None, 3)));
}

#[test]
fn a_phase_shorter_than_two_seconds_gives_nothing() {
    let text = ProviderEvent::TextDelta { text: "Done.".to_owned() };

    assert_eq!(ended(&["**Short**"], &text, after(1_999)), None);
    assert_eq!(
        ended(&["**Long enough**"], &text, after(2_000)),
        Some(thought(Some("Long enough"), None, 2)),
        "2 s is enough"
    );
}

#[test]
fn other_events_and_empty_deltas_do_not_end_the_phase() {
    let mut thoughts = Thoughts::default();
    assert_eq!(thoughts.push(&reasoning("I look at "), start(), turn()), None);
    let others = [
        ProviderEvent::TextDelta { text: String::new() },
        reasoning(""),
        ProviderEvent::ToolCallDelta { call_id: "call_1".to_owned(), arguments: "{".to_owned() },
    ];
    for other in &others {
        assert_eq!(thoughts.push(other, after(5_000), turn()), None, "{other:?}");
    }
    assert_eq!(thoughts.push(&reasoning("the units."), after(6_000), turn()), None);

    assert_eq!(
        thoughts.end(after(7_000), turn()),
        Some(thought(None, Some("I look at the units."), 7)),
        "the phase runs from its first delta to its end"
    );
    assert_eq!(thoughts.end(after(9_000), turn()), None, "a phase ends once");
}

#[test]
fn text_with_no_phase_gives_nothing() {
    let mut thoughts = Thoughts::default();

    let text = ProviderEvent::TextDelta { text: "Hi.".to_owned() };
    assert_eq!(thoughts.push(&text, after(5_000), turn()), None);
    assert_eq!(thoughts.end(after(6_000), turn()), None);
}

#[test]
fn the_title_is_the_newest_bold_line_also_across_deltas_and_without_a_newline() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };
    let deltas = ["**Find", "ing the units**\n\nfirst words\n", "**Checking the ", "timer**"];

    assert_eq!(
        ended(&deltas, &text, after(4_000)),
        Some(thought(Some("Checking the timer"), None, 4)),
        "the last line counts at the end, and a title can come in pieces"
    );
}

#[test]
fn a_bold_word_in_a_line_is_no_title() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };
    let deltas = ["The **units** of rex\nare two."];

    assert_eq!(
        ended(&deltas, &text, after(2_500)),
        Some(thought(None, Some("The **units** of rex are two."), 2)),
        "the words keep their marks; a client removes them"
    );
}

#[test]
fn a_line_longer_than_the_limit_is_no_title() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };
    let long = format!("**{}**\n", "a".repeat(super::MAX_LINE));
    let deltas = ["**Short title**\n", long.as_str(), "after"];

    assert_eq!(
        ended(&deltas, &text, after(2_000)),
        Some(thought(Some("Short title"), None, 2)),
        "the long line does not take the place of the title before it"
    );
}

#[test]
fn a_long_title_is_cut_to_eighty_characters_at_a_word() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };
    let title = "word ".repeat(30);
    let delta = format!("**{}**", title.trim());

    let Some(Event::ThoughtEnded { title: Some(title), .. }) =
        ended(&[delta.as_str()], &text, after(2_000))
    else {
        panic!("a thought with a title");
    };
    assert_eq!(title.chars().count(), 79, "16 words of 4 and 15 spaces");
    assert!(title.ends_with("word"), "{title}");
}

#[test]
fn a_phase_of_blanks_only_has_no_words() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };

    assert_eq!(ended(&["\n\n  \t"], &text, after(2_000)), Some(thought(None, None, 2)));
}

#[rstest]
#[case::blanks("  The   user\nasks\t\twhy. ", "The user asks why.")]
#[case::control("a\u{1b}[31mred\u{7}", "a [31mred")]
#[case::empty("", "")]
#[case::cut_at_a_word(&format!("{} tail", "x".repeat(78)), &"x".repeat(78))]
#[case::fits_exactly(&format!("{} y", "x".repeat(78)), &format!("{} y", "x".repeat(78)))]
#[case::one_long_word(&"é".repeat(100), &"é".repeat(LABEL_CHARS))]
fn a_label_is_one_line_of_whole_words(#[case] text: &str, #[case] expected: &str) {
    assert_eq!(label(text), expected);
}

#[test]
fn the_words_come_from_the_start_of_the_phase() {
    let text = ProviderEvent::TextDelta { text: "x".to_owned() };
    let words = "one two three four five six seven eight nine ten eleven twelve thirteen";
    let rest = " more".repeat(400);
    let deltas = [words, rest.as_str()];

    let Some(Event::ThoughtEnded { words: Some(kept), .. }) = ended(&deltas, &text, after(2_000))
    else {
        panic!("a thought with words");
    };
    assert!(kept.starts_with(words), "{kept}");
    assert!(kept.chars().count() <= LABEL_CHARS, "{kept}");
}
