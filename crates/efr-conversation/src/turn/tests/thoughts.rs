//! The end of a thought: a phase of reasoning that ran for 2 s or more leaves one
//! `thought_ended` in the log, before the text that ended it, with its title and its
//! time but never its text. A shorter phase leaves nothing.

use std::time::Duration;

use efr_protocol::{DraftPart, Event};
use efr_provider::{ProviderEvent, StopReason};
use pretty_assertions::assert_eq;
use serde_json::json;
use tokio::sync::broadcast;

use crate::ConversationDraft;
use crate::testing::{Harness, Setup, answer, done, expect_request, failure, hold, request};

fn reasoning(text: &str) -> ProviderEvent {
    ProviderEvent::ReasoningDelta { text: text.to_owned() }
}

fn text(text: &str) -> ProviderEvent {
    ProviderEvent::TextDelta { text: text.to_owned() }
}

/// The next reasoning draft, waiting at most a second of real time.
async fn next_reasoning(receiver: &mut broadcast::Receiver<ConversationDraft>) {
    loop {
        let draft = tokio::time::timeout(Duration::from_secs(1), receiver.recv())
            .await
            .expect("a draft in time")
            .expect("the channel is open");
        if matches!(draft.part, DraftPart::Reasoning { .. }) {
            return;
        }
    }
}

/// Runs a turn whose model reasons for `thinks` on the clock and then answers, and
/// returns its log.
async fn turn_that_thinks_for(thinks: Duration) -> (Harness, Vec<Event>) {
    let setup = Setup::new();
    let state = setup.live_state(&setup.cwd, "why is the disk full");
    let records = vec![
        expect_request(request(vec![setup.prompt(&state, "why is the disk full")])),
        answer(&[reasoning("**Reading the journal**\n\n"), reasoning("The journal is 3 GiB.")]),
        hold(),
        answer(&[text("The journal fills it."), done(StopReason::EndTurn, None)]),
    ];
    let mut receiver = setup.drafts.subscribe();
    let mut h = setup.start(records).await;

    let sent = h.prompt("why is the disk full").await;
    // NOTE: the reasoning draft goes after the turn took the delta in, so the phase
    // runs from here on the clock.
    next_reasoning(&mut receiver).await;
    h.clock.advance(thinks);
    h.provider.handled_through(3);
    h.wait_end(sent.turn_id).await;
    let events = h.events().await;
    (h, events)
}

#[tokio::test]
async fn a_phase_of_three_seconds_with_a_title_gives_one_event_before_the_text() {
    let (h, events) = turn_that_thinks_for(Duration::from_millis(3_200)).await;

    let thoughts: Vec<_> =
        events.iter().filter(|event| matches!(event, Event::ThoughtEnded { .. })).collect();
    let [Event::ThoughtEnded { title, words, secs, .. }] = thoughts.as_slice() else {
        panic!("one thought_ended: {events:?}");
    };
    assert_eq!((title.as_deref(), words.as_deref(), *secs), (Some("Reading the journal"), None, 3));
    let kinds: Vec<&str> = events.iter().map(Event::kind).collect();
    let thought = kinds.iter().position(|kind| *kind == "thought_ended");
    let first_text = kinds.iter().position(|kind| kind.starts_with("assistant_message"));
    assert!(thought < first_text, "the thought ends before its text: {kinds:?}");
    let log = serde_json::to_string(&events).unwrap();
    assert!(!log.contains("3 GiB"), "the reasoning text never goes into the log");
    h.finish();
}

#[tokio::test]
async fn a_phase_of_one_second_gives_no_event() {
    let (h, events) = turn_that_thinks_for(Duration::from_secs(1)).await;

    assert!(!events.iter().any(|event| matches!(event, Event::ThoughtEnded { .. })), "{events:?}");
    h.finish();
}

#[tokio::test]
async fn an_answer_that_fails_while_the_model_reasons_ends_the_phase() {
    let setup = Setup::new();
    let state = setup.live_state(&setup.cwd, "think");
    let records = vec![
        expect_request(request(vec![setup.prompt(&state, "think")])),
        answer(&[reasoning("I weigh the two units of rex.")]),
        hold(),
        failure(json!({ "kind": "unauthorized" })),
    ];
    let mut receiver = setup.drafts.subscribe();
    let mut h = setup.start(records).await;

    let sent = h.prompt("think").await;
    next_reasoning(&mut receiver).await;
    h.clock.advance(Duration::from_secs(4));
    h.provider.handled_through(3);
    let end = h.wait_end(sent.turn_id).await;
    assert!(matches!(end, Event::TurnFailed { .. }), "{end:?}");

    let thoughts: Vec<Event> = h
        .events()
        .await
        .into_iter()
        .filter(|event| matches!(event, Event::ThoughtEnded { .. }))
        .collect();
    assert_eq!(
        thoughts,
        [Event::ThoughtEnded {
            turn_id: sent.turn_id,
            title: None,
            words: Some("I weigh the two units of rex.".to_owned()),
            secs: 4,
        }]
    );
    h.finish();
}
