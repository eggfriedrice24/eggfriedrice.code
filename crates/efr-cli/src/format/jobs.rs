//! The CLI's lines about background jobs (efr's auto spec, sections 3.18 and 14.8): the
//! start of a job, the rows in the lane of a job event (LN7-Notices, LN8-Floor 2: its
//! end, a line that matched its `watch` pattern, a notice that did not start a turn, a
//! port that efr forwards or not, with the URL as an OSC 8 link on a terminal), built
//! by one function ([`notice_row`]) from the facts of the protocol (`JobFacts`) for the
//! view, `efr history` and `efr jobs stop`, the head row of a turn that a job notice
//! started ([`wake_head`]), the question of the stop key, the question and the notes
//! of the background key (Ctrl+B) and the start of a job that the user moved from a
//! running call, and the rows of `efr jobs list` (with the forwarded ports of a running job, its memory and CPU time from its
//! cgroup or why it has none, and the mark of a moved one).
//!
//! A job's command, its output and its tail come from a program, not from efr: every
//! piece of them goes through [`one_line`] or [`lines`], so a control character or a
//! format character (a bidi mark, a zero width character) shows as a stand-in and can
//! never drive the terminal or hide text.

use std::fmt::Write as _;
use std::path::Path;

use efr_protocol::{
    CallId, Event, ExitInfo, ForwardOutcome, GuardForm, JobCgroup, JobFacts, JobId, JobInfo,
    JobPart, JobState, JobStopBy, JobWords, command_line, refused_tries,
};
use efr_render::{Glyphs, RenderOptions, WidthMethod, text_width};
use efr_stdx::text::{byte_size, elapsed};
use jiff::Timestamp;
use unicode_width::UnicodeWidthStr as _;

use super::status::{separator, short_ago, short_until};
use super::{
    Pieces, Tone, cut, cut_pieces, cut_words, fits, lane_fit, lines, one_line, paint, pieces_width,
    sandbox, size, words_cut, wrap_dim,
};

/// The words of the head row of a turn that a job notice started, not the user, after
/// the jobs and the title: the view, `efr history` and `efr notice` show it where a
/// prompt would stand.
const WAKE_WORDS: &str = "a job notice started this turn (not your input)";

/// The words of the head row of a job notice turn when [`WAKE_WORDS`] do not fit
/// (LN7-Wake at 60 columns).
const WAKE_SHORT: &str = "a job notice turn (not you)";

/// The fewest columns of a title in the head row of a job notice turn: with less room
/// the row names no title.
const WAKE_TITLE_MIN: usize = 6;

/// The head row of a turn that job notices started, in the lane (LN7-Wake, T9 of plan
/// r017 slice 2): `↪ job j1 (CPU monitor): a job notice started this turn (not your
/// input)`. It names the jobs of the turn's notices (`jobs j3, j4`) and the title of
/// the conversation when the caller knows them. When the row does not fit the lane
/// ([`lane_fit`] of `options`), the words are short (`a job notice turn (not you)`),
/// then the title is cut after a whole word or left out, then the row is cut. The mark
/// is in `accent` and the rest muted; for a turn that `failed`, the whole row is in
/// `error`. The view, `efr history` and `efr notice` all build it here.
pub(crate) fn wake_head(
    jobs: &[JobId],
    title: Option<&str>,
    failed: bool,
    options: &RenderOptions,
) -> Pieces {
    let glyphs = options.glyphs();
    let method = options.width_method();
    let mark = glyphs.conversation;
    let room = lane_fit(options).saturating_sub(text_width(mark, method) + 1);
    // NOTE: a job id is `j` and digits (`JobId` refuses any other text), safe to print.
    let named = match jobs {
        [] => None,
        [job] => Some(format!("job {job}")),
        jobs => {
            let ids: Vec<&str> = jobs.iter().map(JobId::as_str).collect();
            Some(format!("jobs {}", ids.join(", ")))
        }
    };
    let title = title.map(one_line).filter(|title| !title.trim().is_empty());
    let text = |title: Option<&str>, words: &str| match (&named, title) {
        (Some(named), Some(title)) => format!("{named} ({title}): {words}"),
        (Some(named), None) => format!("{named}: {words}"),
        (None, Some(title)) => format!("({title}): {words}"),
        (None, None) => words.to_owned(),
    };
    let head = [WAKE_WORDS, WAKE_SHORT]
        .into_iter()
        .map(|words| text(title.as_deref(), words))
        .find(|head| fits(head, room, method))
        .unwrap_or_else(|| {
            // NOTE: the title gets what the short words leave, cut after a whole word.
            let fixed = text(Some(""), WAKE_SHORT);
            let left = room.saturating_sub(text_width(&fixed, method));
            let short = title
                .as_deref()
                .filter(|_| left >= WAKE_TITLE_MIN)
                .map(|title| cut_words(title, left, glyphs.more, method));
            cut(&text(short.as_deref(), WAKE_SHORT), room, glyphs.more, method)
        });
    let (marked, rest) =
        if failed { (Tone::Failure, Tone::Failure) } else { (Tone::Accent, Tone::Dim) };
    vec![(mark.to_owned(), marked), (format!(" {head}"), rest)]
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

/// The facts of the end of `job` as `jobs.list` or `jobs.stop` answers it, for a log
/// that holds no `job_ended` of it: what only that event holds (the changes that the
/// guard found, processes that may still run) is not known.
pub(crate) fn info_facts(job: &JobInfo) -> JobFacts {
    JobFacts::Ended {
        job_id: job.id.clone(),
        state: job.state,
        exit_code: job.exit_code,
        stopped_by: job.stopped_by,
        ran_secs: job.ended_at.map_or(0, |end| seconds_between(job.started_at, end)),
        command: Some(command_line(&job.command)),
        surface_changes: Vec::new(),
        quarantined: false,
        still_runs: false,
    }
}

/// True for the facts of the end of a job whose processes may still run.
pub(crate) fn still_runs(facts: &JobFacts) -> bool {
    matches!(facts, JobFacts::Ended { still_runs: true, .. })
}

/// The mark of the row of a job event and its tone (LN7-Notices, LN8-Floor 2): `✓` in
/// `success` for a job that ended well, a bold `✗` in `error` for a command that failed,
/// `■` for an end by a stop or a limit (in `warning` when the surface guard stopped the
/// job, else `muted`), `↳` for matched lines and `·` for the rest (T10): a held notice,
/// a send that the sandbox refused.
fn notice_mark(facts: &JobFacts, glyphs: &Glyphs) -> (&'static str, Tone) {
    match facts {
        JobFacts::Ended { stopped_by: Some(JobStopBy::Guard), .. } => {
            (glyphs.interrupted, Tone::Attention)
        }
        facts if facts.failed() => (glyphs.failed, Tone::FailureBold),
        facts if facts.stopped() => (glyphs.interrupted, Tone::Dim),
        JobFacts::Ended { .. } => (glyphs.ok, Tone::Success),
        JobFacts::Matched { .. } => (glyphs.waiting, Tone::Dim),
        _ => (glyphs.denied, Tone::Dim),
    }
}

/// The rows of the job event of `facts` in the lane (LN7-Notices, LN8-Floor 2), painted,
/// each with its newline, for the options of the lane (`format::lane_options`): the
/// mark of [`notice_mark`] and the words of [`JobFacts::words`], with the running time
/// as `4m 12s` and a path below `home` as `~/...`. The row stays whole when it fits
/// ([`super::lane_fit`]); else it gives way part by part in [`super::lane_room`]:
///
/// - the end of a job: ` · efr jobs` goes first, then the end of the command is cut
///   after a whole word (the command goes when not even its first word fits), then
///   `(quarantined)` goes, then the guard keeps only the names (`git settings and
///   ~/.config/autostart`);
/// - a held notice: its reason goes to a detail row under its text, in its short words;
/// - matched lines: the end of the line is cut after a whole word, where a `/` also ends
///   a word (`FAIL src/…`);
/// - a refused send wraps at its words.
///
/// Off a terminal the row is whole. Empty for a kind that this build does not know.
pub(crate) fn notice_row(facts: &JobFacts, home: Option<&Path>, options: &RenderOptions) -> String {
    let words = facts.words(elapsed, home);
    if words.head.is_empty() {
        return String::new();
    }
    let glyphs = options.glyphs();
    let method = options.width_method();
    let (fit, room) = (lane_fit(options), super::lane_room(options));
    let (mark, tone) = notice_mark(facts, glyphs);
    // NOTE: a muted mark is one muted run with its text, as the boards draw it.
    let gap = if tone == Tone::Dim { Tone::Dim } else { Tone::Plain };
    let lead: Pieces = vec![(mark.to_owned(), tone), (" ".to_owned(), gap)];
    let taken = pieces_width(&lead, method);
    let head = one_line(&words.head);
    let sep = format!(" {} ", glyphs.separator);
    let row = |rest: Pieces| -> String {
        let mut pieces = lead.clone();
        pieces.extend(rest);
        super::own_line(&pieces, options)
    };
    match facts {
        JobFacts::Ended { .. } => row(ended_pieces(&words, &head, &sep, taken, options)),
        JobFacts::Held { reason, limit, limit_of, .. } => {
            let whole = format!("{head}{sep}{}", words.reason.unwrap_or_default());
            if fits(&whole, fit.saturating_sub(taken), method) {
                return row(vec![(whole, Tone::Dim)]);
            }
            let mut out = row(vec![(head, Tone::Dim)]);
            let short = reason.words(*limit, *limit_of, true);
            dim_under(&mut out, wrap_dim(&short, taken, options), taken, options);
            out
        }
        JobFacts::Matched { .. } => {
            let shown = match head.split_once(": ") {
                // NOTE: the count before the line stays; only the line is cut, after a
                // whole word, else where the room ends.
                Some((count, line)) if !fits(&head, fit.saturating_sub(taken), method) => {
                    let left = room.saturating_sub(taken + text_width(count, method) + 2);
                    let line = words_cut(line, left, glyphs.more, method, true)
                        .unwrap_or_else(|| cut(line, left, glyphs.more, method));
                    format!("{count}: {line}")
                }
                _ => head,
            };
            row(vec![(shown, Tone::Dim)])
        }
        _ => wrapped(&lead, &head, options),
    }
}

/// `lead` and the muted `text` after it, wrapped at its words in the lane of `options`
/// ([`wrap_dim`]).
fn wrapped(lead: &Pieces, text: &str, options: &RenderOptions) -> String {
    let taken = pieces_width(lead, options.width_method());
    let mut rows = wrap_dim(text, taken, options).into_iter();
    let mut pieces = lead.clone();
    pieces.push((rows.next().unwrap_or_default(), Tone::Dim));
    let mut out = super::own_line(&pieces, options);
    // NOTE: each next row of `wrap_dim` keeps its own indent from the mark.
    dim_under(&mut out, rows, 0, options);
    out
}

/// Writes each of `rows` muted onto `out`, `taken` columns in: under the text of a job
/// row, after its mark.
fn dim_under(
    out: &mut String,
    rows: impl IntoIterator<Item = String>,
    taken: usize,
    options: &RenderOptions,
) {
    for text in rows {
        let _ = writeln!(out, "{}{}", " ".repeat(taken), paint(&text, Tone::Dim, options));
    }
}

/// The pieces of the row of a job's end after its mark, which takes `taken` columns,
/// fit to the lane of `options` by the rule of [`notice_row`]: `head` and `sep` are the
/// head of `words` and the separator between its parts, safe to print.
fn ended_pieces(
    words: &JobWords,
    head: &str,
    sep: &str,
    taken: usize,
    options: &RenderOptions,
) -> Pieces {
    let glyphs = options.glyphs();
    let method = options.width_method();
    let fit = lane_fit(options).saturating_sub(taken);
    let room = super::lane_room(options).saturating_sub(taken);
    // NOTE: the wire carries a cut command with no mark; the row writes its own.
    let command = words.command.as_deref().map(|command| {
        let line = one_line(command);
        if efr_protocol::command_cut(command) { format!("{line}{}", glyphs.more) } else { line }
    });
    let pieces = |output: bool, command: Option<&str>, form: GuardForm| -> Pieces {
        let mut pieces = Pieces::new();
        for (part, gap, text) in words.parts(form) {
            let text = match part {
                JobPart::Head => head.to_owned(),
                JobPart::Command => match command {
                    Some(command) => command.to_owned(),
                    None => continue,
                },
                JobPart::Output if !output => continue,
                _ => one_line(&text),
            };
            let gap = gap.text(sep);
            if part == JobPart::Exit {
                pieces.push((gap.to_owned(), Tone::Dim));
                pieces.push((text, Tone::Failure));
            } else {
                pieces.push((format!("{gap}{text}"), Tone::Dim));
            }
        }
        pieces
    };
    let fits = |pieces: &Pieces| pieces_width(pieces, method) <= fit;
    for output in [words.output, false] {
        let whole = pieces(output, command.as_deref(), GuardForm::Whole);
        if fits(&whole) {
            return whole;
        }
    }
    if let Some(command) = &command {
        let rest = pieces_width(&pieces(false, None, GuardForm::Whole), method);
        let left = room.saturating_sub(rest + text_width(sep, method));
        if let Some(cut) = words_cut(command, left, glyphs.more, method, false) {
            return pieces(false, Some(&cut), GuardForm::Whole);
        }
    }
    for form in [GuardForm::Whole, GuardForm::Bare, GuardForm::Short] {
        let shown = pieces(false, None, form);
        if fits(&shown) {
            return shown;
        }
    }
    cut_pieces(&pieces(false, None, GuardForm::Short), room, glyphs.more, method)
}

/// The facts of the end of a job that its row leaves out, for `efr history -v`: the
/// size of its output, a lost launcher and the processes that may still run, an output
/// that efr could not write whole, and the network that efr refused it, such as `1.2 MB
/// output; network: blocked other.test:443 (not on the allow list; 3 times)`. `None`
/// for another event.
pub(crate) fn end_details(event: &Event) -> Option<String> {
    let Event::JobEnded {
        output_bytes,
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
    let mut line = format!("{} output", size(*output_bytes));
    if *launcher_lost {
        line.push_str("; its launcher was lost");
    }
    match survivors.len() {
        0 => {}
        1 => line.push_str("; 1 process of the job may still run"),
        count => {
            let _ = write!(line, "; {count} processes of the job may still run");
        }
    }
    if *output_truncated {
        line.push_str("; efr could not write all of its output to the file");
    }
    if let Some(refused) = sandbox::blocked_joined(blocked, *blocked_more) {
        let _ = write!(line, "; {refused}");
    }
    if *no_route > 0 {
        let _ = write!(line, "; {}", refused_tries(*no_route));
    }
    Some(line)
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

/// The note of a notice that rides in a turn that a prompt started, from an efrd before
/// v0.0.17, whose `job_notice` carries no facts of its source event.
pub(crate) fn notice_rides(job_id: &JobId) -> String {
    format!("the model also reads a notice of job {job_id}; it is not your input")
}

/// The rows of a `job_notice` that rides in the turn of a prompt: the row of the
/// `facts` of its source event ([`notice_row`]), which open the turn (LN7-Notices "At
/// the next prompt"). Empty with no facts or a kind that this build does not know: the
/// caller shows [`notice_rides`].
pub(crate) fn riding_rows(
    facts: Option<&JobFacts>,
    home: Option<&Path>,
    options: &RenderOptions,
) -> String {
    facts.map(|facts| notice_row(facts, home, options)).unwrap_or_default()
}

/// The rows in the lane of a job event of the conversation, which belongs to no turn
/// ([`notice_row`]): the end of a job (after the row of the batch of matched lines that
/// waited at its end, when there is one), a batch of matched lines, a notice that did
/// not start a turn, a send that the sandbox refused a running job, and a port that efr
/// forwards or not (`·`, with today's words, T10). The URL of a forwarded port is a
/// link. Empty for any other event, also for a `job_notice`, which belongs to its turn.
pub(crate) fn event_rows(event: &Event, home: Option<&Path>, options: &RenderOptions) -> String {
    match event {
        Event::JobEnded { job_id, matched: batch, matched_dropped, .. } => {
            let mut out = String::new();
            if let Some((first, more)) = batch.split_first() {
                let facts = JobFacts::matched(job_id, first, more.len(), *matched_dropped);
                out.push_str(&notice_row(&facts, home, options));
            }
            if let Some(facts) = JobFacts::of(event) {
                out.push_str(&notice_row(&facts, home, options));
            }
            out
        }
        Event::JobWatchMatched { .. } | Event::JobNoticeHeld { .. } | Event::JobRefused { .. } => {
            JobFacts::of(event).map(|facts| notice_row(&facts, home, options)).unwrap_or_default()
        }
        Event::JobPortForwarded { job_id, listen, port, outcome, by_job, reason } => {
            let text = forward(job_id, listen, *port, *outcome, by_job.as_ref(), reason.as_deref());
            let lead = vec![(format!("{} ", options.glyphs().denied), Tone::Dim)];
            linked(&wrapped(&lead, &text, options), link_of(event).as_deref(), options)
        }
        _ => String::new(),
    }
}

/// The job of an event that [`event_rows`] writes rows for. A view holds such rows of a
/// job whose start call has not ended, so the row of the call stands first.
pub(crate) fn row_event_job(event: &Event) -> Option<&JobId> {
    match event {
        Event::JobEnded { job_id, .. }
        | Event::JobWatchMatched { job_id, .. }
        | Event::JobNoticeHeld { job_id, .. }
        | Event::JobRefused { job_id, .. }
        | Event::JobPortForwarded { job_id, .. } => Some(job_id),
        _ => None,
    }
}

/// The call that started the job of `event`, from `starts` (each call of the turn that
/// started a job and has not ended, with the job): the rows of the event wait for the
/// end of that call. `None` for an event that [`event_rows`] writes no rows for, and for
/// a job whose start call ended or is not in the turn. The one rule of the live view and
/// of `efr history`.
pub(crate) fn start_call_of<'a>(
    event: &Event,
    starts: impl IntoIterator<Item = (&'a CallId, &'a JobId)>,
) -> Option<CallId> {
    let job = row_event_job(event)?;
    starts.into_iter().find(|(_, started)| *started == job).map(|(call_id, _)| *call_id)
}

/// True for an event that [`event_rows`] writes rows for.
pub(crate) fn is_row_event(event: &Event) -> bool {
    row_event_job(event).is_some()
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
    /// The facts of the job's `job_ended`, when the log of its conversation holds it:
    /// processes of the job that may still run, what the surface guard found.
    pub(crate) end: Option<&'a JobFacts>,
}

/// The state of `job` in a word or two, for a row of `efr jobs list`, with its tone: a
/// failed exit in `error`, a running job in `success`, the rest `muted`. A stop by the
/// surface guard names what it found from `end`, the facts of the job's end, such as
/// `stopped (~/.config/autostart)`, with `home` as `~`.
fn state_words(job: &JobInfo, end: Option<&JobFacts>, home: Option<&Path>) -> (String, Tone) {
    let muted = |words: &str| (words.to_owned(), Tone::Dim);
    match (job.state, job.stopped_by) {
        (JobState::Running, _) => ("running".to_owned(), Tone::Success),
        (_, Some(JobStopBy::DaemonRestart)) => muted("stopped (efrd restarted)"),
        (_, Some(JobStopBy::DaemonStop)) => muted("stopped (efrd stopped)"),
        (_, Some(JobStopBy::Guard)) => {
            let found = end.and_then(|end| end.words(elapsed, home).guard);
            let words = found.map_or_else(
                || "a protected change".to_owned(),
                |found| one_line(&found.words(GuardForm::Short)),
            );
            (format!("stopped ({words})"), Tone::Attention)
        }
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
/// muted last line says how to stop a running job and list every conversation. A path
/// below `home` in the state of a job reads `~/...`.
pub(crate) fn list(
    rows: &[ListRow<'_>],
    now: Timestamp,
    all: bool,
    home: Option<&Path>,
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
            lead.push(state_words(row.job, row.end, home));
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
            if row.end.is_some_and(still_runs) {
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
