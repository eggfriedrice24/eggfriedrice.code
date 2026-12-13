//! The live zone of the Lanes build (T9 of r016) against its plain frames: the status
//! row while the model thinks (`thinking-live`), a running call with its command and
//! the tail of its output (`live-command`, `note-live-2`), the growing fold over a
//! running call (`live-fold`), a running edit (`live-edit`) and a held text
//! (`note-live-1`), each with the status row and the input row at the bottom of the
//! screen, by text.

use std::path::PathBuf;

use efr_protocol::{
    ContextUse, Draft, DraftPart, EffectiveSettings, Event, EventEnvelope, Mode,
    OverriddenSettings, Seq,
};
use efr_test_support::design::{Depth, Frame, turns};

use super::super::super::super::{Look, TurnView};
use super::super::super::at;
use crate::terminal::Size;
use crate::testing::{Grid, design_options};

/// No motion: the spinner is one glyph, which [`plain`] makes the same as the frames'.
const LOOK: Look = Look { motion: false, summary: true, progress: false, bell: false, full: false };

/// The model of the frames' status rows: `work/claude-opus-5-5 high`.
fn work() -> EffectiveSettings {
    EffectiveSettings {
        mode: Mode::Auto,
        model: "claude-opus-5-5".to_owned(),
        effort: Some("high".to_owned()),
        provider: Some("anthropic-api.work".to_owned()),
        many_accounts: false,
        overridden: OverriddenSettings::default(),
        fallback: None,
        default_effort: None,
        mode_pick: None,
    }
}

/// A turn of `efr_test_support::design::turns` played on a view with an input row, on
/// the screen of a terminal.
pub(super) struct Live {
    pub(super) view: TurnView,
    pub(super) screen: Grid,
    /// The same writes with their paint, for a check of the cells.
    painted: super::super::Screen,
    size: Size,
    seq: u64,
    now: i64,
    /// The steers that no `steering_delivered` named yet.
    steers: Vec<Seq>,
}

impl Live {
    fn new(cols: u16) -> Live {
        Live::with_look(cols, LOOK)
    }

    /// [`Live::new`] with `look`.
    pub(super) fn with_look(cols: u16, look: Look) -> Live {
        let mut view = TurnView::new(turns::turn(), design_options(Depth::TrueColor, cols))
            .with_look(look)
            .with_home(Some(PathBuf::from(turns::HOME)))
            .with_model(Some(&work()))
            .with_input();
        view.start();
        view.show_row(true);
        let size = Size { cols, rows: 60 };
        Live {
            view,
            screen: Grid::new(cols),
            painted: super::super::Screen::new(cols),
            size,
            seq: 10,
            now: 0,
            steers: Vec::new(),
        }
    }

    /// The screen is `rows` rows high from the next frame on, as after a resize.
    pub(super) fn rows(&mut self, rows: u16) -> &mut Live {
        self.size.rows = rows;
        self
    }

    /// Writes `text` on both screens.
    fn write(&mut self, text: &str) {
        self.screen.write(text);
        self.painted.write(text);
    }

    /// The user presses a key in the input row at `millis`, which sends `byte`; the
    /// follow loop acts on what the row says, as `Follower::row_key` does for Ctrl+O.
    pub(super) fn key(&mut self, millis: i64, byte: u8) -> &mut Live {
        if self.view.row_key(crate::keys::Key::Byte(byte)) == crate::row::Action::Full {
            self.view.toggle_fold();
        }
        self.tick(millis)
    }

    /// Plays the events of `script` from `from` up to `until` (both included).
    pub(super) fn between(
        &mut self,
        script: Vec<(i64, Event)>,
        from: i64,
        until: i64,
    ) -> &mut Live {
        let part = script.into_iter().filter(|(millis, _)| *millis >= from).collect();
        self.script(part, until)
    }

    /// Plays the events of `script` up to `millis`, the turn's start with the model of
    /// the frames.
    pub(super) fn script(&mut self, script: Vec<(i64, Event)>, until: i64) -> &mut Live {
        for (millis, mut event) in script.into_iter().filter(|(millis, _)| *millis <= until) {
            if let Event::TurnStarted { settings, .. } = &mut event {
                *settings = Some(work());
            }
            self.event(millis, event);
        }
        self
    }

    /// The daemon sends `event` at `millis`. A steer of the script is the user's own,
    /// typed in the input row of this view, and a `steering_delivered` that names no
    /// steer names the steers so far.
    fn event(&mut self, millis: i64, mut event: Event) -> &mut Live {
        self.now = millis;
        self.seq += 1;
        if let Event::TurnSteered { text, .. } = &event {
            self.view.steered(Seq::new(self.seq), text.clone());
        }
        turns::read_steers(&mut event, Seq::new(self.seq), &mut self.steers);
        let envelope =
            EventEnvelope { seq: Seq::new(self.seq), conversation_id: None, at: at(millis), event };
        let step = self.view.envelope(&envelope, self.size, true);
        self.write(&step.out);
        self.tick(millis)
    }

    fn draft(&mut self, millis: i64, part: DraftPart) -> &mut Live {
        let draft = Draft { turn_id: turns::turn(), after_seq: Seq::new(self.seq), draft: part };
        self.view.draft(&draft, self.size);
        self.tick(millis)
    }

    /// The model's context holds `percent` of its window of 200,000 tokens.
    fn context(&mut self, millis: i64, percent: u64) -> &mut Live {
        let context = ContextUse { tokens: percent * 2_000, limit: 200_000, window: 200_000 };
        self.draft(millis, DraftPart::Context(context))
    }

    pub(super) fn tick(&mut self, millis: i64) -> &mut Live {
        self.now = millis;
        let frame = self.view.frame(self.size, at(millis));
        self.write(&frame);
        self
    }

    /// `n` rows of the painted screen from the last row that holds `text`, each with its
    /// paint and its newline.
    fn painted_from(&self, text: &str, n: usize) -> String {
        let rows = &self.painted.rows;
        let at = rows.iter().rposition(|row| super::super::bare(row).contains(text));
        let at = at.unwrap_or_else(|| panic!("no row holds {text:?}: {rows:#?}"));
        rows[at..(at + n).min(rows.len())].iter().map(|row| format!("{row}\n")).collect()
    }

    /// The last `n` rows of the screen, as text, with the spinner as one glyph.
    pub(super) fn last(&self, n: usize) -> Vec<String> {
        let rows = self.screen.lines();
        rows[rows.len().saturating_sub(n)..].iter().map(|row| plain(row)).collect()
    }
}

/// The rows of the screen, as text, at the end of `script` played at `cols` columns on
/// a view with the input row, so a steer of the script is the user's own: each row
/// above the cursor, where the shell writes its prompt line.
pub(super) fn played_with_input(script: Vec<(i64, Event)>, cols: u16) -> Vec<String> {
    let mut live = Live::new(cols);
    live.script(script, i64::MAX);
    let mut rows = live.screen.lines();
    let (cursor, _) = live.screen.cursor();
    rows.resize(rows.len().max(cursor), String::new());
    rows
}

/// `row` with no spaces at its end and each frame of the spinner as `•`.
fn plain(row: &str) -> String {
    let spinner = |c: char| ('\u{2800}'..='\u{28ff}').contains(&c);
    row.chars()
        .map(|c| if spinner(c) { '\u{2022}' } else { c })
        .collect::<String>()
        .trim_end()
        .to_owned()
}

/// The rows of the plain frame `name` from row `from` on, as [`plain`] gives them.
fn frame(name: &str, from: usize) -> Vec<String> {
    Frame::plain(name).unwrap().texts()[from..].iter().map(|row| plain(row)).collect()
}

/// The output `tail` of call `n` of the script, so far.
fn output(n: u8, tail: &str) -> Event {
    Event::ToolCallOutputUpdated {
        turn_id: turns::turn(),
        call_id: turns::call(n),
        tail: tail.to_owned(),
        bytes: tail.len() as u64,
    }
}

/// D43: the hint of a shell call that ran for 2 s or more starts with `ctrl+b
/// background`. A row too narrow for every key drops Tab and Enter and keeps `ctrl+o
/// all`. The frames `live-command` and `live-fold` were drawn before that rule and show
/// the hint without Ctrl+B (F6).
fn assert_background_hint(row: &str, cols: u16) {
    let hint = if cols < 80 {
        "ctrl+b background \u{b7} esc interrupt \u{b7} ctrl+o all"
    } else {
        "ctrl+b background \u{b7} enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all"
    };
    assert_eq!(row.trim_end(), format!("\u{203a}   {hint}"));
}

/// `thinking-live`: while the model thinks, the status row at column 2 says `thinking`
/// with no words of the reasoning, and no row of the reasoning stands above it; the
/// hint holds `ctrl+o all`. The live zone keeps its height when the thought starts and
/// when it ends.
#[test]
fn thinking_shows_only_the_status_row() {
    let mut live = Live::new(100);
    live.script(turns::rex(), 0).context(0, 12);
    let height = live.screen.lines().len();
    let part = DraftPart::Reasoning {
        offset: 0,
        delta: "The steer goes through the channel".to_owned(),
        title: Some("Looking at how a steer reaches the loop".to_owned()),
    };
    live.draft(100, part).tick(4_100);
    let expected = frame("thinking-live", 0);
    assert_eq!(live.last(expected.len()), expected);
    assert_eq!(live.screen.lines().len(), height);
    // The end of the thought and the input of the call that follows it.
    live.script(turns::rex().into_iter().skip(1).take(1).collect(), 4_200);
    let input = DraftPart::ToolInput { call: 0, tool: "shell".to_owned(), bytes: 40, tail: None };
    live.draft(4_300, input);
    assert_eq!(live.screen.lines().len(), height);
    assert!(live.screen.lines().iter().all(|row| !row.contains("Looking at")));
}

/// `live-command` (F1, F6): the label of a long command with its time and gauge, the
/// command under it in 4 rows at most, the 4th ending with ` …`, then the tail of the
/// output with `~` for the home directory. The rows of the call cell by cell against
/// LN6-Rules 3: the purpose in italic, the time, the gauge, the command and the tail
/// muted; the spinner compares by its place only.
#[test]
fn a_running_command_shows_its_label_its_command_and_its_tail() {
    let mut live = Live::new(60);
    live.script(turns::rex(), 1_000).context(1_000, 38);
    live.event(1_500, output(1, &format!("{}/.cargo/bin/rex\n", turns::HOME))).tick(4_000);
    let expected = frame("live-command", 0);
    let rows = live.last(expected.len());
    assert_eq!(rows[..rows.len() - 1], expected[..expected.len() - 1]);
    let board = Frame::load("LN6-Rules", 3).unwrap();
    let call = 0..board.row("~/.cargo/bin/rex").unwrap() + 1;
    // NOTE: with no motion the spinner is its still glyph; the board draws one frame.
    let still = efr_render::Glyphs::UNICODE.still;
    let real =
        live.painted_from("find where rex gets started", call.len()).replacen(still, "\u{2839}", 1);
    // NOTE: the board draws the spinner in the text colour and the gauge muted. The
    // view paints them as the status row does (TM-Live 16): the spinner in the accent,
    // the gauge in the colour of its level. No decision of r016 changes that, so these
    // cells compare by their text; the report of the gap round asks the user.
    let head = board.rows[0].text.trim_end();
    let columns = |text: &str| text.chars().count();
    let gauge = columns(&head[..head.find("ctx").unwrap()])..columns(head);
    let status = |row: usize, col: usize| row == 0 && (col == 2 || gauge.contains(&col));
    efr_test_support::design::check_rows_where(&board, call, &real, Depth::TrueColor, status)
        .unwrap_or_else(|problem| panic!("{problem}"));
    assert_background_hint(&rows[rows.len() - 1], 60);
}

/// `live-fold`: the growing fold, a fold of one shown as its call, above the running
/// call, whose output keeps the spaces at its start.
#[test]
fn the_growing_fold_stands_above_the_running_call() {
    let mut live = Live::new(100);
    live.script(turns::long(), 99_100).context(99_100, 38);
    live.event(99_500, output(10, "    Checking efr-daemon v0.0.6 (crates/efr-daemon)\n"));
    live.tick(103_100);
    let expected = frame("live-fold", 1);
    let rows = live.last(expected.len());
    assert_eq!(rows[..rows.len() - 1], expected[..expected.len() - 1]);
    assert_background_hint(&rows[rows.len() - 1], 100);
}

/// `live-edit` (F7, D31): a running edit is its row with the spinner, with no diff.
#[test]
fn a_running_edit_is_its_row_alone() {
    let mut live = Live::new(100);
    live.script(turns::long(), 120_000).tick(120_005);
    let expected = frame("live-edit", 1);
    assert_eq!(live.last(expected.len()), expected);
}

/// `note-live-1`: the second text of the talk turn waits held with `●` while the model
/// writes it, under the note of the first text.
#[test]
fn a_held_text_streams_with_the_mark_above_the_status_row() {
    let mut live = Live::new(100);
    live.script(turns::talk(), 1_800).context(1_800, 9);
    let part = DraftPart::Text { index: 1, offset: 0, delta: turns::TALK_SECOND.to_owned() };
    live.draft(1_900, part).tick(9_900);
    let expected = frame("note-live-1", 1);
    assert_eq!(live.last(expected.len()), expected);
}

/// `note-live-2` (F6): the note of the second text, then the call under it, with no
/// time below 1 s, its command in 3 rows and the tail of its output.
#[test]
fn a_note_stands_above_its_running_call() {
    let mut live = Live::new(100);
    live.script(turns::talk(), 2_000).context(2_000, 38);
    let tail = "Dec 07 09:12:44 hal rex[2210]: listening on /run/user/1000/rex.sock\n\
                Dec 07 18:40:02 hal systemd[1180]: Stopping rex.service - rex daemon...\n";
    live.event(2_100, output(2, tail)).tick(2_200);
    let expected = frame("note-live-2", 1);
    assert_eq!(live.last(expected.len()), expected);
}

/// A short command is its label, `$ cmd`: no command row stands under its running row.
#[test]
fn a_short_command_has_no_command_row() {
    let mut live = Live::new(100);
    let short = Event::ToolCallStarted {
        turn_id: turns::turn(),
        call_id: turns::call(1),
        tool: "shell".to_owned(),
        input: serde_json::json!({ "command": "uptime" }),
        manual_input: false,
        launch: None,
        freeform: false,
    };
    live.script(turns::rex(), 0).event(100, short).tick(500);
    assert_eq!(
        live.last(3),
        [
            "  \u{2022} $ uptime",
            "",
            "\u{203a}   enter steer \u{b7} tab queue \u{b7} esc interrupt \u{b7} ctrl+o all"
        ]
    );
}

/// The first rows of the live zone stand under the blank row under the prompt line, as
/// the rows that the turn writes do (LN6 "Layout", smoke note N1 of r016): the status
/// row while the model thinks before the first row of work, and the rows of work after
/// it, with no blank row between them. So the zone does not move when the turn writes
/// its first block.
#[test]
fn the_first_live_rows_stand_under_the_blank_row_under_the_prompt() {
    let mut live = Live::new(100);
    live.script(turns::rex(), 0).context(0, 12);
    let part = DraftPart::Reasoning {
        offset: 0,
        delta: "The steer goes through the channel".to_owned(),
        title: Some("Looking at how a steer reaches the loop".to_owned()),
    };
    live.draft(100, part).tick(900);
    let rows: Vec<String> = live.screen.lines().iter().map(|row| plain(row)).collect();
    assert_eq!(rows[..2], ["", "  \u{2022} thinking   ctx 12%   work/claude-opus-5-5 high"]);
    for until in [1_000, 1_900, 2_100] {
        let mut live = Live::new(100);
        live.script(turns::rex(), until).tick(until + 50);
        let rows: Vec<String> = live.screen.lines().iter().map(|row| plain(row)).collect();
        assert_eq!(rows[0], "", "{until}: {rows:#?}");
        let blank = rows.iter().skip(1).position(String::is_empty).map_or(rows.len(), |at| at + 1);
        assert!(
            rows[1..blank].iter().all(|row| row.starts_with("  ")),
            "{until}: no blank row between the rows of work: {rows:#?}"
        );
    }
}
