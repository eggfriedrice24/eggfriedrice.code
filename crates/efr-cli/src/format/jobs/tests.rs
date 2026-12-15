use std::path::Path;

use efr_protocol::{
    BlockReason, Blocked, Event, ForwardOutcome, HeldReason, JobFacts, JobId, JobState, JobStopBy,
    PortForward, Seq, SurfaceChange, WakeLimitOf,
};
use efr_render::{ColourMode, Glyphs, RenderOptions};
use efr_test_support::design::{Depth, Frame, assert_rows};
use pretty_assertions::assert_eq;

use super::{
    ListRow, end_details, event_rows, link_of, linked, list, minutes, move_exit, move_risk,
    moved_exits, not_moved, notice_row, output_name, ports, start_call_of, started, tail_lines,
    wake_head,
};
use crate::format::{LANE, Tone, lane_options, lane_rows, paint};
use crate::testing::{bare, design_options, job, now};

fn j3() -> JobId {
    JobId::nth(3)
}

/// The home directory of the user of the rows here.
const HOME: &str = "/home/u";

/// The rows of a job event off a terminal, where a row is never cut: its text, with its
/// mark.
fn conversation_line(event: &Event) -> Option<String> {
    let plain = RenderOptions::new(100).with_terminal(false);
    let rows = event_rows(event, Some(Path::new(HOME)), &plain);
    (!rows.is_empty()).then(|| rows.trim_end().to_owned())
}

/// The rows of a job event in the lane of a terminal of `cols` columns without colour,
/// each without the spaces at its end.
fn lane_text(event: &Event, cols: u16, glyphs: &'static Glyphs) -> Vec<String> {
    let options = RenderOptions::new(cols).with_colour(ColourMode::None).with_glyphs(glyphs);
    let rows = event_rows(event, Some(Path::new(HOME)), &lane_options(&options));
    lane_rows(&rows, LANE).lines().map(|row| bare(row).trim_end().to_owned()).collect()
}

/// The `job_ended` of job 3 with these facts; the rest empty.
fn job_ended(state: JobState, exit_code: Option<i32>, stopped_by: Option<JobStopBy>) -> Event {
    Event::JobEnded {
        job_id: j3(),
        state,
        exit_code,
        stopped_by,
        output_bytes: 1_200_000,
        ran_secs: 92 * 60 + 5,
        tail: String::new(),
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: Vec::new(),
        quarantined: false,
        survivors: Vec::new(),
        launcher_lost: false,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
        command: None,
    }
}

#[test]
fn a_time_reads_in_seconds_then_in_minutes() {
    assert_eq!(minutes(0), "0 seconds");
    assert_eq!(minutes(1), "1 second");
    assert_eq!(minutes(59), "59 seconds");
    assert_eq!(minutes(60), "1 minute");
    assert_eq!(minutes(119), "1 minute");
    assert_eq!(minutes(92 * 60 + 59), "92 minutes");
}

#[test]
fn the_output_file_is_named_as_the_model_names_it() {
    let path = Path::new("/home/user/.local/share/efr/scratch/jobs/j3.out");
    assert_eq!(output_name(path), "$SCRATCH/jobs/j3.out");
    assert_eq!(output_name(Path::new("/tmp/x\u{1b}.out")), "/tmp/x\u{241b}.out");
}

#[test]
fn a_start_names_the_job_its_file_and_its_time_limit() {
    assert_eq!(
        started(&job(3, "npm run dev"), &Glyphs::UNICODE),
        "job j3 started \u{b7} output $SCRATCH/jobs/j3.out \u{b7} ends in 180 min"
    );
    assert_eq!(
        started(&job(3, "npm run dev"), &Glyphs::ASCII),
        "job j3 started - output $SCRATCH/jobs/j3.out - ends in 180 min"
    );
}

/// The row of a moved call's job, at column 4 under the call's row, all `muted`: LN5-Long
/// 2 in truecolor, LN5-Depths 1 and 2 in 16 colours and `NO_COLOR` (in place of
/// TM-Calls 15 row 1). The view puts the row there; this checks its text and role.
#[test]
fn the_row_of_a_moved_job_is_the_design() {
    let mut job = moved(42, Vec::new());
    job.id = JobId::nth(4);
    job.output = std::path::PathBuf::from("/home/u/.local/share/efr/scratch/jobs/j4.out");
    let boards = [
        (("LN5-Long", 2), Depth::TrueColor),
        (("LN5-Depths", 1), Depth::Ansi16),
        (("LN5-Depths", 2), Depth::NoColor),
    ];
    for ((board, number), depth) in boards {
        let frame = Frame::load(board, number).unwrap();
        let at = frame.row("job j4 \u{b7} ").unwrap();
        let options = design_options(depth, frame.cols);
        let row = format!("    {}\n", paint(&started(&job, options.glyphs()), Tone::Dim, &options));
        assert_rows(&frame, at..=at, &row, depth);
    }
}

/// The jobs of TM-Commands frame 3: a moved job that failed, a running job with a
/// forwarded port, a job that the user stopped and one that timed out.
fn four_jobs() -> [efr_protocol::JobInfo; 4] {
    let ago = |minutes| Some(now() - jiff::SignedDuration::from_mins(minutes));
    let mut j4 = moved(42, Vec::new());
    j4.id = JobId::nth(4);
    j4.command = "cargo test --workspace".to_owned();
    j4.state = JobState::Exited;
    j4.exit_code = Some(101);
    j4.ended_at = ago(2);
    j4.output_bytes = 14_000;
    let mut j3 = job(3, "npm run dev");
    j3.ends_by = now() + jiff::SignedDuration::from_secs(52 * 60 + 3);
    j3.output_bytes = 1_200_000;
    j3.forwards = vec![PortForward { listen: "127.0.0.1".to_owned(), port: 5173 }];
    let mut j2 = job(2, "cargo build --release");
    j2.state = JobState::Stopped;
    j2.stopped_by = Some(JobStopBy::User);
    j2.ended_at = ago(60);
    j2.output_bytes = 2_000;
    let mut j1 = job(1, "rsync -a ~/photos laptop:");
    j1.state = JobState::TimedOut;
    j1.ended_at = ago(180);
    j1.output_bytes = 4_000;
    [j4, j3, j2, j1]
}

/// TM-Commands frame 3, rows 1 to 7 (row 0 and row 8 are the user's prompt), in the
/// three depths.
#[test]
fn efr_jobs_is_the_design() {
    let frame = Frame::load("TM-Commands", 3).unwrap();
    let jobs = four_jobs();
    let rows: Vec<ListRow<'_>> =
        jobs.iter().map(|job| ListRow { job, conversation: None, end: None }).collect();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, 1..=7, &list(&rows, now(), false, None, &options), depth);
    }
}

/// Each end has its mark and its words (LN7-Notices, T10): `✓` for an end that went
/// well, `✗` and `· efr jobs` for a command that failed, `■` for a stop or a limit. The
/// time reads as the status row counts it (E3).
#[test]
fn each_end_has_its_row() {
    let row = |state, exit_code, stopped_by| {
        let mut event = job_ended(state, exit_code, stopped_by);
        if let Event::JobEnded { command, .. } = &mut event {
            *command = Some("npm run dev".to_owned());
        }
        conversation_line(&event).unwrap()
    };
    let cases = [
        (JobState::Stopped, None, Some(JobStopBy::User), "\u{25a0} job j3 stopped by you"),
        (JobState::Stopped, None, Some(JobStopBy::Model), "\u{25a0} job j3 stopped by the model"),
        (JobState::Exited, Some(0), None, "\u{2713} job j3 ended after 1h 32m 05s"),
        (JobState::Exited, Some(3), None, "\u{2717} job j3 ended after 1h 32m 05s  exit 3"),
        (
            JobState::TimedOut,
            None,
            Some(JobStopBy::TimeLimit),
            "\u{25a0} job j3 timed out after 1h 32m 05s",
        ),
        (
            JobState::Stopped,
            None,
            Some(JobStopBy::DaemonRestart),
            "\u{25a0} job j3 stopped because efrd restarted",
        ),
        (
            JobState::Stopped,
            None,
            Some(JobStopBy::DaemonStop),
            "\u{25a0} job j3 stopped because efrd stopped",
        ),
        (JobState::Failed, None, None, "\u{2717} job j3 failed to start or run"),
        (
            JobState::Stopped,
            None,
            Some(JobStopBy::FullOff),
            "\u{25a0} job j3 stopped: full mode was turned off",
        ),
    ];
    for (state, exit_code, stopped_by, start) in cases {
        let failed = exit_code.is_some_and(|code| code != 0) || state == JobState::Failed;
        let end = if failed { " \u{b7} efr jobs" } else { "" };
        assert_eq!(row(state, exit_code, stopped_by), format!("{start} \u{b7} npm run dev{end}"));
    }
}

/// E3: the time of a job row reads `1m 59s` at 119 s and `2m 00s` at 120 s, as the
/// status row counts it, not `1 minute`.
#[test]
fn the_time_of_a_job_row_is_in_minutes_and_seconds() {
    for (secs, words) in [(42, "42s"), (119, "1m 59s"), (120, "2m 00s"), (252, "4m 12s")] {
        let mut event = job_ended(JobState::Exited, Some(0), None);
        if let Event::JobEnded { ran_secs, .. } = &mut event {
            *ran_secs = secs;
        }
        assert_eq!(
            conversation_line(&event).unwrap(),
            format!("\u{2713} job j3 ended after {words}")
        );
    }
}

/// The surface guard's stop names what the job changed in the row; a lost launcher and
/// processes that may still run say so in the row too, and `efr history -v` names the
/// rest of the facts of the end under it.
#[test]
fn a_guard_stop_a_lost_launcher_survivors_and_a_cut_output_are_named() {
    let change = SurfaceChange {
        path: "sub/.git/hooks/pre-commit".into(),
        rule: "hook_in_new_repository".to_owned(),
        key: None,
        quarantined: true,
        does: None,
        dir: false,
    };
    let mut event = job_ended(JobState::Stopped, None, Some(JobStopBy::Guard));
    if let Event::JobEnded {
        surface_changes,
        quarantined,
        survivors,
        launcher_lost,
        output_truncated,
        ..
    } = &mut event
    {
        *surface_changes = vec![change.clone()];
        *quarantined = true;
        *survivors = vec!["sleep".to_owned(), "node".to_owned()];
        *launcher_lost = true;
        *output_truncated = true;
    }
    assert_eq!(
        conversation_line(&event).unwrap(),
        "\u{25a0} job j3 stopped: it changed git settings (quarantined) \u{b7} processes of the \
         job may still run"
    );
    assert_eq!(
        end_details(&event).unwrap(),
        "1.2 MB output; its launcher was lost; 2 processes of the job may still run; efr could \
         not write all of its output to the file"
    );
    let mut event = job_ended(JobState::Exited, Some(0), None);
    if let Event::JobEnded { surface_changes, survivors, .. } = &mut event {
        *surface_changes = vec![change];
        *survivors = vec!["sleep".to_owned()];
    }
    assert_eq!(
        conversation_line(&event).unwrap(),
        "\u{2713} job j3 ended after 1h 32m 05s \u{b7} it changed git settings \u{b7} processes \
         of the job may still run"
    );
    assert_eq!(end_details(&event).unwrap(), "1.2 MB output; 1 process of the job may still run");
}

/// The `job_ended` of job 3 that exited 0, with these refusals of the proxy.
fn refused_job(blocked: Vec<Blocked>, more: u32) -> Event {
    let mut event = job_ended(JobState::Exited, Some(0), None);
    if let Event::JobEnded { blocked: refused, blocked_more, .. } = &mut event {
        *refused = blocked;
        *blocked_more = more;
    }
    event
}

#[test]
fn job_end_lists_blocked() {
    let refused =
        |host: &str, reason, count| Blocked { host: host.to_owned(), port: 443, reason, count };
    let blocked = vec![
        refused("other.test", BlockReason::NotAllowed, 3),
        refused("x.test", BlockReason::NotTls, 1),
    ];
    // NOTE: the row of the end names no refused connection: `efr history -v` names them
    // under it.
    assert_eq!(
        end_details(&refused_job(blocked, 4)).unwrap(),
        "1.2 MB output; network: blocked other.test:443 (not on the allow list; 3 times), \
         x.test:443 (not TLS) and 4 more"
    );
    assert_eq!(
        end_details(&refused_job(Vec::new(), 1)).unwrap(),
        "1.2 MB output; network: 1 refused"
    );
    assert_eq!(end_details(&refused_job(Vec::new(), 0)).unwrap(), "1.2 MB output");
    assert_eq!(
        conversation_line(&refused_job(Vec::new(), 1)).unwrap(),
        "\u{2713} job j3 ended after 1h 32m 05s"
    );
    assert_eq!(end_details(&Event::JobRefused { job_id: j3(), after_secs: 1, no_route: 1 }), None);
}

/// The sends of a job that found no route (efr's r014 plan, 3.4): under its end row in
/// `efr history -v`, and as the `·` row of the `job_refused` notice (T10).
#[test]
fn the_network_that_the_sandbox_refused_a_job_shows_in_its_rows() {
    let mut event = job_ended(JobState::Exited, Some(1), None);
    if let Event::JobEnded { no_route, .. } = &mut event {
        *no_route = 3;
    }
    assert_eq!(
        end_details(&event).unwrap(),
        "1.2 MB output; the sandbox refused 3 tries to reach the network"
    );
    let refused = Event::JobRefused { job_id: j3(), after_secs: 40, no_route: 1 };
    assert_eq!(
        conversation_line(&refused).unwrap(),
        "\u{b7} job j3: 40 s after its start, the sandbox refused 1 try to reach the network; it \
         still runs"
    );
    // At 60 columns the row wraps at its words, each next row under its text.
    assert_eq!(
        lane_text(&refused, 60, &Glyphs::UNICODE),
        [
            "  \u{b7} job j3: 40 s after its start, the sandbox refused 1 try",
            "    to reach the network; it still runs",
        ]
    );
}

#[test]
fn watch_line_goes_through_one_line() {
    let line = "ready\u{1b}[2J on \u{202e}port 3000\n\tnext";
    let event = Event::JobWatchMatched {
        job_id: j3(),
        line: line.to_owned(),
        more: Vec::new(),
        dropped: 0,
        wakes_left: 1,
        no_route: 0,
    };
    assert_eq!(
        conversation_line(&event).unwrap(),
        "\u{21b3} job j3 matched: ready\u{241b}[2J on \u{fffd}port 3000  next"
    );
}

#[test]
fn a_watch_batch_counts_its_lines_before_the_first_one() {
    let batch = |more: usize, dropped: u32| Event::JobWatchMatched {
        job_id: j3(),
        line: "error[E0425]: cannot find value `tx`".to_owned(),
        more: vec!["next".to_owned(); more],
        dropped,
        wakes_left: 2,
        no_route: 0,
    };
    assert_eq!(
        conversation_line(&batch(0, 0)).unwrap(),
        "\u{21b3} job j3 matched: error[E0425]: cannot find value `tx`"
    );
    assert_eq!(
        conversation_line(&batch(19, 0)).unwrap(),
        "\u{21b3} job j3 matched 20 lines (19 not shown): error[E0425]: cannot find value `tx`"
    );
    assert_eq!(
        conversation_line(&batch(19, 4980)).unwrap(),
        "\u{21b3} job j3 matched 5000 lines (4999 not shown): error[E0425]: cannot find value \
         `tx`"
    );
    // NOTE: the count stops at the largest number of the wire.
    assert_eq!(
        conversation_line(&batch(0, u32::MAX)).unwrap(),
        "\u{21b3} job j3 matched 4294967295 lines (4294967294 not shown): error[E0425]: cannot \
         find value `tx`"
    );
}

#[test]
fn the_batch_that_waited_at_the_end_shows_before_the_end() {
    let mut event = job_ended(JobState::Exited, Some(1), None);
    if let Event::JobEnded { matched, matched_dropped, .. } = &mut event {
        *matched = vec!["FAIL tests/a.rs".to_owned(), "FAIL tests/b.rs".to_owned()];
        *matched_dropped = 3;
    }
    assert_eq!(
        conversation_line(&event).unwrap(),
        "\u{21b3} job j3 matched 5 lines (4 not shown): FAIL tests/a.rs\n\
         \u{2717} job j3 ended after 1h 32m 05s  exit 1 \u{b7} efr jobs"
    );
}

/// A row of matched lines is one row on a terminal: the end of the line is cut after a
/// whole word, where a `/` also ends a word, and the count before it stays. A line with
/// no break at all is cut where the room ends. Off a terminal the row is whole.
#[test]
fn a_terminal_cuts_a_row_of_matched_lines_to_one_row() {
    let matched = |line: &str| Event::JobWatchMatched {
        job_id: j3(),
        line: line.to_owned(),
        more: Vec::new(),
        dropped: 0,
        wakes_left: 1,
        no_route: 0,
    };
    let rows =
        lane_text(&matched("FAIL src/app.test.ts and src/other.test.ts"), 40, &Glyphs::UNICODE);
    assert_eq!(rows, ["  \u{21b3} job j3 matched: FAIL src/\u{2026}"]);
    let long = matched(&"x".repeat(200));
    let rows = lane_text(&long, 40, &Glyphs::UNICODE);
    assert_eq!(rows.len(), 1, "{rows:?}");
    assert!(rows[0].starts_with("  \u{21b3} job j3 matched: xxx"), "{rows:?}");
    assert!(rows[0].ends_with('\u{2026}'), "{rows:?}");
    assert!(rows[0].chars().count() < 40, "a cut row never ends in the last column: {rows:?}");
    let piped = conversation_line(&long).unwrap();
    assert!(piped.ends_with(&"x".repeat(200)), "piped output stays whole");
}

/// With ASCII glyphs a cut row of matched lines, the command of a job and the title of
/// the stop question end with `...`, never with `…` (the spec row "Depths").
#[test]
fn ascii_glyphs_cut_the_rows_of_a_job_with_three_dots() {
    let ascii = Glyphs::ASCII;
    let event = Event::JobWatchMatched {
        job_id: j3(),
        line: "x".repeat(200),
        more: Vec::new(),
        dropped: 0,
        wakes_left: 1,
        no_route: 0,
    };
    let rows = lane_text(&event, 40, &Glyphs::ASCII);
    assert!(rows[0].is_ascii() && rows[0].ends_with("..."), "{rows:?}");
    assert!(rows[0].starts_with("  | job j3 matched: "), "{rows:?}");
    let long = format!("npm run dev -- {}", "--flag ".repeat(20));
    let cut = super::command(&long, 30, &ascii);
    assert!(cut.is_ascii() && cut.ends_with("..."), "{cut}");
    assert_eq!(super::command("npm run dev\nnpm test", 30, &ascii), "npm run dev ...");
    let title = super::stop_title(&job(3, &long), &ascii);
    assert!(title.is_ascii() && title.ends_with("...)"), "{title}");
    // NOTE: R3-3: the wire cuts a long command with no mark; the row writes its own.
    let mut ended = job_ended(JobState::Exited, Some(0), None);
    if let Event::JobEnded { command, .. } = &mut ended {
        *command = Some(efr_protocol::command_line(&"ab ".repeat(100)));
    }
    let rows = lane_text(&ended, 300, &Glyphs::ASCII);
    assert!(rows[0].is_ascii() && rows[0].ends_with(" ab..."), "{rows:?}");
    let rows = lane_text(&ended, 300, &Glyphs::UNICODE);
    assert!(rows[0].ends_with(" ab\u{2026}"), "{rows:?}");
}

/// The `job_notice_held` of job 7 for `reason`, with `limit` and `limit_of`.
fn held(reason: HeldReason, limit: Option<u32>, limit_of: Option<WakeLimitOf>) -> Event {
    Event::JobNoticeHeld { job_id: JobId::nth(7), source_seq: Seq::new(9), reason, limit, limit_of }
}

/// A held notice says what waits and why, with the limit that held it (E1): one row
/// that fits, else its reason in short words on a detail row under its text (LN7-Notices
/// 10 and 14). A limit of 1 says `turn` (T12); a held notice of an older efrd has no
/// number (T11); a daemon limit of 0 names its key (T15).
#[test]
fn a_held_notice_says_why_no_turn_started() {
    let wait = "\u{b7} job j7 waits for your next prompt";
    let cases = [
        (
            held(HeldReason::WakeLimit, Some(12), Some(WakeLimitOf::Daemon)),
            "the hourly limit of all conversations (12) is reached",
            "the hourly limit of all conversations is reached",
        ),
        (
            held(HeldReason::WakeLimit, Some(6), Some(WakeLimitOf::Conversation)),
            "this conversation reached its 6 notice turns this hour",
            "this conversation reached 6 notice turns this hour",
        ),
        (
            held(HeldReason::WakeLimit, Some(1), Some(WakeLimitOf::Conversation)),
            "this conversation reached its 1 notice turn this hour",
            "this conversation reached 1 notice turn this hour",
        ),
        (
            held(HeldReason::WakeLimit, None, None),
            "the hourly limit of notice turns is reached",
            "the hourly limit of notice turns is reached",
        ),
        (
            held(HeldReason::WakesOff, Some(0), Some(WakeLimitOf::Daemon)),
            "jobs.max_wakes_per_hour_daemon is 0",
            "jobs.max_wakes_per_hour_daemon is 0",
        ),
        (
            held(HeldReason::NotAuto, None, None),
            "the conversation is not in auto",
            "the conversation is not in auto",
        ),
    ];
    for (event, long, short) in &cases {
        assert_eq!(conversation_line(event).unwrap(), format!("{wait} \u{b7} {long}"));
        let rows = lane_text(event, 60, &Glyphs::UNICODE);
        if rows.len() == 1 {
            assert_eq!(rows, [format!("  {wait} \u{b7} {long}")]);
        } else {
            assert_eq!(rows, [format!("  {wait}"), format!("    {short}")]);
        }
    }
    let rows = lane_text(&cases[0].0, 60, &Glyphs::UNICODE);
    assert_eq!(rows.len(), 2, "the shared limit at 60 takes a detail row: {rows:?}");
}

#[test]
fn job_tail_drops_format_characters() {
    let tail = "one\n\u{1b}]52;c;bad\u{7}\n\nok \u{202e}txt.exe\u{200b}\nlast";
    let lines = tail_lines(tail, 3);
    assert_eq!(lines, ["\u{241b}]52;c;bad\u{2407}", "ok \u{fffd}txt.exe\u{fffd}", "last"]);
    for line in &lines {
        assert!(!line.chars().any(|c| c.is_control() || efr_stdx::text::is_format(c)), "{line:?}");
    }
}

#[test]
fn the_list_has_a_row_per_job_in_columns() {
    let running = job(2, "npm run dev\nnpm run lint");
    let mut ended = job(1, "cargo build");
    ended.state = JobState::Exited;
    ended.exit_code = Some(0);
    ended.ended_at = Some(now() - jiff::SignedDuration::from_mins(5));
    ended.output_bytes = 34_000;
    let mut facts = super::info_facts(&ended);
    if let JobFacts::Ended { still_runs, .. } = &mut facts {
        *still_runs = true;
    }
    let rows = [
        ListRow { job: &running, conversation: None, end: None },
        ListRow { job: &ended, conversation: None, end: Some(&facts) },
    ];
    let plain = RenderOptions::new(100).with_terminal(false);
    assert_eq!(
        list(&rows, now(), false, None, &plain),
        "job  state    when              output  command\n\
         j2   running  ends in 3h        0 B     npm run dev \u{2026}\n\
         j1   exit 0   ended 5m ago      34 KB   cargo build  (its processes may still run)\n\
         \n\
         efr jobs stop j2 \u{b7} efr jobs --all lists every conversation\n"
    );
    let rows =
        [ListRow { job: &running, conversation: Some("fix the build".to_owned()), end: None }];
    let all = list(&rows, now(), true, None, &plain);
    assert!(all.starts_with("conversation   job  state    when"), "{all}");
    assert!(all.contains("\nfix the build  j2   running  ends in 3h "), "{all}");
    assert!(!all.contains("efr jobs"), "no last line with --all: {all}");
}

/// The `job_port_forwarded` of job 1 for `listen`:`port`.
fn port_event(
    listen: &str,
    port: u16,
    outcome: ForwardOutcome,
    by_job: Option<u32>,
    reason: Option<&str>,
) -> Event {
    Event::JobPortForwarded {
        job_id: JobId::nth(1),
        listen: listen.to_owned(),
        port,
        outcome,
        by_job: by_job.map(JobId::nth),
        reason: reason.map(str::to_owned),
    }
}

#[test]
fn each_forward_outcome_has_its_line() {
    let events = [
        port_event("127.0.0.1", 8765, ForwardOutcome::Forwarded, None, None),
        port_event("::1", 5173, ForwardOutcome::Forwarded, None, None),
        port_event("127.0.0.1", 8765, ForwardOutcome::InUse, None, None),
        port_event("127.0.0.1", 8765, ForwardOutcome::InUse, Some(2), None),
        port_event("127.0.0.1", 6379, ForwardOutcome::Refused, None, Some("a service port")),
        port_event("127.0.0.1", 6379, ForwardOutcome::Refused, None, None),
        port_event(
            "127.0.0.1",
            9000,
            ForwardOutcome::Limit,
            None,
            Some("the job forwards 8 ports already"),
        ),
        port_event(
            "::1",
            9001,
            ForwardOutcome::Limit,
            None,
            Some("efrd forwards 32 ports already"),
        ),
        port_event("127.0.0.1", 9002, ForwardOutcome::Limit, None, None),
        port_event(
            "127.0.0.1",
            8765,
            ForwardOutcome::Stopped,
            None,
            Some("jobs.forward_ports is off"),
        ),
        port_event("::1", 5173, ForwardOutcome::Stopped, None, None),
        // An outcome that this efr does not know shows the plain listen, without its
        // reason.
        port_event("127.0.0.1", 8766, ForwardOutcome::Unknown, None, Some("a new reason")),
    ];
    let lines: Vec<String> = events.iter().map(|event| conversation_line(event).unwrap()).collect();
    insta::assert_snapshot!(lines.join("\n"));
}

#[test]
fn a_forward_line_is_safe_to_print() {
    let event = port_event(
        "127.0.0.1\u{1b}[2J",
        6379,
        ForwardOutcome::Refused,
        None,
        Some("a service\nport \u{202e}x"),
    );
    let line = conversation_line(&event).unwrap();
    assert_eq!(
        line,
        "\u{b7} job j1 listens on 127.0.0.1\u{241b}[2J:6379; not forwarded: efr does not forward port \
         6379 (a service port \u{fffd}x)"
    );
}

#[test]
fn only_a_forwarded_port_links_its_url() {
    let forwarded = port_event("::1", 5173, ForwardOutcome::Forwarded, None, None);
    assert_eq!(link_of(&forwarded).as_deref(), Some("http://localhost:5173"));
    for outcome in [ForwardOutcome::InUse, ForwardOutcome::Refused, ForwardOutcome::Stopped] {
        assert_eq!(link_of(&port_event("::1", 5173, outcome, None, None)), None, "{outcome:?}");
    }
    assert_eq!(link_of(&job_ended(JobState::Exited, Some(0), None)), None);
}

#[test]
fn the_url_is_an_osc8_link_on_a_terminal_only() {
    let line = "job j1 listens on 127.0.0.1:8765 -> http://localhost:8765";
    let url = Some("http://localhost:8765");
    let terminal = RenderOptions::new(80);
    assert_eq!(
        linked(line, url, &terminal),
        "job j1 listens on 127.0.0.1:8765 -> \u{1b}]8;;http://localhost:8765\u{1b}\\\
         http://localhost:8765\u{1b}]8;;\u{1b}\\"
    );
    // Not a terminal, links off, no URL, or a URL that the line does not hold whole:
    // the line stays as it is.
    assert_eq!(linked(line, url, &RenderOptions::new(80).with_terminal(false)), line);
    assert_eq!(linked(line, url, &RenderOptions::new(80).with_hyperlinks(false)), line);
    assert_eq!(linked(line, None, &terminal), line);
    let cut = "job j1 listens on 127.0.0.1:8765 -> http://local";
    assert_eq!(linked(cut, url, &terminal), cut);
}

#[test]
fn a_running_job_lists_its_forwarded_ports() {
    let mut running = job(2, "python3 -m http.server 8765");
    assert_eq!(ports(&running), None, "no forward, no ports");
    running.forwards = vec![
        PortForward { listen: "127.0.0.1".to_owned(), port: 8765 },
        PortForward { listen: "::1".to_owned(), port: 5173 },
    ];
    assert_eq!(ports(&running).as_deref(), Some("ports 8765, 5173"));
    let mut one = running.clone();
    one.forwards.truncate(1);
    assert_eq!(ports(&one).as_deref(), Some("port 8765"));
    let mut ended = running.clone();
    ended.id = JobId::nth(1);
    ended.state = JobState::Stopped;
    ended.stopped_by = Some(JobStopBy::User);
    ended.ended_at = Some(now() - jiff::SignedDuration::from_mins(5));
    assert_eq!(ports(&ended), None, "an ended job forwards nothing");
    let rows = [
        ListRow { job: &running, conversation: None, end: None },
        ListRow { job: &ended, conversation: None, end: None },
    ];
    let plain = RenderOptions::new(100).with_terminal(false);
    let listed = list(&rows, now(), false, None, &plain);
    assert!(
        listed.contains(
            "\nj2   running         ends in 3h        0 B     python3 -m http.server 8765  (ports \
             8765, 5173)\nj1   stopped by you  ended 5m ago      0 B     python3"
        ),
        "{listed}"
    );
}

/// Job 3, which the user moved from a call after `after_secs`, with `exits`.
fn moved(after_secs: u64, exits: Vec<efr_protocol::ExitInfo>) -> efr_protocol::JobInfo {
    let mut job = job(3, "make deploy");
    job.ends_by = job.started_at + jiff::SignedDuration::from_mins(60);
    job.moved_from = Some(efr_protocol::MovedCall {
        call_id: crate::testing::call(),
        turn_id: crate::testing::turn(),
        after_secs,
        exits,
        launcher: false,
    });
    job
}

#[test]
fn a_moved_job_starts_with_who_moved_it_and_when() {
    // NOTE: the call's row says that the user moved it, and after how long; the row of
    // the job names its output file only (LN5-Long 2, the spec row "efr rows").
    assert_eq!(
        started(&moved(42, Vec::new()), &Glyphs::UNICODE),
        "job j3 \u{b7} $SCRATCH/jobs/j3.out"
    );
    assert_eq!(moved_exits(&moved(42, Vec::new()), None), Vec::<String>::new());
    assert_eq!(moved_exits(&job(3, "npm run dev"), None), Vec::<String>::new());
    let mut exit =
        crate::testing::exit_info(&[efr_protocol::ExitKind::Write], efr_protocol::Launch::Direct);
    exit.facts = vec!["a job asks in\u{1b}[2J cautious".to_owned()];
    assert_eq!(
        moved_exits(&moved(42, vec![exit]), None),
        ["your move covered: write; efr: a job asks in\u{241b}[2J cautious"],
        "efr's facts go through one_line"
    );
}

#[test]
fn the_texts_of_the_background_key() {
    assert_eq!(
        move_risk(60),
        "it keeps running with your full rights after the turn, for up to 60 minutes"
    );
    assert!(move_risk(1).ends_with("for up to 1 minute"));
    assert_eq!(
        not_moved("the command waits\u{1b}[2J for input"),
        "the command was not moved: the command waits\u{241b}[2J for input"
    );
    let exit =
        crate::testing::exit_info(&[efr_protocol::ExitKind::Host], efr_protocol::Launch::Direct);
    assert_eq!(move_exit(&exit, None), "as a job: network");
}

/// The row of `job` in a plain list: no colour, no head, no last line.
fn row_of(job: &efr_protocol::JobInfo) -> String {
    let rows = [ListRow { job, conversation: None, end: None }];
    let listed = list(&rows, now(), false, None, &RenderOptions::new(100).with_terminal(false));
    listed.lines().nth(1).unwrap_or_default().to_owned()
}

#[test]
fn the_list_marks_a_moved_job() {
    let job = moved(42, Vec::new());
    assert_eq!(row_of(&job), "j3   running  ends in 1h        0 B     make deploy  (moved by you)");
}

#[test]
fn the_list_marks_a_moved_job_that_waits_for_input() {
    let mut job = moved(42, Vec::new());
    job.waits_input = true;
    assert_eq!(
        row_of(&job),
        "j3   running  ends in 1h        0 B     make deploy  (moved by you)  (waits for input; \
         efr jobs stop ends it)"
    );
    // NOTE: a job that ended waits for nothing.
    job.state = JobState::Exited;
    assert!(!row_of(&job).contains("waits for input"));
}

/// A running job shows the memory and the CPU time of its cgroup, or why it has none
/// (ADR 0021); an ended one shows neither.
#[test]
fn the_list_shows_the_cgroup_of_a_running_job() {
    let mut job = moved(42, Vec::new());
    job.moved_from = None;
    job.cgroup = Some(efr_protocol::JobCgroup {
        off: None,
        memory_bytes: Some(183_500_800),
        cpu_usec: Some(42_150_000),
    });
    assert_eq!(
        row_of(&job),
        "j3   running  ends in 1h        0 B     make deploy  (183.5 MB of memory, 42.1 s of CPU)"
    );
    job.cgroup = Some(efr_protocol::JobCgroup {
        off: Some("efrd's cgroup is not delegated (Delegate=yes)".to_owned()),
        ..efr_protocol::JobCgroup::default()
    });
    assert_eq!(
        row_of(&job),
        "j3   running  ends in 1h        0 B     make deploy  (no cgroup: efrd's cgroup is not \
         delegated (Delegate=yes))"
    );
    // NOTE: a cgroup that says nothing yet adds nothing, and an ended job shows none.
    job.cgroup = Some(efr_protocol::JobCgroup::default());
    assert_eq!(row_of(&job), "j3   running  ends in 1h        0 B     make deploy");
    job.cgroup = Some(efr_protocol::JobCgroup { memory_bytes: Some(1), ..Default::default() });
    job.state = JobState::Exited;
    assert!(!row_of(&job).contains("memory"));
}

/// The options of `frame` in the lane, with the ASCII glyphs of a frame that names them.
fn frame_lane(frame: &Frame) -> RenderOptions {
    let mut options = design_options(frame.depth, frame.cols);
    if frame.caption.as_deref().is_some_and(|caption| caption.contains("ASCII")) {
        options = options.with_glyphs(&Glyphs::ASCII);
    }
    lane_options(&options)
}

/// `rows` of job rows in the lane, as a terminal shows them.
fn laned(rows: &str) -> String {
    lane_rows(rows, LANE)
}

/// LN7-Notices "At the next prompt" (frames 3 to 7, with G4): the rows of the jobs that
/// ride in the turn, cell by cell at 100 and 60 columns, without colour and in ASCII.
/// At 60 ` · efr jobs` goes first, then the command is cut after a whole word, and the
/// matched line after a whole word or a `/`.
#[test]
fn the_job_rows_of_a_turn_are_ln7_notices() {
    let home = Some(Path::new(HOME));
    for number in 3..=7 {
        let frame = Frame::load("LN7-Notices", number).unwrap();
        let options = frame_lane(&frame);
        let rows: String = efr_test_support::design::turns::notice_events()
            .iter()
            .map(|event| JobFacts::of(event).unwrap())
            .map(|facts| notice_row(&facts, home, &options))
            .collect();
        let at = frame.row("\u{2713} job j3").or_else(|_| frame.row("+ job j3")).unwrap();
        assert_rows(&frame, at..at + 5, &laned(&rows), frame.depth);
    }
}

/// LN7-Notices "At a waiting prompt" (frames 8 to 11) and "The limit of this
/// conversation" (frames 12 to 15): the end of j3 and the held notice of j7, which names
/// the limit that held it, one row at 100 columns and a detail row at 60.
#[test]
fn a_held_notice_is_ln7_notices() {
    let home = Some(Path::new(HOME));
    let ended = &efr_test_support::design::turns::notice_events()[0];
    for number in 8..=15 {
        let frame = Frame::load("LN7-Notices", number).unwrap();
        let options = frame_lane(&frame);
        let (limit_of, events) = if number <= 11 {
            (WakeLimitOf::Daemon, vec![ended.clone()])
        } else {
            (WakeLimitOf::Conversation, Vec::new())
        };
        let held = efr_test_support::design::turns::held_notice(limit_of);
        let rows: String =
            events.iter().chain([&held]).map(|event| event_rows(event, home, &options)).collect();
        let last = frame.rows.len() - 1;
        assert_rows(&frame, 1..last, &laned(&rows), frame.depth);
    }
}

/// LN8-Floor 2 (frames 13 to 19): the row of a job that the surface guard stopped names
/// what it found, the new folder by its path. At 60 columns the command goes first, then
/// `(quarantined)`, and both kinds keep only their names.
#[test]
fn the_row_of_a_stopped_job_names_the_new_protected_path() {
    use efr_test_support::design::turns::{FloorKinds, floor_job};
    let home = Some(Path::new(HOME));
    let frames = [
        (13, FloorKinds::Git),
        (14, FloorKinds::Folder),
        (15, FloorKinds::Folder),
        (16, FloorKinds::Both),
        (17, FloorKinds::Git),
        (18, FloorKinds::Folder),
        (19, FloorKinds::Folder),
    ];
    for (number, kinds) in frames {
        let frame = Frame::load("LN8-Floor", number).unwrap();
        let options = frame_lane(&frame);
        let rows = event_rows(&floor_job(kinds), home, &options);
        let at = frame.row("\u{25a0} job j3").or_else(|_| frame.row("# job j3")).unwrap();
        assert_rows(&frame, at..=at, &laned(&rows), frame.depth);
    }
    // Both kinds at 60 columns, which no frame draws: the names only.
    let options = lane_options(&RenderOptions::new(60).with_colour(ColourMode::None));
    let rows = event_rows(&floor_job(FloorKinds::Both), home, &options);
    assert_eq!(bare(&rows), "\u{25a0} job j3 stopped: git settings and ~/.config/autostart\n");
}

/// The state of a job that the surface guard stopped in `efr jobs list` names what it
/// found, from the facts of its end; with no facts, a protected change.
#[test]
fn the_list_names_what_the_guard_found() {
    use efr_test_support::design::turns::{FloorKinds, floor_job};
    let mut stopped = job(3, "./install.sh");
    stopped.state = JobState::Stopped;
    stopped.stopped_by = Some(JobStopBy::Guard);
    stopped.ended_at = Some(now());
    let plain = RenderOptions::new(100).with_terminal(false);
    let state = |end: Option<&JobFacts>| {
        let rows = [ListRow { job: &stopped, conversation: None, end }];
        let home = Some(Path::new(HOME));
        list(&rows, now(), false, home, &plain).lines().nth(1).unwrap().to_owned()
    };
    let folder = JobFacts::of(&floor_job(FloorKinds::Folder)).unwrap();
    let row = state(Some(&folder));
    assert!(row.contains("stopped (~/.config/autostart)"), "{row}");
    let both = JobFacts::of(&floor_job(FloorKinds::Both)).unwrap();
    assert!(state(Some(&both)).contains("stopped (git settings and "), "{}", state(Some(&both)));
    assert!(state(None).contains("stopped (a protected change)"), "{}", state(None));
}

/// The head row of a job notice turn in the lane of `options`, with its newline.
fn wake_row(jobs: &[JobId], title: Option<&str>, failed: bool, options: &RenderOptions) -> String {
    let lane = lane_options(options);
    laned(&crate::format::ending::rows(&wake_head(jobs, title, failed, &lane), 0, &lane))
}

/// The head row of LN7-Wake, cell by cell in every frame: the long words at 100
/// columns, the short ones at 60, the error colour for a failed turn.
#[test]
fn the_head_row_of_a_job_notice_turn_is_ln7_wake() {
    let jobs = [JobId::nth(1)];
    for number in 4..=15 {
        let frame = Frame::load("LN7-Wake", number).unwrap();
        let failed = frame.caption.as_deref().is_some_and(|caption| caption.starts_with("Failed"));
        let options = design_options(frame.depth, frame.cols);
        let row = wake_row(&jobs, Some("CPU monitor"), failed, &options);
        assert_rows(&frame, 1..=1, &row, frame.depth);
    }
}

/// The head row with no title and with two jobs (T9 of plan r017 slice 2), a long
/// title cut after a whole word, and the ASCII mark.
#[test]
fn the_head_row_names_the_jobs_and_fits_its_lane() {
    let plain = |jobs: &[JobId], title: Option<&str>, cols: u16, glyphs: &'static Glyphs| {
        let options = RenderOptions::new(cols).with_colour(ColourMode::None).with_glyphs(glyphs);
        bare(&wake_row(jobs, title, false, &options)).trim_end().to_owned()
    };
    let (j1, two) = ([JobId::nth(1)], [JobId::nth(3), JobId::nth(4)]);
    let unicode = &Glyphs::UNICODE;
    assert_eq!(
        plain(&j1, None, 100, unicode),
        "  \u{21aa} job j1: a job notice started this turn (not your input)"
    );
    assert_eq!(
        plain(&two, Some("CPU monitor"), 100, unicode),
        "  \u{21aa} jobs j3, j4 (CPU monitor): a job notice started this turn (not your input)"
    );
    assert_eq!(
        plain(&two, Some("CPU monitor"), 60, unicode),
        "  \u{21aa} jobs j3, j4 (CPU monitor): a job notice turn (not you)"
    );
    assert_eq!(
        plain(&j1, None, 100, &Glyphs::ASCII),
        "  => job j1: a job notice started this turn (not your input)"
    );
    // NOTE: a title that does not fit with the short words is cut after a whole word,
    // and one with too little room is left out.
    let long = Some("watch the CPU temperature while the release build runs");
    assert_eq!(
        plain(&j1, long, 60, unicode),
        "  \u{21aa} job j1 (watch the CPU\u{2026}): a job notice turn (not you)"
    );
    assert_eq!(plain(&j1, long, 40, unicode), "  \u{21aa} job j1: a job notice turn (not you)");
    let row = plain(&two, long, 30, unicode);
    assert_eq!(row, "  \u{21aa} jobs j3, j4: a job notice\u{2026}");
    // NOTE: off a terminal the row is never cut.
    let off = RenderOptions::new(40).with_terminal(false);
    let row = bare(&wake_row(&j1, long, false, &off));
    assert!(row.ends_with("runs): a job notice started this turn (not your input)\n"), "{row}");
}

/// The rows of a job event wait for the end of the call that started the job; an event
/// of another job, or one with no job row, waits for no call.
#[test]
fn a_job_event_waits_for_the_call_that_started_its_job() {
    let call = crate::testing::call();
    let j4 = JobId::nth(4);
    let starts = [(&call, &j4)];
    let ended = job_ended(JobState::Exited, Some(0), None);
    assert_eq!(start_call_of(&ended, starts), None);
    let starts = [(&call, &j4), (&call, &j3())];
    assert_eq!(start_call_of(&ended, starts), Some(call));
    let start = Event::JobStarted {
        turn_id: crate::testing::turn(),
        call_id: call,
        job: job(3, "npm run build"),
        launcher_pid: 1,
        launcher_start: 1,
    };
    assert_eq!(start_call_of(&start, starts), None);
}
