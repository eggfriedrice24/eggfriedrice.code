//! Full mode = skip permissions (efr's r017 plan, A3 and section 3): the settle pass of
//! the reasons of a full call.
//!
//! Full mode runs the model's commands as the user, with no sandbox, no question and no
//! review. The engine judges a full call by the rules of `auto` with the support of a
//! machine with no sandbox, and a full shell call gets only the exits of its declared
//! writes (`exits::declared_writes`), never a prediction from the line. Then [`settle`]
//! decides each reason by its cause, in one `match` with no wildcard arm, so a cause
//! that a later change adds does not compile until someone decides it for full mode.
//!
//! What stays a block (efr's r017 plan, 3.1):
//!
//! - the hard refusal: a delete of the whole tree of `/`, of the home directory or of a
//!   dir above it ([`Cause::GuardedDelete`],
//!   [`CriticalDelete::is_hard_refusal`](crate::CriticalDelete::is_hard_refusal));
//! - a `deny` rule of the user or of the conversation, and an `ask` rule too, because
//!   full mode asks no question ([`Cause::AskRuleInFull`]);
//! - the job rule of every mode ([`Cause::NotAsJob`]);
//! - an input error ([`Cause::NotAbsolute`], [`Cause::NeedError`]).
//!
//! Each other reason runs, every floor included (D5): a built-in rule, a secret, efr's
//! own credentials, config and dirs, a privileged program, a settings change, a delete
//! that undo cannot revert. An exit runs and keeps its cause, so
//! [`Decision::exits`](crate::Decision::exits) lists it for the record and the home
//! copies. A cause that a full turn cannot meet (a remote origin, a contained call of
//! `auto`) stays as the engine gave it: a second guard if the cap of a remote turn ever
//! breaks.

use crate::decision::{Cause, Effect, Reason};

/// The reasons of a full call. `reasons` are those of the same call judged by the rules
/// of `auto` (with the support of
/// [`AutoSupport::for_full`](crate::AutoSupport::for_full)), with its declared writes and
/// its hard refusals; `built_in` tells whether a cause is a built-in rule of the machine
/// that decided. A reason that the settle lets run gets [`Cause::Full`], but an exit and
/// a reason that the engine already allowed keep their cause.
pub(crate) fn settle(reasons: Vec<Reason>, built_in: impl Fn(&Cause) -> bool) -> Vec<Reason> {
    reasons
        .into_iter()
        .map(|reason| match settled(&reason, &built_in) {
            Settled::Stays => reason,
            Settled::Runs if reason.effect == Effect::Allow => reason,
            Settled::Runs => Reason { effect: Effect::Allow, cause: Cause::Full, ..reason },
            Settled::RunsAsExit => Reason { effect: Effect::Allow, ..reason },
            Settled::Refused(cause) => Reason { effect: Effect::Deny, cause, ..reason },
        })
        .collect()
}

/// What full mode does with one reason.
enum Settled {
    /// The reason stays as the engine gave it.
    Stays,
    /// The requirement runs, with [`Cause::Full`].
    Runs,
    /// The exit runs and keeps its cause, for the record.
    RunsAsExit,
    /// The requirement is refused, with this cause.
    Refused(Cause),
}

/// See [`settle`] and the module's list.
fn settled(reason: &Reason, built_in: &impl Fn(&Cause) -> bool) -> Settled {
    match &reason.cause {
        Cause::Rule { layer, index }
        | Cause::Part { layer, index, .. }
        | Cause::Opaque { layer, index, .. } => match reason.effect {
            Effect::Allow | Effect::Contain => Settled::Runs,
            _ if built_in(&reason.cause) => Settled::Runs,
            Effect::Deny => Settled::Stays,
            Effect::Ask => Settled::Refused(Cause::AskRuleInFull { layer: *layer, index: *index }),
        },
        Cause::Exit { .. } => Settled::RunsAsExit,
        Cause::Contained
        | Cause::ExitDecides
        | Cause::Privileged { .. }
        | Cause::Interactive
        | Cause::SettingsChange
        | Cause::Destructive
        | Cause::ReachesSecret { .. }
        | Cause::ReachesWriteSealed { .. }
        | Cause::Sealed
        | Cause::WriteSealed
        | Cause::EfrOwn
        | Cause::NoRule
        | Cause::NoRequirements
        | Cause::Full => Settled::Runs,
        Cause::GuardedDelete
        | Cause::AskRuleInFull { .. }
        | Cause::NotAbsolute
        | Cause::NeedError { .. }
        | Cause::NotAsJob
        | Cause::RemoteOrigin { .. }
        | Cause::RemoteSettings { .. }
        | Cause::NestedShell
        | Cause::NotCacheFile
        | Cause::NeedsOutside { .. }
        | Cause::JobAsks => Settled::Stays,
    }
}

#[cfg(test)]
mod tests;
