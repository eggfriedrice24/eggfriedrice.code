//! Approvals: tool calls parked until the user answers.
//!
//! When the engine says Ask, the turn parks the call here before it records
//! `approval_requested`, so an answer that arrives right after the event commits finds
//! it. The actor answers in two steps: it records `approval_resolved` with the
//! command's receipt (the store refuses an answer to a call that is not pending, so of
//! two racing answers only one commits) and then hands the decision to the parked turn.
//! A parked call that can no longer be answered (the turn was interrupted, the wait
//! timed out, the actor stopped) is taken out and recorded as `approval_expired`.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use efr_permissions::{AllowRule, Cause, Decision, Effect, Reason, Subject};
use efr_protocol::{ApprovalDecision, CallId, DeleteForm, ExitKind, RefusalKind, TurnId};
use tokio::sync::oneshot;

/// The calls of one conversation that wait for an answer. Cheap to clone; clones share
/// the calls.
#[derive(Debug, Clone, Default)]
pub(crate) struct Approvals {
    parked: Arc<Mutex<HashMap<CallId, Parked>>>,
}

#[derive(Debug)]
struct Parked {
    turn_id: TurnId,
    /// True when only the user's own machine may answer, as for a privilege exit.
    local_only: bool,
    /// The rule that an `a` (always) answer saves, when the question offers one
    /// (phase E).
    always: Option<AllowRule>,
    answer: oneshot::Sender<ApprovalDecision>,
}

impl Approvals {
    /// Parks `call_id` of `turn_id`; the receiver gets the user's decision. With
    /// `local_only`, only the user's own machine may answer. `always` is the rule that
    /// the question offers for an `a` answer (phase E), if it offers one.
    pub(crate) fn park(
        &self,
        turn_id: TurnId,
        call_id: CallId,
        local_only: bool,
        always: Option<AllowRule>,
    ) -> oneshot::Receiver<ApprovalDecision> {
        let (answer, receiver) = oneshot::channel();
        self.lock().insert(call_id, Parked { turn_id, local_only, always, answer });
        receiver
    }

    /// The turn that waits for an answer about `call_id`, if one does.
    pub(crate) fn waiting_turn(&self, call_id: CallId) -> Option<TurnId> {
        self.lock().get(&call_id).map(|parked| parked.turn_id)
    }

    /// True when `call_id` waits for an answer that only the user's own machine may
    /// give.
    pub(crate) fn local_only(&self, call_id: CallId) -> bool {
        self.lock().get(&call_id).is_some_and(|parked| parked.local_only)
    }

    /// True when the question of `call_id` offers a rule for an `a` (always) answer.
    pub(crate) fn offers_always(&self, call_id: CallId) -> bool {
        self.lock().get(&call_id).is_some_and(|parked| parked.always.is_some())
    }

    /// Hands `decision` to the turn parked on `call_id`. False when no turn waits, or
    /// when it stopped waiting.
    pub(crate) fn answer(&self, call_id: CallId, decision: ApprovalDecision) -> bool {
        let parked = self.lock().remove(&call_id);
        parked.is_some_and(|parked| parked.answer.send(decision).is_ok())
    }

    /// Takes `call_id` out without an answer. True when it was parked.
    pub(crate) fn withdraw(&self, call_id: CallId) -> bool {
        self.lock().remove(&call_id).is_some()
    }

    /// Takes out every call of `turn_id`, for a turn that stopped without withdrawing
    /// them.
    pub(crate) fn withdraw_turn(&self, turn_id: TurnId) -> Vec<CallId> {
        let mut parked = self.lock();
        let mut calls: Vec<CallId> = parked
            .iter()
            .filter(|(_, p)| p.turn_id == turn_id)
            .map(|(call_id, _)| *call_id)
            .collect();
        calls.sort_unstable();
        for call_id in &calls {
            parked.remove(call_id);
        }
        calls
    }

    /// Every parked call, for the actor's state.
    pub(crate) fn parked(&self) -> Vec<CallId> {
        let mut calls: Vec<CallId> = self.lock().keys().copied().collect();
        calls.sort_unstable();
        calls
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<CallId, Parked>> {
        // Nothing panics while it holds the lock, so a poisoned lock is still usable.
        self.parked.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The most words after the program that a named part of a line shows.
const PART_WORDS: usize = 3;

/// The longest word after the program that a named part of a line shows whole.
const PART_WORD_CHARS: usize = 24;

/// What a named part of a line shows in place of the words it leaves out.
const LEFT_OUT: &str = "...";

/// What an approval request shows: the tool and what needs approval, such as
/// `write_file: write /home/u/.zshrc (user config)`. A command line comes first even
/// when only a path it reads needs approval, as for `rg TOKEN ~`, because the user
/// approves the whole line. When some simple commands of a line of several ask, a
/// second line names them, such as `asks for: hostnamectl, systemctl --failed`, so the
/// user need not look for them in a long line.
pub(crate) fn summary(tool: &str, decision: &Decision) -> String {
    // NOTE: the command line comes first whatever the order of the reasons: a client
    // shows each line of a command of several lines only when the summary starts with
    // it.
    let command = decision
        .reasons()
        .iter()
        .find(|reason| matches!(reason.subject, Subject::Command { .. }))
        .map(|reason| reason.subject.to_string());
    let mut subjects: Vec<String> = command.iter().cloned().collect();
    for reason in decision.deciding() {
        let subject = reason.subject.to_string();
        if command.as_ref() != Some(&subject) {
            subjects.push(subject);
        }
    }
    let mut text = if subjects.is_empty() {
        tool.to_owned()
    } else {
        format!("{tool}: {}", subjects.join("; "))
    };
    // NOTE: the `asks for` line below must be the summary's only line break, so a path
    // whose name holds one cannot pass for it.
    text = text.replace('\n', "\\n").replace('\r', "\\r");
    let asking = asking_parts(decision);
    if !asking.is_empty() {
        text.push_str("\nasks for: ");
        text.push_str(&asking.join(", "));
    }
    text
}

/// The simple commands of the call's line that ask, each named by [`part_name`], once
/// each, in the order of the line.
fn asking_parts(decision: &Decision) -> Vec<String> {
    let mut names: Vec<String> = Vec::new();
    for reason in decision.deciding().filter(|reason| reason.effect == Effect::Ask) {
        let Subject::Command { deciding, .. } = &reason.subject else {
            continue;
        };
        for words in deciding {
            let name = part_name(words);
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names
}

/// A short name of one simple command: the program and at most [`PART_WORDS`] words
/// after it, such as `systemctl --failed`.
///
/// NOTE: the name repeats as little of the line as it can, because an argument may be
/// a token or a password, and the approval goes to the event log, the notices and
/// other clients. A word ends the name when it is long or holds a character other than
/// letters, digits and `._/:@%+,-`, as a quoted header, an assignment or a URL with a
/// query does, and the value of `--option=value` never shows. The line itself still
/// shows above the name, because the user must see what they approve.
fn part_name(words: &[String]) -> String {
    let mut words = words.iter();
    let Some(program) = words.next().filter(|program| program.chars().all(plain)) else {
        return LEFT_OUT.to_owned();
    };
    let mut name = vec![program.clone()];
    for (shown, word) in words.enumerate() {
        if shown == PART_WORDS {
            name.push(LEFT_OUT.to_owned());
            break;
        }
        if word.starts_with('-')
            && let Some((option, _)) = word.split_once('=')
            && option.chars().all(plain)
        {
            name.push(format!("{option}={LEFT_OUT}"));
            continue;
        }
        if word.is_empty() || word.chars().count() > PART_WORD_CHARS || !word.chars().all(plain) {
            name.push(LEFT_OUT.to_owned());
            break;
        }
        name.push(word.clone());
    }
    name.join(" ")
}

/// A character that a named part shows: a letter, a digit or one of `._/:@%+,-`.
fn plain(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '/' | ':' | '@' | '%' | '+' | ',' | '-')
}

/// Why a call was refused, for the person who follows the turn: the whole text
/// (`tool_call_completed.refusal`) and, when a row can fit it from parts, its kind
/// (`refusal_kind`, efr's r017 slice 2 plan, D5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub(crate) text: String,
    pub(crate) kind: Option<Box<RefusalKind>>,
}

impl Refusal {
    /// The refusal of a line that breaks the one-command rule of a line outside the
    /// sandbox or of a line with a login: the first part of `problem`, the text for the
    /// model.
    pub(crate) fn one_command(problem: &str) -> Self {
        Refusal { text: brief(problem), kind: Some(Box::new(RefusalKind::OneCommand)) }
    }
}

impl From<String> for Refusal {
    /// A refusal with no kind: a row shows the text as it is.
    fn from(text: String) -> Self {
        Refusal { text, kind: None }
    }
}

/// Why the engine refused a call, in a few words for the person who follows the turn,
/// such as `efr's config (floor)` or `read /etc/shadow (system): a deny rule`.
///
/// NOTE: a path shows, the words of a command line do not: the line shows above it
/// already, and an argument may be a token. A path below `home` shows as `~/...` where
/// the text says what a refused delete removes, such as `deletes ~ (your home
/// directory)` (efr's r017 plan, T1).
///
/// A refusal of one delete has its kind, the parts of the text, so a narrow row can
/// drop a part and keep the rest (efr's r017 slice 2 plan, D23). The text is the
/// whole words of the kind, so the two cannot differ. A refusal of more than one part
/// has no kind: a row shows its text as it is.
pub(crate) fn refusal(decision: &Decision, home: &Path) -> Refusal {
    let floor = |reason: &&Reason| matches!(reason.cause, Cause::Exit { kind } if kind.is_floor());
    // NOTE: a floor says it all: the rule that refuses the same path says less.
    let floors = decision.deciding().any(|reason| floor(&reason));
    let mut parts: Vec<String> = Vec::new();
    let mut kind = None;
    for reason in decision.deciding().filter(|reason| !floors || floor(reason)) {
        // NOTE: the row of a refused delete says what it removes, in `auto` and in
        // full mode alike (efr's r017 plan, T1).
        let (part, delete) = match (&reason.cause, &reason.subject) {
            (Cause::GuardedDelete, Subject::CriticalDelete { delete }) => {
                let delete = delete.refusal_kind(home);
                (delete.delete_words(DeleteForm::Whole).unwrap_or_default(), Some(delete))
            }
            _ => (refusal_part(reason), None),
        };
        if !parts.contains(&part) {
            parts.push(part);
            kind = delete;
        }
    }
    let kind = kind.filter(|_| parts.len() == 1).map(Box::new);
    Refusal { text: parts.join("; "), kind }
}

/// One reason of [`refusal`] that is no refused delete.
fn refusal_part(reason: &Reason) -> String {
    if let Cause::Exit { kind } = reason.cause {
        let what = match kind {
            ExitKind::Config => "efr's config".to_owned(),
            ExitKind::Secret => "a secret".to_owned(),
            other => other.as_str().replace('_', " "),
        };
        return if kind.is_floor() { format!("{what} (floor)") } else { what };
    }
    // NOTE: the text names the member and what is wrong with it, so the user reads why
    // the call did not run (efr's r015 fix plan, C7).
    if let Cause::NeedError { text } = &reason.cause {
        return brief(text);
    }
    let what = match &reason.subject {
        Subject::Command { .. } => "the command".to_owned(),
        other => other.to_string(),
    };
    let why = match &reason.cause {
        Cause::Sealed => "efr's credentials",
        Cause::WriteSealed => "efr's config",
        Cause::Rule { .. } | Cause::Part { .. } | Cause::Opaque { .. } => "a deny rule",
        // NOTE: full mode asks no question, so an `ask` rule refuses (efr's r017 plan,
        // T10).
        Cause::AskRuleInFull { .. } => "an ask rule",
        Cause::NoRule => "no rule allows it",
        Cause::NestedShell => "auto runs no nested shell",
        Cause::RemoteSettings { .. } => "a remote turn cannot change settings",
        Cause::NotAsJob => "it cannot run as a job",
        Cause::NeedsOutside { .. } => "it needs needs.outside",
        _ => return what,
    };
    format!("{what}: {why}")
}

/// The first part of a message for the model, up to its first `;` or sentence end, for
/// a person who needs only the reason.
pub(crate) fn brief(message: &str) -> String {
    let end = [message.find("; "), message.find(". ")].into_iter().flatten().min();
    let first = end.map_or(message, |end| &message[..end]);
    first.trim_end_matches('.').to_owned()
}

/// What the shell tool's error for `needs` that break a rule of `Needs::check` starts
/// with: the text of `efr_tools::ToolError::InvalidNeeds` with its source after it, as
/// efrd gives it to the model (a test of efr-tools holds the text).
const INVALID_NEEDS: &str = "the needs of the shell call are not valid: ";

/// The reason that the user reads for a call whose requirements failed with `message`:
/// the first sentence of the rule that its `needs` break, or `None` for any other
/// failure, such as an input that does not match the schema, which is no refusal.
pub(crate) fn invalid_needs(message: &str) -> Option<String> {
    message.strip_prefix(INVALID_NEEDS).map(brief).filter(|reason| !reason.is_empty())
}

/// What the model reads for a call whose `needs` name something that this machine does
/// not have, such as a desktop with no socket: the lead of needs that break a rule, then
/// `reason`, so the row reads as refused with `reason`.
pub fn unmet_needs(reason: &str) -> String {
    format!("{INVALID_NEEDS}{reason}")
}

/// What the model reads when the engine refuses a call: every reason that refused it,
/// each naming the path and its class, without the number of a rule
/// ([`Reason::for_model`]).
pub(crate) fn denial(tool: &str, decision: &Decision) -> String {
    // NOTE: a part of a background job that no job may hold is no refusal of the
    // action: the model runs that part in the foreground, and the rest as a job.
    let job_parts: Vec<&str> = decision
        .deciding()
        .filter_map(|reason| match (&reason.subject, &reason.cause) {
            (Subject::JobPart { part, .. }, Cause::NotAsJob) => Some(part.as_str()),
            _ => None,
        })
        .collect();
    if !job_parts.is_empty() && job_parts.len() == decision.deciding().count() {
        let parts: Vec<String> = job_parts.iter().map(|part| format!("{part:?}")).collect();
        return format!(
            "The {tool} call did not start a job: {} cannot run as a job. Run that part in \
             the foreground, and the rest as a job.",
            parts.join(", ")
        );
    }
    if let Some(message) = declared_refusal(decision) {
        return message;
    }
    let reasons: Vec<String> =
        decision.deciding().map(|reason| reason.for_model().to_string()).collect();
    format!(
        "Permission denied for the {tool} call: {}. Do not try to reach the same target \
         another way; tell the user what you needed instead.",
        reasons.join("; ")
    )
}

/// What the model reads when only the rules of a declared call of `auto` refuse it
/// (efr's r014 plan, 3.2, 3.7 and 3.9), each text as the plan gives it: a need that efr
/// cannot use or serve in the sandbox, a privileged program with no `needs.outside`,
/// and a delete of a tree that only the user may give up. `None` when another reason
/// refuses the call too.
fn declared_refusal(decision: &Decision) -> Option<String> {
    let mut texts: Vec<String> = Vec::new();
    let mut trees: Vec<String> = Vec::new();
    let mut if_empty: Vec<String> = Vec::new();
    for reason in decision.deciding() {
        match (&reason.cause, &reason.subject) {
            (Cause::NeedError { text }, _) => add(&mut texts, text.clone()),
            (Cause::NeedsOutside { program }, _) => {
                add(&mut texts, efr_permissions::needs_outside_text(program));
            }
            // NOTE: with a value the line may delete a narrower path; the model names
            // that path with no variable.
            (Cause::GuardedDelete, Subject::CriticalDelete { delete }) if delete.empty => {
                add(&mut if_empty, delete.target.to_string());
            }
            (Cause::GuardedDelete, Subject::CriticalDelete { delete }) => {
                add(&mut trees, delete.target.to_string());
            }
            _ => return None,
        }
    }
    if !if_empty.is_empty() {
        texts.push(format!(
            "efr did not run this line: when a variable or a substitution in it is empty, it \
             deletes {}. Write the path that you mean with no variable.",
            if_empty.join(", ")
        ));
    }
    if !trees.is_empty() {
        let line = decision.reasons().iter().find_map(|reason| match &reason.subject {
            Subject::Command { line, .. } => Some(line.as_str()),
            _ => None,
        });
        texts.push(format!(
            "efr did not run this line: it deletes {}, which only the user may give up. Do \
             not try it another way. If the user wants it, they run the command in their own \
             shell: {}",
            trees.join(", "),
            line.unwrap_or_default()
        ));
    }
    (!texts.is_empty()).then(|| texts.join(" "))
}

/// Adds `item` to `list` when it is not there yet.
fn add(list: &mut Vec<String>, item: String) {
    if !list.contains(&item) {
        list.push(item);
    }
}

#[cfg(test)]
mod tests;
