//! The numbers of the context contract: the trigger, the hard cap, the estimate and the
//! budgets of a compaction. The README, section "Context", says how they are used.
//!
//! [`Meter`] keeps the context of a running turn: the last real count and the estimate
//! of the messages added after it. [`context_full`] is the failure of a turn whose
//! context does not fit. [`breakdown`] measures what fills the context, part by part,
//! for `conversation.context`.

use efr_protocol::{ContextUse, ErrorBody, ErrorCode, Event, EventEnvelope};
use efr_provider::{AttachmentPart, Message, Request, attachment_tokens};

pub(crate) mod breakdown;

/// The window that efr counts with for a model whose window it does not know: small
/// enough for every current model, so a compaction comes early rather than late.
pub(crate) const DEFAULT_CONTEXT_WINDOW: u64 = 128_000;

/// The default of [`CompactionConfig::auto_at`], `compaction.auto_at` in `config.toml`.
pub const DEFAULT_AUTO_AT: u32 = 76;

/// The percent of the window that no request may pass: a request estimated above it is
/// never sent; the turn compacts first, or fails when it cannot.
pub(crate) const HARD_CAP_PERCENT: u64 = 95;

/// The bytes that count as one token in the estimate before a call.
pub const BYTES_PER_TOKEN: u64 = 4;

/// The fewest tokens that a pruning must free to be worth a new cache prefix; a pruning
/// that frees less is not done.
pub(crate) const PRUNE_MIN_TOKENS: u64 = 20_000;

/// The tool outputs of the newest messages, up to this many tokens of history, are
/// never pruned.
pub(crate) const PRUNE_KEEP_TOKENS: u64 = 40_000;

/// The budget of the verbatim tail that a summary keeps after it.
pub(crate) const TAIL_TOKENS: u64 = 20_000;

/// The most tokens that the summary itself may have.
pub(crate) const SUMMARY_MAX_OUTPUT_TOKENS: u32 = 8_000;

/// The room for the model's reasoning in the summary request. The Responses API counts
/// reasoning in `max_output_tokens`, so the request's limit is
/// [`SUMMARY_MAX_OUTPUT_TOKENS`] plus this; a summary that reaches the limit is cut
/// off and fails the compaction.
pub(crate) const SUMMARY_REASONING_TOKENS: u32 = 24_000;

/// The compactions in a row, inside one turn, that may leave the context above the
/// trigger before the turn stops compacting.
pub(crate) const BREAKER_TRIES: u32 = 2;

/// What the model reads in place of a pruned tool output.
pub(crate) const PRUNED_OUTPUT_STUB: &str = "[efr removed this output to make room in the \
                                             context. The full output stays in efr's \
                                             recording of the call; run the command again \
                                             if you need it.]";

/// True when a prune gives a tool result with `output` and `attachments` the stub: its
/// output is longer than the stub, or it has an attachment that a model gets as
/// content. A prune and the rebuild of a pruned history share it, and it reads no
/// data, which only a filled window has.
pub(crate) fn prunes_result(output: &str, attachments: &[AttachmentPart]) -> bool {
    output != PRUNED_OUTPUT_STUB
        && (output.len() > PRUNED_OUTPUT_STUB.len()
            || attachments.iter().any(|part| part.attachment.sent.is_some()))
}

/// When a conversation compacts its context on its own (`[compaction]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct CompactionConfig {
    /// True compacts on its own at the trigger. False compacts only on
    /// `conversation.compact`; a request above the hard cap then fails the turn.
    pub auto: bool,
    /// The trigger, in percent of the model's window, from 1 to 99.
    pub auto_at: u32,
}

impl CompactionConfig {
    /// Compaction with `auto` on or off at `auto_at` percent of the window.
    pub fn new(auto: bool, auto_at: u32) -> Self {
        CompactionConfig { auto, auto_at }
    }
}

impl Default for CompactionConfig {
    /// On, at [`DEFAULT_AUTO_AT`] percent.
    fn default() -> Self {
        CompactionConfig::new(true, DEFAULT_AUTO_AT)
    }
}

/// The token limits of one turn's model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct ContextLimits {
    /// The model's window, or `DEFAULT_CONTEXT_WINDOW` when it is not known.
    pub window: u64,
    /// The context size at which an auto compaction runs: `auto_at` percent of the
    /// window, rounded down.
    pub trigger: u64,
    /// The largest request that may be sent: `HARD_CAP_PERCENT` of the window,
    /// rounded down.
    pub hard_cap: u64,
    /// Whether auto compaction is on.
    pub auto: bool,
}

impl ContextLimits {
    /// The limits of a model with `window` tokens (`None` when unknown) under `config`.
    /// An `auto_at` outside 1 to 99 counts as the nearest end.
    pub fn new(window: Option<u64>, config: CompactionConfig) -> Self {
        let window = window.filter(|window| *window > 0).unwrap_or(DEFAULT_CONTEXT_WINDOW);
        let auto_at = u64::from(config.auto_at.clamp(1, 99));
        ContextLimits {
            window,
            trigger: percent_of(window, auto_at),
            hard_cap: percent_of(window, HARD_CAP_PERCENT),
            auto: config.auto,
        }
    }

    /// The size that a client shows as 100%: the trigger, or the hard cap when auto
    /// compaction is off.
    pub fn limit(&self) -> u64 {
        if self.auto { self.trigger } else { self.hard_cap }
    }

    /// The gauge of a context of `tokens` tokens.
    pub fn gauge(&self, tokens: u64) -> ContextUse {
        ContextUse { tokens, limit: self.limit(), window: self.window }
    }

    /// True when a request of `estimate` tokens is at the trigger or above the hard
    /// cap: the guard of a turn compacts it first when auto compaction may run.
    pub fn full(&self, estimate: u64) -> bool {
        estimate >= self.trigger || estimate > self.hard_cap
    }

    /// True when the next turn compacts a request of `estimate` tokens before it sends
    /// it: it is [`full`](Self::full) and auto compaction is on. With auto compaction
    /// off, a request above the hard cap is refused, not compacted. The open breaker of
    /// a turn is not known here.
    pub fn compacts(&self, estimate: u64) -> bool {
        self.auto && self.full(estimate)
    }
}

/// The estimated tokens of `bytes` bytes of request JSON: one token per
/// [`BYTES_PER_TOKEN`] bytes, rounded up.
pub(crate) fn estimate_tokens(bytes: u64) -> u64 {
    bytes.div_ceil(BYTES_PER_TOKEN)
}

fn percent_of(window: u64, percent: u64) -> u64 {
    window.saturating_mul(percent) / 100
}

/// The estimated tokens of the whole of `request`: its JSON, system prompt, tool
/// definitions and messages, at [`BYTES_PER_TOKEN`], and the attachments that it sends
/// as content ([`attachment_tokens`]).
pub(crate) fn request_tokens(request: &Request) -> u64 {
    let attachments: u64 = request.messages.iter().map(attachment_tokens).sum();
    estimate_tokens(json_len(request)).saturating_add(attachments)
}

/// The estimated tokens of `message`: its JSON, and the attachments that it sends as
/// content, whose bytes are not in the JSON.
pub(crate) fn message_tokens(message: &Message) -> u64 {
    estimate_tokens(json_len(message)).saturating_add(attachment_tokens(message))
}

/// The length of `value` as JSON, counted as it is written, so no copy of a request or
/// of a history is made to measure it; 0 when it cannot be written.
pub(crate) fn json_len(value: &impl serde::Serialize) -> u64 {
    let mut counter = ByteCounter(0);
    match serde_json::to_writer(&mut counter, value) {
        Ok(()) => counter.0,
        Err(_) => 0,
    }
}

/// A writer that keeps only the count of the bytes written to it.
struct ByteCounter(u64);

impl std::io::Write for ByteCounter {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0 += bytes.len() as u64;
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The context of a turn as it grows: the last real count, and the estimate of the
/// messages added after it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Meter {
    /// The last real count: the input plus the output of the last model call, or the
    /// context at the end of the previous turn. `None` when no count is known since the
    /// last compaction.
    base: Option<u64>,
    /// The estimated tokens of the messages added after `base`.
    added: u64,
}

impl Meter {
    /// A meter that starts from `base`, the context at the end of the previous turn.
    pub(crate) fn new(base: Option<u64>) -> Self {
        Meter { base, added: 0 }
    }

    /// `message` joins the context.
    pub(crate) fn add(&mut self, message: &Message) {
        self.added = self.added.saturating_add(message_tokens(message));
    }

    /// A model call reported `tokens` as its input plus its output: the new base.
    pub(crate) fn counted(&mut self, tokens: u64) {
        self.base = Some(tokens);
        self.added = 0;
    }

    /// A compaction changed the history: no count is known until the next call.
    pub(crate) fn reset(&mut self) {
        *self = Meter::default();
    }

    /// The estimated context of `request`: the base plus what came after it, or
    /// without a base the estimate of the whole request.
    pub(crate) fn estimate(&self, request: &Request) -> u64 {
        self.known().unwrap_or_else(|| request_tokens(request))
    }

    /// The base plus what came after it; `None` without a base.
    pub(crate) fn known(&self) -> Option<u64> {
        self.base.map(|base| base.saturating_add(self.added))
    }
}

/// The context at the end of the newest turn of `page`, the base of the estimate of the
/// next turn, which runs with `model`. `None` when a compaction came after it, when the
/// newest turn was cancelled or has no end (its messages are in the history, but in no
/// count), when the newest ended turn has no `context` (a turn from before efr counted
/// it, or one that ended before it sent anything) or no real count (no call of it
/// reported its usage): its messages are then not in any count, and an estimate is no
/// base. `None` too when the newest turn ran with another model or another provider,
/// as before a switch: that count says nothing about the tokens of `model` at
/// `provider`. A turn that recorded no provider counts as the same provider.
pub(crate) fn context_base(
    page: &[EventEnvelope],
    model: &str,
    provider: Option<&str>,
) -> Option<u64> {
    let (turn, tokens) = page.iter().rev().find_map(|envelope| match &envelope.event {
        Event::ConversationCompacted(_)
        | Event::TurnCancelled { .. }
        | Event::TurnStarted { .. } => Some(None),
        Event::TurnCompleted { turn_id, context, usage, .. }
        | Event::TurnFailed { turn_id, context, usage, .. }
        | Event::TurnInterrupted { turn_id, context, usage, .. } => {
            let counted = usage.is_some_and(|usage| usage.context_tokens > 0);
            Some(context.filter(|_| counted).map(|context| (*turn_id, context.tokens)))
        }
        _ => None,
    })??;
    let other_model = page.iter().rev().find_map(|envelope| match &envelope.event {
        Event::TurnStarted { turn_id, settings, .. } if *turn_id == turn => {
            Some(settings.as_ref().is_some_and(|settings| {
                let other_provider = match (settings.provider.as_deref(), provider) {
                    (Some(was), Some(now)) => was != now,
                    _ => false,
                };
                settings.model != model || other_provider
            }))
        }
        _ => None,
    });
    (other_model != Some(true)).then_some(tokens)
}

/// Why a turn's context does not fit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Full {
    /// The next request is estimated above the hard cap, and the turn cannot compact.
    Cap,
    /// The provider refused the request, and auto compaction is off.
    Refused,
    /// The compaction to make room failed: after the provider refused the request
    /// (`refused`), or before a request above the hard cap. `failure` is why the
    /// summary failed, in one sentence.
    CompactionFailed { refused: bool, failure: String },
    /// Nothing lay before the tail, so a compaction frees no room: after the provider
    /// refused the request (`refused`), or before a request above the hard cap. A
    /// manual compaction frees nothing either, so the way out is a new conversation.
    TailTooLarge { refused: bool },
    /// The compactions of this turn did not free enough room.
    Breaker,
    /// The provider refused the request again after a compaction.
    StillRefused,
}

/// The `turn_failed` body of a turn whose context of `tokens` tokens does not fit:
/// code `internal`, data `{"cause": "context_overflow", "tokens", "window"}`, and a
/// message that names the cause and the way out.
pub(crate) fn context_full(why: Full, tokens: u64, limits: &ContextLimits) -> ErrorBody {
    let (size, window, cap) = (kilo(tokens), kilo(limits.window), kilo(limits.hard_cap));
    let why_tail = matches!(why, Full::TailTooLarge { .. });
    let message = match why {
        Full::Cap => {
            format!("the context is full: about {size} of {window} tokens, above the cap of {cap}")
        }
        Full::Refused => {
            format!("the context is full: the model refused about {size} of {window} tokens")
        }
        Full::CompactionFailed { refused, failure } => {
            let failed = format!("the context is full and the compaction failed ({failure})");
            if refused {
                format!("{failed}: the model refused about {size} of {window} tokens")
            } else {
                format!("{failed}: about {size} of {window} tokens, above the cap of {cap}")
            }
        }
        Full::Breaker => format!(
            "the context is full: compaction did not free enough room (still about {size} of {window} tokens)"
        ),
        Full::StillRefused => format!(
            "the context is still full after a compaction: the model refused about {size} of {window} tokens"
        ),
        Full::TailTooLarge { refused } => {
            let full = "the context is full and the newest messages alone do not fit";
            if refused {
                format!("{full}: the model refused about {size} of {window} tokens")
            } else {
                format!("{full}: about {size} of {window} tokens, above the cap of {cap}")
            }
        }
    };
    // NOTE: a manual compaction keeps the same tail, so it frees nothing either.
    let way_out = if why_tail {
        "start a new conversation"
    } else {
        "run ,compact or start a new conversation"
    };
    ErrorBody::new(ErrorCode::Internal, format!("{message}; {way_out}")).with_data(
        serde_json::json!({
            "cause": CONTEXT_OVERFLOW,
            "tokens": tokens,
            "window": limits.window,
        }),
    )
}

/// The `cause` of a `turn_failed` whose context did not fit.
pub(crate) const CONTEXT_OVERFLOW: &str = "context_overflow";

/// `tokens` as a person reads it: `950`, `3.2k`, `281k`.
pub(crate) fn kilo(tokens: u64) -> String {
    match tokens {
        0..1_000 => tokens.to_string(),
        1_000..10_000 => {
            let tenths = (tokens + 50) / 100;
            format!("{}.{}k", tenths / 10, tenths % 10)
        }
        _ => format!("{}k", (tokens + 500) / 1_000),
    }
}

#[cfg(test)]
mod tests;
