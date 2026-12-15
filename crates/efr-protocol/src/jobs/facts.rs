//! The facts of a job row (v0.0.17): what a client needs to write the row of a job
//! event, and the plain text of that row.
//!
//! efrd writes the plain text of a notice line with [`JobFacts::plain`], and each
//! client builds its painted row from the same facts, so the words of a job row have
//! one source. A `job_notice` carries the facts of its source event, because a view
//! that follows the turn of the notice never sees that older event.

use std::path::Path;
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{HeldReason, JobId, JobState, JobStopBy, WakeLimitOf};
use crate::{Event, FLOOR_CREATED, SurfaceChange};

/// The facts of the row of one job event: its end, a batch of matched lines, a send that
/// the sandbox refused, or a notice that waits.
///
/// On the wire an object with a `kind` member: `ended`, `matched`, `refused` or `held`.
/// A kind that this build does not know reads as `unknown`, which has no row.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum JobFacts {
    /// The job ended (`job_ended`).
    Ended {
        /// The job.
        job_id: JobId,
        /// How it ended.
        state: JobState,
        /// The exit status of its command, when it exited.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i32>,
        /// Who or what stopped it. Absent for a job that ended by itself.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        stopped_by: Option<JobStopBy>,
        /// How long the job ran, in seconds.
        #[serde(default)]
        ran_secs: u64,
        /// The first line of its command ([`command_line`](crate::command_line)).
        /// Absent from an efrd before v0.0.17.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        command: Option<String>,
        /// The git settings and other protected paths that the job changed. Absent when
        /// none.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        surface_changes: Vec<SurfaceChange>,
        /// True when at least one of those changes went to quarantine.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        quarantined: bool,
        /// True when processes of the job may still run: efr could not end them, or the
        /// job's launcher was lost.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        still_runs: bool,
    },
    /// Lines of the job's output matched its watch (`job_watch_matched`).
    Matched {
        /// The job.
        job_id: JobId,
        /// The first line of the batch. The job wrote it.
        line: String,
        /// How many lines the batch has, with `line`.
        lines: u32,
    },
    /// The sandbox refused a send of the running job to the network (`job_refused`).
    Refused {
        /// The job.
        job_id: JobId,
        /// The seconds from the job's start to the read that found the refusal.
        after_secs: u64,
        /// How often the kernel found no route for a send of the job up to that read.
        no_route: u32,
    },
    /// A notice of the job started no turn and waits for the next prompt
    /// (`job_notice_held`).
    Held {
        /// The job.
        job_id: JobId,
        /// Why no turn started.
        reason: HeldReason,
        /// The number of the limit that held it, for `wake_limit`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit: Option<u32>,
        /// Which limit held it, for `wake_limit` and `wakes_off`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        limit_of: Option<WakeLimitOf>,
    },
    /// A kind that this build does not know.
    #[serde(other)]
    Unknown,
}

impl JobFacts {
    /// The facts of the row of `event`: a `job_ended`, `job_watch_matched`,
    /// `job_refused` or `job_notice_held`, and the `facts` of a `job_notice`. `None`
    /// for each other event.
    pub fn of(event: &Event) -> Option<JobFacts> {
        match event {
            Event::JobEnded {
                job_id,
                state,
                exit_code,
                stopped_by,
                ran_secs,
                command,
                surface_changes,
                quarantined,
                survivors,
                launcher_lost,
                ..
            } => Some(JobFacts::Ended {
                job_id: job_id.clone(),
                state: *state,
                exit_code: *exit_code,
                stopped_by: *stopped_by,
                ran_secs: *ran_secs,
                command: command.clone(),
                surface_changes: surface_changes.clone(),
                quarantined: *quarantined,
                still_runs: *launcher_lost || !survivors.is_empty(),
            }),
            Event::JobWatchMatched { job_id, line, more, dropped, .. } => {
                Some(JobFacts::matched(job_id, line, more.len(), *dropped))
            }
            Event::JobRefused { job_id, after_secs, no_route } => Some(JobFacts::Refused {
                job_id: job_id.clone(),
                after_secs: *after_secs,
                no_route: *no_route,
            }),
            Event::JobNoticeHeld { job_id, reason, limit, limit_of, .. } => Some(JobFacts::Held {
                job_id: job_id.clone(),
                reason: *reason,
                limit: *limit,
                limit_of: *limit_of,
            }),
            Event::JobNotice { facts, .. } => facts.as_deref().cloned(),
            _ => None,
        }
    }

    /// The facts of a batch of matched lines of job `job_id`: its first line `line`,
    /// `more` lines after it in the event and `dropped` lines that it left out, as
    /// `job_watch_matched` and the batch at the end of `job_ended` carry them.
    pub fn matched(job_id: &JobId, line: &str, more: usize, dropped: u32) -> JobFacts {
        let more = u32::try_from(more).unwrap_or(u32::MAX);
        JobFacts::Matched {
            job_id: job_id.clone(),
            line: line.to_owned(),
            lines: more.saturating_add(dropped).saturating_add(1),
        }
    }

    /// The job of the row. `None` for a kind that this build does not know.
    pub fn job_id(&self) -> Option<&JobId> {
        match self {
            JobFacts::Ended { job_id, .. }
            | JobFacts::Matched { job_id, .. }
            | JobFacts::Refused { job_id, .. }
            | JobFacts::Held { job_id, .. } => Some(job_id),
            JobFacts::Unknown => None,
        }
    }

    /// True for the end of a job whose command failed: an exit code other than 0, or a
    /// job that failed to start or run. Its row has the mark `✗`, and its text ends with
    /// `· efr jobs`, where the output is.
    pub fn failed(&self) -> bool {
        matches!(self, JobFacts::Ended { state, exit_code, stopped_by, .. }
            if failed(*state, *exit_code, *stopped_by))
    }

    /// True for the end of a job that someone or a limit stopped: its row has the mark
    /// `■`.
    pub fn stopped(&self) -> bool {
        matches!(self, JobFacts::Ended { state, stopped_by, .. }
            if stopped_by.is_some() || matches!(state, JobState::Stopped | JobState::TimedOut))
    }

    /// The plain text of the row, with no mark, such as `job j3 ended after 4m 12s ·
    /// npm run build`, `job j4 ended after 42s  exit 101 · cargo test --workspace · efr
    /// jobs` or `job j7 waits for your next prompt · the hourly limit of all
    /// conversations (12) is reached`: the parts of [`words`](Self::words), whole.
    /// `elapsed` writes a running time, as `efr_stdx::text::elapsed` does: this crate
    /// reaches no other crate. A path below `home` reads `~/...`. Empty for a kind that
    /// this build does not know.
    pub fn plain(&self, elapsed: impl Fn(Duration) -> String, home: Option<&Path>) -> String {
        self.words(elapsed, home).joined("\u{b7}")
    }

    /// The words of the row in their parts, for a client that fits the row to its width
    /// part by part (LN7-Notices, LN8-Floor 2). `elapsed` and `home` as for
    /// [`plain`](Self::plain). A part that comes from a program, the line of a match or
    /// the command, is as the job wrote it: a client makes it safe to print.
    pub fn words(&self, elapsed: impl Fn(Duration) -> String, home: Option<&Path>) -> JobWords {
        match self {
            JobFacts::Ended {
                job_id,
                state,
                exit_code,
                stopped_by,
                ran_secs,
                command,
                surface_changes,
                quarantined,
                still_runs,
            } => {
                let ran = elapsed(Duration::from_secs(*ran_secs));
                let failed = failed(*state, *exit_code, *stopped_by);
                let stopped = *stopped_by == Some(JobStopBy::Guard);
                let guard = (stopped || !surface_changes.is_empty())
                    .then(|| GuardFound::of(surface_changes, *quarantined, stopped, home));
                JobWords {
                    head: format!("job {job_id} {}", end_words(*state, *stopped_by, &ran)),
                    exit: exit_code
                        .filter(|code| failed && *code != 0 && *state != JobState::Failed),
                    guard,
                    command: command.clone(),
                    still_runs: *still_runs,
                    output: failed,
                    ..JobWords::default()
                }
            }
            JobFacts::Matched { job_id, line, lines } => {
                let head = match lines {
                    0 | 1 => format!("job {job_id} matched: {line}"),
                    lines => format!(
                        "job {job_id} matched {lines} lines ({} not shown): {line}",
                        lines - 1
                    ),
                };
                JobWords { head, ..JobWords::default() }
            }
            JobFacts::Refused { job_id, after_secs, no_route } => {
                let refused = refused_tries(*no_route);
                let head = format!(
                    "job {job_id}: {after_secs} s after its start, {refused}; it still runs"
                );
                JobWords { head, ..JobWords::default() }
            }
            JobFacts::Held { job_id, reason, limit, limit_of } => JobWords {
                head: format!("job {job_id} waits for your next prompt"),
                reason: Some(reason.words(*limit, *limit_of, false)),
                ..JobWords::default()
            },
            JobFacts::Unknown => JobWords::default(),
        }
    }
}

/// The words of the row of a job event in their parts, in the order of the row
/// ([`JobFacts::words`]). [`joined`](Self::joined) writes them whole; a client that fits
/// a row to its width drops or cuts a part by its own rule, such as the end of the
/// command at a narrow width.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct JobWords {
    /// What happened, such as `job j3 ended after 4m 12s`, `job j2 stopped by you`,
    /// `job j3 stopped:`, `job j6 matched 20 lines (19 not shown): FAIL src/app.test.ts`
    /// or `job j7 waits for your next prompt`. Empty for a kind that this build does
    /// not know.
    pub head: String,
    /// The exit status of a command that failed, written `exit 101` after the head and
    /// two spaces.
    pub exit: Option<i32>,
    /// What the surface guard found that the job changed: after the head and a space
    /// when the guard stopped the job, else as a part of its own.
    pub guard: Option<GuardFound>,
    /// Why a held notice waits, such as `the hourly limit of all conversations (12) is
    /// reached` ([`HeldReason::words`]).
    pub reason: Option<String>,
    /// The first line of the job's command, as the wire carries it: with no cut mark.
    /// [`parts`](Self::parts) writes `…` after a line that may be cut
    /// ([`command_cut`](crate::command_cut)); a client with its own glyphs writes its
    /// own mark.
    pub command: Option<String>,
    /// Processes of the job may still run: the part [`STILL_RUNS`].
    pub still_runs: bool,
    /// The command failed: the part [`OUTPUT_HINT`] says where its output is.
    pub output: bool,
}

/// The part of a job row whose processes may still run.
pub const STILL_RUNS: &str = "processes of the job may still run";

/// The last part of the row of a job whose command failed: the command that shows its
/// output.
pub const OUTPUT_HINT: &str = "efr jobs";

/// One part of the row of a job event ([`JobWords::parts`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobPart {
    /// [`JobWords::head`].
    Head,
    /// `exit 101`, which a row paints in the error role.
    Exit,
    /// [`JobWords::guard`].
    Guard,
    /// [`JobWords::reason`].
    Reason,
    /// [`JobWords::command`].
    Command,
    /// [`STILL_RUNS`].
    StillRuns,
    /// [`OUTPUT_HINT`].
    Output,
}

/// What comes before a part of a job row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobGap {
    /// Nothing: the head.
    None,
    /// Two spaces: the exit status after the head.
    Two,
    /// One space: the words of the guard after `stopped:`.
    Space,
    /// The separator with a space at each side of it.
    Separator,
}

impl JobGap {
    /// The text of the gap, with `separator` the whole text of
    /// [`Separator`](Self::Separator), such as ` · `.
    pub fn text(self, separator: &str) -> &str {
        match self {
            JobGap::None => "",
            JobGap::Two => "  ",
            JobGap::Space => " ",
            JobGap::Separator => separator,
        }
    }
}

impl JobWords {
    /// The parts of the row in their order, each with its gap and its words, the guard
    /// in `form`: the head, two spaces and the exit status, the guard (after a space
    /// when it stopped the job, else after the separator), then after the separator
    /// the reason, the command, [`STILL_RUNS`] and [`OUTPUT_HINT`]. The one order of
    /// [`joined`](Self::joined), of efrd's painted notice and of each row that a client
    /// fits to its width.
    pub fn parts(&self, form: GuardForm) -> Vec<(JobPart, JobGap, String)> {
        let mut parts = vec![(JobPart::Head, JobGap::None, self.head.clone())];
        if let Some(code) = self.exit {
            parts.push((JobPart::Exit, JobGap::Two, format!("exit {code}")));
        }
        if let Some(guard) = &self.guard {
            let gap = if guard.stopped { JobGap::Space } else { JobGap::Separator };
            parts.push((JobPart::Guard, gap, guard.words(form)));
        }
        let command = self.command.as_deref().map(|command| {
            if crate::command_cut(command) {
                format!("{command}\u{2026}")
            } else {
                command.to_owned()
            }
        });
        let texts = [
            (JobPart::Reason, self.reason.clone()),
            (JobPart::Command, command),
            (JobPart::StillRuns, self.still_runs.then(|| STILL_RUNS.to_owned())),
            (JobPart::Output, self.output.then(|| OUTPUT_HINT.to_owned())),
        ];
        parts.extend(
            texts
                .into_iter()
                .filter_map(|(part, text)| text.map(|text| (part, JobGap::Separator, text))),
        );
        parts
    }

    /// The whole row, with `separator` (such as `·`) between the parts and a space at
    /// each side of it ([`parts`](Self::parts)).
    pub fn joined(&self, separator: &str) -> String {
        let sep = format!(" {separator} ");
        let mut text = String::new();
        for (_, gap, words) in self.parts(GuardForm::Whole) {
            text.push_str(gap.text(&sep));
            text.push_str(&words);
        }
        text
    }
}

/// What the surface guard found that a job changed (LN8-Floor 2): git settings, the
/// new protected paths that it made, or both.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GuardFound {
    /// The job changed git settings (or another protected file that is not a new path).
    pub git: bool,
    /// The new protected paths that the job made, `~/...` below the home directory.
    pub made: Vec<String>,
    /// At least one of the changes went to quarantine.
    pub quarantined: bool,
    /// The guard stopped the job: its words follow `stopped:`.
    pub stopped: bool,
}

/// How much of the words of [`GuardFound`] a row keeps, from the most to the least.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GuardForm {
    /// `it made ~/.config/autostart (quarantined)`, `it changed git settings
    /// (quarantined)`, `it changed git settings and made ~/.config/autostart`.
    Whole,
    /// With no `(quarantined)`.
    Bare,
    /// The names only: `git settings`, `~/.config/autostart`, `git settings and
    /// ~/.config/autostart`.
    Short,
}

impl GuardFound {
    /// What `changes` hold, with each path below `home` as `~/...`; `stopped` when the
    /// guard stopped the job. With no change it names git settings, the guard's first
    /// kind.
    fn of(
        changes: &[SurfaceChange],
        quarantined: bool,
        stopped: bool,
        home: Option<&Path>,
    ) -> GuardFound {
        let made: Vec<String> = changes
            .iter()
            .filter(|change| change.rule == FLOOR_CREATED)
            .map(|change| tilde(&change.path, home))
            .collect();
        let git = made.len() < changes.len() || changes.is_empty();
        GuardFound { git, made, quarantined, stopped }
    }

    /// The words in `form`, as LN8-Floor 2 draws them: `it made ~/.config/autostart
    /// (quarantined)`, `it changed git settings (quarantined)`, and for both kinds `it
    /// changed git settings and made ~/.config/autostart` with no parenthesis, or
    /// `git settings and ~/.config/autostart` in the short form.
    pub fn words(&self, form: GuardForm) -> String {
        let made = self.made.join(", ");
        let quarantined =
            if self.quarantined && form == GuardForm::Whole { " (quarantined)" } else { "" };
        match (self.git, made.is_empty(), form) {
            (true, false, GuardForm::Short) => format!("git settings and {made}"),
            (false, false, GuardForm::Short) => made,
            (_, true, GuardForm::Short) => "git settings".to_owned(),
            (true, false, _) => format!("it changed git settings and made {made}"),
            (false, false, _) => format!("it made {made}{quarantined}"),
            (_, true, _) => format!("it changed git settings{quarantined}"),
        }
    }
}

/// What the sandbox refused a job's sends that found no route (`no_route` of
/// `job_refused` and `job_ended`): `the sandbox refused 5 tries to reach the network`.
pub fn refused_tries(no_route: u32) -> String {
    let tries = if no_route == 1 { "1 try".to_owned() } else { format!("{no_route} tries") };
    format!("the sandbox refused {tries} to reach the network")
}

/// True for the end of a job whose command failed: an exit code other than 0, or a
/// job that failed to start or run. Its row ends with `· efr jobs`, where its output is.
fn failed(state: JobState, exit_code: Option<i32>, stopped_by: Option<JobStopBy>) -> bool {
    stopped_by.is_none() && (state == JobState::Failed || exit_code.is_some_and(|code| code != 0))
}

/// How a job ended, after `job jN `: `ended after 4m 12s`, `stopped by you`, `timed out
/// after 8h 00m 00s`. `ran` is the running time as text. The exit status of a failed
/// command is a part of its own ([`JobWords::exit`]).
fn end_words(state: JobState, stopped_by: Option<JobStopBy>, ran: &str) -> String {
    match (state, stopped_by) {
        (JobState::TimedOut, _) | (_, Some(JobStopBy::TimeLimit)) => {
            format!("timed out after {ran}")
        }
        (_, Some(JobStopBy::User)) => "stopped by you".to_owned(),
        (_, Some(JobStopBy::Model)) => "stopped by the model".to_owned(),
        (_, Some(JobStopBy::DaemonStop)) => "stopped because efrd stopped".to_owned(),
        (_, Some(JobStopBy::DaemonRestart)) => "stopped because efrd restarted".to_owned(),
        (_, Some(JobStopBy::Guard)) => "stopped:".to_owned(),
        (_, Some(JobStopBy::FullOff)) => "stopped: full mode was turned off".to_owned(),
        (_, Some(_)) | (JobState::Stopped, None) => "stopped".to_owned(),
        (JobState::Failed, None) => "failed to start or run".to_owned(),
        (_, None) => format!("ended after {ran}"),
    }
}

/// `path` with `home` as `~`: `~/.config/autostart`, `~` for the home directory itself.
fn tilde(path: &Path, home: Option<&Path>) -> String {
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}

#[cfg(test)]
mod tests;
