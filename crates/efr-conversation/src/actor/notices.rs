//! Job notices in the actor (efr's auto spec, section 3.18, phase C): which turn takes
//! each notice, and when a notice starts a turn of its own (a wake turn).
//!
//! A notice never enters a running turn and is never a prompt or a steer. It waits
//! until a turn starts: the next turn that a prompt starts takes it into its first
//! message, after the prompt. When the conversation is idle, a notice starts a wake
//! turn, within these limits:
//!
//! - the job's turn is known to this actor and was no wake turn of the depth
//!   [`wake::MAX_WAKE_DEPTH`]: a job of a prompt's turn wakes, a job of that wake turn
//!   wakes once more, so that the model can report its end, and a job of the second
//!   wake turn never wakes, so a chain of wake turns always ends;
//! - the model did not stop the job (it read the output in the tool result);
//! - `jobs.max_wakes_per_hour` of the conversation and the daemon-wide limit
//!   (`Toolbox::wake_allowed`) allow one more.
//!
//! The wake turn runs in the mode of the newest turn that a prompt started (or of the
//! job's turn when no prompt came since), so outside `auto` its calls ask as usual.
//!
//! A notice that could not start a turn records `job_notice_held` once, with the
//! reason, and rides in the next turn. One turn takes every waiting notice, up to the
//! limits of [`wake::take_notices`].

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use efr_protocol::{Event, HeldReason, JobId, Mode, Origin, Seq, TurnSettings, WakeLimitOf};
use efr_store::Batch;

use super::ConversationActor;
use crate::JobNoticeInput;
use crate::exit::TurnExits;
use crate::turn::{TurnEnd, TurnKind, TurnSpec};
use crate::wake::{self, WakeWindow};

/// How a job's turn ran, for the job's notices.
#[derive(Debug, Clone)]
struct JobStart {
    origin: Origin,
    mode: Mode,
    cwd: PathBuf,
    /// Where that turn is in its chain of wake turns: 0 when a prompt started it.
    depth: u8,
}

/// Why a notice started no turn, as its `job_notice_held` records it: the reason, and
/// for an hourly limit which one held it and its number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Hold {
    reason: HeldReason,
    limit: Option<u32>,
    limit_of: Option<WakeLimitOf>,
}

impl Hold {
    /// The hold of an hourly limit: `limit` of the conversation or of the daemon. A
    /// limit of 0 never lets a notice start a turn, so it holds as `wakes_off`, and its
    /// words name the key that is 0, not a number that is reached.
    fn limit(limit_of: WakeLimitOf, limit: u32) -> Self {
        let (reason, limit) = if limit == 0 {
            (HeldReason::WakesOff, None)
        } else {
            (HeldReason::WakeLimit, Some(limit))
        };
        Hold { reason, limit, limit_of: Some(limit_of) }
    }
}

impl From<HeldReason> for Hold {
    fn from(reason: HeldReason) -> Self {
        Hold { reason, limit: None, limit_of: None }
    }
}

/// The notices of the conversation's jobs, and what decides whether one wakes it.
#[derive(Debug, Default)]
pub(super) struct Notices {
    /// The turn of each job that a turn of this actor started.
    starts: HashMap<JobId, JobStart>,
    /// The notices that no turn took yet, oldest first.
    waiting: Vec<JobNoticeInput>,
    /// The notices of `waiting` that recorded `job_notice_held`, by their source.
    held: HashSet<Seq>,
    /// The wake turns of the last hour.
    window: WakeWindow,
    /// The mode of the newest turn that a prompt started.
    newest_prompt: Option<Mode>,
    /// The counts of the newest wake turn, until a prompt starts a turn.
    carried: Option<TurnExits>,
}

impl Notices {
    /// Notices whose wake turns of the last hour began at `starts`, and whose waiting
    /// notices of the events `held` recorded `job_notice_held` before a restart.
    pub(super) fn seeded(starts: Vec<jiff::Timestamp>, held: Vec<Seq>) -> Self {
        Notices {
            window: WakeWindow::new(starts),
            held: held.into_iter().collect(),
            ..Notices::default()
        }
    }

    /// Keeps `notice` until a turn takes it.
    pub(super) fn arrived(&mut self, notice: JobNoticeInput) {
        self.waiting.push(notice);
    }

    /// Gives a turn that a prompt starts the notices that wait.
    pub(super) fn take_for_prompt(&mut self, spec: &mut TurnSpec) {
        spec.notices = wake::take_notices(&mut self.waiting);
        spec.more_notices = self.waiting.len();
        self.forget_held(&spec.notices);
        // NOTE: a person started this turn: the counts of the wake turns start again.
        self.carried = None;
    }

    /// Notes what the turn of `spec` that ended with `end` tells about jobs: how it ran,
    /// for the notices of the jobs it started, and the notices it did not take.
    pub(super) fn ended(&mut self, spec: &TurnSpec, end: &mut TurnEnd) {
        let wake = spec.is_wake();
        let depth = spec.wake_depth();
        if let Some(mode) = end.settings.as_ref().map(|settings| settings.mode) {
            for job in &end.jobs {
                self.starts.insert(
                    job.id.clone(),
                    JobStart { origin: spec.origin, mode, cwd: end.cwd.clone(), depth },
                );
            }
            if !wake {
                self.newest_prompt = Some(mode);
            }
        }
        self.carried = wake.then(|| end.exits.carried());
        let mut untaken = std::mem::take(&mut end.untaken);
        untaken.append(&mut self.waiting);
        self.waiting = untaken;
    }

    /// Forgets the held marks of `taken`, the notices that a turn took. A mark of a
    /// notice that has not arrived yet, as after a restart, stays.
    fn forget_held(&mut self, taken: &[JobNoticeInput]) {
        for notice in taken {
            self.held.remove(&notice.source_seq);
        }
    }

    /// Why `notice` cannot start a turn on its own, whatever the limits; `None` when
    /// it can.
    fn alone(&self, notice: &JobNoticeInput) -> Option<HeldReason> {
        if !notice.wakes {
            return Some(HeldReason::DaemonRestart);
        }
        match self.starts.get(&notice.job.id) {
            // NOTE: a job whose turn this actor did not run started before efrd
            // restarted; its notice never wakes.
            None => Some(HeldReason::DaemonRestart),
            Some(start) if start.depth >= wake::MAX_WAKE_DEPTH => Some(HeldReason::WakeTurnJob),
            Some(_) => None,
        }
    }
}

impl ConversationActor {
    /// Starts a wake turn for the waiting notices when the conversation is idle and the
    /// limits allow it; else records `job_notice_held` once for each notice that could
    /// not start one. A turn, a compaction, an undo or a queued prompt goes first: the
    /// notices then ride in the next turn.
    pub(super) async fn wake_if_idle(&mut self) {
        if self.busy() || !self.queue.is_empty() || self.notices.waiting.is_empty() {
            return;
        }
        let mut held: Vec<(JobId, Seq, Hold)> = Vec::new();
        let mut wakeable: Vec<JobStart> = Vec::new();
        for notice in &self.notices.waiting {
            // NOTE: the model that stopped the job read its output in the tool result,
            // and a job that efrd stopped because full mode went off must not start a
            // turn of the mode that the user took away; the notice rides in the next
            // turn with no held record, which would name the wrong reason.
            if self.notices.held.contains(&notice.source_seq) || notice.stopped_quietly() {
                continue;
            }
            match self.notices.alone(notice) {
                Some(reason) => {
                    held.push((notice.job.id.clone(), notice.source_seq, reason.into()));
                }
                None => {
                    if let Some(start) = self.notices.starts.get(&notice.job.id) {
                        wakeable.push(start.clone());
                    }
                }
            }
        }
        let started = match self.wake_reason(&wakeable) {
            Ok(Some(spec)) => {
                self.notices.window.record(self.shared.deps.clock.now());
                Some(spec)
            }
            Ok(None) => None,
            Err(hold) => {
                for notice in &self.notices.waiting {
                    let seq = notice.source_seq;
                    if !self.notices.held.contains(&seq) && self.notices.alone(notice).is_none() {
                        held.push((notice.job.id.clone(), seq, hold));
                    }
                }
                None
            }
        };
        self.record_held(held).await;
        if let Some(mut spec) = started {
            spec.notices = wake::take_notices(&mut self.notices.waiting);
            spec.more_notices = self.notices.waiting.len();
            self.notices.forget_held(&spec.notices);
            self.queue.push_front(spec);
            self.start_next();
        }
    }

    /// The wake turn for notices of the jobs of `wakeable`, `None` when there is none,
    /// or which limit holds them.
    fn wake_reason(&mut self, wakeable: &[JobStart]) -> Result<Option<TurnSpec>, Hold> {
        let Some(first) = wakeable.first() else {
            return Ok(None);
        };
        let config = self.shared.config.current();
        let own = config.max_wakes_per_hour;
        if own == 0 {
            return Err(Hold::limit(WakeLimitOf::Conversation, own));
        }
        let start = wakeable.iter().map(|start| start.mode).min().unwrap_or(first.mode);
        let mode = wake::wake_mode(start, self.notices.newest_prompt, first.origin);
        // NOTE: the turn resolves these settings when it starts, as a prompt's turn
        // does; a value that cannot work then fails the turn, which the user sees. The
        // model and the effort are the conversation's newest pick (`sticky.rs`), not
        // the ones of the job's turn: the user may have switched since.
        let settings = TurnSettings { mode: Some(mode), ..TurnSettings::default() };
        let now = self.shared.deps.clock.now();
        let conversation_id = self.conversation_id();
        // NOTE: the daemon-wide limit is asked last and only when the conversation's own
        // limit allows: its yes counts a start for all conversations.
        if !self.notices.window.allows(now, own) {
            return Err(Hold::limit(WakeLimitOf::Conversation, own));
        }
        if let Err(limit) = self.shared.deps.toolbox.wake_allowed(conversation_id) {
            return Err(Hold::limit(WakeLimitOf::Daemon, limit));
        }
        Ok(Some(TurnSpec {
            turn_id: self.new_turn_id(),
            text: String::new(),
            origin: first.origin,
            context: None,
            last_command: None,
            recent_commands: Vec::new(),
            sent_at: now,
            settings,
            kind: TurnKind::Wake {
                cwd: first.cwd.clone(),
                depth: wake::next_depth(wakeable.iter().map(|start| start.depth)),
            },
            notices: Vec::new(),
            more_notices: 0,
            carried: self.notices.carried.clone(),
            attachments: Vec::new(),
            mode_pick: None,
        }))
    }

    /// Records `job_notice_held` for each of `held`, and marks them held.
    async fn record_held(&mut self, held: Vec<(JobId, Seq, Hold)>) {
        if held.is_empty() {
            return;
        }
        let conversation_id = self.conversation_id();
        let mut batch = Batch::new();
        for (job_id, source_seq, Hold { reason, limit, limit_of }) in held {
            self.notices.held.insert(source_seq);
            let held = Event::JobNoticeHeld { job_id, source_seq, reason, limit, limit_of };
            batch = batch.event(conversation_id, held);
        }
        if let Err(error) = self.shared.deps.writer.append(batch).await {
            tracing::warn!(error = %error, "a held job notice could not be recorded");
        }
    }
}
