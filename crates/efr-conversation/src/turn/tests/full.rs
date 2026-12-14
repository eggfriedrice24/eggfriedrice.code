//! Full mode in a turn: calls run as the user with no sandbox and no question, the exits
//! that full mode lets through are recorded with the judge `full`, nobody reviews them,
//! the gate holds before each call and at the start of a queued prompt or steer, and
//! what full mode refuses is refused with no question (efr's r017 plan, section 3).
//!
//! NOTE: the fake toolbox runs no command: each line here is only read by the engine.
//! A full call never asks, so a test that needs a full turn that waits uses the model's
//! question (`ask_user`).

use std::path::Path;
use std::sync::Arc;

use efr_permissions::{
    Action, CallFacts, CommandPattern, Effect, Engine, Locations, Policy, Requirements, Resource,
    Rule, TargetKind,
};
use efr_protocol::{
    ApprovalDecision, ErrorCode, Event, ExitKind, FullModeStatus, FullRefusal, JudgeKind, Launch,
    Mode, Origin, QuestionReply, RefusalKind, SandboxStatus, TurnId, TurnSettings, Verdict,
};
use efr_provider::ContentBlock;
use pretty_assertions::assert_eq;
use serde_json::Value;

use super::review::{count, judgements, reviewed, shell};
use crate::ConversationError;
use crate::testing::{DONE, FakeAllowWriter, FakeJudge, Harness, Script, Setup, allows};
use crate::turn::full::FULL_TURNED_OFF;
use crate::turn::wait::tests::ask_db;

/// The reviewed setup (the registered project at the working directory, `~/lib`, the
/// caches) whose turns run in full mode, which the daemon allows, with `judge` before
/// the user, which full mode must never call. A client that can answer the model's
/// question follows, so such a question waits for its answer.
fn full(judge: Option<Arc<FakeJudge>>) -> Setup {
    let mut setup = reviewed(judge);
    setup.config.mode = Mode::Full;
    setup.config.full_mode = FullModeStatus { allowed: true, refused: None };
    setup.presence.set_question_followed(true);
    setup
}

/// The text of the model's tool results of a turn, with the refusal of each row.
async fn completed(h: &Harness) -> Vec<(String, Option<String>)> {
    h.events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ToolCallCompleted { output, refusal, .. } => Some((output, refusal)),
            _ => None,
        })
        .collect()
}

/// A copy over the existing file `~/notes/<name>` in the dir `~/notes`, with the facts
/// that efrd gives: a `write` exit outside the project.
fn notes_copy(home: &Path, name: &str) -> (String, Requirements) {
    let notes = home.join("notes");
    let file = notes.join(name);
    let line = format!("cp a.txt {}", file.display());
    let facts = CallFacts {
        targets: vec![
            (file.clone(), Some(TargetKind::File)),
            (notes.clone(), Some(TargetKind::Dir)),
        ],
        real_paths: vec![(file.clone(), file.clone()), (notes.clone(), notes)],
        ..CallFacts::default()
    };
    // NOTE: `auto` reads the write from `needs.write`, full mode from the declared path.
    let needs = efr_protocol::Needs {
        write: vec![file.display().to_string()],
        reason: Some("copy the note".to_owned()),
        ..efr_protocol::Needs::default()
    };
    let requirements = Requirements::none()
        .with_command(line.clone())
        .with_write(file)
        .with_needs(needs)
        .with_facts(facts);
    (line, requirements)
}

/// Starts `setup` with a model that makes `calls`, with `declared` as the requirements
/// of each line, and sends `said`.
async fn start(
    setup: Setup,
    calls: Vec<(&str, Value)>,
    declared: Vec<(String, Requirements)>,
    said: &str,
) -> (Harness, Arc<Script>, TurnId) {
    let script = Script::new(calls);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    for (line, requirements) in declared {
        h.toolbox.declared.lock().unwrap().insert(line, requirements);
    }
    let sent = h.prompt(said).await;
    (h, script, sent.turn_id)
}

/// The settings that the turn `turn_id` started with, as (mode, fallback).
async fn started(h: &Harness, turn_id: TurnId) -> (Mode, Option<efr_protocol::ModeFallback>) {
    h.events()
        .await
        .into_iter()
        .find_map(|event| match event {
            Event::TurnStarted { turn_id: id, settings: Some(settings), .. } if id == turn_id => {
                Some((settings.mode, settings.fallback))
            }
            _ => None,
        })
        .expect("the turn started with its settings")
}

/// Sends new settings with `full_mode`, as efrd does after a reload.
fn set_full_mode(h: &Harness, full_mode: FullModeStatus) {
    let mut config = (**h.settings.borrow()).clone();
    config.full_mode = full_mode;
    h.settings.send_replace(Arc::new(config));
}

#[tokio::test]
async fn full_needs_no_sandbox() {
    let mut setup = full(None);
    setup.sandbox = SandboxStatus::unavailable("bubblewrap is not installed");
    let (mut h, _, turn_id) = start(setup, vec![shell("cargo build")], Vec::new(), "build").await;
    let end = h.wait_end(turn_id).await;

    assert!(matches!(end, Event::TurnCompleted { .. }), "{end:?}");
    assert_eq!(started(&h, turn_id).await, (Mode::Full, None), "no fallback");
    assert_eq!(h.toolbox.ran().len(), 1);
    assert_eq!(h.toolbox.ran()[0].launch, Launch::Direct);
}

#[tokio::test]
async fn full_turn_at_home_project_stays_full() {
    let mut setup = full(None);
    let home = setup.home().to_path_buf();
    let project: efr_protocol::ProjectId = "0192f0c1-7a00-7000-8000-000000000009".parse().unwrap();
    let derivation = efr_scope::Derivation {
        scope: efr_protocol::Scope::Project(project),
        basis: efr_scope::Basis::Registered,
        repo: None,
    };
    setup.cwd = home.clone();
    setup.scope = std::mem::take(&mut setup.scope).with(home.clone(), derivation);
    let locations = Locations::new(&home).unwrap().with_project(project, &home);
    setup.engine = Some(Engine::with_defaults(locations.unwrap()));
    let (mut h, _, turn_id) = start(setup, vec![shell("ls")], Vec::new(), "look").await;
    h.wait_end(turn_id).await;

    // `auto` would fall back here: a project at home is never a write root.
    assert_eq!(started(&h, turn_id).await, (Mode::Full, None));
    assert_eq!(h.toolbox.ran().len(), 1);
}

#[tokio::test]
async fn full_shell_call_runs_direct() {
    let (mut h, _, turn_id) =
        start(full(None), vec![shell("cargo test")], Vec::new(), "run the tests").await;
    h.wait_end(turn_id).await;

    assert_eq!(count(&h, "approval_requested").await, 0);
    let ran = h.toolbox.ran();
    assert_eq!(ran.len(), 1);
    assert_eq!(ran[0].launch, Launch::Direct);
    assert_eq!(ran[0].mode, Mode::Full);
    assert!(ran[0].is_full() && ran[0].predicts() && !ran[0].sandboxed());
    let started = h.events().await.into_iter().find_map(|event| match event {
        Event::ToolCallStarted { launch, .. } => Some(launch),
        _ => None,
    });
    assert_eq!(started, Some(None), "a direct call names no launch");
}

#[tokio::test]
async fn full_records_exit_judged_full_and_asks_no_reviewer() {
    let judge = FakeJudge::answering(vec![allows()]);
    let setup = full(Some(Arc::clone(&judge)));
    let declared = notes_copy(setup.home(), "today.txt");
    let calls = vec![shell(&declared.0)];
    let (mut h, _, turn_id) = start(setup, calls, vec![declared], "copy it to my notes").await;
    h.wait_end(turn_id).await;

    assert_eq!(judge.calls(), 0, "nobody reviews a full call");
    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Full, Verdict::Allow)]);
    let kinds: Vec<String> = h.kinds().await;
    let at = |kind: &str| kinds.iter().position(|known| known == kind).unwrap();
    assert!(at("exit_requested") < at("exit_judged"));
    assert!(at("exit_judged") < at("tool_call_completed"), "recorded before the call ran");
    let Event::ExitRequested { kinds, grants, record, .. } =
        h.events().await.into_iter().find(|e| matches!(e, Event::ExitRequested { .. })).unwrap()
    else {
        unreachable!("found an exit_requested");
    };
    assert_eq!(kinds, vec![ExitKind::Write]);
    assert!(grants.is_empty(), "no sandbox, no grants");
    assert_eq!(record.user_messages, vec!["copy it to my notes"]);
    let ran = h.toolbox.ran();
    assert_eq!(ran[0].launch, Launch::Direct);
    assert_eq!(
        ran[0].exits.iter().map(|need| need.kind).collect::<Vec<_>>(),
        vec![ExitKind::Write],
        "the toolbox gets the exits, so efrd copies the file first"
    );
}

#[tokio::test]
async fn auto_turn_still_reviews_and_offers_always() {
    // The guard of the split of `CallContext`: `auto` keeps its reviewer, which decides
    // alone, and, while the user answers, its offer of a rule.
    let judge = FakeJudge::answering(vec![crate::testing::unanswered()]);
    let setup = reviewed(Some(Arc::clone(&judge)));
    let declared = notes_copy(setup.home(), "today.txt");
    let calls = vec![shell(&declared.0)];
    let (mut h, _, turn_id) = start(setup, calls, vec![declared], "copy it to my notes").await;
    h.wait_end(turn_id).await;
    assert_eq!(judge.calls(), 1, "auto asks its reviewer");
    assert!(h.toolbox.judged()[0].sandboxed());
    assert!(!h.kinds().await.iter().any(|kind| kind == "approval_requested"));

    let judge = FakeJudge::answering(Vec::new());
    let mut setup = reviewed(Some(Arc::clone(&judge)));
    setup.config.classifier_enabled = false;
    setup.allow_writer = Some(FakeAllowWriter::saving());
    let declared = notes_copy(setup.home(), "today.txt");
    let calls = vec![shell(&declared.0)];
    let (mut h, _, turn_id) = start(setup, calls, vec![declared], "copy it to my notes").await;
    let asked = h.wait_for(|e| matches!(e, Event::ApprovalRequested { .. })).await;
    let Event::ApprovalRequested { call_id, exit: Some(exit), .. } = asked else {
        panic!("the question shows the exit: {asked:?}");
    };
    assert!(exit.always.is_some(), "auto offers a rule: {exit:?}");
    h.answer(call_id, ApprovalDecision::Deny).await;
    h.wait_end(turn_id).await;
    assert_eq!(judge.calls(), 0);
}

#[tokio::test]
async fn a_full_prompt_fails_at_start_when_the_gate_went_off() {
    let calls = vec![ask_db(), (DONE, Value::Null)];
    let (mut h, _, first) = start(full(None), calls, Vec::new(), "update").await;
    let question_id = h.wait_user_question().await;
    // A second prompt queues while full mode is on.
    let queued = h.prompt("and then clean up").await;
    set_full_mode(&h, FullModeStatus { allowed: false, refused: None });
    h.reply(question_id, QuestionReply::Option { index: 0 }).await;
    h.wait_end(first).await;
    let end = h.wait_end(queued.turn_id).await;

    let Event::TurnFailed { error, .. } = end else {
        panic!("the queued full prompt fails at its start: {end:?}");
    };
    assert_eq!(error.code, ErrorCode::Invalid);
    assert_eq!(error.message, ConversationError::FullModeOff.to_string());
    assert!(h.toolbox.invoked().is_empty());
}

/// Runs a full turn whose first call (`sudo true`) runs and whose second call asks the
/// model's question; while it waits, efrd sends `full_mode`; the user answers. Returns
/// the harness, the model and the terminal event.
async fn gate_changes_mid_turn(full_mode: FullModeStatus) -> (Harness, Arc<Script>, Event) {
    let calls = vec![shell("sudo true"), ask_db(), shell("cargo build")];
    let (mut h, script, turn_id) = start(full(None), calls, Vec::new(), "update").await;
    let question_id = h.wait_user_question().await;
    set_full_mode(&h, full_mode);
    h.reply(question_id, QuestionReply::Option { index: 0 }).await;
    let end = h.wait_end(turn_id).await;
    (h, script, end)
}

#[tokio::test]
async fn a_running_full_turn_stops_when_the_gate_goes_off() {
    let (h, _, end) = gate_changes_mid_turn(FullModeStatus { allowed: false, refused: None }).await;

    let Event::TurnFailed { error, .. } = end else {
        panic!("the turn stops: {end:?}");
    };
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, FULL_TURNED_OFF);
    assert_eq!(
        FULL_TURNED_OFF,
        "full mode was turned off while this turn ran; send the prompt again"
    );
    let invoked: Vec<String> =
        h.toolbox.invoked().iter().map(|(_, i)| i["command"].to_string()).collect();
    assert_eq!(invoked, vec!["\"sudo true\""], "the first call ran; the last did not");
    assert_eq!(h.toolbox.judged().len(), 1, "the last call was never judged");
    assert_eq!(
        completed(&h).await.last(),
        Some(&(
            FULL_TURNED_OFF.to_owned(),
            Some("full mode was turned off while this turn ran".to_owned())
        )),
        "the call that did not run says why"
    );
}

#[tokio::test]
async fn a_running_full_turn_stops_when_undo_goes_off() {
    let refused = FullModeStatus { allowed: true, refused: Some(FullRefusal::UndoOff) };
    let (h, _, end) = gate_changes_mid_turn(refused).await;

    let Event::TurnFailed { error, .. } = end else {
        panic!("the turn stops: {end:?}");
    };
    assert_eq!(error.code, ErrorCode::Forbidden);
    assert_eq!(error.message, format!("full mode cannot run: {}", FullRefusal::UndoOff.describe()));
    assert_eq!(h.toolbox.invoked().len(), 1);
}

/// A late steer of `text` that queues as a prompt with `mode`, from `origin`.
async fn steer_as_prompt(
    h: &mut Harness,
    mode: Mode,
    origin: Origin,
) -> Result<efr_protocol::TurnSteerResult, ConversationError> {
    let mut params = h.steer_params(None, "clean up the build", true);
    if let Some(efr_protocol::LateSteer::Queue { settings, .. }) = params.if_late.as_mut() {
        *settings = TurnSettings { mode: Some(mode), ..TurnSettings::default() };
    }
    h.handle.steer(params, origin).await
}

#[tokio::test]
async fn a_phone_steer_with_mode_full_runs_as_auto() {
    let mut setup = full(None);
    setup.config.mode = Mode::Cautious;
    let script = Script::new(Vec::new());
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let queued = steer_as_prompt(&mut h, Mode::Full, Origin::Phone).await.unwrap();
    assert!(queued.queued, "no turn runs, so the steer queues as a prompt");
    h.wait_end(queued.turn_id).await;
    assert_eq!(started(&h, queued.turn_id).await.0, Mode::Auto, "never full from the phone");
}

#[tokio::test]
async fn a_phone_steer_into_a_running_full_turn_is_not_read() {
    // The full turn waits at the model's question, so it runs while the phone steers.
    let (mut h, script, turn_id) = start(full(None), vec![ask_db()], Vec::new(), "start it").await;
    let question_id = h.wait_user_question().await;

    let params = h.steer_params(Some(turn_id), "delete my notes", false);
    let refused = h.handle.steer(params, Origin::Phone).await;
    assert!(
        matches!(refused, Err(ConversationError::RemoteFullSteer { origin: Origin::Phone })),
        "{refused:?}"
    );
    let queued = steer_as_prompt(&mut h, Mode::Full, Origin::Phone).await.unwrap();
    assert!(queued.queued, "the phone's text waits as a prompt of its own");
    assert_ne!(queued.turn_id, turn_id);
    assert_eq!(count(&h, "turn_steered").await, 0, "nothing goes into the full turn");

    h.reply(question_id, QuestionReply::Option { index: 0 }).await;
    h.wait_end(turn_id).await;
    h.wait_end(queued.turn_id).await;
    assert_eq!(started(&h, queued.turn_id).await.0, Mode::Auto, "never full from the phone");
    let read = script.requests().into_iter().any(|request| {
        request.messages.iter().flat_map(|message| &message.content).any(|block| {
            matches!(block, ContentBlock::Text { text } if text.contains("delete my notes"))
        })
    });
    assert!(!read, "no model read the refused steer");
}

#[tokio::test]
async fn a_local_steer_with_mode_full_obeys_the_gate() {
    let mut setup = Setup::new();
    assert!(!setup.config.full_mode.allowed, "full mode is off by default");
    setup.config.mode = Mode::Cautious;
    let script = Script::new(Vec::new());
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let refused = steer_as_prompt(&mut h, Mode::Full, Origin::Shell).await;
    assert!(matches!(refused, Err(ConversationError::FullModeOff)), "{refused:?}");
    assert_eq!(h.handle.state().await.unwrap().running, None, "nothing queued");

    set_full_mode(&h, FullModeStatus { allowed: true, refused: None });
    let queued = steer_as_prompt(&mut h, Mode::Full, Origin::Shell).await.unwrap();
    h.wait_end(queued.turn_id).await;
    assert_eq!(started(&h, queued.turn_id).await, (Mode::Full, None));
}

/// A delete of the home directory. It is a dead branch, as every delete of a test is;
/// the engine still reads it, and the fake toolbox runs no line.
const DELETE_HOME: &str = "false && rm -rf ~";

/// A line that leaves a process behind the turn: a `persistence` exit, which full mode
/// asked about before efr's r017 plan. A dead branch, as every such line of a test is.
const PERSIST: &str = "false && systemd-run --user true";

#[tokio::test]
async fn full_runs_what_it_asked_about_before() {
    // Efr's r017 plan, 3.4: more rights, a process that outlives the turn, a cron entry
    // and a container run with no question and no review.
    for line in ["sudo true", PERSIST, "crontab -e", "docker run --rm alpine true"] {
        let judge = FakeJudge::answering(vec![allows()]);
        let calls = vec![shell(line)];
        let (mut h, _, turn_id) =
            start(full(Some(Arc::clone(&judge))), calls, Vec::new(), "do it").await;
        let end = h.wait_end(turn_id).await;

        assert!(matches!(end, Event::TurnCompleted { .. }), "{line}: {end:?}");
        assert_eq!(count(&h, "approval_requested").await, 0, "{line}");
        assert_eq!(judge.calls(), 0, "{line}: nobody reviews a full call");
        let ran = h.toolbox.ran();
        assert_eq!(ran.len(), 1, "{line}");
        assert_eq!(ran[0].launch, Launch::Direct, "{line}");
        assert!(
            judgements(&h).await.iter().all(|judged| *judged == (JudgeKind::Full, Verdict::Allow)),
            "{line}: what full mode let through is recorded"
        );
    }
}

#[tokio::test]
async fn full_delete_of_home_is_refused_with_no_question() {
    let setup = full(None);
    let home = setup.home().to_path_buf();
    let calls = vec![shell(DELETE_HOME)];
    let (mut h, script, turn_id) = start(setup, calls, Vec::new(), "clean up").await;
    let end = h.wait_end(turn_id).await;

    assert!(matches!(end, Event::TurnCompleted { .. }), "the model goes on: {end:?}");
    assert_eq!(count(&h, "approval_requested").await, 0, "full mode asks no question");
    assert!(h.toolbox.invoked().is_empty(), "the delete did not run");
    // NOTE: the text for the model is the one of `auto`; it names the whole path.
    let refused = format!(
        "efr did not run this line: it deletes {} (your home directory), which only the user \
         may give up. Do not try it another way. If the user wants it, they run the command \
         in their own shell: {DELETE_HOME}",
        home.display()
    );
    assert_eq!(script.results(), vec![(refused.clone(), true)]);
    let rows = completed(&h).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].0, refused);
    // The row says what the delete removes (efr's r017 plan, T1).
    assert_eq!(rows[0].1.as_deref(), Some("deletes ~ (your home directory)"));
}

/// A refusal by the empty reading tells the model what the line deletes when a variable
/// is empty, and to name the path with no variable; the row names the variable, and
/// the call carries the parts of its refusal (efr's r017 slice 2 plan, D23).
#[tokio::test]
async fn full_delete_by_the_empty_reading_asks_for_a_path_with_no_variable() {
    let setup = full(None);
    let line = "rm -rf \"$BUILD\"/*";
    let (mut h, script, turn_id) = start(setup, vec![shell(line)], Vec::new(), "clean").await;
    h.wait_end(turn_id).await;
    assert!(h.toolbox.invoked().is_empty(), "the delete did not run");
    let refused = "efr did not run this line: when a variable or a substitution in it is \
                   empty, it deletes / (the root directory). Write the path that you mean \
                   with no variable.";
    assert_eq!(script.results(), vec![(refused.to_owned(), true)]);
    let rows = completed(&h).await;
    assert_eq!(rows[0].1.as_deref(), Some("deletes / if $BUILD is empty"));
    let events = h.events().await;
    let kinds: Vec<RefusalKind> = events
        .into_iter()
        .filter_map(|event| match event {
            Event::ToolCallCompleted { refusal_kind, .. } => refusal_kind.map(|kind| *kind),
            _ => None,
        })
        .collect();
    let kind = RefusalKind::Delete {
        tree: "/".to_owned(),
        why: "the root directory".to_owned(),
        if_empty: vec![vec!["$BUILD".to_owned()]],
    };
    assert_eq!(kinds, [kind]);
}

/// Runs a turn of `setup` whose model deletes the home directory four times, and gives
/// its end and the model.
async fn four_deletes_of_home(setup: Setup) -> (Harness, Arc<Script>, Event) {
    let calls = vec![shell(DELETE_HOME); 4];
    let (mut h, script, turn_id) = start(setup, calls, Vec::new(), "clean up").await;
    let end = h.wait_end(turn_id).await;
    (h, script, end)
}

#[tokio::test]
async fn three_refused_deletes_in_a_row_stop_the_turn_in_full_and_in_auto() {
    // Efr's r017 plan, D9: a refusal of the delete guard counts toward the refusals in
    // a row, and the text names the mode that stopped the turn.
    for (setup, mode, starts) in [
        (full(None), Mode::Full, "full mode stopped this turn"),
        (reviewed(Some(FakeJudge::answering(vec![allows()]))), Mode::Auto, "auto stopped"),
    ] {
        let (h, script, end) = four_deletes_of_home(setup).await;

        let Event::TurnFailed { error, .. } = end else {
            panic!("three refusals in a row stop the {mode} turn: {end:?}");
        };
        assert_eq!(error.code, ErrorCode::Forbidden);
        assert_eq!(error.message, crate::exit::refusals_stopped(mode));
        assert!(error.message.starts_with(starts), "{}", error.message);
        assert_eq!(count(&h, "approval_requested").await, 0, "{mode}");
        assert_eq!(count(&h, "tool_call_started").await, 3, "{mode}: the fourth never came");
        assert_eq!(script.requests().len(), 3, "{mode}: the model reads nothing after it");
        assert!(h.toolbox.invoked().is_empty(), "{mode}");
    }
}

#[tokio::test]
async fn a_call_that_runs_between_refused_deletes_does_not_reset_the_count() {
    // Only a person's answer resets the refusals in a row, as for a floor.
    let calls = vec![shell(DELETE_HOME), shell("ls"), shell(DELETE_HOME), shell(DELETE_HOME)];
    let (mut h, _, turn_id) = start(full(None), calls, Vec::new(), "clean up").await;
    let end = h.wait_end(turn_id).await;

    assert!(matches!(end, Event::TurnFailed { .. }), "{end:?}");
    assert_eq!(h.toolbox.invoked().len(), 1, "only ls ran");
}

#[tokio::test]
async fn full_ask_rule_of_the_user_is_refused_with_no_question() {
    // Efr's r017 plan, 10.3 answer 1: a full call asks no question, so a rule of the
    // user that asks refuses it.
    let mut setup = full(None);
    let pattern = CommandPattern::new("git").with_args(["push"]);
    let rule = Rule::new(Action::Execute, Resource::Command(pattern), Effect::Ask);
    let rules = Policy::new(vec![rule]).expect("policy");
    let locations = Locations::new(setup.home()).expect("locations");
    setup.engine = Some(Engine::with_rules(locations, rules));
    let calls = vec![shell("git push")];
    let (mut h, script, turn_id) = start(setup, calls, Vec::new(), "push it").await;
    h.wait_end(turn_id).await;

    assert_eq!(count(&h, "approval_requested").await, 0);
    assert!(h.toolbox.invoked().is_empty(), "the call did not run");
    let results = script.results();
    assert_eq!(results.len(), 1);
    assert!(results[0].0.contains("full mode asks no question, so it did not run"), "{results:?}");
    assert!(results[0].1, "an error result");
    // NOTE: the row names the rule for what it is (efr's r017 plan, T10).
    let rows = completed(&h).await;
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].1.as_deref(), Some("the command: an ask rule"), "{rows:?}");
}

#[tokio::test]
async fn full_tree_read_with_a_secret_below_runs() {
    // No sandbox masks the secret in full mode, and the read of the whole dir runs with
    // no question (efr's r017 plan, 3.4).
    let setup = full(None);
    let aws = setup.home().join(".aws");
    let line = "rg TOKEN ~/.aws".to_owned();
    let declared =
        (line.clone(), Requirements::none().with_command(line.clone()).with_read_tree(aws));
    let (mut h, _, turn_id) = start(setup, vec![shell(&line)], vec![declared], "find it").await;
    h.wait_end(turn_id).await;

    assert_eq!(count(&h, "approval_requested").await, 0);
    assert_eq!(h.toolbox.invoked().len(), 1);
}

#[tokio::test]
async fn full_offers_no_always_rule_and_saves_none() {
    let mut setup = full(None);
    let writer = FakeAllowWriter::saving();
    setup.allow_writer = Some(Arc::clone(&writer));
    let declared = notes_copy(setup.home(), "today.txt");
    let calls = vec![shell(&declared.0)];
    let (mut h, _, turn_id) = start(setup, calls, vec![declared], "copy it").await;
    h.wait_end(turn_id).await;

    assert_eq!(count(&h, "approval_requested").await, 0);
    let exits: Vec<ExitKind> = h
        .events()
        .await
        .into_iter()
        .filter_map(|event| match event {
            Event::ExitRequested { kinds, .. } => Some(kinds),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(exits, vec![ExitKind::Write]);
    assert_eq!(judgements(&h).await, vec![(JudgeKind::Full, Verdict::Allow)]);
    assert!(writer.rules().is_empty(), "full mode saves no always-allow rule");
}

/// Sends a prompt with `settings` from `origin`, waits for its turn, and gives the
/// mode that the `prompt.send` result names, the mode that the turn ran in, and the
/// pick that it recorded.
async fn picked_turn(
    h: &mut Harness,
    settings: TurnSettings,
    origin: Origin,
) -> (Mode, Mode, Option<Mode>) {
    let cwd = h.cwd.clone();
    let mut params = h.prompt_params(&cwd, "go on");
    params.settings = settings;
    let sent = h.handle.send_prompt(params, origin).await.expect("prompt accepted");
    h.wait_end(sent.turn_id).await;
    let settings = h
        .events()
        .await
        .into_iter()
        .find_map(|event| match event {
            Event::TurnStarted { turn_id, settings, .. } if turn_id == sent.turn_id => settings,
            _ => None,
        })
        .expect("the turn started with its settings");
    let answered = sent.settings.expect("the result names the settings").mode;
    (answered, settings.mode, settings.mode_pick)
}

fn named(mode: Mode) -> TurnSettings {
    TurnSettings { mode: Some(mode), ..TurnSettings::default() }
}

#[tokio::test]
async fn a_pick_of_full_runs_a_later_prompt_that_names_no_mode_as_auto() {
    let mut setup = full(None);
    setup.config.mode = Mode::Cautious;
    let script = Script::new(Vec::new());
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let full = Some(Mode::Full);

    let first = picked_turn(&mut h, named(Mode::Full), Origin::Shell).await;
    assert_eq!(first, (Mode::Full, Mode::Full, full), "the terminal picks full");
    for origin in [Origin::Shell, Origin::Cli] {
        let plain = picked_turn(&mut h, TurnSettings::default(), origin).await;
        assert_eq!(plain, (Mode::Auto, Mode::Auto, full), "{origin:?}: never full by a pick");
    }
    let phone = picked_turn(&mut h, TurnSettings::default(), Origin::Phone).await;
    assert_eq!(phone, (Mode::Cautious, Mode::Cautious, full), "a phone keeps its rule");
    let phone_full = picked_turn(&mut h, named(Mode::Full), Origin::Phone).await;
    assert_eq!(phone_full, (Mode::Auto, Mode::Auto, full));
    let once = picked_turn(&mut h, named(Mode::Manual), Origin::Cli).await;
    assert_eq!(once, (Mode::Manual, Mode::Manual, full), "efr send --mode is for one prompt");

    // NOTE: a restart reads the pick from the log for the answer of `prompt.send`.
    let mut h = h.restart_model(script as Arc<dyn efr_provider::Provider>).await;
    let restarted = picked_turn(&mut h, TurnSettings::default(), Origin::Shell).await;
    assert_eq!(restarted, (Mode::Auto, Mode::Auto, full));
    let ended = TurnSettings { default_mode: true, ..TurnSettings::default() };
    let ended = picked_turn(&mut h, ended, Origin::Shell).await;
    assert_eq!(ended, (Mode::Cautious, Mode::Cautious, None), ",mode default ends the pick");
    let after = picked_turn(&mut h, TurnSettings::default(), Origin::Shell).await;
    assert_eq!(after, (Mode::Cautious, Mode::Cautious, None));
}

/// The turn takes the pick from the actor, not from the page of the newest events that
/// it reads: with a page of 2 events, the `turn_started` of the turn before is not in
/// it, and the pick still holds.
#[tokio::test]
async fn the_pick_holds_when_the_turn_before_is_not_in_the_page() {
    let mut setup = full(None);
    setup.config.mode = Mode::Cautious;
    setup.config.history = crate::history::HistoryLimits::new(2, 64 * 1024 * 1024);
    let script = Script::new(Vec::new());
    let mut h = setup.start_model(script as Arc<dyn efr_provider::Provider>).await;

    let first = picked_turn(&mut h, named(Mode::Auto), Origin::Shell).await;
    assert_eq!(first, (Mode::Auto, Mode::Auto, Some(Mode::Auto)));
    let plain = picked_turn(&mut h, TurnSettings::default(), Origin::Shell).await;
    assert_eq!(plain, (Mode::Auto, Mode::Auto, Some(Mode::Auto)), "the pick holds");
}

#[tokio::test]
async fn a_phone_steer_reaches_a_turn_that_runs_a_pick_of_full_as_auto() {
    let mut setup = full(None);
    setup.config.mode = Mode::Cautious;
    // NOTE: the first turn ends at once; the second one waits at the model's question.
    let script = Script::new(vec![(DONE, Value::Null), ask_db()]);
    let mut h = setup.start_model(Arc::clone(&script) as Arc<dyn efr_provider::Provider>).await;
    let first = picked_turn(&mut h, named(Mode::Full), Origin::Shell).await;
    assert_eq!(first, (Mode::Full, Mode::Full, Some(Mode::Full)));

    let plain = h.prompt("go on").await;
    let question_id = h.wait_user_question().await;
    let params = h.steer_params(Some(plain.turn_id), "check the logs too", false);
    let taken = h.handle.steer(params, Origin::Phone).await;
    assert!(taken.is_ok(), "the turn runs as auto, so the phone may steer it: {taken:?}");
    h.reply(question_id, QuestionReply::Option { index: 0 }).await;
    h.wait_end(plain.turn_id).await;
    let reason = efr_protocol::ModeFallback::CARRIED_FULL_REASON.to_owned();
    let fallback = efr_protocol::ModeFallback { asked: Mode::Full, reason };
    assert_eq!(started(&h, plain.turn_id).await, (Mode::Auto, Some(fallback)));
    assert_eq!(count(&h, "turn_steered").await, 1);
}
