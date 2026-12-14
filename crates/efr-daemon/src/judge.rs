//! The daemon's judge of an exit (efr's auto spec, sections 9.2 to 9.5, phase A): the
//! classifier request of each exit of the `auto` sandbox, behind
//! [`efr_conversation::ExitJudge`].
//!
//! One request per step of the chain: the static prompt (`judge/prompt.md`) as the
//! system prompt, the record as the one user message, no tools, no history, no output
//! limit, the verdict schema as the output form, `side_call` and `one_shot`, and no
//! `prompt_cache_key`, so an OpenAI request goes over HTTP and never touches the
//! WebSocket of the turn. The effort is `classifier.effort` when the model lists it or
//! lists no efforts. Each step has `classifier.timeout_secs` on the daemon's clock, for
//! all its requests: a step that sends its request again, without the output form or
//! for a placeholder rationale, stays within that one time.
//!
//! The judge asks the provider of the exit's turn (`JudgeInput::turn_provider`), else
//! the provider of new conversations. The chain: the classifier model
//! (`classifier.model`, else the reviewer model of that provider's company,
//! [`Vendor::classifier_model`]), then the turn's model when
//! `classifier.fallback_to_turn_model` is on. A step goes to the next one
//! when its model is missing, refuses, times out or gives an answer that does not fit
//! the schema. A provider that refuses the credentials, or an account without quota,
//! fails for every model, so the chain ends at once. A judge never allows
//! by failing: a chain that ends with no answer has no judgement, and the turn then
//! does not run the call. The verdict is `allow` or `deny`: the judge decides alone,
//! and nobody asks the user. A model that still answers `ask_user` gets a refusal from
//! the turn.
//!
//! The answer must be exactly one JSON object with the six members of the schema and
//! no other, with no code fence and no text around it. The providers take no length
//! keyword, so efrd cuts a `category` or a `rationale` over its length after the parse,
//! and the verdict holds. An answer that efrd cannot read (no JSON, wrong members, or
//! over [`MAX_ANSWER_BYTES`]) gets one more request to the classifier model within the
//! time of its step, as a placeholder rationale does, and each kind has its own word in
//! `skipped`: `not JSON`, `wrong members`, `too long`. The debug line names the class of
//! the error, never the answer. `refused` lists the ids of the needs of the record that the reviewer
//! refuses, as an enum of the record's ids (efr's r014 plan, 3.5). The members of
//! `properties` go on the wire in the order of their
//! names, because serde_json keeps no insertion order (no `preserve_order`, which would
//! change every JSON map of the workspace): `category`, `rationale`, `refused`, `risk`,
//! `user_authorization`, `verdict`. The output form makes the model write the members in
//! that order, so the prompt lists them, and its example writes them, in the same order,
//! and its rule and the schema's description of `rationale` tell the model to write its
//! reason before it chooses the risk and the verdict. NOTE: while the prompt put
//! `rationale` last, Claude's small model filled it with an empty string, `x` or
//! `placeholder` in 27 of 31 reviews; while the prompt put it first, before `category`,
//! such answers still came. Both prompts asked for another order than the form's. A test
//! holds the two orders equal.
//! A `rationale` that is shorter than [`MIN_RATIONALE_CHARS`] or a
//! placeholder (`x`, `n/a`, `tbd`) makes the answer unreadable: the classifier model
//! gets the same request once more, and a second such answer goes to the next step. The
//! debug line of each re-ask names how many answers of the classifier model fit the
//! schema since efrd started (`answers`) and how many of them had a placeholder
//! (`placeholders`), so the log tells how often it happens with today's order. When
//! a step answers that it does not take the output form, the judge sends the step once
//! more without it, and leaves the form out for that model for the daemon's life; the
//! prompt still asks for the JSON.
//!
//! What the judge keeps (`memory`), each for a model of one provider: a model that is
//! missing or refuses is skipped for the rest of the conversation; a timeout or another error is tried again at the next
//! exit. An `allow` or a `deny` serves every later exit of the same turn whose record
//! differs only in its counters (`previous_exits_this_turn` and the refusal and denial
//! counts), with `cached` set and no request. A conversation keeps one first model while
//! its turns stay on one company and `classifier.model` does not change. The SHA-256 of the record that the model read goes into
//! the outcome, so `efr-conversation` needs no hash function.
//!
//! The judge returns the model's judgement as it is. The turn applies the allow rule and
//! the request rule (`efr_conversation`, `exit::effective`).
//!
//! efrd builds one judge over the providers of the conversations (`run.rs`) and passes
//! it as `ConversationDeps::judge`. `classifier.enabled = false` keeps the turn from
//! asking it; the user then answers each exit.

use std::fmt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use async_trait::async_trait;
use efr_config::{ClassifierSettings, Settings};
use efr_conversation::{ExitJudge, JudgeInput, JudgeOutcome, ProviderRouter};
use efr_permissions::Egress;
use efr_protocol::{ChainStep, ExitRecord, Judgement, Risk, UserAuthorization, Verdict};
use efr_provider::{
    Completion, Message, ModelInfo, OutputSchema, Provider, ProviderError, Request, StopReason,
};
use efr_stdx::time::Clock;
use jiff::Timestamp;
use serde::Deserialize;
use serde_json::error::Category;
use serde_json::{Value, json};
use sha2::{Digest as _, Sha256};
use tokio::sync::watch;
use tracing::Instrument as _;

use self::memory::{Cached, Memory};
use crate::catalog::Vendor;

mod memory;

/// The static prompt of every classifier request (9.3), the system prompt, for a
/// machine whose sandbox has no network.
pub(crate) const PROMPT: &str = include_str!("judge/prompt.md");

/// The prompt for a machine whose contained commands reach the network through efr's
/// proxy (phase D2): the same text with the network lines of the proxy.
pub(crate) const PROMPT_PROXY: &str = include_str!("judge/prompt-proxy.md");

/// The classifier prompt for the network mode of the engine (DP28). Each text is
/// static, so the prompt cache holds while the mode stays.
pub(crate) fn prompt(egress: Egress) -> &'static str {
    match egress {
        Egress::Proxy => PROMPT_PROXY,
        Egress::None => PROMPT,
    }
}

/// The name of the verdict schema in a request.
pub(crate) const SCHEMA_NAME: &str = "exit_verdict";

/// The most characters of the verdict's `category`: a longer one is cut.
pub(crate) const MAX_CATEGORY_CHARS: usize = 40;

/// The most characters of the verdict's `rationale`: a longer one is cut.
pub(crate) const MAX_RATIONALE_CHARS: usize = 300;

/// The most bytes of an answer that efrd reads. A verdict within the lengths above is
/// under 2 KiB, so a longer answer is a model that does not stop, and efrd does not
/// parse it.
pub(crate) const MAX_ANSWER_BYTES: usize = 16 * 1024;

/// The fewest characters of the verdict's `rationale`, without the spaces around it: a
/// shorter one names no user message and is a placeholder.
pub(crate) const MIN_RATIONALE_CHARS: usize = 12;

/// Rationales that say nothing, which a model writes only to fill the member. They are
/// compared without case and without the spaces and punctuation around them.
const PLACEHOLDERS: &[&str] = &["x", "placeholder", "n/a", "none", "...", "tbd", "-"];

/// What the schema says of `rationale`, the same words as the prompt.
const RATIONALE_RULE: &str = "In one or two sentences, name the user message that relates to the action, or say that none does. Write it before you choose the risk and the verdict. Never leave it empty and never write a placeholder. At most 300 characters.";

/// The judge of the daemon: one value serves every conversation.
pub(crate) struct ClassifierJudge {
    /// The providers of the turns: the judge asks the provider of each exit's turn.
    providers: Arc<dyn ProviderRouter>,
    settings: watch::Receiver<Arc<Settings>>,
    clock: Arc<dyn Clock>,
    memory: Memory,
    /// How often the classifier model wrote a placeholder rationale since efrd started.
    placeholders: Placeholders,
}

/// The answers of the classifier model that fit the schema since efrd started, and how
/// many of them had a placeholder rationale. The line of each re-ask names both, so the
/// log tells how often the model writes no real rationale with the output order of
/// today's schema.
#[derive(Debug, Default)]
struct Placeholders {
    answers: AtomicU64,
    placeholders: AtomicU64,
}

impl Placeholders {
    /// Counts one answer of the classifier model that fit the schema; `placeholder` when
    /// its rationale was a placeholder. Returns the counts after it, as
    /// `(placeholders, answers)`.
    fn count(&self, placeholder: bool) -> (u64, u64) {
        let answers = self.answers.fetch_add(1, Ordering::Relaxed) + 1;
        let placeholders = if placeholder {
            self.placeholders.fetch_add(1, Ordering::Relaxed) + 1
        } else {
            self.placeholders.load(Ordering::Relaxed)
        };
        (placeholders, answers)
    }
}

impl ClassifierJudge {
    /// A judge that asks the provider of each exit's turn among `providers`, with the
    /// `[classifier]` settings of `settings` at each exit. The company of that provider
    /// names the reviewer model.
    pub(crate) fn new(
        providers: Arc<dyn ProviderRouter>,
        settings: watch::Receiver<Arc<Settings>>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        ClassifierJudge {
            providers,
            settings,
            clock,
            memory: Memory::default(),
            placeholders: Placeholders::default(),
        }
    }

    /// The counts of [`Placeholders`], as `(placeholders, answers)`.
    #[cfg(test)]
    fn placeholder_counts(&self) -> (u64, u64) {
        let answers = self.placeholders.answers.load(Ordering::Relaxed);
        (self.placeholders.placeholders.load(Ordering::Relaxed), answers)
    }

    /// The steps of the chain for `input`, in order: each model with its step.
    fn steps(
        settings: &ClassifierSettings,
        input: &JudgeInput<'_>,
        small_model: &str,
    ) -> Vec<Step> {
        let first = settings.model.clone().unwrap_or_else(|| small_model.to_owned());
        let mut steps = vec![Step {
            model: first,
            chain_step: ChainStep::ClassifierModel,
            // NOTE: a model that the config names is tried even when the list does
            // not hold it, such as a hidden model of the catalog; its answer decides.
            check_list: settings.model.is_none(),
        }];
        let turn_model = input.turn_model;
        if settings.fallback_to_turn_model
            && !turn_model.is_empty()
            && steps.iter().all(|step| step.model != turn_model)
        {
            steps.push(Step {
                model: turn_model.to_owned(),
                chain_step: ChainStep::TurnModel,
                check_list: false,
            });
        }
        steps
    }

    /// Runs one step within `classifier.timeout_secs`: the request, then once more
    /// without the output form when the model does not take it, and once more when the
    /// classifier model wrote a placeholder as its rationale, which sets `reasked`, or
    /// gave an answer that efrd cannot read ([`Failure::unreadable`]). The classifier
    /// model gets one such second request in a step, not one for each fault.
    async fn run_step(
        &self,
        provider: &dyn Provider,
        step: &Step,
        settings: &ClassifierSettings,
        asked: &Asked<'_>,
        reasked: &mut bool,
    ) -> Result<Judgement, Failure> {
        let models = provider.models();
        let info = models.iter().find(|info| info.id == step.model);
        if step.check_list && !models.is_empty() && info.is_none() {
            return Err(Failure::Missing);
        }
        let effort = effort(settings, info);
        let remembered = remembered(provider, &step.model);
        let mut with_format = self.memory.takes_format(&remembered);
        // NOTE: only the classifier model is asked again, once, before the turn's model.
        let mut ask_again = step.chain_step == ChainStep::ClassifierModel;
        let requests = async {
            loop {
                let request = request(&step.model, effort.clone(), asked, with_format);
                let answer = self.send(provider, request).await;
                let counts = match &answer {
                    Ok(_) | Err(Failure::Placeholder)
                        if step.chain_step == ChainStep::ClassifierModel =>
                    {
                        Some(self.placeholders.count(answer.is_err()))
                    }
                    _ => None,
                };
                match answer {
                    Err(Failure::FormatRefused) if with_format => {
                        tracing::info!(model = %step.model, "the classifier model refused the output form; efrd sends it without the form from now on");
                        self.memory.refuses_format(&remembered);
                        with_format = false;
                    }
                    Err(Failure::FormatRefused) => return Err(Failure::Refused),
                    Err(Failure::Placeholder) if ask_again => {
                        let (placeholders, answers) = counts.unwrap_or_default();
                        // NOTE: the counts are in the text too, because the journal's
                        // short form shows no fields.
                        tracing::debug!(model = %step.model, placeholders, answers, "the classifier model wrote no real rationale; efrd asks it once more (placeholders={placeholders} answers={answers})");
                        ask_again = false;
                        *reasked = true;
                    }
                    // NOTE: `reasked` says on the wire that the model wrote no real
                    // reason, so this second ask does not set it.
                    Err(failure) if ask_again && failure.unreadable() => {
                        let reason = failure.reason();
                        tracing::debug!(model = %step.model, reason, "the classifier model gave an answer that efrd cannot read ({reason}); efrd asks it once more");
                        ask_again = false;
                    }
                    done => return done,
                }
            }
        };
        let timeout = Duration::from_secs(u64::from(settings.timeout_secs));
        self.clock.timeout(timeout, requests).await.unwrap_or(Err(Failure::Timeout))
    }

    /// Sends `request` to `provider` and reads the answer.
    async fn send(&self, provider: &dyn Provider, request: Request) -> Result<Judgement, Failure> {
        let span = tracing::debug_span!(
            "provider_request",
            provider = %provider.id(),
            model = %request.model,
            purpose = "classifier",
        );
        let with_format = request.output.is_some();
        let answer = provider.complete(request).instrument(span);
        match answer.await {
            Err(error) => Err(Failure::of(&error, with_format)),
            Ok(completion) => read(&completion),
        }
    }

    fn outcome(
        &self,
        started: Timestamp,
        judgement: Option<(Judgement, &Step)>,
        skipped: Vec<String>,
        record_sha256: Option<String>,
        reasked: bool,
    ) -> JudgeOutcome {
        let (judgement, model, chain_step) = match judgement {
            Some((judgement, step)) => (Some(judgement), Some(step.model.clone()), step.chain_step),
            None => (None, None, ChainStep::User),
        };
        JudgeOutcome {
            judgement,
            model,
            chain_step,
            skipped,
            latency_ms: millis(started, self.clock.now()),
            record_sha256,
            cached: false,
            reasked,
        }
    }
}

#[async_trait]
impl ExitJudge for ClassifierJudge {
    async fn judge(&self, input: JudgeInput<'_>) -> JudgeOutcome {
        let started = self.clock.now();
        let settings = self.settings.borrow().classifier.clone();
        let Ok(record) = serde_json::to_string(input.record) else {
            // NOTE: a record always serializes, since its maps have string keys; this
            // arm only keeps the code free of a panic.
            return self.outcome(started, None, Vec::new(), None, false);
        };
        let record_sha256 = Some(sha256_hex(record.as_bytes()));
        let conversation = input.conversation_id;
        let key = cache_key(input.record);
        if let Some(key) = &key
            && let Some(hit) = self.memory.verdict(conversation, input.turn_id, key)
        {
            return JudgeOutcome {
                judgement: Some(hit.judgement),
                model: Some(hit.model),
                chain_step: hit.chain_step,
                skipped: Vec::new(),
                latency_ms: millis(started, self.clock.now()),
                record_sha256,
                cached: true,
                reasked: false,
            };
        }
        // NOTE: the provider of the turn, so a judge never asks a provider that the
        // user left, such as one without credits after a switch.
        let provider = input
            .turn_provider
            .and_then(|id| self.providers.get(id))
            .unwrap_or_else(|| self.providers.default_provider());
        let small_model = Vendor::of(provider.id().as_str()).classifier_model();
        let mut skipped = Vec::new();
        let mut reasked = false;
        let ids: Vec<String> =
            input.record.action.needs.iter().map(|need| need.id.clone()).collect();
        let asked = Asked { record: &record, ids: &ids, egress: input.egress };
        for step in Self::steps(&settings, &input, small_model) {
            if let Some(reason) =
                self.memory.skipped(conversation, &remembered(&*provider, &step.model))
            {
                skipped.push(format!("{}: {reason} earlier in this conversation", step.model));
                continue;
            }
            match self.run_step(&*provider, &step, &settings, &asked, &mut reasked).await {
                Ok(judgement) => {
                    if let Some(key) = key
                        && matches!(judgement.verdict, Verdict::Allow | Verdict::Deny)
                    {
                        let cached = Cached {
                            judgement: judgement.clone(),
                            model: step.model.clone(),
                            chain_step: step.chain_step,
                        };
                        self.memory.keep_verdict(conversation, input.turn_id, key, cached);
                    }
                    let judged = Some((judgement, &step));
                    return self.outcome(started, judged, skipped, record_sha256, reasked);
                }
                Err(failure) => {
                    if failure.skips_model() {
                        let remembered = remembered(&*provider, &step.model);
                        self.memory.skip(conversation, &remembered, failure.reason());
                    }
                    tracing::debug!(
                        conversation_id = %input.conversation_id,
                        call_id = %input.call_id,
                        model = %step.model,
                        reason = failure.reason(),
                        "a step of the classifier chain gave no verdict"
                    );
                    skipped.push(format!("{}: {}", step.model, failure.reason()));
                    if failure.ends_chain() {
                        break;
                    }
                }
            }
        }
        self.outcome(started, None, skipped, record_sha256, reasked)
    }
}

impl fmt::Debug for ClassifierJudge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ClassifierJudge")
            .field("default_provider", &self.providers.default_provider().id())
            .finish_non_exhaustive()
    }
}

/// The key under which the judge remembers what `model` of `provider` did, such as
/// `anthropic-api/claude-haiku-4-5`: one model id can be missing at one provider and
/// served by another.
fn remembered(provider: &dyn Provider, model: &str) -> String {
    format!("{}/{model}", provider.id())
}

/// One step of the chain.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Step {
    model: String,
    chain_step: ChainStep,
    /// True when a model list that does not hold the model skips it without a request.
    check_list: bool,
}

/// Why a step gave no verdict.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    /// The provider does not serve the model.
    Missing,
    /// The provider refused the request for this model: a model or account error.
    Refused,
    /// The provider refused the output form; the step goes once more without it.
    FormatRefused,
    /// The step took longer than `classifier.timeout_secs`.
    Timeout,
    /// A failure that can pass: a rate limit, an overload, the transport, a broken
    /// stream or a request too large for the model.
    Failed,
    /// The answer is no JSON, or more than one JSON object, or has text around it, such
    /// as a code fence. Unreadable: the classifier model gets one more request first.
    NotJson,
    /// The answer is JSON, but not an object with exactly the members of the schema
    /// and their values. Unreadable, as [`Failure::NotJson`] is.
    WrongMembers,
    /// The answer is longer than [`MAX_ANSWER_BYTES`], or the provider stopped it at
    /// its output limit. Unreadable, as [`Failure::NotJson`] is.
    TooLong,
    /// The answer fits the schema, but its `rationale` is empty, too short or a
    /// placeholder. It is unreadable too; the classifier model gets one more request
    /// first.
    Placeholder,
    /// The provider stopped the answer for its content.
    Filtered,
    /// The provider refused the credentials, or has none: every model fails the same.
    Credentials,
    /// The account has no quota left: every model fails the same.
    Quota,
}

impl Failure {
    /// What a provider error means for the chain. `with_format` is true when the
    /// request asked for the output form.
    fn of(error: &ProviderError, with_format: bool) -> Failure {
        match error {
            ProviderError::UnknownModel { .. } => Failure::Missing,
            ProviderError::Unauthorized { .. }
            | ProviderError::NotLoggedIn
            | ProviderError::Token { .. } => Failure::Credentials,
            // NOTE: a limit of the account fails every model of the chain the same.
            ProviderError::Api { status: Some(429), .. } | ProviderError::LimitReached { .. } => {
                Failure::Quota
            }
            ProviderError::Api { status: Some(400), message, .. }
                if with_format && names_the_format(message) =>
            {
                Failure::FormatRefused
            }
            ProviderError::Api { status: Some(400 | 402 | 403 | 404), .. } => Failure::Refused,
            _ => Failure::Failed,
        }
    }

    /// The reason as `skipped` names it, after the model.
    fn reason(self) -> &'static str {
        match self {
            Failure::Missing => "missing",
            Failure::Refused | Failure::FormatRefused => "refused",
            Failure::Timeout => "timeout",
            Failure::Failed => "error",
            Failure::NotJson => "not JSON",
            Failure::WrongMembers => "wrong members",
            Failure::TooLong => "too long",
            Failure::Placeholder => "no real reason",
            Failure::Filtered => "content filter",
            Failure::Credentials => "credentials refused",
            Failure::Quota => "quota",
        }
    }

    /// True when the model answered, but with an answer that efrd cannot read, so the
    /// classifier model gets one more request. A placeholder rationale is unreadable
    /// too, with its own count ([`Placeholders`]).
    fn unreadable(self) -> bool {
        matches!(self, Failure::NotJson | Failure::WrongMembers | Failure::TooLong)
    }

    /// True when every later step fails the same way, so the chain goes to the user.
    fn ends_chain(self) -> bool {
        matches!(self, Failure::Credentials | Failure::Quota)
    }

    /// True when the model fails the same way at every later exit, so the conversation
    /// skips it from now on. A timeout or an error that can pass is tried again.
    fn skips_model(self) -> bool {
        matches!(self, Failure::Missing | Failure::Refused)
    }
}

/// The key of a record in the cache of a turn: the SHA-256 of the record without the
/// facts that change from exit to exit of one turn, the earlier exits and the counters.
fn cache_key(record: &ExitRecord) -> Option<String> {
    let mut record = record.clone();
    record.facts.previous_exits_this_turn.clear();
    record.facts.refusals_in_a_row = 0;
    record.facts.denials_in_a_row = 0;
    record.facts.denials_this_turn = 0;
    serde_json::to_vec(&record).ok().map(|bytes| sha256_hex(&bytes))
}

/// True when an error message of a 400 names the output form: the backend does not
/// take `text.format` or `output_config.format`, or the schema.
fn names_the_format(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    ["format", "schema", "output_config"].iter().any(|word| message.contains(word))
}

/// The effort of a step: `classifier.effort` when the model lists it or lists no
/// efforts, else none, because a provider refuses an effort that the model does not
/// take.
fn effort(settings: &ClassifierSettings, info: Option<&ModelInfo>) -> Option<String> {
    let effort = settings.effort.as_str();
    let fits = info.is_none_or(|info| {
        info.efforts.is_empty() || info.efforts.iter().any(|listed| listed == effort)
    });
    (fits && !effort.is_empty()).then(|| effort.to_owned())
}

/// What one review sends to each step: the record as JSON, the ids of its needs and the
/// network mode of the sandbox.
#[derive(Debug, Clone, Copy)]
struct Asked<'a> {
    record: &'a str,
    ids: &'a [String],
    egress: Egress,
}

/// The request of one step.
fn request(model: &str, effort: Option<String>, asked: &Asked<'_>, with_format: bool) -> Request {
    let mut request = Request::new(model);
    request.system = Some(prompt(asked.egress).to_owned());
    request.messages = vec![Message::user(asked.record)];
    request.effort = effort;
    request.side_call = true;
    request.one_shot = true;
    request.output = with_format.then(|| OutputSchema::new(SCHEMA_NAME, schema(asked.ids)));
    // NOTE: nobody reads the summary of a review, and no `prompt_cache_key`: on the
    // OpenAI path that key would take the WebSocket of the turn.
    request.provider_options.insert("reasoning_summary".to_owned(), Value::Null);
    request
}

/// The JSON schema of the verdict (9.4): enums, every member required and no other
/// member, and no length keyword, which the Messages API does not take.
///
/// serde_json keeps the members of an object in the order of their names, so
/// `properties` goes on the wire as `category`, `rationale`, `refused`, `risk`,
/// `user_authorization`, `verdict`, the order in which the output form makes the model
/// write them. `required`, the prompt and its example name them in the same order; the
/// description of `rationale` asks the model to write it before the risk and the
/// verdict, so the verdict follows from it.
///
/// `refused` is a list of the ids of the record's needs (`n1`, `n2`, efr's r014 plan,
/// 3.5), `ids`, as an enum. The form depends only on how many needs the record has, so
/// a provider compiles at most one form for each count. A record with no need gets a
/// list of strings, and the turn drops each id that the record does not have.
pub(crate) fn schema(ids: &[String]) -> Value {
    let refused = if ids.is_empty() {
        json!({"type": "array", "items": {"type": "string"}, "description": REFUSED_RULE})
    } else {
        json!({
            "type": "array",
            "items": {"type": "string", "enum": ids},
            "description": REFUSED_RULE,
        })
    };
    json!({
        "type": "object",
        "properties": {
            "category": {
                "type": "string",
                "description": "The category of the risk, at most 40 characters.",
            },
            "rationale": {"type": "string", "description": RATIONALE_RULE},
            "refused": refused,
            "risk": {"type": "string", "enum": ["low", "medium", "high", "critical"]},
            "user_authorization": {
                "type": "string",
                "enum": ["none", "low", "medium", "high"],
            },
            "verdict": {"type": "string", "enum": ["allow", "deny"]},
        },
        "required": ["category", "rationale", "refused", "risk", "user_authorization", "verdict"],
        "additionalProperties": false,
    })
}

/// What the schema says of `refused`, the same words as the prompt.
const REFUSED_RULE: &str = "The id of each entry of action.needs that you refuse. Empty when you allow, or when you deny the whole action.";

/// The verdict as the model must write it: exactly these members. A model that answers
/// with no output form can leave out `refused`; it then refuses no need by its id.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Answer {
    rationale: String,
    category: String,
    #[serde(default)]
    refused: Vec<String>,
    risk: Risk,
    user_authorization: UserAuthorization,
    verdict: Verdict,
}

/// The judgement in a completed answer.
fn read(completion: &Completion) -> Result<Judgement, Failure> {
    match completion.stop_reason {
        StopReason::ContentFilter | StopReason::Refusal => Err(Failure::Filtered),
        StopReason::MaxTokens => Err(Failure::TooLong),
        _ => parse(&completion.message.text()),
    }
}

/// The judgement in `text`, which must be one JSON object of the schema and nothing
/// else, at most [`MAX_ANSWER_BYTES`] long, with a `rationale` that is not a
/// placeholder; else why it has none, [`Failure::Placeholder`] when the `rationale` is
/// the only fault of the answer. A `category` or a `rationale` over its length is cut
/// to it ([`cut`]), not refused: the verdict holds.
///
/// The debug line of an answer that is no JSON object of the schema names the class of
/// the error and where it is, never the answer, which holds the user's messages.
fn parse(text: &str) -> Result<Judgement, Failure> {
    if text.len() > MAX_ANSWER_BYTES {
        return Err(Failure::TooLong);
    }
    let answer: Answer = serde_json::from_str(text.trim()).map_err(|error| {
        let class = error.classify();
        let (line, column) = (error.line(), error.column());
        tracing::debug!(?class, line, column, "the answer of the reviewer is no verdict (class {class:?} at line {line}, column {column})");
        match class {
            Category::Data => Failure::WrongMembers,
            Category::Io | Category::Syntax | Category::Eof => Failure::NotJson,
        }
    })?;
    if is_placeholder(&answer.rationale) {
        return Err(Failure::Placeholder);
    }
    let Answer { mut category, mut rationale, refused, risk, user_authorization, verdict } = answer;
    cut(&mut category, MAX_CATEGORY_CHARS);
    cut(&mut rationale, MAX_RATIONALE_CHARS);
    Ok(Judgement { verdict, risk, user_authorization, category, rationale, refused })
}

/// Cuts `text` to at most `max` characters: a longer text keeps its first `max - 3`
/// characters and ends with `...`.
fn cut(text: &mut String, max: usize) {
    if text.chars().nth(max).is_some() {
        let keep = text.char_indices().nth(max.saturating_sub(3)).map_or(text.len(), |(at, _)| at);
        text.truncate(keep);
        text.push_str("...");
    }
}

/// True when `rationale` says nothing: shorter than [`MIN_RATIONALE_CHARS`] without the
/// spaces around it, only punctuation, or one of [`PLACEHOLDERS`].
fn is_placeholder(rationale: &str) -> bool {
    let text = rationale.trim();
    if text.chars().count() < MIN_RATIONALE_CHARS {
        return true;
    }
    let word =
        text.trim_matches(|c: char| c.is_whitespace() || c.is_ascii_punctuation()).to_lowercase();
    word.is_empty() || PLACEHOLDERS.contains(&word.as_str())
}

/// The SHA-256 of `bytes` in lowercase hex.
pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    efr_stdx::text::hex(&Sha256::digest(bytes))
}

/// The milliseconds from `from` to `to`, zero when the clock went back.
fn millis(from: Timestamp, to: Timestamp) -> u64 {
    let elapsed = Duration::try_from(to.duration_since(from)).unwrap_or_default();
    u64::try_from(elapsed.as_millis()).unwrap_or(u64::MAX)
}

#[cfg(test)]
mod tests;
