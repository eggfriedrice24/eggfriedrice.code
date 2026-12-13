//! The settle table of full mode (DF3), one reason at a time.

use std::path::PathBuf;

use efr_protocol::{ExitKind, ExitSource, Origin};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::settle;
use crate::decision::{Cause, Effect, Layer, Reason, Subject};
use crate::{CriticalDelete, CriticalTarget, CriticalWhy, ExitNeed};

/// Rules 0 to 6 of the machine are built in; 7 and later are the user's.
fn built_in(cause: &Cause) -> bool {
    matches!(
        cause,
        Cause::Rule { layer: Layer::Machine, index } | Cause::Part { layer: Layer::Machine, index, .. }
            if *index < 7
    )
}

fn reason(subject: Subject, effect: Effect, cause: Cause) -> Reason {
    Reason { subject, effect, cause }
}

fn command() -> Subject {
    Subject::Command { line: "make".to_owned(), deciding: Vec::new() }
}

fn exit(kind: ExitKind) -> Reason {
    let need = ExitNeed::new(kind, "make".to_owned(), ExitSource::Predicted);
    let effect = if kind.is_floor() { Effect::Deny } else { Effect::Ask };
    reason(Subject::Exit { need }, effect, Cause::Exit { kind })
}

fn settled(reason: Reason) -> Vec<(Effect, Cause)> {
    settle(vec![reason], built_in).into_iter().map(|reason| (reason.effect, reason.cause)).collect()
}

#[rstest]
#[case::contained(Effect::Contain, Cause::Contained)]
#[case::exit_decides(Effect::Contain, Cause::ExitDecides)]
#[case::built_in_ask(Effect::Ask, Cause::Rule { layer: Layer::Machine, index: 0 })]
#[case::built_in_part(
    Effect::Ask,
    Cause::Part { layer: Layer::Machine, index: 0, part: "make".to_owned() }
)]
fn full_lets_the_sandbox_and_the_built_in_questions_run(
    #[case] effect: Effect,
    #[case] cause: Cause,
) {
    assert_eq!(settled(reason(command(), effect, cause)), [(Effect::Allow, Cause::Full)]);
}

#[rstest]
#[case::user_ask(Effect::Ask, Cause::Rule { layer: Layer::Machine, index: 7 })]
#[case::user_deny(Effect::Deny, Cause::Rule { layer: Layer::Machine, index: 8 })]
#[case::conversation_ask(Effect::Ask, Cause::Rule { layer: Layer::Conversation, index: 0 })]
#[case::built_in_deny(Effect::Deny, Cause::Rule { layer: Layer::Machine, index: 5 })]
#[case::privileged(Effect::Ask, Cause::Privileged { program: "sudo".to_owned() })]
#[case::sealed(Effect::Deny, Cause::Sealed)]
#[case::write_sealed(Effect::Deny, Cause::WriteSealed)]
#[case::efr_own(Effect::Deny, Cause::EfrOwn)]
#[case::not_absolute(Effect::Deny, Cause::NotAbsolute)]
#[case::not_as_job(Effect::Deny, Cause::NotAsJob)]
#[case::settings(Effect::Ask, Cause::SettingsChange)]
#[case::remote_settings(Effect::Deny, Cause::RemoteSettings { origin: Origin::Phone })]
#[case::destructive(Effect::Ask, Cause::Destructive)]
#[case::user_allow(Effect::Allow, Cause::Rule { layer: Layer::Machine, index: 7 })]
fn full_keeps_floors_questions_and_the_users_rules(#[case] effect: Effect, #[case] cause: Cause) {
    assert_eq!(settled(reason(command(), effect, cause.clone())), [(effect, cause)]);
}

#[rstest]
#[case::privilege(ExitKind::Privilege)]
#[case::persistence(ExitKind::Persistence)]
fn full_asks_for_privilege_and_persistence(#[case] kind: ExitKind) {
    assert_eq!(settled(exit(kind)), [(Effect::Ask, Cause::Exit { kind })]);
}

#[rstest]
#[case::write(ExitKind::Write)]
#[case::host(ExitKind::Host)]
#[case::upload(ExitKind::Upload)]
#[case::masked_read(ExitKind::MaskedRead)]
#[case::synced_write(ExitKind::SyncedWrite)]
#[case::above_root(ExitKind::AboveRoot)]
#[case::bus(ExitKind::Bus)]
#[case::outside(ExitKind::Outside)]
#[case::destructive(ExitKind::Destructive)]
fn full_runs_the_other_exits_and_keeps_them_for_the_record(#[case] kind: ExitKind) {
    let reasons = settle(vec![exit(kind)], built_in);
    assert_eq!(reasons.len(), 1);
    assert_eq!((reasons[0].effect, &reasons[0].cause), (Effect::Allow, &Cause::Exit { kind }));
    assert!(matches!(&reasons[0].subject, Subject::Exit { need } if need.kind == kind));
}

#[rstest]
#[case::secret(ExitKind::Secret)]
#[case::config(ExitKind::Config)]
fn full_keeps_the_floor_exits(#[case] kind: ExitKind) {
    assert_eq!(settled(exit(kind)), [(Effect::Deny, Cause::Exit { kind })]);
}

#[test]
fn a_critical_delete_keeps_its_question() {
    let delete = CriticalDelete {
        part: "rm -rf ~".to_owned(),
        target: CriticalTarget::Path { path: PathBuf::from("/home/u"), why: CriticalWhy::Home },
        whole: true,
        resolved: false,
    };
    let subject = Subject::CriticalDelete { delete };
    assert_eq!(
        settled(reason(subject.clone(), Effect::Ask, Cause::CriticalDelete)),
        [(Effect::Ask, Cause::CriticalDelete)]
    );
    assert_eq!(
        settled(reason(subject, Effect::Deny, Cause::NotAsJob)),
        [(Effect::Deny, Cause::NotAsJob)]
    );
}
