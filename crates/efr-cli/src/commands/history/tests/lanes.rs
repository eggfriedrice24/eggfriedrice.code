//! `efr history --last` and `-v` against the frames of the Lanes build (T11 of r016):
//! `last-100-note` and `last-60-note` (LN6-Full 5 and 2), every row by text and cell by
//! cell; `v-rex-100` and `v-rex-60` (LN6-Rules 1 and 2), their row range;
//! and the rules of history that no frame draws.

use std::path::Path;

use efr_protocol::{
    CommandId, ConversationHistoryResult, EffectiveSettings, Event, EventEnvelope, Origin, Seq,
    TurnSettings,
};
use efr_test_support::design::{Depth, ELIDED, Frame, assert_text, check_rows_where, turns};
use jiff::tz::TimeZone;

use crate::commands::history::{Head, Shown, print};
use crate::testing::{bare, design_options};

/// The time zone of the tests.
static UTC: TimeZone = TimeZone::UTC;

/// The conversation of the frames: its short id is `019a9b11`.
const CONVERSATION: &str = "019a9b11-3d00-7a10-8b20-000000000001";

/// The head of the long turn: the fourth turn of its conversation.
fn head() -> Head {
    Head {
        title: Some("fix steer race in turn loop".to_owned()),
        place: "app".to_owned(),
        turns: 4,
    }
}

/// The settings of the turns of the frames: `auto` on the model of the account `work`,
/// `work/claude-opus-5-5 high`, as the view tests give them.
fn work() -> EffectiveSettings {
    EffectiveSettings {
        effort: Some("high".to_owned()),
        provider: Some("anthropic-api.work".to_owned()),
        ..turns::auto()
    }
}

/// The page of `script` with `prompt` queued right before it, at 14:31 on the daemon's
/// clock, the turn on the model of [`work`].
fn page_of(script: Vec<(i64, Event)>, prompt: Option<&str>) -> ConversationHistoryResult {
    let script = script.into_iter().map(|(millis, mut event)| {
        if let Event::TurnStarted { settings, .. } = &mut event {
            *settings = Some(work());
        }
        (millis, event)
    });
    let start: jiff::Timestamp = "2026-11-12T14:31:00Z".parse().unwrap();
    let queued = prompt.map(|text| {
        let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
        let event = Event::PromptQueued {
            turn_id: turns::turn(),
            command_id,
            text: text.to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        };
        (0, event)
    });
    // NOTE: a `steering_delivered` of a script that names no steer names the steers so
    // far, as the view tests read it.
    let mut steers = Vec::new();
    let events = queued
        .into_iter()
        .chain(script)
        .zip(1..)
        .map(|((millis, mut event), seq)| {
            turns::read_steers(&mut event, Seq::new(seq), &mut steers);
            EventEnvelope {
                seq: Seq::new(seq),
                conversation_id: None,
                at: start + jiff::SignedDuration::from_millis(millis),
                event,
            }
        })
        .collect();
    ConversationHistoryResult { events, next_cursor: None }
}

/// `efr history` of `page` at `cols` columns in `depth`: with `last`, `--last`; with
/// `verbose`, `-v`.
fn history(
    page: &ConversationHistoryResult,
    depth: Depth,
    cols: u16,
    last: bool,
    verbose: bool,
) -> String {
    let options = design_options(depth, cols);
    let head = head();
    let shown = Shown {
        options: &options,
        verbose,
        last,
        home: Some(Path::new(turns::HOME)),
        scratch_root: None,
        zone: &UTC,
        head: Some(&head),
        file_links: true,
        links: None,
        last_undone: false,
    };
    print(CONVERSATION.parse().unwrap(), page, &shown).text
}

/// The long turn of `,last` (`efr history --last -v`) at `cols` columns in `depth`.
fn last(depth: Depth, cols: u16) -> String {
    history(&page_of(turns::long(), Some(turns::LONG_PROMPT)), depth, cols, true, true)
}

/// The rows of a `,last` frame that efr writes: from the head to the done row, without
/// the shell's rows. The blank row under the done row comes from the prompt theme.
fn written(frame: &Frame) -> std::ops::Range<usize> {
    let done = frame.row("\u{2713} done").unwrap();
    1..done + 1
}

/// The rows of `range` of `frame` that hold the code of a diff, from 0 for the first
/// row of the range: the rows after a hunk row or the row of an edit whose column 4 is
/// a sign or a space. A first hunk with no function context has no hunk row.
fn code_rows(frame: &Frame, range: std::ops::Range<usize>) -> Vec<usize> {
    let mut code = Vec::new();
    let mut in_diff = false;
    for (at, row) in frame.rows[range].iter().enumerate() {
        let text = &row.text;
        let head = text.trim_start();
        if head.starts_with("@@") || head.starts_with("\u{2713} edit ") {
            in_diff = true;
            continue;
        }
        let signed =
            text.starts_with("    ") && matches!(text.chars().nth(4), Some('+' | '-' | ' '));
        in_diff &= signed;
        if in_diff {
            code.push(at);
        }
    }
    code
}

/// The rows of `real` from the one that starts with `start`, `count` of them.
fn rows_from(real: &str, start: &str, count: usize) -> String {
    let rows: Vec<&str> = real.split_inclusive('\n').collect();
    let at = rows.iter().position(|row| bare(row).trim_start().starts_with(start)).unwrap();
    rows[at..at + count].concat()
}

/// `,last` of the long turn: each row of `last-100-note` and `last-60-note` by text, and
/// the rows of LN6-Full 5 and 2 from the head to the done row cell by cell, the lane
/// note too. The code of a diff compares by its text and its tint: its syntax colours
/// are the code block's, whose tests own them.
#[test]
fn last_is_its_frames() {
    for (cols, number) in [(100, 5), (60, 2)] {
        let plain = Frame::plain(&format!("last-{cols}-note")).unwrap();
        let real = last(Depth::TrueColor, cols);
        let range = written(&plain);
        assert_text(&plain, range.clone(), &bare(&real));
        let board = Frame::load("LN6-Full", number).unwrap();
        let range = board.row("fix steer race").unwrap()..board.row("\u{2713} done").unwrap() + 1;
        let code = code_rows(&board, range.clone());
        // NOTE: the spec table gives the label of a real error the text role (a purpose
        // in italic, r016 section 0.4); LN6-Full draws it muted, so its cells compare by
        // their text. LN6-Fail 9 and 10 draw it in the text role.
        let failed = board.rows[range.clone()]
            .iter()
            .position(|row| row.text.trim_start().starts_with("\u{2717} run the steer"));
        let label = 4..4 + "run the steer tests".len();
        let text_only = |row: usize, col: usize| {
            (code.contains(&row) && col >= 6) || (Some(row) == failed && label.contains(&col))
        };
        let real = rows_from(&real, "fix steer race", range.len());
        check_rows_where(&board, range, &real, Depth::TrueColor, text_only)
            .unwrap_or_else(|problem| panic!("{cols}: {problem}"));
    }
}

/// `,last` of the long turn at 60 columns in 16 colours and with `NO_COLOR`, cell by
/// cell against LN6-Depths 4 and 5 (D19 of r017 slice 2): the rows from the head into
/// the first failed call, where the board cuts the turn. Without colour the sign of a
/// diff row is bold and never dim (D33 of r016: bold and dim on one cell cancel on most
/// terminals). The code of a diff compares by its text, as in [`last_is_its_frames`].
#[test]
fn last_is_its_frames_in_16_colours_and_without_colour() {
    for (depth, number) in [(Depth::Ansi16, 4), (Depth::NoColor, 5)] {
        let board = Frame::load("LN6-Depths", number).unwrap();
        let real = last(depth, 60);
        let start = board.row("fix steer race").unwrap();
        let end = board.rows.iter().position(|row| row.text == ELIDED).unwrap();
        let code = code_rows(&board, start..end);
        // NOTE: the board draws the label of the real error dim, as LN6-Full does; its
        // cells compare by their text, as in [`last_is_its_frames`].
        let failed = board.row("\u{2717} run the steer").unwrap() - start;
        let label = 4..4 + "run the steer tests".len();
        let text_only = |row: usize, col: usize| {
            (code.contains(&row) && col >= 6) || (row == failed && label.contains(&col))
        };
        let real = rows_from(&real, "fix steer race", end - start);
        check_rows_where(&board, start..end, &real, depth, text_only)
            .unwrap_or_else(|problem| panic!("{depth:?}: {problem}"));
    }
}

/// `efr history -v` of a failed call with a long output, cell by cell against LN7-Calls
/// 6 (frames 23, 24, 25, with G7; D4 of r017 slice 2): a muted row `… 212 earlier
/// lines` at the output column above the last 3 lines. The board draws the label of the
/// real error dim, as LN6-Full does; its cells compare by their text.
#[test]
fn verbose_counts_the_earlier_lines_of_a_long_output() {
    for number in [23, 24, 25] {
        let board = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let real = history(&page_of(turns::suite(), None), depth, cols, false, true);
        let start = "\u{2717} run the whole";
        let first = board.row(start).unwrap();
        let count = board.rows.len() - first;
        let label = 4..4 + turns::SUITE_PURPOSE.len();
        let text_only = |row: usize, col: usize| row == 0 && label.contains(&col);
        let real = rows_from(&real, start, count);
        check_rows_where(&board, first.., &real, depth, text_only)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
}

/// `efr history` of a one-command refusal, cell by cell against LN7-Calls 3 (frames 13,
/// 14, 15, with G1; D5 of r017 slice 2): the row of the view, with the short words at
/// 60 columns.
#[test]
fn history_shows_the_short_words_of_a_one_command_refusal() {
    let start = "! enable rex";
    for number in [13, 14, 15] {
        let board = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let real = history(&page_of(turns::rex_one_command(), None), depth, cols, false, false);
        let at = board.row(start).unwrap();
        check_rows_where(&board, at..=at, &rows_from(&real, start, 1), depth, |_, _| false)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
}

/// `efr history` of the refused deletes of LN8-Refusals 1 A and 2, cell by cell (D23 of
/// r017 slice 2): the rows of the view at 100, 60 and 40 columns. `-v` keeps the whole
/// words. A call with a purpose shows the same rows.
#[test]
fn history_cuts_the_command_of_a_refused_delete_first() {
    let page = page_of(turns::refused_deletes(), None);
    let with_purpose = page_of(turns::refused_deletes_with_purpose(), None);
    for (numbers, first) in turns::REFUSED_DELETE_FRAMES {
        for (&number, page) in
            numbers.iter().flat_map(|number| [(number, &page), (number, &with_purpose)])
        {
            let board = Frame::load("LN8-Refusals", number).unwrap();
            let (depth, cols) = (board.depth, board.cols);
            let real = history(&page, depth, cols, false, false);
            let refused: Vec<&str> = real
                .split_inclusive('\n')
                .filter(|row| bare(row).trim_start().starts_with("! "))
                .collect();
            let at = board.row("! ").unwrap();
            let drawn =
                board.texts().iter().filter(|row| row.trim_start().starts_with("! ")).count();
            let rows = refused[first..first + drawn].concat();
            check_rows_where(&board, at..at + drawn, &rows, depth, |_, _| false)
                .unwrap_or_else(|problem| panic!("{number}: {problem}"));
        }
    }
    let verbose = bare(&history(&page, Depth::TrueColor, 60, false, true));
    assert!(verbose.contains("refused \u{b7} deletes ~ (your home directory)"), "{verbose}");
}

/// `efr history` of the turn of LN8-Refusals 3 A (frames 24, 25, 27, 28; D27 of r017
/// slice 2), cell by cell, the rows of its calls: the row of the stopped call names
/// what it deleted, from the end of the turn, as the view does.
#[test]
fn history_keeps_the_row_of_an_interrupted_call_with_what_it_changed() {
    let page = page_of(turns::stopped_clean(), None);
    let first = "\u{2713} $ du";
    for number in [24, 25, 27, 28] {
        let board = Frame::load("LN8-Refusals", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let real = history(&page, depth, cols, false, false);
        let at = board.row(first).unwrap();
        check_rows_where(&board, at..at + 3, &rows_from(&real, first, 3), depth, |_, _| false)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
}

/// `efr history -v` of a call with the view of the session bus, cell by cell against
/// LN7-Calls 4 (frames 16, 17, 18; D6 of r017 slice 2): its `sandbox:` row stands
/// between its command and its output at the output column, names the view, and at 60
/// columns wraps at its words with its next row at the same column. The plain form
/// shows no such row.
#[test]
fn verbose_shows_the_sandbox_row_of_a_call_with_a_view() {
    let start = "\u{2713} read the status";
    for number in [16, 17, 18] {
        let board = Frame::load("LN7-Calls", number).unwrap();
        let (depth, cols) = (board.depth, board.cols);
        let real = history(&page_of(turns::rex_status(), None), depth, cols, false, true);
        let first = board.row(start).unwrap();
        let count = board.rows.len() - first;
        let real = rows_from(&real, start, count);
        check_rows_where(&board, first.., &real, depth, |_, _| false)
            .unwrap_or_else(|problem| panic!("{number}: {problem}"));
    }
    let plain =
        bare(&history(&page_of(turns::rex_status(), None), Depth::NoColor, 100, false, false));
    assert!(!plain.contains("sandbox:"), "{plain}");
}

/// An output that efr cut in its middle has no row of earlier lines: its count would be
/// wrong (D37 of r017 slice 2).
#[test]
fn verbose_counts_no_earlier_lines_of_an_output_that_efr_cut() {
    let mut script = turns::suite();
    for (_, event) in &mut script {
        if let Event::ToolCallCompleted { truncated, .. } = event {
            *truncated = true;
        }
    }
    let real = bare(&history(&page_of(script, None), Depth::NoColor, 100, false, true));
    assert!(!real.contains("earlier line"), "{real}");
    assert!(real.contains(turns::SUITE_LAST[0]), "{real}");
    let whole = bare(&history(&page_of(turns::suite(), None), Depth::NoColor, 100, false, true));
    assert!(whole.contains("    \u{2026} 212 earlier lines\n"), "{whole}");
}

/// `efr history -v` of the rex turn: the rows of `v-rex-100` and `v-rex-60`, a fragment
/// from the thought row into the command of the second call, by text and cell by cell
/// against LN6-Rules 1 and 2.
#[test]
fn verbose_is_the_rex_frames() {
    for (cols, number) in [(100, 1), (60, 2)] {
        let plain = Frame::plain(&format!("v-rex-{cols}")).unwrap();
        let real = history(&page_of(turns::rex(), None), Depth::TrueColor, cols, false, true);
        let rows: Vec<&str> = real.split_inclusive('\n').collect();
        let start =
            rows.iter().position(|row| bare(row).trim_start().starts_with("\u{25b8}")).unwrap();
        let real = rows[start..start + plain.rows.len()].concat();
        assert_text(&plain, .., &bare(&real));
        let board = Frame::load("LN6-Rules", number).unwrap();
        let first = board.row("\u{25b8}").unwrap();
        let range = first..first + plain.rows.len();
        check_rows_where(&board, range, &real, Depth::TrueColor, |_, _| false)
            .unwrap_or_else(|problem| panic!("{cols}: {problem}"));
    }
}

/// The rex turn with the reviewer's refusal of its third call and the rationale of the
/// reviewer: the exit of the imv write, with the line of the third call.
fn rex_refused() -> Vec<(i64, Event)> {
    let mut script = turns::rex();
    let judged = turns::imv_follow_up()
        .into_iter()
        .filter_map(|(_, event)| match event {
            Event::ExitRequested { .. } | Event::ExitJudged { .. } => Some(event),
            _ => None,
        })
        .map(|mut event| {
            match &mut event {
                Event::ExitRequested { call_id, record, .. } => {
                    *call_id = turns::call(3);
                    turns::REX_ENABLE.clone_into(&mut record.action.line);
                    record.facts.targets.clear();
                }
                Event::ExitJudged { call_id, verdict, rationale, .. } => {
                    *call_id = turns::call(3);
                    *verdict = efr_protocol::Verdict::Deny;
                    *rationale = Some(REX_RATIONALE.to_owned());
                }
                _ => {}
            }
            event
        });
    let at = script.iter().position(|(millis, _)| *millis == 3_010).unwrap();
    for (n, event) in judged.enumerate() {
        script.insert(at + n, (3_005, event));
    }
    script
}

/// Why the reviewer refused the third call of [`rex_refused`].
const REX_RATIONALE: &str = "no message of yours asks to enable a unit on the session bus";

/// T11: `-v` shows the reason and the risk of the reviewer's yes under the allowed row
/// (the imv follow-up) and its rationale under a refusal (the rex turn); the plain form
/// shows neither. `-v` puts the tokens on the done row; the plain form does not.
#[test]
fn verbose_adds_the_reasons_of_the_reviewer_and_the_tokens() {
    let shown = |script: Vec<(i64, Event)>, verbose: bool| {
        bare(&history(&page_of(script, None), Depth::NoColor, 100, false, verbose))
    };
    let reason = "(low risk; you asked";
    let verbose = shown(turns::imv_follow_up(), true);
    // NOTE: at 100 columns the reason wraps at its words, each next row 2 columns in.
    assert!(verbose.contains("\n    imv)\n"), "{verbose}");
    let allowed = verbose.find("\u{2713} reviewer allowed \u{b7} write").expect(&verbose);
    let reasoned = verbose.find(reason).expect(&verbose);
    assert!(allowed < reasoned, "{verbose}");
    assert!(
        verbose.contains("\u{2713} done  17s \u{b7} ctx 6% \u{b7} 12k in \u{b7} 1.1k out"),
        "{verbose}"
    );
    let plain = shown(turns::imv_follow_up(), false);
    assert!(!plain.contains(reason) && !plain.contains(" in \u{b7} "), "{plain}");
    assert!(plain.contains("\u{2713} done  17s \u{b7} ctx 6%\n"), "{plain}");

    // NOTE: the rationale wraps at its words, so its rows join with one space.
    let verbose = shown(rex_refused(), true).split_whitespace().collect::<Vec<_>>().join(" ");
    let refused = verbose.find("! enable rex and check that it runs").expect(&verbose);
    let rationale = verbose.find(REX_RATIONALE).expect(&verbose);
    assert!(refused < rationale, "the rationale stands under the refusal: {verbose}");
    let plain = shown(rex_refused(), false);
    assert!(!plain.contains(REX_RATIONALE), "{plain}");
}

/// R2-N2: `efr history` and `-v` show the allow row of a nearer dir as the follow view
/// does, the granted path and the asked path, the asked path cut first at 60 columns
/// (D11 of r017 slice 2). The file at home that the call wrote shows its `~` path on the
/// fact of its call, as `imv-100` and `imv-60` draw it.
#[test]
fn history_names_the_granted_and_the_asked_path_of_an_allow() {
    let fact = "  \u{2713} write the imv config  new ~/.config/imv/config +3";
    for (cols, asked) in [(100, "~/.config/imv/config"), (60, "~/\u{2026}/config")] {
        let row = format!("  \u{2713} reviewer allowed \u{b7} write ~/.config (for {asked})\n");
        for shown in [false, true] {
            let page = page_of(turns::imv_follow_up(), None);
            let text = bare(&history(&page, Depth::NoColor, cols, false, shown));
            assert!(text.contains(&row), "{cols} {shown}: {text}");
            assert!(text.contains(fact), "{cols} {shown}: {text}");
        }
    }
}

/// The rows that `-v` adds (the reasons and the rationale of the reviewer, the needs,
/// the usage) wrap in the lane: no such row is wider than the window, also below 98
/// columns, where the room of the window and the room of the lane differ. The wrap
/// keeps all the words.
#[test]
fn verbose_rows_fit_a_narrow_window() {
    use unicode_width::UnicodeWidthStr as _;
    for cols in [60_u16, 80] {
        for script in [turns::imv_follow_up(), rex_refused()] {
            let page = page_of(script, None);
            let shown = bare(&history(&page, Depth::TrueColor, cols, false, true));
            // NOTE: the rows of an answer are text that the terminal wraps, and the
            // plain form shows them too.
            let plain = bare(&history(&page, Depth::TrueColor, cols, false, false));
            let plain: std::collections::HashSet<&str> = plain.lines().collect();
            for row in shown.lines().filter(|row| !plain.contains(row)) {
                assert!(row.width() < usize::from(cols), "{cols}: {row:?}\n{shown}");
            }
        }
        let verbose =
            bare(&history(&page_of(rex_refused(), None), Depth::NoColor, cols, false, true));
        let words = verbose.split_whitespace().collect::<Vec<_>>().join(" ");
        assert!(words.contains(REX_RATIONALE), "{cols}: {verbose}");
    }
}

/// A turn `turn_id` with `prompt`, one answer `text` and its end, as events.
fn plain_turn(turn_id: efr_protocol::TurnId, prompt: &str, text: &str) -> Vec<Event> {
    let command_id: CommandId = "019a9b1c-3d00-7a10-8b20-0000000000c1".parse().unwrap();
    vec![
        Event::PromptQueued {
            turn_id,
            command_id,
            text: prompt.to_owned(),
            origin: Origin::Shell,
            context: None,
            settings: TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        },
        Event::TurnStarted {
            turn_id,
            cwd: "/home/u".into(),
            scope: efr_protocol::Scope::Machine,
            settings: None,
            unread_attachments: Vec::new(),
        },
        Event::AssistantMessageCompleted { turn_id, index: 0, text: text.to_owned() },
        Event::TurnCompleted {
            turn_id,
            usage: None,
            changes: None,
            context: None,
            stop: None,
            undo: None,
        },
    ]
}

/// `efr history --last`: when the newest page does not hold the start of the last turn,
/// efr asks for the page before it, and shows that turn alone, with no blank row under
/// the head.
#[tokio::test]
async fn last_follows_the_cursor_to_the_start_of_the_last_turn() {
    use efr_protocol::{Method, PageCursor};

    use crate::error::Exit;
    use crate::run;
    use crate::testing::{TestEnv, capture, command, envelope};

    let id = |n: u8| -> efr_protocol::TurnId {
        format!("019a9b1c-3d00-7a10-8b20-0000000001{n:02x}").parse().unwrap()
    };
    let mut events: Vec<EventEnvelope> = plain_turn(id(1), "the first prompt", "The first answer.")
        .into_iter()
        .chain(plain_turn(id(2), "the last prompt", "The last answer."))
        .zip(1..)
        .map(|(event, seq)| envelope(seq, event))
        .collect();
    // NOTE: the newest page starts with the start of the last turn; its prompt is on the
    // page before it.
    let newest = events.split_off(5);
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (request, method) = conn.request().await;
        let Method::ConversationHistory(params) = method else { panic!("expected history") };
        assert_eq!(params.cursor, None);
        let next = Some(PageCursor::new("c-1"));
        let page = ConversationHistoryResult { events: newest, next_cursor: next };
        conn.reply(request, &page).await;
        let (request, method) = conn.request().await;
        let Method::ConversationHistory(params) = method else { panic!("expected history") };
        assert_eq!(params.cursor, Some(PageCursor::new("c-1")));
        let page = ConversationHistoryResult { events, next_cursor: None };
        conn.reply(request, &page).await;
        let (request, method) = conn.request().await;
        assert!(matches!(method, Method::ConversationsRecent(_)), "{}", method.name());
        conn.reply(request, &efr_protocol::ConversationsRecentResult::default()).await;
        conn.until_closed().await;
    };
    let line = command(&["history", crate::testing::CONVERSATION, "--last"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success);
    let shown = captured.stdout();
    assert!(shown.starts_with("(no title) - 019a9b1c - last turn\n> the last prompt"), "{shown}");
    assert!(shown.contains("The last answer."), "{shown}");
    assert!(!shown.contains("first"), "{shown}");
}

/// D37 on both sides: a text of the model of 3 rows before a call is a lane note, one
/// cut row in the plain form and whole with `-v`; a text of 30 rows before a call is an
/// answer, whole in the plain form and one row with its count of rows with `--last`.
#[test]
fn a_short_text_before_a_call_is_a_note_and_a_tall_one_an_answer() {
    let script = |text: &str| -> Vec<(i64, Event)> {
        turns::rex()
            .into_iter()
            .map(|(millis, mut event)| {
                if let Event::ThoughtEnded { .. } = event {
                    event = Event::AssistantMessageCompleted {
                        turn_id: turns::turn(),
                        index: 0,
                        text: text.to_owned(),
                    };
                }
                (millis, event)
            })
            .collect()
    };
    let words = "I look at the units first and then at the files that start rex at login. ";
    let short = words.repeat(3);
    let rows = |last: bool, verbose: bool, text: &str| -> Vec<String> {
        let real = history(&page_of(script(text), None), Depth::NoColor, 60, last, verbose);
        bare(&real).lines().map(str::to_owned).collect()
    };
    // A note: one muted row in the lane, cut with `…`, or whole with `-v`.
    let plain = rows(false, false, &short);
    let note = plain.iter().find(|row| row.starts_with("  I look at")).expect("a note row");
    assert!(note.ends_with('\u{2026}'), "{plain:#?}");
    assert!(!plain.iter().any(|row| row.starts_with("\u{25cf} I look")), "{plain:#?}");
    let verbose = rows(false, true, &short);
    let at = verbose.iter().position(|row| row.starts_with("  I look at")).unwrap();
    assert!(verbose[at + 1].starts_with("  "), "{verbose:#?}");
    assert!(!verbose.iter().any(|row| row.starts_with("\u{25cf} I look")), "{verbose:#?}");
    // An answer: whole at column 0 with its mark, or one row with `--last`.
    let tall: String = (1..=30).map(|n| format!("- step {n}\n")).collect();
    let plain = rows(false, false, &tall);
    assert!(
        plain.iter().any(|row| row == "\u{25cf} - step 1" || row == "\u{25cf} step 1"),
        "{plain:#?}"
    );
    assert!(plain.iter().any(|row| row.ends_with("step 30")), "{plain:#?}");
    let last = rows(true, true, &tall);
    let row = last.iter().find(|row| row.starts_with("\u{25cf} ")).expect("the answer row");
    assert!(row.ends_with(" (30 rows)"), "{last:#?}");
    assert!(!last.iter().any(|row| row.ends_with("step 30")), "{last:#?}");
}

/// `-v` shows a line of output with the home directory as `~`; the command keeps the
/// path that it ran with (D25). The rex turn names `/home/u/.cargo/bin/rex` in its
/// output.
#[test]
fn verbose_shows_home_in_output_as_a_tilde_and_keeps_the_command() {
    let mut script = turns::rex();
    for (_, event) in &mut script {
        if let Event::ToolCallStarted { input, .. } = event
            && input["command"].as_str() == Some(turns::REX_READ)
        {
            input["command"] = serde_json::json!("cat /home/u/.config/rex.toml");
        }
    }
    let real = bare(&history(&page_of(script, None), Depth::NoColor, 100, false, true));
    assert!(real.contains("    ~/.cargo/bin/rex\n"), "{real}");
    assert!(!real.contains("/home/u/.cargo"), "{real}");
    assert!(real.contains("$ cat /home/u/.config/rex.toml"), "{real}");
}

/// An old log: no purpose, no `proof` and no `quiet` on its calls. No shell call folds,
/// and no row is the muted row of a quiet probe.
#[test]
fn an_old_log_folds_no_shell_call_and_has_no_quiet_row() {
    let script: Vec<(i64, Event)> = turns::rex()
        .into_iter()
        .map(|(millis, mut event)| {
            match &mut event {
                Event::ToolCallStarted { input, .. } => {
                    if let Some(input) = input.as_object_mut() {
                        input.remove("purpose");
                    }
                }
                Event::ToolCallCompleted { proof, quiet, .. } => {
                    *proof = None;
                    *quiet = false;
                }
                _ => {}
            }
            (millis, event)
        })
        .collect();
    let real = bare(&history(&page_of(script, None), Depth::NoColor, 100, false, false));
    assert!(!real.contains(" checks "), "{real}");
    // The probe with exit 2 is a real error now: its row has the time of an error.
    assert!(real.contains("  exit 2 \u{b7} 0.8s"), "{real}");
}

/// With the directory of the links, `-v` names each call whose command it wrapped or
/// split, with its whole command, for the caller to write into its file (D15); with no
/// directory it names none.
#[test]
fn verbose_names_the_files_of_its_links() {
    let page = page_of(turns::rex(), None);
    let options = design_options(Depth::TrueColor, 100);
    let head = head();
    let dir = Path::new("/run/user/1000/efr/calls");
    let shown = Shown {
        options: &options,
        verbose: true,
        last: false,
        home: Some(Path::new(turns::HOME)),
        scratch_root: None,
        zone: &UTC,
        head: Some(&head),
        file_links: true,
        links: Some(dir),
        last_undone: false,
    };
    let printed = print(CONVERSATION.parse().unwrap(), &page, &shown);
    let ids: Vec<_> = printed.files.iter().map(|(call_id, _)| *call_id).collect();
    assert_eq!(ids, [turns::call(1), turns::call(2), turns::call(3)]);
    assert_eq!(printed.files[0].1, turns::REX_FIND);
    assert!(printed.text.contains(&format!("{}", dir.display())), "the rows link to the files");
    let unlinked = print(CONVERSATION.parse().unwrap(), &page, &Shown { links: None, ..shown });
    assert!(unlinked.files.is_empty());
}

/// History writes the `?` row of a plain approval as the view does: it names the call,
/// never why the mode asks (smoke fail F of r016), in the plain form and with `-v`.
#[test]
fn the_question_of_a_plain_approval_names_the_call() {
    let page = page_of(turns::plain_asks(), None);
    for verbose in [false, true] {
        let text = bare(&history(&page, Depth::NoColor, 100, false, verbose));
        let questions: Vec<&str> = text.lines().filter(|row| row.starts_with("? ")).collect();
        assert_eq!(questions, turns::PLAIN_ASKS, "{text}");
    }
}

/// Fail G of r016: `--last` (`,last`) shows the work in full but leaves out the rows
/// that only audit a call, the snapshots and the needs that a call declared; `-v` keeps
/// them.
#[test]
fn last_leaves_out_the_snapshots_and_the_needs() {
    let mut script = turns::plain_asks();
    let snapshot = Event::SnapshotTaken {
        turn_id: turns::turn(),
        root: "app".to_owned(),
        phase: efr_protocol::SnapshotPhase::Pre,
        commit: "d614".repeat(10),
        files: 7,
        skipped: 1,
        ms: 5,
    };
    script.insert(1, (script[0].0, snapshot));
    let page = page_of(script, None);
    let verbose = bare(&history(&page, Depth::NoColor, 100, false, true));
    assert!(verbose.contains("snapshot before the turn of app"), "{verbose}");
    assert!(verbose.contains("needs: hosts git.example.org"), "{verbose}");
    let last = bare(&history(&page, Depth::NoColor, 100, true, true));
    assert!(!last.contains("snapshot "), "{last}");
    assert!(!last.contains("needs: "), "{last}");
    assert!(last.contains("git push"), "{last}");
}

/// A page that ends after a steer that no model call read yet (a turn that still runs,
/// or a page border inside a turn) shows the steer at its end, in the plain form and
/// with `-v`.
#[test]
fn a_page_that_ends_before_the_model_read_a_steer_shows_the_steer() {
    let script: Vec<(i64, Event)> = turns::long()
        .into_iter()
        .take_while(|(_, event)| !matches!(event, Event::SteeringDelivered { .. }))
        .collect();
    assert!(script.iter().any(|(_, event)| matches!(event, Event::TurnSteered { .. })));
    let page = page_of(script, Some(turns::LONG_PROMPT));
    for verbose in [false, true] {
        let text = bare(&history(&page, Depth::NoColor, 100, false, verbose));
        let steer = format!("\u{203a} {}", turns::LONG_STEER);
        let rows: Vec<&str> = text.lines().collect();
        let at = rows.iter().position(|row| *row == steer).expect(&text);
        let work = rows.iter().rposition(|row| row.starts_with("  \u{2713} ")).unwrap();
        assert!(work < at, "the steer stands after the work of the page: {text}");
        assert_eq!(text.matches(&steer).count(), 1, "{text}");
    }
}

/// Fail E of r016: on a terminal the head of `--last` is one row, also with a long
/// title, which is cut after a whole word; in a pipe it stays whole.
#[test]
fn the_head_row_of_the_last_turn_fits_the_window() {
    let title = "a steer sometimes lands after the turn ended. find the race";
    let shown = |cols: u16, terminal: bool| {
        let options = design_options(Depth::NoColor, cols).with_terminal(terminal);
        let head = Head { title: Some(title.to_owned()), place: "app".to_owned(), turns: 1 };
        let shown = Shown {
            options: &options,
            verbose: true,
            last: true,
            home: Some(Path::new(turns::HOME)),
            scratch_root: None,
            zone: &UTC,
            head: Some(&head),
            file_links: true,
            links: None,
            last_undone: false,
        };
        let page = page_of(turns::imv_first(), None);
        let text = print(CONVERSATION.parse().unwrap(), &page, &shown).text;
        bare(&text).lines().next().unwrap().to_owned()
    };
    let row = shown(60, true);
    assert!(row.ends_with(" \u{b7} app \u{b7} 019a9b11 \u{b7} turn 1 of 1"), "{row}");
    assert!(row.starts_with("a steer sometimes lands\u{2026} "), "{row}");
    assert!(row.chars().count() < 60, "{row}");
    assert!(shown(60, false).starts_with(title));
    assert!(shown(100, true).starts_with(title));
}
