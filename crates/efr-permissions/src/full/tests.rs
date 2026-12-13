//! The settle table of full mode (efr's r017 plan, 3.2): one row for each [`Cause`].

use std::path::PathBuf;

use efr_protocol::{ExitKind, ExitSource, Origin};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::settle;
use crate::decision::{Cause, Effect, Layer, Reason, Subject};
use crate::{Construct, ExitNeed};

/// Rules 0 to 6 of the machine are built in; 7 and later are the user's.
fn built_in(cause: &Cause) -> bool {
    match cause {
        Cause::Rule { layer, index }
        | Cause::Part { layer, index, .. }
        | Cause::Opaque { layer, index, .. } => *layer == Layer::Machine && *index < 7,
        _ => false,
    }
}

fn rule(layer: Layer, index: usize) -> Cause {
    Cause::Rule { layer, index }
}

fn part(layer: Layer, index: usize) -> Cause {
    Cause::Part { layer, index, part: "make".to_owned() }
}

fn opaque(layer: Layer, index: usize) -> Cause {
    Cause::Opaque { construct: Construct::Expansion, layer, index }
}

fn exit(kind: ExitKind) -> Cause {
    Cause::Exit { kind }
}

/// The reason with `effect` and `cause`: an exit's subject for [`Cause::Exit`], else a
/// command's.
fn reason(effect: Effect, cause: Cause) -> Reason {
    let subject = match &cause {
        Cause::Exit { kind } => {
            Subject::Exit { need: ExitNeed::new(*kind, "make".to_owned(), ExitSource::Predicted) }
        }
        _ => Subject::Command { line: "make".to_owned(), deciding: Vec::new() },
    };
    Reason { subject, effect, cause }
}

const M: Layer = Layer::Machine;
const C: Layer = Layer::Conversation;
const ALLOW: Effect = Effect::Allow;
const ASK: Effect = Effect::Ask;
const DENY: Effect = Effect::Deny;
const CONTAIN: Effect = Effect::Contain;

/// The settle of one reason: what the engine gave (`effect`, `cause`), what full mode
/// gave at `b43350df` (`_today`, which the build proved against the settle of that
/// commit before it changed it, efr's r017 plan, 3.2), and what it gives now (`after`).
/// `None` in `after` means: the cause stays as it was. The old variant
/// `Cause::CriticalDelete` is gone, so it has no row.
#[rstest]
#[case::guarded_delete(DENY, Cause::GuardedDelete, (DENY, None), (DENY, None))]
#[case::built_in_allow(ALLOW, rule(M, 0), (ALLOW, None), (ALLOW, None))]
#[case::built_in_ask(ASK, rule(M, 0), (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::built_in_contain(CONTAIN, rule(M, 1), (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::built_in_part_ask(ASK, part(M, 2), (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::built_in_opaque_ask(ASK, opaque(M, 3), (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::built_in_deny(DENY, rule(M, 5), (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::built_in_part_deny(DENY, part(M, 5), (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::user_allow(ALLOW, rule(M, 7), (ALLOW, None), (ALLOW, None))]
#[case::conversation_allow(ALLOW, rule(C, 0), (ALLOW, None), (ALLOW, None))]
#[case::user_deny(DENY, rule(M, 8), (DENY, None), (DENY, None))]
#[case::user_part_deny(DENY, part(M, 8), (DENY, None), (DENY, None))]
#[case::conversation_deny(DENY, rule(C, 1), (DENY, None), (DENY, None))]
#[case::user_ask(
    ASK, rule(M, 7), (ASK, None),
    (DENY, Some(Cause::AskRuleInFull { layer: M, index: 7 }))
)]
#[case::user_part_ask(
    ASK, part(M, 9), (ASK, None),
    (DENY, Some(Cause::AskRuleInFull { layer: M, index: 9 }))
)]
#[case::user_opaque_ask(
    ASK, opaque(M, 10), (ASK, None),
    (DENY, Some(Cause::AskRuleInFull { layer: M, index: 10 }))
)]
#[case::conversation_ask(
    ASK, rule(C, 0), (ASK, None),
    (DENY, Some(Cause::AskRuleInFull { layer: C, index: 0 }))
)]
#[case::exit_write(ASK, exit(ExitKind::Write), (ALLOW, None), (ALLOW, None))]
#[case::exit_host(ASK, exit(ExitKind::Host), (ALLOW, None), (ALLOW, None))]
#[case::exit_outside(ASK, exit(ExitKind::Outside), (ALLOW, None), (ALLOW, None))]
#[case::exit_privilege(ASK, exit(ExitKind::Privilege), (ASK, None), (ALLOW, None))]
#[case::exit_persistence(ASK, exit(ExitKind::Persistence), (ASK, None), (ALLOW, None))]
#[case::exit_secret(DENY, exit(ExitKind::Secret), (DENY, None), (ALLOW, None))]
#[case::exit_config(DENY, exit(ExitKind::Config), (DENY, None), (ALLOW, None))]
#[case::contained(CONTAIN, Cause::Contained, (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::exit_decides(CONTAIN, Cause::ExitDecides, (ALLOW, Some(Cause::Full)), (ALLOW, Some(Cause::Full)))]
#[case::privileged(
    ASK, Cause::Privileged { program: "sudo".to_owned() }, (ASK, None), (ALLOW, Some(Cause::Full))
)]
#[case::interactive(ASK, Cause::Interactive, (ASK, None), (ALLOW, Some(Cause::Full)))]
#[case::settings(ASK, Cause::SettingsChange, (ASK, None), (ALLOW, Some(Cause::Full)))]
#[case::destructive(ASK, Cause::Destructive, (ASK, None), (ALLOW, Some(Cause::Full)))]
#[case::reaches_secret(
    ASK, Cause::ReachesSecret { secret: PathBuf::from("/home/u/.ssh") }, (ASK, None),
    (ALLOW, Some(Cause::Full))
)]
#[case::reaches_write_sealed(
    ASK, Cause::ReachesWriteSealed { root: PathBuf::from("/home/u/.config/efr") }, (ASK, None),
    (ALLOW, Some(Cause::Full))
)]
#[case::sealed(DENY, Cause::Sealed, (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::write_sealed(DENY, Cause::WriteSealed, (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::efr_own(DENY, Cause::EfrOwn, (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::no_rule(DENY, Cause::NoRule, (DENY, None), (ALLOW, Some(Cause::Full)))]
#[case::not_absolute(DENY, Cause::NotAbsolute, (DENY, None), (DENY, None))]
#[case::need_error(
    DENY, Cause::NeedError { text: "x".to_owned() }, (DENY, None), (DENY, None)
)]
#[case::not_as_job(DENY, Cause::NotAsJob, (DENY, None), (DENY, None))]
#[case::remote_origin(
    ASK, Cause::RemoteOrigin { origin: Origin::Phone }, (ASK, None), (ASK, None)
)]
#[case::remote_origin_deny(
    DENY, Cause::RemoteOrigin { origin: Origin::Phone }, (DENY, None), (DENY, None)
)]
#[case::remote_settings(
    DENY, Cause::RemoteSettings { origin: Origin::Phone }, (DENY, None), (DENY, None)
)]
#[case::nested_shell(DENY, Cause::NestedShell, (DENY, None), (DENY, None))]
#[case::not_cache_file(DENY, Cause::NotCacheFile, (DENY, None), (DENY, None))]
#[case::needs_outside(
    DENY, Cause::NeedsOutside { program: "sudo".to_owned() }, (DENY, None), (DENY, None)
)]
#[case::job_asks(ASK, Cause::JobAsks, (ASK, None), (ASK, None))]
#[case::no_requirements(ALLOW, Cause::NoRequirements, (ALLOW, None), (ALLOW, None))]
#[case::full(ALLOW, Cause::Full, (ALLOW, None), (ALLOW, None))]
#[case::ask_rule_in_full(
    DENY, Cause::AskRuleInFull { layer: M, index: 7 }, (DENY, None), (DENY, None)
)]
fn the_settle_decides_each_cause(
    #[case] effect: Effect,
    #[case] cause: Cause,
    #[case] _today: (Effect, Option<Cause>),
    #[case] after: (Effect, Option<Cause>),
) {
    let given = reason(effect, cause.clone());
    let settled = settle(vec![given.clone()], built_in);
    let (want_effect, want_cause) = after;
    assert_eq!(settled.len(), 1);
    assert_eq!(
        (settled[0].effect, &settled[0].cause),
        (want_effect, want_cause.as_ref().unwrap_or(&cause)),
        "{effect:?} {cause:?}"
    );
    // NOTE: the subject stays, so an exit still feeds the record and the home copies.
    assert_eq!(settled[0].subject, given.subject);
}
