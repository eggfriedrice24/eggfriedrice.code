use std::path::Path;
use std::time::Duration;

use pretty_assertions::assert_eq;
use rstest::rstest;
use serde_json::json;

use super::{GuardForm, GuardFound, JobFacts, JobGap, JobPart};
use crate::{FLOOR_CREATED, HeldReason, JobId, JobState, JobStopBy, SurfaceChange, WakeLimitOf};

/// The running time as `efr_stdx::text::elapsed` writes it, for the cases here.
fn elapsed(time: Duration) -> String {
    let seconds = time.as_secs();
    match seconds {
        0..60 => format!("{seconds}s"),
        _ => format!("{}m {:02}s", seconds / 60, seconds % 60),
    }
}

fn ended(
    n: u32,
    state: JobState,
    exit_code: Option<i32>,
    stopped_by: Option<JobStopBy>,
) -> JobFacts {
    JobFacts::Ended {
        job_id: JobId::nth(n),
        state,
        exit_code,
        stopped_by,
        ran_secs: 252,
        command: Some("npm run build".into()),
        surface_changes: Vec::new(),
        quarantined: false,
        still_runs: false,
    }
}

/// The whole row of `facts`: the parts of its words in the whole form, with ` · `
/// between them, as efrd's notice line writes them with no cut.
fn plain(facts: &JobFacts) -> String {
    let words = facts.words(elapsed, Some(Path::new("/home/u")));
    let mut text = String::new();
    for (_, gap, part) in words.parts(GuardForm::Whole) {
        text.push_str(gap.text(" \u{b7} "));
        text.push_str(&part);
    }
    text
}

#[rstest]
#[case::exit_0(
    ended(3, JobState::Exited, Some(0), None),
    "job j3 ended after 4m 12s \u{b7} npm run build"
)]
#[case::a_failed_exit(
    ended(4, JobState::Exited, Some(101), None),
    "job j4 ended after 4m 12s  exit 101 \u{b7} npm run build \u{b7} efr jobs"
)]
#[case::stopped_by_you(
    ended(2, JobState::Stopped, None, Some(JobStopBy::User)),
    "job j2 stopped by you \u{b7} npm run build"
)]
#[case::the_time_limit(
    ended(2, JobState::TimedOut, None, Some(JobStopBy::TimeLimit)),
    "job j2 timed out after 4m 12s \u{b7} npm run build"
)]
#[case::efrd_restarted(
    ended(2, JobState::Stopped, None, Some(JobStopBy::DaemonRestart)),
    "job j2 stopped because efrd restarted \u{b7} npm run build"
)]
#[case::failed_to_run(
    ended(2, JobState::Failed, None, None),
    "job j2 failed to start or run \u{b7} npm run build \u{b7} efr jobs"
)]
fn the_plain_text_of_an_end_follows_ln7_notices(#[case] facts: JobFacts, #[case] want: &str) {
    assert_eq!(plain(&facts), want);
}

#[test]
fn the_mark_of_an_end_follows_how_it_ended() {
    assert!(ended(4, JobState::Exited, Some(101), None).failed());
    assert!(!ended(3, JobState::Exited, Some(0), None).failed());
    assert!(ended(2, JobState::Stopped, None, Some(JobStopBy::User)).stopped());
    assert!(ended(2, JobState::TimedOut, None, None).stopped());
    assert!(!ended(3, JobState::Exited, Some(0), None).stopped());
}

#[test]
fn an_end_with_no_command_has_no_command_part() {
    let facts = JobFacts::Ended {
        job_id: JobId::nth(1),
        state: JobState::Exited,
        exit_code: Some(0),
        stopped_by: None,
        ran_secs: 42,
        command: None,
        surface_changes: Vec::new(),
        quarantined: false,
        still_runs: true,
    };
    assert_eq!(plain(&facts), "job j1 ended after 42s \u{b7} processes of the job may still run");
}

/// R3-3: the wire carries a cut command with no mark, and the words and their parts
/// keep it as the wire has it: each client writes its own mark.
#[test]
fn a_cut_command_has_no_mark_in_the_words() {
    let cut = "x".repeat(crate::JOB_COMMAND_CHARS);
    let facts = JobFacts::Ended {
        job_id: JobId::nth(1),
        state: JobState::Exited,
        exit_code: Some(0),
        stopped_by: None,
        ran_secs: 42,
        command: Some(cut.clone()),
        surface_changes: Vec::new(),
        quarantined: false,
        still_runs: false,
    };
    assert_eq!(plain(&facts), format!("job j1 ended after 42s \u{b7} {cut}"));
    let words = facts.words(|_| String::new(), None);
    assert_eq!(words.command.as_deref(), Some(cut.as_str()));
    assert!(crate::command_cut(&cut));
}

fn change(path: &str, rule: &str) -> SurfaceChange {
    SurfaceChange {
        path: path.into(),
        rule: rule.into(),
        key: None,
        quarantined: true,
        does: None,
        dir: false,
    }
}

#[rstest]
#[case::a_new_folder(
    vec![change("/home/u/.config/autostart", FLOOR_CREATED)],
    "job j3 stopped: it made ~/.config/autostart (quarantined) \u{b7} ./install.sh"
)]
#[case::git_settings(
    vec![change("/home/u/p/app/.git/config", "config_code_key")],
    "job j3 stopped: it changed git settings (quarantined) \u{b7} ./install.sh"
)]
#[case::both_kinds(
    vec![
        change("/home/u/p/app/.git/config", "config_code_key"),
        change("/home/u/.config/autostart", FLOOR_CREATED),
    ],
    "job j3 stopped: it changed git settings and made ~/.config/autostart \u{b7} ./install.sh"
)]
fn a_stop_by_the_surface_guard_names_what_the_job_made(
    #[case] changes: Vec<SurfaceChange>,
    #[case] want: &str,
) {
    let facts = JobFacts::Ended {
        job_id: JobId::nth(3),
        state: JobState::Stopped,
        exit_code: None,
        stopped_by: Some(JobStopBy::Guard),
        ran_secs: 3,
        command: Some("./install.sh".into()),
        surface_changes: changes,
        quarantined: true,
        still_runs: false,
    };
    assert_eq!(plain(&facts), want);
}

/// The forms of the words of the guard, from the most to the least (LN8-Floor 2 at 100
/// and 60 columns).
#[test]
fn the_words_of_the_guard_have_a_bare_and_a_short_form() {
    let found = |git: bool, made: &[&str]| GuardFound {
        git,
        made: made.iter().map(|path| (*path).to_owned()).collect(),
        quarantined: true,
        stopped: true,
    };
    let folder = found(false, &["~/.config/autostart"]);
    assert_eq!(folder.words(GuardForm::Whole), "it made ~/.config/autostart (quarantined)");
    assert_eq!(folder.words(GuardForm::Bare), "it made ~/.config/autostart");
    assert_eq!(folder.words(GuardForm::Short), "~/.config/autostart");
    let git = found(true, &[]);
    assert_eq!(git.words(GuardForm::Whole), "it changed git settings (quarantined)");
    assert_eq!(git.words(GuardForm::Bare), "it changed git settings");
    assert_eq!(git.words(GuardForm::Short), "git settings");
    let both = found(true, &["~/.config/autostart"]);
    assert_eq!(
        both.words(GuardForm::Whole),
        "it changed git settings and made ~/.config/autostart"
    );
    assert_eq!(both.words(GuardForm::Short), "git settings and ~/.config/autostart");
}

/// A job that ended by itself and changed git settings still says so, as a part of its
/// own; the parts of the words keep the exit status and the command apart.
#[test]
fn an_end_that_changed_git_settings_names_them_in_a_part_of_its_own() {
    let facts = JobFacts::Ended {
        job_id: JobId::nth(3),
        state: JobState::Exited,
        exit_code: Some(2),
        stopped_by: None,
        ran_secs: 42,
        command: Some("./setup.sh".into()),
        surface_changes: vec![change("/home/u/p/app/.git/config", "config_code_key")],
        quarantined: true,
        still_runs: false,
    };
    assert_eq!(
        plain(&facts),
        "job j3 ended after 42s  exit 2 \u{b7} it changed git settings (quarantined) \u{b7} \
         ./setup.sh \u{b7} efr jobs"
    );
    let words = facts.words(elapsed, None);
    assert_eq!(words.head, "job j3 ended after 42s");
    assert_eq!(words.exit, Some(2));
    assert_eq!(words.command.as_deref(), Some("./setup.sh"));
    assert!(words.output && !words.still_runs);
    let parts: Vec<(JobPart, JobGap)> =
        words.parts(GuardForm::Short).into_iter().map(|(part, gap, _)| (part, gap)).collect();
    assert_eq!(
        parts,
        [
            (JobPart::Head, JobGap::None),
            (JobPart::Exit, JobGap::Two),
            (JobPart::Guard, JobGap::Separator),
            (JobPart::Command, JobGap::Separator),
            (JobPart::Output, JobGap::Separator),
        ]
    );
    assert_eq!(words.parts(GuardForm::Short)[2].2, "git settings");
}

#[rstest]
#[case::one_line(1, "job j5 matched: error: worker 2 exited")]
#[case::a_batch(20, "job j5 matched 20 lines (19 not shown): error: worker 2 exited")]
fn a_match_counts_the_lines_that_it_does_not_show(#[case] lines: u32, #[case] want: &str) {
    let facts =
        JobFacts::Matched { job_id: JobId::nth(5), line: "error: worker 2 exited".into(), lines };
    assert_eq!(plain(&facts), want);
}

/// The matched line is a part of its own after the count, so a client cuts only the
/// line, also when the job id or the line holds `: `.
#[test]
fn the_matched_line_is_a_part_after_the_count() {
    let facts = JobFacts::Matched { job_id: JobId::nth(5), line: "a: b".into(), lines: 3 };
    assert_eq!(
        facts.words(elapsed, None).parts(GuardForm::Whole),
        [
            (JobPart::Head, JobGap::None, "job j5 matched 3 lines (2 not shown)".to_owned()),
            (JobPart::Line, JobGap::Colon, "a: b".to_owned()),
        ]
    );
}

#[test]
fn a_refused_send_keeps_the_words_of_its_row() {
    let facts = JobFacts::Refused { job_id: JobId::nth(3), after_secs: 40, no_route: 5 };
    assert_eq!(
        plain(&facts),
        "job j3: 40 s after its start, the sandbox refused 5 tries to reach the network; it \
         still runs"
    );
}

#[test]
fn a_held_notice_names_the_limit_that_held_it() {
    let facts = JobFacts::Held {
        job_id: JobId::nth(7),
        reason: HeldReason::WakeLimit,
        limit: Some(12),
        limit_of: Some(WakeLimitOf::Daemon),
    };
    assert_eq!(
        plain(&facts),
        "job j7 waits for your next prompt \u{b7} the hourly limit of all conversations (12) is \
         reached"
    );
}

#[test]
fn a_kind_that_this_build_does_not_know_reads_as_unknown_with_no_text() {
    let facts: JobFacts =
        serde_json::from_value(json!({"kind": "paused", "job_id": "j1"})).unwrap();
    assert_eq!(facts, JobFacts::Unknown);
    assert_eq!(plain(&facts), "");
    assert_eq!(facts.job_id(), None);
}

#[test]
fn the_facts_of_an_event_come_from_its_members() {
    let held = crate::Event::JobNoticeHeld {
        job_id: JobId::nth(7),
        source_seq: crate::Seq::new(9),
        reason: HeldReason::WakeLimit,
        limit: Some(6),
        limit_of: Some(WakeLimitOf::Conversation),
    };
    let facts = JobFacts::of(&held).unwrap();
    assert_eq!(
        plain(&facts),
        "job j7 waits for your next prompt \u{b7} this conversation reached its 6 notice turns \
         this hour"
    );
    let matched = crate::Event::JobWatchMatched {
        job_id: JobId::nth(6),
        line: "FAIL src/app.test.ts".into(),
        more: vec!["FAIL src/b.test.ts".into()],
        dropped: 18,
        wakes_left: 2,
        no_route: 0,
    };
    let facts = JobFacts::of(&matched).unwrap();
    assert_eq!(plain(&facts), "job j6 matched 20 lines (19 not shown): FAIL src/app.test.ts");
    let refused = crate::Event::JobRefused { job_id: JobId::nth(3), after_secs: 40, no_route: 1 };
    assert!(plain(&JobFacts::of(&refused).unwrap()).contains("refused 1 try "));
    let notice = crate::Event::JobNotice {
        conversation_id: "01928c4e-7a3b-7c1d-8e2f-000000000002".parse().unwrap(),
        turn_id: "01928c4e-7a3b-7c1d-8e2f-000000000001".parse().unwrap(),
        job_id: JobId::nth(7),
        notice_kind: crate::NoticeKind::Exited,
        woke: false,
        source_seq: crate::Seq::new(9),
        not_user_input: true,
        text: String::new(),
        facts: Some(Box::new(facts.clone())),
    };
    assert_eq!(JobFacts::of(&notice), Some(facts));
}
