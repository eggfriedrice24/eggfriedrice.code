//! A delete or a move of a file: it asks in every mode but full, from every origin and
//! whatever the rules say, except in `auto` when `efr undo` can bring back each file
//! that it writes (phase B) or each lies below `$SCRATCH` (r017 D21), and its paths are
//! still judged as writes.

use std::path::{Path, PathBuf};

use efr_protocol::{ExitKind, Mode, Origin, Scope};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::{SCRATCH, app, input, locations};
use crate::exits::tool_fact_requests;
use crate::{
    Action, AutoSupport, CallFacts, Cause, ConversationPolicy, CoverAsk, Coverage, Decision,
    DecisionInput, Effect, Engine, Policy, Requirements, Resource, Rule, Subject, effective_mode,
};

/// A move of a file in the project `~/p/app`, as `apply_patch` declares it.
fn moved() -> Requirements {
    Requirements::none()
        .with_write("/home/u/p/app/src/old.rs")
        .with_write("/home/u/p/app/src/new.rs")
        .with_destructive()
}

pub(super) fn allow_everything() -> Policy {
    Policy::new(vec![Rule::new(Action::Any, Resource::Any, Effect::Allow)]).unwrap()
}

fn decide(
    engine: &Engine,
    requirements: Requirements,
    mode: Mode,
    origin: Origin,
    conversation: Policy,
) -> Decision {
    let input = DecisionInput {
        mode,
        conversation_policy: ConversationPolicy::new(SCRATCH).with_rules(conversation),
        ..input(requirements, Scope::Project(app()), origin)
    };
    engine.decide(&input)
}

#[rstest]
#[case::shell(Origin::Shell)]
#[case::cli(Origin::Cli)]
#[case::proxy(Origin::Proxy)]
#[case::phone(Origin::Phone)]
fn a_delete_or_a_move_asks_in_every_mode_but_full_also_when_every_rule_allows(
    #[case] origin: Origin,
) {
    let engines =
        [Engine::with_defaults(locations()), Engine::with_rules(locations(), allow_everything())];
    for engine in &engines {
        // NOTE: but full mode, which skips permissions (efr's r017 plan, 3.4, row 7):
        // it runs the move with no question (`full_apply_patch_delete_runs`).
        for mode in Mode::ALL {
            for conversation in [Policy::empty(), allow_everything()] {
                let decision = decide(engine, moved(), mode, origin, conversation);
                let (effect, cause) = if effective_mode(mode, origin) == Mode::Full {
                    (Effect::Allow, Cause::Full)
                } else {
                    (Effect::Ask, Cause::Destructive)
                };
                assert_eq!(decision.effect(), effect, "{mode} from {origin:?}");
                let reason = decision
                    .reasons()
                    .iter()
                    .find(|reason| reason.subject == Subject::Destructive)
                    .unwrap();
                assert_eq!(
                    (reason.effect, &reason.cause),
                    (effect, &cause),
                    "{mode} from {origin:?}"
                );
            }
        }
    }
}

#[test]
fn the_same_paths_without_the_flag_are_routine_in_the_turn_s_project() {
    let engine = Engine::with_defaults(locations());
    let routine = Requirements::none()
        .with_write("/home/u/p/app/src/old.rs")
        .with_write("/home/u/p/app/src/new.rs");
    for mode in [Mode::Cautious, Mode::Auto, Mode::Full] {
        let decision = decide(&engine, routine.clone(), mode, Origin::Shell, Policy::empty());
        assert_eq!(decision.effect(), Effect::Allow, "{mode}");
    }
}

#[test]
fn a_denied_path_stays_denied_for_a_delete() {
    let engine = Engine::with_defaults(locations());
    let key = Requirements::none().with_write("/home/u/.ssh/id_ed25519").with_destructive();
    for mode in Mode::ALL {
        let decision = decide(&engine, key.clone(), mode, Origin::Shell, Policy::empty());
        // NOTE: full mode has no floor (efr's r017 plan, D5).
        let effect = if mode == Mode::Full { Effect::Allow } else { Effect::Deny };
        assert_eq!(decision.effect(), effect, "{mode}");
    }
}

#[test]
fn the_reason_says_why_a_person_approves_it() {
    let engine = Engine::with_defaults(locations());
    let decision = decide(&engine, moved(), Mode::Cautious, Origin::Shell, Policy::empty());
    let deciding: Vec<String> = decision.deciding().map(ToString::to_string).collect();
    assert_eq!(
        deciding,
        ["delete or move files: ask, because the user approves each delete and move that efr \
          undo cannot bring back"]
    );
}

#[test]
fn a_delete_or_a_move_is_a_requirement() {
    assert!(!Requirements::none().with_destructive().is_empty());
}

/// The engine of `locations` on a machine with undo and the home store (phase B).
fn undo_engine() -> Engine {
    Engine::with_defaults(locations()).with_support(AutoSupport {
        undo: true,
        floor_backup: true,
        ..AutoSupport::default()
    })
}

/// `requirements` with the facts of a daemon that answers each ask of its file tool
/// request: the asks of `covered` paths with [`Coverage::Covered`], the rest with
/// [`Coverage::LeftOut`].
fn answered(requirements: Requirements, covered: &[&str]) -> Requirements {
    let request = tool_fact_requests(&requirements, &locations());
    let answers = request
        .covers
        .iter()
        .map(|ask| {
            let path = match ask {
                CoverAsk::Path(path) | CoverAsk::Home(path) => path.as_path(),
                _ => Path::new(""),
            };
            let answer = if covered.iter().any(|known| Path::new(known) == path) {
                Coverage::Covered
            } else {
                Coverage::LeftOut
            };
            (ask.clone(), answer)
        })
        .collect();
    requirements.with_facts(CallFacts { covered: answers, ..CallFacts::default() })
}

fn asks_destructive(decision: &Decision) -> bool {
    decision.reasons().iter().any(|reason| reason.cause == Cause::Destructive)
}

fn in_auto(engine: &Engine, requirements: Requirements) -> Decision {
    decide(engine, requirements, Mode::Auto, Origin::Shell, Policy::empty())
}

const OLD: &str = "/home/u/p/app/src/old.rs";
const NEW: &str = "/home/u/p/app/src/new.rs";

#[test]
fn apply_patch_delete_routine_when_covered_in_auto() {
    let engine = undo_engine();
    let deleted = Requirements::none().with_write(OLD).with_destructive();
    for requirements in [answered(deleted, &[OLD]), answered(moved(), &[OLD, NEW])] {
        let decision = in_auto(&engine, requirements.clone());
        assert!(!asks_destructive(&decision), "{requirements:?}");
        assert_eq!(decision.effect(), Effect::Allow, "{requirements:?}");
    }
    // Without undo on the machine, or with no facts, it asks.
    let engine = Engine::with_defaults(locations())
        .with_support(AutoSupport { floor_backup: true, ..AutoSupport::default() });
    assert!(asks_destructive(&in_auto(&engine, answered(moved(), &[OLD, NEW]))));
    assert!(asks_destructive(&in_auto(&undo_engine(), moved())));
}

#[test]
fn apply_patch_move_onto_existing_file_asks_coverage() {
    let engine = undo_engine();
    // The destination of the move is in the request, and an answer that does not cover
    // it keeps the question: the move would replace a file that undo cannot restore.
    let request = tool_fact_requests(&moved(), &locations());
    for path in [OLD, NEW] {
        assert!(request.covers.contains(&CoverAsk::Path(PathBuf::from(path))), "{path}");
    }
    assert!(asks_destructive(&in_auto(&engine, answered(moved(), &[OLD]))));
    // A move out of the project needs the home store's copy of the destination.
    let out = "/home/u/Documents/old.rs";
    let away = || Requirements::none().with_write(OLD).with_write(out).with_destructive();
    let request = tool_fact_requests(&away(), &locations());
    assert!(request.covers.contains(&CoverAsk::Home(PathBuf::from(out))));
    assert!(asks_destructive(&in_auto(&engine, answered(away(), &[OLD]))));
    let decision = in_auto(&engine, answered(away(), &[OLD, out]));
    assert!(!asks_destructive(&decision));
    // The write out of the project is still a `write` exit for the classifier.
    assert!(decision.exits().any(|need| need.kind == ExitKind::Write));
}

#[test]
fn apply_patch_delete_in_scratch_needs_no_cover_in_auto() {
    // Efr's r017 plan, D21: no snapshot takes `$SCRATCH`, the model's own dir, and a
    // delete or a move there needs no undo, with or without undo on the machine.
    let gone = format!("{SCRATCH}/plan.md");
    let kept = format!("{SCRATCH}/notes/plan.md");
    let in_scratch = || Requirements::none().with_write(&gone).with_write(&kept).with_destructive();
    let without_undo = Engine::with_defaults(locations())
        .with_support(AutoSupport { floor_backup: true, ..AutoSupport::default() });
    for engine in [undo_engine(), without_undo] {
        let decision = in_auto(&engine, in_scratch());
        assert!(!asks_destructive(&decision), "{decision:?}");
        assert_eq!(decision.effect(), Effect::Allow);
    }
    // A move from `$SCRATCH` into the project still needs the project's snapshot.
    let into = || Requirements::none().with_write(&gone).with_write(NEW).with_destructive();
    assert!(asks_destructive(&in_auto(&undo_engine(), into())));
    assert!(!asks_destructive(&in_auto(&undo_engine(), answered(into(), &[NEW]))));
    // `$SCRATCH` itself is no path below it.
    let whole = Requirements::none().with_write(SCRATCH).with_destructive();
    assert!(asks_destructive(&in_auto(&undo_engine(), whole)));
    // `cautious` and `manual` ask as for any delete.
    for mode in [Mode::Cautious, Mode::Manual] {
        let decision = decide(&undo_engine(), in_scratch(), mode, Origin::Shell, Policy::empty());
        assert!(asks_destructive(&decision), "{mode}");
    }
}

#[rstest]
#[case::cautious(Mode::Cautious)]
#[case::manual(Mode::Manual)]
fn apply_patch_delete_asks_in_cautious_and_manual(#[case] mode: Mode) {
    let requirements = answered(moved(), &[OLD, NEW]);
    let decision = decide(&undo_engine(), requirements, mode, Origin::Shell, Policy::empty());
    assert!(asks_destructive(&decision), "{mode}");
    assert_eq!(decision.effect(), Effect::Ask, "{mode}");
}

#[test]
fn apply_patch_delete_from_the_phone_is_judged_by_its_mode() {
    // A phone turn in `auto` is a local `auto` turn: undo covers the move. In `cautious`
    // coverage never lifts its question.
    let requirements = answered(moved(), &[OLD, NEW]);
    let engine = undo_engine();
    let phone = decide(&engine, requirements.clone(), Mode::Auto, Origin::Phone, Policy::empty());
    let local = decide(&engine, requirements.clone(), Mode::Auto, Origin::Shell, Policy::empty());
    assert_eq!(phone, local);
    assert!(!asks_destructive(&phone));
    let cautious = decide(&engine, requirements, Mode::Cautious, Origin::Phone, Policy::empty());
    assert!(asks_destructive(&cautious));
}

#[test]
fn full_apply_patch_delete_runs_when_covered() {
    // DF8: full mode runs a delete or a move that undo covers, as `auto` does.
    let engine = undo_engine();
    let deleted = Requirements::none().with_write(OLD).with_destructive();
    for requirements in [answered(deleted, &[OLD]), answered(moved(), &[OLD, NEW])] {
        let decision =
            decide(&engine, requirements.clone(), Mode::Full, Origin::Shell, Policy::empty());
        assert!(!asks_destructive(&decision), "{requirements:?}");
        assert_eq!(decision.effect(), Effect::Allow, "{requirements:?}");
    }
}

#[test]
fn full_apply_patch_delete_runs_when_not_covered() {
    // Efr's r017 plan, 3.4, row 7: full mode skips permissions, so a delete that undo
    // does not cover runs too.
    let full = |engine: &Engine, requirements| {
        decide(engine, requirements, Mode::Full, Origin::Shell, Policy::empty())
    };
    let without_undo = Engine::with_defaults(locations())
        .with_support(AutoSupport { floor_backup: true, ..AutoSupport::default() });
    for decision in [
        full(&without_undo, answered(moved(), &[OLD, NEW])),
        full(&undo_engine(), moved()),
        full(&undo_engine(), answered(moved(), &[OLD])),
    ] {
        assert!(!asks_destructive(&decision), "{decision:?}");
        assert_eq!(decision.effect(), Effect::Allow);
    }
}
