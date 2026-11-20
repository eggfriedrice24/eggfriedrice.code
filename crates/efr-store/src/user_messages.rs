//! The user's own messages of one conversation, for the name check of an exit in `auto`.
//!
//! efr checks whether a user message names a path, a unit or an upload against every
//! message of the conversation, not against the page of newest events that a turn
//! rebuilds its history from (efr's auto spec, section 9.2). A long conversation can
//! push an early "edit my zshrc" out of that page, and the name must not get lost. So
//! this read selects only the events that carry a user message, or take one back,
//! across the whole log of the conversation. It reads the `terminal_attached` events
//! too: the naming rule reads only the newest turns, and never a turn before a pick-up
//! or a resume in another terminal (v0.0.4).

use efr_protocol::{ConversationId, EventEnvelope};
use rusqlite::{Connection, params};

use crate::{StoreError, events};

/// The kinds of the events that [`of_conversation`] reads: a prompt, a steer, the
/// events that take one back, and the moves of the conversation to a terminal.
const KINDS: [&str; 5] = [
    "prompt_queued",
    "turn_steered",
    "prompt_withdrawn",
    "steering_withdrawn",
    "terminal_attached",
];

/// Every `prompt_queued`, `turn_steered`, `prompt_withdrawn`, `steering_withdrawn` and
/// `terminal_attached` of one conversation, oldest first.
pub fn of_conversation(
    conn: &Connection,
    conversation_id: ConversationId,
) -> Result<Vec<EventEnvelope>, StoreError> {
    events::query(
        conn,
        "SELECT seq, conversation_id, created_at, payload FROM events \
         WHERE conversation_id = ?1 AND kind IN (?2, ?3, ?4, ?5, ?6) ORDER BY seq",
        params![conversation_id.to_string(), KINDS[0], KINDS[1], KINDS[2], KINDS[3], KINDS[4]],
    )
}

#[cfg(test)]
mod tests;
