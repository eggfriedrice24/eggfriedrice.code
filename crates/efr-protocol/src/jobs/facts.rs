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
                let more = u32::try_from(more.len()).unwrap_or(u32::MAX);
                Some(JobFacts::Matched {
                    job_id: job_id.clone(),
                    line: line.clone(),
                    lines: more.saturating_add(*dropped).saturating_add(1),
                })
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
    /// conversations (12) is reached`. `elapsed` writes a running time, as
    /// `efr_stdx::text::elapsed` does: this crate reaches no other crate. A path below
    /// `home` reads `~/...`. Empty for a kind that this build does not know.
    pub fn plain(&self, elapsed: impl Fn(Duration) -> String, home: Option<&Path>) -> String {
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
                let end = end_words(*state, *exit_code, *stopped_by, &ran);
                let mut text = format!("job {job_id} {end}");
                if *stopped_by == Some(JobStopBy::Guard) {
                    text.push_str(&guard_words(surface_changes, *quarantined, home));
                }
                if let Some(command) = command {
                    text.push_str(&format!(" \u{b7} {command}"));
                }
                if *still_runs {
                    text.push_str(" \u{b7} processes of the job may still run");
                }
                if failed(*state, *exit_code, *stopped_by) {
                    text.push_str(" \u{b7} efr jobs");
                }
                text
            }
            JobFacts::Matched { job_id, line, lines } => match lines {
                0 | 1 => format!("job {job_id} matched: {line}"),
                lines => {
                    format!("job {job_id} matched {lines} lines ({} not shown): {line}", lines - 1)
                }
            },
            JobFacts::Refused { job_id, after_secs, no_route } => {
                let tries =
                    if *no_route == 1 { "1 try".to_owned() } else { format!("{no_route} tries") };
                format!(
                    "job {job_id}: {after_secs} s after its start, the sandbox refused {tries} \
                     to reach the network; it still runs"
                )
            }
            JobFacts::Held { job_id, reason, limit, limit_of } => format!(
                "job {job_id} waits for your next prompt \u{b7} {}",
                reason.words(*limit, *limit_of, false)
            ),
            JobFacts::Unknown => String::new(),
        }
    }
}

/// True for the end of a job whose command failed: an exit code other than 0, or a
/// job that failed to start or run. Its row ends with `· efr jobs`, where its output is.
fn failed(state: JobState, exit_code: Option<i32>, stopped_by: Option<JobStopBy>) -> bool {
    stopped_by.is_none() && (state == JobState::Failed || exit_code.is_some_and(|code| code != 0))
}

/// How a job ended, after `job jN `: `ended after 4m 12s`, `ended after 42s  exit 101`,
/// `stopped by you`, `timed out after 8h 00m 00s`. `ran` is the running time as text.
fn end_words(
    state: JobState,
    exit_code: Option<i32>,
    stopped_by: Option<JobStopBy>,
    ran: &str,
) -> String {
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
        (_, None) => match exit_code {
            Some(code) if code != 0 => format!("ended after {ran}  exit {code}"),
            _ => format!("ended after {ran}"),
        },
    }
}

/// What a job that the surface guard stopped changed, after `stopped:`: ` it changed
/// git settings (quarantined)`, ` it made ~/.config/autostart (quarantined)`, or both
/// with no parenthesis, as LN8-Floor draws them. A path below `home` reads `~/...`.
fn guard_words(changes: &[SurfaceChange], quarantined: bool, home: Option<&Path>) -> String {
    let made: Vec<String> = changes
        .iter()
        .filter(|change| change.rule == FLOOR_CREATED)
        .map(|change| tilde(&change.path, home))
        .collect();
    let git = made.len() < changes.len() || changes.is_empty();
    let quarantined = if quarantined { " (quarantined)" } else { "" };
    match (git, made.is_empty()) {
        (true, false) => format!(" it changed git settings and made {}", made.join(", ")),
        (false, false) => format!(" it made {}{quarantined}", made.join(", ")),
        (_, true) => format!(" it changed git settings{quarantined}"),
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
