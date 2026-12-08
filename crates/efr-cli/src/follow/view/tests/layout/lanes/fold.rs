//! The fold of the Lanes build (T4 of r016) in the follow view: the plain frames
//! `fold-*`, `fold-cmd-probe`, `probe-alone`, `probe-alone-cmd` and `snapshots-off` by
//! text, the fold rows of `rex-*`, `imv-*` and `long-*`, the same rows cell by cell
//! against the Lanes boards in each depth, and one case for each event that ends a run
//! or that does not.

use efr_protocol::{
    CallProof, DraftPart, Event, FileChange, FileChanges, Launch, Mode, SandboxSummary,
};
use efr_render::{ColourMode, Glyphs, RenderOptions, WidthMethod, display_width};
use efr_test_support::design::turns::{self, call};
use efr_test_support::design::{Depth, Frame, assert_rows};
use serde_json::{Value, json};

use super::{acts, bare, frame_row, row_of, screen, text_rows};
use crate::follow::view::tests::layout::{Act, LOOK, Played, played};
use crate::terminal::Size;
use crate::testing::design_options;

use Act::{Drafted, Event as Sent};

/// A script of `turns`.
type Script = Vec<(i64, Event)>;

/// `script` with no purpose on any call: the rows name the programs or the command.
fn without_purposes(script: Script) -> Script {
    script
        .into_iter()
        .map(|(millis, mut event)| {
            if let Event::ToolCallStarted { input: Value::Object(input), .. } = &mut event {
                input.remove("purpose");
            }
            (millis, event)
        })
        .collect()
}

/// `script` without the events of call `n`.
fn without_call(script: Script, n: u8) -> Script {
    script.into_iter().filter(|(_, event)| call_of(event) != Some(call(n))).collect()
}

/// The call that `event` names, if any.
fn call_of(event: &Event) -> Option<efr_protocol::CallId> {
    match event {
        Event::ToolCallStarted { call_id, .. } | Event::ToolCallCompleted { call_id, .. } => {
            Some(*call_id)
        }
        _ => None,
    }
}

/// `script` with `change` made to the end of call `n`.
fn ended_with(script: Script, n: u8, change: impl Fn(&mut Event)) -> Script {
    script
        .into_iter()
        .map(|(millis, mut event)| {
            if matches!(&event, Event::ToolCallCompleted { call_id, .. } if *call_id == call(n)) {
                change(&mut event);
            }
            (millis, event)
        })
        .collect()
}

/// The proof of the end of a call, as `proof`.
fn proof_of(proof: CallProof) -> impl Fn(&mut Event) {
    move |event| {
        if let Event::ToolCallCompleted { proof: slot, .. } = event {
            *slot = Some(proof);
        }
    }
}

/// The exit code of the end of a call, as `code`.
fn exit_of(code: i32) -> impl Fn(&mut Event) {
    move |event| {
        if let Event::ToolCallCompleted { exit_code, is_error, .. } = event {
            *exit_code = Some(code);
            *is_error = code != 0;
        }
    }
}

/// The options of a terminal of `cols` columns in `depth`, with the ASCII glyphs when
/// `ascii`.
fn options(depth: Depth, cols: u16, ascii: bool) -> RenderOptions {
    let options = design_options(depth, cols);
    if ascii { options.with_glyphs(&Glyphs::ASCII) } else { options }
}

/// The rows that a terminal keeps at the end of `script`, as text.
fn rows_of(script: Script, cols: u16, ascii: bool) -> Vec<String> {
    let options = options(Depth::NoColor, cols, ascii);
    screen(script, options, cols).iter().map(|row| bare(row)).collect()
}

/// The rows of `rows` that start with `start` after their spaces.
fn rows_from<'a>(rows: &'a [String], start: &str) -> Vec<&'a String> {
    rows.iter().filter(|row| bare(row).trim_start().starts_with(start)).collect()
}

/// The text of the one row of the plain frame `name`.
fn only_row(name: &str) -> String {
    let frame = Frame::plain(name).unwrap();
    let rows: Vec<&str> =
        frame.rows.iter().map(|row| row.text.trim_end()).filter(|row| !row.is_empty()).collect();
    assert_eq!(rows.len(), 1, "{name}: {rows:?}");
    rows[0].to_owned()
}

/// The rex turn with the first call's code `code`, purposes or not.
fn rex(purposes: bool, code: i32) -> Script {
    let script = ended_with(turns::rex(), 1, exit_of(code));
    if purposes { script } else { without_purposes(script) }
}

#[test]
fn the_fold_frames_are_the_rows_of_their_calls() {
    let cases: [(&str, Script, u16, bool); 8] = [
        ("fold-purpose-100", rex(true, 2), 100, false),
        ("fold-purpose-ascii-100", rex(true, 2), 100, true),
        ("fold-purpose-ascii-60", rex(true, 2), 60, true),
        ("fold-programs-100", rex(false, 2), 100, false),
        ("fold-programs-ascii-100", rex(false, 2), 100, true),
        ("fold-programs-ascii-60", rex(false, 2), 60, true),
        ("fold-cmd-probe", turns::probe(), 100, false),
        ("probe-alone", without_call(rex(false, 2), 2), 100, false),
    ];
    for (name, script, cols, ascii) in cases {
        let want = only_row(name);
        let rows = rows_of(script, cols, ascii);
        let start = want.trim_start().split("  ").next().unwrap();
        let got = rows_from(&rows, start);
        assert_eq!(got.len(), 1, "{name}: one row of {start:?}: {rows:#?}");
        assert_eq!(got[0], &want, "{name}");
    }
    // `probe-alone-cmd`: the quiet probe of `fold-cmd-probe` alone, before the answer.
    let alone = without_call(without_call(turns::probe(), 2), 3);
    let rows = rows_of(alone, 100, false);
    let want = only_row("probe-alone-cmd");
    assert_eq!(rows[row_of(&rows, "\u{2717} $ rg")], want);
}

/// `snapshots-off`: with `proof: off` nothing of the turn folds. The quiet probe keeps
/// its dim `✗`, its code and its command row.
#[test]
fn with_snapshots_off_no_call_folds() {
    let script = ended_with(turns::rex(), 1, proof_of(CallProof::Off));
    let rows = text_rows(script, 100);
    let start = row_of(&rows, "\u{2717} find where rex");
    let frame = Frame::plain("snapshots-off").unwrap();
    let from = frame.row("\u{2717} find where rex").unwrap();
    for at in 0..5 {
        assert_eq!(rows[start + at], frame.rows[from + at].text.trim_end(), "row {at}");
    }
    assert!(rows_from(&rows, "\u{2713} 2 checks").is_empty(), "{rows:#?}");
}

/// The fold rows of `rex-*`, `imv-*` and `long-*` (the note variant), by text.
#[test]
fn the_fold_rows_of_the_turns_are_their_frames() {
    let checks = "\u{2713} 2 checks";
    for cols in [100, 60] {
        let rex = format!("rex-{cols}");
        let rows = text_rows(turns::rex(), cols);
        assert_eq!(rows_from(&rows, checks), [&frame_row(&rex, checks)], "{rex}");
        let imv = format!("imv-{cols}");
        let rows = text_rows(turns::imv_first(), cols);
        let three = "\u{2713} 3 checks";
        assert_eq!(rows_from(&rows, three), [&frame_row(&imv, three)], "{imv}");
        let long = format!("long-{cols}-note");
        let rows = text_rows(turns::long(), cols);
        let frame = Frame::plain(&long).unwrap();
        let drawn: Vec<String> = frame
            .rows
            .iter()
            .map(|row| row.text.trim_end().to_owned())
            .filter(|row| {
                let row = row.trim_start();
                row.starts_with("\u{2713} 4 checks")
                    || row.starts_with(checks)
                    || row.starts_with("\u{2713} read ")
            })
            .collect();
        let written: Vec<&String> = rows
            .iter()
            .filter(|row| {
                let row = row.trim_start();
                row.starts_with("\u{2713} 4 checks")
                    || row.starts_with(checks)
                    || row.starts_with("\u{2713} read ")
            })
            .collect();
        assert_eq!(written, drawn.iter().collect::<Vec<_>>(), "{long}");
    }
}

/// A case of the cells of the fold rows: the board, its frame, the depth, the width,
/// the ASCII glyphs, the turn and the start of each row.
type Cells = (&'static str, u32, Depth, u16, bool, Script, &'static [&'static str]);

/// A change to the end of a call.
type Change = Box<dyn Fn(&mut Event)>;

/// The fold rows cell by cell.
#[test]
fn the_fold_rows_are_the_design_in_each_depth() {
    let tc = Depth::TrueColor;
    let cases: Vec<Cells> = vec![
        ("LN6-Fail", 1, tc, 100, false, rex(true, 2), &["\u{2713} 2"]),
        ("LN6-Fail", 2, Depth::NoColor, 100, false, rex(true, 2), &["\u{2713} 2"]),
        ("LN6-Fail", 3, Depth::Ansi16, 100, true, rex(true, 2), &["+ 2"]),
        ("LN6-Fail", 4, Depth::NoColor, 60, true, rex(true, 2), &["+ 2"]),
        ("LN6-Fail", 5, tc, 100, false, rex(false, 2), &["\u{2713} 2"]),
        ("LN6-Fail", 6, Depth::NoColor, 100, false, rex(false, 2), &["\u{2713} 2"]),
        ("LN6-Fail", 7, Depth::Ansi16, 100, true, rex(false, 2), &["+ 2"]),
        ("LN6-Fail", 8, Depth::NoColor, 60, true, rex(false, 2), &["+ 2"]),
        ("LN6-Fail", 11, tc, 100, false, without_call(rex(false, 2), 2), &["\u{2717} which"]),
        ("LN5-Fail", 11, tc, 100, false, turns::probe(), &["\u{2713} 3"]),
        (
            "LN5-Fail",
            12,
            tc,
            100,
            false,
            without_call(without_call(turns::probe(), 2), 3),
            &["\u{2717} $ rg"],
        ),
        ("LN5-Depths", 7, Depth::Ansi16, 60, false, rex(false, 1), &["\u{2713} 2"]),
        ("LN5-Depths", 8, Depth::NoColor, 60, false, rex(false, 1), &["\u{2713} 2"]),
        ("LN6-Rex", 2, tc, 100, false, turns::rex(), &["\u{2713} 2"]),
        ("LN6-Rex", 4, tc, 60, false, turns::rex(), &["\u{2713} 2"]),
        ("LN6-Depths", 1, Depth::Ansi16, 60, false, turns::rex(), &["\u{2713} 2"]),
        ("LN6-Depths", 2, Depth::NoColor, 60, false, turns::rex(), &["\u{2713} 2"]),
        ("LN5-Imv", 2, tc, 100, false, turns::imv_first(), &["\u{2713} 3"]),
        ("LN5-Imv", 4, tc, 60, false, turns::imv_first(), &["\u{2713} 3"]),
        ("LN5-Long", 2, tc, 100, false, turns::long(), &LONG_ROWS),
        ("LN5-Long", 4, tc, 60, false, turns::long(), &LONG_ROWS),
        ("LN5-Depths", 1, Depth::Ansi16, 60, false, turns::long(), &LONG_LATE_ROWS),
        ("LN5-Depths", 2, Depth::NoColor, 60, false, turns::long(), &LONG_LATE_ROWS),
    ];
    for (board, number, depth, cols, ascii, script, starts) in cases {
        let frame = Frame::load(board, number).unwrap();
        let rows = screen(script, options(depth, cols, ascii), cols);
        for start in starts {
            let drawn: Vec<usize> = (0..frame.rows.len())
                .filter(|&at| frame.rows[at].text.trim_start().starts_with(start))
                .collect();
            let written = rows_from(&rows, start);
            assert!(!drawn.is_empty(), "{board} {number}: no row {start:?}");
            // NOTE: a board of depths draws the end of the turn only: its rows are the
            // last ones that the turn writes.
            assert!(written.len() >= drawn.len(), "{board} {number} {start:?}: {rows:#?}");
            for (at, row) in drawn.iter().rev().zip(written.iter().rev()) {
                assert_rows(&frame, *at..=*at, &format!("{row}\n"), depth);
            }
        }
    }
}

/// The starts of the fold rows of the long turn: the two runs of checks, the run of
/// 4, and the read alone after the steer.
const LONG_ROWS: [&str; 3] =
    ["\u{2713} 4 checks", "\u{2713} 2 checks", "\u{2713} read crates/efr-daemon/src/state.rs"];

/// The fold rows of the long turn that `LN5-Depths` 1 and 2 draw.
const LONG_LATE_ROWS: [&str; 2] =
    ["\u{2713} 2 checks", "\u{2713} read crates/efr-daemon/src/state"];

/// In a window of 140 columns the fold row is cut at 99 columns too, with `(+n)`.
#[test]
fn in_a_window_of_140_the_fold_row_is_cut_at_99_columns() {
    let long = "a very long purpose that tells what this check looks for in the tree";
    let script = ended_with(
        (2..6).fold(turns::rex(), |script, n| {
            let mut script = script;
            let input = json!({ "purpose": format!("{long} {n}"), "command": "true" });
            script.insert(script.len() - 3, (2_300, started(n + 10, input)));
            script.insert(script.len() - 3, (2_400, unchanged(n + 10)));
            script
        }),
        1,
        |_| {},
    );
    let rows = text_rows(script, 140);
    let fold = &rows_from(&rows, "\u{2713} 6 checks")[0];
    let width = display_width(fold, WidthMethod::CodePoint);
    assert!(width <= 99, "{width} columns: {fold:?}");
    assert!(fold.contains("(+"), "{fold:?}");
}

/// A shell call `n` of the rex turn, contained, with `input`.
fn started(n: u8, input: Value) -> Event {
    Event::ToolCallStarted {
        turn_id: turns::turn(),
        call_id: call(n),
        tool: "shell".to_owned(),
        input,
        manual_input: false,
        launch: Some(Launch::contained()),
        freeform: false,
    }
}

/// The end of shell call `n`, exit 0, that changed nothing.
fn unchanged(n: u8) -> Event {
    Event::ToolCallCompleted {
        turn_id: turns::turn(),
        call_id: call(n),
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
    }
}

/// Three checks, 1, 2 and 3, with `between` sent after the end of check 1 and
/// `change` made to check 2: the rows that a terminal of 100 columns keeps.
fn three_checks(between: Vec<Event>, change: impl Fn(&mut Event)) -> Vec<String> {
    three_checks_with(between, Vec::new(), change)
}

/// [`three_checks`] with `during` sent while check 2 runs.
fn three_checks_with(
    between: Vec<Event>,
    during: Vec<Event>,
    change: impl Fn(&mut Event),
) -> Vec<String> {
    let mut acts = vec![Sent(0, turns::rex()[0].1.clone())];
    for n in 1..=3 {
        let at = i64::from(n) * 1_000;
        acts.push(Sent(at, started(n, json!({ "command": format!("check {n}") }))));
        if n == 2 {
            acts.extend(during.iter().cloned().map(|event| Sent(at + 50, event)));
        }
        let mut end = unchanged(n);
        if n == 2 {
            change(&mut end);
        }
        acts.push(Sent(at + 100, end));
        if n == 1 {
            acts.extend(between.iter().cloned().map(|event| Sent(at + 200, event)));
        }
    }
    acts.push(Sent(
        9_000,
        Event::AssistantMessageCompleted {
            turn_id: turns::turn(),
            index: 0,
            text: "Done.".to_owned(),
        },
    ));
    let size = Size { cols: 100, rows: 40 };
    let options = RenderOptions::new(100).with_colour(ColourMode::None);
    let Played { screen, .. } = played(turns::turn(), LOOK, options, size, &acts);
    screen.rows.iter().map(|row| bare(row)).collect()
}

/// True when `rows` hold the three checks as one row.
fn folded(rows: &[String]) -> bool {
    rows_from(rows, "\u{2713} 3 checks").len() == 1
}

#[test]
fn three_checks_that_changed_nothing_fold() {
    let rows = three_checks(Vec::new(), |_| {});
    assert!(folded(&rows), "{rows:#?}");
    assert_eq!(
        rows_from(&rows, "\u{2713} 3 checks")[0],
        "  \u{2713} 3 checks  $ check 1 \u{b7} $ check 2 \u{b7} $ check 3"
    );
}

#[test]
fn a_status_a_draft_and_the_end_of_a_thought_break_nothing() {
    // NOTE: a thought of 2 s or more still writes its row to the scrollback, which ends
    // the run, until step S10; a short thought writes nothing.
    let between = vec![Event::ThoughtEnded {
        turn_id: turns::turn(),
        title: Some("Look".to_owned()),
        words: None,
        secs: 1,
    }];
    let rows = three_checks(between, |_| {});
    assert!(folded(&rows), "{rows:#?}");
    let mut acts = acts(turns::rex());
    acts.insert(
        3,
        Drafted(DraftPart::Context(efr_protocol::ContextUse {
            tokens: 10,
            limit: 100,
            window: 100,
        })),
    );
    let size = Size { cols: 100, rows: 40 };
    let options = RenderOptions::new(100).with_colour(ColourMode::None);
    let Played { screen, .. } = played(turns::turn(), LOOK, options, size, &acts);
    let rows: Vec<String> = screen.rows.iter().map(|row| bare(row)).collect();
    assert_eq!(rows_from(&rows, "\u{2713} 2 checks").len(), 1, "{rows:#?}");
}

/// A read of a file under the home of the user, outside the project, names it from `~`
/// in a fold.
#[test]
fn a_read_under_the_home_names_its_path_from_the_tilde() {
    let read = |n: u8, path: &str| Event::ToolCallStarted {
        turn_id: turns::turn(),
        call_id: call(n),
        tool: "read_file".to_owned(),
        input: json!({ "path": path }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    let ok = |n: u8| {
        let mut end = unchanged(n);
        if let Event::ToolCallCompleted { exit_code, proof, .. } = &mut end {
            *exit_code = None;
            *proof = None;
        }
        end
    };
    let script = vec![
        Sent(0, turns::rex()[0].1.clone()),
        Sent(10, read(1, "/home/user/.config/hypr/hyprland.conf")),
        Sent(20, ok(1)),
        Sent(30, read(2, "/home/u/p/app/src/lib.rs")),
        Sent(40, ok(2)),
        Sent(
            50,
            Event::AssistantMessageCompleted {
                turn_id: turns::turn(),
                index: 0,
                text: "Done.".to_owned(),
            },
        ),
    ];
    let size = Size { cols: 100, rows: 40 };
    let options = RenderOptions::new(100).with_colour(ColourMode::None);
    let Played { screen, .. } = played(turns::turn(), LOOK, options, size, &script);
    let rows: Vec<String> = screen.rows.iter().map(|row| bare(row)).collect();
    let want = "  \u{2713} 2 checks  read ~/.config/hypr/hyprland.conf \u{b7} read src/lib.rs";
    assert_eq!(rows_from(&rows, "\u{2713} 2 checks"), [want], "{rows:#?}");
}

/// Each change to check 2 that makes it a row of its own: the three checks do not fold.
#[test]
fn a_call_that_changed_something_or_has_something_to_say_breaks_the_run() {
    let file = FileChange {
        path: "src/lib.rs".to_owned(),
        kind: efr_protocol::ChangeKind::Modified,
        from: None,
        added: 1,
        removed: 0,
        binary: false,
        uncounted: false,
    };
    // A summary of the sandbox with one field set from JSON, as efrd sends it.
    let summary = |field: &'static str, value: Value| {
        move |event: &mut Event| {
            if let Event::ToolCallCompleted { sandbox, .. } = event {
                let mut summary = serde_json::to_value(SandboxSummary::default()).unwrap();
                summary[field] = value.clone();
                *sandbox = Some(serde_json::from_value(summary).unwrap());
            }
        }
    };
    let blocked = json!([{ "host": "example.com", "port": 443, "reason": "not_allowed" }]);
    let bus = json!([{
        "bus": "session",
        "name": "org.freedesktop.systemd1",
        "member": "StartUnit",
        "path": "/org/freedesktop/systemd1",
    }]);
    let surface = json!([{ "path": "/home/u/.bashrc", "rule": "shell rc", "quarantined": false }]);
    let cases: Vec<(&str, Change)> = vec![
        (
            "changed a file",
            Box::new(move |event: &mut Event| {
                // NOTE: the proof stays `unchanged`: `changes` alone breaks the run.
                if let Event::ToolCallCompleted { changes, .. } = event {
                    *changes = Some(FileChanges::from_files(vec![file.clone()]));
                }
            }),
        ),
        ("git changed", Box::new(proof_of(CallProof::GitChanged))),
        (
            "no proof",
            Box::new(|event: &mut Event| {
                if let Event::ToolCallCompleted { proof, .. } = event {
                    *proof = None;
                }
            }),
        ),
        ("exit 1", Box::new(exit_of(1))),
        (
            "a real error",
            Box::new(|event: &mut Event| {
                if let Event::ToolCallCompleted { is_error, .. } = event {
                    *is_error = true;
                }
            }),
        ),
        (
            "refused",
            Box::new(|event: &mut Event| {
                if let Event::ToolCallCompleted { refusal, exit_code, .. } = event {
                    *refusal = Some("session bus".to_owned());
                    *exit_code = None;
                }
            }),
        ),
        (
            "left running",
            Box::new(|event: &mut Event| {
                if let Event::ToolCallCompleted { left_running, .. } = event {
                    *left_running = true;
                }
            }),
        ),
        ("blocked host", Box::new(summary("blocked", blocked))),
        ("bus refusal", Box::new(summary("bus_refused", bus))),
        ("stopped background", Box::new(summary("background_stopped", json!(["sleep 100"])))),
        ("survivor", Box::new(summary("survivors", json!(["sleep 100"])))),
        ("surface change", Box::new(summary("surface_changes", surface))),
        ("setup error", Box::new(summary("setup_error", json!("no bwrap")))),
    ];
    for (name, change) in cases {
        let rows = three_checks(Vec::new(), change);
        assert!(!folded(&rows), "{name}: {rows:#?}");
    }
}

/// Each event between check 1 and check 2 that writes a row: the three checks do not
/// fold, and check 1 is a row of its own.
#[test]
fn a_row_between_two_checks_ends_the_run() {
    let turn = turns::turn();
    let cases: Vec<(&str, Vec<Event>)> = vec![
        (
            "steer",
            vec![
                Event::TurnSteered { turn_id: turn, text: "use x".to_owned() },
                Event::SteeringDelivered { turn_id: turn, steers: Vec::new() },
            ],
        ),
        (
            "answer",
            vec![Event::AssistantMessageCompleted {
                turn_id: turn,
                index: 0,
                text: "First part.".to_owned(),
            }],
        ),
        (
            "edit",
            vec![
                Event::ToolCallStarted {
                    turn_id: turn,
                    call_id: call(9),
                    tool: "edit".to_owned(),
                    input: json!({ "path": "/home/u/p/app/src/lib.rs", "old": "a", "new": "b" }),
                    manual_input: false,
                    launch: None,
                    freeform: false,
                },
                unchanged(9),
            ],
        ),
    ];
    for (name, between) in cases {
        let rows = three_checks(between, |_| {});
        assert!(!folded(&rows), "{name}: {rows:#?}");
        assert_eq!(rows_from(&rows, "\u{2713} $ check 1").len(), 1, "{name}: {rows:#?}");
    }
}

/// A shell call that asked the user, or that became a job, is a row of its own: the
/// three checks do not fold.
#[test]
fn a_question_or_a_job_breaks_the_run() {
    let turn = turns::turn();
    let asked = Event::ApprovalRequested {
        turn_id: turn,
        call_id: call(2),
        summary: "network: example.com".to_owned(),
        diff_preview: None,
        interactive: false,
        exit: None,
        expires_in_secs: None,
        local_only: false,
        reason: None,
    };
    let job = Event::JobStarted {
        turn_id: turn,
        call_id: call(2),
        job: crate::testing::job(1, "check 2"),
        launcher_pid: 4242,
        launcher_start: 99,
    };
    for (name, event) in [("question", asked), ("job", job)] {
        let rows = three_checks_with(Vec::new(), vec![event], |_| {});
        assert!(!folded(&rows), "{name}: {rows:#?}");
    }
    // The mode of every script is `auto`.
    assert!(matches!(
        &turns::rex()[0].1,
        Event::TurnStarted { settings: Some(settings), .. } if settings.mode == Mode::Auto
    ));
}
