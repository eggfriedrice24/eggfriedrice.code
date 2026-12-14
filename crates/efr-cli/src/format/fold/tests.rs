//! The proof of the fold, fact by fact and mode by mode, and the row of a run.

use efr_protocol::{CallId, EffectiveSettings, ExitSource, OverriddenSettings, ProjectId, TurnId};
use efr_render::{ColourMode, Glyphs};
use serde_json::json;

use super::*;
use crate::testing::bare;

fn turn() -> TurnId {
    "019a9b1c-3d00-7a10-8b20-0000000000f1".parse().unwrap()
}

fn id(n: u8) -> CallId {
    format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
}

fn settings(mode: Mode) -> EffectiveSettings {
    EffectiveSettings {
        mode,
        model: "claude-opus-5-5".to_owned(),
        effort: None,
        default_effort: None,
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        mode_pick: None,
    }
}

/// The start of a turn in `mode` (none when `None`), in a project when `project`.
fn turn_started(mode: Option<Mode>, project: bool) -> Event {
    let project_id: ProjectId = "019a9b1c-3d00-7a10-8b20-0000000000e1".parse().unwrap();
    Event::TurnStarted {
        turn_id: turn(),
        cwd: "/home/u/p/app".into(),
        scope: if project { Scope::Project(project_id) } else { Scope::Machine },
        settings: mode.map(settings),
        unread_attachments: Vec::new(),
    }
}

/// The start of call 1 of `tool`, contained in the sandbox when `contained`.
fn started(tool: &str, contained: bool) -> Event {
    Event::ToolCallStarted {
        turn_id: turn(),
        call_id: id(1),
        tool: tool.to_owned(),
        input: json!({ "command": "rg -n x src", "path": "/home/u/p/app/src/lib.rs" }),
        manual_input: false,
        launch: contained.then(Launch::contained),
        freeform: false,
    }
}

/// The end of call 1: exit 0, it changed nothing.
fn completed() -> Event {
    Event::ToolCallCompleted {
        turn_id: turn(),
        call_id: id(1),
        output: String::new(),
        truncated: false,
        is_error: false,
        exit_code: Some(0),
        sandbox: None,
        refusal: None,
        changes: None,
        diff: None,
        proof: Some(CallProof::Unchanged),
        quiet: false,
        left_running: false,
        attachments: Vec::new(),
        refusal_kind: None,
        interrupted: false,
    }
}

/// The verdict on call 1 of `tool` after `before`, with `change` made to its end.
fn verdict_of(
    proof: &mut Proof,
    before: &[Event],
    tool: &str,
    contained: bool,
    change: impl Fn(&mut Event),
) -> Verdict {
    let start = started(tool, contained);
    for event in before.iter().chain([&start]) {
        proof.event(event);
    }
    let mut end = completed();
    change(&mut end);
    proof.event(&end);
    proof.verdict(&end, false)
}

/// The verdict on a contained shell call and on a read, in `mode`, with or without a
/// project.
fn both(mode: Option<Mode>, project: bool) -> (Verdict, Verdict) {
    let before = [turn_started(mode, project)];
    let shell = verdict_of(&mut Proof::new(true, true), &before, SHELL_TOOL, true, |_| {});
    let read = verdict_of(&mut Proof::new(true, true), &before, READ_TOOL, false, |_| {});
    (shell, read)
}

const CHECK: Verdict = Verdict::Joins(Kind::Check);
const READ: Verdict = Verdict::Joins(Kind::Read);
const BREAKS: Verdict = Verdict::Breaks;

#[test]
fn each_mode_folds_what_the_table_says() {
    // `auto`, in a project or not: reads and checks.
    assert_eq!(both(Some(Mode::Auto), true), (CHECK, READ));
    assert_eq!(both(Some(Mode::Auto), false), (CHECK, READ));
    // `cautious` and `manual` in a project: reads, and a shell call only when it ran
    // contained (its launch there is direct, which breaks).
    for mode in [Mode::Cautious, Mode::Manual] {
        assert_eq!(both(Some(mode), true), (CHECK, READ), "{mode:?}");
        let before = [turn_started(Some(mode), true)];
        let direct = verdict_of(&mut Proof::new(true, true), &before, SHELL_TOOL, false, |_| {});
        assert_eq!(direct, BREAKS, "{mode:?}: a direct launch");
        // No project: nothing.
        assert_eq!(both(Some(mode), false), (BREAKS, BREAKS), "{mode:?}");
    }
    // `full`, and a turn whose mode is not known: nothing.
    assert_eq!(both(Some(Mode::Full), true), (BREAKS, BREAKS));
    assert_eq!(both(None, true), (BREAKS, BREAKS));
}

#[test]
fn nothing_folds_off_a_terminal_or_in_the_full_form() {
    let before = [turn_started(Some(Mode::Auto), true)];
    for (terminal, folded) in [(false, true), (true, false), (false, false)] {
        let mut proof = Proof::new(terminal, folded);
        assert_eq!(verdict_of(&mut proof, &before, SHELL_TOOL, true, |_| {}), BREAKS);
    }
    // A call before the start of the turn breaks.
    let mut proof = Proof::new(true, true);
    assert_eq!(verdict_of(&mut proof, &[], SHELL_TOOL, true, |_| {}), BREAKS);
}

/// `change` made to the end of a contained shell call in `auto`: its verdict.
fn shell_with(change: impl Fn(&mut Event)) -> Verdict {
    let before = [turn_started(Some(Mode::Auto), true)];
    verdict_of(&mut Proof::new(true, true), &before, SHELL_TOOL, true, change)
}

/// The end of a call with `proof`.
fn set_proof(proof: Option<CallProof>) -> impl Fn(&mut Event) {
    move |event| {
        if let Event::ToolCallCompleted { proof: slot, .. } = event {
            *slot = proof;
        }
    }
}

/// The end of a call with the exit code `code`, an error when `error`, quiet when
/// `quiet`.
fn set_exit(code: Option<i32>, error: bool, quiet: bool) -> impl Fn(&mut Event) {
    move |event| {
        if let Event::ToolCallCompleted { exit_code, is_error, quiet: slot, .. } = event {
            *exit_code = code;
            *is_error = error;
            *slot = quiet;
        }
    }
}

#[test]
fn a_shell_call_folds_only_with_each_fact() {
    assert_eq!(shell_with(|_| {}), CHECK);
    // Fact 8: the proof is `unchanged`, and no `changes`.
    for proof in [
        None,
        Some(CallProof::Off),
        Some(CallProof::TooLarge),
        Some(CallProof::Failed),
        Some(CallProof::RunsOn),
        Some(CallProof::Uncovered),
        Some(CallProof::GitChanged),
        Some(CallProof::Unknown),
    ] {
        assert_eq!(shell_with(set_proof(proof)), BREAKS, "{proof:?}");
    }
    let changed = |event: &mut Event| {
        if let Event::ToolCallCompleted { changes, .. } = event {
            *changes = Some(efr_protocol::FileChanges::from_files(Vec::new()));
        }
    };
    assert_eq!(shell_with(changed), BREAKS, "changes");
    // Fact 7: an exit code, not left running, not refused.
    assert_eq!(shell_with(set_exit(None, false, false)), BREAKS, "no exit code");
    let left = |event: &mut Event| {
        if let Event::ToolCallCompleted { left_running, .. } = event {
            *left_running = true;
        }
    };
    assert_eq!(shell_with(left), BREAKS, "left running");
    let refused = |event: &mut Event| {
        if let Event::ToolCallCompleted { refusal, .. } = event {
            *refusal = Some("session bus".to_owned());
        }
    };
    assert_eq!(shell_with(refused), BREAKS, "refused");
    // Fact 9: exit 0 and no error, or quiet.
    assert_eq!(shell_with(set_exit(Some(1), true, false)), BREAKS, "exit 1");
    assert_eq!(shell_with(set_exit(Some(1), true, true)), CHECK, "a quiet probe");
    assert_eq!(shell_with(set_exit(Some(0), true, false)), BREAKS, "exit 0 with an error");
}

#[test]
fn an_exit_a_job_or_a_question_breaks_the_call() {
    let start = started(SHELL_TOOL, true);
    let exit = Event::ExitRequested {
        turn_id: turn(),
        call_id: id(1),
        kinds: Vec::new(),
        grants: Vec::new(),
        source: ExitSource::Predicted,
        record: Box::new(crate::testing::exit_record("rg -n x src", Default::default())),
    };
    let job = Event::JobStarted {
        turn_id: turn(),
        call_id: id(1),
        job: crate::testing::job(1, "rg -n x src"),
        launcher_pid: 1,
        launcher_start: 1,
    };
    let asked = Event::ApprovalRequested {
        turn_id: turn(),
        call_id: id(1),
        summary: "network: example.com".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };
    for (name, event) in [("exit", exit), ("job", job), ("question", asked)] {
        let mut proof = Proof::new(true, true);
        proof.event(&turn_started(Some(Mode::Auto), true));
        proof.event(&start);
        proof.event(&event);
        assert_eq!(proof.verdict(&completed(), false), BREAKS, "{name}");
    }
    // A call that runs as a job from its start (`background`).
    let mut proof = Proof::new(true, true);
    proof.event(&turn_started(Some(Mode::Auto), true));
    let mut start = started(SHELL_TOOL, true);
    if let Event::ToolCallStarted { input, .. } = &mut start {
        input["background"] = json!(true);
    }
    proof.event(&start);
    assert_eq!(proof.verdict(&completed(), false), BREAKS, "background");
}

#[test]
fn a_call_with_something_to_say_breaks() {
    let mut proof = Proof::new(true, true);
    proof.event(&turn_started(Some(Mode::Auto), true));
    proof.event(&started(SHELL_TOOL, true));
    assert_eq!(proof.verdict(&completed(), true), BREAKS, "a note of the caller");
    let summaries = [
        json!({ "blocked": [{ "host": "example.com", "port": 443, "reason": "not_allowed" }] }),
        json!({ "blocked_more": 2 }),
        json!({ "bus_refused": [{
            "bus": "session",
            "name": "org.freedesktop.systemd1",
            "member": "StartUnit",
            "path": "/org/freedesktop/systemd1",
        }] }),
        json!({ "bus_refused_more": 1 }),
        json!({ "background_stopped": ["sleep 100"] }),
        json!({ "survivors": ["sleep 100"] }),
        json!({ "surface_changes": [{ "path": "/home/u/.bashrc", "rule": "rc", "quarantined": false }] }),
        json!({ "setup_error": "no bwrap" }),
    ];
    for fields in summaries {
        let mut summary = serde_json::to_value(SandboxSummary::default()).unwrap();
        for (key, value) in fields.as_object().unwrap() {
            summary[key] = value.clone();
        }
        let summary: SandboxSummary = serde_json::from_value(summary).unwrap();
        assert!(says_something(&summary), "{fields}");
        let mut end = completed();
        if let Event::ToolCallCompleted { sandbox, .. } = &mut end {
            *sandbox = Some(summary);
        }
        assert_eq!(proof.verdict(&end, false), BREAKS, "{fields}");
    }
    // A summary with nothing to say keeps the fold.
    assert!(!says_something(&SandboxSummary::default()));
    let mut end = completed();
    if let Event::ToolCallCompleted { sandbox, .. } = &mut end {
        *sandbox = Some(SandboxSummary::default());
    }
    assert_eq!(proof.verdict(&end, false), CHECK);
}

#[test]
fn a_read_folds_when_it_went_well() {
    let before = [turn_started(Some(Mode::Auto), true)];
    let read = |change: fn(&mut Event)| {
        verdict_of(&mut Proof::new(true, true), &before, READ_TOOL, false, change)
    };
    assert_eq!(read(|_| {}), READ);
    let failed = |event: &mut Event| {
        if let Event::ToolCallCompleted { is_error, .. } = event {
            *is_error = true;
        }
    };
    assert_eq!(read(failed), BREAKS);
}

#[test]
fn after_proof_off_or_too_large_no_call_of_the_turn_folds() {
    for unproved in [CallProof::Off, CallProof::TooLarge] {
        let mut proof = Proof::new(true, true);
        proof.event(&turn_started(Some(Mode::Auto), true));
        proof.event(&started(SHELL_TOOL, true));
        let mut end = completed();
        if let Event::ToolCallCompleted { proof: slot, .. } = &mut end {
            *slot = Some(unproved);
        }
        proof.event(&end);
        // The read after it, which went well, breaks (fact 4).
        let after = verdict_of(&mut proof, &[], READ_TOOL, false, |_| {});
        assert_eq!(after, BREAKS, "{unproved:?}");
        // The next turn starts over.
        let next_turn = [turn_started(Some(Mode::Auto), true)];
        let next = verdict_of(&mut proof, &next_turn, READ_TOOL, false, |_| {});
        assert_eq!(next, READ, "{unproved:?}");
    }
}

// --- the row ---------------------------------------------------------------------------

/// An item of `kind` named `label` in `tone`.
fn item(kind: Kind, label: &str, tone: Tone) -> Item {
    Item { kind, label: vec![(label.to_owned(), tone)], code: None, took: None, image: None }
}

fn check(label: &str) -> Item {
    item(Kind::Check, label, Piece::Work.tone())
}

fn purpose(label: &str) -> Item {
    item(Kind::Check, label, Piece::Purpose.tone())
}

fn probe(label: &str, code: i32) -> Item {
    Item { code: Some(code), ..purpose(label) }
}

fn read(path: &str) -> Item {
    item(Kind::Read, &format!("read {path}"), Piece::Work.tone())
}

fn took(item: Item, millis: u64) -> Item {
    Item { took: Some(Duration::from_millis(millis)), ..item }
}

/// The row of `items` on a terminal of `cols` columns without colour, as text.
fn text(items: &[Item], cols: u16, ascii: bool) -> String {
    let options = RenderOptions::new(cols).with_colour(ColourMode::None);
    let options = if ascii { options.with_glyphs(&Glyphs::ASCII) } else { options };
    bare(&row(items, &options))
}

/// The width of `text` in columns.
fn width(text: &str) -> usize {
    efr_render::display_width(text, WidthMethod::CodePoint)
}

#[test]
fn the_row_of_a_run_is_the_fold_frames() {
    let rex =
        [probe("find where rex gets started", 2), purpose("read the status and the log of rex")];
    let both = "\u{2713} 2 checks  find where rex gets started (exit 2) \u{b7} read the status and \
                the log of rex\n";
    assert_eq!(text(&rex, 100, false), both);
    let ascii = "+ 2 checks  find where rex gets started (exit 2) // read the status and the log \
                 of rex\n";
    assert_eq!(text(&rex, 100, true), ascii);
    // At 60 the second item goes into `(+1)`.
    assert_eq!(text(&rex, 60, true), "+ 2 checks  find where rex gets started (exit 2) (+1)\n");
    // A quiet probe that said "no" goes first, from any place of the run.
    let late = [
        read("tests/api/test_auth.py"),
        Item { code: Some(1), ..check("$ rg -n x tests/api") },
        read("tests/a.py"),
    ];
    let want = "\u{2713} 3 checks  $ rg -n x tests/api (exit 1) \u{b7} read tests/api/test_auth.py \
                \u{b7} read tests/a.py\n";
    assert_eq!(text(&late, 100, false), want);
}

#[test]
fn a_run_of_one_is_the_call_alone() {
    assert_eq!(text(&[read("src/lib.rs")], 100, false), "\u{2713} read src/lib.rs\n");
    let test = [took(check("$ cargo test"), 38_000)];
    assert_eq!(text(&test, 100, false), "\u{2713} $ cargo test  38s\n");
    // A quiet probe alone: its dim `✗` and its code, its time from 2 s.
    let alone = probe("which, systemctl \u{d7}2, rg \u{d7}3", 2);
    let want = "\u{2717} which, systemctl \u{d7}2, rg \u{d7}3  exit 2\n";
    assert_eq!(text(std::slice::from_ref(&alone), 100, false), want);
    let want = "\u{2717} which, systemctl \u{d7}2, rg \u{d7}3  exit 2 \u{b7} 2.5s\n";
    assert_eq!(text(&[took(alone, 2_500)], 100, false), want);
}

#[test]
fn the_time_of_a_run_is_the_sum_from_2_s() {
    let run = |a: u64, b: u64| {
        text(&[took(check("$ cargo test"), a), took(purpose("lint the daemon"), b)], 100, false)
    };
    assert!(run(38_000, 7_800).ends_with("  46s\n"), "{}", run(38_000, 7_800));
    assert!(run(52_000, 6_900).ends_with("  59s\n"), "{}", run(52_000, 6_900));
    assert!(run(1_000, 900).ends_with("lint the daemon\n"), "{}", run(1_000, 900));
    assert!(run(1_500, 1_000).ends_with("  2.5s\n"), "{}", run(1_500, 1_000));
}

#[test]
fn the_images_of_a_run_stand_after_its_count() {
    let image = |path: &str| Item { image: Some("image 1920x1080".to_owned()), ..read(path) };
    let three = [read("a.rs"), image("docs/shot.png"), read("b.rs")];
    let want = "\u{2713} 3 checks  read a.rs \u{b7} read docs/shot.png \u{b7} read b.rs  image \
                1920x1080\n";
    assert_eq!(text(&three, 100, false), want);
    let one = [image("docs/shot.png")];
    assert_eq!(text(&one, 100, false), "\u{2713} read docs/shot.png  image 1920x1080\n");
    let two = [image("a.png"), image("b.png")];
    assert!(text(&two, 100, false).ends_with("  2 images\n"));
    // At 40 the images stay after `(+n)`.
    let cut = text(&three, 40, false);
    assert!(cut.contains("(+") && cut.ends_with("  image 1920x1080\n"), "{cut}");
}

#[test]
fn a_first_item_too_wide_for_the_row_is_cut_at_a_word() {
    let wide = [
        probe("look for each file that names imv anywhere in the whole installer tree", 1),
        purpose("find which image viewer it installs"),
    ];
    let row = text(&wide, 60, false);
    assert!(row.contains('\u{2026}') && row.contains("(exit 1) (+1)"), "{row}");
    assert!(width(row.trim_end()) <= 57, "{row}");
}

/// Two quiet probes that said "no" both stand in the row, which must fit: each label is
/// cut at a word to its share, and each `(exit N)`, the `(+n)` and the time stay whole.
#[test]
fn two_failed_probes_too_wide_for_the_row_keep_their_codes() {
    let wide = [
        took(
            probe("look for each file that names imv anywhere in the whole installer tree", 1),
            2_000,
        ),
        took(
            probe("check that the desktop file of the viewer is in the applications dir", 2),
            1_500,
        ),
        purpose("find which image viewer it installs"),
    ];
    for cols in [60, 100] {
        let row = text(&wide, cols, false);
        assert!(row.contains("(exit 1)") && row.contains("(exit 2) (+1)  3.5s"), "{cols}: {row}");
        assert!(width(row.trim_end()) <= usize::from(cols) - 3, "{cols}: {row}");
    }
}

#[test]
fn the_tones_of_the_row_are_the_design() {
    // `✓` success, the rest muted, a purpose muted italic, `exit N` the warning role.
    let options = RenderOptions::new(100).with_colour(ColourMode::Ansi16);
    let rex = [probe("find", 2), purpose("read")];
    let painted = row(&rex, &options);
    assert!(painted.contains("\u{1b}[32m\u{2713}"), "{painted:?}");
    assert!(painted.contains("\u{1b}[2;3mfind"), "{painted:?}");
    assert!(painted.contains("\u{1b}[33mexit 2"), "{painted:?}");
    let none = RenderOptions::new(100).with_colour(ColourMode::None);
    assert!(row(&rex, &none).contains("\u{1b}[1mexit 2"), "bold in NO_COLOR");
}

/// An event of the turn from its JSON fields.
fn event(kind: &str, fields: serde_json::Value) -> Event {
    let mut value = json!({ "kind": kind, "turn_id": turn().to_string() });
    if let (Some(value), Some(fields)) = (value.as_object_mut(), fields.as_object()) {
        value.extend(fields.clone());
    }
    serde_json::from_value(value).unwrap_or_else(|error| panic!("{kind}: {error}"))
}

#[test]
fn talk_decides_each_rule_of_a_text_of_the_model() {
    let held = Talk::new(3, 10);
    let note = Some(Form::Note);
    let answer = Some(Form::Answer);
    // 1. A work call or a web call: a note.
    assert_eq!(held.next(Some(&started("shell", true))), note);
    assert_eq!(held.next(Some(&started(READ_TOOL, false))), note);
    let web =
        event("web_call_started", json!({ "call_id": id(2).to_string(), "action": "search" }));
    assert_eq!(held.next(Some(&web)), note);
    // 2. The model's question, the end of the turn, a steer the model read, an interrupt.
    assert_eq!(held.next(Some(&started(efr_protocol::ASK_USER, false))), answer);
    let ends = [
        event("turn_completed", json!({})),
        event("turn_failed", json!({ "error": { "code": "conflict", "message": "x" } })),
        event("turn_cancelled", json!({})),
        event("turn_interrupted", json!({})),
        event("turn_interrupt_requested", json!({ "origin": "shell" })),
        event("steering_delivered", json!({ "steers": [] })),
    ];
    for end in &ends {
        assert_eq!(held.next(Some(end)), answer, "{end:?}");
    }
    // 3. A text past its room is an answer, also before a work call; at the room it waits.
    let tall = Talk::new(11, 10);
    assert!(tall.past_room());
    assert_eq!(tall.next(Some(&started("shell", true))), answer);
    assert_eq!(tall.next(Some(&completed())), answer);
    assert!(!Talk::new(10, 10).past_room());
    // 4. A job notice or any other event decides nothing.
    let notice = event(
        "job_notice",
        json!({
            "conversation_id": "019a9b1c-3d00-7a10-8b20-0000000000c1",
            "job_id": "j4",
            "notice_kind": "exited",
            "woke": false,
            "source_seq": 9,
            "not_user_input": true,
            "text": "job j4 ended",
        }),
    );
    assert_eq!(held.next(Some(&notice)), None);
    assert_eq!(held.next(Some(&completed())), None);
    // No next event, as at the end of a page of history: an answer.
    assert_eq!(held.next(None), answer);
}

#[test]
fn the_room_of_a_held_text_is_10_rows_or_a_third_of_the_screen() {
    assert_eq!(Talk::room(60), 10);
    assert_eq!(Talk::room(30), 10);
    assert_eq!(Talk::room(24), 8);
    assert_eq!(Talk::room(2), 0);
}

/// The answers of LN7-Wake as lines of rows and blanks: "Finished" at 60 columns, and
/// "Longer than its room" at 100 and 60.
const FINISHED_60: [(usize, bool); 6] =
    [(2, false), (1, true), (2, false), (1, false), (1, true), (2, false)];
const LONGER_100: [(usize, bool); 14] = [
    (1, false),
    (1, true),
    (1, false),
    (1, false),
    (1, true),
    (1, false),
    (1, false),
    (1, true),
    (1, false),
    (1, true),
    (1, false),
    (1, true),
    (1, false),
    (1, false),
];
const LONGER_60: [(usize, bool); 14] = [
    (2, false),
    (1, true),
    (2, false),
    (1, false),
    (1, true),
    (1, false),
    (1, false),
    (1, true),
    (1, false),
    (1, true),
    (2, false),
    (1, true),
    (1, false),
    (1, false),
];

/// The rows of the first `lines` lines of `answer`.
fn rows_of_first(answer: &[(usize, bool)], lines: usize) -> usize {
    answer[..lines].iter().map(|(rows, _)| rows).sum()
}

#[test]
fn an_answer_is_cut_between_its_lines_as_ln7_wake_draws_it() {
    // "Finished" at 60 columns on 24 rows: 6 rows and 3 more; the blank row before the
    // last paragraph does not stand before the mark.
    let (shown, hidden) = cut_at_block(&FINISHED_60, Talk::room(24));
    assert_eq!((rows_of_first(&FINISHED_60, shown), hidden), (6, 3));
    // "Longer than its room": 9 rows and 5 more at 100 columns on 30 rows, 8 rows and 9
    // more at 60 columns on 24 rows.
    let (shown, hidden) = cut_at_block(&LONGER_100, Talk::room(30));
    assert_eq!((rows_of_first(&LONGER_100, shown), hidden), (9, 5));
    let (shown, hidden) = cut_at_block(&LONGER_60, Talk::room(24));
    assert_eq!((rows_of_first(&LONGER_60, shown), hidden), (8, 9));
    // An answer that fits shows whole, and a first paragraph that alone is too tall
    // shows nothing of it.
    assert_eq!(cut_at_block(&FINISHED_60, 9), (6, 0));
    assert_eq!(cut_at_block(&[(12, false), (1, true), (1, false)], 8), (0, 14));
    assert_eq!(cut_at_block(&[], 8), (0, 0));
}
