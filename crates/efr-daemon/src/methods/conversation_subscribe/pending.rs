//! The drafts that wait for a free place in one subscriber's lossy room, merged.
//!
//! A subscriber that reads slower than the turn drafts would lose drafts at its full
//! room. Instead, the live side keeps the drafts that do not fit here, at most one per
//! part: the text of one message, the reasoning of the turn, the input of one tool
//! call, the `context` and the `compacting` status, the wait of a model call
//! (`connecting`, `connected`, `retrying`) and the `limits` of the turn's account. A
//! new draft of a part grows the
//! held one (text and reasoning, at their byte offsets) or replaces it (the others),
//! and the merge goes at the next free place. The subscriber then gets fewer, larger
//! drafts, and every byte of the text and the reasoning.
//!
//! It also knows how far each text and the reasoning went to this subscriber. A draft
//! that repeats bytes it already has is cut to the new ones, so the drafts that it
//! builds again from the turn's live parts after it lost some ([`rebuild`]) and the
//! drafts of the channel that come after them never show a byte twice.
//!
//! A remote subscriber, such as the phone, also has a [`Gate`]: the held drafts go at
//! most once each `conversation.draft_interval_ms`, so the drafts of the time between
//! merge here. A subscriber on the local socket has no gate and gets each draft at once.
//!
//! [`rebuild`]: PendingDrafts::rebuild

use std::collections::VecDeque;
use std::time::Duration;

use efr_conversation::{ConversationDraft, LiveTurn};
use efr_protocol::{DraftPart, Event, Seq, TurnId};
use jiff::Timestamp;

/// When the held drafts of a remote subscriber may go: at most once each interval,
/// and the first at once.
#[derive(Debug, Clone)]
pub(super) struct Gate {
    interval: Duration,
    /// When the last drafts went; `None` before the first.
    last: Option<Timestamp>,
}

impl Gate {
    /// A gate of `interval`; `None` for zero, which sends each draft at once.
    pub(super) fn new(interval: Duration) -> Option<Gate> {
        (!interval.is_zero()).then_some(Gate { interval, last: None })
    }

    /// How long until the held drafts may go at `now`; `None` when they may go now.
    pub(super) fn wait(&self, now: Timestamp) -> Option<Duration> {
        let last = self.last?;
        // A clock that went back counts as no time passed.
        let since = Duration::try_from(now.duration_since(last)).unwrap_or_default();
        self.interval.checked_sub(since).filter(|wait| !wait.is_zero())
    }

    /// Drafts went at `now`.
    pub(super) fn sent(&mut self, now: Timestamp) {
        self.last = Some(now);
    }
}

/// How far the events that the subscriber has ended the drafts of the turn.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Boundary {
    /// The last event that ended the text of a message, the input of a tool call or
    /// a turn ([`ends_drafts`]).
    part: Seq,
    /// The last event that ended a turn.
    turn: Seq,
}

impl Boundary {
    /// Moves the boundary past `event` at `seq`. True when the event ended drafts.
    pub(super) fn pass(&mut self, event: &Event, seq: Seq) -> bool {
        if ends_turn(event) {
            self.turn = self.turn.max(seq);
        }
        if ends_drafts(event) {
            self.part = self.part.max(seq);
            return true;
        }
        false
    }

    /// True when an event that the subscriber has ended what `draft` shows, so the
    /// draft would only show the past again.
    ///
    /// Reasoning ends only with its turn. The next model call of the turn continues
    /// the reasoning text at the next offset, and the reasoning text is never in the
    /// event log (`thought_ended` keeps only a title or the first words), so a
    /// reasoning draft from before the end of a message or the start of a tool
    /// call still holds bytes that the subscriber needs. The limits of the account also
    /// hold for the whole turn: the next model call may tell none.
    pub(super) fn ended(&self, draft: &ConversationDraft) -> bool {
        let boundary = match draft.part {
            DraftPart::Reasoning { .. } | DraftPart::Limits { .. } => self.turn,
            _ => self.part,
        };
        draft.after_seq < boundary
    }
}

/// True for an event after which the drafts made before it show nothing new: the
/// end of the text of a message, the start of a tool call (after the whole answer of
/// the model), the start of a step of the provider's web tool (the message before it
/// is complete), and the end of a turn. efr's view drops old drafts by the same rule.
fn ends_drafts(event: &Event) -> bool {
    matches!(
        event,
        Event::AssistantMessageCompleted { .. }
            | Event::ToolCallStarted { .. }
            | Event::WebCallStarted { .. }
    ) || ends_turn(event)
}

/// True for the end of a turn.
fn ends_turn(event: &Event) -> bool {
    matches!(
        event,
        Event::TurnCompleted { .. }
            | Event::TurnFailed { .. }
            | Event::TurnInterrupted { .. }
            | Event::TurnCancelled { .. }
    )
}

/// The held drafts of one subscription, oldest part first.
#[derive(Debug, Default)]
pub(super) struct PendingDrafts {
    held: VecDeque<ConversationDraft>,
    /// How far the text of the newest message went or waits here: its turn, its index
    /// and its byte end.
    text: Option<(TurnId, u32, u64)>,
    /// How far the reasoning of the newest turn went or waits here: its byte end.
    reasoning: Option<(TurnId, u64)>,
}

impl PendingDrafts {
    /// True when no draft waits.
    pub(super) fn is_empty(&self) -> bool {
        self.held.is_empty()
    }

    /// The oldest held draft, to offer next.
    pub(super) fn pop(&mut self) -> Option<ConversationDraft> {
        self.held.pop_front()
    }

    /// Forgets the held drafts that `boundary` ended ([`Boundary::ended`]).
    pub(super) fn drop_ended(&mut self, boundary: Boundary) {
        self.held.retain(|draft| !boundary.ended(draft));
    }

    /// Holds `draft`: without the bytes that went already, merged with the held draft
    /// of its part.
    pub(super) fn push(&mut self, draft: ConversationDraft) {
        let ConversationDraft { conversation_id, turn_id, after_seq, part } = draft;
        let part = match part {
            DraftPart::Text { index, offset, delta } => {
                let end = match self.text {
                    Some((turn, at, end)) if turn == turn_id && at == index => Some(end),
                    _ => None,
                };
                let Some((offset, delta)) = fresh(end, offset, delta) else {
                    return;
                };
                let new_end = offset.saturating_add(delta.len() as u64);
                self.text = Some((turn_id, index, end.map_or(new_end, |end| end.max(new_end))));
                let grows = self.held.iter_mut().rev().find(|held| {
                    held.turn_id == turn_id
                        && matches!(&held.part, DraftPart::Text { index: at, offset: start, delta: text }
                            if *at == index && start.saturating_add(text.len() as u64) == offset)
                });
                if let Some(held) = grows {
                    if let DraftPart::Text { delta: text, .. } = &mut held.part {
                        text.push_str(&delta);
                    }
                    held.after_seq = held.after_seq.max(after_seq);
                    return;
                }
                DraftPart::Text { index, offset, delta }
            }
            DraftPart::Reasoning { offset, delta, title } => {
                let end = match self.reasoning {
                    Some((turn, end)) if turn == turn_id => Some(end),
                    _ => None,
                };
                let Some((offset, delta)) = fresh(end, offset, delta) else {
                    return;
                };
                let new_end = offset.saturating_add(delta.len() as u64);
                self.reasoning = Some((turn_id, end.map_or(new_end, |end| end.max(new_end))));
                let grows = self.held.iter_mut().rev().find(|held| {
                    held.turn_id == turn_id
                        && matches!(&held.part, DraftPart::Reasoning { offset: start, delta: text, .. }
                            if start.saturating_add(text.len() as u64) == offset)
                });
                if let Some(held) = grows {
                    if let DraftPart::Reasoning { delta: text, title: held_title, .. } =
                        &mut held.part
                    {
                        text.push_str(&delta);
                        // NOTE: the newest draft carries the newest title of its call.
                        *held_title = title;
                    }
                    held.after_seq = held.after_seq.max(after_seq);
                    return;
                }
                DraftPart::Reasoning { offset, delta, title }
            }
            DraftPart::ToolInput { call, tool, bytes, tail } => {
                let same = self.held.iter_mut().find(|held| {
                    held.turn_id == turn_id
                        && matches!(&held.part, DraftPart::ToolInput { call: at, .. } if *at == call)
                });
                if let Some(held) = same {
                    held.part = DraftPart::ToolInput { call, tool, bytes, tail };
                    held.after_seq = held.after_seq.max(after_seq);
                    return;
                }
                DraftPart::ToolInput { call, tool, bytes, tail }
            }
            DraftPart::Context(context) => {
                // NOTE: a `context` draft ends a compaction, so the held `compacting`
                // goes with the older `context`; the new one goes last.
                self.held.retain(|held| {
                    !matches!(held.part, DraftPart::Context(_) | DraftPart::Compacting { .. })
                });
                DraftPart::Context(context)
            }
            DraftPart::Compacting { trigger } => {
                self.held.retain(|held| !matches!(held.part, DraftPart::Compacting { .. }));
                DraftPart::Compacting { trigger }
            }
            // NOTE: only the newest word on the wait of a model call counts.
            part @ (DraftPart::Connecting | DraftPart::Connected | DraftPart::Retrying { .. }) => {
                self.held.retain(|held| !is_call_wait(&held.part));
                part
            }
            // NOTE: only the newest values of the account count.
            part @ DraftPart::Limits { .. } => {
                self.held.retain(|held| !matches!(held.part, DraftPart::Limits { .. }));
                part
            }
            other => other,
        };
        self.held.push_back(ConversationDraft { conversation_id, turn_id, after_seq, part });
    }

    /// Holds again what this subscriber lost of the running turn: its status drafts
    /// (`status`, oldest first) and, from its live parts (`live`), the reasoning and
    /// the text past what went here, and the input of each tool call.
    pub(super) fn rebuild(
        &mut self,
        conversation_id: efr_protocol::ConversationId,
        live: Option<LiveTurn>,
        status: Vec<ConversationDraft>,
    ) {
        for draft in status {
            self.push(draft);
        }
        let Some(live) = live else {
            return;
        };
        let LiveTurn { turn_id, after_seq, index, text, reasoning, title, tools } = live;
        let draft = |part| ConversationDraft { conversation_id, turn_id, after_seq, part };
        if !reasoning.is_empty() {
            self.push(draft(DraftPart::Reasoning { offset: 0, delta: reasoning, title }));
        }
        if !text.is_empty() {
            self.push(draft(DraftPart::Text { index, offset: 0, delta: text }));
        }
        for tool in tools {
            self.push(draft(DraftPart::ToolInput {
                call: tool.call,
                tool: tool.tool,
                bytes: tool.bytes,
                tail: None,
            }));
        }
    }

    /// The start of the subscription showed `live`, the live parts of the running
    /// turn, whole: the text and the reasoning go on past them, so a draft that repeats
    /// their bytes is cut to the new ones. The input of each tool call, which the
    /// start does not show, is held.
    pub(super) fn shown(&mut self, conversation_id: efr_protocol::ConversationId, live: LiveTurn) {
        let LiveTurn { turn_id, after_seq, index, text, reasoning, tools, .. } = live;
        self.text = Some((turn_id, index, text.len() as u64));
        self.reasoning = Some((turn_id, reasoning.len() as u64));
        for tool in tools {
            self.push(ConversationDraft {
                conversation_id,
                turn_id,
                after_seq,
                part: DraftPart::ToolInput {
                    call: tool.call,
                    tool: tool.tool,
                    bytes: tool.bytes,
                    tail: None,
                },
            });
        }
    }
}

/// True for a draft about the wait of a model call for its answer.
fn is_call_wait(part: &DraftPart) -> bool {
    matches!(part, DraftPart::Connecting | DraftPart::Connected | DraftPart::Retrying { .. })
}

/// `delta` at `offset` without the bytes before `end`, the end of what went already;
/// `None` when nothing is new. A delta past `end`, or with an unknown `end`, stays
/// whole: the client fills such a gap from the events.
fn fresh(end: Option<u64>, offset: u64, delta: String) -> Option<(u64, String)> {
    let skip = end.map_or(0, |end| end.saturating_sub(offset));
    if skip == 0 {
        return (!delta.is_empty()).then_some((offset, delta));
    }
    let skip = usize::try_from(skip).unwrap_or(usize::MAX);
    if skip >= delta.len() {
        return None;
    }
    match delta.get(skip..) {
        Some(rest) => Some((offset.saturating_add(skip as u64), rest.to_owned())),
        // NOTE: never for drafts of one text, whose ends are character boundaries; the
        // client cuts the overlap by itself.
        None => Some((offset, delta)),
    }
}

#[cfg(test)]
mod tests;
