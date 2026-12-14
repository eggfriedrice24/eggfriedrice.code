use std::path::Path;

use efr_protocol::{
    BlockReason, Blocked, Event, ForwardOutcome, HeldReason, JobId, JobState, JobStopBy,
    PortForward, Seq, SurfaceChange,
};
use efr_render::{Glyphs, RenderOptions, WidthMethod};
use efr_test_support::design::{Depth, Frame, assert_rows};
use pretty_assertions::assert_eq;

use super::{
    Ended, JobRow, ListRow, conversation_rows, ended, held, link_of, linked, list, matched,
    minutes, move_exit, move_risk, moved_exits, not_moved, output_name, ports, started, tail_lines,
};
use crate::format::{Tone, paint};
use crate::testing::{design_options, job, now};

fn j3() -> JobId {
    JobId::nth(3)
}

/// The text of the one row of a job event that has one row; `None` for an event with
/// no row.
fn conversation_line(event: &Event) -> Option<String> {
    let mut rows = conversation_rows(event);
    assert!(rows.len() <= 1, "{rows:?}");
    rows.pop().map(|row| row.text)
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
        jobs.iter().map(|job| ListRow { job, conversation: None, leftover: false }).collect();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, 1..=7, &list(&rows, now(), false, &options), depth);
    }
}

#[test]
fn each_end_has_its_line() {
    let line = |event: Event| conversation_line(&event).unwrap();
    assert_eq!(
        line(job_ended(JobState::Stopped, None, Some(JobStopBy::User))),
        "job j3 stopped by you after 92 minutes; 1.2 MB output"
    );
    assert_eq!(
        line(job_ended(JobState::Stopped, None, Some(JobStopBy::Model))),
        "job j3 stopped by the model after 92 minutes; 1.2 MB output"
    );
    assert_eq!(
        line(job_ended(JobState::Exited, Some(3), None)),
        "job j3 ended with exit 3 after 92 minutes; 1.2 MB output"
    );
    assert_eq!(
        line(job_ended(JobState::TimedOut, None, Some(JobStopBy::TimeLimit))),
        "job j3 timed out after 92 minutes; 1.2 MB output"
    );
    assert_eq!(
        line(job_ended(JobState::Stopped, None, Some(JobStopBy::DaemonRestart))),
        "job j3 stopped because efrd restarted"
    );
    assert_eq!(
        line(job_ended(JobState::Stopped, None, Some(JobStopBy::DaemonStop))),
        "job j3 stopped because efrd stopped"
    );
    assert_eq!(
        line(job_ended(JobState::Failed, None, None)),
        "job j3 failed after 92 minutes; 1.2 MB output"
    );
    assert_eq!(
        line(job_ended(JobState::Stopped, None, Some(JobStopBy::FullOff))),
        "job j3 stopped: full mode was turned off"
    );
}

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
    let survivors = vec!["sleep".to_owned(), "node".to_owned()];
    let end = Ended {
        state: Some(JobState::Stopped),
        stopped_by: Some(JobStopBy::Guard),
        surface_changes: std::slice::from_ref(&change),
        quarantined: true,
        survivors: &survivors,
        launcher_lost: true,
        output_truncated: true,
        ..Ended::default()
    };
    assert_eq!(
        ended(&j3(), &end),
        "job j3 stopped: it changed git settings (quarantined); its launcher was lost, and \
         its processes may still run; 2 processes of the job may still run; efr could not \
         write all of its output to the file"
    );
    let one = ["sleep".to_owned()];
    let end = Ended {
        state: Some(JobState::Exited),
        exit_code: Some(0),
        survivors: &one,
        surface_changes: std::slice::from_ref(&change),
        ..Ended::default()
    };
    assert_eq!(
        ended(&j3(), &end),
        "job j3 ended with exit 0 after 0 seconds; 0 B output; it changed git settings; 1 \
         process of the job may still run"
    );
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
    assert_eq!(
        conversation_line(&refused_job(blocked, 4)).unwrap(),
        "job j3 ended with exit 0 after 92 minutes; 1.2 MB output; network: blocked \
         other.test:443 (not on the allow list; 3 times), x.test:443 (not TLS) and 4 more"
    );
    assert_eq!(
        conversation_line(&refused_job(Vec::new(), 1)).unwrap(),
        "job j3 ended with exit 0 after 92 minutes; 1.2 MB output; network: 1 refused"
    );
    assert_eq!(
        conversation_line(&refused_job(Vec::new(), 0)).unwrap(),
        "job j3 ended with exit 0 after 92 minutes; 1.2 MB output"
    );
}

/// The sends of a job that found no route (efr's r014 plan, 3.4): in its end row, and as
/// the row of the `job_refused` notice, which reuses the row of a job notice.
#[test]
fn the_network_that_the_sandbox_refused_a_job_shows_in_its_rows() {
    let mut event = job_ended(JobState::Exited, Some(1), None);
    if let Event::JobEnded { no_route, .. } = &mut event {
        *no_route = 3;
    }
    assert_eq!(
        conversation_line(&event).unwrap(),
        "job j3 ended with exit 1 after 92 minutes; 1.2 MB output; the sandbox refused 3 tries \
         to reach the network"
    );
    let refused = Event::JobRefused { job_id: j3(), after_secs: 40, no_route: 1 };
    assert_eq!(
        conversation_line(&refused).unwrap(),
        "job j3: 40 s after its start, the sandbox refused 1 try to reach the network; it still \
         runs"
    );
}

#[test]
fn watch_line_goes_through_one_line() {
    let line = "ready\u{1b}[2J on \u{202e}port 3000\n\tnext";
    let shown = matched(&j3(), line, 0, 0);
    assert_eq!(shown, "job j3 matched: ready\u{241b}[2J on \u{fffd}port 3000  next");
    let event = Event::JobWatchMatched {
        job_id: j3(),
        line: line.to_owned(),
        more: Vec::new(),
        dropped: 0,
        wakes_left: 1,
        no_route: 0,
    };
    assert_eq!(conversation_line(&event).unwrap(), shown);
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
        "job j3 matched: error[E0425]: cannot find value `tx`"
    );
    assert_eq!(
        conversation_line(&batch(19, 0)).unwrap(),
        "job j3 matched 20 lines (19 not shown): error[E0425]: cannot find value `tx`"
    );
    assert_eq!(
        conversation_line(&batch(19, 4980)).unwrap(),
        "job j3 matched 5000 lines (4999 not shown): error[E0425]: cannot find value `tx`"
    );
    assert_eq!(
        matched(&j3(), "x", 0, u32::MAX),
        "job j3 matched 4294967296 lines (4294967295 not shown): x"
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
        conversation_rows(&event),
        [
            JobRow {
                text: "job j3 matched 5 lines (4 not shown): FAIL tests/a.rs".to_owned(),
                one_row: true,
            },
            JobRow {
                text: "job j3 ended with exit 1 after 92 minutes; 1.2 MB output".to_owned(),
                one_row: false,
            },
        ]
    );
}

#[test]
fn a_terminal_cuts_a_row_of_matched_lines_to_one_row() {
    let long = format!("job j3 matched: {}", "x".repeat(200));
    let row = JobRow { text: long.clone(), one_row: true };
    let unicode = Glyphs::UNICODE;
    let shown = row.shown(Some((40, WidthMethod::default())), &unicode);
    assert_eq!(shown.chars().count(), 40, "{shown}");
    assert!(shown.starts_with("job j3 matched: xxx"), "{shown}");
    assert!(shown.ends_with('\u{2026}'), "{shown}");
    assert_eq!(row.shown(None, &unicode), long, "piped output stays whole");
    let wraps = JobRow { text: long.clone(), one_row: false };
    assert_eq!(wraps.shown(Some((40, WidthMethod::default())), &unicode), long);
}

/// With ASCII glyphs a cut row of matched lines, the command of a job and the title of
/// the stop question end with `...`, never with `…` (the spec row "Depths").
#[test]
fn ascii_glyphs_cut_the_rows_of_a_job_with_three_dots() {
    let ascii = Glyphs::ASCII;
    let row = JobRow { text: format!("job j3 matched: {}", "x".repeat(200)), one_row: true };
    let shown = row.shown(Some((40, WidthMethod::default())), &ascii);
    assert!(shown.is_ascii() && shown.ends_with("..."), "{shown}");
    assert_eq!(shown.chars().count(), 40, "{shown}");
    let long = format!("npm run dev -- {}", "--flag ".repeat(20));
    let cut = super::command(&long, 30, &ascii);
    assert!(cut.is_ascii() && cut.ends_with("..."), "{cut}");
    assert_eq!(super::command("npm run dev\nnpm test", 30, &ascii), "npm run dev ...");
    let title = super::stop_title(&job(3, &long), &ascii);
    assert!(title.is_ascii() && title.ends_with("...)"), "{title}");
}

#[test]
fn a_held_notice_says_why_no_turn_started() {
    assert_eq!(
        held(&j3(), HeldReason::NotAuto),
        "job j3: no wake turn (the conversation is not in auto); the notice waits for your \
         next prompt"
    );
    let event = Event::JobNoticeHeld {
        job_id: j3(),
        source_seq: Seq::new(9),
        reason: HeldReason::WakeLimit,
        limit: None,
        limit_of: None,
    };
    assert!(conversation_line(&event).unwrap().contains("(wake limit reached)"));
    assert!(held(&j3(), HeldReason::WakeTurnJob).contains("(job of a wake turn)"));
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
    let rows = [
        ListRow { job: &running, conversation: None, leftover: false },
        ListRow { job: &ended, conversation: None, leftover: true },
    ];
    let plain = RenderOptions::new(100).with_terminal(false);
    assert_eq!(
        list(&rows, now(), false, &plain),
        "job  state    when              output  command\n\
         j2   running  ends in 3h        0 B     npm run dev \u{2026}\n\
         j1   exit 0   ended 5m ago      34 KB   cargo build  (its processes may still run)\n\
         \n\
         efr jobs stop j2 \u{b7} efr jobs --all lists every conversation\n"
    );
    let rows = [ListRow {
        job: &running,
        conversation: Some("fix the build".to_owned()),
        leftover: false,
    }];
    let all = list(&rows, now(), true, &plain);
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
        "job j1 listens on 127.0.0.1\u{241b}[2J:6379; not forwarded: efr does not forward port \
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
        ListRow { job: &running, conversation: None, leftover: false },
        ListRow { job: &ended, conversation: None, leftover: false },
    ];
    let plain = RenderOptions::new(100).with_terminal(false);
    let listed = list(&rows, now(), false, &plain);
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
    let rows = [ListRow { job, conversation: None, leftover: false }];
    let listed = list(&rows, now(), false, &RenderOptions::new(100).with_terminal(false));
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
