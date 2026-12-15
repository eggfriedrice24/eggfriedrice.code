mod left;

use std::os::unix::fs::PermissionsExt as _;

use efr_protocol::{
    CallId, ConversationId, ErrorBody, ErrorCode, Event, EventEnvelope, ForwardOutcome, HeldReason,
    InputWait, JobId, JobState, JobStopBy, Seq, TurnId, WakeLimitOf,
};
use pretty_assertions::assert_eq;

use crate::notices::{
    Known, Wake, append, desktop_what, file_name, line, line_with, not_run, wake_of,
};

fn turn() -> TurnId {
    TurnId::from_uuid(uuid::Uuid::from_u128(1))
}

#[test]
fn the_file_name_is_the_tty_without_dev_and_with_dashes() {
    assert_eq!(file_name("/dev/pts/3").as_deref(), Some("pts-3"));
    assert_eq!(file_name("/dev/tty1").as_deref(), Some("tty1"));
    assert_eq!(file_name("pts/12").as_deref(), Some("pts-12"));
}

#[test]
fn a_tty_that_could_escape_the_directory_gets_no_file() {
    assert_eq!(file_name(""), None);
    assert_eq!(file_name("/dev/"), None);
    assert_eq!(file_name(".."), None);
    assert_eq!(file_name("/dev/.."), None);
    assert_eq!(file_name("pts 3"), None);
    assert_eq!(file_name("pts\n3"), None);
}

#[test]
fn finished_and_failed_turns_and_waiting_approvals_get_a_line() {
    let completed = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "the provider stream broke"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    let approval = Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(2)),
        summary: "write /etc/hosts".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };

    assert_eq!(
        line(&completed, Some("fix nginx"), None).as_deref(),
        Some("efr: turn finished: fix nginx")
    );
    assert_eq!(
        line(&failed, Some("fix nginx"), None).as_deref(),
        Some("efr: turn failed: fix nginx: the provider stream broke")
    );
    // TM-Endings 13: what waits, never what it asks (the summary may hold a secret's
    // path), in the warning role.
    assert_eq!(
        line(&approval, None, None).as_deref(),
        Some("warning\tefr: a question waits in a conversation")
    );
}

#[test]
fn a_turn_that_failed_for_want_of_a_login_says_how_to_log_in() {
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Unauthorized, "no provider credentials are stored"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };

    assert_eq!(
        line(&failed, Some("fix nginx"), None).as_deref(),
        Some(
            "efr: turn failed: fix nginx: no provider credentials are stored; run efr login openai"
        )
    );
}

/// TM-Endings 13: `efr: a question waits in "fix steer race" (desktop · /dev/pts/4) ·
/// ,resume 1`. NOTE: efrd knows no name of a device for a terminal, and the number of a
/// list changes with the directory where it is asked, so the line names the terminal
/// and the start of the conversation's id, which `,resume` takes.
#[test]
fn a_question_names_its_conversation_its_terminal_and_how_to_resume_it() {
    let approval = Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(2)),
        summary: "shell: run \"uptime; hostnamectl\"\nasks for: hostnamectl".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };
    let conversation: ConversationId = "019a7c02-7a00-7000-8000-000000000003".parse().unwrap();
    // NOTE: a question is no row of `efr notice`, so its line has no mark.
    let known = Known {
        conversation: Some(conversation),
        seq: Some(Seq::new(9)),
        tty: Some("/dev/pts/4"),
        home: None,
    };
    assert_eq!(
        line_with(&approval, Some("fix steer race"), None, known).as_deref(),
        Some(
            "warning\tefr: a question waits in \"fix steer race\" (/dev/pts/4) \u{b7} ,resume 019a7c02"
        )
    );
}

fn question() -> Event {
    Event::UserQuestionRequested {
        turn_id: turn(),
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(2)),
        question_id: efr_protocol::QuestionId::from_uuid(uuid::Uuid::from_u128(3)),
        question: "Which branch do I deploy?".to_owned(),
        options: Vec::new(),
    }
}

/// The model's question gets the row of an approval: what waits, never what it asks.
#[test]
fn a_question_of_the_model_gets_the_row_of_a_question() {
    let conversation: ConversationId = "019a9b11-7a00-7000-8000-000000000003".parse().unwrap();
    let known =
        Known { conversation: Some(conversation), tty: Some("/dev/pts/4"), ..Known::default() };

    assert_eq!(
        line_with(&question(), Some("deploy the app"), None, known).as_deref(),
        Some(
            "warning\tefr: a question waits in \"deploy the app\" (/dev/pts/4) \u{b7} ,resume 019a9b11"
        )
    );
}

/// TM-Endings 7.2, frame 3: the rows that need the user give a desktop notice; the
/// others give none.
#[test]
fn only_the_rows_that_need_the_user_give_a_desktop_notice() {
    let wake = Wake { jobs: "j3".to_owned(), first: Seq::new(5) };
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "overloaded"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    let held = |reason| Event::JobNoticeHeld {
        job_id: JobId::nth(2),
        source_seq: Seq::new(7),
        reason,
        limit: Some(6),
        limit_of: Some(WakeLimitOf::Conversation),
    };
    let detached = |input| Event::ShellCommandDetached {
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(4)),
        command: "rsync -a src host:dst".to_owned(),
        since: jiff::Timestamp::UNIX_EPOCH,
        contained: false,
        input,
        looks_secret: false,
        prompt: "Continue? [y/N]".to_owned(),
        approved_by: Some(efr_protocol::ApprovedBy::You),
    };
    let changed = |input| Event::ShellCommandInputChanged {
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(4)),
        input,
        contained: false,
        looks_secret: false,
        prompt: "Password:".to_owned(),
    };
    let approval = Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(2)),
        summary: "write /etc/hosts".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };
    // NOTE: a thought is text of the model's reasoning: no notice and no push reads it.
    let thought = Event::ThoughtEnded {
        turn_id: turn(),
        title: Some("Reading the logs".to_owned()),
        words: None,
        secs: 5,
    };
    let cases: [(&str, Event, Option<&Wake>, Option<&str>); 15] = [
        ("approval", approval, None, Some("a question waits")),
        ("question", question(), None, Some("a question waits")),
        ("wake end", completed(), Some(&wake), Some("job notice turn finished")),
        ("wake failed", failed.clone(), Some(&wake), Some("job notice turn failed")),
        (
            "held",
            held(HeldReason::WakeLimit),
            None,
            Some(
                "job notices wait for your next prompt \u{b7} this conversation reached its 6 \
                 notice turns this hour",
            ),
        ),
        ("input", detached(InputWait::Visible), None, Some("a command waits for input")),
        ("password", changed(InputWait::Hidden), None, Some("a command waits for input")),
        ("prompt end", completed(), None, None),
        ("prompt failed", failed, None, None),
        ("not auto", held(HeldReason::NotAuto), None, None),
        ("still runs", detached(InputWait::None), None, None),
        ("no wait", changed(InputWait::None), None, None),
        ("job end", job_ended(JobState::Exited, Some(0), None), None, None),
        ("thought", thought.clone(), None, None),
        ("thought of a wake turn", thought, Some(&wake), None),
    ];
    for (case, event, wake, what) in cases {
        assert_eq!(desktop_what(&event, wake).as_deref(), what, "{case}");
    }
}

#[test]
fn the_login_hint_survives_a_long_title() {
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Unauthorized, "the token was refused"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    let title = "x".repeat(400);

    let text = line(&failed, Some(&title), None).unwrap();

    assert_eq!(text.chars().count(), 200);
    assert!(text.ends_with("...; run efr login openai"), "{text}");
}

#[test]
fn other_events_get_no_line() {
    assert_eq!(
        line(
            &Event::TurnInterrupted {
                turn_id: turn(),
                usage: None,
                context: None,
                changes: None,
                undo: None,
                stopped_call: None,
            },
            Some("x"),
            None
        ),
        None
    );
    assert_eq!(line(&Event::TurnCancelled { turn_id: turn() }, Some("x"), None), None);
    let thought = Event::ThoughtEnded {
        turn_id: turn(),
        title: None,
        words: Some("I look".to_owned()),
        secs: 3,
    };
    assert_eq!(line(&thought, Some("x"), None), None);
}

#[test]
fn a_notice_stays_on_one_short_line() {
    let event = Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    };
    let title = format!("two\nlines\x1b[31m{}", "x".repeat(400));

    let text = line(&event, Some(&title), None).unwrap();

    assert!(!text.contains('\n') && !text.contains('\x1b'), "{text:?}");
    assert_eq!(text.chars().count(), 200);
    assert!(text.ends_with("..."));
}

#[test]
fn notices_append_to_a_private_file_per_tty() {
    let root = tempfile::tempdir().unwrap();
    let dir = root.path().join("notices");

    let path = append(&dir, "/dev/pts/3", "efr: one").unwrap().unwrap();
    append(&dir, "/dev/pts/3", "efr: two").unwrap();
    append(&dir, "/dev/pts/4", "efr: other").unwrap();

    assert_eq!(path, dir.join("pts-3"));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "efr: one\nefr: two\n");
    assert_eq!(std::fs::read_to_string(dir.join("pts-4")).unwrap(), "efr: other\n");
    assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777, 0o700);
}

#[test]
fn a_tty_without_a_safe_name_writes_nothing() {
    let root = tempfile::tempdir().unwrap();

    assert_eq!(append(&root.path().join("notices"), "..", "efr: x").unwrap(), None);
    assert!(!root.path().join("notices").exists());
}

#[test]
fn a_prompt_that_did_not_run_is_named_by_its_conversation_and_never_quoted() {
    let conversation: ConversationId = "0192f0c1-7a00-7000-8000-000000000003".parse().unwrap();
    assert_eq!(
        not_run(conversation, 1),
        format!(
            "efr restarted; a queued prompt did not run; see it with efr history {conversation} and send it again"
        )
    );
    assert!(not_run(conversation, 3).starts_with("efr restarted; 3 queued prompts did not run;"));
}

#[test]
fn a_notice_shows_a_stand_in_for_each_format_character() {
    // The title of the conversation turns around on the screen.
    let approval = Event::ApprovalRequested {
        turn_id: turn(),
        call_id: CallId::from_uuid(uuid::Uuid::from_u128(2)),
        summary: "write /home/u/\u{202e}fdp.sh\u{200b}".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };

    let text = line(&approval, Some("ti\ttle\u{2066}"), None).unwrap();

    assert!(!text.contains(['\u{202e}', '\u{200b}', '\u{2066}']), "{text:?}");
    // A tab of a title is a blank: only the marks of the roles are tabs.
    assert_eq!(text, "warning\tefr: a question waits in \"ti tle\u{fffd}\"");
}

/// A job's end with how it ended.
fn job_ended(state: JobState, exit_code: Option<i32>, stopped_by: Option<JobStopBy>) -> Event {
    Event::JobEnded {
        job_id: JobId::nth(3),
        state,
        exit_code,
        stopped_by,
        output_bytes: 2048,
        ran_secs: 60,
        tail: "the last line".to_owned(),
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

/// LN7-Notices: the plain text of a job row is the protocol's words, muted, with no
/// `efr:` and no title.
#[test]
fn job_ended_notice_line() {
    let title = Some("run the dev server");
    let cases = [
        (job_ended(JobState::TimedOut, None, Some(JobStopBy::TimeLimit)), "timed out after 1m 00s"),
        (job_ended(JobState::Stopped, None, Some(JobStopBy::User)), "stopped by you"),
        (job_ended(JobState::Stopped, None, Some(JobStopBy::Model)), "stopped by the model"),
        (
            job_ended(JobState::Stopped, None, Some(JobStopBy::DaemonRestart)),
            "stopped because efrd restarted",
        ),
        (job_ended(JobState::Failed, None, None), "failed to start or run \u{b7} efr jobs"),
    ];
    for (event, what) in cases {
        assert_eq!(
            line(&event, title, None).as_deref(),
            Some(format!("muted\tjob j3 {what}").as_str())
        );
    }
    let Event::JobEnded { job_id, state, exit_code, output_bytes, ran_secs, tail, .. } =
        job_ended(JobState::Stopped, None, Some(JobStopBy::Guard))
    else {
        unreachable!()
    };
    let lost = Event::JobEnded {
        job_id,
        state,
        exit_code,
        stopped_by: Some(JobStopBy::Guard),
        output_bytes,
        ran_secs,
        tail,
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: Vec::new(),
        quarantined: true,
        survivors: vec!["sleep".to_owned(), "node".to_owned()],
        launcher_lost: true,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
        command: Some("npm run dev".to_owned()),
    };
    assert_eq!(
        line(&lost, title, None).as_deref(),
        Some(
            "muted\tjob j3 stopped: it changed git settings (quarantined) \u{b7} npm run dev \
             \u{b7} processes of the job may still run"
        )
    );
}

/// LN8-Floor: a path that a stopped job made reads from `~`.
#[test]
fn a_job_row_names_a_path_below_the_home_directory_from_the_tilde() {
    let Event::JobEnded { job_id, output_bytes, tail, .. } =
        job_ended(JobState::Stopped, None, Some(JobStopBy::Guard))
    else {
        unreachable!()
    };
    let made = efr_protocol::SurfaceChange {
        path: "/home/u/.config/autostart".into(),
        rule: efr_protocol::FLOOR_CREATED.to_owned(),
        key: None,
        quarantined: true,
        does: None,
        dir: true,
    };
    let stopped = Event::JobEnded {
        job_id,
        state: JobState::Stopped,
        exit_code: None,
        stopped_by: Some(JobStopBy::Guard),
        output_bytes,
        ran_secs: 3,
        tail,
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: vec![made],
        quarantined: true,
        survivors: Vec::new(),
        launcher_lost: false,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
        command: Some("./install.sh".to_owned()),
    };
    let known = Known { home: Some(std::path::Path::new("/home/u")), ..Known::default() };

    assert_eq!(
        line_with(&stopped, None, None, known).as_deref(),
        Some(
            "muted\tjob j3 stopped: it made ~/.config/autostart (quarantined) \u{b7} ./install.sh"
        )
    );
}

/// LN7-Notices: a job whose command ended by itself names how long it ran and its
/// command; a failed exit code is in the error role and the line ends with `· efr
/// jobs`.
#[test]
fn a_job_that_ended_by_itself_is_the_line_of_the_design() {
    let Event::JobEnded { job_id, state, output_bytes, tail, .. } =
        job_ended(JobState::Exited, Some(0), None)
    else {
        unreachable!()
    };
    let ended = |code: i32, secs: u64, command: Option<&str>| Event::JobEnded {
        job_id: job_id.clone(),
        state,
        exit_code: Some(code),
        stopped_by: None,
        output_bytes,
        ran_secs: secs,
        tail: tail.clone(),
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
        command: command.map(str::to_owned),
    };
    assert_eq!(
        line(&ended(0, 252, Some("npm run build")), Some("x"), None).as_deref(),
        Some("muted\tjob j3 ended after 4m 12s \u{b7} npm run build")
    );
    assert_eq!(
        line(&ended(101, 42, Some("cargo test --workspace")), Some("x"), None).as_deref(),
        Some(
            "muted\tjob j3 ended after 42s  \terror\texit 101\tmuted\t \u{b7} cargo test \
             --workspace \u{b7} efr jobs"
        )
    );
    // Without the job's command, as from an efrd before v0.0.17, the line ends after
    // the code.
    assert_eq!(
        line(&ended(3, 3_725, None), Some("x"), None).as_deref(),
        Some("muted\tjob j3 ended after 1h 02m 05s  \terror\texit 3\tmuted\t \u{b7} efr jobs")
    );
    // A command line never breaks the line, and a tab of it never makes a mark.
    let text = line(&ended(0, 1, Some("a\tb\nc")), None, None).unwrap();
    assert_eq!(text, "muted\tjob j3 ended after 1s \u{b7} a b c");
    // The words of the end come first, so the same words in the command stay muted.
    let text = line(&ended(7, 1, Some("echo exit 7")), None, None).unwrap();
    assert_eq!(
        text,
        "muted\tjob j3 ended after 1s  \terror\texit 7\tmuted\t \u{b7} echo exit 7 \u{b7} efr jobs"
    );
    // A long command is cut first, so the line keeps where the output is.
    let text = line(&ended(1, 1, Some(&"x".repeat(300))), None, None).unwrap();
    assert!(text.ends_with("... \u{b7} efr jobs"), "{text}");
}

/// A line of pieces over its limit is cut as one text: the roles of its start stay.
#[test]
fn a_cut_of_pieces_keeps_their_roles_and_ends_with_the_mark() {
    let pieces = || vec![("muted", "head  ".to_owned()), ("error", "ex...".to_owned())];
    assert_eq!(crate::notices::cut_pieces(pieces(), 12), pieces());
    assert_eq!(
        crate::notices::cut_pieces(pieces(), 11),
        [("muted", "head  ".to_owned()), ("error", "ex...".to_owned())]
    );
    assert_eq!(crate::notices::cut_pieces(pieces(), 9), [("muted", "head  ...".to_owned())]);
}

#[test]
fn held_notice_line_names_reason() {
    let held = |reason, limit, limit_of| Event::JobNoticeHeld {
        job_id: JobId::nth(2),
        source_seq: Seq::new(7),
        reason,
        limit,
        limit_of,
    };
    let (conversation, daemon) = (Some(WakeLimitOf::Conversation), Some(WakeLimitOf::Daemon));
    let cases = [
        (HeldReason::NotAuto, None, None, "the conversation is not in auto"),
        (HeldReason::WakeLimit, None, None, "the hourly limit of notice turns is reached"),
        (
            HeldReason::WakeLimit,
            Some(6),
            conversation,
            "this conversation reached its 6 notice turns this hour",
        ),
        (
            HeldReason::WakeLimit,
            Some(12),
            daemon,
            "the hourly limit of all conversations (12) is reached",
        ),
        (HeldReason::WakeTurnJob, None, None, "job of a wake turn"),
        (HeldReason::DaemonRestart, None, None, "efrd restarted"),
        (HeldReason::WakesOff, None, conversation, "jobs.max_wakes_per_hour is 0"),
        (HeldReason::WakesOff, None, daemon, "jobs.max_wakes_per_hour_daemon is 0"),
    ];
    for (reason, limit, limit_of, why) in cases {
        assert_eq!(
            line(&held(reason, limit, limit_of), Some("fix nginx"), None).as_deref(),
            Some(format!("muted\tjob j2 waits for your next prompt \u{b7} {why}").as_str())
        );
    }
}

#[test]
fn port_forward_notice_line_keeps_the_url_whole() {
    let forwarded = |outcome, reason: Option<&str>| Event::JobPortForwarded {
        job_id: JobId::nth(1),
        listen: "127.0.0.1".to_owned(),
        port: 8765,
        outcome,
        by_job: None,
        reason: reason.map(str::to_owned),
    };
    assert_eq!(
        line(&forwarded(ForwardOutcome::Forwarded, None), Some("dev server"), None).as_deref(),
        Some("efr: dev server: job j1 listens on 127.0.0.1:8765 -> http://localhost:8765")
    );
    assert_eq!(
        line(&forwarded(ForwardOutcome::InUse, None), None, None).as_deref(),
        Some(
            "efr: a conversation: job j1 listens on 127.0.0.1:8765; not forwarded: \
             127.0.0.1:8765 is in use on this machine"
        )
    );
    let off = forwarded(ForwardOutcome::Stopped, Some("jobs.forward_ports is off"));
    assert_eq!(
        line(&off, Some("dev"), None).as_deref(),
        Some("efr: dev: job j1: port 8765 is no longer forwarded (jobs.forward_ports is off)")
    );
    let long = "t".repeat(400);
    let text = line(&forwarded(ForwardOutcome::Forwarded, None), Some(&long), None).unwrap();
    assert!(
        text.ends_with(": job j1 listens on 127.0.0.1:8765 -> http://localhost:8765"),
        "{text}"
    );
    assert!(text.chars().count() <= 200, "{text}");
}

fn completed() -> Event {
    Event::TurnCompleted {
        turn_id: turn(),
        usage: None,
        changes: None,
        context: None,
        stop: None,
        undo: None,
    }
}

/// An event of the page of a turn.
fn envelope(seq: u64, event: Event) -> EventEnvelope {
    EventEnvelope {
        seq: Seq::new(seq),
        conversation_id: None,
        at: jiff::Timestamp::UNIX_EPOCH,
        event,
    }
}

/// D2: the line names the jobs and the title, and says where the answer is; it holds
/// no text of the answer.
#[test]
fn wake_turn_finished_names_the_job() {
    let wake = wake_of("job notice: j2", Seq::new(5));
    assert_eq!(wake, Wake { jobs: "j2".to_owned(), first: Seq::new(5) });
    assert_eq!(
        line(&completed(), Some("fix nginx"), Some(&wake)).as_deref(),
        Some("efr: job notice turn finished (job j2): fix nginx; ,last shows it")
    );
    let two = Wake { jobs: "j2, j3".to_owned(), first: Seq::new(5) };
    assert_eq!(
        line(&completed(), Some("fix nginx"), Some(&two)).as_deref(),
        Some("efr: job notice turn finished (jobs j2, j3): fix nginx; ,last shows it")
    );
    // A long title is cut, and the hint stays at the end of the one line.
    let text = line(&completed(), Some(&"y".repeat(400)), Some(&wake)).unwrap();
    assert_eq!(text.chars().count(), 200);
    assert!(text.ends_with("...; ,last shows it"), "{text}");
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "the provider stream broke"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    // TM-Endings 7.2, frame 2: nobody saw the turn, so its head is in the error role.
    assert_eq!(
        line(&failed, Some("fix nginx"), Some(&wake)).as_deref(),
        Some(
            "error\tefr: job notice turn failed (job j2)\tmuted\t: fix nginx: the provider \
             stream broke"
        )
    );
}

#[test]
fn a_failed_job_notice_turn_keeps_its_login_hint_and_one_short_line() {
    let wake = Wake { jobs: "j2".to_owned(), first: Seq::new(5) };
    let failed = |code, message: &str| Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(code, message),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };

    let text =
        line(&failed(ErrorCode::Unauthorized, &"x".repeat(400)), Some("t"), Some(&wake)).unwrap();

    let pieces: Vec<&str> = text.split('\t').collect();
    assert_eq!(pieces[..3], ["error", "efr: job notice turn failed (job j2)", "muted"]);
    assert!(pieces[3].ends_with("...; run efr login openai"), "{text}");
    assert_eq!(pieces[1].chars().count() + pieces[3].chars().count(), 200);
    let text = line(&failed(ErrorCode::Internal, "a\nb\tc"), Some("t"), Some(&wake)).unwrap();
    assert_eq!(text, "error\tefr: job notice turn failed (job j2)\tmuted\t: t: a b c");
}

/// The conversation of the marked lines.
fn marked_conversation() -> ConversationId {
    "019a7c02-7a00-7000-8000-000000000003".parse().unwrap()
}

/// What the notice task knows of the event `seq` of [`marked_conversation`].
fn at(seq: u64) -> Known<'static> {
    Known {
        conversation: Some(marked_conversation()),
        seq: Some(Seq::new(seq)),
        ..Known::default()
    }
}

/// D1: the end of a job notice turn and each job row get the mark of the events that
/// `efr notice` shows, then their plain pieces. The mark is a role word with an empty
/// text, so a line is still pairs of a role and a text.
#[test]
fn the_rows_that_efr_notice_renders_are_marked_with_their_events() {
    let id = marked_conversation();
    let wake = Wake { jobs: "j2".to_owned(), first: Seq::new(5) };
    assert_eq!(
        line_with(&completed(), Some("fix nginx"), Some(&wake), at(12)).unwrap(),
        format!(
            "view:{id}:5-12\t\tmuted\tefr: job notice turn finished (job j2): fix nginx; ,last \
             shows it"
        )
    );
    let failed = Event::TurnFailed {
        turn_id: turn(),
        error: ErrorBody::new(ErrorCode::Internal, "overloaded"),
        usage: None,
        context: None,
        changes: None,
        undo: None,
        account_out: None,
    };
    assert_eq!(
        line_with(&failed, Some("t"), Some(&wake), at(12)).unwrap(),
        format!(
            "view:{id}:5-12\t\terror\tefr: job notice turn failed (job j2)\tmuted\t: t: overloaded"
        )
    );
    let ended = job_ended(JobState::Stopped, None, Some(JobStopBy::User));
    assert_eq!(
        line_with(&ended, None, None, at(9)).unwrap(),
        format!("view:{id}:9-9\t\tmuted\tjob j3 stopped by you")
    );
    let held = Event::JobNoticeHeld {
        job_id: JobId::nth(7),
        source_seq: Seq::new(8),
        reason: HeldReason::WakeLimit,
        limit: Some(12),
        limit_of: Some(WakeLimitOf::Daemon),
    };
    assert_eq!(
        line_with(&held, None, None, at(9)).unwrap(),
        format!(
            "view:{id}:9-9\t\tmuted\tjob j7 waits for your next prompt \u{b7} the hourly limit of \
             all conversations (12) is reached"
        )
    );
    let forwarded = Event::JobPortForwarded {
        job_id: JobId::nth(1),
        listen: "127.0.0.1".to_owned(),
        port: 8765,
        outcome: ForwardOutcome::Forwarded,
        by_job: None,
        reason: None,
    };
    let text = line_with(&forwarded, Some("dev"), None, at(4)).unwrap();
    assert!(
        text.starts_with(&format!("view:{id}:4-4\t\tmuted\tefr: dev: job j1 listens")),
        "{text}"
    );
    for text in [line_with(&ended, None, None, at(9)).unwrap(), text] {
        let pieces: Vec<&str> = text.split('\t').collect();
        assert_eq!(pieces.len() % 2, 0, "pairs of a role and a text: {text:?}");
        assert_eq!(pieces[1], "", "the mark has no text: {text:?}");
    }
}

/// LN7-Notices: a batch of a watch is a row of its own above a waiting prompt
/// (`↳ job j5 matched: error: worker 2 exited`). The range of the
/// job notice turn that it starts begins at the turn's first `job_notice`, after it.
/// The job wrote the line, so a tab or a control character in it becomes a space.
#[test]
fn a_matched_line_of_a_watch_is_a_marked_row() {
    let id = marked_conversation();
    let matched = |line: &str, more: Vec<String>, dropped| Event::JobWatchMatched {
        job_id: JobId::nth(5),
        line: line.to_owned(),
        more,
        dropped,
        wakes_left: 2,
        no_route: 0,
    };
    assert_eq!(
        line_with(&matched("error: worker 2 exited", Vec::new(), 0), Some("t"), None, at(7))
            .unwrap(),
        format!("view:{id}:7-7\t\tmuted\tjob j5 matched: error: worker 2 exited")
    );
    let batch = matched("FAIL src/app.test.ts", vec!["FAIL b".to_owned()], 18);
    assert_eq!(
        line(&batch, None, None).as_deref(),
        Some("muted\tjob j5 matched 20 lines (19 not shown): FAIL src/app.test.ts")
    );
    let text = line(&matched("a\tb\u{1b}[31m", Vec::new(), 0), None, None).unwrap();
    assert_eq!(text, "muted\tjob j5 matched: a b [31m");
    // NOTE: the cut counts characters, not bytes, and never splits one.
    let long = line(&matched(&"\u{e9}\u{65e5}".repeat(2500), Vec::new(), 0), None, None).unwrap();
    let pieces: Vec<&str> = long.split('\t').collect();
    assert_eq!(pieces.len(), 2, "{long:?}");
    assert_eq!(pieces[1].chars().count(), 200);
    assert!(pieces[1].starts_with("job j5 matched: \u{e9}\u{65e5}"), "{long:?}");
    assert!(pieces[1].ends_with("..."), "{long:?}");
}

/// A line that `efr notice` does not render keeps its form, also when the notice task
/// knows its conversation and its event; and with neither, no row is marked.
#[test]
fn the_other_lines_and_a_line_with_no_event_get_no_mark() {
    assert_eq!(
        line_with(&completed(), Some("fix nginx"), None, at(12)).as_deref(),
        Some("efr: turn finished: fix nginx")
    );
    assert_eq!(
        line_with(&question(), None, None, at(12)).as_deref(),
        Some("warning\tefr: a question waits in a conversation \u{b7} ,resume 019a7c02")
    );
    let ended = job_ended(JobState::Stopped, None, Some(JobStopBy::User));
    let no_seq = Known { conversation: Some(marked_conversation()), ..Known::default() };
    assert_eq!(
        line_with(&ended, None, None, no_seq).as_deref(),
        Some("muted\tjob j3 stopped by you")
    );
}

/// The cut of a long title leaves the mark whole: the mark is not a part of the text
/// that `MAX_CHARS` counts.
#[test]
fn a_long_title_is_cut_after_the_mark() {
    let wake = Wake { jobs: "j2".to_owned(), first: Seq::new(5) };
    let text = line_with(&completed(), Some(&"y".repeat(400)), Some(&wake), at(12)).unwrap();

    let mark = format!("view:{}:5-12\t\tmuted\t", marked_conversation());
    let rest = text.strip_prefix(&mark).unwrap_or_else(|| panic!("{text:?}"));
    assert_eq!(rest.chars().count(), 200);
    assert!(rest.ends_with("...; ,last shows it"), "{rest}");
}

#[tokio::test]
async fn the_store_names_a_job_notice_turn_and_its_first_notice() {
    let clock = efr_test_support::TestClock::new();
    let store = efr_test_support::TestStore::open(clock.shared()).await.unwrap();
    let conversation: ConversationId = "0192f0c1-7a00-7000-8000-000000000003".parse().unwrap();
    let notice = |job: u32, woke: bool| Event::JobNotice {
        conversation_id: conversation,
        turn_id: turn(),
        job_id: JobId::nth(job),
        notice_kind: efr_protocol::NoticeKind::Exited,
        woke,
        source_seq: Seq::new(1),
        not_user_input: true,
        text: "<job/>".to_owned(),
        facts: None,
    };
    let created =
        Event::ConversationCreated { origin: efr_protocol::Origin::Shell, tty: None, route: None };
    let said = Event::AssistantMessageCompleted {
        turn_id: turn(),
        index: 0,
        text: "Both jobs passed.".to_owned(),
    };
    let committed = store
        .writer()
        .append(
            efr_store::Batch::new()
                .event(conversation, created)
                .event(conversation, notice(2, true))
                .event(conversation, notice(3, true))
                .event(conversation, said)
                .event(conversation, completed()),
        )
        .await
        .unwrap();
    let end = committed.events().last().unwrap().clone();
    let first = committed.events()[1].seq;

    let wake = crate::notices::wake_turn(store.readers(), conversation, &end).await;

    let jobs = "j2, j3".to_owned();
    assert_eq!(wake, Some(Wake { jobs, first }));
    let other = envelope(end.seq.get(), Event::TurnCancelled { turn_id: turn() });
    assert_eq!(crate::notices::wake_turn(store.readers(), conversation, &other).await, None);
}
