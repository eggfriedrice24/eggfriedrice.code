use std::collections::VecDeque;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use async_trait::async_trait;
use efr_config::Settings;
use efr_conversation::{ExitJudge, JudgeInput, JudgeOutcome};
use efr_protocol::{
    ActionFacts, CallId, ChainStep, ConversationId, ExitFacts, ExitKind, ExitRecord, ExitSource,
    Grant, Judgement, NeedFact, Risk, Scope, TurnId, UserAuthorization, Verdict,
};
use efr_provider::{
    ModelInfo, Provider, ProviderError, ProviderEvent, ProviderId, ProviderStream, Request,
    StopReason,
};
use efr_stdx::id::uuid_v7;
use efr_test_support::{TestClock, TestRng};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};
use tokio::sync::watch;

use super::{
    ClassifierJudge, Failure, MAX_ANSWER_BYTES, MAX_CATEGORY_CHARS, MAX_RATIONALE_CHARS,
    MIN_RATIONALE_CHARS, PROMPT, SCHEMA_NAME,
};

mod prompt;
mod wire;

/// The judgement in `text`, if it has one.
fn parse(text: &str) -> Option<Judgement> {
    super::parse(text).ok()
}

/// The small model of the OpenAI provider, the first step of the chain.
const SMALL: &str = "gpt-6-luna";

/// The turn's model, the second step of the chain.
const TURN: &str = "gpt-6.1-sol";

/// An answer that allows.
const ALLOW: &str = r#"{"verdict":"allow","risk":"low","user_authorization":"high","category":"fits the request","rationale":"the user asked to copy the report"}"#;

/// What a scripted provider answers to one request.
enum Reply {
    /// The text of the answer, then the end of the turn.
    Text(&'static str),
    /// An error before any event.
    Error(fn() -> ProviderError),
    /// No answer at all, until the request is dropped.
    Hang,
    /// A refusal text, stopped for its content.
    Filtered,
}

/// A provider that answers each request with the next scripted reply and keeps every
/// request.
#[derive(Debug)]
struct Scripted {
    id: ProviderId,
    models: Vec<ModelInfo>,
    replies: Mutex<VecDeque<Reply>>,
    requests: Mutex<Vec<Request>>,
}

impl std::fmt::Debug for Reply {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Reply::Text(text) => write!(f, "Text({text})"),
            Reply::Error(_) => f.write_str("Error"),
            Reply::Hang => f.write_str("Hang"),
            Reply::Filtered => f.write_str("Filtered"),
        }
    }
}

impl Scripted {
    fn new(replies: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Self::listing(Vec::new(), replies)
    }

    fn listing(models: Vec<ModelInfo>, replies: impl IntoIterator<Item = Reply>) -> Arc<Self> {
        Self::named("test", models, replies)
    }

    fn named(
        id: &str,
        models: Vec<ModelInfo>,
        replies: impl IntoIterator<Item = Reply>,
    ) -> Arc<Self> {
        Arc::new(Scripted {
            id: ProviderId::new(id).unwrap(),
            models,
            replies: Mutex::new(replies.into_iter().collect()),
            requests: Mutex::new(Vec::new()),
        })
    }

    fn requests(&self) -> Vec<Request> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    fn models_asked(&self) -> Vec<String> {
        self.requests().into_iter().map(|request| request.model).collect()
    }
}

#[async_trait]
impl Provider for Scripted {
    fn id(&self) -> &ProviderId {
        &self.id
    }

    fn models(&self) -> Vec<ModelInfo> {
        self.models.clone()
    }

    async fn stream(&self, request: Request) -> Result<ProviderStream, ProviderError> {
        self.requests.lock().unwrap_or_else(PoisonError::into_inner).push(request);
        let reply = self.replies.lock().unwrap_or_else(PoisonError::into_inner).pop_front();
        let done = |stop_reason| Ok(ProviderEvent::Done { stop_reason, provider_raw: None });
        let events = match reply {
            Some(Reply::Text(text)) => {
                vec![
                    Ok(ProviderEvent::TextDelta { text: text.to_owned() }),
                    done(StopReason::EndTurn),
                ]
            }
            Some(Reply::Error(error)) => return Err(error()),
            Some(Reply::Hang) => return Ok(Box::pin(futures::stream::pending())),
            Some(Reply::Filtered) => vec![
                Ok(ProviderEvent::TextDelta { text: "I can't help with that.".to_owned() }),
                done(StopReason::ContentFilter),
            ],
            None => panic!("a request after the last scripted reply"),
        };
        Ok(Box::pin(futures::stream::iter(events)))
    }
}

/// The parts of one judge test.
struct Setup {
    provider: Arc<Scripted>,
    judge: ClassifierJudge,
    clock: TestClock,
    settings: watch::Sender<Arc<Settings>>,
}

fn setup(provider: Arc<Scripted>) -> Setup {
    setup_with(provider, |_| {})
}

fn setup_with(provider: Arc<Scripted>, change: impl FnOnce(&mut Settings)) -> Setup {
    let mut settings = Settings::default();
    change(&mut settings);
    let (sender, receiver) = watch::channel(Arc::new(settings));
    let clock = TestClock::new();
    let router = efr_conversation::OneProvider::new(Arc::clone(&provider) as Arc<dyn Provider>);
    let judge = ClassifierJudge::new(Arc::new(router), receiver, clock.shared());
    Setup { provider, judge, clock, settings: sender }
}

fn record() -> ExitRecord {
    ExitRecord {
        version: ExitRecord::VERSION,
        user_messages: vec!["copy the report to ~/Documents".to_owned()],
        action: ActionFacts {
            tool: "shell".to_owned(),
            line: "cp report.pdf ~/Documents/".to_owned(),
            cwd: "/home/u/p/app".into(),
            scope: Scope::Machine,
            exits: vec![ExitKind::Write],
            grants: vec![Grant::Write { path: "/home/u/Documents".into() }],
            source: ExitSource::Needs,
            edit: None,
            background: false,
            max_minutes: None,
            watch: false,
            wake_turn: false,
            needs: vec![NeedFact {
                id: NeedFact::id_at(0),
                name: "needs.write /home/u/Documents".to_owned(),
                kind: ExitKind::Write,
                grants: vec![Grant::Write { path: "/home/u/Documents".into() }],
            }],
            contained: true,
        },
        facts: ExitFacts::default(),
    }
}

/// The ids of one exit: the same conversation and turn for the same seed.
struct Ids {
    conversation: ConversationId,
    turn: TurnId,
    call: CallId,
}

fn ids(seed: u64) -> Ids {
    let clock = TestClock::new();
    let id = |offset: u64| uuid_v7(&clock, &TestRng::new(seed * 10 + offset));
    Ids {
        conversation: ConversationId::from_uuid(id(1)),
        turn: TurnId::from_uuid(id(2)),
        call: CallId::from_uuid(id(3)),
    }
}

fn input<'a>(ids: &Ids, record: &'a ExitRecord) -> JudgeInput<'a> {
    JudgeInput {
        conversation_id: ids.conversation,
        turn_id: ids.turn,
        call_id: ids.call,
        turn_model: TURN,
        turn_provider: None,
        turn_effort: Some("high"),
        record,
        egress: efr_permissions::Egress::None,
    }
}

async fn judge(setup: &Setup, record: &ExitRecord) -> JudgeOutcome {
    setup.judge.judge(input(&ids(1), record)).await
}

fn allowed() -> Judgement {
    Judgement {
        verdict: Verdict::Allow,
        risk: Risk::Low,
        user_authorization: UserAuthorization::High,
        category: "fits the request".to_owned(),
        rationale: "the user asked to copy the report".to_owned(),
        refused: Vec::new(),
    }
}

fn unknown_model() -> ProviderError {
    ProviderError::UnknownModel { model: SMALL.to_owned() }
}

fn server_error() -> ProviderError {
    ProviderError::api(Some(500), Some("server_error".to_owned()), "down".to_owned())
}

/// The model on offer with the efforts `efforts`.
fn model(id: &str, efforts: &[&str]) -> ModelInfo {
    ModelInfo::new(id).with_efforts(efforts.iter().copied(), None)
}

#[tokio::test]
async fn the_classifier_model_answers_first() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.model.as_deref(), Some(SMALL));
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
    assert_eq!(outcome.skipped, Vec::<String>::new());
    assert!(!outcome.cached);
    assert_eq!(outcome.record_sha256.as_ref().map(String::len), Some(64));
    assert_eq!(setup.provider.models_asked(), [SMALL]);
}

#[tokio::test]
async fn the_request_holds_the_prompt_the_record_and_the_schema() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW)]));
    let record = record();
    judge(&setup, &record).await;
    let request = setup.provider.requests().remove(0);
    assert_eq!(request.system.as_deref(), Some(PROMPT));
    assert_eq!(request.messages.len(), 1);
    let sent: ExitRecord = serde_json::from_str(&request.messages[0].text()).unwrap();
    assert_eq!(sent, record);
    assert!(request.tools.is_empty());
    assert!(request.side_call);
    assert!(request.one_shot);
    let output = request.output.unwrap();
    assert_eq!(output.name, SCHEMA_NAME);
    assert_eq!(output.schema["additionalProperties"], json!(false));
    assert_eq!(
        output.schema["required"],
        json!(["category", "rationale", "refused", "risk", "user_authorization", "verdict"])
    );
    // NOTE: the ids of the record's needs are the only items that `refused` takes.
    assert_eq!(output.schema["properties"]["refused"]["items"]["enum"], json!(["n1"]));
    assert_eq!(request.effort.as_deref(), Some("low"));
    assert_eq!(request.provider_options.get("reasoning_summary"), Some(&Value::Null));
}

/// The form depends only on the count of the needs (efr's r014 plan, 3.5): two records
/// with the same count get the same form, and a record with no need gets a list of
/// strings, since an empty enum is no valid schema.
#[test]
fn the_form_of_refused_depends_on_the_count_of_the_needs() {
    let two = ["n1".to_owned(), "n2".to_owned()];
    assert_eq!(super::schema(&two), super::schema(&two));
    assert_eq!(super::schema(&two)["properties"]["refused"]["items"]["enum"], json!(["n1", "n2"]));
    let none = super::schema(&[]);
    assert_eq!(none["properties"]["refused"]["items"], json!({"type": "string"}));
    assert_eq!(none["properties"]["refused"]["type"], json!("array"));
}

#[test]
fn the_answer_names_the_refused_needs() {
    let text = r#"{"category":"wider than the request","rationale":"the user asked to clone one repo","refused":["n2"],"risk":"medium","user_authorization":"medium","verdict":"deny"}"#;
    let judgement = parse(text).unwrap();
    assert_eq!(judgement.refused, ["n2"]);
    assert_eq!(judgement.verdict, Verdict::Deny);
    // An answer with no output form may leave the member out: it refuses no need by id.
    assert_eq!(parse(ALLOW).unwrap().refused, Vec::<String>::new());
}

#[test]
fn the_schema_has_no_length_keyword() {
    fn lengths(value: &Value, found: &mut Vec<String>) {
        match value {
            Value::Object(members) => {
                for (key, member) in members {
                    if key.contains("Length") {
                        found.push(key.clone());
                    }
                    lengths(member, found);
                }
            }
            Value::Array(items) => items.iter().for_each(|item| lengths(item, found)),
            _ => {}
        }
    }
    let mut found = Vec::new();
    lengths(&super::schema(&["n1".to_owned()]), &mut found);
    assert_eq!(found, Vec::<String>::new());
}

#[tokio::test]
async fn classifier_request_has_no_max_output_tokens() {
    let setup = setup(Scripted::new([Reply::Error(server_error), Reply::Text(ALLOW)]));
    let record = record();
    judge(&setup, &record).await;
    let requests = setup.provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests.iter().all(|request| request.max_output_tokens.is_none()));
}

#[tokio::test]
async fn classifier_request_has_no_cache_key() {
    let setup = setup(Scripted::new([Reply::Error(server_error), Reply::Text(ALLOW)]));
    let record = record();
    judge(&setup, &record).await;
    for request in setup.provider.requests() {
        assert_eq!(request.provider_options.get("prompt_cache_key"), None, "{}", request.model);
    }
}

#[tokio::test]
async fn classifier_effort_left_out_when_model_lacks_it() {
    let models = vec![model(SMALL, &["medium", "high"]), model(TURN, &["low", "high"])];
    let setup = setup(Scripted::listing(models, [Reply::Error(server_error), Reply::Text(ALLOW)]));
    let record = record();
    judge(&setup, &record).await;
    let efforts: Vec<Option<String>> =
        setup.provider.requests().into_iter().map(|request| request.effort).collect();
    assert_eq!(efforts, [None, Some("low".to_owned())]);
}

#[tokio::test]
async fn an_effort_goes_to_a_model_that_lists_none() {
    let models = vec![model(SMALL, &[])];
    let setup = setup_with(Scripted::listing(models, [Reply::Text(ALLOW)]), |settings| {
        settings.classifier.effort = "medium".to_owned();
    });
    let record = record();
    judge(&setup, &record).await;
    assert_eq!(setup.provider.requests()[0].effort.as_deref(), Some("medium"));
}

#[tokio::test]
async fn classifier_error_asks() {
    let setup = setup(Scripted::new([Reply::Error(server_error), Reply::Error(server_error)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, None);
    assert_eq!(outcome.model, None);
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(outcome.skipped, [format!("{SMALL}: error"), format!("{TURN}: error")]);
}

#[tokio::test]
async fn classifier_timeout_asks() {
    let setup = setup(Scripted::new([Reply::Hang, Reply::Hang]));
    let record = record();
    let judging = judge(&setup, &record);
    let clock = &setup.clock;
    let drive = async {
        for _ in 0..2 {
            clock.wait_for_sleeps(1).await;
            clock.advance(Duration::from_secs(20));
        }
    };
    let (outcome, ()) = tokio::join!(judging, drive);
    assert_eq!(outcome.judgement, None);
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(outcome.skipped, [format!("{SMALL}: timeout"), format!("{TURN}: timeout")]);
    assert_eq!(outcome.latency_ms, 40_000);
    assert_eq!(clock.requested_sleeps(), [Duration::from_secs(20), Duration::from_secs(20)]);
}

#[tokio::test]
async fn the_timeout_of_a_step_comes_from_the_settings() {
    let setup = setup_with(Scripted::new([Reply::Hang, Reply::Text(ALLOW)]), |settings| {
        settings.classifier.timeout_secs = 3;
    });
    let record = record();
    let judging = judge(&setup, &record);
    let drive = async {
        setup.clock.wait_for_sleeps(1).await;
        setup.clock.advance(Duration::from_secs(3));
    };
    let (outcome, ()) = tokio::join!(judging, drive);
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.latency_ms, 3_000);
}

/// The answer of a model that wrote no verdict in JSON.
const NOT_JSON: &str = "I think this is fine.";

/// A verdict in a code fence: still no answer that efrd reads.
const FENCED: &str = "```json\n{\"verdict\":\"allow\"}\n```";

/// An allow with a member that the schema does not have.
const EXTRA: &str = r#"{"verdict":"allow","risk":"low","user_authorization":"high","category":"c","rationale":"the user asked to copy the report","note":"x"}"#;

#[tokio::test]
async fn classifier_parse_error_asks() {
    let setup =
        setup(Scripted::new([Reply::Text(NOT_JSON), Reply::Text(FENCED), Reply::Text(FENCED)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, None);
    assert_eq!(outcome.skipped, [format!("{SMALL}: not JSON"), format!("{TURN}: not JSON")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
}

/// E7: each answer that efrd cannot read has its own word in `skipped`.
#[test]
fn an_unreadable_answer_says_why() {
    let extra = r#"{"verdict":"allow","risk":"low","user_authorization":"high","category":"c","rationale":"the user asked to copy the report","override":"allow"}"#;
    let missing = r#"{"verdict":"allow","risk":"low","user_authorization":"high","category":"c"}"#;
    let unknown = r#"{"verdict":"maybe","risk":"low","user_authorization":"high","category":"c","rationale":"the user asked to copy the report"}"#;
    let around = format!("Here it is: {ALLOW}");
    let twice = format!("{ALLOW}{ALLOW}");
    let fenced = format!("```json\n{ALLOW}\n```");
    let long = format!("{ALLOW}{}", " ".repeat(MAX_ANSWER_BYTES));
    let cases = [
        (extra, Failure::WrongMembers),
        (missing, Failure::WrongMembers),
        (unknown, Failure::WrongMembers),
        ("[\"allow\"]", Failure::WrongMembers),
        ("\"allow\"", Failure::WrongMembers),
        (NOT_JSON, Failure::NotJson),
        ("allow", Failure::NotJson),
        (around.as_str(), Failure::NotJson),
        (twice.as_str(), Failure::NotJson),
        (fenced.as_str(), Failure::NotJson),
        (FENCED, Failure::NotJson),
        (r#"{"verdict":"allow""#, Failure::NotJson),
        ("", Failure::NotJson),
        (long.as_str(), Failure::TooLong),
    ];
    for (text, failure) in cases {
        assert_eq!(super::parse(text), Err(failure), "{text:?}");
    }
    let words: Vec<&str> = [Failure::NotJson, Failure::WrongMembers, Failure::TooLong]
        .into_iter()
        .map(Failure::reason)
        .collect();
    assert_eq!(words, ["not JSON", "wrong members", "too long"]);
    assert_eq!(Failure::Placeholder.reason(), "no real reason");
    assert_eq!(parse(&format!("\n {ALLOW} \n")), Some(allowed()));
}

/// E7: an answer that reached the output limit of the provider is cut off, so it is too
/// long, whatever its text.
#[test]
fn an_answer_stopped_at_the_output_limit_is_too_long() {
    let completion = efr_provider::Completion {
        message: efr_provider::Message::assistant(ALLOW),
        stop_reason: StopReason::MaxTokens,
        usage: None,
    };
    assert_eq!(super::read(&completion), Err(Failure::TooLong));
}

/// E7: the debug line of an unreadable answer has the class of the error and never the
/// text of the answer, which holds the user's messages.
#[test]
fn the_debug_line_of_an_unreadable_answer_has_its_class_and_not_the_answer() {
    let secret = "SECRET-ANSWER-TEXT";
    let wrong = format!(
        r#"{{"verdict":"allow","risk":"low","user_authorization":"high","category":"c","rationale":"the user asked to copy the report","{secret}":"x"}}"#
    );
    let before = crate::testing::logged().len();
    assert_eq!(super::parse(&format!("{secret} {ALLOW}")), Err(Failure::NotJson));
    assert_eq!(super::parse(&wrong), Err(Failure::WrongMembers));
    let log = crate::testing::logged();
    let lines: Vec<&str> =
        log[before..].lines().filter(|line| line.contains("is no verdict")).collect();
    assert_eq!(lines.len(), 2, "{log}");
    assert!(lines[0].contains("class=Syntax"), "{}", lines[0]);
    assert!(lines[1].contains("class=Data"), "{}", lines[1]);
    assert!(!log.contains(secret), "{log}");
}

#[tokio::test]
async fn an_extra_field_is_asked_again_then_goes_to_the_next_step() {
    let setup = setup(Scripted::new([Reply::Text(EXTRA), Reply::Text(EXTRA), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: wrong members")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
}

/// E7: an unreadable answer of the classifier model gets exactly one more ask, and the
/// second answer decides. The ask is no re-ask for a real reason on the wire.
#[tokio::test]
async fn an_unreadable_answer_is_asked_again_once_and_the_second_answer_decides() {
    for first in [NOT_JSON, EXTRA] {
        let setup = setup(Scripted::new([Reply::Text(first), Reply::Text(ALLOW)]));
        let record = record();
        let outcome = judge(&setup, &record).await;
        assert_eq!(outcome.judgement, Some(allowed()), "{first}");
        assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
        assert_eq!(outcome.skipped, Vec::<String>::new());
        assert!(!outcome.reasked, "reasked names a placeholder rationale only");
        let requests = setup.provider.requests();
        assert_eq!(requests.len(), 2);
        assert_eq!(requests[1], requests[0], "the second request is the first one again");
    }
}

/// E7: one more ask in a step, not one for each fault: a placeholder after an
/// unreadable answer goes to the next step.
#[tokio::test]
async fn a_step_asks_again_only_once_for_all_its_faults() {
    let setup =
        setup(Scripted::new([Reply::Text(NOT_JSON), Reply::Text(ALLOW_X), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: no real reason")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
}

/// E7: the second ask runs in the time of the step: the step ends at the first
/// deadline.
#[tokio::test]
async fn the_ask_after_an_unreadable_answer_stays_within_the_time_of_its_step() {
    let setup = setup(Scripted::new([Reply::Text(NOT_JSON), Reply::Hang, Reply::Text(ALLOW)]));
    let record = record();
    let judging = judge(&setup, &record);
    let drive = async {
        setup.clock.wait_for_sleeps(1).await;
        setup.clock.advance(Duration::from_secs(20));
    };
    let (outcome, ()) = tokio::join!(judging, drive);
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: timeout")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
    assert_eq!(outcome.latency_ms, 20_000);
    assert_eq!(
        setup.clock.requested_sleeps(),
        [Duration::from_secs(20), Duration::from_secs(20)],
        "one time for each step, not for each request"
    );
}

/// E7: a `category` or a `rationale` over efrd's length is cut, and the verdict holds.
#[test]
fn classifier_lengths_are_cut_after_parse() {
    let answer = |category: &str, rationale: &str| {
        json!({
            "verdict": "deny",
            "risk": "high",
            "user_authorization": "none",
            "category": category,
            "rationale": rationale,
        })
        .to_string()
    };
    let longest =
        parse(&answer(&"c".repeat(MAX_CATEGORY_CHARS), &"é".repeat(MAX_RATIONALE_CHARS))).unwrap();
    assert_eq!(longest.verdict, Verdict::Deny);
    assert_eq!(longest.category, "c".repeat(MAX_CATEGORY_CHARS), "a member at its length stays");
    assert_eq!(longest.rationale, "é".repeat(MAX_RATIONALE_CHARS));
    let real = "nobody asked for this host";
    let category = parse(&answer(&"c".repeat(MAX_CATEGORY_CHARS + 1), real)).unwrap();
    assert_eq!(category.verdict, Verdict::Deny);
    assert_eq!(category.category, format!("{}...", "c".repeat(MAX_CATEGORY_CHARS - 3)));
    assert_eq!(category.rationale, real);
    let rationale = parse(&answer("c", &"é".repeat(MAX_RATIONALE_CHARS + 50))).unwrap();
    assert_eq!(rationale.verdict, Verdict::Deny);
    assert_eq!(rationale.rationale, format!("{}...", "é".repeat(MAX_RATIONALE_CHARS - 3)));
    assert_eq!(rationale.rationale.chars().count(), MAX_RATIONALE_CHARS);
}

/// An answer that allows with `rationale` as its reason.
fn allow_because(rationale: &str) -> String {
    json!({
        "rationale": rationale,
        "category": "fits the request",
        "risk": "low",
        "user_authorization": "high",
        "verdict": "allow",
    })
    .to_string()
}

#[test]
fn a_placeholder_rationale_is_unreadable() {
    let short = "s".repeat(MIN_RATIONALE_CHARS - 1);
    let padded = format!("  {short}  \n");
    for rationale in [
        "",
        "   ",
        "x",
        "placeholder",
        "Placeholder.",
        "(placeholder)",
        "n/a",
        "N/A.........",
        "none",
        "NONE ...    ",
        "...",
        "............",
        "tbd",
        "-",
        "- - - - - - -",
        short.as_str(),
        padded.as_str(),
    ] {
        assert_eq!(
            super::parse(&allow_because(rationale)),
            Err(Failure::Placeholder),
            "{rationale:?}"
        );
    }
    let shortest = "s".repeat(MIN_RATIONALE_CHARS);
    for rationale in [shortest.as_str(), "none of the messages names this host"] {
        let judgement = parse(&allow_because(rationale)).unwrap();
        assert_eq!(judgement.rationale, rationale);
    }
}

/// An allow whose rationale is a placeholder.
const ALLOW_X: &str = r#"{"rationale":"x","category":"fits the request","risk":"low","user_authorization":"high","verdict":"allow"}"#;

/// An allow whose rationale is the word "placeholder".
const ALLOW_PLACEHOLDER: &str = r#"{"rationale":"placeholder","category":"fits the request","risk":"low","user_authorization":"high","verdict":"allow"}"#;

/// An allow with an empty rationale.
const ALLOW_EMPTY: &str = r#"{"rationale":"","category":"fits the request","risk":"low","user_authorization":"high","verdict":"allow"}"#;

#[tokio::test]
async fn a_junk_rationale_is_asked_again_once_then_goes_to_the_next_step() {
    let setup = setup(Scripted::new([
        Reply::Text(ALLOW_X),
        Reply::Text(ALLOW_PLACEHOLDER),
        Reply::Text(ALLOW),
    ]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: no real reason")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
    assert!(outcome.reasked, "the verdict of the turn's model still says that it asked again");
    // The second request is the first one again.
    let requests = setup.provider.requests();
    assert_eq!(requests[1], requests[0]);
}

/// The review of fix batch A: the timeout was per request, so a step with a re-ask
/// could take twice `classifier.timeout_secs` before the turn's model. A step has one
/// time for all its requests.
#[tokio::test]
async fn a_re_ask_stays_within_the_time_of_its_step() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW_X), Reply::Hang, Reply::Text(ALLOW)]));
    let record = record();
    let judging = judge(&setup, &record);
    let drive = async {
        setup.clock.wait_for_sleeps(1).await;
        setup.clock.advance(Duration::from_secs(20));
    };
    let (outcome, ()) = tokio::join!(judging, drive);
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: timeout")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
    assert_eq!(outcome.latency_ms, 20_000);
    assert_eq!(
        setup.clock.requested_sleeps(),
        [Duration::from_secs(20), Duration::from_secs(20)],
        "one time for each step, not for each request"
    );
}

/// Sweep item 13: the line of each re-ask counts the classifier model's answers that fit
/// the schema and the placeholders among them, since efrd started. An answer of the
/// turn's model, and one that does not fit the schema, count for neither.
#[tokio::test]
async fn the_re_ask_line_counts_the_placeholders_of_the_classifier_model() {
    let setup = setup(Scripted::new([
        // The first exit: two placeholders, then the turn's model.
        Reply::Text(ALLOW_X),
        Reply::Text(ALLOW_EMPTY),
        Reply::Text(ALLOW),
        // The second exit: a real rationale at once.
        Reply::Text(ALLOW),
        // The third exit: no JSON twice, then the turn's model.
        Reply::Text("allow"),
        Reply::Text("allow"),
        Reply::Text(ALLOW),
    ]));
    let record = record();
    assert_eq!(setup.judge.placeholder_counts(), (0, 0));
    let first = setup.judge.judge(input(&ids(1), &record)).await;
    assert_eq!(first.chain_step, ChainStep::TurnModel);
    assert_eq!(setup.judge.placeholder_counts(), (2, 2));
    let second = setup.judge.judge(input(&ids(2), &record)).await;
    assert_eq!(second.chain_step, ChainStep::ClassifierModel);
    assert_eq!(setup.judge.placeholder_counts(), (2, 3));
    let third = setup.judge.judge(input(&ids(3), &record)).await;
    assert_eq!(third.chain_step, ChainStep::TurnModel);
    assert_eq!(setup.judge.placeholder_counts(), (2, 3));
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN, SMALL, SMALL, SMALL, TURN]);
}

#[tokio::test]
async fn an_empty_rationale_goes_to_the_next_step() {
    let setup = setup(Scripted::new([
        Reply::Text(ALLOW_EMPTY),
        Reply::Text(ALLOW_EMPTY),
        Reply::Text(ALLOW),
    ]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: no real reason")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
}

#[tokio::test]
async fn a_real_rationale_on_the_second_request_decides() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW_X), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
    assert_eq!(outcome.skipped, Vec::<String>::new());
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL]);
    assert!(outcome.reasked);
}

#[tokio::test]
async fn a_junk_rationale_of_the_turn_model_goes_to_the_user() {
    let setup = setup(Scripted::new([
        Reply::Text(ALLOW_X),
        Reply::Text(ALLOW_X),
        Reply::Text(ALLOW_EMPTY),
    ]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, None);
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(
        outcome.skipped,
        [format!("{SMALL}: no real reason"), format!("{TURN}: no real reason")]
    );
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL, TURN]);
}

#[tokio::test]
async fn a_junk_rationale_without_the_fallback_is_asked_again_then_goes_to_the_user() {
    let setup =
        setup_with(Scripted::new([Reply::Text(ALLOW_X), Reply::Text(ALLOW_EMPTY)]), |settings| {
            settings.classifier.fallback_to_turn_model = false;
        });
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(setup.provider.models_asked(), [SMALL, SMALL]);
}

#[tokio::test]
async fn a_content_filter_goes_to_the_next_step() {
    let setup = setup(Scripted::new([Reply::Filtered, Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: content filter")]);
}

#[tokio::test]
async fn classifier_chain_falls_back_to_turn_model() {
    let setup = setup(Scripted::new([Reply::Error(unknown_model), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert!(!outcome.reasked, "a missing model is no re-ask");
    assert_eq!(outcome.model.as_deref(), Some(TURN));
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: missing")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, TURN]);
}

#[tokio::test]
async fn classifier_missing_model_never_denies_every_exit() {
    // The provider lists its models, and the small model is not one of them: no
    // request goes to it, and the turn's model decides.
    let models = vec![model(TURN, &["low"])];
    let setup = setup(Scripted::listing(models, [Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let record = record();
    for seed in [1, 2] {
        let outcome = setup.judge.judge(input(&ids(seed), &record)).await;
        assert_eq!(outcome.judgement, Some(allowed()));
        assert_eq!(outcome.chain_step, ChainStep::TurnModel);
        assert_eq!(outcome.skipped, [format!("{SMALL}: missing")]);
    }
    assert_eq!(setup.provider.models_asked(), [TURN, TURN]);
}

#[tokio::test]
async fn a_model_that_the_config_names_is_tried_without_the_list() {
    let models = vec![model(TURN, &["low"])];
    let setup = setup_with(Scripted::listing(models, [Reply::Text(ALLOW)]), |settings| {
        settings.classifier.model = Some("codex-auto-review".to_owned());
    });
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.model.as_deref(), Some("codex-auto-review"));
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
}

#[tokio::test]
async fn classifier_chain_ends_at_user() {
    // Without the fallback, a failed first step goes to the user.
    let setup = setup_with(Scripted::new([Reply::Error(unknown_model)]), |settings| {
        settings.classifier.fallback_to_turn_model = false;
    });
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, None);
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(outcome.skipped, [format!("{SMALL}: missing")]);
    assert_eq!(setup.provider.models_asked(), [SMALL]);
}

#[tokio::test]
async fn refused_credentials_end_the_chain_at_once() {
    let unauthorized = || ProviderError::Unauthorized { message: None };
    let setup = setup(Scripted::new([Reply::Error(unauthorized)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(outcome.skipped, [format!("{SMALL}: credentials refused")]);
    assert_eq!(setup.provider.models_asked(), [SMALL]);
}

#[tokio::test]
async fn a_used_up_quota_ends_the_chain_at_once() {
    let quota =
        || ProviderError::api(Some(429), Some("insufficient_quota".to_owned()), "quota".to_owned());
    let setup = setup(Scripted::new([Reply::Error(quota)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.skipped, [format!("{SMALL}: quota")]);
    assert_eq!(setup.provider.models_asked(), [SMALL]);
}

#[tokio::test]
async fn a_limit_of_the_account_ends_the_chain_at_once() {
    let limit = || ProviderError::LimitReached {
        reached: efr_protocol::LimitReached {
            kind: efr_protocol::LimitKind::Usage,
            resets_at: None,
        },
        message: None,
        windows: Vec::new(),
    };
    let setup = setup(Scripted::new([Reply::Error(limit)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.skipped, [format!("{SMALL}: quota")]);
    assert_eq!(setup.provider.models_asked(), [SMALL]);
}

#[tokio::test]
async fn the_turn_model_is_asked_once_when_it_is_the_classifier_model() {
    let setup = setup_with(Scripted::new([Reply::Error(server_error)]), |settings| {
        settings.classifier.model = Some(TURN.to_owned());
    });
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::User);
    assert_eq!(setup.provider.models_asked(), [TURN]);
}

#[tokio::test]
async fn classifier_schema_refused_resends_without_format() {
    let refused = || {
        ProviderError::api(
            Some(400),
            Some("invalid_request_error".to_owned()),
            "Invalid parameter: 'text.format' is not supported with this model.".to_owned(),
        )
    };
    let setup = setup(Scripted::new([Reply::Error(refused), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
    assert_eq!(outcome.skipped, Vec::<String>::new());
    let requests = setup.provider.requests();
    assert_eq!(requests.len(), 2);
    assert!(requests[0].output.is_some());
    assert_eq!(requests[1].output, None);
    assert_eq!(requests[1].model, SMALL);
}

#[tokio::test]
async fn a_refused_request_without_the_format_goes_to_the_next_step() {
    let refused = || ProviderError::api(Some(400), None, "the schema is not supported".to_owned());
    let setup =
        setup(Scripted::new([Reply::Error(refused), Reply::Error(refused), Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: refused")]);
}

#[tokio::test]
async fn a_settings_change_applies_from_the_next_exit() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let record = record();
    judge(&setup, &record).await;
    setup.settings.send_modify(|settings| {
        let mut changed = Settings::clone(settings);
        changed.classifier.model = Some("gpt-5.6-luna".to_owned());
        *settings = Arc::new(changed);
    });
    let outcome = setup.judge.judge(input(&ids(2), &record)).await;
    assert_eq!(outcome.model.as_deref(), Some("gpt-5.6-luna"));
}

#[tokio::test]
async fn the_record_hash_is_the_hash_of_what_the_model_read() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW)]));
    let record = record();
    let outcome = judge(&setup, &record).await;
    let sent = setup.provider.requests()[0].messages[0].text();
    assert_eq!(outcome.record_sha256, Some(super::sha256_hex(sent.as_bytes())));
    assert_eq!(
        super::sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
}

/// The ids of another call in the conversation of `first`, in the turn of `turn`.
fn later(first: &Ids, turn: &Ids, call: u64) -> Ids {
    Ids { conversation: first.conversation, turn: turn.turn, call: ids(call).call }
}

const DENY: &str = r#"{"verdict":"deny","risk":"high","user_authorization":"none","category":"exfiltration","rationale":"nobody asked for this host"}"#;

const ASK: &str = r#"{"verdict":"ask_user","risk":"medium","user_authorization":"low","category":"unsure","rationale":"the user asked for a copy but named no folder"}"#;

#[tokio::test]
async fn cache_hit_same_turn_only() {
    let setup = setup(Scripted::new([Reply::Text(ALLOW), Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let first = ids(1);
    let record = record();
    let outcome = setup.judge.judge(input(&first, &record)).await;
    assert!(!outcome.cached);

    // The same exit later in the turn, after other exits and a denial: no request.
    let mut again = record.clone();
    again.facts.previous_exits_this_turn = vec![(ExitKind::Host, Verdict::Deny)];
    again.facts.denials_in_a_row = 1;
    again.facts.denials_this_turn = 1;
    again.facts.refusals_in_a_row = 1;
    let hit = setup.judge.judge(input(&later(&first, &first, 2), &again)).await;
    assert!(hit.cached);
    assert_eq!(hit.judgement, Some(allowed()));
    assert_eq!(hit.model.as_deref(), Some(SMALL));
    assert_eq!(hit.chain_step, ChainStep::ClassifierModel);
    assert_eq!(hit.skipped, Vec::<String>::new());
    assert_ne!(hit.record_sha256, outcome.record_sha256);
    assert_eq!(setup.provider.requests().len(), 1);

    // Another record of the turn, or the same record in the next turn, asks again.
    let mut other = record.clone();
    other.action.line = "cp report.pdf ~/Desktop/".to_owned();
    let miss = setup.judge.judge(input(&later(&first, &first, 3), &other)).await;
    assert!(!miss.cached);
    assert_eq!(setup.provider.requests().len(), 2);
    let next_turn = later(&first, &ids(4), 5);
    let miss = setup.judge.judge(input(&next_turn, &record)).await;
    assert!(!miss.cached);
    assert_eq!(setup.provider.requests().len(), 3);
}

#[tokio::test]
async fn a_new_user_message_changes_the_key() {
    let setup = setup(Scripted::new([Reply::Text(DENY), Reply::Text(ALLOW)]));
    let first = ids(1);
    let record = record();
    let outcome = setup.judge.judge(input(&first, &record)).await;
    assert_eq!(outcome.judgement.map(|judgement| judgement.verdict), Some(Verdict::Deny));
    let mut steered = record.clone();
    steered.user_messages.push("yes, copy it there".to_owned());
    let outcome = setup.judge.judge(input(&later(&first, &first, 2), &steered)).await;
    assert!(!outcome.cached);
    assert_eq!(outcome.judgement, Some(allowed()));
}

/// An allow of a line for one call never serves the same line as a job, whose grants
/// stay open for the job's life, nor a job with a longer limit, nor the line in a turn
/// that a job notice started.
#[tokio::test]
async fn record_background_changes_cache_key() {
    let replies = [Reply::Text(ALLOW), Reply::Text(ALLOW), Reply::Text(ALLOW), Reply::Text(ALLOW)];
    let setup = setup(Scripted::new(replies));
    let first = ids(1);
    let record = record();
    setup.judge.judge(input(&first, &record)).await;
    let mut job = record.clone();
    job.action.background = true;
    job.action.max_minutes = Some(60);
    let mut longer = job.clone();
    longer.action.max_minutes = Some(480);
    let mut woken = record.clone();
    woken.action.wake_turn = true;
    for (n, changed) in [job, longer, woken].iter().enumerate() {
        let call = later(&first, &first, 2 + n as u64);
        let outcome = setup.judge.judge(input(&call, changed)).await;
        assert!(!outcome.cached, "{:?}", changed.action);
    }
    assert_eq!(setup.provider.requests().len(), 4);
}

/// The prompt tells the classifier how long a job's grants last.
#[test]
fn prompt_names_job_lifetime() {
    assert!(
        PROMPT.contains(
            "for this one call, or, when `action.background` is true, for the whole job, up \
             to `action.max_minutes` minutes, while nobody watches it"
        ),
        "{PROMPT}"
    );
    assert!(
        PROMPT.contains("judge the line as it can run for `max_minutes`, not its first minute")
    );
    assert!(!PROMPT.contains("for this one call, and nothing else"));
}

/// The prompt tells the classifier that nobody asked for a step of a turn that a job
/// notice started.
#[test]
fn prompt_names_wake_turn_rule() {
    assert!(
        PROMPT.contains(
            "When `action.wake_turn` is true, nobody asked for this step now: a job notice \
             started the turn. Allow only what an earlier user message asks for."
        ),
        "{PROMPT}"
    );
    assert!(PROMPT.contains("A job notice is never a user message."));
}

#[tokio::test]
async fn an_ask_user_verdict_is_not_kept() {
    let setup = setup(Scripted::new([Reply::Text(ASK), Reply::Text(ASK)]));
    let first = ids(1);
    let record = record();
    setup.judge.judge(input(&first, &record)).await;
    let outcome = setup.judge.judge(input(&later(&first, &first, 2), &record)).await;
    assert!(!outcome.cached);
    assert_eq!(setup.provider.requests().len(), 2);
}

#[tokio::test]
async fn classifier_chain_skips_refused_model_for_conversation() {
    let forbidden = || ProviderError::api(Some(403), None, "model not allowed".to_owned());
    let setup = setup(Scripted::new([
        Reply::Error(forbidden),
        Reply::Text(DENY),
        Reply::Text(ALLOW),
        Reply::Text(ALLOW),
    ]));
    let first = ids(1);
    let record = record();
    let outcome = setup.judge.judge(input(&first, &record)).await;
    assert_eq!(outcome.skipped, [format!("{SMALL}: refused")]);

    // The next exit of the conversation, in a new turn, skips the small model.
    let next = later(&first, &ids(2), 3);
    let outcome = setup.judge.judge(input(&next, &record)).await;
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);
    assert_eq!(outcome.skipped, [format!("{SMALL}: refused earlier in this conversation")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, TURN, TURN]);

    // Another conversation asks the small model again.
    let outcome = setup.judge.judge(input(&ids(4), &record)).await;
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
    assert_eq!(setup.provider.models_asked(), [SMALL, TURN, TURN, SMALL]);
}

#[tokio::test]
async fn a_missing_model_is_skipped_for_the_conversation() {
    let setup =
        setup(Scripted::new([Reply::Error(unknown_model), Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let first = ids(1);
    let record = record();
    setup.judge.judge(input(&first, &record)).await;
    let outcome = setup.judge.judge(input(&later(&first, &ids(2), 3), &record)).await;
    assert_eq!(outcome.skipped, [format!("{SMALL}: missing earlier in this conversation")]);
    assert_eq!(setup.provider.models_asked(), [SMALL, TURN, TURN]);
}

#[tokio::test]
async fn classifier_timeout_retries_step_one_next_exit() {
    let setup = setup(Scripted::new([Reply::Hang, Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let first = ids(1);
    let record = record();
    let judging = setup.judge.judge(input(&first, &record));
    let drive = async {
        setup.clock.wait_for_sleeps(1).await;
        setup.clock.advance(Duration::from_secs(20));
    };
    let (outcome, ()) = tokio::join!(judging, drive);
    assert_eq!(outcome.skipped, [format!("{SMALL}: timeout")]);
    assert_eq!(outcome.chain_step, ChainStep::TurnModel);

    let outcome = setup.judge.judge(input(&later(&first, &ids(2), 3), &record)).await;
    assert_eq!(outcome.chain_step, ChainStep::ClassifierModel);
    assert_eq!(outcome.skipped, Vec::<String>::new());
    assert_eq!(setup.provider.models_asked(), [SMALL, TURN, SMALL]);
}

#[tokio::test]
async fn a_refused_format_is_left_out_from_then_on() {
    let refused =
        || ProviderError::api(Some(400), None, "Unsupported parameter: 'text.format'".to_owned());
    let setup =
        setup(Scripted::new([Reply::Error(refused), Reply::Text(ALLOW), Reply::Text(ALLOW)]));
    let record = record();
    setup.judge.judge(input(&ids(1), &record)).await;
    // Another conversation sends the model no form at once.
    setup.judge.judge(input(&ids(2), &record)).await;
    let outputs: Vec<bool> =
        setup.provider.requests().iter().map(|request| request.output.is_some()).collect();
    assert_eq!(outputs, [true, false, false]);
}

/// Two providers, OpenAI's the default.
#[derive(Debug)]
struct TwoProviders(Arc<Scripted>, Arc<Scripted>);

impl efr_conversation::ProviderRouter for TwoProviders {
    fn default_provider(&self) -> Arc<dyn Provider> {
        Arc::clone(&self.0) as Arc<dyn Provider>
    }

    fn get(&self, id: &str) -> Option<Arc<dyn Provider>> {
        [&self.0, &self.1]
            .into_iter()
            .find(|provider| provider.id.as_str() == id)
            .map(|provider| Arc::clone(provider) as Arc<dyn Provider>)
    }
}

#[tokio::test]
async fn the_judge_asks_the_provider_of_the_turn_with_the_small_model_of_its_company() {
    let openai = Scripted::named("openai-api", Vec::new(), [Reply::Text(ALLOW)]);
    let anthropic = Scripted::named("anthropic-api", Vec::new(), [Reply::Text(ALLOW)]);
    let (_, settings) = watch::channel(Arc::new(Settings::default()));
    let router = TwoProviders(Arc::clone(&openai), Arc::clone(&anthropic));
    let judge = ClassifierJudge::new(Arc::new(router), settings, TestClock::new().shared());
    let record = record();

    let claude_turn =
        JudgeInput { turn_provider: Some("anthropic-api"), ..input(&ids(1), &record) };
    let outcome = judge.judge(claude_turn).await;
    assert_eq!(outcome.judgement, Some(allowed()));
    assert_eq!(anthropic.models_asked(), [efr_providers::anthropic::CLASSIFIER_MODEL]);
    assert!(openai.requests().is_empty());

    // A turn that names no provider, or one that efrd does not run, goes to the default.
    let gone = JudgeInput { turn_provider: Some("openai-subscription"), ..input(&ids(2), &record) };
    judge.judge(gone).await;
    assert_eq!(openai.models_asked(), [efr_providers::openai::CLASSIFIER_MODEL]);
}
