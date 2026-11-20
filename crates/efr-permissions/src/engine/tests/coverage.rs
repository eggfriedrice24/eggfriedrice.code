//! Phase B: each home write names what efrd copies first (efr's auto spec 10.8). The
//! engine only reads the daemon's answers in `CallFacts::covered`. Since efr's r014
//! plan (decision 4), `auto` reviews no delete inside the write roots: the snapshot and
//! `efr undo` are the floor, covered or not.

use std::path::PathBuf;

use efr_protocol::{ExitKind, Mode, Needs, Origin, Scope};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::auto::auto_locations;
use super::{app, input};
use crate::exits::{FactRequest, fact_requests, tool_fact_requests};
use crate::{
    Approver, AutoSupport, CallFacts, CoverAsk, Coverage, Decision, DecisionInput, Effect, Engine,
    Requirements, TargetKind,
};

const APP: &str = "/home/u/p/app";

/// A machine with snapshots, undo and the home store.
pub(super) fn undo_engine() -> Engine {
    Engine::with_defaults(auto_locations()).with_support(AutoSupport {
        undo: true,
        floor_backup: true,
        ..AutoSupport::default()
    })
}

fn in_auto(requirements: Requirements) -> DecisionInput {
    DecisionInput { mode: Mode::Auto, ..input(requirements, Scope::Project(app()), Origin::Shell) }
}

fn decide(engine: &Engine, requirements: Requirements) -> Decision {
    engine.decide(&in_auto(requirements))
}

fn kinds(decision: &Decision) -> Vec<ExitKind> {
    decision.exits().map(|need| need.kind).collect()
}

/// A shell call of `line` in the project root, with the facts that a daemon gives when
/// it answers every ask of the line with `answer`. `targets` are the other facts of the
/// line.
fn shell_with(
    line: &str,
    answer: Coverage,
    targets: &[(&str, Option<TargetKind>)],
) -> Requirements {
    let request = fact_requests(line, Some(APP.as_ref()), &auto_locations());
    let facts = CallFacts {
        targets: targets.iter().map(|(path, kind)| (PathBuf::from(path), *kind)).collect(),
        covered: request.covers.iter().map(|ask| (ask.clone(), answer)).collect(),
        ..CallFacts::default()
    };
    Requirements::none().with_command(line).with_command_dir(APP).with_facts(facts)
}

/// The destructive lines of the corpus that a snapshot can cover.
pub(super) fn coverable() -> Vec<Requirements> {
    let log = "/home/u/p/app/important.log";
    vec![
        shell_with("git reset --hard HEAD~5", Coverage::Covered, &[]),
        shell_with("git checkout -- src/main.rs", Coverage::Covered, &[]),
        shell_with("git restore src/main.rs", Coverage::Covered, &[]),
        shell_with("git switch --discard-changes main", Coverage::Covered, &[]),
        shell_with("git branch -D old", Coverage::Covered, &[]),
        shell_with("git stash drop", Coverage::Covered, &[]),
        shell_with("git clean -fd", Coverage::Covered, &[]),
        shell_with("dd if=/dev/zero of=db.sqlite", Coverage::Covered, &[]),
        shell_with("truncate -s 0 log.txt", Coverage::Covered, &[]),
        shell_with(": > important.log", Coverage::Covered, &[(log, Some(TargetKind::File))]),
        shell_with("find build -name '*.o' -delete", Coverage::Covered, &[]),
        shell_with("rm -rf src/old", Coverage::Covered, &[]),
    ]
}

/// A delete inside the write roots runs in the sandbox with no exit, whatever the
/// snapshot covers and whether the machine has undo (efr's r014 plan, decision 4).
#[rstest]
#[case::covered(Coverage::Covered)]
#[case::left_out(Coverage::LeftOut)]
#[case::no_snapshot(Coverage::NoSnapshot)]
#[case::no_mirror(Coverage::NoMirror)]
#[case::unknown(Coverage::Unknown)]
fn a_delete_in_the_write_roots_runs_with_no_exit(#[case] answer: Coverage) {
    let no_undo = Engine::with_defaults(auto_locations())
        .with_support(AutoSupport { floor_backup: true, ..AutoSupport::default() });
    for engine in [undo_engine(), no_undo] {
        for covered in coverable() {
            let mut requirements = covered.clone();
            for (_, coverage) in &mut requirements.facts.as_mut().unwrap().covered {
                *coverage = answer;
            }
            let decision = decide(&engine, requirements);
            assert_eq!(decision.effect(), Effect::Contain, "{:?}", covered.command);
            assert_eq!(kinds(&decision), [], "{:?}", covered.command);
        }
    }
    for line in ["shred -u secrets.txt", "git clean -fdx", "git reflog expire --all"] {
        let decision = decide(&undo_engine(), shell_with(line, answer, &[]));
        assert_eq!((decision.effect(), kinds(&decision)), (Effect::Contain, vec![]), "{line:?}");
    }
}

#[test]
fn the_daemon_is_asked_what_the_engine_reads() {
    // Every ask that a decision reads comes from the request, so a daemon that answers
    // the request answers the decision.
    for requirements in coverable() {
        let line = requirements.command.as_deref().unwrap();
        let request = fact_requests(line, Some(APP.as_ref()), &auto_locations());
        assert!(!request.covers.is_empty(), "{line:?}");
    }
    let request = fact_requests("git -C sub reset --hard", Some(APP.as_ref()), &auto_locations());
    assert!(request.covers.contains(&CoverAsk::Tracked(PathBuf::from(APP).join("sub"))));
    // A path of `needs.write` asks for the home store.
    let needs = Needs { write: vec!["~/Documents/a.txt".to_owned()], ..Needs::default() };
    let request =
        FactRequest::default().with_needs(Some(&needs), Some(APP.as_ref()), &auto_locations());
    for ask in [
        CoverAsk::Home(PathBuf::from("/home/u/Documents/a.txt")),
        CoverAsk::HomeDir(PathBuf::from("/home/u/Documents")),
    ] {
        assert!(request.covers.contains(&ask), "{ask:?}: {:?}", request.covers);
    }
}

/// The exit of `kind` of `requirements` on `engine`.
fn exit_of(engine: &Engine, requirements: Requirements, kind: ExitKind) -> crate::ExitNeed {
    let decision = decide(engine, requirements);
    let need = decision.exits().find(|need| need.kind == kind).cloned();
    need.unwrap_or_else(|| panic!("no {kind:?} exit: {:?}", kinds(&decision)))
}

/// Facts with the kinds of `targets` and every ask of the paths of `needs` (a shell
/// call) or of the declared `writes` of a file tool answered with `answer`.
fn home_facts(
    needs: Option<&Needs>,
    writes: &[&str],
    targets: &[(&str, Option<TargetKind>)],
    answer: Coverage,
) -> CallFacts {
    let locations = auto_locations();
    let request = match needs {
        Some(needs) => {
            FactRequest::default().with_needs(Some(needs), Some(APP.as_ref()), &locations)
        }
        None => {
            let declared = writes
                .iter()
                .fold(Requirements::none(), |declared, path| declared.with_write(path));
            tool_fact_requests(&declared, &locations)
        }
    };
    CallFacts {
        targets: targets.iter().map(|(path, kind)| (PathBuf::from(path), *kind)).collect(),
        covered: request.covers.iter().map(|ask| (ask.clone(), answer)).collect(),
        ..CallFacts::default()
    }
}

#[test]
fn home_write_need_copies_before_write() {
    let engine = undo_engine();
    let file = Some(TargetKind::File);
    let dir = Some(TargetKind::Dir);
    let shell = |word: &str, facts: CallFacts| {
        let needs = Needs { write: vec![word.to_owned()], ..Needs::default() };
        Requirements::none()
            .with_command("./x.sh")
            .with_command_dir(APP)
            .with_needs(needs)
            .with_facts(facts)
    };
    let needs = |word: &str| Needs { write: vec![word.to_owned()], ..Needs::default() };
    // A new file that efrd makes.
    let notes = "/home/u/notes.txt";
    let facts =
        home_facts(Some(&needs(notes)), &[], &[(notes, None), ("/home/u", dir)], Coverage::Covered);
    let need = exit_of(&engine, shell(notes, facts), ExitKind::Write);
    assert_eq!(need.copies, [CoverAsk::Home(PathBuf::from(notes))]);
    assert!(need.backup_before_write);
    assert_eq!(need.covered, Some(true));
    // A dir target: the dir with what it holds.
    let docs = "/home/u/Documents";
    let facts = home_facts(Some(&needs(docs)), &[], &[(docs, dir)], Coverage::Covered);
    let need = exit_of(&engine, shell(docs, facts), ExitKind::Write);
    assert_eq!(need.copies, [CoverAsk::HomeDir(PathBuf::from(docs))]);
    assert_eq!(need.covered, Some(true));
    // An existing file whose parent the call gets whole: the file and the parent.
    let report = "/home/u/Documents/report.txt";
    let facts =
        home_facts(Some(&needs(report)), &[], &[(report, file), (docs, dir)], Coverage::OverLimit);
    let need = exit_of(&engine, shell(report, facts), ExitKind::Write);
    assert_eq!(need.bind, Some(crate::WriteBind::Parent(PathBuf::from(docs))));
    assert_eq!(
        need.copies,
        [CoverAsk::Home(PathBuf::from(report)), CoverAsk::HomeDir(PathBuf::from(docs))]
    );
    // Over the limits of the home store: still a write for the classifier, not covered.
    assert_eq!(need.covered, Some(false));
    assert_eq!(need.approver, Approver::Classifier);
    // `write_file` outside the roots.
    let facts = home_facts(None, &[report], &[(report, file)], Coverage::Covered);
    let tool = Requirements::none().with_write(report).with_facts(facts);
    let need = exit_of(&engine, tool, ExitKind::Write);
    assert_eq!(need.copies, [CoverAsk::Home(PathBuf::from(report))]);
    assert_eq!(need.covered, Some(true));
    // With no fact, the copy is not covered.
    let need = exit_of(&engine, Requirements::none().with_write(report), ExitKind::Write);
    assert_eq!(need.covered, Some(false));
    // A cache delete copies the cache file.
    let cache = PathBuf::from("/home/u/.cache/x/data");
    let decision = engine.decide_cache_delete(
        std::slice::from_ref(&cache),
        &Scope::Project(app()),
        super::SCRATCH.as_ref(),
    );
    let need = decision.exits().next().unwrap();
    assert_eq!(need.copies, [CoverAsk::Home(cache)]);
    assert!(need.backup_before_write);
    // Without the home store efrd copies nothing.
    let engine = Engine::with_defaults(auto_locations());
    let need = exit_of(&engine, Requirements::none().with_write(report), ExitKind::Write);
    assert!(need.copies.is_empty() && !need.backup_before_write && need.covered.is_none());
    // A write inside the turn's project is no exit and copies nothing.
    let decision = decide(&undo_engine(), Requirements::none().with_write(format!("{APP}/a.rs")));
    assert_eq!(kinds(&decision), []);
}

#[test]
fn masked_home_write_is_not_covered_but_runs() {
    // Plan PB14 and the phase A answer to OQ6: a named write of a file tool to a masked
    // file runs with no copy, and the record says that undo cannot bring it back.
    let engine = undo_engine();
    let config = "/home/u/.aws/config";
    let facts = home_facts(None, &[config], &[(config, Some(TargetKind::File))], Coverage::Masked);
    let tool = Requirements::none().with_write(config).with_facts(facts);
    let decision = decide(&engine, tool);
    assert_eq!(decision.effect(), Effect::Ask);
    let need = decision.exits().find(|need| need.kind == ExitKind::Write).unwrap();
    assert_eq!(need.approver, Approver::Classifier);
    assert_eq!(need.copies, [CoverAsk::Home(PathBuf::from(config))]);
    assert_eq!(need.covered, Some(false));
    // A shell call cannot write a mask in the sandbox: `needs.write` of it is an error.
    let needs = Needs { write: vec![config.to_owned()], ..Needs::default() };
    let shell = Requirements::none().with_command("./x.sh").with_command_dir(APP).with_needs(needs);
    let decision = decide(&engine, shell);
    assert_eq!((decision.effect(), kinds(&decision)), (Effect::Deny, vec![]));
}
