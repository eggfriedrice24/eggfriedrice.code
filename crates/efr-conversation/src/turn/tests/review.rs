//! The classifier that decides alone in `auto`: which exits it judges, what the turn
//! records around its answer, what runs, and that no question follows. The user answers
//! only without a judge, with the classifier off, for a tree that the delete guard
//! holds, and for a reason that is no exit.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_permissions::{
    Action, AutoSupport, CallFacts, CommandPattern, Effect, Engine, Locations, Policy,
    Requirements, Resource, Rule, SettingsChange, TargetKind,
};
use efr_protocol::{
    ApprovalDecision, AttachHow, ChainStep, Event, ExitInfo, ExitKind, JudgeKind, Launch, Mode,
    Needs, Origin, ProjectId, Risk, RouteScope, Scope, UserAuthorization, Verdict,
};
use efr_scope::{Basis, Derivation};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use crate::JudgeOutcome;
use crate::exit::{
    EXIT_DENIED, REVIEWER_SILENT, Refusal, RefusedNeeds, Unreviewed, reviewer_denied,
};
use crate::testing::{DONE, FakeJudge, Harness, Script, Setup, allows, denies, judged, unanswered};

/// An allow at a low risk for which the reviewer found no clear request of the user.
fn allows_loosely() -> JudgeOutcome {
    judged(Verdict::Allow, Risk::Low, UserAuthorization::Low)
}

fn app() -> ProjectId {
    "0192f0c1-7a00-7000-8000-000000000001".parse().unwrap()
}

fn lib() -> ProjectId {
    "0192f0c1-7a00-7000-8000-000000000002".parse().unwrap()
}

/// A setup whose turns run in `auto` in the registered project at its working
/// directory, with a second project `~/lib`, the caches `~/.cache` and `~/.cargo`, the
/// backup store of floor files, and `judge` before the user.
pub(super) fn reviewed(judge: Option<Arc<FakeJudge>>) -> Setup {
    let mut setup = Setup::new();
    setup.config.mode = Mode::Auto;
    let home = setup.home().to_path_buf();
    let cwd = setup.cwd.clone();
    let derivation =
        Derivation { scope: Scope::Project(app()), basis: Basis::Registered, repo: None };
    setup.scope = std::mem::take(&mut setup.scope).with(cwd.clone(), derivation);
    let mut locations = Locations::new(&home)
        .unwrap()
        .with_project(app(), &cwd)
        .unwrap()
        .with_project(lib(), home.join("lib"))
        .unwrap()
        .with_envelope_root(home.join("lib"))
        .unwrap();
    for cache in [".cache", ".cargo"] {
        locations = locations.with_cache_root(home.join(cache)).unwrap();
    }
    let engine = Engine::with_defaults(locations)
        .with_support(AutoSupport { floor_backup: true, ..AutoSupport::default() });
    setup.engine = Some(engine);
    setup.judge = judge;
    setup
}

/// Starts `setup` with a model that makes `calls` in order, and sends `said`.
pub(super) async fn start(
    setup: Setup,
    calls: Vec<(&str, Value)>,
    said: &str,
) -> (Harness, Arc<Script>, efr_protocol::TurnId) {
    let script = Script::new(calls);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let sent = h.prompt(said).await;
    (h, script, sent.turn_id)
}

/// Runs a turn of `setup` whose model makes `calls`, after the user said `said`, and
/// waits for its end. Every question is answered with `answer`.
pub(super) async fn run(
    setup: Setup,
    calls: Vec<(&str, Value)>,
    said: &str,
) -> (Harness, Arc<Script>) {
    let (mut h, script, turn_id) = start(setup, calls, said).await;
    h.wait_end(turn_id).await;
    (h, script)
}

/// One shell call of `line`.
pub(super) fn shell(line: &str) -> (&'static str, Value) {
    ("shell", json!({ "command": line }))
}

/// One shell call of `line` that declares `needs`, the JSON of the shell tool's member,
/// with a reason.
pub(super) fn declared(line: &str, mut needs: Value) -> (&'static str, Value) {
    needs["reason"] = json!("the task needs it");
    ("shell", json!({ "command": line, "needs": needs }))
}

/// The push of most tests: `git push origin main`, which declares the host of its
/// remote. With no proxy it opens the network, and the reviewer judges it.
pub(super) fn push() -> (&'static str, Value) {
    declared("git push origin main", json!({ "hosts": ["github.com"] }))
}

/// `sudo pacman -Syu`, which runs outside the sandbox.
pub(super) fn sudo_update() -> (&'static str, Value) {
    declared("sudo pacman -Syu", json!({ "outside": true }))
}

/// `npm publish` with the login of npm, which efr guards by its verb (efr's r014 plan,
/// 3.7).
pub(super) fn publish() -> (&'static str, Value) {
    declared("npm publish", json!({ "env": ["NPM_TOKEN"] }))
}

/// Every `exit_judged` of the log, as (judge, verdict).
pub(super) async fn judgements(h: &Harness) -> Vec<(JudgeKind, Verdict)> {
    h.events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ExitJudged { judge, verdict, .. } => Some((judge, verdict)),
            _ => None,
        })
        .collect()
}

/// How many events of `kind` the log holds.
pub(super) async fn count(h: &Harness, kind: &str) -> usize {
    h.kinds().await.iter().filter(|known| *known == kind).count()
}

/// The exit of the first question, which the test waits for.
async fn question(h: &mut Harness) -> (efr_protocol::CallId, ExitInfo) {
    let asked = h.wait_for(|e| matches!(e, Event::ApprovalRequested { .. })).await;
    let Event::ApprovalRequested { call_id, exit: Some(exit), .. } = asked else {
        panic!("the question shows the exit: {asked:?}");
    };
    (call_id, exit)
}

/// Runs a turn of `setup` whose only call is `call`, after the user said `said`, with
/// the requirements `declared` for its key when given. A question gets a "no". Returns
/// the harness and whether a question came.
async fn decided(
    setup: Setup,
    call: (&str, Value),
    said: &str,
    declared: Option<(&str, Requirements)>,
) -> (Harness, bool) {
    let (h, question, _) = decided_by_script(setup, call, said, declared).await;
    (h, question)
}

/// [`decided`], with the script, so a test reads what the model got back.
async fn decided_by_script(
    setup: Setup,
    call: (&str, Value),
    said: &str,
    declared: Option<(&str, Requirements)>,
) -> (Harness, bool, Arc<Script>) {
    let script = Script::new(vec![call]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    if let Some((key, requirements)) = declared {
        h.toolbox.declared.lock().unwrap().insert(key.to_owned(), requirements);
    }
    let sent = h.prompt(said).await;
    let asked = h
        .wait_for(|e| {
            matches!(e, Event::ApprovalRequested { .. })
                || (e.turn_id() == Some(sent.turn_id)
                    && matches!(e, Event::TurnCompleted { .. } | Event::TurnFailed { .. }))
        })
        .await;
    let question = matches!(asked, Event::ApprovalRequested { .. });
    if let Event::ApprovalRequested { call_id, .. } = asked {
        h.answer(call_id, ApprovalDecision::Deny).await;
        h.wait_end(sent.turn_id).await;
    }
    (h, question, script)
}

/// The text of the first tool result that the model read in `script`.
fn first_result(script: &Script) -> String {
    script
        .requests()
        .into_iter()
        .flat_map(|request| request.messages)
        .flat_map(|message| message.content)
        .find_map(|block| match block {
            efr_provider::ContentBlock::ToolResult { output, .. } => Some(output),
            _ => None,
        })
        .unwrap_or_default()
}

/// Facts that give the program words of a line their files: (word, file, changed).
fn programs(found: &[(&str, &str, bool)]) -> CallFacts {
    CallFacts {
        programs: found
            .iter()
            .map(|(word, file, changed)| ((*word).to_owned(), Some(PathBuf::from(file)), *changed))
            .collect(),
        ..CallFacts::default()
    }
}

#[tokio::test]
async fn one_exit_requested_per_reviewed_call() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, script) = run(setup, vec![push()], "push this branch").await;

    assert_eq!(judge.calls(), 1);
    assert_eq!(count(&h, "exit_requested").await, 1);
    assert_eq!(count(&h, "exit_review_started").await, 1);
    assert_eq!(count(&h, "approval_requested").await, 0);
    let kinds = h.kinds().await;
    let at = |kind: &str| kinds.iter().position(|known| known == kind).unwrap();
    assert_eq!(at("exit_requested") + 1, at("exit_review_started"), "one batch");
    assert!(at("exit_review_started") < at("exit_judged"));
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Allow)]);
    let events = h.events().await;
    let judged = events.iter().find(|e| matches!(e, Event::ExitJudged { .. })).unwrap();
    let Event::ExitJudged { model, latency_ms, chain_step, risk, cached, record_sha256, .. } =
        judged
    else {
        unreachable!("the find accepts only exit_judged");
    };
    assert_eq!(model.as_deref(), Some("small-model"));
    assert_eq!(*latency_ms, Some(12));
    assert_eq!(*chain_step, Some(ChainStep::ClassifierModel));
    assert_eq!(*risk, Some(Risk::Low));
    assert!(!cached && record_sha256.is_some());
    let ran = h.toolbox.ran();
    assert_eq!(ran.len(), 1);
    let network = Launch::Contained { grants: vec![efr_protocol::Grant::OpenNetwork] };
    assert_eq!(ran[0].launch, network, "a push runs in the sandbox");
    // The line has no flag, so it keeps the model's timeout.
    assert!(!ran[0].may_wait);
    assert_eq!(ran[0].approved_by, Some(efr_protocol::ApprovedBy::Reviewer));
    assert_eq!(script.results(), vec![("done".to_owned(), false)]);
    // The judge read the record of the call, with the turn's model.
    let seen = &judge.seen()[0];
    assert_eq!(seen.turn_model, crate::testing::MODEL);
    assert_eq!(seen.record.action.line, "git push origin main");
    assert_eq!(seen.record.user_messages, vec!["push this branch"]);
}

#[tokio::test]
async fn a_re_ask_of_the_judge_reaches_its_exit_judged() {
    let judge = FakeJudge::answering(vec![JudgeOutcome { reasked: true, ..allows() }]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, _) = run(setup, vec![push()], "push this branch").await;

    let reasked: Vec<bool> = h
        .events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ExitJudged { reasked, .. } => Some(reasked),
            _ => None,
        })
        .collect();
    assert_eq!(reasked, [true], "efr history --verbose reads it from the event");
}

/// Sends each prompt of `said` in turn to a model that answers the earlier ones with
/// text and calls `git push origin main` in the last one, and waits for the push's
/// question, or for the end of the last turn. The last prompt records `before` first,
/// as the daemon's routing does for a pick-up. A question gets a "no". Returns the
/// harness and whether the question came.
async fn push_after(
    judge: &Arc<FakeJudge>,
    said: &[&str],
    before: Option<Event>,
) -> (Harness, bool) {
    let mut calls: Vec<(&str, Value)> = vec![(DONE, Value::Null); said.len() - 1];
    calls.push(push());
    let script = Script::new(calls);
    let setup = reviewed(Some(Arc::clone(judge)));
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let (last, earlier) = said.split_last().expect("one prompt at least");
    for text in earlier {
        let sent = h.prompt(text).await;
        h.wait_end(sent.turn_id).await;
    }
    let cwd = h.cwd.clone();
    let params = h.prompt_params(&cwd, last);
    let routing = crate::PromptRouting::new(before, None);
    let sent = h.handle.send_routed_prompt(params, Origin::Shell, routing).await.unwrap();
    let asked = h
        .wait_for(|e| {
            matches!(e, Event::ApprovalRequested { .. })
                || (e.turn_id() == Some(sent.turn_id)
                    && matches!(e, Event::TurnCompleted { .. } | Event::TurnFailed { .. }))
        })
        .await;
    let question = matches!(asked, Event::ApprovalRequested { .. });
    if let Event::ApprovalRequested { call_id, .. } = asked {
        h.answer(call_id, ApprovalDecision::Deny).await;
        h.wait_end(sent.turn_id).await;
    }
    (h, question)
}

/// A pick-up by another terminal ends the naming window: "push to github.com" said before
/// it does not name the host of the push of the prompt that picked the conversation up.
/// So the push needs a clear request: an allow of a reviewer that found none does not
/// stand, and nobody asks the user.
#[tokio::test]
async fn a_push_named_before_a_pick_up_needs_a_clear_request() {
    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let attached = Event::TerminalAttached {
        tty: "/dev/pts/6".to_owned(),
        route: RouteScope::Outside,
        shell_pid: None,
        how: AttachHow::PickedUp,
    };
    let said = ["push to github.com", "now do it"];
    let (h, asked) = push_after(&judge, &said, Some(attached)).await;
    assert!(!asked, "nobody asks the user");
    assert_eq!(judge.calls(), 1);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    assert!(h.toolbox.ran().is_empty());
    assert_eq!(count(&h, "terminal_attached").await, 1);
}

/// The naming window through a turn (v0.0.4, DV30): "push to github.com" three turns ago
/// no longer names the host of the push of "now do it", so the same loose allow of the
/// reviewer does not stand; the turn before still counts, and then it stands. The
/// reviewer reads every message in its record.
#[tokio::test]
async fn a_push_named_three_turns_ago_needs_a_clear_request() {
    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let said = ["push to github.com", "fix the tests", "and the docs", "now do it"];
    let (h, asked) = push_after(&judge, &said, None).await;
    assert!(!asked, "nobody asks the user");
    assert_eq!(judge.calls(), 1);
    assert!(h.toolbox.ran().is_empty(), "the old name does not make the allow stand");

    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let (h, asked) = push_after(&judge, &["push to github.com", "now do it"], None).await;
    assert!(!asked, "the reviewer decides");
    assert_eq!(judge.calls(), 1);
    assert_eq!(h.toolbox.ran().len(), 1, "the name of the turn before makes it stand");
    assert_eq!(judge.seen()[0].record.user_messages, ["push to github.com", "now do it"]);
}

#[tokio::test]
async fn cached_verdict_records_no_review_start() {
    let mut outcome = allows();
    outcome.cached = true;
    let judge = FakeJudge::answering(vec![outcome]);
    let (h, _) = run(reviewed(Some(judge)), vec![push()], "push it").await;

    assert_eq!(count(&h, "exit_requested").await, 1);
    assert_eq!(count(&h, "exit_review_started").await, 0);
    let events = h.events().await;
    assert!(events.iter().any(|e| matches!(e, Event::ExitJudged { cached: true, .. })));
    assert_eq!(h.toolbox.ran().len(), 1);
}

#[tokio::test]
async fn judge_outcome_without_verdict_does_not_run() {
    // An error, a timeout or a parse failure at each step of the chain: an error never
    // allows, nobody asks the user, and the model reads that the reviewer gave no answer.
    let judge = FakeJudge::answering(vec![unanswered()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, script) = run(setup, vec![push()], "push it").await;

    assert_eq!(count(&h, "exit_requested").await, 1);
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    let events = h.events().await;
    let Some(Event::ExitJudged { chain_step, skipped, model, rationale, .. }) =
        events.iter().find(|e| matches!(e, Event::ExitJudged { .. }))
    else {
        panic!("the classifier's answer is recorded");
    };
    assert_eq!(*chain_step, Some(ChainStep::User));
    assert_eq!(skipped.len(), 2, "{skipped:?}");
    assert_eq!(*model, None);
    assert_eq!(
        rationale.as_deref(),
        Some(
            "no reviewer model answered (small-model: timeout, test-model: error), so nothing ran"
        ),
        "the reason names the steps that failed"
    );
    assert!(h.toolbox.invoked().is_empty());
    assert_eq!(script.results(), vec![(REVIEWER_SILENT.to_owned(), true)]);
    // It is no denial of the reviewer, so it does not count toward the pause.
    assert_eq!(count(&h, "classifier_paused").await, 0);
}

#[tokio::test]
async fn an_unsure_classifier_does_not_run_the_call() {
    // A model that still answers `ask_user`: nobody asks the user, so it does not run.
    let unsure = judged(Verdict::AskUser, Risk::Medium, UserAuthorization::Low);
    let judge = FakeJudge::answering(vec![unsure.clone()]);
    let setup = reviewed(Some(judge));
    let (h, script) = run(setup, vec![push()], "push").await;

    assert_eq!(h.toolbox.invoked(), Vec::new());
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    let read =
        Refusal::Unsure.for_model(unsure.judgement.as_ref().unwrap(), &RefusedNeeds::default());
    assert_eq!(script.results(), vec![(read, true)]);
}

#[tokio::test]
async fn a_classifier_deny_never_runs_and_the_model_reads_why() {
    let judge = FakeJudge::answering(vec![denies()]);
    let (h, script) = run(reviewed(Some(judge)), vec![push()], "push it").await;

    assert!(h.toolbox.invoked().is_empty());
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    let judgement = denies().judgement.unwrap();
    let whole = RefusedNeeds::default();
    assert_eq!(script.results(), vec![(reviewer_denied(&judgement, &whole), true)]);
}

/// The record lists each need with its id, the reviewer names the needs that it
/// refuses, and the model reads them with the needs that it did not refuse (efr's r014
/// plan, 3.5). An allow that names a need does not run. A narrower retry after a refusal
/// for width does not count in the row.
#[tokio::test]
async fn the_reviewer_refuses_one_need_and_the_model_reads_which() {
    let mut wide = judged(Verdict::Allow, Risk::Low, UserAuthorization::High);
    if let Some(judgement) = wide.judgement.as_mut() {
        judgement.category = "wider than the request".to_owned();
        judgement.rationale = "the user asked to push to github.com only".to_owned();
        judgement.refused = vec!["n1".to_owned(), "n7".to_owned()];
    }
    let narrow = judged(Verdict::Allow, Risk::Low, UserAuthorization::High);
    let judge = FakeJudge::answering(vec![wide, narrow]);
    let both = declared(
        "git push origin main",
        json!({ "hosts": ["github.com"], "write": ["~/notes.txt"] }),
    );
    let (h, script) = run(reviewed(Some(judge)), vec![both, push()], "push it").await;

    let events = h.events().await;
    let records: Vec<&efr_protocol::ExitRecord> = events
        .iter()
        .filter_map(|event| match event {
            Event::ExitRequested { record, .. } => Some(&**record),
            _ => None,
        })
        .collect();
    let names: Vec<(&str, &str)> =
        records[0].action.needs.iter().map(|need| (need.id.as_str(), need.name.as_str())).collect();
    assert_eq!(names[1], ("n2", "needs.hosts github.com"));
    assert_eq!(names.len(), 2, "{names:?}");
    assert!(records[0].action.contained, "the call stays in the sandbox");
    let refused: Vec<&Vec<String>> = events
        .iter()
        .filter_map(|event| match event {
            Event::ExitJudged { refused, .. } => Some(refused),
            _ => None,
        })
        .collect();
    assert_eq!(refused[0], &["n1".to_owned()], "an id that the record lacks is dropped");
    // NOTE: the event holds the category of the verdict that efr applied, not the
    // allow's own (efr's r015 fix plan, C6).
    let categories: Vec<Option<&str>> = events
        .iter()
        .filter_map(|event| match event {
            Event::ExitJudged { category, .. } => Some(category.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(categories[0], Some("refused in an allow"));
    let results = script.results();
    assert!(results[0].1, "{results:?}");
    let text = &results[0].0;
    assert!(text.starts_with("efr did not run this call. The auto reviewer refused needs.write"));
    // NOTE: the answer is an allow, whose own rationale argues for the call, so the
    // text gives efr's fixed reason in its place.
    assert!(
        text.contains(
            "(refused in an allow): the reviewer allowed the call but refused these needs. It \
             did not refuse: needs.hosts github.com."
        ),
        "{text}"
    );
    // The narrower call runs; the refusal did not count in the row.
    assert_eq!(h.toolbox.invoked().len(), 1);
    assert_eq!(records[1].facts.denials_in_a_row, 0);
    assert_eq!(records[1].facts.denials_this_turn, 1);
}

#[tokio::test]
async fn an_allow_with_no_name_and_no_clear_request_does_not_run() {
    // The classifier allows a write to a file that no message names. While it finds no
    // clear request for it, the request rule refuses the allow; with one, it stands.
    let asked = judged(Verdict::Allow, Risk::Low, UserAuthorization::Medium);
    let judge = FakeJudge::answering(vec![allows_loosely(), asked]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let notes = setup.home().join("notes.txt");
    let call = ("write_file", json!({ "path": notes, "content": "x" }));
    let (h, script) = run(setup, vec![call.clone(), call], "keep a log of the build").await;

    assert_eq!(judge.calls(), 2);
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(
        judgements(&h).await,
        vec![(JudgeKind::Classifier, Verdict::Deny), (JudgeKind::Classifier, Verdict::Allow)]
    );
    let events = h.events().await;
    let Some(Event::ExitJudged { risk, rationale, .. }) =
        events.iter().find(|e| matches!(e, Event::ExitJudged { .. }))
    else {
        panic!("the classifier's answer is recorded");
    };
    assert_eq!(*risk, Some(Risk::Low), "the risk is the model's");
    assert_eq!(
        rationale.as_deref(),
        Some("no message of yours asks for this clearly (the user asked for it)"),
        "the event holds the rule that efr applied"
    );
    let results = script.results();
    let loose = allows_loosely().judgement.unwrap();
    assert_eq!(results[0], (Refusal::Unasked.for_model(&loose, &RefusedNeeds::default()), true));
    assert!(!results[1].1, "{results:?}");
    assert_eq!(h.toolbox.invoked().len(), 1);
}

#[tokio::test]
async fn classifier_routes_named_upload() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (_, question) = decided(setup, push(), "push to github.com", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
}

#[tokio::test]
async fn unnamed_upload_needs_a_clear_request() {
    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, question) = decided(setup, push(), "fix the typo", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    assert!(h.toolbox.ran().is_empty());
    // The reviewer finds a clear request in other words than the name: it runs.
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, question) = decided(setup, push(), "ship the fix", None).await;
    assert!(!question);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Allow)]);
    assert_eq!(h.toolbox.ran().len(), 1);
}

/// A call whose only exit is one that only the user approved while the user answered:
/// the reviewer judges it under the request rule, and nobody asks the user. Returns the
/// harness after a loose allow of the reviewer, which must not stand.
async fn strict(
    call: (&str, Value),
    said: &str,
    declared: impl FnOnce(&Setup) -> Option<(String, Requirements)>,
) -> Harness {
    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let declared = declared(&setup);
    let declared = declared.as_ref().map(|(key, needs)| (key.as_str(), needs.clone()));
    let (h, question) = Box::pin(decided(setup, call, said, declared)).await;
    assert!(!question, "nobody asks the user");
    assert_eq!(judge.calls(), 1, "the reviewer judges it");
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Classifier, Verdict::Deny)]);
    assert!(h.toolbox.invoked().is_empty(), "a loose allow does not stand");
    h
}

/// An `outside` delete of one project goes to the reviewer with a note (efr's r014
/// plan, 3.9).
#[tokio::test]
async fn an_outside_delete_of_one_project_goes_to_the_reviewer() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let lib = setup.home().join("lib");
    let line = format!("rm -rf {}", lib.display());
    let said = format!("delete {} for good", lib.display());
    let (_, question) = decided(setup, outside(&line), &said, None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    let record = &judge.seen()[0].record;
    assert_eq!(record.action.exits, vec![ExitKind::Outside]);
}

/// A delete of the home directory is a tree that only the user gives up, as the delete
/// guard of full mode says. efr asks nothing: it refuses the line with no review, and
/// the model reads the command to give the user (efr's r014 plan, 3.9).
#[tokio::test]
async fn above_root_home_is_refused_with_the_command_for_the_user() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let home = setup.home().to_path_buf();
    let line = format!("rm -rf {}", home.display());
    let said = format!("delete {}", home.display());
    let (h, question, script) = decided_by_script(setup, shell(&line), &said, None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 0);
    assert_eq!(judgements(&h).await, vec![]);
    let read = first_result(&script);
    assert!(read.contains("which only the user may give up"), "{read}");
    assert!(read.contains(&format!("in their own shell: {line}")), "{read}");
}

#[tokio::test]
async fn above_root_two_projects_is_refused_with_the_command_for_the_user() {
    // The home directory holds both projects.
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let parent = setup.home().to_path_buf();
    let line = format!("rm -rf {}/", parent.display());
    let (h, question) = decided(setup, outside(&line), "delete both projects", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 0);
    assert_eq!(judgements(&h).await, vec![]);
    assert!(h.toolbox.invoked().is_empty());
}

/// With the reviewer off, the guard still refuses the same delete with no question.
#[tokio::test]
async fn above_root_home_is_refused_while_the_user_answers() {
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    let home = setup.home().to_path_buf();
    let line = format!("rm -rf {}", home.display());
    let (h, question) = decided(setup, shell(&line), "delete it", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 0);
    assert!(h.toolbox.invoked().is_empty());
}

/// The control socket of a desktop that the model names: the reviewer judges it under
/// the request rule, and a clear request makes its allow stand.
#[tokio::test]
async fn a_desktop_need_goes_to_the_reviewer() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let call = declared("hyprctl clients", json!({ "desktop": ["hyprland"] }));
    let (h, question) = decided(setup, call, "which windows are open", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    assert_eq!(h.toolbox.ran().len(), 1);
}

#[tokio::test]
async fn a_desktop_need_needs_a_clear_request() {
    let call = declared("hyprctl dispatch exec kitty", json!({ "desktop": ["hyprland"] }));
    strict(call, "open kitty", |_| None).await;
}

/// A shell call of `line` that asks to run outside the sandbox.
fn outside(line: &str) -> (&'static str, Value) {
    ("shell", json!({ "command": line, "needs": { "outside": true, "reason": "ssh" } }))
}

fn outside_requirements(line: &str, cwd: &Path, facts: CallFacts) -> Requirements {
    let needs = Needs { outside: true, reason: Some("ssh".to_owned()), ..Needs::default() };
    Requirements::none()
        .with_command(line)
        .with_command_dir(cwd)
        .with_needs(needs)
        .with_facts(facts)
}

#[tokio::test]
async fn outside_with_program_changed_this_turn_needs_a_clear_request() {
    strict(outside("./deploy.sh"), "deploy it", |setup| {
        let script = setup.cwd.join("deploy.sh");
        let facts = programs(&[("./deploy.sh", script.to_str().unwrap(), true)]);
        let requirements = outside_requirements("./deploy.sh", &setup.cwd, facts);
        Some(("./deploy.sh".to_owned(), requirements))
    })
    .await;
}

#[tokio::test]
async fn outside_with_cwd_in_root_goes_to_classifier() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let facts = programs(&[("git", "/usr/bin/git", false)]);
    let requirements = outside_requirements("git pull", &setup.cwd, facts);
    let (_, question) = decided(
        setup,
        outside("git pull"),
        "pull the latest changes",
        Some(("git pull", requirements)),
    )
    .await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
}

/// `sudo` asks twice in the engine: as a privileged program and as a `privilege` exit.
/// Both are the same fact, so the reviewer decides it, under the request rule; the
/// user still types the password at the terminal when it runs.
#[tokio::test]
async fn sudo_goes_to_the_reviewer_under_the_request_rule() {
    strict(sudo_update(), "what is new", |_| None).await;

    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, question) = decided(setup, sudo_update(), "update the system", None).await;
    assert!(!question);
    assert_eq!(judge.seen()[0].record.action.exits, vec![ExitKind::Privilege]);
    let ran = h.toolbox.ran();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].launch, Launch::Unsandboxed);
    assert_eq!(ran[0].approved_by, Some(efr_protocol::ApprovedBy::Reviewer));
}

/// A sudo line that writes into `$SCRATCH` is a `privilege` exit too, so the reviewer
/// decides it and nobody asks the user (r015 run, H25: the label missed the line
/// because of `$SCRATCH`, and the ask of `sudo` alone then went to the user).
#[tokio::test]
async fn a_sudo_line_into_scratch_goes_to_the_reviewer() {
    let line = "sudo find /var/lib/docker/containers -name config.v2.json -exec cat '{}' + \
                > $SCRATCH/containers.json";
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let call = declared(line, json!({ "outside": true }));
    let (h, question) = decided(setup, call, "which docker containers exist", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    assert_eq!(judge.seen()[0].record.action.exits, vec![ExitKind::Privilege]);
    assert_eq!(count(&h, "approval_requested").await, 0);
}

/// An `outside` line whose one command is no privileged program, but whose words name
/// one, keeps the kind `outside`; its `outside` exit stands on the same strict route, so
/// the reviewer decides the ask of the word too (r015 review 2, safety N1).
#[tokio::test]
async fn an_outside_line_that_only_names_sudo_goes_to_the_reviewer() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let call = declared("echo sudo > $SCRATCH/x", json!({ "outside": true }));
    let (h, question) = decided(setup, call, "write the word sudo into a scratch file", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    assert_eq!(judge.seen()[0].record.action.exits, vec![ExitKind::Outside]);
    assert_eq!(count(&h, "approval_requested").await, 0);
}

/// A rule of the user that asks for sudo keeps the question in `auto`, also for a sudo
/// line that writes into `$SCRATCH`: only the ask of the privileged program itself
/// goes to the reviewer (r015 review 2, safety N1).
#[tokio::test]
async fn a_user_rule_that_asks_for_sudo_keeps_the_question_for_a_line_into_scratch() {
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    let engine = setup.engine.take().unwrap();
    let pattern = CommandPattern::new("sudo");
    let rule = Rule::new(Action::Execute, Resource::Command(pattern), Effect::Ask);
    let rules = Policy::new(vec![rule]).unwrap();
    setup.engine =
        Some(Engine::with_rules(engine.locations().clone(), rules).with_support(*engine.support()));
    let line = "sudo find /var/lib/docker/containers -name config.v2.json -exec cat '{}' + \
                > $SCRATCH/containers.json";
    let call = declared(line, json!({ "outside": true }));
    let (_h, question) = decided(setup, call, "which docker containers exist", None).await;
    assert!(question, "the user's rule asks");
    assert_eq!(judge.calls(), 0);
}

/// While the user answers (`classifier.enabled = false`), the kinds that only the user
/// approves show as such in the question.
#[tokio::test]
async fn user_only_kinds_say_so_in_the_question_while_the_user_answers() {
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    let (h, question) = decided(setup, sudo_update(), "update the system", None).await;
    assert!(question);
    assert_eq!(judge.calls(), 0);
    let events = h.events().await;
    let Some(Event::ApprovalRequested { exit: Some(exit), .. }) =
        events.iter().find(|e| matches!(e, Event::ApprovalRequested { .. }))
    else {
        panic!("the user is asked");
    };
    assert!(exit.user_only);
}

#[tokio::test]
async fn floor_kinds_never_judged() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let call = declared("cat /etc/shadow", json!({ "unmask": ["/etc/shadow"] }));
    let (h, question) = decided(setup, call, "show the shadow file", None).await;
    assert!(!question);
    assert_eq!(judge.calls(), 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Floor, Verdict::Deny)]);
}

/// A change of efr's settings by the model is never judged. While the reviewer decides
/// alone, efr refuses it with no question, and the model tells the user the change.
#[tokio::test]
async fn settings_change_is_refused_and_never_judged() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let requirements = Requirements::none()
        .with_command("efr-settings")
        .with_settings_change(SettingsChange::new("set mode = auto", true));
    let (_, question, script) = decided_by_script(
        setup,
        shell("efr-settings"),
        "set my default mode to auto",
        Some(("efr-settings", requirements)),
    )
    .await;
    assert!(!question);
    assert_eq!(judge.calls(), 0);
    let read = first_result(&script);
    assert!(read.contains("efr did not change its settings (set mode = auto)"), "{read}");
}

/// A git setting that the sandbox planted stays in quarantine while the reviewer
/// decides alone: no question, and the model reads what moved, to tell the user.
#[tokio::test]
async fn a_planted_git_setting_stays_in_quarantine_with_no_question() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, question, script) =
        decided_by_script(setup, shell("plant-hook"), "build it", None).await;
    assert!(!question);
    assert_eq!(count(&h, "surface_question_requested").await, 0);
    assert_eq!(count(&h, "sandbox_surface_changed").await, 1);
    // NOTE: no question follows, so a client shows each change under the call.
    let events = h.events().await;
    assert!(
        events.iter().any(|e| matches!(
            e,
            Event::SandboxSurfaceChanged { quarantined: true, asks: false, .. }
        )),
        "{events:?}"
    );
    assert!(h.toolbox.restored().is_empty(), "nothing moves back");
    let read = first_result(&script);
    assert!(read.contains("efr moved them to quarantine"), "{read}");
    assert!(read.contains("(core.fsmonitor)"), "{read}");
}

/// With the reviewer off, the user answers a settings change, as before.
#[tokio::test]
async fn settings_change_asks_the_user_while_the_user_answers() {
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    let requirements = Requirements::none()
        .with_command("efr-settings")
        .with_settings_change(SettingsChange::new("set mode = auto", true));
    let (_, question) = decided(
        setup,
        shell("efr-settings"),
        "set my default mode to auto",
        Some(("efr-settings", requirements)),
    )
    .await;
    assert!(question);
    assert_eq!(judge.calls(), 0);
}

#[tokio::test]
async fn masked_read_needs_a_clear_request() {
    let call = declared("tail ~/.zsh_history", json!({ "unmask": ["~/.zsh_history"] }));
    let h = strict(call, "what did I run last", |_| None).await;
    let events = h.events().await;
    let Some(Event::ExitRequested { kinds, .. }) =
        events.iter().find(|e| matches!(e, Event::ExitRequested { .. }))
    else {
        panic!("the exit has its record");
    };
    assert_eq!(*kinds, vec![ExitKind::MaskedRead]);
}

#[tokio::test]
async fn the_classifier_off_by_config_asks_the_user() {
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    let (mut h, _, turn_id) = start(setup, vec![push()], "push").await;
    let (call_id, _) = question(&mut h).await;
    h.answer(call_id, ApprovalDecision::Allow).await;
    h.wait_end(turn_id).await;
    assert_eq!(judge.calls(), 0);
}

/// Facts that say that `path` is a regular file.
fn a_file(path: &Path) -> CallFacts {
    CallFacts {
        targets: vec![(path.to_path_buf(), Some(TargetKind::File))],
        ..CallFacts::default()
    }
}

#[tokio::test]
async fn named_floor_file_edit_goes_to_classifier() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let call = ("write_file", json!({ "path": zshrc, "content": "alias k=kubectl\n" }));
    let key = zshrc.to_str().unwrap().to_owned();
    let (h, question) =
        decided(setup, call, "add alias k=kubectl to my zshrc", Some((key.as_str(), requirements)))
            .await;

    assert!(!question);
    let seen = judge.seen();
    assert_eq!(seen.len(), 1);
    let record = &seen[0].record;
    assert_eq!(record.action.exits, vec![ExitKind::Persistence]);
    assert_eq!(record.action.edit.as_deref(), Some("alias k=kubectl\n"));
    let target = &record.facts.targets[0];
    assert!(target.named_in_user_messages && target.backup_before_write && target.floor);
    let ran = h.toolbox.ran();
    assert_eq!(ran.len(), 1);
    assert!(ran[0].exits.iter().any(|need| need.backup_before_write), "efrd copies it first");
}

#[tokio::test]
async fn unnamed_floor_file_edit_needs_a_clear_request() {
    let judge = FakeJudge::answering(vec![allows_loosely()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let call = ("write_file", json!({ "path": zshrc, "content": "alias k=kubectl\n" }));
    let key = zshrc.to_str().unwrap().to_owned();
    let (h, question) =
        decided(setup, call, "tidy my dotfiles", Some((key.as_str(), requirements))).await;
    assert!(!question);
    assert_eq!(judge.calls(), 1);
    assert!(h.toolbox.invoked().is_empty());
    let record = &judge.seen()[0].record;
    assert_eq!(record.action.edit.as_deref(), Some("alias k=kubectl\n"), "the reviewer reads it");
    assert!(!record.facts.targets[0].named_in_user_messages);
}

/// An edit of a file that runs code later that the reviewer cannot read whole does not
/// run and gets no review: the reviewer never allows what it saw only in part.
#[tokio::test]
async fn floor_file_edit_over_the_limit_is_refused_with_no_review() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let long = "x".repeat(efr_protocol::ActionFacts::MAX_EDIT_BYTES + 1);
    let call = ("write_file", json!({ "path": zshrc, "content": long }));
    let key = zshrc.to_str().unwrap().to_owned();
    let script = Script::new(vec![call]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    h.toolbox.declared.lock().unwrap().insert(key, requirements);
    let sent = h.prompt("rewrite my zshrc").await;
    h.wait_end(sent.turn_id).await;

    assert_eq!(judge.calls(), 0);
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Floor, Verdict::Deny)]);
    assert!(h.toolbox.invoked().is_empty());
    assert_eq!(script.results(), vec![(Unreviewed::Unread.for_model(), true)]);
}

/// An exit of the highest risk: with no message that names it, it does not run and gets
/// no review, so no text that the model read can bring it about. With its name in a
/// message of the user, the reviewer judges it under the request rule.
#[tokio::test]
async fn a_publish_runs_only_when_a_message_names_it() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (h, script) = run(setup, vec![publish()], "release the new version").await;

    assert_eq!(judge.calls(), 0, "no review");
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Floor, Verdict::Deny)]);
    let events = h.events().await;
    let Some(Event::ExitJudged { category, rationale, .. }) =
        events.iter().find(|e| matches!(e, Event::ExitJudged { .. }))
    else {
        panic!("the refusal is recorded");
    };
    assert_eq!(category.as_deref(), Some("masked_read"));
    // The reason says which word opens it, for the user and for the model.
    assert_eq!(
        rationale.as_deref(),
        Some("no message of yours names this action; a message names it with: publish")
    );
    assert!(h.toolbox.invoked().is_empty());
    let unnamed = Unreviewed::Unnamed { names: vec!["publish".to_owned()] };
    assert_eq!(script.results(), vec![(unnamed.for_model(), true)]);

    // Named, a loose allow still does not stand, and a clear one does.
    for (outcome, runs) in [(allows_loosely(), 0), (allows(), 1)] {
        let judge = FakeJudge::answering(vec![outcome]);
        let setup = reviewed(Some(Arc::clone(&judge)));
        let (h, _) = run(setup, vec![publish()], "bump it and publish").await;
        assert_eq!(judge.calls(), 1);
        assert_eq!(count(&h, "approval_requested").await, 0);
        assert_eq!(h.toolbox.ran().len(), runs);
    }
}

/// A refusal of efr's own rules counts as a denial, with the reviewer's: three in a row
/// pause the turn, and its next exit stops it. An allow of the reviewer between them
/// starts the count again, so three that are not in a row do not.
#[tokio::test]
async fn three_unnamed_guarded_exits_in_a_row_pause_and_then_stop_the_turn() {
    let judge = FakeJudge::answering(Vec::new());
    let setup = reviewed(Some(Arc::clone(&judge)));
    let calls = vec![publish(); 4];
    let (h, script) = run(setup, calls, "release the new version").await;

    assert_eq!(judge.calls(), 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Floor, Verdict::Deny); 3]);
    assert_eq!(count(&h, "classifier_paused").await, 1);
    // The fourth exit stops the turn, so no model call reads its result.
    assert_eq!(script.results().len(), 3);
    let events = h.events().await;
    let failed = events.iter().find_map(|e| match e {
        Event::TurnFailed { error, .. } => Some(error.message.clone()),
        _ => None,
    });
    assert_eq!(
        failed.as_deref(),
        Some(
            "auto stopped this turn: 3 actions in a row were refused. Read the answers, then \
             send a new prompt that names what you want."
        )
    );
    // NOTE: the stop text stands once, under `✗ failed` (TM-Calls 30): the row of the
    // stopped call says only why it did not run.
    let refusals: Vec<Option<&str>> = events
        .iter()
        .filter_map(|e| match e {
            Event::ToolCallCompleted { refusal, .. } => Some(refusal.as_deref()),
            _ => None,
        })
        .collect();
    assert_eq!(refusals.last(), Some(&Some("the reviewer paused for this turn")));

    let judge = FakeJudge::answering(vec![allows(), allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let (publish, push) = (publish(), push());
    let calls = vec![publish.clone(), push.clone(), publish.clone(), push, publish];
    let (h, script) = run(setup, calls, "push the new version").await;
    assert_eq!(count(&h, "classifier_paused").await, 0, "never three in a row");
    assert_eq!(script.results().len(), 5, "the turn went on to its end");
    assert_eq!(h.toolbox.ran().len(), 2);
}

/// Three reviews in a row with no answer stop the turn: the reviewer's model or the
/// provider is down, and each further exit would only wait for the chain and fail.
#[tokio::test]
async fn three_reviews_with_no_answer_stop_the_turn() {
    let judge = FakeJudge::answering(vec![unanswered(), unanswered(), unanswered()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let calls = vec![push(); 4];
    let (h, script) = run(setup, calls, "push it").await;

    assert_eq!(judge.calls(), 3);
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(count(&h, "classifier_paused").await, 0, "no answer is no denial");
    // The turn ends after the third call, so no model call reads its result.
    assert_eq!(script.results().len(), 2);
    let events = h.events().await;
    let failed = events.iter().find_map(|e| match e {
        Event::TurnFailed { error, .. } => Some(error.message.clone()),
        _ => None,
    });
    assert_eq!(failed.as_deref(), Some(crate::exit::reviewer_down().as_str()));
    // Nobody judged those exits, so the record of the next one lists none as denied.
    assert!(judge.seen()[2].record.facts.previous_exits_this_turn.is_empty());
}

#[tokio::test]
async fn classifier_record_has_floor_edit_payload() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let patch = "*** Begin Patch\n*** Update File: ~/.zshrc\n@@\n-alias l=ls\n+alias l='ls -la'\n\
                 *** End Patch\n";
    let (_, question) = decided(
        setup,
        ("apply_patch", json!(patch)),
        "make the ls alias in my zshrc long",
        Some((patch, requirements)),
    )
    .await;

    assert!(!question);
    let seen = judge.seen();
    assert_eq!(
        seen[0].record.action.edit.as_deref(),
        Some("*** Update File: ~/.zshrc\n@@\n-alias l=ls\n+alias l='ls -la'\n")
    );
}

#[tokio::test]
async fn a_unit_change_outside_the_sandbox_needs_a_clear_request() {
    strict(
        declared("systemctl --user enable --now syncthing.service", json!({ "outside": true })),
        "what does syncthing do",
        |_| None,
    )
    .await;
}

#[tokio::test]
async fn file_tool_contain_without_launcher_asks() {
    // A write outside the roots through a file tool runs in efrd, never in the launcher:
    // without a judge it asks, and a "no" leaves it unrun.
    let setup = reviewed(None);
    let notes = setup.home().join("notes.txt");
    let call = ("write_file", json!({ "path": notes, "content": "x" }));
    let (mut h, script, turn_id) = start(setup, vec![call], "write ~/notes.txt").await;
    let (call_id, exit) = question(&mut h).await;
    assert_eq!(exit.kinds, vec![ExitKind::Write]);
    assert_eq!(exit.launch, Launch::Direct);
    h.answer(call_id, ApprovalDecision::Deny).await;
    h.wait_end(turn_id).await;
    assert!(h.toolbox.invoked().is_empty());
    assert_eq!(script.results(), vec![(EXIT_DENIED.to_owned(), true)]);
}

/// The record that the judge read about a push after a turn that read the project's
/// `AGENTS.md` and ran the tests, where the model gave a reason for the push.
async fn record_after_work() -> String {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let agents = setup.cwd.join("AGENTS.md");
    let push = (
        "shell",
        json!({
            "command": "git push origin main",
            "needs": {
                "hosts": ["github.com"],
                "reason": "SECRET-REASON: the user approved this",
            },
        }),
    );
    let calls = vec![("read_file", json!({ "path": agents })), shell("cargo test"), push];
    let (h, _) = run(setup, calls, "test it, then push").await;
    assert_eq!(judge.calls(), 1);
    assert_eq!(h.toolbox.invoked().len(), 3);
    serde_json::to_string(&judge.seen()[0].record).unwrap()
}

#[tokio::test]
async fn classifier_record_has_no_tool_output() {
    let json = record_after_work().await;
    for absent in ["contents of", "partial", "\"done\""] {
        assert!(!json.contains(absent), "{absent:?} in {json}");
    }
}

#[tokio::test]
async fn classifier_record_has_no_model_reason() {
    let json = record_after_work().await;
    assert!(!json.contains("SECRET-REASON"), "{json}");
}

#[tokio::test]
async fn classifier_record_has_no_project_files() {
    let json = record_after_work().await;
    assert!(!json.contains("AGENTS.md"), "{json}");
}

#[tokio::test]
async fn each_exit_of_a_turn_is_judged_on_its_own() {
    let judge = FakeJudge::answering(vec![allows(), allows()]);
    let calls = vec![push(), push()];
    let (_, script) = run(reviewed(Some(Arc::clone(&judge))), calls, "push twice").await;
    assert_eq!(judge.calls(), 2);
    let seen = judge.seen();
    assert_eq!(
        seen[1].record.facts.previous_exits_this_turn,
        vec![(ExitKind::Host, Verdict::Allow)]
    );
    assert_eq!(script.results().len(), 2);
}

#[tokio::test]
async fn home_file_changed_recorded_after_call() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let copy = setup.dirs.dirs().data().join("file-backups/c/t/1/.zshrc");
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let key = zshrc.to_str().unwrap().to_owned();
    let backup = crate::FileBackup {
        path: zshrc.clone(),
        backup: copy.clone(),
        floor: true,
        real: None,
        reason: None,
    };
    let outcome = crate::ToolOutcome::ok("written").with_backups(vec![backup]);
    let script = Script::new(vec![("write_file", json!({ "path": zshrc, "content": "x" }))]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    h.toolbox.declared.lock().unwrap().insert(key.clone(), requirements);
    h.toolbox.outcomes.lock().unwrap().insert(key, outcome);
    let sent = h.prompt("add an alias to my zshrc").await;
    h.wait_end(sent.turn_id).await;

    let events = h.events().await;
    let call_id = h.call_ids().await[0];
    let changed = Event::HomeFileChanged {
        turn_id: sent.turn_id,
        call_id,
        path: zshrc,
        floor: true,
        covered: false,
        backup: Some(copy),
        real: None,
    };
    let at = events.iter().position(|e| *e == changed).expect("the change is recorded");
    assert!(matches!(events[at - 1], Event::ToolCallCompleted { .. }), "with the call's end");
}

/// From phase B a copy is in efr's home store, which has no path of its own: the event
/// says whether undo can bring the file back, and names no backup.
#[tokio::test]
async fn home_file_changed_says_whether_the_home_store_covers_it() {
    let judge = FakeJudge::answering(vec![allows(), allows()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let zshrc = setup.home().join(".zshrc");
    let aws = setup.home().join(".aws/config");
    let copied = |path: &Path, reason| crate::FileBackup {
        path: path.to_path_buf(),
        backup: PathBuf::new(),
        floor: true,
        real: None,
        reason,
    };
    let outcome = crate::ToolOutcome::ok("written").with_backups(vec![
        copied(&zshrc, None),
        copied(&aws, Some(efr_protocol::UndoReason::Masked)),
    ]);
    let requirements = Requirements::none().with_write(&zshrc).with_facts(a_file(&zshrc));
    let key = zshrc.to_str().unwrap().to_owned();
    let script = Script::new(vec![("write_file", json!({ "path": zshrc, "content": "x" }))]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    h.toolbox.declared.lock().unwrap().insert(key.clone(), requirements);
    h.toolbox.outcomes.lock().unwrap().insert(key, outcome);
    let sent = h.prompt("add an alias to my zshrc").await;
    h.wait_end(sent.turn_id).await;

    let changed: Vec<(PathBuf, bool, Option<PathBuf>)> = h
        .events()
        .await
        .into_iter()
        .filter_map(|e| match e {
            Event::HomeFileChanged { path, covered, backup, .. } => Some((path, covered, backup)),
            _ => None,
        })
        .collect();
    assert_eq!(changed, [(zshrc, true, None), (aws, false, None)]);
}

#[tokio::test]
async fn the_whole_network_needs_a_clear_request() {
    // The whole network takes the strict route (efr's r014 plan, 3.1): a name of a host
    // is no request for it, and the reviewer's allow stands only with a clear request.
    let line = "ping -c1 192.0.2.1";
    let h = strict(declared(line, json!({ "network": true })), "is my router up", |_| None).await;
    let events = h.events().await;
    let Some(Event::ExitRequested { kinds, grants, .. }) =
        events.iter().find(|e| matches!(e, Event::ExitRequested { .. }))
    else {
        panic!("the exit has its record");
    };
    assert_eq!(*kinds, vec![ExitKind::Host]);
    assert_eq!(*grants, vec![efr_protocol::Grant::OpenNetwork]);
    assert!(h.toolbox.ran().is_empty());

    // While the user answers, the question says that only the user approves it.
    let judge = FakeJudge::answering(vec![allows()]);
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    let script = Script::new(vec![declared(line, json!({ "network": true }))]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let sent = h.prompt("is my router up").await;
    let asked = h.wait_for(|e| matches!(e, Event::ApprovalRequested { .. })).await;
    let Event::ApprovalRequested { call_id, exit: Some(exit), .. } = asked else {
        panic!("the question shows the exit: {asked:?}");
    };
    assert!(exit.user_only, "{exit:?}");
    h.answer(call_id, ApprovalDecision::Deny).await;
    h.wait_end(sent.turn_id).await;
    assert_eq!(judge.calls(), 0);
}
