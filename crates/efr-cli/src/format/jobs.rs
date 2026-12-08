//! The CLI's lines about background jobs (efr's auto spec, sections 3.18 and 14.8): the
//! start and the end of a job, a line that matched its `watch` pattern, a notice that
//! did not start a turn, a port that efr forwards or not (with the URL as an OSC 8
//! link on a terminal), the mark of a turn that a job notice started, the question of
//! the stop key, the question and the notes of the background key (Ctrl+B) and the
//! start of a job that the user moved from a running call, and the rows of `efr jobs
//! list` (with the forwarded ports of a running job, its memory and CPU time from its
//! cgroup or why it has none, and the mark of a moved one).
//!
//! A job's command, its output and its tail come from a program, not from efr: every
//! piece of them goes through [`one_line`] or [`lines`], so a control character or a
//! format character (a bidi mark, a zero width character) shows as a stand-in and can
//! never drive the terminal or hide text.

use std::fmt::Write as _;
use std::path::Path;

use efr_protocol::{
    Blocked, Event, ExitInfo, ForwardOutcome, HeldReason, JobCgroup, JobId, JobInfo, JobState,
    JobStopBy, SurfaceChange,
};
use efr_render::{Glyphs, RenderOptions, WidthMethod};
use efr_stdx::text::byte_size;
use jiff::Timestamp;
use unicode_width::UnicodeWidthStr as _;

use super::status::{separator, short_ago, short_until};
use super::{Tone, cut, lines, one_line, paint, sandbox, size};

/// The words of the line of a turn that a job notice started, not the user, after the
/// mark of a switch of conversation (`↪`): the view and `efr history` show it where a
/// prompt would stand.
pub(crate) const WAKE_WORDS: &str = "a job notice started this turn (not your input)";

/// The line of a turn that a job notice started, painted: `↪ a job notice started this
/// turn (not your input)`, the mark in `accent`, the words `muted`.
pub(crate) fn wake_painted(options: &RenderOptions) -> String {
    let mark = paint(options.glyphs().conversation, Tone::Accent, options);
    format!("{mark}{}", paint(&format!(" {WAKE_WORDS}"), Tone::Dim, options))
}

/// The note of the stop key when no job of the conversation runs.
pub(crate) const NO_JOB: &str = "no job runs";

/// The keys of the stop key's question.
pub(crate) const STOP_KEYS: &[(&str, &str)] = &[("y", "yes"), ("n", "no")];

/// The note of the background key when no shell call of the followed turn runs and no
/// command that waits for nothing was left running in the hidden shell: the key moves
/// only those (OQS16).
pub(crate) const NO_CALL: &str =
    "no running shell call or command left in the hidden shell to move";

/// The title of the background key's question, for a call that runs outside the
/// sandbox.
pub(crate) const MOVE_TITLE: &str = "move this command to the background";

/// The keys of the background key's question.
pub(crate) const MOVE_KEYS: &[(&str, &str)] = &[("y", "move"), ("n", "no")];

/// The mark of a moved job in a row of `efr jobs list`.
const MOVED_MARK: &str = "(moved by you)";

/// The mark of a moved job whose command waits for input that nobody can type in a job,
/// in a row of `efr jobs list` (DS27).
const WAITS_MARK: &str = "(waits for input; efr jobs stop ends it)";

/// How many columns of a job's command a question or a row of `efr jobs list` shows.
const COMMAND_COLUMNS: usize = 60;

/// How many lines of a job's tail `efr jobs stop` shows.
pub(crate) const STOP_TAIL_LINES: usize = 10;

/// The output file of a job as the model names it: `$SCRATCH/jobs/j3.out`. A path
/// whose dir is not `jobs` shows whole, safe to print.
pub(crate) fn output_name(path: &Path) -> String {
    let in_jobs = path.parent().and_then(Path::file_name).is_some_and(|dir| dir == "jobs");
    match path.file_name().filter(|_| in_jobs) {
        Some(name) => format!("$SCRATCH/jobs/{}", one_line(&name.to_string_lossy())),
        None => one_line(&path.to_string_lossy()),
    }
}

/// A time in seconds as a job's lines say it: `12 seconds`, `1 minute`, `92 minutes`.
pub(crate) fn minutes(seconds: u64) -> String {
    match seconds {
        1 => "1 second".to_owned(),
        0..60 => format!("{seconds} seconds"),
        60..120 => "1 minute".to_owned(),
        _ => format!("{} minutes", seconds / 60),
    }
}

/// The seconds from `from` to `to`; 0 when `to` is earlier.
fn seconds_between(from: Timestamp, to: Timestamp) -> u64 {
    u64::try_from(to.duration_since(from).as_secs()).unwrap_or(0)
}

/// The first line of a job's command, safe to print and cut to `columns`, with the cut
/// mark of `glyphs` (`…`, or `...` in ASCII) when lines follow.
pub(crate) fn command(command: &str, columns: usize, glyphs: &Glyphs) -> String {
    let mut parts = command.lines().filter(|line| !line.trim().is_empty());
    let first = one_line(parts.next().unwrap_or_default().trim());
    let more = parts.next().is_some();
    let mark = glyphs.more;
    let shown = cut(&first, columns, mark, WidthMethod::CodePoint);
    if more && !shown.ends_with(mark) { format!("{shown} {mark}") } else { shown }
}

/// The row of a job's start under its call (TM-Calls frame 15): `job j3 started ·
/// output $SCRATCH/jobs/j3.out · ends in 180 min`. For a job that the user moved from a
/// running call (Ctrl+B) the call's row says that it moved and after how long, so the
/// row names the job and its output only: `job j4 · $SCRATCH/jobs/j4.out` (LN5-Long 2,
/// the spec row "efr rows").
pub(crate) fn started(job: &JobInfo, glyphs: &Glyphs) -> String {
    let dot = format!(" {} ", glyphs.separator);
    let output = output_name(&job.output);
    if job.moved_from.is_some() {
        return format!("job {}{dot}{output}", job.id);
    }
    let ends = short_minutes(seconds_between(job.started_at, job.ends_by));
    format!("job {} started{dot}output {output}{dot}ends in {ends}", job.id)
}

/// A time limit as the start row of a job says it: `60 min`, `180 min`, or `45s` under
/// a minute.
fn short_minutes(seconds: u64) -> String {
    match seconds {
        0..60 => format!("{seconds}s"),
        _ => format!("{} min", seconds / 60),
    }
}

/// The lines of the exits that the user's answer to the move of `job` covered, such as
/// `your move covered: write; efr: a delete that undo does not cover as a job`. None for
/// a job that the model started, or a move that covered no exit.
pub(crate) fn moved_exits(job: &JobInfo, home: Option<&Path>) -> Vec<String> {
    job.moved_from
        .iter()
        .flat_map(|moved| &moved.exits)
        .map(|exit| format!("your move covered: {}", sandbox::exit_brief(exit, home)))
        .collect()
}

/// The row of the background key's question that says what a move lets the command do:
/// `it keeps running with your full rights after the turn, for up to 60 minutes`.
pub(crate) fn move_risk(max_minutes: u32) -> String {
    format!(
        "it keeps running with your full rights after the turn, for up to {}",
        minutes(u64::from(max_minutes) * 60)
    )
}

/// The row of the background key's question for one exit of the job decision, such as
/// `as a job: write; efr: a delete that undo does not cover as a job`.
pub(crate) fn move_exit(exit: &ExitInfo, home: Option<&Path>) -> String {
    format!("as a job: {}", sandbox::exit_brief(exit, home))
}

/// The note when efrd did not move the call: `the command was not moved: the command
/// waits for input`. The reason comes from efrd and still goes through [`one_line`].
pub(crate) fn not_moved(reason: &str) -> String {
    format!("the command was not moved: {}", one_line(reason))
}

/// The facts of a job's end, from its `job_ended` or from its [`JobInfo`].
#[derive(Debug, Clone, Default)]
pub(crate) struct Ended<'a> {
    pub(crate) state: Option<JobState>,
    pub(crate) exit_code: Option<i32>,
    pub(crate) stopped_by: Option<JobStopBy>,
    pub(crate) output_bytes: u64,
    pub(crate) ran_secs: u64,
    pub(crate) surface_changes: &'a [SurfaceChange],
    pub(crate) quarantined: bool,
    pub(crate) survivors: &'a [String],
    pub(crate) launcher_lost: bool,
    pub(crate) output_truncated: bool,
    /// The connections that efr's proxy refused while the job ran, and the count of
    /// the rest (phase D2).
    pub(crate) blocked: &'a [Blocked],
    pub(crate) blocked_more: u32,
    /// How often the kernel found no route for a send of the job: the sandbox refused
    /// it the network outside the proxy (v0.0.15).
    pub(crate) no_route: u32,
}

impl<'a> Ended<'a> {
    /// The end that `event` records, with its job; `None` for any other event.
    pub(crate) fn of(event: &'a Event) -> Option<(&'a JobId, Ended<'a>)> {
        let Event::JobEnded {
            job_id,
            state,
            exit_code,
            stopped_by,
            output_bytes,
            ran_secs,
            surface_changes,
            quarantined,
            survivors,
            launcher_lost,
            output_truncated,
            blocked,
            blocked_more,
            no_route,
            ..
        } = event
        else {
            return None;
        };
        let ended = Ended {
            state: Some(*state),
            exit_code: *exit_code,
            stopped_by: *stopped_by,
            output_bytes: *output_bytes,
            ran_secs: *ran_secs,
            surface_changes,
            quarantined: *quarantined,
            survivors,
            launcher_lost: *launcher_lost,
            output_truncated: *output_truncated,
            blocked,
            blocked_more: *blocked_more,
            no_route: *no_route,
        };
        Some((job_id, ended))
    }

    /// The end of `job` as `jobs.list` or `jobs.stop` answers it. The facts that only
    /// the `job_ended` holds (the survivors, a lost launcher) are not known.
    pub(crate) fn from_info(job: &JobInfo) -> Ended<'static> {
        let ran = job.ended_at.map_or(0, |end| seconds_between(job.started_at, end));
        Ended {
            state: Some(job.state),
            exit_code: job.exit_code,
            stopped_by: job.stopped_by,
            output_bytes: job.output_bytes,
            ran_secs: ran,
            ..Ended::default()
        }
    }

    /// True when processes of the job may still run.
    pub(crate) fn leaves_processes(&self) -> bool {
        self.launcher_lost || !self.survivors.is_empty()
    }
}

/// The line of a job's end, such as `job j3 stopped by you after 92 minutes; 1.2 MB
/// output`, `job j3 ended with exit 3 after 1 minute; 2.0 KB output` or `job j3 stopped
/// because efrd restarted`, with what the user must know about it after `; `.
pub(crate) fn ended(job_id: &JobId, end: &Ended<'_>) -> String {
    let (what, timed) = match (end.state, end.stopped_by) {
        (_, Some(JobStopBy::DaemonRestart)) => ("stopped because efrd restarted".to_owned(), false),
        (_, Some(JobStopBy::DaemonStop)) => ("stopped because efrd stopped".to_owned(), false),
        (_, Some(JobStopBy::Guard)) => {
            let what = if end.quarantined {
                "stopped: it changed git settings (quarantined)"
            } else {
                "stopped: it changed git settings"
            };
            (what.to_owned(), false)
        }
        (_, Some(JobStopBy::FullOff)) => ("stopped: full mode was turned off".to_owned(), false),
        (Some(JobState::TimedOut), _) | (_, Some(JobStopBy::TimeLimit)) => {
            ("timed out".to_owned(), true)
        }
        (_, Some(JobStopBy::User)) => ("stopped by you".to_owned(), true),
        (_, Some(JobStopBy::Model)) => ("stopped by the model".to_owned(), true),
        (Some(JobState::Exited), _) => match end.exit_code {
            Some(code) => (format!("ended with exit {code}"), true),
            None => ("ended".to_owned(), true),
        },
        (Some(JobState::Failed), _) => match end.exit_code {
            Some(code) => (format!("failed with exit {code}"), true),
            None => ("failed".to_owned(), true),
        },
        (Some(JobState::Stopped), _) => ("stopped".to_owned(), true),
        (Some(JobState::Running), _) => ("runs".to_owned(), false),
        _ => ("ended".to_owned(), true),
    };
    let mut line = format!("job {job_id} {what}");
    if timed {
        let _ = write!(line, " after {}; {} output", minutes(end.ran_secs), size(end.output_bytes));
    }
    if !end.surface_changes.is_empty() && end.stopped_by != Some(JobStopBy::Guard) {
        line.push_str(if end.quarantined {
            "; it changed git settings (quarantined)"
        } else {
            "; it changed git settings"
        });
    }
    if end.launcher_lost {
        line.push_str("; its launcher was lost, and its processes may still run");
    }
    match end.survivors.len() {
        0 => {}
        1 => line.push_str("; 1 process of the job may still run"),
        count => {
            let _ = write!(line, "; {count} processes of the job may still run");
        }
    }
    if end.output_truncated {
        line.push_str("; efr could not write all of its output to the file");
    }
    if let Some(refused) = sandbox::blocked_joined(end.blocked, end.blocked_more) {
        let _ = write!(line, "; {refused}");
    }
    if end.no_route > 0 {
        let _ = write!(line, "; {}", no_route_words(end.no_route));
    }
    line
}

/// What the sandbox refused a job's sends that found no route, in the words of a row:
/// `the sandbox refused 5 tries to reach the network`.
fn no_route_words(no_route: u32) -> String {
    let tries = if no_route == 1 { "1 try".to_owned() } else { format!("{no_route} tries") };
    format!("the sandbox refused {tries} to reach the network")
}

/// The row of a `job_refused` event (efr's r014 plan, 3.4 and 5.2): the row of a job
/// notice with the words of the refused network, such as `job j3: 40 s after its start,
/// the sandbox refused 5 tries to reach the network; it still runs`.
pub(crate) fn refused(job_id: &JobId, after_secs: u64, no_route: u32) -> String {
    format!(
        "job {job_id}: {after_secs} s after its start, {}; it still runs",
        no_route_words(no_route)
    )
}

/// The line of a batch of output lines that matched a job's `watch` pattern within one
/// second (TM-Endings 0.0.12, frame 1): `job j3 matched: <line>` for one line, else
/// `job j3 matched 20 lines (19 not shown): <first line>`. `more` counts the lines of
/// the event after the first, and `dropped` those that it left out. The count stands
/// before the line, so a cut of a long line never takes it. On one line and safe to
/// print.
pub(crate) fn matched(job_id: &JobId, line: &str, more: usize, dropped: u32) -> String {
    let hidden = u64::try_from(more).unwrap_or(u64::MAX).saturating_add(dropped.into());
    if hidden == 0 {
        return format!("job {job_id} matched: {}", one_line(line));
    }
    let lines = hidden.saturating_add(1);
    format!("job {job_id} matched {lines} lines ({hidden} not shown): {}", one_line(line))
}

/// The URL of a port that efr forwards for a job: `http://localhost:8765`.
pub(crate) fn forward_url(port: u16) -> String {
    format!("http://localhost:{port}")
}

/// The line of a `job_port_forwarded` event (DL15 of the v0.0.4 live items plan):
/// `job j1 listens on 127.0.0.1:8765 -> http://localhost:8765`, `job j1 listens on
/// [::1]:5173 -> ...`, `...; not forwarded: <why>`, or `job j1: port 8765 is no longer
/// forwarded (jobs.forward_ports is off)`. An outcome that this efr does not know shows
/// the plain listen, without a reason. The address and the reason come from efrd, and
/// still go through [`one_line`].
pub(crate) fn forward(
    job_id: &JobId,
    listen: &str,
    port: u16,
    outcome: ForwardOutcome,
    by_job: Option<&JobId>,
    reason: Option<&str>,
) -> String {
    let listen = one_line(listen);
    let address = if listen.contains(':') {
        format!("[{listen}]:{port}")
    } else {
        format!("{listen}:{port}")
    };
    let reason = reason.map(one_line);
    let head = format!("job {job_id} listens on {address}");
    let why = match outcome {
        ForwardOutcome::Forwarded => return format!("{head} -> {}", forward_url(port)),
        ForwardOutcome::InUse => match by_job {
            Some(other) => format!("127.0.0.1:{port} is in use by job {other}"),
            None => format!("127.0.0.1:{port} is in use on this machine"),
        },
        ForwardOutcome::Refused => match reason {
            Some(reason) => format!("efr does not forward port {port} ({reason})"),
            None => format!("efr does not forward port {port}"),
        },
        ForwardOutcome::Limit => {
            reason.unwrap_or_else(|| "efr forwards as many ports as it may".to_owned())
        }
        ForwardOutcome::Stopped => {
            return match reason {
                Some(reason) => {
                    format!("job {job_id}: port {port} is no longer forwarded ({reason})")
                }
                None => format!("job {job_id}: port {port} is no longer forwarded"),
            };
        }
        _ => return head,
    };
    format!("{head}; not forwarded: {why}")
}

/// The URL that the line of `event` links to: that of a forwarded port; `None` for any
/// other event.
pub(crate) fn link_of(event: &Event) -> Option<String> {
    match event {
        Event::JobPortForwarded { port, outcome: ForwardOutcome::Forwarded, .. } => {
            Some(forward_url(*port))
        }
        _ => None,
    }
}

/// `painted`, a line that the CLI rendered, with the last copy of `url` in it as an
/// OSC 8 hyperlink, when the output is a terminal and links are on; else unchanged.
/// `url` must be one that efr made ([`forward_url`]): it goes into the escape sequence
/// as it is. A line that wrapped `url` over two rows keeps it as plain text.
pub(crate) fn linked(painted: &str, url: Option<&str>, options: &RenderOptions) -> String {
    let Some(url) = url.filter(|_| options.is_terminal() && options.hyperlinks()) else {
        return painted.to_owned();
    };
    match painted.rfind(url) {
        Some(at) => {
            let (before, rest) = painted.split_at(at);
            let after = &rest[url.len()..];
            format!("{before}{}{after}", super::hyperlink(url, url))
        }
        None => painted.to_owned(),
    }
}

/// `ports 8765, 5173` or `port 5173`: the ports that efr forwards for a running job;
/// `None` for a job that does not run or forwards none.
pub(crate) fn ports(job: &JobInfo) -> Option<String> {
    if job.state != JobState::Running || job.forwards.is_empty() {
        return None;
    }
    let ports: Vec<String> = job.forwards.iter().map(|forward| forward.port.to_string()).collect();
    let word = if ports.len() == 1 { "port" } else { "ports" };
    Some(format!("{word} {}", ports.join(", ")))
}

/// Why a job notice did not start a turn, in the words of the view.
pub(crate) fn held_reason(reason: HeldReason) -> &'static str {
    match reason {
        HeldReason::NotAuto => "the conversation is not in auto",
        HeldReason::WakeLimit => "wake limit reached",
        HeldReason::WakeTurnJob => "job of a wake turn",
        HeldReason::DaemonRestart => "efrd restarted",
        HeldReason::WakesOff => "jobs.max_wakes_per_hour is 0",
        _ => "for a reason that this efr does not know",
    }
}

/// The line of a notice that did not start a turn: `job j3: no wake turn (wake limit
/// reached); the notice waits for your next prompt`.
pub(crate) fn held(job_id: &JobId, reason: HeldReason) -> String {
    format!(
        "job {job_id}: no wake turn ({}); the notice waits for your next prompt",
        held_reason(reason)
    )
}

/// The note of a notice that rides in a turn that a prompt started.
pub(crate) fn notice_rides(job_id: &JobId) -> String {
    format!("the model also reads a notice of job {job_id}; it is not your input")
}

/// A row of a job event of the conversation, on one line and safe to print.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct JobRow {
    /// The words of the row.
    pub(crate) text: String,
    /// True for the row of a batch of matched lines: a terminal shows it on one row,
    /// with the cut mark at the end (TM-Endings 0.0.12, frame 1). False for a row that
    /// wraps.
    pub(crate) one_row: bool,
}

impl JobRow {
    /// The row as a screen shows it: a row of matched lines cut to `columns`, the room
    /// and the way to count widths of a terminal, with the cut mark of `glyphs`; else
    /// the full text.
    pub(crate) fn shown(&self, columns: Option<(usize, WidthMethod)>, glyphs: &Glyphs) -> String {
        match columns {
            Some((room, method)) if self.one_row => {
                cut(&self.text, room.max(1), glyphs.more, method)
            }
            _ => self.text.clone(),
        }
    }
}

/// The rows of a job event of the conversation, which belongs to no turn: the end of a
/// job (after the row of the matched lines that waited at the end, when there are
/// some), a batch of matched lines, a notice that did not start a turn, the network that
/// the sandbox refused a running job, a port that efr forwards or not. Empty for any
/// other event.
pub(crate) fn conversation_rows(event: &Event) -> Vec<JobRow> {
    let wraps = |text: String| JobRow { text, one_row: false };
    match event {
        Event::JobEnded { matched: batch, matched_dropped, .. } => {
            let Some((job_id, end)) = Ended::of(event) else { return Vec::new() };
            let mut rows = Vec::with_capacity(2);
            if let Some((first, more)) = batch.split_first() {
                let text = matched(job_id, first, more.len(), *matched_dropped);
                rows.push(JobRow { text, one_row: true });
            }
            rows.push(wraps(ended(job_id, &end)));
            rows
        }
        Event::JobWatchMatched { job_id, line, more, dropped, .. } => {
            vec![JobRow { text: matched(job_id, line, more.len(), *dropped), one_row: true }]
        }
        Event::JobNoticeHeld { job_id, reason, .. } => vec![wraps(held(job_id, *reason))],
        Event::JobRefused { job_id, after_secs, no_route } => {
            vec![wraps(refused(job_id, *after_secs, *no_route))]
        }
        Event::JobPortForwarded { job_id, listen, port, outcome, by_job, reason } => {
            let text = forward(job_id, listen, *port, *outcome, by_job.as_ref(), reason.as_deref());
            vec![wraps(text)]
        }
        _ => Vec::new(),
    }
}

/// The last `count` lines of a job's tail with text in them, each safe to print.
pub(crate) fn tail_lines(tail: &str, count: usize) -> Vec<String> {
    let safe = lines(tail);
    let all: Vec<&str> = safe.lines().filter(|line| !line.trim().is_empty()).collect();
    all[all.len().saturating_sub(count)..].iter().map(|line| (*line).to_owned()).collect()
}

/// The title of the stop key's question about `job`: `stop job j3 (npm run dev)`.
pub(crate) fn stop_title(job: &JobInfo, glyphs: &Glyphs) -> String {
    format!("stop job {} ({})", job.id, command(&job.command, COMMAND_COLUMNS, glyphs))
}

/// One row of `efr jobs list`.
#[derive(Debug, Clone)]
pub(crate) struct ListRow<'a> {
    pub(crate) job: &'a JobInfo,
    /// The title of the job's conversation, for `--all`.
    pub(crate) conversation: Option<String>,
    /// Processes of the job may still run: its `job_ended` named survivors or a lost
    /// launcher.
    pub(crate) leftover: bool,
}

/// The state of `job` in a word or two, for a row of `efr jobs list`, with its tone: a
/// failed exit in `error`, a running job in `success`, the rest `muted`.
fn state_words(job: &JobInfo) -> (String, Tone) {
    let muted = |words: &str| (words.to_owned(), Tone::Dim);
    match (job.state, job.stopped_by) {
        (JobState::Running, _) => ("running".to_owned(), Tone::Success),
        (_, Some(JobStopBy::DaemonRestart)) => muted("stopped (efrd restarted)"),
        (_, Some(JobStopBy::DaemonStop)) => muted("stopped (efrd stopped)"),
        (_, Some(JobStopBy::Guard)) => ("stopped (git settings)".to_owned(), Tone::Attention),
        (_, Some(JobStopBy::FullOff)) => muted("stopped (full mode off)"),
        (JobState::TimedOut, _) | (_, Some(JobStopBy::TimeLimit)) => muted("timed out"),
        (_, Some(JobStopBy::User)) => muted("stopped by you"),
        (_, Some(JobStopBy::Model)) => muted("stopped by the model"),
        (JobState::Exited, _) => match job.exit_code {
            Some(0) => muted("exit 0"),
            Some(code) => (format!("exit {code}"), Tone::Failure),
            None => muted("ended"),
        },
        (JobState::Failed, _) => ("failed".to_owned(), Tone::Failure),
        (JobState::Stopped, _) => muted("stopped"),
        _ => muted("unknown"),
    }
}

/// What the cgroup of a running job says (ADR 0021): its memory and CPU time, such as
/// `183.5 MB of memory, 42.1 s of CPU`, or why it has no cgroup, such as `no cgroup:
/// efrd's cgroup is not delegated (Delegate=yes)`. `None` when it says nothing yet.
pub(crate) fn cgroup_words(cgroup: &JobCgroup) -> Option<String> {
    if let Some(off) = &cgroup.off {
        return Some(format!("no cgroup: {}", one_line(off)));
    }
    let mut parts = Vec::new();
    if let Some(bytes) = cgroup.memory_bytes {
        parts.push(format!("{} of memory", size(bytes)));
    }
    if let Some(usec) = cgroup.cpu_usec {
        parts.push(format!("{}.{} s of CPU", usec / 1_000_000, usec / 100_000 % 10));
    }
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// When `job` ends or ended, at `now`: `ends in 52m 3s`, `ends now`, `ended 2m ago`.
fn when(job: &JobInfo, now: Timestamp) -> String {
    match (job.state, job.ended_at) {
        // NOTE: a job past its time limit ends at once; the daemon's clock may differ.
        (JobState::Running, _) if job.ends_by <= now => "ends now".to_owned(),
        (JobState::Running, _) => format!("ends {}", short_until(job.ends_by, now)),
        (_, Some(ended)) => format!("ended {}", short_ago(ended, now)),
        _ => "ended".to_owned(),
    }
}

/// The narrowest column of the time: `ends in 52m 3s` and `ended 59m 59s ago` change
/// width from run to run, so the column of the output stays where it is.
const WHEN_COLUMNS: usize = 16;

/// The rows of `efr jobs list` at `now` (TM-Commands frame 3): a muted head, then a row
/// for each job in columns: the id, the state, when it ends or ended, the size of its
/// output, and its command with muted marks: the ports that efr forwards, `(moved by
/// you)`, its memory and CPU time. A mark that needs care, such as a command that
/// waits for input or processes that may still run, is in `warning`. With `--all`
/// (`all`) the conversation's title comes first, and no last line follows; else a
/// muted last line says how to stop a running job and list every conversation.
pub(crate) fn list(
    rows: &[ListRow<'_>],
    now: Timestamp,
    all: bool,
    options: &RenderOptions,
) -> String {
    struct Cells {
        lead: Vec<(String, Tone)>,
        marks: Vec<(String, Tone)>,
    }
    let dot = separator(options);
    let head: Vec<&str> = if all {
        vec!["conversation", "job", "state", "when", "output", "command"]
    } else {
        vec!["job", "state", "when", "output", "command"]
    };
    let cells: Vec<Cells> = rows
        .iter()
        .map(|row| {
            let mut lead = Vec::new();
            if let Some(title) = &row.conversation {
                lead.push((
                    cut(&one_line(title), 24, options.glyphs().more, WidthMethod::CodePoint),
                    Tone::Text,
                ));
            }
            lead.push((row.job.id.to_string(), Tone::Text));
            lead.push(state_words(row.job));
            lead.push((when(row.job, now), Tone::Text));
            lead.push((byte_size(row.job.output_bytes), Tone::Text));
            lead.push((command(&row.job.command, COMMAND_COLUMNS, options.glyphs()), Tone::Text));
            let mut marks = Vec::new();
            if let Some(ports) = ports(row.job) {
                marks.push((format!("({ports})"), Tone::Dim));
            }
            if row.job.moved_from.is_some() {
                marks.push((MOVED_MARK.to_owned(), Tone::Dim));
            }
            if row.job.state == JobState::Running && row.job.waits_input {
                marks.push((WAITS_MARK.to_owned(), Tone::Attention));
            }
            if row.job.state == JobState::Running
                && let Some(words) = row.job.cgroup.as_ref().and_then(cgroup_words)
            {
                marks.push((format!("({words})"), Tone::Dim));
            }
            if row.leftover {
                marks.push(("(its processes may still run)".to_owned(), Tone::Attention));
            }
            Cells { lead, marks }
        })
        .collect();
    let columns = head.len();
    let when_at = columns - 3;
    let widths: Vec<usize> = (0..columns)
        .map(|at| {
            let widest = cells.iter().map(|row| row.lead[at].0.width()).max().unwrap_or(0);
            let widest = widest.max(head[at].width());
            if at == when_at { widest.max(WHEN_COLUMNS) } else { widest }
        })
        .collect();
    let mut out = String::new();
    let pad = |text: &str, at: usize| " ".repeat(widths[at] - text.width());
    let head_row: String = head
        .iter()
        .enumerate()
        .map(|(at, word)| {
            if at + 1 == columns {
                (*word).to_owned()
            } else {
                format!("{word}{}  ", pad(word, at))
            }
        })
        .collect();
    let _ = writeln!(out, "{}", paint(&head_row, Tone::Dim, options));
    for row in &cells {
        for (at, (text, tone)) in row.lead.iter().enumerate() {
            out.push_str(&paint(text, *tone, options));
            if at + 1 < columns {
                let _ = write!(out, "{}  ", pad(text, at));
            }
        }
        for (text, tone) in &row.marks {
            out.push_str("  ");
            out.push_str(&paint(text, *tone, options));
        }
        out.push('\n');
    }
    if !all {
        let mut last = Vec::new();
        if let Some(running) = rows.iter().find(|row| row.job.state == JobState::Running) {
            last.push(format!("efr jobs stop {}", running.job.id));
        }
        last.push("efr jobs --all lists every conversation".to_owned());
        let _ = write!(out, "\n{}\n", paint(&last.join(&dot), Tone::Dim, options));
    }
    out
}

#[cfg(test)]
mod tests;
