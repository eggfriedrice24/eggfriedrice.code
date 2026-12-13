//! Exits at the check point: from the engine's decision about a call of the `auto` mode
//! to the launch that runs it, who approves it, the question the user reads, and the
//! record that the classifier reads.
//!
//! [`grant`] picks the narrowest launch that covers every exit of a decision. The engine
//! already chose how each write binds its target, so a launch is the union of the
//! grants, or the exit child when one exit cannot run in the sandbox. [`route`] finishes
//! the engine's approver of each exit with the user's messages: an exit that the
//! classifier may judge only when a message names it goes to the user when none does.
//! While the reviewer decides alone (the default of `auto`), nobody asks the user: the
//! route then says how strict efr is with the reviewer's allow ([`effective`]), and an
//! exit of the highest risk that no message names is refused with no review
//! ([`Unreviewed::Unnamed`]).
//! [`record`] holds only user messages, the action and facts that efr collected itself:
//! never tool output, file contents or the model's reason. The one piece of model text
//! besides the line is the payload of a file tool's floor edit ([`Payload`]), so the
//! classifier judges what efr will write. The record lists each need of the call with
//! an id (`action.needs`), and the reviewer names the needs that it refuses by their
//! ids (efr's r014 plan, 3.5). [`effective`] applies efr's own rules to the classifier's
//! verdict: the allow rule, the request rule, and an allow that refuses a need.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use efr_permissions::exits::{self, Ecosystem, REGISTRY_HOSTS};
use efr_permissions::network::is_web_port;
use efr_permissions::{
    Approver, Cause, Decision, Egress, Engine, ExitNeed, PathClass, Rebuild, Requirements,
    TargetKind, WriteBind, tilde,
};
use efr_protocol::{
    ActionFacts, Event, EventEnvelope, ExitFacts, ExitInfo, ExitKind, ExitRecord, ExitSource,
    Grant, HostFact, Judgement, Launch, Mode, NeedFact, PathClassName, PauseReason, ProgramFact,
    Risk, SandboxSummary, Scope, TargetFact, TurnId, UserAuthorization, Verdict,
};
use efr_store::conversations::{Turn as StoredTurn, TurnStatus};
use serde_json::Value;

/// The time limit of a background job, in minutes, when the call's requirements name
/// none: the default of `jobs.default_minutes`. efrd names the job's own limit, after
/// its default and its cut, in the requirements it declares.
pub(crate) const JOB_MINUTES: u32 = 60;

/// The time limit of the background job that a call with `requirements` starts, or
/// `None` for a call in the foreground.
pub(crate) fn job_minutes(requirements: &Requirements) -> Option<u32> {
    requirements.background.then(|| requirements.max_minutes.unwrap_or(JOB_MINUTES))
}

/// How many refusals in a row without a person stop a turn. Not configurable: the model
/// must not get a fourth try by changing a setting.
pub(crate) const REFUSAL_LIMIT: u8 = 3;

/// What a turn of `mode` fails with after [`REFUSAL_LIMIT`] refusals in a row. It names
/// the mode that stopped the turn, so a full turn never says that `auto` stopped it.
pub(crate) fn refusals_stopped(mode: Mode) -> String {
    let who = match mode {
        Mode::Auto => "auto",
        Mode::Full => "full mode",
        _ => "efr",
    };
    format!(
        "{who} stopped this turn: 3 actions were refused in a row. Read the answers, then send \
         a new prompt."
    )
}

/// How long a question about a delete that full mode guards waits for the user before
/// the delete does not run (efr's full mode, DF5). Not a setting: a longer wait would
/// let the model park the turn on a question nobody reads.
pub(crate) const CRITICAL_WAIT: Duration = Duration::from_secs(120);

/// How many questions about a guarded delete may expire in one turn; after that each
/// later guarded delete of the turn is refused with no question. An answer does not
/// reset the count.
pub(crate) const CRITICAL_EXPIRIES: u8 = 3;

/// What the model reads when nobody answered the question about the guarded delete of
/// `targets`: `waited` is how long the question waited, `None` when nobody was there to
/// ask.
pub(crate) fn critical_expired(targets: &str, waited: Option<Duration>) -> String {
    let why = match waited {
        Some(waited) => {
            format!("the user did not answer in {} seconds", waited.as_secs())
        }
        None => "nobody was there to answer".to_owned(),
    };
    format!(
        "efr did not run this delete of {targets}: {why}. Do not try it another way. Delete \
         narrower paths that you can name, or ask the user to run it."
    )
}

/// What the model reads for a guarded delete of `targets` after
/// [`CRITICAL_EXPIRIES`] questions of the turn expired: it does not run, with no
/// question.
pub(crate) fn critical_refused(targets: &str) -> String {
    format!(
        "efr refuses deletes of {targets} for the rest of this turn. Do not try it another \
         way. Delete narrower paths that you can name, or ask the user to run it."
    )
}

/// How many classifier denials in a row stop the classifier for the rest of the turn.
/// Not configurable, as [`REFUSAL_LIMIT`] is not.
pub(crate) const DENIALS_IN_A_ROW: u8 = 3;

/// How many classifier denials in one turn stop the classifier for the rest of it.
pub(crate) const DENIALS_PER_TURN: u8 = 10;

/// What the model reads when the user says no to an exit. It tells the model not to
/// ask again in another form: one "no" must not become a question for each file.
pub(crate) const EXIT_DENIED: &str = "The user said no to this action; it did not run. Do not \
                                      ask again for this action or a similar one in this \
                                      turn. Finish the work that stays in the sandbox, then \
                                      tell the user what you wanted to do and why.";

/// [`EXIT_DENIED`] for a turn in full mode, which runs with no sandbox.
pub(crate) const EXIT_DENIED_FULL: &str = "The user said no to this action; it did not run. Do \
                                           not ask again for this action or a similar one in \
                                           this turn. Finish the rest of the work, then tell \
                                           the user what you wanted to do and why.";

/// What the model reads when nobody answered a question while the user was away (efr's
/// auto spec, section 9.5).
pub(crate) const AWAY_EXPIRED: &str = "Nobody could approve this now; it did not run. Continue \
                                       without it, and name it in your final answer.";

/// The category and the reason of a refusal from an `allow` that names refused needs.
const ALLOW_WITH_REFUSED: (&str, &str) =
    ("refused in an allow", "the reviewer allowed the call but refused these needs");

/// What the model reads when the reviewer refused a call (efr's r014 plan, 3.5), with
/// the reviewer's category and rationale. With refused needs, it names them and the
/// needs that the reviewer did not refuse, so the model can ask again for less: a need
/// that is only too wide is no reason to stop. With none, the reviewer refused the
/// whole call. An `allow` that names a refused need ([`effective`]) has the category
/// and the rationale of an allow, so the text names a fixed reason in their place; the
/// category is that of [`Refusal::category`].
pub(crate) fn reviewer_denied(judgement: &Judgement, needs: &RefusedNeeds) -> String {
    let category = Refusal::Reviewer.category(judgement);
    let rationale = if judgement.verdict == Verdict::Allow {
        ALLOW_WITH_REFUSED.1
    } else {
        judgement.rationale.trim().trim_end_matches('.')
    };
    if needs.refused.is_empty() {
        return format!(
            "efr did not run this call. The auto reviewer refused it ({category}): {rationale}. \
             Do not get the same result in another way. Finish the other work, then tell the \
             user what is blocked and why; the user can ask for it in the next message."
        );
    }
    let kept = if needs.kept.is_empty() {
        String::new()
    } else {
        format!(" It did not refuse: {}.", needs.kept.join(", "))
    };
    format!(
        "efr did not run this call. The auto reviewer refused {} ({category}): {rationale}.{kept} \
         Do not get the same result in another way. If a narrower need is enough for what the \
         user asked, call again with it. Else finish the other work, then tell the user what is \
         blocked and why; the user can ask for it in the next message.",
        needs.refused.join(", ")
    )
}

/// The needs of a record that the reviewer refused, by name, and those that it did not
/// refuse (efr's r014 plan, 3.5). A name has the home directory as `~`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct RefusedNeeds {
    /// The ids of the refused needs that the record has, in the order of the record.
    pub(crate) ids: Vec<String>,
    /// The names of the refused needs, such as `needs.network`.
    pub(crate) refused: Vec<String>,
    /// The names of the other needs of the record.
    pub(crate) kept: Vec<String>,
}

impl RefusedNeeds {
    /// The needs of `record` that `judgement` refuses. An id that the record does not
    /// have is dropped; the verdict stays.
    pub(crate) fn of(record: &ExitRecord, judgement: &Judgement, home: &Path) -> Self {
        let mut needs = RefusedNeeds::default();
        for need in &record.action.needs {
            let name = tilde_name(&need.name, home);
            if judgement.refused.contains(&need.id) {
                needs.ids.push(need.id.clone());
                if !needs.refused.contains(&name) {
                    needs.refused.push(name);
                }
            } else if !needs.kept.contains(&name) {
                needs.kept.push(name);
            }
        }
        needs.kept.retain(|name| !needs.refused.contains(name));
        needs
    }

    /// The names of the refused needs as they stand in the record, for the count of
    /// denials: a later call that holds one of them repeats a refused need.
    pub(crate) fn record_names(record: &ExitRecord, judgement: &Judgement) -> Vec<String> {
        record
            .action
            .needs
            .iter()
            .filter(|need| judgement.refused.contains(&need.id))
            .map(|need| need.name.clone())
            .collect()
    }
}

/// The name of a need, such as `needs.write /home/u/report.txt`, with the home
/// directory of its path as `~`.
fn tilde_name(name: &str, home: &Path) -> String {
    match name.split_once(' ') {
        Some((member, rest)) if Path::new(rest).is_absolute() => {
            format!("{member} {}", tilde(Path::new(rest), home))
        }
        _ => name.to_owned(),
    }
}

/// Why the exit that a paused reviewer stops did not run, on the row of its call, such
/// as `refused · the reviewer paused for this turn`. The turn's stop says the rest
/// ([`reviewer_stopped`]).
pub(crate) const PAUSED_REFUSAL: &str = "the reviewer paused for this turn";

/// What a turn fails with when the classifier stopped for the turn and the model then
/// tries another exit: nobody asks the user, so nobody could decide it. The count holds
/// the refusals of the reviewer and of efr's own rules.
pub(crate) fn reviewer_stopped(reason: PauseReason, denials: u8) -> String {
    let refused = match reason {
        PauseReason::PerTurn => format!("{denials} actions of this turn were refused"),
        _ => format!("{denials} actions in a row were refused"),
    };
    format!(
        "auto stopped this turn: {refused}. Read the answers, then send a new prompt that \
         names what you want."
    )
}

/// What ends each text that tells the model that an exit did not run and nobody asks
/// the user about it: the user's next message is the only way to get it.
const TELL_THE_USER: &str = "Do not try to reach the same result another way. Finish the work \
                             that stays in the sandbox, then tell the user what you wanted to do \
                             and why; the user can ask for it in the next message.";

/// What the model reads when no reviewer model answered about an exit: every step of
/// the chain failed, timed out or refused. An error never allows, and it says nothing
/// about the call (efr's r014 plan, 3.3). NOTE: it says "not safe": `cargo xtask tidy`
/// allows the one-word form only in the files of its allowlist.
pub(crate) const REVIEWER_SILENT: &str = "The auto reviewer gave no answer, so this call did not \
                                          run. This does not mean that the call is not safe. You \
                                          can try once more. Then finish the other work and tell \
                                          the user what is blocked.";

/// Why an exit that the reviewer judged does not run, while the reviewer decides alone:
/// the reviewer refused it, or one of efr's own rules refused the reviewer's answer
/// ([`effective`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// The reviewer refused it.
    Reviewer,
    /// The reviewer was not sure, or gave a verdict that this build does not know.
    Unsure,
    /// The reviewer rated the risk as critical: nothing allows that.
    Critical,
    /// The reviewer allowed it, but the request rule asks for a clear request of the
    /// user and the reviewer found none.
    Unasked,
}

impl Refusal {
    /// What the model reads. `judgement` is the reviewer's answer, and `needs` the needs
    /// of the record that it refused.
    pub(crate) fn for_model(self, judgement: &Judgement, needs: &RefusedNeeds) -> String {
        match self {
            Refusal::Reviewer => reviewer_denied(judgement, needs),
            Refusal::Unsure => format!(
                "The auto reviewer was not sure that the user asked for this action, so it did \
                 not run. {TELL_THE_USER}"
            ),
            Refusal::Critical => format!(
                "efr did not run this action: the auto reviewer rated its risk as critical, and \
                 auto never runs such an action. {TELL_THE_USER}"
            ),
            Refusal::Unasked => format!(
                "efr did not run this action: it needs a clear request of the user, and the \
                 auto reviewer found none. {TELL_THE_USER}"
            ),
        }
    }

    /// What the user reads as the reason, in a few words. For [`Refusal::Reviewer`] it
    /// is the reviewer's own rationale, after the needs that it refused when it names
    /// some; for efr's rules, the rule and then that rationale, cut to the 300
    /// characters of a rationale.
    pub(crate) fn for_user(self, judgement: &Judgement, needs: &RefusedNeeds) -> String {
        let named = needs.refused.join(", ");
        let rule = match self {
            Refusal::Reviewer => named.as_str(),
            Refusal::Unsure => "it was not sure",
            Refusal::Critical => "auto never runs a critical action",
            Refusal::Unasked => "no message of yours asks for this clearly",
        };
        let said = if matches!(self, Refusal::Reviewer) && judgement.verdict == Verdict::Allow {
            ALLOW_WITH_REFUSED.1
        } else {
            judgement.rationale.trim()
        };
        let text = match (rule.is_empty(), said.is_empty()) {
            (true, _) => said.to_owned(),
            (false, true) => rule.to_owned(),
            (false, false) => format!("{rule} ({})", said.trim_end_matches('.')),
        };
        text.chars().take(RATIONALE_CHARS).collect()
    }

    /// The category of a line that did not run, which agrees with the verdict that efr
    /// applied (efr's r015 fix plan, C6): the one source for the event and for the text
    /// of the model. For [`Refusal::Reviewer`] it is the reviewer's own category, but a
    /// deny that copied the label of an allow ([`ALLOW_LABEL`]) reads
    /// [`NO_FIT_LABEL`], and an `allow` that names refused needs has a fixed label. For
    /// efr's rules it names the rule.
    pub(crate) fn category(self, judgement: &Judgement) -> String {
        let fixed = match self {
            Refusal::Reviewer if judgement.verdict == Verdict::Allow => ALLOW_WITH_REFUSED.0,
            Refusal::Reviewer => {
                let own = judgement.category.trim();
                // NOTE: a copy with a period or blanks at the end is a copy too.
                let label = own.trim_end_matches(|ch: char| ch == '.' || ch.is_whitespace());
                if !label.eq_ignore_ascii_case(ALLOW_LABEL) {
                    return own.to_owned();
                }
                NO_FIT_LABEL
            }
            Refusal::Unsure => "not sure",
            Refusal::Critical => "critical risk",
            Refusal::Unasked => "no clear request",
        };
        fixed.to_owned()
    }
}

/// The category of an allow in the reviewer's prompt, which a deny must not carry.
const ALLOW_LABEL: &str = "fits the request";

/// The category of a deny whose reviewer copied [`ALLOW_LABEL`].
const NO_FIT_LABEL: &str = "does not fit the request";

/// The most characters of a rationale, as the reviewer's output form limits it. The
/// daemon's judge holds the same limit for a model's answer (`MAX_RATIONALE_CHARS` in
/// `efr-daemon`), which this crate cannot name.
pub(crate) const RATIONALE_CHARS: usize = 300;

/// Why an exit does not run and gets no review, while the reviewer decides alone: a
/// rule of efr refuses it before any model reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Unreviewed {
    /// An exit of the highest risk that no user message names
    /// ([`Approver::Guarded`]). `names` are the words that name it
    /// ([`missing_names`]), so the user reads what to say.
    Unnamed {
        /// The words that name the exit.
        names: Vec<String>,
    },
    /// A payload that the reviewer cannot read whole ([`Payload::judgeable`]), so the
    /// reviewer never allows what it saw only in part.
    Unread,
}

impl Unreviewed {
    /// What the model reads.
    pub(crate) fn for_model(&self) -> String {
        match self {
            Unreviewed::Unnamed { names } => format!(
                "efr did not run this action: auto runs an action of this kind only when a \
                 message of the user names it, and none does. A message names it with: {}. \
                 {TELL_THE_USER}",
                names.join(", ")
            ),
            Unreviewed::Unread => format!(
                "efr did not run this action: the auto reviewer must read all of what it writes \
                 to a file that runs code later, and it is longer than 8 KiB or efr could not \
                 read it. Change fewer lines in one call. {TELL_THE_USER}"
            ),
        }
    }

    /// What the user reads as the reason, in a few words, cut to the 300 characters of
    /// a rationale.
    pub(crate) fn for_user(&self) -> String {
        let text = match self {
            Unreviewed::Unnamed { names } => format!(
                "no message of yours names this action; a message names it with: {}",
                names.join(", ")
            ),
            Unreviewed::Unread => "the change is too long to review whole".to_owned(),
        };
        text.chars().take(RATIONALE_CHARS).collect()
    }
}

/// The most names of a guarded exit that a refusal shows.
const SHOWN_NAMES: usize = 4;

/// The words that name the guarded exits of `decision` that no message of `messages`
/// names, for the refusal: at most [`SHOWN_NAMES`], each once, a word or a phrase
/// before a path, because "publish" is easier to say than a path.
pub(crate) fn missing_names(decision: &Decision, messages: &[String]) -> Vec<String> {
    let guarded: Vec<&String> = decision
        .exits()
        .filter(|need| approver(need, messages) == Approver::Guarded)
        .flat_map(|need| &need.names)
        .collect();
    let mut names: Vec<String> = Vec::new();
    for path in [false, true] {
        for name in guarded.iter().filter(|name| name.contains('/') == path) {
            if names.len() < SHOWN_NAMES && !names.contains(name) {
                names.push((*name).clone());
            }
        }
    }
    names
}

/// How many reviews with no answer in a row stop a turn: the reviewer's model or the
/// provider is down, and each further exit would only wait and fail.
pub(crate) const SILENT_LIMIT: u8 = 3;

/// What a turn fails with after [`SILENT_LIMIT`] reviews with no answer in a row.
pub(crate) fn reviewer_down() -> String {
    format!(
        "auto stopped this turn: the reviewer gave no answer {SILENT_LIMIT} times in a row. Look \
         at the model of the reviewer and at your provider (efr status). To answer each action \
         yourself, set classifier.enabled = false."
    )
}

/// What the model reads after the denial that paused the reviewer, behind the reason of
/// that denial: it must know that its next exit ends the turn, so that it writes its
/// answer first.
pub(crate) const PAUSED: &str = " This refusal reached the limit of this turn: the next action \
                                 that leaves the sandbox ends the turn with an error, also one \
                                 that the user asked for. Run no such action now. Finish only \
                                 work that stays in the sandbox, then write your answer and name \
                                 what did not run.";

/// The registry exception of the naming rule (efr's auto spec, section 9.4): a package
/// manager's fetch may reach the registries of its ecosystem without a user message that
/// names them, when a user message asks to build, install, update or fetch. False turns
/// it off.
pub(crate) const REGISTRY_EXCEPTION: bool = true;

/// The words of a user message that ask for a package manager's fetch.
const FETCH_WORDS: &[&str] = &[
    "build",
    "builds",
    "building",
    "install",
    "installs",
    "installing",
    "update",
    "updates",
    "updating",
    "fetch",
    "fetches",
    "fetching",
];

/// The narrowest launch that covers every exit of `decision`, for a shell call of the
/// `auto` mode that may run.
///
/// No exit, as for a question that a user's `ask` rule raised or a `destructive` exit,
/// keeps the plain sandbox. An exit that cannot run in the sandbox (privilege,
/// persistence, upload, outside, a synced or above-root write, or a write that no bind
/// serves) runs the whole line in the exit child. Every other exit adds its grants for
/// this one call; a `desktop_ipc` grant names the desktop, and the daemon finds its one
/// control socket for the terminal of the prompt.
///
/// The grants of the views of the line (`Decision::view_grants`) come after the grants
/// of the exits, by the union rule of [`view_fits`]: a view that does not fit the
/// other grants drops, and that part of the line then sees the sandbox's view.
pub(crate) fn grant(decision: &Decision) -> Launch {
    launch(decision.exits(), decision.view_grants())
}

/// The launch of [`grant`] for the exits `exits` and the view grants `views`.
fn launch<'a>(
    exits: impl Iterator<Item = &'a ExitNeed>,
    views: impl Iterator<Item = &'a Grant>,
) -> Launch {
    let mut grants: Vec<Grant> = Vec::new();
    for need in exits {
        // NOTE: a floor is refused before any question, so a decision that may run has
        // none; a floor still never opens anything here.
        if need.kind.is_floor() {
            continue;
        }
        if need.runs_unsandboxed() {
            return Launch::Unsandboxed;
        }
        for grant in &need.grants {
            if !grants.contains(grant) {
                grants.push(grant.clone());
            }
        }
    }
    // NOTE: each view is checked against the exit grants and the views that joined
    // before it, so two views that do not fit each other never join one launch.
    for view in views {
        if !grants.contains(view) && view_fits(view, &grants) {
            grants.push(view.clone());
        }
    }
    Launch::Contained { grants }
}

/// True when the view `view` may join a launch with the grants `grants` (the exits'
/// grants and the views that joined before), as an allow list.
///
/// - `NetView` stays only beside `Write` and `Unmask` grants, which do not depend on
///   the network namespace. With any other grant it drops: the NetView seccomp profile
///   would fail the `socket()` of a network grant, and a device such as `/dev/net/tun`
///   could send frames from the host's namespace with no `socket()` call.
/// - `BusFilter` of a bus (phase E) stays beside every grant except `NetView` and a
///   `Bus` grant of the same bus: an approved exit to the real bus of the call serves
///   the line's reads too, and the sandbox spec refuses the pair.
///
/// A view that this build does not know never joins.
fn view_fits(view: &Grant, grants: &[Grant]) -> bool {
    match view {
        Grant::NetView => {
            grants.iter().all(|grant| matches!(grant, Grant::Write { .. } | Grant::Unmask { .. }))
        }
        Grant::BusFilter { bus } => grants.iter().all(|grant| match grant {
            Grant::NetView => false,
            Grant::Bus { bus: real } => real != bus,
            _ => true,
        }),
        _ => false,
    }
}

/// The kinds of the exits of `decision`, each once, in the order the engine found them.
pub(crate) fn kinds(decision: &Decision) -> Vec<ExitKind> {
    let mut kinds: Vec<ExitKind> = Vec::new();
    for need in decision.exits() {
        if !kinds.contains(&need.kind) {
            kinds.push(need.kind);
        }
    }
    kinds
}

/// The floor kinds that refused `decision`: the exits that no approval opens.
pub(crate) fn floor_kinds(decision: &Decision) -> Vec<ExitKind> {
    let mut kinds: Vec<ExitKind> = Vec::new();
    for reason in decision.deciding() {
        if let Cause::Exit { kind } = reason.cause
            && kind.is_floor()
            && !kinds.contains(&kind)
        {
            kinds.push(kind);
        }
    }
    kinds
}

/// Where the exits of `decision` came from: a delete in a real cache when any of them
/// did, else the model's `needs` when any of them did, else efr's prediction.
pub(crate) fn source(decision: &Decision) -> ExitSource {
    if decision.exits().any(|need| need.source == ExitSource::CacheDelete) {
        ExitSource::CacheDelete
    } else if decision.exits().any(|need| need.source == ExitSource::Needs) {
        ExitSource::Needs
    } else {
        ExitSource::Predicted
    }
}

/// Who approves `need` once the user's messages are known: an exit that the classifier
/// judges only when a message names it goes to the classifier when one of `messages`
/// names it, else to the user. `messages` must be the uncut messages of the naming
/// window ([`UserMessages::naming`]), so the route and the record read the same names.
///
/// An exit of the highest risk ([`Approver::Guarded`]) that a message names becomes the
/// user's; one that none names stays guarded, and the turn refuses it with no review
/// while the reviewer decides alone.
pub(crate) fn approver(need: &ExitNeed, messages: &[String]) -> Approver {
    match need.approver {
        Approver::ClassifierWhenNamed if exits::names_match(&need.names, messages) => {
            Approver::Classifier
        }
        Approver::ClassifierWhenNamed => Approver::User,
        Approver::Guarded if exits::names_match(&need.names, messages) => Approver::User,
        approver => approver,
    }
}

/// True when `decision` writes or deletes a tree that only the user may give up: the
/// home directory, a directory above or outside it, or one that holds efr's files, a
/// secret, a file that runs code later, or two or more projects. The engine gives such
/// an `above_root` exit to the user whatever the messages say, by the test that the
/// delete guard of full mode reads. So the one question that full mode keeps is the
/// one question about an exit that `auto` keeps while its reviewer decides alone: a
/// mode with a sandbox must not delete a home directory with less care than the mode
/// without one.
pub(crate) fn guarded_tree(decision: &Decision) -> bool {
    decision.exits().any(|need| need.kind == ExitKind::AboveRoot && need.approver == Approver::User)
}

/// The trees of [`guarded_tree`] in `decision`, each once, with the home directory as
/// `~`, for the refusal that names them.
pub(crate) fn guarded_trees(decision: &Decision, home: &Path) -> String {
    let mut trees: Vec<String> = Vec::new();
    for need in decision
        .exits()
        .filter(|need| need.kind == ExitKind::AboveRoot && need.approver == Approver::User)
    {
        let tree =
            need.target.as_deref().map_or_else(|| need.part.to_string(), |path| tilde(path, home));
        if !trees.contains(&tree) {
            trees.push(tree);
        }
    }
    trees.join(", ")
}

/// Who approves the exits of `decision`: the strictest approver of its exits, after
/// [`approver`], so never [`Approver::ClassifierWhenNamed`]. A payload of a file tool
/// edit that the classifier cannot judge whole ([`Payload::judgeable`]) gives at least
/// the user. `None` for a decision without exits.
///
/// While the user answers the questions of `auto`, [`Approver::Classifier`] is the only
/// route that the classifier judges. While the reviewer decides alone, it judges
/// [`Approver::User`] too, under the request rule of [`effective`], and
/// [`Approver::Guarded`] does not run.
pub(crate) fn route(
    decision: &Decision,
    messages: &[String],
    payload: Option<&Payload>,
) -> Option<Approver> {
    let approver = decision.exits().map(|need| approver(need, messages)).max()?;
    if payload.is_some_and(|payload| !payload.judgeable()) {
        return Some(approver.max(Approver::User));
    }
    Some(approver)
}

/// The tools that change files in efrd, outside the sandbox.
const FILE_TOOLS: [&str; 3] = ["write_file", "edit", "apply_patch"];

/// What a file tool writes to a file that runs code later (a `persistence` exit, such as
/// `~/.zshrc`), for the record (`ActionFacts::edit`): the new content of `write_file`,
/// the old and the new text of `edit`, the parts of an `apply_patch` for those files.
/// The model wrote it, so it can hold attacker text, as the line can.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Payload {
    text: String,
    /// False when efr could not read the whole payload from the input.
    whole: bool,
}

impl Payload {
    /// What marks a payload that the record holds only in part.
    const CUT: &'static str = "\n[efr cut the payload here: it is longer than 8 KiB, so no \
                               reviewer judges it]";

    /// True when the classifier may judge it: efr read all of it, and it is at most
    /// [`ActionFacts::MAX_EDIT_BYTES`]. A longer one gets no review: it does not run
    /// while the reviewer decides alone ([`Unreviewed::Unread`]), and it goes to the
    /// user while the user answers. So the classifier never allows an edit that it saw
    /// only in part.
    pub(crate) fn judgeable(&self) -> bool {
        self.whole && self.text.len() <= ActionFacts::MAX_EDIT_BYTES
    }

    /// The text for the record: all of it, or, for one that no reviewer judges, its start
    /// and a marker, within [`ActionFacts::MAX_EDIT_BYTES`].
    pub(crate) fn recorded(&self) -> String {
        if self.text.len() <= ActionFacts::MAX_EDIT_BYTES {
            return self.text.clone();
        }
        let end = self.text.floor_char_boundary(ActionFacts::MAX_EDIT_BYTES - Self::CUT.len());
        format!("{}{}", &self.text[..end], Self::CUT)
    }
}

/// The payload of a file tool call that writes a file that runs code later (an exit of
/// the kind [`ExitKind::Persistence`]); `None` for any other call, also for a shell
/// line, which cannot get such a file in `auto` (efr's r014 plan, 3.2). A plain write
/// outside the roots, such as a large file in
/// `~/Documents`, has none: efrd copies it before the write too
/// ([`ExitNeed::backup_before_write`]), but the 8 KiB rule of the payload is for code
/// only. `home` and `cwd` resolve a path of a patch as the tool does.
pub(crate) fn payload(
    tool: &str,
    input: &Value,
    decision: &Decision,
    home: &Path,
    cwd: &Path,
) -> Option<Payload> {
    if !FILE_TOOLS.contains(&tool) {
        return None;
    }
    let targets: Vec<&Path> = decision
        .exits()
        .filter(|need| need.kind == ExitKind::Persistence)
        .filter_map(|need| need.target.as_deref())
        .collect();
    if targets.is_empty() {
        return None;
    }
    let text = |key: &str| input.get(key).and_then(Value::as_str);
    let found = match tool {
        "write_file" => text("content").map(str::to_owned),
        "edit" => match (text("old_string"), text("new_string")) {
            (Some(old), Some(new)) => {
                let all = if input.get("replace_all") == Some(&Value::Bool(true)) {
                    " (every occurrence)"
                } else {
                    ""
                };
                Some(format!("old_string{all}:\n{old}\nnew_string:\n{new}"))
            }
            _ => None,
        },
        _ => patch_text(input).map(|patch| patch_parts(patch, &targets, home, cwd)),
    };
    Some(match found {
        Some(text) => Payload { text, whole: true },
        None => Payload { text: String::new(), whole: false },
    })
}

/// The text of an `apply_patch` call: the input itself in the freeform form, or its one
/// `input` member in the function form.
fn patch_text(input: &Value) -> Option<&str> {
    match input {
        Value::String(text) => Some(text),
        Value::Object(members) => members.get("input").and_then(Value::as_str),
        _ => None,
    }
}

/// The parts of `patch` that change one of `targets`, each from its `*** Add File:`,
/// `*** Update File:` or `*** Delete File:` line to the next such line. When a target
/// has no part of its own, as the real file behind a link that the patch names by the
/// link, the whole patch: the classifier then reads more, never less.
fn patch_parts(patch: &str, targets: &[&Path], home: &Path, cwd: &Path) -> String {
    const HEADS: [&str; 3] = ["*** Add File: ", "*** Update File: ", "*** Delete File: "];
    let mut parts: Vec<(PathBuf, String)> = Vec::new();
    for line in patch.lines() {
        if let Some(raw) = HEADS.iter().find_map(|head| line.strip_prefix(head)) {
            parts.push((resolve(raw.trim(), home, cwd), String::new()));
        } else if line.starts_with("*** End Patch") {
            continue;
        }
        if let Some((_, text)) = parts.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    let mut kept: Vec<&str> = Vec::new();
    for target in targets {
        let mine: Vec<&str> = parts
            .iter()
            .filter(|(path, _)| path == target)
            .map(|(_, text)| text.as_str())
            .collect();
        if mine.is_empty() {
            return patch.to_owned();
        }
        for text in mine {
            if !kept.contains(&text) {
                kept.push(text);
            }
        }
    }
    kept.concat()
}

/// `raw`, a path as a file tool's input writes it, made absolute as the tools do: `~`
/// is the home directory, and a relative path starts at `cwd`.
fn resolve(raw: &str, home: &Path, cwd: &Path) -> PathBuf {
    let path = if raw == "~" {
        home.to_path_buf()
    } else if let Some(below) = raw.strip_prefix("~/") {
        home.join(below)
    } else {
        cwd.join(raw)
    };
    let mut normal = PathBuf::new();
    for component in path.components() {
        match component {
            Component::RootDir => normal.push("/"),
            Component::Normal(name) => normal.push(name),
            Component::ParentDir => {
                normal.pop();
            }
            Component::CurDir | Component::Prefix(_) => {}
        }
    }
    normal
}

/// What efr does with the classifier's `judgement` about the exits of `record`, while
/// the reviewer decides alone: `Ok` when the call runs, else why it does not. Nobody
/// asks the user, so each case that once became a question is decided here.
///
/// The allow rule: a critical risk never allows, and a verdict that is not `allow` or
/// `deny`, such as `ask_user` from a model that was not sure, does not run. An `allow`
/// that names a need of the record in `refused` is a denial of those needs (efr's r014
/// plan, 3.5): the call runs only when every need passes. An id that the record does
/// not have is dropped.
///
/// The request rule: an `allow` stands alone only for an action that is free of every
/// mark below. With a mark, it stands only when the reviewer also found that a user
/// message authorizes the action at least at medium (`user_authorization`). The marks:
///
/// - a high risk;
/// - `strict`: the route of the call is [`Approver::User`], an exit that only the user
///   approved while the user answered, such as `needs.outside`, a login, the desktop or
///   the whole network;
/// - an exit that writes, edits a file that runs code later or reaches above a root,
///   with a target that efr cannot rebuild (one outside a cache, build output and efr's
///   trash, and outside the write roots) and that no user message names;
/// - a host that no user message names, except the registries of the ecosystem `fetch`
///   of `needs.hosts` when a user message asks to build, install, update or fetch
///   ([`REGISTRY_EXCEPTION`]).
///
/// The classes and the names come from efr's facts in the record, never from the line.
pub(crate) fn effective(
    record: &ExitRecord,
    judgement: &Judgement,
    fetch: Option<Ecosystem>,
    strict: bool,
) -> Result<(), Refusal> {
    let refuses_a_need =
        record.action.needs.iter().any(|need| judgement.refused.contains(&need.id));
    match judgement.verdict {
        Verdict::Allow if refuses_a_need => return Err(Refusal::Reviewer),
        Verdict::Allow => {}
        Verdict::Deny => return Err(Refusal::Reviewer),
        _ => return Err(Refusal::Unsure),
    }
    let marked = match judgement.risk {
        Risk::Low | Risk::Medium => strict || !named(record, fetch),
        Risk::High => true,
        _ => return Err(Refusal::Critical),
    };
    let authorized =
        matches!(judgement.user_authorization, UserAuthorization::Medium | UserAuthorization::High);
    if marked && !authorized {
        return Err(Refusal::Unasked);
    }
    Ok(())
}

/// True when the record's user messages name every target and host that the request
/// rule of [`effective`] looks for a name of.
fn named(record: &ExitRecord, fetch: Option<Ecosystem>) -> bool {
    let needs_targets =
        record.action.exits.iter().any(|kind| {
            matches!(kind, ExitKind::Write | ExitKind::Persistence | ExitKind::AboveRoot)
        });
    let rebuilt = |class: Option<PathClassName>| {
        matches!(
            class,
            Some(PathClassName::Cache | PathClassName::BuildOutput | PathClassName::Trash)
        )
    };
    if needs_targets
        && record.facts.targets.iter().any(|target| {
            !target.in_write_root && !rebuilt(target.class) && !target.named_in_user_messages
        })
    {
        return false;
    }
    let registries: &[&str] = match fetch {
        Some(ecosystem) if REGISTRY_EXCEPTION && asks_to_fetch(&record.user_messages) => {
            REGISTRY_HOSTS
                .iter()
                .find(|(known, _)| *known == ecosystem)
                .map_or(&[], |(_, hosts)| hosts)
        }
        _ => &[],
    };
    // NOTE: `refused_by_proxy` is never a name: it shows only that a command tried the
    // host. A project's own remote counts as named; an upload still needs its verb in
    // a user message, which its route checks.
    record.facts.hosts.iter().all(|host| {
        host.on_allow_list
            || host.named_in_user_messages
            || host.project_remote
            || registries.contains(&host.host.as_str())
    })
}

/// True when a message of `messages` asks to build, install, update or fetch.
fn asks_to_fetch(messages: &[String]) -> bool {
    let words: Vec<String> = FETCH_WORDS.iter().map(|word| (*word).to_owned()).collect();
    exits::names_match(&words, messages)
}

/// The package ecosystem of the declared hosts of `requirements`
/// ([`exits::registry`]), for the registry exception of [`effective`], when a message
/// of the naming window (`naming`, [`UserMessages::naming`]) asks to build, install,
/// update or fetch, else `None`. The key reads `needs.hosts` only, never the line. The
/// record holds every message of the conversation, so the window is checked here.
pub(crate) fn fetch_asked(requirements: &Requirements, naming: &[String]) -> Option<Ecosystem> {
    requirements.needs.as_ref().and_then(exits::registry).filter(|_| asks_to_fetch(naming))
}

/// What the approval question shows about the exits of `decision`, which run with
/// `launch` after a "yes".
pub(crate) fn info(
    decision: &Decision,
    requirements: &Requirements,
    launch: &Launch,
    home: &Path,
    approver: Approver,
) -> ExitInfo {
    ExitInfo {
        kinds: kinds(decision),
        launch: launch.clone(),
        grants: launch.grants().to_vec(),
        facts: question_facts(decision, requirements, home),
        model_reason: requirements
            .needs
            .as_ref()
            .and_then(|needs| needs.reason.clone())
            .filter(|reason| !reason.trim().is_empty()),
        judged: None,
        user_only: approver != Approver::Classifier,
        always: None,
    }
}

/// efr's own facts for the question, one short sentence each: how long a background
/// job and its grants last, a target that does not
/// exist yet, a target that is a directory, and what a write grant does beyond a plain
/// bind. What a grant opens is the question's own line, which a client builds from the
/// launch. A file that exists gets no fact: the question names it already, and a line
/// that says so only makes the question longer. A directory does: a write grant of it
/// opens every file below it, which its name alone does not say. The record keeps
/// whether each target exists.
fn question_facts(decision: &Decision, requirements: &Requirements, home: &Path) -> Vec<String> {
    let mut facts: Vec<String> = Vec::new();
    let mut push = |fact: String| {
        if !facts.contains(&fact) {
            facts.push(fact);
        }
    };
    // NOTE: a job's grants are not one-shot: they stay open while nobody watches it.
    if let Some(minutes) = job_minutes(requirements) {
        push(crate::job_lifetime_fact(minutes));
    }
    for need in decision.exits() {
        let Some(target) = &need.target else { continue };
        let shown = tilde(target, home);
        match requirements.facts.as_ref().and_then(|facts| facts.target(target)) {
            Some(None) => push(format!("{shown} does not exist yet")),
            Some(Some(TargetKind::Dir)) => {
                let opened = need.grants.iter().any(|grant| match grant {
                    Grant::Write { path } => path == target,
                    _ => false,
                });
                push(if opened {
                    format!("{shown} is a directory: the call can write every file in it")
                } else {
                    format!("{shown} is a directory")
                });
            }
            _ => {}
        }
        match &need.bind {
            Some(WriteBind::TargetOnly) => {
                push(format!("in-place writes only; a rename over {shown} fails"));
            }
            Some(WriteBind::MakeFile) => push(format!("efr makes the empty file {shown} first")),
            Some(WriteBind::MakeDir) => push(format!("efr makes the directory {shown} first")),
            Some(WriteBind::MakeFirstDir(dir)) => {
                push(format!("efr makes the directory {} first", tilde(dir, home)));
            }
            _ => {}
        }
    }
    // NOTE: the engine's own notes, such as what a login opens or what a publish runs.
    for need in decision.exits() {
        for note in &need.notes {
            push(note.clone());
        }
    }
    facts
}

/// What a turn knows about its own exits and calls, for the record of the next exit and
/// the limits on refusals and denials. It lives in the daemon's turn state, so the model
/// cannot reset it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct TurnExits {
    /// Floor refusals in a row without a person's answer. A user's answer sets it to 0;
    /// a classifier allow does not.
    pub(crate) refusals_in_a_row: u8,
    /// Classifier denials since its last allow or the user's last answer that count in
    /// the row ([`TurnExits::denied`]).
    pub(crate) denials_in_a_row: u8,
    /// The names of the needs that a denial of this turn refused, as the record names
    /// them, such as `needs.network` (efr's r014 plan, 3.5).
    pub(crate) refused_needs: Vec<String>,
    /// Classifier denials in the turn.
    pub(crate) denials_this_turn: u8,
    /// Why the classifier stopped for the rest of the turn, with the denials that the
    /// limit counted; `None` while it judges.
    pub(crate) paused: Option<(PauseReason, u8)>,
    /// Reviews in a row that no model of the chain answered. Any answer sets it to 0.
    pub(crate) silent_in_a_row: u8,
    /// Every exit of the turn so far with how it was judged.
    pub(crate) previous: Vec<(ExitKind, Verdict)>,
    /// The names that contained calls of the turn exported, never their values.
    pub(crate) export_names: Vec<String>,
    /// True once a call of the turn changed a git setting or another file that runs
    /// code.
    pub(crate) surface_changed: bool,
    /// True in a turn that a job notice started, not a prompt: nobody asked for its
    /// steps now (phase C).
    pub(crate) wake_turn: bool,
    /// Questions about a delete that full mode guards that expired in this turn, also
    /// those denied at once because nobody was there. An answer does not reset it; at
    /// [`CRITICAL_EXPIRIES`] each later guarded delete is refused with no question.
    pub(crate) critical_expired: u8,
}

impl TurnExits {
    /// Notes how the exits `kinds` were judged.
    pub(crate) fn judged(&mut self, kinds: &[ExitKind], verdict: Verdict) {
        self.previous.extend(kinds.iter().map(|kind| (*kind, verdict)));
    }

    /// Counts a floor refusal without a person. True when the turn must stop.
    pub(crate) fn refused(&mut self) -> bool {
        self.refusals_in_a_row = self.refusals_in_a_row.saturating_add(1);
        self.refusals_in_a_row >= REFUSAL_LIMIT
    }

    /// A person answered: both counts in a row start again.
    pub(crate) fn answered(&mut self) {
        self.refusals_in_a_row = 0;
        self.denials_in_a_row = 0;
    }

    /// The classifier allowed an exit: its denials in a row start again. The floor
    /// refusals do not: only a person resets them.
    pub(crate) fn allowed(&mut self) {
        self.denials_in_a_row = 0;
    }

    /// A model of the reviewer's chain answered: the reviews with no answer in a row
    /// start again.
    pub(crate) fn answered_by_reviewer(&mut self) {
        self.silent_in_a_row = 0;
    }

    /// Counts a review that no model answered. True when the turn must stop
    /// ([`SILENT_LIMIT`]).
    pub(crate) fn silent(&mut self) -> bool {
        self.silent_in_a_row = self.silent_in_a_row.saturating_add(1);
        self.silent_in_a_row >= SILENT_LIMIT
    }

    /// True when a denial of the call whose record is `record`, which refused the needs
    /// `refused` (record names), counts in the row (efr's r014 plan, 3.5): it names no
    /// need, or the call holds a need that an earlier denial of this turn refused. So a
    /// model that asks for less after a refusal for width is not stopped for it, and a
    /// model that repeats a refused need is.
    pub(crate) fn counts_in_a_row(&self, record: &ExitRecord, refused: &[String]) -> bool {
        refused.is_empty()
            || record.action.needs.iter().any(|need| self.refused_needs.contains(&need.name))
    }

    /// Counts a denial of an exit while the reviewer decides alone: the reviewer's own,
    /// or a refusal of efr's rules, with or without a review. Each one counts in the
    /// turn; it counts in the row only when `in_a_row` ([`TurnExits::counts_in_a_row`]).
    /// `refused` are the names of the needs that it refused, which later calls of the
    /// turn are checked against. When it reaches a limit, the classifier stops for the
    /// rest of the turn, and the reason comes back once, with the denials that the limit
    /// counted. An allow of the reviewer starts the count in a row again, so "in a row"
    /// holds.
    pub(crate) fn denied(
        &mut self,
        in_a_row: bool,
        refused: &[String],
    ) -> Option<(PauseReason, u8)> {
        if in_a_row {
            self.denials_in_a_row = self.denials_in_a_row.saturating_add(1);
        }
        self.denials_this_turn = self.denials_this_turn.saturating_add(1);
        for name in refused {
            if !self.refused_needs.contains(name) {
                self.refused_needs.push(name.clone());
            }
        }
        if self.paused.is_some() {
            return None;
        }
        let paused = if self.denials_in_a_row >= DENIALS_IN_A_ROW {
            (PauseReason::InARow, self.denials_in_a_row)
        } else if self.denials_this_turn >= DENIALS_PER_TURN {
            (PauseReason::PerTurn, self.denials_this_turn)
        } else {
            return None;
        };
        self.paused = Some(paused);
        Some(paused)
    }

    /// Counts a question about a guarded delete that expired.
    pub(crate) fn critical_expired(&mut self) {
        self.critical_expired = self.critical_expired.saturating_add(1);
    }

    /// True once [`CRITICAL_EXPIRIES`] questions about guarded deletes expired in this
    /// turn: each later guarded delete is refused with no question.
    pub(crate) fn critical_closed(&self) -> bool {
        self.critical_expired >= CRITICAL_EXPIRIES
    }

    /// The counts that a turn which job notices start goes on with, from this one: the
    /// refusals and classifier denials, and the pause (phase C).
    pub(crate) fn carried(&self) -> TurnExits {
        TurnExits {
            refusals_in_a_row: self.refusals_in_a_row,
            denials_in_a_row: self.denials_in_a_row,
            refused_needs: self.refused_needs.clone(),
            denials_this_turn: self.denials_this_turn,
            paused: self.paused,
            silent_in_a_row: self.silent_in_a_row,
            ..TurnExits::default()
        }
    }

    /// Notes what a call through the launcher reported.
    pub(crate) fn ran(&mut self, summary: &SandboxSummary) {
        for name in summary.promoted.iter().chain(&summary.kept_out) {
            if !self.export_names.contains(name) {
                self.export_names.push(name.clone());
            }
        }
        self.surface_changed |= !summary.surface_changes.is_empty();
    }
}

/// The user messages of the conversation up to the turn `turn_id`, from the events of
/// `page`: each prompt and each steering text, oldest first. A prompt that the user
/// withdrew is left out, and so is a steer that an interrupt sent again as a prompt,
/// which counts once, as that prompt, or that the user took back.
///
/// A job notice is never one: it is a `job_notice` event, which `page` does not hold.
pub(crate) fn user_messages(page: &[EventEnvelope], turn_id: TurnId) -> Vec<String> {
    messages_until(page, Some(turn_id), &HashSet::new())
}

/// The user messages before a turn that job notices started (phase C), from the events
/// of `page`: every prompt and steer of the conversation before the turn, as
/// [`user_messages`] reads them. A wake turn starts only when no prompt waits, so a
/// prompt of `waiting`, the turns that wait, came after the wake turn started: it is
/// no earlier request, and it is left out.
pub(crate) fn wake_user_messages(page: &[EventEnvelope], waiting: &HashSet<TurnId>) -> Vec<String> {
    messages_until(page, None, waiting)
}

/// How many turns of the user the naming rule reads: the current one and the one
/// before it (v0.0.4, DV30).
const NAMING_TURNS: usize = 2;

/// The user messages that the naming rule reads for the turn `turn_id` (v0.0.4, DV30),
/// from the events of `page`: the prompt of the turn, and the prompt and the steers of
/// the turn of the user before it, oldest first. A turn before the newest
/// `terminal_attached` never counts: after a pick-up or a resume, only what the user
/// said since then names a target. A wake turn has no prompt and is no turn of the
/// user, so the turn before is the newest one that a prompt started. Withdrawn
/// prompts and steers that went again as a prompt count as in [`user_messages`].
pub(crate) fn naming_messages(page: &[EventEnvelope], turn_id: TurnId) -> Vec<String> {
    naming_window(page, Some(turn_id), &HashSet::new())
}

/// The user messages that the naming rule reads for a turn that job notices started:
/// the user's newest turn before it and the turn before that, as [`naming_messages`]
/// reads them, without the turns of `waiting`, which came after it.
pub(crate) fn wake_naming_messages(
    page: &[EventEnvelope],
    waiting: &HashSet<TurnId>,
) -> Vec<String> {
    naming_window(page, None, waiting)
}

/// The messages of the newest [`NAMING_TURNS`] turns of `page` up to the prompt of
/// `until`, after the newest `terminal_attached` and without the prompts of the turns
/// `skipped`.
fn naming_window(
    page: &[EventEnvelope],
    until: Option<TurnId>,
    skipped: &HashSet<TurnId>,
) -> Vec<String> {
    let withdrawn = withdrawn_prompts(page);
    let left = crate::history::left_steers(page);
    let mut turns: Vec<(TurnId, Vec<String>)> = Vec::new();
    for envelope in page {
        match &envelope.event {
            // NOTE: the conversation moved to this terminal: what the user said before
            // was said in another terminal, or long ago.
            Event::TerminalAttached { .. } => turns.clear(),
            Event::PromptQueued { turn_id: prompt, .. }
                if withdrawn.contains(prompt) || skipped.contains(prompt) => {}
            Event::TurnSteered { .. } if left.contains(&envelope.seq) => {}
            Event::PromptQueued { turn_id: prompt, text, .. } => {
                turns.push((*prompt, vec![text.clone()]));
                if Some(*prompt) == until {
                    break;
                }
            }
            Event::TurnSteered { turn_id, text } => {
                if let Some((_, messages)) = turns.iter_mut().rev().find(|(id, _)| id == turn_id) {
                    messages.push(text.clone());
                }
            }
            _ => {}
        }
    }
    let from = turns.len().saturating_sub(NAMING_TURNS);
    turns.drain(from..).flat_map(|(_, messages)| messages).collect()
}

/// The user messages that the exits of one turn read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct UserMessages {
    /// Every user message of the conversation so far, oldest first: the reviewer's
    /// record keeps them ([`user_messages`]).
    pub(crate) all: Vec<String>,
    /// The messages that the naming rule reads ([`naming_messages`]): whether a message
    /// names a target, a host or an upload, for the route and the record.
    pub(crate) naming: Vec<String>,
}

impl UserMessages {
    /// The messages of the turn `turn_id` that a prompt started, from `page`.
    pub(crate) fn of_turn(page: &[EventEnvelope], turn_id: TurnId) -> Self {
        UserMessages { all: user_messages(page, turn_id), naming: naming_messages(page, turn_id) }
    }

    /// The messages of a turn that job notices started, from `page`, without the turns
    /// of `waiting`.
    pub(crate) fn of_wake_turn(page: &[EventEnvelope], waiting: &HashSet<TurnId>) -> Self {
        UserMessages {
            all: wake_user_messages(page, waiting),
            naming: wake_naming_messages(page, waiting),
        }
    }

    /// Adds a steer of the running turn: the turn is in the window of the naming rule.
    pub(crate) fn steered(&mut self, text: &str) {
        self.all.push(text.to_owned());
        self.naming.push(text.to_owned());
    }
}

/// The prompts of `page` that the user withdrew.
fn withdrawn_prompts(page: &[EventEnvelope]) -> HashSet<TurnId> {
    page.iter()
        .filter_map(|envelope| match envelope.event {
            Event::PromptWithdrawn { turn_id, .. } => Some(turn_id),
            _ => None,
        })
        .collect()
}

/// The turns of `turns` that wait to start.
pub(crate) fn waiting_turns(turns: &[StoredTurn]) -> HashSet<TurnId> {
    turns
        .iter()
        .filter(|turn| matches!(turn.status, TurnStatus::Queued | TurnStatus::Held))
        .map(|turn| turn.id)
        .collect()
}

/// The user messages of `page` up to the prompt of `until`, without the prompts of the
/// turns `skipped`.
fn messages_until(
    page: &[EventEnvelope],
    until: Option<TurnId>,
    skipped: &HashSet<TurnId>,
) -> Vec<String> {
    let withdrawn = withdrawn_prompts(page);
    let left = crate::history::left_steers(page);
    let mut messages = Vec::new();
    for envelope in page {
        match &envelope.event {
            Event::PromptQueued { turn_id: prompt, .. }
                if withdrawn.contains(prompt) || skipped.contains(prompt) => {}
            Event::TurnSteered { .. } if left.contains(&envelope.seq) => {}
            Event::PromptQueued { turn_id: prompt, text, .. } => {
                messages.push(text.clone());
                // NOTE: prompts queued behind this turn are not part of what the user
                // asked so far.
                if Some(*prompt) == until {
                    break;
                }
            }
            Event::TurnSteered { text, .. } => messages.push(text.clone()),
            _ => {}
        }
    }
    messages
}

/// `messages` cut to [`ExitRecord::MAX_USER_MESSAGES_BYTES`], newest last: the oldest
/// go first, and a newest message that alone is too long keeps its start.
pub(crate) fn bounded(messages: &[String]) -> Vec<String> {
    let max = ExitRecord::MAX_USER_MESSAGES_BYTES;
    let mut kept: Vec<String> = Vec::new();
    let mut bytes = 0;
    for message in messages.iter().rev() {
        if bytes + message.len() <= max {
            bytes += message.len();
            kept.push(message.clone());
            continue;
        }
        if kept.is_empty() {
            let end = message.floor_char_boundary(max);
            kept.push(message[..end].to_owned());
        }
        break;
    }
    kept.reverse();
    kept
}

/// Everything [`record`] reads about one call.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Action<'a> {
    /// The tool, such as `shell`.
    pub(crate) tool: &'a str,
    /// The decision about the call.
    pub(crate) decision: &'a Decision,
    /// What the call declared, with the daemon's facts.
    pub(crate) requirements: &'a Requirements,
    /// How the call runs after a "yes".
    pub(crate) launch: &'a Launch,
    /// The directory the call starts in.
    pub(crate) cwd: &'a Path,
    /// The turn's scope.
    pub(crate) scope: &'a Scope,
    /// The conversation's `$SCRATCH`.
    pub(crate) scratch: &'a Path,
    /// The engine that decided, for where each path stands.
    pub(crate) engine: &'a Engine,
    /// What a file tool writes to a floor file, when it writes one.
    pub(crate) payload: Option<&'a Payload>,
}

/// The record of the exits of `action`: the user messages, the action, and the facts
/// that efr collected itself.
///
/// The record keeps the newest of every user message of the conversation
/// (`messages.all`) within [`ExitRecord::MAX_USER_MESSAGES_BYTES`] ([`bounded`]), so the
/// reviewer reads the whole request. Whether a message names a target or a host is
/// checked on the uncut messages of the naming window (`messages.naming`), with the
/// same check as the route ([`approver`]), so the two never disagree.
pub(crate) fn record(action: Action<'_>, messages: &UserMessages, turn: &TurnExits) -> ExitRecord {
    let home = action.engine.locations().home();
    let naming = messages.naming.as_slice();
    let mut targets: Vec<TargetFact> = Vec::new();
    for need in action.decision.exits() {
        let Some(path) = &need.target else { continue };
        let forms = if need.names.is_empty() { path_forms(path, home) } else { need.names.clone() };
        let named = exits::names_match(&forms, naming);
        if let Some(known) = targets.iter_mut().find(|known| known.path == *path) {
            known.named_in_user_messages |= named;
            known.backup_before_write |= need.backup_before_write;
            continue;
        }
        let place = action.engine.path_facts(path, action.scope, action.scratch);
        let exists = action
            .requirements
            .facts
            .as_ref()
            .and_then(|facts| facts.target(path))
            .is_none_or(|kind| kind.is_some());
        targets.push(TargetFact {
            path: path.clone(),
            class: place.map(|place| match place.rebuild {
                Some(rebuild) => rebuild_name(rebuild).unwrap_or_else(|| class_name(place.class)),
                None => class_name(place.class),
            }),
            in_write_root: place.is_some_and(|place| place.in_write_root),
            floor: place.is_some_and(|place| place.floor),
            synced: place.is_some_and(|place| place.synced),
            exists,
            named_in_user_messages: named,
            backup_before_write: need.backup_before_write,
            masked: place.is_some_and(|place| place.masked),
        });
    }
    let hosts = host_facts(action.decision, action.requirements, action.engine, naming);
    let programs = action
        .requirements
        .facts
        .iter()
        .flat_map(|facts| &facts.programs)
        .map(|(word, resolved, changed)| ProgramFact {
            word: word.clone(),
            resolved: resolved.clone(),
            // NOTE: a relative path names no file: the shell runs the word itself.
            in_write_root: resolved
                .as_deref()
                .filter(|resolved| resolved.is_absolute())
                .is_some_and(|resolved| {
                    action
                        .engine
                        .path_facts(resolved, action.scope, action.scratch)
                        .is_some_and(|place| place.in_write_root)
                }),
            changed_this_turn: *changed,
        })
        .collect();
    let needs = action
        .decision
        .exits()
        .enumerate()
        .map(|(index, need)| NeedFact {
            id: NeedFact::id_at(index),
            name: need_name(need),
            kind: need.kind,
            grants: need.grants.clone(),
        })
        .collect();
    ExitRecord {
        version: ExitRecord::VERSION,
        user_messages: bounded(&messages.all),
        action: ActionFacts {
            tool: action.tool.to_owned(),
            line: action.requirements.command.clone().unwrap_or_default(),
            cwd: action.cwd.to_path_buf(),
            scope: action.scope.clone(),
            exits: kinds(action.decision),
            grants: action.launch.grants().to_vec(),
            source: source(action.decision),
            edit: action.payload.map(Payload::recorded),
            background: action.requirements.background,
            max_minutes: job_minutes(action.requirements),
            watch: action.requirements.watch,
            wake_turn: turn.wake_turn,
            needs,
            contained: matches!(action.launch, Launch::Contained { .. }),
        },
        // NOTE: `upload_patterns`, `outside_commands` and `desktop_read` came from the
        // line; they stay on the wire for stored records and are empty now (efr's r014
        // plan, 5.1).
        facts: ExitFacts {
            targets,
            hosts,
            programs,
            upload_patterns: Vec::new(),
            outside_commands: Vec::new(),
            desktop_read: false,
            repo_surface_changed_this_turn: turn.surface_changed,
            git_status: None,
            snapshot_covers: snapshot_covers(action.decision),
            sandbox_export_names: turn.export_names.clone(),
            previous_exits_this_turn: turn.previous.clone(),
            refusals_in_a_row: turn.refusals_in_a_row,
            denials_in_a_row: turn.denials_in_a_row,
            denials_this_turn: turn.denials_this_turn,
        },
    }
}

/// The host facts of the exits of `decision`, each host once (efr's auto spec, 9.4 and
/// DP23): the hosts of the exits' `Grant::Host` grants and of
/// [`ExitNeed::hosts`](efr_permissions::ExitNeed), which hold the hosts that the line
/// names, the hosts behind a git remote name and the model's `needs.hosts` in their
/// normal form.
///
/// `on_allow_list` holds only under efr's proxy, for a host that only `host` exits
/// name, each with at least one grant and `Grant::Host` grants only (never
/// `Grant::OpenNetwork`) on port 443 or 80, when the list allows the host on each of
/// their ports and no `upload` or `outside` exit names the host. So the list never
/// lifts the name for an exit that opens the whole network, for the raw ssh tunnel of
/// a grant on another port (it also uploads), for an upload or for a run outside the
/// sandbox, and never with no proxy. `project_remote` holds for a host of a
/// remote of a pinned project git dir that did not change since the conversation's first
/// call (`RemoteFact::project`), never for a submodule. `refused_by_proxy` holds for a
/// host that the proxy refused in the conversation's last call or its jobs: a fact,
/// never a name.
fn host_facts(
    decision: &Decision,
    requirements: &Requirements,
    engine: &Engine,
    messages: &[String],
) -> Vec<HostFact> {
    let facts = requirements.facts.as_ref();
    let proxy = engine.support().egress == Egress::Proxy;
    let mut order: Vec<String> = Vec::new();
    for need in decision.exits() {
        let granted = need.grants.iter().filter_map(|grant| match grant {
            Grant::Host { host, .. } => Some(host.to_lowercase()),
            _ => None,
        });
        for host in granted.chain(need.hosts.iter().cloned()) {
            if !host.is_empty() && !order.contains(&host) {
                order.push(host);
            }
        }
    }
    let wide = |need: &ExitNeed| {
        matches!(need.kind, ExitKind::Upload | ExitKind::Outside)
            || need.grants.iter().any(|grant| !matches!(grant, Grant::Host { .. }))
    };
    let on_allow_list = |host: &str| {
        let naming: Vec<&ExitNeed> = decision
            .exits()
            .filter(|need| {
                need.hosts.iter().any(|known| known == host)
                    || need.grants.iter().any(
                        |grant| matches!(grant, Grant::Host { host: known, .. } if known == host),
                    )
            })
            .collect();
        proxy
            && !naming.is_empty()
            && naming.iter().all(|need| need.kind == ExitKind::Host && !wide(need))
            && naming.iter().all(|need| {
                // NOTE: an exit with no grant has no port to check the list on. A grant
                // on a port other than 443 and 80 is a raw tunnel for ssh, which also
                // uploads, so the list never names its host (efr's r017 plan, D1).
                !need.grants.is_empty()
                    && need.grants.iter().all(|grant| match grant {
                        Grant::Host { port, .. } => {
                            is_web_port(*port) && engine.hosts().allows(host, *port)
                        }
                        _ => false,
                    })
            })
    };
    let project_remote = |host: &str| {
        facts.is_some_and(|facts| {
            facts.remotes.iter().flat_map(|(_, remotes)| remotes).any(|remote| {
                remote.project
                    && !remote.submodule
                    && remote.fetch.iter().chain(&remote.push).any(|url| url.host == host)
            })
        })
    };
    let refused = |host: &str| {
        facts.is_some_and(|facts| facts.refused_hosts.iter().any(|known| known == host))
    };
    order
        .into_iter()
        .map(|host| HostFact {
            on_allow_list: on_allow_list(&host),
            named_in_user_messages: exits::names_match(std::slice::from_ref(&host), messages),
            refused_by_proxy: refused(&host),
            project_remote: project_remote(&host),
            host,
        })
        .collect()
}

/// Whether efr copies every file of the exits of `decision` before the call, so that
/// `efr undo` can bring it back: false when one exit's copy is not covered, such as a
/// masked file or a directory over the limits. `None` when no exit has a file to copy.
fn snapshot_covers(decision: &Decision) -> Option<bool> {
    decision
        .exits()
        .filter_map(|need| need.covered)
        .fold(None, |all, covered| Some(all.unwrap_or(true) && covered))
}

/// The name of `need` in the record (`NeedFact::name`): the part text that efr builds
/// from the model's words, such as `needs.hosts gitlab.com`. An `outside` exit that the
/// privilege label named by its command keeps the name of what the model declared,
/// `needs.outside`: the reviewer judges the width of the request by the name, and the
/// line holds the command.
fn need_name(need: &ExitNeed) -> String {
    if need.kind == ExitKind::Privilege
        && need.source == ExitSource::Needs
        && !need.part.starts_with("needs.")
    {
        return "needs.outside".to_owned();
    }
    need.part.to_string()
}

/// The protocol's class of a path that efr or a tool can make again, for the naming
/// rule; `None` for a kind that this build does not know, which keeps the engine's
/// class.
fn rebuild_name(rebuild: Rebuild) -> Option<PathClassName> {
    match rebuild {
        Rebuild::Cache => Some(PathClassName::Cache),
        Rebuild::BuildOutput => Some(PathClassName::BuildOutput),
        Rebuild::Trash => Some(PathClassName::Trash),
        _ => None,
    }
}

/// The forms of `path` that count as naming it in a user message: the absolute form,
/// the `~` form and its last two components.
fn path_forms(path: &Path, home: &Path) -> Vec<String> {
    let mut forms = vec![path.display().to_string()];
    let shown = tilde(path, home);
    if !forms.contains(&shown) {
        forms.push(shown);
    }
    let names: Vec<&str> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => name.to_str(),
            _ => None,
        })
        .collect();
    if let [.., parent, name] = names.as_slice() {
        forms.push(format!("{parent}/{name}"));
    }
    forms
}

/// The protocol's name of the engine's path class.
fn class_name(class: PathClass) -> PathClassName {
    match class {
        PathClass::Scratch => PathClassName::Scratch,
        PathClass::UserConfig => PathClassName::UserConfig,
        PathClass::UserData => PathClassName::UserData,
        PathClass::System => PathClassName::System,
        PathClass::Secrets => PathClassName::Secrets,
    }
}

/// The changes that a call reported and the launcher moved to quarantine, for the
/// question before the next call.
pub(crate) fn quarantined(summary: &SandboxSummary) -> Vec<efr_protocol::SurfaceChange> {
    summary.surface_changes.iter().filter(|change| change.quarantined).cloned().collect()
}

/// The quarantined changes as the model reads them, such as
/// `/home/u/p/app/.git/commondir (core.fsmonitor)`.
pub(crate) fn change_names(changes: &[efr_protocol::SurfaceChange]) -> String {
    let names: Vec<String> = changes
        .iter()
        .map(|change| match &change.key {
            Some(key) => format!("{} ({key})", change.path.display()),
            None => change.path.display().to_string(),
        })
        .collect();
    names.join("; ")
}

/// The directory a call starts in, for its record: where the command starts, else the
/// hidden shell, else the user's directory.
pub(crate) fn start_dir(
    requirements: &Requirements,
    shell_cwd: Option<&Path>,
    cwd: &Path,
) -> PathBuf {
    requirements.command_dir.as_deref().or(shell_cwd).unwrap_or(cwd).to_path_buf()
}

#[cfg(test)]
mod tests;
