use pretty_assertions::assert_eq;
use serde_json::json;

use super::{
    ForwardOutcome, HeldReason, JOB_COMMAND_CHARS, JobId, JobInfo, JobState, JobStopBy, MovedCall,
    NoticeKind, PortForward, WakeLimitOf, command_cut, command_line,
};

#[test]
fn forward_outcome_reads_unknown_value() {
    for outcome in ForwardOutcome::ALL {
        let text = serde_json::to_value(outcome).unwrap();
        assert_eq!(text, json!(outcome.as_str()));
        assert_eq!(serde_json::from_value::<ForwardOutcome>(text).unwrap(), outcome);
    }
    let later: ForwardOutcome = serde_json::from_value(json!("remapped")).unwrap();
    assert_eq!(later, ForwardOutcome::Unknown);
    let forward = PortForward { listen: "::1".to_owned(), port: 5173 };
    assert_eq!(serde_json::to_value(&forward).unwrap(), json!({ "listen": "::1", "port": 5173 }));
}

#[test]
fn job_id_round_trip_and_refuses_bad_ids() {
    for n in [1, 3, 10, 999_999_999] {
        let id = JobId::nth(n);
        assert_eq!(id.as_str(), format!("j{n}"));
        assert_eq!(id.number(), Some(n));
        let text = serde_json::to_string(&id).unwrap();
        assert_eq!(serde_json::from_str::<JobId>(&text).unwrap(), id);
        assert_eq!(id.to_string().parse::<JobId>().unwrap(), id);
    }
    assert_eq!(JobId::nth(0), JobId::nth(1), "the first job is j1");
    for bad in ["", "j", "j0", "j01", "J3", "3", "j3 ", "j-3", "j1234567890", "j3a", "jj3", "j３"]
    {
        assert!(serde_json::from_value::<JobId>(json!(bad)).is_err(), "{bad:?} is refused");
        assert!(bad.parse::<JobId>().is_err(), "{bad:?} does not parse");
    }
}

#[test]
fn job_state_reads_unknown_value() {
    for state in JobState::ALL {
        let text = serde_json::to_value(state).unwrap();
        assert_eq!(text, json!(state.as_str()));
        assert_eq!(serde_json::from_value::<JobState>(text).unwrap(), state);
    }
    let later: JobState = serde_json::from_value(json!("paused")).unwrap();
    assert_eq!(later, JobState::Unknown);
    let later: JobStopBy = serde_json::from_value(json!("conversation_end")).unwrap();
    assert_eq!(later, JobStopBy::Unknown);
    for stop in JobStopBy::ALL {
        assert_eq!(serde_json::to_value(stop).unwrap(), json!(stop.as_str()));
    }
    assert!(serde_json::from_value::<JobState>(json!(3)).is_err(), "a number is no state");
    assert!(JobState::TimedOut.has_ended() && !JobState::Running.has_ended());
}

#[test]
fn held_reason_reads_unknown_value() {
    for reason in HeldReason::ALL {
        let text = serde_json::to_value(reason).unwrap();
        assert_eq!(text, json!(reason.as_str()));
        assert_eq!(serde_json::from_value::<HeldReason>(text).unwrap(), reason);
    }
    let later: HeldReason = serde_json::from_value(json!("quiet_hours")).unwrap();
    assert_eq!(later, HeldReason::Unknown);
    assert_eq!(serde_json::to_value(NoticeKind::Watch).unwrap(), json!("watch"));
}

/// An older client reads a `job_notice` of a kind that a newer efrd added: the event
/// still parses.
#[test]
fn notice_kind_reads_unknown_value() {
    let later: NoticeKind = serde_json::from_value(json!("guard")).unwrap();
    assert_eq!(later, NoticeKind::Unknown);
    for kind in NoticeKind::ALL {
        let text = serde_json::to_value(kind).unwrap();
        assert_eq!(serde_json::from_value::<NoticeKind>(text).unwrap(), kind);
    }
}

#[test]
fn a_job_of_the_model_has_no_moved_from_and_a_moved_job_round_trips() {
    let job = json!({
        "id": "j4",
        "conversation_id": "019a9b1c-3d00-7a10-8b20-000000000001",
        "turn_id": "019a9b1c-3d00-7a10-8b20-000000000002",
        "call_id": "019a9b1c-3d00-7a10-8b20-000000000004",
        "command": "make",
        "launch": { "kind": "unsandboxed" },
        "state": "running",
        "started_at": "2026-10-21T10:00:42Z",
        "ends_by": "2026-10-21T11:00:42Z",
        "output": "/s/jobs/j4.out",
        "output_bytes": 0,
        "wakes": 0,
    });
    // A record from before the move existed reads with no moved call, and writes none.
    let read: JobInfo = serde_json::from_value(job.clone()).unwrap();
    assert_eq!(read.moved_from, None);
    assert_eq!(serde_json::to_value(&read).unwrap(), job);
    let mut moved = job;
    moved["moved_from"] = json!({
        "call_id": "019a9b1c-3d00-7a10-8b20-000000000004",
        "turn_id": "019a9b1c-3d00-7a10-8b20-000000000002",
        "after_secs": 42,
    });
    let read: JobInfo = serde_json::from_value(moved.clone()).unwrap();
    let from: MovedCall = read.moved_from.clone().unwrap();
    assert_eq!(from.after_secs, 42);
    assert_eq!(from.call_id, read.call_id, "the job names the call that it came from");
    assert!(from.exits.is_empty(), "no exits stay off the wire");
    assert!(!from.launcher, "a record without the launcher names a line typed into the shell");
    assert_eq!(serde_json::to_value(&read).unwrap(), moved);
    moved["moved_from"]["launcher"] = json!(true);
    let read: JobInfo = serde_json::from_value(moved.clone()).unwrap();
    assert!(read.moved_from.as_ref().unwrap().launcher);
    assert_eq!(serde_json::to_value(&read).unwrap(), moved);
}

#[rstest::rstest]
#[case::all_conversations(
    Some(12),
    Some(WakeLimitOf::Daemon),
    false,
    "the hourly limit of all conversations (12) is reached"
)]
#[case::all_conversations_short(
    Some(12),
    Some(WakeLimitOf::Daemon),
    true,
    "the hourly limit of all conversations is reached"
)]
#[case::this_conversation(
    Some(6),
    Some(WakeLimitOf::Conversation),
    false,
    "this conversation reached its 6 notice turns this hour"
)]
#[case::this_conversation_short(
    Some(6),
    Some(WakeLimitOf::Conversation),
    true,
    "this conversation reached 6 notice turns this hour"
)]
#[case::a_limit_of_one(
    Some(1),
    Some(WakeLimitOf::Conversation),
    false,
    "this conversation reached its 1 notice turn this hour"
)]
#[case::a_limit_of_one_short(
    Some(1),
    Some(WakeLimitOf::Conversation),
    true,
    "this conversation reached 1 notice turn this hour"
)]
#[case::an_older_efrd(None, None, false, "the hourly limit of notice turns is reached")]
#[case::an_unknown_limit(
    Some(3),
    Some(WakeLimitOf::Unknown),
    false,
    "the hourly limit of notice turns is reached"
)]
fn a_wake_limit_names_its_limit_and_number(
    #[case] limit: Option<u32>,
    #[case] limit_of: Option<WakeLimitOf>,
    #[case] short: bool,
    #[case] want: &str,
) {
    assert_eq!(HeldReason::WakeLimit.words(limit, limit_of, short), want);
}

#[test]
fn wakes_off_names_the_key_that_is_0() {
    let conversation = HeldReason::WakesOff.words(Some(0), Some(WakeLimitOf::Conversation), false);
    assert_eq!(conversation, "jobs.max_wakes_per_hour is 0");
    assert_eq!(HeldReason::WakesOff.words(None, None, true), "jobs.max_wakes_per_hour is 0");
    let daemon = HeldReason::WakesOff.words(Some(0), Some(WakeLimitOf::Daemon), false);
    assert_eq!(daemon, "jobs.max_wakes_per_hour_daemon is 0");
}

#[test]
fn the_other_reasons_keep_their_words() {
    assert_eq!(HeldReason::NotAuto.words(None, None, false), "the conversation is not in auto");
    assert_eq!(HeldReason::DaemonRestart.words(None, None, true), "efrd restarted");
    assert_eq!(
        HeldReason::Unknown.words(None, None, false),
        "for a reason that this efr does not know"
    );
}

#[test]
fn a_limit_that_this_build_does_not_know_reads_as_unknown() {
    let limit: WakeLimitOf = serde_json::from_value(json!("weekly")).unwrap();
    assert_eq!(limit, WakeLimitOf::Unknown);
}

#[test]
fn the_command_of_a_job_is_its_first_line_cut_to_its_limit() {
    assert_eq!(command_line("npm run build"), "npm run build");
    assert_eq!(command_line("\n  make -j8 \\\n  all"), "make -j8 \\");
    // NOTE: the wire text has no cut mark: each client writes its own (R3-3).
    let long = "x".repeat(JOB_COMMAND_CHARS + 5);
    let cut = command_line(&long);
    assert_eq!(cut, "x".repeat(JOB_COMMAND_CHARS));
    assert!(command_cut(&cut));
    let exact = "y".repeat(JOB_COMMAND_CHARS);
    assert_eq!(command_line(&exact), exact);
    let short = "y".repeat(JOB_COMMAND_CHARS - 1);
    assert!(!command_cut(&command_line(&short)));
    let wide = "é".repeat(JOB_COMMAND_CHARS + 1);
    assert_eq!(command_line(&wide).chars().count(), JOB_COMMAND_CHARS);
}
