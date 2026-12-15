//! The events of a tool call in the view: its start, its output and its end, and the
//! rows that a call leaves in the scrollback (`call`): one row for each call, the rows
//! under it, and the run of folded calls that follow each other (`fold`). The calls slice of
//! the terminal look owns this file: an `impl TurnView` block next to `view.rs`.

use efr_protocol::{CallId, Event, FileChanges, StoppedCall, looks_secret};

use super::call::{Call, EndFlags, LastLines, Outcome, Refusal};
use super::input;
use super::left::Left;
use super::status::State;
use super::{
    About, Ask, Changed, MOVE_ENDED, Running, Step, TurnView, call, joined, last_line, open_line,
};
use crate::format::Painted;
use crate::format::fold::Verdict;
use crate::format::{self, Block, full, sandbox};
use crate::live::{self, effective_width};
use crate::terminal::Size;

impl TurnView {
    /// The start of a tool call: its row shows in the live zone on a terminal. Elsewhere
    /// its row goes to stderr when it ends.
    pub(super) fn tool_call_started(&mut self, event: &Event) -> Step {
        let Event::ToolCallStarted { call_id, tool, input, manual_input, launch, .. } = event
        else {
            return Step::default();
        };
        self.state(State::Tool(format::one_line(tool)));
        self.kept.calls = self.kept.calls.saturating_add(1);
        self.tools.insert(*call_id, tool.clone());
        if let Some(command) = format::command_of(input) {
            self.commands.insert(*call_id, command.to_owned());
        }
        if let Some(launched) = sandbox::Launched::of(launch.as_ref()) {
            self.contained.insert(*call_id, launched);
        }
        // A call that takes a manual input is followed from its start, so a
        // command that never prints can still offer `Ctrl+\`. A call in the
        // sandbox never does: a manual line may hold a password, and efr types
        // no secret into the sandbox.
        let mut settled = false;
        if *manual_input && !self.contained.contains_key(call_id) {
            let (running, replaced) = self.running(*call_id);
            running.takes_manual = true;
            settled = replaced;
        }
        // The model writes a tool call after the text it belongs to, so the
        // message before it is complete.
        let before = self.finish_message();
        let text = format::call_text(tool, input).shortened(&self.bases());
        let mut call = Call::new(*call_id, text, self.event_at);
        if input.get("background").and_then(serde_json::Value::as_bool) == Some(true) {
            call = call.in_background();
        }
        // NOTE: on a terminal the call's row shows in the live zone while it runs and is
        // written once when it ends. Elsewhere it goes to stderr when it ends, after its
        // question and its answer, if it has one: its row says how it ended, so nothing
        // of it waits (`due_header`).
        call.header_due = false;
        self.call = Some(call);
        Step { settled, ..self.commit(before) }
    }

    /// The end of a tool call: its block is written once with its outcome, its tail, its
    /// notes and what it changed.
    pub(super) fn tool_call_completed(&mut self, event: &Event, size: Size, can_ask: bool) -> Step {
        let Event::ToolCallCompleted {
            call_id,
            output,
            truncated,
            is_error,
            exit_code,
            sandbox: summary,
            refusal,
            changes,
            diff,
            left_running,
            attachments,
            refusal_kind,
            quiet,
            interrupted,
            ..
        } = event
        else {
            return Step::default();
        };
        self.state(State::Model);
        let lines = match &self.running {
            Some(running) if running.call_id == *call_id && !running.lines.is_empty() => {
                call::settled_lines(&running.lines, output, *truncated)
            }
            _ => call::output_lines(output, *truncated),
        };
        let mut settled = self.call_ended(*call_id);
        // NOTE: the move question about the call asks nothing any more; its keys
        // go back.
        let ended_question = match self.jobs.moving.take_if(|moving| moving == call_id) {
            Some(_) => {
                settled = true;
                self.answer_line(About::Move, false, MOVE_ENDED, size)
            }
            None => Step::default(),
        };
        let moved = self.jobs.moved.remove(call_id);
        let tool = self.tools.get(call_id).map_or("the tool", String::as_str);
        let launched = self.contained.remove(call_id);
        let contained =
            launched.is_some() || summary.as_ref().is_some_and(|summary| summary.confined);
        let setup = summary.as_ref().and_then(|summary| summary.setup_error.as_deref());
        let denied = self.refused.contains(call_id);
        // The end of the turn says once where the sandbox can write, when a call
        // ran in it.
        let ran = contained && !denied && refusal.is_none() && setup.is_none();
        self.traced |= ran;
        let launched = launched.unwrap_or_default();
        let proxied = summary.as_ref().is_some_and(|summary| summary.proxied);
        // NOTE: the trace of the turn names the network view of any call; the row of a
        // call with a view names all its views, for a call that ran (`Call::full`, D6).
        let trace = sandbox::call_trace(self.in_project, launched, proxied);
        if ran {
            self.traced_net_view |= launched.views.net;
            // NOTE: the whole network wins over the proxy, which wins over none: the
            // trace names the most that a call of the turn had.
            let network = sandbox::TraceNetwork::of(launched, proxied);
            self.traced_network = self.traced_network.max(network);
        }
        // NOTE: the call answered, but its command goes on in the hidden shell,
        // and its `shell_command_detached` may come later. Until it does, the
        // keys of a call outside the sandbox that asked for input here, or that
        // may ask for a password, are held: they may be a password.
        if *left_running && !self.left.as_ref().is_some_and(|left| left.call_id == *call_id) {
            let command = self.commands.get(call_id).map_or("", String::as_str);
            let mut left = Left::new(*call_id, command, contained, None);
            left.can_ask = can_ask;
            left.holding = !contained && (settled || self.flagged.contains(call_id));
            self.left = Some(Box::new(left));
        }
        // The job that the call started, first: it runs on after the call.
        let options = self.options_of(Block::Row, size);
        let mut notes: Vec<Vec<Painted>> =
            self.jobs.lines.remove(call_id).into_iter().map(|(_, line)| call::note(line)).collect();
        if let Some(summary) = summary {
            notes.extend(call::blocked_rows(&summary.blocked, summary.blocked_more, &options));
            let lines = sandbox::bus_refused_lines(&summary.bus_refused, summary.bus_refused_more)
                .into_iter()
                .chain(sandbox::background_stopped(&summary.background_stopped))
                .chain(sandbox::survivors(&summary.survivors));
            notes.extend(lines.map(call::note));
        }
        let lined = self.kept.lined.remove(call_id);
        // NOTE: a call that the reviewer or the floor refused is one row that says so,
        // with what it asked for in place of efrd's reason (the spec row "efr rows").
        let words = self.kept.refusals.remove(call_id);
        // NOTE: the parts of efrd's text do not fit the words that take its place.
        let kind = refusal_kind.as_deref().filter(|_| words.is_none());
        let refusal = &words.or_else(|| refusal.clone());
        let verdict = self.kept.proof.verdict(event, !notes.is_empty());
        let step = match self.call.take().filter(|call| call.call_id == *call_id) {
            // NOTE: the `!` row named the line, and the floor's text that a refusal of
            // the floor holds: a refusal is one row (TM-Calls 24, 25, 26).
            Some(_) if denied && lined && notes.is_empty() => Step::default(),
            Some(call) if denied && refusal.is_none() => self.denied_block(&call, &notes, size),
            Some(mut call) => {
                call.read(attachments);
                call.changed(changes.as_ref());
                call.traced(trace);
                let refusal = refusal.as_deref().map(|text| Refusal { text, kind });
                let end = EndFlags {
                    exit_code: *exit_code,
                    left_running: *left_running,
                    is_error: *is_error,
                    quiet: *quiet,
                    interrupted: *interrupted,
                };
                let outcome = Outcome::of_end(refusal, setup, moved.as_ref(), end);
                let changed = Changed { changes: changes.as_ref(), diff: diff.as_deref() };
                let ended = Ended { outcome, verdict };
                self.call_block(&call, ended, &lines, &notes, changed, size)
            }
            None => {
                // The start of the call was not seen: its end is a note. A
                // refused call never ran, in the sandbox or out of it.
                let line = match refusal {
                    Some(reason) => Some(format::refused(tool, reason)),
                    None => format::tool_result(tool, *is_error, *exit_code)
                        .filter(|_| !denied && setup.is_none() && !*left_running),
                };
                let no = self.options.glyphs().failed;
                let mut all: Vec<String> =
                    line.into_iter().map(|line| format!("{no} {line}")).collect();
                if *left_running && refusal.is_none() {
                    all.push(format!("{}: {}", format::one_line(tool), call::LEFT_RUNNING));
                }
                all.extend(sandbox::setup_failed(setup));
                all.extend(changes.as_ref().and_then(|changes| changes_note(changes, &options)));
                all.extend(notes.iter().map(|pieces| format::changes::plain(pieces)));
                self.notes(&all, size)
            }
        };
        // NOTE: the rows of the job that the call started and that came before its end.
        let held = self.jobs.held.remove(call_id).unwrap_or_default();
        let step = held.iter().fold(step, |step, rows| joined(step, self.job_rows(rows)));
        // The live tail goes either way.
        let err = format!("{}{}", ended_question.err, step.err);
        Step { settled, err, ..step }
    }

    /// The rows of the call that an interrupt stopped, whose end waited (`stopped`), at
    /// the time of that end: with what it changed from `facts` (`stopped_call` of
    /// `turn_interrupted`), so its row says `interrupted · deleted 212 files`
    /// (LN8-Refusals 3). Nothing when no end waits.
    pub(super) fn stopped_row(
        &mut self,
        facts: Option<&StoppedCall>,
        size: Size,
        can_ask: bool,
    ) -> Step {
        let Some(held) = self.stopped.take() else { return Step::default() };
        let (mut end, at) = *held;
        call::stopped_changes(&mut end, facts);
        let now = std::mem::replace(&mut self.event_at, at);
        let step = self.tool_call_completed(&end, size, can_ask);
        self.event_at = now;
        step
    }

    /// The rows of call `call`, which ended as `ended` says at the time of the event
    /// being taken, written once: its row (with what a shell call changed), then the
    /// last lines of its output for a failed call (`lines`, which the full form shows
    /// with the count of the lines before them), the diff of the first edit of a file
    /// in the turn, then `notes`. A call that `format::fold::Proof` lets join goes into the run of
    /// folded calls instead (`fold`). When stdout is not a terminal, the rows go to
    /// stderr.
    pub(super) fn call_block(
        &mut self,
        call: &Call,
        ended: Ended<'_>,
        lines: &LastLines,
        notes: &[Vec<Painted>],
        changed: Changed<'_>,
        size: Size,
    ) -> Step {
        let Ended { outcome, verdict } = ended;
        let options = self.options_of(Block::Row, size);
        if let Verdict::Joins(kind) = verdict {
            let item = call.fold_item(self.event_at, outcome, kind, &options);
            let full = call.full(self.event_at, outcome, None, lines, &options);
            let spacing = &mut self.spacing;
            self.kept.fold.push(item, full, || spacing.before(Block::Row));
            self.dirty = true;
            return Step::default();
        }
        // NOTE: the changes row at the end of the turn names the files in the order of
        // the calls, and a shell call that changed one adds the hint of `efr undo`.
        if let Some(changes) = changed.changes {
            self.ending.changed.add(changes, call.shell());
        }
        let diff = changed.diff.filter(|diff| !diff.trim().is_empty());
        let edit = call.edit(changed.changes, changed.diff);
        let mut block = if self.look.full {
            // NOTE: `render.calls = "full"`: the call in the full form, with its whole
            // command and its last lines, whatever its end (T10).
            let full = call.full(self.event_at, outcome, edit.as_ref(), lines, &options);
            let home = self.home.as_deref();
            let written = full::full_call(&full, home, self.kept.links.as_deref(), &options);
            self.kept.files.extend(written.files);
            written.rows
        } else {
            let mut block = call.row(self.event_at, outcome, edit.as_ref(), &options);
            if outcome.failed() {
                block.push_str(&call::failed_tail(&lines.lines, self.home.as_deref(), &options));
            } else if outcome.keeps_tail() {
                block.push_str(&call::tail(&lines.lines, self.home.as_deref(), &options));
            }
            block
        };
        let deleted = edit.as_ref().is_some_and(|edit| edit.deleted()) && outcome == Outcome::Ran;
        if deleted {
            block.push_str(&call::deleted(&options));
        } else if let Some(diff) = diff {
            // NOTE: a patch's diff names each of its files; the row of an `edit` call
            // names its one file, as a write's does, and gives the diff its syntax.
            let patch =
                self.tools.get(&call.call_id).is_some_and(|tool| tool == format::patch::TOOL);
            let path = if patch { None } else { call.subject() };
            // NOTE: in the full form every edit of a file shows its whole diff.
            let edited = (!self.look.full).then_some(&mut self.kept.edited);
            block.push_str(&call::diff(diff, path, edited, changed.changes, &options));
        }
        block.push_str(&call::notes(notes, &options));
        self.placed(Block::Row, &block)
    }

    /// The row of call `call`, whose approval was denied or expired, with `notes` under
    /// it: `· $ cargo update  did not run`, muted. It never ran. On a terminal its card
    /// gave its place to the answer line, so this row follows that line and the
    /// scrollback keeps what did not run. When stdout is not a terminal, the row goes to
    /// stderr after the answer line, as on a terminal.
    pub(super) fn denied_block(&mut self, call: &Call, notes: &[Vec<Painted>], size: Size) -> Step {
        let options = self.options_of(Block::Row, size);
        let mut block = call.row(self.event_at, Outcome::Denied, None, &options);
        block.push_str(&call::notes(notes, &options));
        self.placed(Block::Row, &block)
    }

    /// Writes the run of folded calls, when it holds any, ahead of what is written next:
    /// its place in the spacing is taken already.
    pub(super) fn flush_fold(&mut self) {
        if self.kept.fold.is_empty() {
            return;
        }
        let options = self.options_of(Block::Row, self.size);
        let written = self.kept.fold.take(&options);
        let written = self.laned(Block::Row, &written);
        self.pending.push_str(&written);
        self.dirty = true;
    }

    /// Ctrl+O (the user decision of 2026-12-08 after the Lanes build): opens or closes
    /// the calls of the newest run of folded calls in full in the live zone, under a
    /// muted head row, `ctrl+o · the 2 checks in full`. Nothing of it goes to the
    /// scrollback, and the run goes on as it was. Nothing happens before the first run
    /// of the turn, in the full form (`render.calls = "full"`), after the end of the
    /// turn, or when stdout is not a terminal.
    pub(crate) fn toggle_fold(&mut self) {
        if !self.terminal() || self.look.full || self.ended {
            return;
        }
        if self.kept.fold.toggle() {
            self.dirty = true;
        }
    }

    /// The key of Ctrl+O in the hint of the input row: `ctrl+o all`, or `ctrl+o less`
    /// while the view is open; none in the full form, where nothing folds.
    pub(super) fn fold_hint(&self) -> Option<&'static str> {
        let open = self.kept.fold.is_open();
        (!self.look.full).then_some(if open { input::FOLD_OPEN_HINT } else { input::FOLD_HINT })
    }

    /// Makes the rows of the open view of Ctrl+O at `size` when the calls or the width
    /// changed since they were made, so a frame that changes neither builds nothing.
    pub(super) fn fit_fold_view(&mut self, size: Size) {
        let width = effective_width(size);
        if !self.kept.fold.is_open() || self.kept.fold.made(width) {
            return;
        }
        let options = self.options_of(Block::Row, size);
        let rows = full::fold_block(self.kept.fold.calls(), self.home.as_deref(), &options);
        let rows = self.laned(Block::Row, &rows);
        self.kept.fold.keep_rows(width, rows, self.options.width_method());
    }

    /// The open view of Ctrl+O as it shows in the live zone of `size` when the other
    /// rows of the zone take `others` rows: the row that counts the rows that do not
    /// show, if any, and the rows that show. The zone is one row smaller than the
    /// screen (`live::max_rows`), and the rows that it needs anyway keep their place.
    /// The view takes the rest, but at most half of the screen rows: a window that
    /// gets smaller pushes the top rows of the zone into the scrollback, where no
    /// cursor move reaches them (`live`), so the zone leaves rows of the scrollback
    /// above it to go first. A view that does not fit shows its last rows under one row
    /// that counts the rows above them (`full::more_rows`); with no room it shows
    /// nothing.
    pub(super) fn fold_view_fit(&self, others: usize, size: Size) -> (Option<String>, &str) {
        let room = live::max_rows(size)
            .map_or(usize::MAX, |max| max.saturating_sub(others).min(usize::from(size.rows) / 2));
        let Some((rows, hidden)) = self.kept.fold.shown(effective_width(size), room) else {
            return (None, "");
        };
        let more = (hidden > 0).then(|| {
            let options = self.options_of(Block::Row, size);
            self.laned(Block::Row, &full::more_rows(hidden, &options))
        });
        (more, rows)
    }

    /// The commands that the full form put behind a link since the last call, each with
    /// its call: the follow loop writes each into its file (D15).
    pub(crate) fn take_call_files(&mut self) -> Vec<(CallId, String)> {
        std::mem::take(&mut self.kept.files)
    }

    /// The same view, whose full form links a long command to its file in `dir`
    /// (D15); `None` when no file link goes out, such as over SSH.
    pub(crate) fn with_call_files(mut self, dir: Option<std::path::PathBuf>) -> TurnView {
        self.kept.links = dir;
        self
    }

    /// The output of call `call_id` grew and now ends in `tail`. With the input row,
    /// an open last line that looks like a password prompt holds the keys until the
    /// daemon reports the wait ([`Running::held`]), and a new last line lets them go.
    /// A line that ends with a line break is not a prompt: the daemon too tests only
    /// the line that the cursor is on.
    pub(super) fn output(&mut self, call_id: CallId, tail: &str) -> Step {
        let free = self.input.is_some() && !self.question_pending();
        let retained = self.retained == Some(call_id);
        let (running, settled) = self.running(call_id);
        running.tail = last_line(tail);
        running.lines = call::last_lines(tail);
        running.stirred();
        let quiet = running.asking.is_none() && !running.guarding && !retained;
        let hold = free && quiet && looks_secret(open_line(tail));
        // NOTE: the question of the background key reads the keys; whether the call
        // holds them is settled when it is answered ([`keys_back`](Self::keys_back)).
        if self.jobs.moving.is_some() {
            return self.commit(String::new());
        }
        let mut step = Step { settled, ..self.commit(String::new()) };
        let Some(running) = self.running.as_mut() else {
            return step;
        };
        if hold && !running.held {
            running.held = true;
            step.ask = Some(Ask::Retain(call_id));
        } else if !hold && running.held {
            running.held = false;
            step.settled = true;
        }
        step
    }

    /// Call `call_id` completed: its tail, any question for it and the keys kept for it
    /// go. True when keys were read for it.
    pub(super) fn call_ended(&mut self, call_id: CallId) -> bool {
        let retained = self.retained == Some(call_id);
        if retained {
            self.retained = None;
        }
        self.interactive.remove(&call_id);
        let asked = match self.running.take() {
            Some(running) if running.call_id == call_id => running.reads_keys(),
            other => {
                self.running = other;
                false
            }
        };
        asked || retained
    }

    /// The running call, made `call_id` when it was another one or none; true when
    /// another one was asking for input, which therefore stops.
    pub(super) fn running(&mut self, call_id: CallId) -> (&mut Running, bool) {
        let mut replaced = false;
        if let Some(running) = &self.running
            && running.call_id != call_id
        {
            replaced = running.reads_keys();
            self.running = None;
        }
        (self.running.get_or_insert_with(|| Running::new(call_id)), replaced)
    }
}

/// How a call ended: its outcome, and whether it joins the run of folded calls.
#[derive(Debug, Clone, Copy)]
pub(super) struct Ended<'a> {
    pub(super) outcome: Outcome<'a>,
    pub(super) verdict: Verdict,
}

/// What a call changed as one plain note, for a call whose row is not shown; `None`
/// when it changed none.
fn changes_note(changes: &FileChanges, options: &efr_render::RenderOptions) -> Option<String> {
    let row = format::changes::plain(&format::changes::call_fact(changes, options));
    (!row.is_empty()).then_some(row)
}
