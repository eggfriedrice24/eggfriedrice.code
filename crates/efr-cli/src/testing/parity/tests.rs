//! The cases of the parity of the live view and `efr history`: each turn plays on both
//! sides at 100 and 60 columns, and both show the same rows of work.

use std::path::PathBuf;

use efr_protocol::{
    ChangeKind, ContextUse, Event, FileChange, FileChanges, OtherFiles, RootFiles, Scope,
    TurnUndoInfo, Usage,
};
use efr_test_support::design::turns::{self, HOME, call, turn};
use serde_json::{Value, json};

use super::Played;

/// The widths of every case.
const WIDTHS: [u16; 2] = [100, 60];

/// Plays `script` at each width of [`WIDTHS`], in the short form; gives the rows of the
/// view at each width.
fn same_rows(script: &[(i64, Event)]) -> Vec<Vec<String>> {
    WIDTHS
        .iter()
        .map(|&cols| Played { turn: turn(), home: HOME, cols, full: false }.assert_same(script))
        .collect()
}

fn turn_started() -> Event {
    Event::TurnStarted {
        turn_id: turn(),
        cwd: PathBuf::from(format!("{HOME}/p/app")),
        scope: Scope::Project("019a9b1c-3d00-7a10-8b20-0000000000e1".parse().unwrap()),
        settings: Some(turns::auto()),
        unread_attachments: Vec::new(),
    }
}

fn started(n: u8, tool: &str, input: Value) -> Event {
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: call(n),
        tool: tool.to_owned(),
        input,
        manual_input: false,
        launch: None,
        freeform: false,
    }
}

/// The end of call `n`, which changed `changes`.
fn ended(n: u8, exit_code: Option<i32>, changes: Option<FileChanges>) -> Event {
    Event::ToolCallCompleted {
        turn_id: turn(),
        call_id: call(n),
        output: String::new(),
        truncated: false,
        is_error: false,
        exit_code,
        sandbox: None,
        refusal: None,
        changes,
        diff: None,
        proof: None,
        quiet: false,
        left_running: false,
        attachments: Vec::new(),
        refusal_kind: None,
        interrupted: false,
    }
}

fn file(path: &str, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind: ChangeKind::Modified,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

fn changes(files: Vec<FileChange>) -> FileChanges {
    FileChanges::from_files(files)
}

/// The end of the turn with `changes` and `undo`, 6 s after its start.
fn completed(changes: Option<FileChanges>, undo: TurnUndoInfo) -> (i64, Event) {
    let event = Event::TurnCompleted {
        turn_id: turn(),
        usage: Some(Usage::new(6_000, 300)),
        context: Some(ContextUse { tokens: 6_000, limit: 200_000, window: 200_000 }),
        changes,
        stop: None,
        undo: Some(undo),
    };
    (6_000, event)
}

/// What undo can take back of a turn that changed `files` files in the root `app`.
fn undoable(files: u32) -> TurnUndoInfo {
    TurnUndoInfo { undoable: true, roots: vec![RootFiles::new("app", files)], ..Default::default() }
}

/// The row that names `start` in `rows`.
fn row<'a>(rows: &'a [String], start: &str) -> &'a str {
    let found = rows.iter().find(|row| row.trim_start().starts_with(start));
    found.unwrap_or_else(|| panic!("no row starts with {start:?}: {rows:#?}"))
}

/// M2 of the real run of slice 1 (the b1 turn): a background job wrote `job.txt`, and
/// no call of the turn changed it. Both show the changes row with its name and no undo
/// hint, then what undo does not cover. The row of the job under its call is a job row,
/// which the step of the job rows (R6) adds.
#[test]
fn a_turn_whose_only_write_is_by_a_job() {
    let input = json!({ "command": "sleep 4; echo done > job.txt", "background": true });
    let undo =
        TurnUndoInfo { not_covered: vec!["app (a call did not finish)".to_owned()], ..undoable(1) };
    let script = vec![
        (0, turn_started()),
        (100, started(1, "shell", input)),
        (2_200, ended(1, Some(0), None)),
        completed(Some(changes(vec![file("job.txt", 1, 0)])), undo),
    ];
    for rows in same_rows(&script) {
        assert_eq!(row(&rows, "1 file changed"), "  1 file changed  +1  job.txt");
        assert_eq!(row(&rows, "not covered"), "  not covered: app (a call did not finish)");
    }
}

/// A shell call and a file tool changed a file each: the changes row names both in the
/// order of the calls, with the undo hint.
#[test]
fn a_turn_with_a_shell_call_and_a_file_tool() {
    let edit = json!({ "path": format!("{HOME}/p/app/src/main.rs"), "old_string": "a", "new_string": "b" });
    let script = vec![
        (0, turn_started()),
        (100, started(1, "edit", edit)),
        (200, ended(1, None, Some(changes(vec![file("src/main.rs", 1, 1)])))),
        (300, started(2, "shell", json!({ "command": "echo note >> notes.txt" }))),
        (400, ended(2, Some(0), Some(changes(vec![file("notes.txt", 1, 0)])))),
        completed(
            Some(changes(vec![file("src/main.rs", 1, 1), file("notes.txt", 1, 0)])),
            undoable(2),
        ),
    ];
    let wide = &same_rows(&script)[0];
    assert_eq!(
        row(wide, "2 files changed"),
        "  2 files changed  +2 -1  main.rs, notes.txt \u{b7} efr undo reverts them"
    );
}

/// A turn that only moved refs, another program, and what no snapshot covers (LN7-Ends).
#[test]
fn a_turn_of_refs_another_program_and_what_is_not_covered() {
    let refs = TurnUndoInfo {
        roots: vec![RootFiles {
            shown: "app".to_owned(),
            files: 0,
            refs: 2,
            ref_names: vec!["refs/heads/main".to_owned(), "refs/tags/v0.0.17".to_owned()],
        }],
        other_files: Some(OtherFiles { files: 1, first: "docs/shot.png".to_owned() }),
        not_covered: vec!["target/ (ignored, large)".to_owned()],
        ..undoable(0)
    };
    let script = vec![
        (0, turn_started()),
        (100, started(1, "shell", json!({ "command": "git tag v0.0.17" }))),
        (200, ended(1, Some(0), None)),
        completed(None, refs),
    ];
    let rows = same_rows(&script);
    assert_eq!(
        row(&rows[0], "2 refs moved"),
        "  2 refs moved  main, tag v0.0.17 \u{b7} efr undo reverts them"
    );
    assert_eq!(
        row(&rows[0], "1 file changed by another program"),
        "  1 file changed by another program \u{b7} docs/shot.png \u{b7} efr undo leaves it"
    );
    assert_eq!(row(&rows[1], "not covered"), "  not covered: target/ (ignored, large)");
}

/// LN8-Ends 1 B: the one file of the turn needs `--force`.
#[test]
fn a_turn_whose_only_file_needs_force() {
    let rows = same_rows(&turns::ends_forced());
    assert_eq!(row(&rows[0], "1 file changed"), "  1 file changed  +2  notes.txt");
    assert_eq!(
        row(&rows[0], "also changed"),
        "  also changed by another program \u{b7} efr undo --force reverts it"
    );
}

/// LN8-Ends 2 B: 1 of 3 files needs `--force`, after three edits; the same with a shell
/// call that changed one of the others gives the same rows.
#[test]
fn a_turn_with_one_file_of_three_that_needs_force() {
    let edits = turns::ends_some_forced();
    let rows = same_rows(&edits);
    assert_eq!(
        row(&rows[1], "3 files changed"),
        "  3 files changed  +9 -2  main.rs (+2) \u{b7} efr undo reverts 2"
    );
    let mut shell = edits.clone();
    for (_, event) in &mut shell {
        if let Event::ToolCallStarted { call_id, tool, input, .. } = event
            && *call_id == call(2)
        {
            *tool = "shell".to_owned();
            *input = json!({ "command": "sed -i 's/0.0.16/0.0.17/' src/lib.rs" });
        }
    }
    let with_shell = same_rows(&shell);
    for (edits, shell) in rows.iter().zip(&with_shell) {
        assert_eq!(row(edits, "3 files changed"), row(shell, "3 files changed"));
        assert_eq!(row(edits, "1 also changed"), row(shell, "1 also changed"));
    }
}

/// Both muted rows: the `--force` row first, then the row of another program.
#[test]
fn a_turn_with_both_muted_rows() {
    let mut script = turns::ends_some_forced();
    if let Some((_, Event::TurnCompleted { undo: Some(undo), .. })) = script.last_mut() {
        undo.other_files = Some(OtherFiles { files: 2, first: "docs/shot.png".to_owned() });
    }
    let rows = same_rows(&script);
    let forced = rows[0].iter().position(|row| row.starts_with("  1 also changed"));
    let others = rows[0].iter().position(|row| row.starts_with("  2 files changed by another"));
    assert!(forced.is_some_and(|forced| others == Some(forced + 1)), "{rows:#?}");
}

/// M7: the reviewer allows the exit of a call 2.6 s after its start, and the call fails
/// 0.2 s later. Both show `0.2s`, the time from the allow.
#[test]
fn the_time_of_a_call_starts_at_the_reviewers_allow() {
    let allowed = Event::ExitJudged {
        turn_id: turn(),
        call_id: call(1),
        judge: efr_protocol::JudgeKind::Classifier,
        verdict: efr_protocol::Verdict::Allow,
        model: Some("gpt-6-luna".to_owned()),
        latency_ms: Some(2_500),
        risk: Some(efr_protocol::Risk::Low),
        user_authorization: None,
        category: None,
        rationale: Some("it writes the build output of the project".to_owned()),
        record_sha256: None,
        cached: false,
        chain_step: Some(efr_protocol::ChainStep::ClassifierModel),
        skipped: Vec::new(),
        reasked: false,
        refused: Vec::new(),
    };
    let script = vec![
        (0, turn_started()),
        (100, started(1, "shell", json!({ "command": "make deploy" }))),
        (2_700, allowed),
        (2_900, ended(1, Some(2), None)),
        completed(None, undoable(0)),
    ];
    for rows in same_rows(&script) {
        let call = row(&rows, "\u{2717} $ make deploy");
        assert!(call.contains("0.2s") && !call.contains("2.8s"), "{rows:#?}");
    }
}

/// D13: a turn that runs in the home directory names the path of a read from `~`, for
/// an absolute and for a relative input.
#[test]
fn a_read_of_a_turn_in_the_home_directory() {
    for path in [format!("{HOME}/p/app/README"), "p/app/README".to_owned()] {
        let mut start = turn_started();
        if let Event::TurnStarted { cwd, .. } = &mut start {
            *cwd = PathBuf::from(HOME);
        }
        let script = vec![
            (0, start),
            (100, started(1, "read_file", json!({ "path": path }))),
            (200, ended(1, None, None)),
            completed(None, TurnUndoInfo::default()),
        ];
        for rows in same_rows(&script) {
            assert_eq!(row(&rows, "\u{2713} read"), "  \u{2713} read ~/p/app/README", "{path}");
        }
    }
}

/// D14: a call that failed in under 0.1 s shows no time; at 0.1 s it does.
#[test]
fn a_call_that_failed_in_under_a_tenth_of_a_second() {
    let script = vec![
        (0, turn_started()),
        (100, started(1, "shell", json!({ "command": "rg -n missing" }))),
        (140, ended(1, Some(2), None)),
        (200, started(2, "shell", json!({ "command": "rg -n gone" }))),
        (320, ended(2, Some(2), None)),
        completed(None, TurnUndoInfo::default()),
    ];
    for rows in same_rows(&script) {
        assert_eq!(row(&rows, "\u{2717} $ rg -n missing"), "  \u{2717} $ rg -n missing  exit 2");
        assert_eq!(
            row(&rows, "\u{2717} $ rg -n gone"),
            "  \u{2717} $ rg -n gone  exit 2 \u{b7} 0.1s"
        );
    }
}

/// D4 (LN7-Calls 6): in the full form both count the lines before the last lines of
/// a long output, and neither does for an output that efr cut.
#[test]
fn the_full_form_of_a_call_with_a_long_output() {
    let mut script = turns::suite();
    // NOTE: with no usage the done row has no tokens, which only `efr history -v` shows.
    let (_, mut done) = completed(None, TurnUndoInfo::default());
    if let Event::TurnCompleted { usage, .. } = &mut done {
        *usage = None;
    }
    script.push((184_000, done));
    let full = |script: &[(i64, Event)]| -> Vec<Vec<String>> {
        WIDTHS
            .iter()
            .map(|&cols| Played { turn: turn(), home: HOME, cols, full: true }.assert_same(script))
            .collect()
    };
    for rows in full(&script) {
        let at = rows.iter().position(|row| row.contains(turns::SUITE_LAST[0])).unwrap();
        assert_eq!(rows[at - 1], "    \u{2026} 212 earlier lines", "{rows:#?}");
    }
    for (_, event) in &mut script {
        if let Event::ToolCallCompleted { truncated, .. } = event {
            *truncated = true;
        }
    }
    for rows in full(&script) {
        assert!(rows.iter().all(|row| !row.contains("earlier line")), "{rows:#?}");
    }
}

/// Plays `script`, which ends its turn, at each width of [`WIDTHS`] in the full form,
/// and asserts that both show the same rows for the call whose head row starts with
/// `head`, from that row to its output, which starts with `output`. Gives those rows of
/// the view at each width. NOTE: only the view writes the `sandbox:` trace at the end
/// of a turn (section 3), so the rows compare up to the output of the call.
fn same_call_rows(script: &[(i64, Event)], head: &str, output: &str) -> Vec<Vec<String>> {
    let block = |rows: Vec<String>| -> Vec<String> {
        let at = rows.iter().position(|row| row.trim_start().starts_with(head));
        let at = at.unwrap_or_else(|| panic!("no row {head:?}: {rows:#?}"));
        let end = rows[at..].iter().position(|row| row.trim_start().starts_with(output));
        let end = at + end.unwrap_or_else(|| panic!("no output {output:?}: {rows:#?}"));
        rows[at..=end].to_vec()
    };
    WIDTHS
        .iter()
        .map(|&cols| {
            let played = Played { turn: turn(), home: HOME, cols, full: true };
            let view = block(played.view_rows(script));
            pretty_assertions::assert_eq!(block(played.history_rows(script)), view, "{cols}");
            view
        })
        .collect()
}

/// The text of the `sandbox:` row of the rows of a call, with its next rows joined, up
/// to the last row, its output; `None` with no such row.
fn sandbox_row(rows: &[String]) -> Option<String> {
    let at = rows.iter().position(|row| row.starts_with("    sandbox: "))?;
    let joined: Vec<&str> = rows[at..rows.len() - 1].iter().map(|row| row.trim_start()).collect();
    Some(joined.join(" "))
}

/// A contained shell call `n` that runs `command` with `grants` and ends well with one
/// line of output, `out`.
fn contained(n: u8, command: &str, grants: Vec<efr_protocol::Grant>) -> [(i64, Event); 2] {
    let mut start = started(n, "shell", json!({ "command": command }));
    if let Event::ToolCallStarted { launch, .. } = &mut start {
        *launch = Some(efr_protocol::Launch::Contained { grants });
    }
    let mut end = ended(n, Some(0), None);
    if let Event::ToolCallCompleted { output, .. } = &mut end {
        "out\n".clone_into(output);
    }
    let at = i64::from(n) * 1_000;
    [(at, start), (at + 300, end)]
}

/// D6 (LN7-Calls 4): in the full form both write the `sandbox:` row of a call with a
/// view of the host under its command, the bus view and the network view by name; a
/// contained call with no view has no such row.
#[test]
fn the_full_form_of_a_call_with_a_view_of_the_host() {
    use efr_protocol::{BusKind, Grant};

    let project = "sandbox: writes in the project, $SCRATCH, private /tmp; no network";
    let mut script = turns::rex_status();
    script.push(completed(None, TurnUndoInfo::default()));
    for rows in same_call_rows(&script, "\u{2713} read the status", "Dec 07") {
        let trace = sandbox_row(&rows).unwrap_or_else(|| panic!("{rows:#?}"));
        assert_eq!(trace, format!("{project}; session bus view"));
    }
    let both = vec![Grant::NetView, Grant::BusFilter { bus: BusKind::System }];
    let mut script = vec![(0, turn_started())];
    script.extend(contained(1, "busctl list --no-pager", both));
    script.push(completed(None, TurnUndoInfo::default()));
    for rows in same_call_rows(&script, "\u{2713} $ busctl list", "out") {
        assert_eq!(
            sandbox_row(&rows).unwrap_or_else(|| panic!("{rows:#?}")),
            format!("{project}; host network view (no sending); system bus view")
        );
    }
    let mut script = vec![(0, turn_started())];
    script.extend(contained(1, "cargo test", Vec::new()));
    script.push(completed(None, TurnUndoInfo::default()));
    for rows in same_call_rows(&script, "\u{2713} $ cargo test", "out") {
        assert_eq!(sandbox_row(&rows), None, "{rows:#?}");
    }
}

/// D21 (LN7-Calls 5): a delete of more files than efrd lists counts them all on its row.
#[test]
fn a_call_that_deleted_more_files_than_efrd_lists() {
    let mut script = turns::clean_home();
    script.push(completed(None, TurnUndoInfo::default()));
    for rows in same_rows(&script) {
        assert_eq!(
            row(&rows, "\u{2713} $ rm -rf ~/.cache/yay"),
            "  \u{2713} $ rm -rf ~/.cache/yay  deleted 1 812 files"
        );
    }
}

/// D5 (LN7-Calls 3): a one-command refusal has the short words at 60 columns in both.
#[test]
fn a_one_command_refusal() {
    let mut script = turns::rex_one_command();
    script.push(completed(None, TurnUndoInfo::default()));
    let rows = same_rows(&script);
    let short = "  ! enable rex and check that\u{2026}  refused \u{b7} one command only";
    assert_eq!(row(&rows[1], "! enable rex"), short);
}

/// D23 (LN8-Refusals 2): both cut the command of a refused delete the same way.
#[test]
fn a_refused_delete() {
    let mut script = turns::refused_deletes();
    script.push(completed(None, TurnUndoInfo::default()));
    let rows = same_rows(&script);
    let sudo = "  ! $ sudo rm -rf --no-p\u{2026}stem \"$HOME\"/  refused \u{b7} deletes ~";
    assert_eq!(row(&rows[1], "! $ sudo rm -rf --no-p"), sudo);
}

/// D27 (LN8-Refusals 3): both keep the row of the stopped call, with what it deleted
/// from the end of the turn.
#[test]
fn an_interrupted_call() {
    let rows = same_rows(&turns::stopped_clean());
    let stopped = "  \u{25a0} $ rm -rf dist\u{2026}s/.cache  interrupted \u{b7} deleted 212 files";
    assert_eq!(row(&rows[1], "\u{25a0} $ rm -rf"), stopped);
}

/// D3 (LN7-Notices): both write the rows of the end of a job, of matched lines, of a
/// held notice and of a refused send where their events stand, cut the same way at 60
/// columns.
#[test]
fn the_rows_of_job_events() {
    let mut script = vec![(0, turn_started())];
    script.extend(turns::notice_events().into_iter().zip(1..).map(|(event, n)| (n * 100, event)));
    script.push((700, turns::held_notice(efr_protocol::WakeLimitOf::Daemon)));
    let refused =
        Event::JobRefused { job_id: efr_protocol::JobId::nth(8), after_secs: 40, no_route: 2 };
    script.push((800, refused));
    script.push(completed(None, TurnUndoInfo::default()));
    let rows = same_rows(&script);
    assert_eq!(
        row(&rows[0], "\u{2717} job j4"),
        "  \u{2717} job j4 ended after 42s  exit 101 \u{b7} cargo test --workspace \u{b7} efr jobs"
    );
    assert_eq!(
        row(&rows[1], "\u{2717} job j4"),
        "  \u{2717} job j4 ended after 42s  exit 101 \u{b7} cargo test\u{2026}"
    );
    assert_eq!(row(&rows[1], "\u{b7} job j7"), "  \u{b7} job j7 waits for your next prompt");
    assert_eq!(
        row(&rows[1], "the hourly limit"),
        "    the hourly limit of all conversations is reached"
    );
    assert!(
        row(&rows[0], "\u{b7} job j8")
            .ends_with("the sandbox refused 2 tries to reach the network; it still runs")
    );
}

/// Smoke F5 of r017 slice 2: a job that ends before the call that started it answers
/// shows its end row after the row of the call and the line of its start, in both. At
/// 60 columns the view cuts the line of the start and `efr history` wraps it, so there
/// each side checks the order alone.
#[test]
fn the_end_of_a_quick_job_follows_the_row_of_its_call() {
    let script = turns::quick_job();
    let at_100 = Played { turn: turn(), home: HOME, cols: 100, full: false }.assert_same(&script);
    let at_60 = Played { turn: turn(), home: HOME, cols: 60, full: false };
    for rows in [at_100, at_60.view_rows(&script), at_60.history_rows(&script)] {
        let at = |start: &str| {
            rows.iter().position(|row| row.contains(start)).unwrap_or_else(|| panic!("{rows:#?}"))
        };
        let call = at(&format!("$ {}", turns::QUICK_JOB));
        let started = at("job j1 started");
        let ended = at("job j1 ended");
        assert!(call < started && started < ended, "{rows:#?}");
    }
}

/// D3 (LN7-Notices "At the next prompt"): the notices that ride in the turn of a prompt
/// open it in both, each as the row of its facts, before the first call.
#[test]
fn the_rows_of_notices_that_ride_in_a_turn() {
    for rows in same_rows(&turns::notices_turn()) {
        let marks: String = rows.iter().take(5).filter_map(|row| row.chars().nth(2)).collect();
        assert_eq!(marks, "\u{2713}\u{2717}\u{25a0}\u{21b3}\u{21b3}", "{rows:#?}");
        assert!(rows[5].starts_with("  \u{2713} read "), "{rows:#?}");
    }
}

/// D2 (LN7-Wake): the turn that a job notice started opens with one head row that names
/// its job in both, then its work and its answer. The transcript shows no model row
/// for a turn with no settings.
#[test]
fn the_turn_of_a_job_notice() {
    let conversation = "019a9b11-3d00-7a10-8b20-000000000001".parse().unwrap();
    let mut script = turns::wake(conversation, Some(turns::WAKE_FINISHED));
    for (_, event) in &mut script {
        if let Event::TurnStarted { settings, .. } = event {
            *settings = None;
        }
    }
    for rows in same_rows(&script) {
        assert!(rows[0].starts_with("  \u{21aa} job j1: a job notice "), "{rows:#?}");
        assert!(rows[1].starts_with("  \u{2713} read "), "{rows:#?}");
    }
}

/// D24 (LN8-Pickup): a pick-up of a conversation in full mode runs as `auto`, and the
/// fallback row says so in both, in its short form at 60 columns.
#[test]
fn the_fallback_row_of_a_carried_full_mode() {
    let rows = same_rows(&turns::pickup(efr_protocol::Mode::Full));
    let fallback =
        |rows: &[String]| rows.iter().find(|row| row.contains("this turn runs as")).cloned();
    assert_eq!(
        fallback(&rows[0]).as_deref(),
        Some("  this turn runs as auto: full mode needs ,mode full in this terminal")
    );
    assert_eq!(
        fallback(&rows[1]).as_deref(),
        Some("  this turn runs as auto: full needs ,mode full here")
    );
}

/// D25 (LN8-Floor 1): the quarantine question has one title for git settings, a new
/// folder or both. The view writes it in the `?` row that stays after the answer, and
/// `efr history` in the line of the question; the answer names the same subject.
#[test]
fn the_quarantine_question_of_each_kind() {
    use crate::format::sandbox::surface_title;
    use turns::FloorKinds;

    let answers = [
        (FloorKinds::Git, "the git settings stay in quarantine"),
        (FloorKinds::Folder, "the new folder stays in quarantine"),
        (FloorKinds::Both, "the git settings and the new folder stay in quarantine"),
    ];
    for (kinds, answer) in answers {
        let script = turns::floor_question(kinds);
        let title = surface_title(&turns::floor_changes(kinds));
        for cols in WIDTHS {
            let played = Played { turn: turn(), home: HOME, cols, full: false };
            // NOTE: at 60 columns the terminal wraps the `?` row of both kinds.
            let view = played.view_lines(&script);
            assert!(view.concat().contains(&format!("? {title}\u{203a} ")), "{view:#?}");
            if cols < 100 {
                // NOTE: a note of `efr history` is cut to its row at 60 columns.
                continue;
            }
            let history = played.history_rows(&script);
            let asked = format!("  question: {title}: ");
            assert!(history.iter().any(|row| row.starts_with(&asked)), "{history:#?}");
            let answered = format!("  {answer}, from the shell");
            assert!(history.contains(&answered), "{history:#?}");
        }
    }
}
