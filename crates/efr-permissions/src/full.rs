//! Full mode (efr's full mode, DF3; efr's r014 plan, 4.3): the exits of a full call and
//! the settle pass of its reasons.
//!
//! Full mode runs the model's commands as the user, with no sandbox and no question.
//! The engine judges a full call by the rules of `auto` with the support of a machine
//! with no sandbox. A shell call gets only these exits ([`exits`]), and never a
//! prediction from the line:
//!
//! - a write exit for each path that the tool declared as a write outside the write
//!   roots: the record of the write, the home copy before it, and the question for a
//!   floor file (`persistence`);
//! - an exit for each command of a built-in row ([`crate::rows`]): a program that gives
//!   more rights (`privilege`), or a change that runs code later or outlives the turn
//!   (`persistence`).
//!
//! What the `auto` sandbox would hold runs, and so does what a built-in rule of the mode
//! asks about. What stays:
//!
//! - every denial: a floor exit (`secret`, `config`), a sealed or efr's own path, the
//!   built-in secrets row, a user's or a conversation's `deny` rule;
//! - every question that is not about the sandbox: a privileged program, a `privilege`
//!   or `persistence` exit, a change of efr's settings, a file tool delete that undo
//!   does not cover, a delete that full mode guards, a read or write of a directory with
//!   a secret or efr's config below it, a user's or a conversation's `ask` rule.
//!
//! Each other exit runs, and keeps its reason, so [`Decision::exits`] lists it for the
//! record and the home copies.
//!
//! [`Decision::exits`]: crate::Decision::exits

use efr_protocol::{ExitKind, ExitSource};

use crate::decision::{Cause, Effect, Reason, Subject};
use crate::exits::{self, ExitInput, ExitNeed};
use crate::rows;

/// The exits of the full shell call of `input`: the declared writes, then one exit for
/// each command of a row that full mode asks about.
pub(crate) fn exits(input: &ExitInput<'_>) -> Vec<ExitNeed> {
    let mut found = exits::declared_writes(input);
    found.extend(
        rows::hits(input.line)
            .into_iter()
            .filter(|hit| hit.row.full)
            .map(|hit| ExitNeed::new(hit.row.kind, hit.part, ExitSource::Predicted)),
    );
    found
}

/// The reasons of a full call. `reasons` are those of the same call judged by the rules
/// of `auto` (with the support of
/// [`AutoSupport::for_full`](crate::AutoSupport::for_full)), with the exits of
/// [`exits`] and the deletes that full mode guards; `built_in` tells whether a cause is
/// a built-in rule of the machine that decided.
pub(crate) fn settle(reasons: Vec<Reason>, built_in: impl Fn(&Cause) -> bool) -> Vec<Reason> {
    let mut settled = Vec::with_capacity(reasons.len());
    for reason in reasons {
        if let Subject::Exit { need } = &reason.subject
            && !need.kind.is_floor()
        {
            if asks(need.kind) {
                settled.push(reason);
            } else {
                settled.push(Reason { effect: Effect::Allow, ..reason });
            }
            continue;
        }
        let lifted = match reason.effect {
            Effect::Contain => true,
            Effect::Ask => built_in(&reason.cause),
            Effect::Allow | Effect::Deny => false,
        };
        if lifted {
            settled.push(Reason { effect: Effect::Allow, cause: Cause::Full, ..reason });
        } else {
            settled.push(reason);
        }
    }
    settled
}

/// True for an exit that still asks in full mode: `sudo` and the other ways to more
/// rights, and a process or a change that outlives the turn.
fn asks(kind: ExitKind) -> bool {
    matches!(kind, ExitKind::Privilege | ExitKind::Persistence)
}

#[cfg(test)]
mod tests;
