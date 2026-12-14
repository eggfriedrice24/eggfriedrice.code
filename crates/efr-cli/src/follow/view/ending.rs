//! The frame of a turn in the view (`DECISIONS.md` "The frame of a turn", TM-Endings,
//! TM-Scope 19): the event lines at its start, the notices inside it, and the lines of
//! its end. The turn slice of the terminal look owns this file: an `impl TurnView` block
//! next to `view.rs`.
//!
//! A reply has no first line. A line comes only when something changed: `↪` when the
//! terminal's conversation changed (from the `prompt.send` result, [`TurnView::event_row`]),
//! then `⇄` when the turn runs on another model, provider or account
//! (`model_switched`). The `⇄` line waits in the live zone until the next block: when a
//! compaction of the turn comes first, the line carries its counts and the compaction
//! has no notice of its own (spec 3.4). The chip row of a prompt with attachments
//! (`format::attach`) comes after both, and waits with the `⇄` line (TM-Attach 2h).
//!
//! The end: one blank line, then the stop reason, the changes line or the line of
//! `efr undo`, the lines of the files at home, and the outcome line, with no blank line
//! between them. Under a failure, 2 columns in, the reason and its fix; under an
//! interrupt, what goes again.

use efr_protocol::{
    Attachment, AttachmentId, EffectiveSettings, Event, FileChanges, JobId, Mode, Scope,
    SwitchedModel, TurnId, TurnUndoInfo,
};
use efr_render::RenderOptions;
use jiff::Timestamp;
use jiff::tz::TimeZone;

use super::input::{Input, user_message};
use super::{Running, Step, TurnEnd, TurnView, WITHDRAWN};
use crate::error::turn_failure;
use crate::format::Pieces;
use crate::format::changes::{HomeChange, TurnFiles};
use crate::format::context::{self as gauge};
use crate::format::ending::{self as end_lines, UNDER};
use crate::format::route;
use crate::format::{self, Block, Tone, accounts, attach, sandbox};
use crate::progress;
use crate::terminal::Size;

impl TurnView {
    /// The start of the turn: the status row starts, a queued prompt shows as the
    /// user's message, a call or a question of the turn ahead is over, and the fallback
    /// note shows. Full mode has no line here: `,mode full` said it once, and the
    /// status row keeps `full` (`DECISIONS.md`).
    pub(super) fn turn_started(&mut self, event: &Event, size: Size) -> Step {
        let Event::TurnStarted { scope, settings, cwd, unread_attachments, .. } = event else {
            return Step::default();
        };
        self.queued = false;
        self.kept.cwd = Some(cwd.clone());
        self.kept.web = super::web::Web::default();
        self.kept.fold.forget();
        self.started_at = self.event_at;
        let full = settings.as_ref().is_some_and(|settings| settings.mode == Mode::Full);
        self.ending.full_exits.clear();
        self.ending.switch = None;
        self.ending.chips = None;
        self.ending.carried = settings.as_ref().and_then(crate::mode_file::carried);
        if settings.is_some() {
            self.ending.settings.clone_from(settings);
        }
        if let Some(status) = &mut self.status {
            status.turn_started();
            // The corner of the prompt says `full` already.
            status.set_full(full && !self.corner);
            // NOTE: the model of a turn that waited behind another one shows from its
            // start (the live slice).
            if let Some(settings) = settings {
                status.set_model(Some(super::status::Model::of(settings)));
            }
        }
        // A prompt that this view queued is the user's message of its turn.
        if let Some(prompt) = self.input.as_mut().and_then(|input| input.prompt.take()) {
            let mut committed = self.spacing.before(Block::Prompt).to_owned();
            committed.push_str(&user_message(&prompt, &self.options_at(size)));
            self.stage(&committed);
            self.spacing = format::Spacing::under_prompt();
        }
        self.in_project = matches!(scope, Scope::Project(_));
        // A call or a question of the turn ahead that is still shown or kept is
        // over now.
        self.call = None;
        self.commit_question();
        self.question = None;
        let retained = self.retained.take().is_some();
        let surface = self.surface.take().is_some();
        let mut step = match self.running.take() {
            Some(running) => Step {
                settled: running.reads_keys() || retained || surface,
                ..self.commit(String::new())
            },
            None => Step { settled: retained || surface, ..Step::default() },
        };
        let fallback = settings.as_ref().and_then(|settings| {
            let fallback = settings.fallback.as_ref()?;
            let options = self.options_of(Block::Row, size);
            Some(sandbox::fallback_note(fallback, settings.mode, &options))
        });
        if let Some(note) = fallback {
            let noted = self.row(&[(note, Tone::Dim)], size);
            step.out.push_str(&noted.out);
            step.err.push_str(&noted.err);
        }
        let turn = self.turn;
        let Some(at) = self.ending.prompts.iter().position(|(of, _)| *of == turn) else {
            return step;
        };
        let (_, attachments) = self.ending.prompts.swap_remove(at);
        let unread = unread_attachments.clone();
        // NOTE: on a terminal the chip row waits in the live zone for the `⇄` line of
        // the same batch, which stands before it (TM-Attach 2h); the next block writes
        // both. stderr has no live zone, so there the row goes at once.
        if self.terminal() {
            let separator = self.spacing.before(Block::Row);
            self.ending.chips = Some(Chips { attachments, unread, separator });
            self.dirty = true;
        } else {
            let chips = Chips { attachments, unread, separator: "" };
            let links = self.ending.file_links;
            let rows = self.rendered_as(Block::Row, |options| chips.rows(links, options), size);
            step.err.push_str(&rows.err);
        }
        step
    }

    /// The settings that the `prompt.send` result names for the followed turn, before
    /// its `turn_started` comes: the status row can name the model from its first
    /// frame (TM-Sequence 1).
    pub(crate) fn with_settings(mut self, settings: Option<EffectiveSettings>) -> TurnView {
        self.ending.settings = settings;
        self
    }

    /// The mode that the newest turn that started took from the conversation's pick,
    /// which the terminal takes too (`mode_file.rs`); `None` when it took none.
    pub(crate) fn carried_mode(&self) -> Option<Mode> {
        self.ending.carried
    }

    /// The same view, which says the reset of a limit in the time zone `zone`.
    pub(crate) fn with_zone(mut self, zone: TimeZone) -> TurnView {
        self.ending.zone = Some(zone);
        self
    }

    /// True when `event` ends the followed turn because its account is out, and the
    /// view does not know the providers yet. The follow loop then asks efrd for them
    /// ([`TurnView::set_providers`]), so a command of the offer names each account as
    /// `,model` takes it.
    pub(crate) fn wants_providers(&self, event: &Event) -> bool {
        self.ending.providers.is_none()
            && matches!(event, Event::TurnFailed { turn_id, account_out: Some(_), .. } if *turn_id == self.turn)
    }

    /// The providers that `models.list` names (`accounts::listed_providers`); empty when
    /// efrd did not tell them.
    pub(crate) fn set_providers(&mut self, providers: Vec<String>) {
        self.ending.providers = Some(providers);
    }

    /// The settings of the followed turn: from its `turn_started`, else from the
    /// `prompt.send` result.
    // NOTE: the live slice of the terminal look names the model in the status row.
    #[cfg_attr(not(test), expect(dead_code, reason = "the status row names the model"))]
    pub(super) fn turn_settings(&self) -> Option<&EffectiveSettings> {
        self.ending.settings.as_ref()
    }

    /// An event line of efr's own, such as the `↪` line of a change of conversation or
    /// the repo hint: one row, wrapped at the screen's width.
    pub(crate) fn event_row(&mut self, pieces: &[(String, Tone)], size: Size) -> Step {
        self.row(pieces, size)
    }

    /// The `↪` line of a change of conversation: one row in the lane. On a terminal a
    /// line wider than the window is cut after its last whole word that fits (D22,
    /// D23), so no part of it wraps to column 0.
    pub(crate) fn route_row(&mut self, pieces: &[(String, Tone)], size: Size) -> Step {
        let pieces = pieces.to_vec();
        self.rendered_as(
            Block::Row,
            |options| end_lines::rows(&fitted(&pieces, options), 0, options),
            size,
        )
    }

    /// One row of the design (`Block::Row`): on a terminal to the scrollback, otherwise
    /// to stderr.
    fn row(&mut self, pieces: &[(String, Tone)], size: Size) -> Step {
        let pieces = pieces.to_vec();
        self.rendered_as(Block::Row, |options| end_lines::rows(&pieces, 0, options), size)
    }

    /// Text that `render` makes at the screen's width, as a block of `kind`: on a
    /// terminal to the scrollback, otherwise to stderr.
    fn rendered_as(
        &mut self,
        kind: Block,
        render: impl FnOnce(&RenderOptions) -> String,
        size: Size,
    ) -> Step {
        let options = self.options_of(kind, size);
        let text = render(&options);
        self.placed(kind, &text)
    }

    /// The turn runs on another model, provider or account than the turn before
    /// (`model_switched`, TM-Endings 5 to 7): the `⇄` line. On a terminal it waits in the
    /// live zone until the next block, so a compaction that comes first stands on it.
    pub(super) fn model_switched(&mut self, event: &Event, size: Size) -> Step {
        let Event::ModelSwitched { from, to, .. } = event else {
            return Step::default();
        };
        let mut to = to.clone();
        // NOTE: a daemon before the effort of a switch: the effort of the turn's own
        // settings, from its `turn_started` in the same batch.
        if to.effort.is_none() {
            to.effort = self.ending.settings.as_ref().and_then(|settings| {
                settings.effort.clone().or_else(|| settings.default_effort.clone())
            });
        }
        // NOTE: the status row names the model that the turn runs on now. The same model
        // on another account runs on two accounts, as the `⇄` line says.
        let many = (from.model == to.model && from.provider != to.provider)
            || self
                .ending
                .settings
                .as_ref()
                .is_some_and(|settings| settings.many_accounts && settings.model == to.model);
        let model = super::status::Model::switched_to(&to, many);
        if let Some(status) = &mut self.status {
            status.set_model(Some(model.clone()));
        }
        self.kept.model = Some(model);
        if !self.terminal() {
            let line = route::model_line(from, &to, None, self.options.glyphs());
            return self.row(&line, size);
        }
        // NOTE: the line takes its place now, after the `↪` line, so what comes after it
        // has its blank line as after a row. A chip row that waits took the place of the
        // first row already; the line stands before it and takes that place.
        let mut separator = self.spacing.before(Block::Row);
        if let Some(chips) = &mut self.ending.chips {
            std::mem::swap(&mut separator, &mut chips.separator);
        }
        self.ending.switch = Some(Box::new(Switch { from: from.clone(), to, separator }));
        self.dirty = true;
        Step::default()
    }

    /// The rows of the turn's start that wait in the live zone, the `⇄` line and then
    /// the chip row, each with its blank line; empty when none waits.
    /// The rows are work: they stand in the lane, in the options of the lane.
    pub(super) fn start_live(&self, options: &RenderOptions) -> String {
        let lane = format::lane_options(options);
        let mut live = match &self.ending.switch {
            Some(switch) => switch.render(None, &lane),
            None => String::new(),
        };
        if let Some(chips) = &self.ending.chips {
            live.push_str(chips.separator);
            live.push_str(&chips.rows(self.ending.file_links, &lane));
        }
        self.laned(Block::Row, &live)
    }

    /// Commits the rows of the turn's start that wait, before any other block: they go
    /// to the text that the next frame writes.
    pub(super) fn release_start(&mut self) {
        if self.ending.switch.is_none() && self.ending.chips.is_none() {
            return;
        }
        let options = self.options_of(Block::Row, self.size);
        let mut rows = String::new();
        if let Some(switch) = self.ending.switch.take() {
            rows.push_str(&switch.render(None, &options));
        }
        rows.push_str(&self.take_chips(&options));
        let rows = self.laned(Block::Row, &rows);
        self.pending.push_str(&rows);
        self.dirty = true;
    }

    /// The chip row that waits, with its blank line, out of the live zone; empty when
    /// none waits.
    fn take_chips(&mut self, options: &RenderOptions) -> String {
        let Some(chips) = self.ending.chips.take() else {
            return String::new();
        };
        let mut rows = chips.separator.to_owned();
        rows.push_str(&chips.rows(self.ending.file_links, options));
        rows
    }

    /// The same view, whose chip rows link each name to the copy of its file when
    /// `on`: `efr` runs where efrd does, not over SSH (TM-Attach 2g).
    pub(crate) fn with_file_links(mut self, on: bool) -> TurnView {
        self.ending.file_links = on;
        self
    }

    /// Keeps the attachments of `event`: those of the prompt of the followed turn or of
    /// one that this view queued, for the chip row at the start of its turn, and the
    /// names of those of a call of the followed turn, for the row of those that efrd
    /// stops to send.
    pub(super) fn keep_attachments(&mut self, event: &Event) {
        match event {
            Event::PromptQueued { turn_id, attachments, .. }
                if !attachments.is_empty()
                    && (*turn_id == self.turn
                        || self
                            .input
                            .as_ref()
                            .is_some_and(|input| input.queued_turns().contains(turn_id))) =>
            {
                self.ending.known.add(attachments);
                self.ending.prompts.push((*turn_id, attachments.clone()));
            }
            Event::ToolCallCompleted { turn_id, attachments, .. } if *turn_id == self.turn => {
                self.ending.known.add(attachments);
            }
            _ => {}
        }
    }

    /// efrd stops to send attachments of the followed turn as content
    /// (`attachments_withheld`): one row with their names and why (TM-Attach 9).
    pub(super) fn withheld(&mut self, event: &Event, size: Size) -> Step {
        let Event::AttachmentsWithheld { attachments, reason, .. } = event else {
            return Step::default();
        };
        let row = self.ending.known.withheld(attachments, *reason);
        self.row(&row, size)
    }

    /// The end of a completed turn: why the model stopped, the files it changed and the
    /// outcome line.
    pub(super) fn turn_completed(&mut self, event: &Event, size: Size) -> Step {
        let Event::TurnCompleted { usage, changes, context, stop, undo, .. } = event else {
            return Step::default();
        };
        let glyphs = self.options.glyphs();
        // NOTE: why the model stopped shows also without the outcome line: a turn with
        // no answer must not end in silence. The files that the turn changed stand
        // after it, also without the outcome line ([`Self::end_lines`]).
        let before: Vec<Pieces> =
            stop.iter().map(|stop| end_lines::stop_line(stop, glyphs)).collect();
        self.ended_with(true, changes.as_ref(), undo.as_ref());
        // NOTE: the tokens are `efr history --verbose`'s; the done row has the time and
        // the context.
        let outcome = self.summary().then(|| {
            end_lines::done_line(self.took(), usage.as_ref(), context.as_ref(), false, glyphs)
        });
        self.end(TurnEnd::Completed, before, outcome, Vec::new(), size)
    }

    /// The end of a failed turn (TM-Endings 21, 22): `✗ failed` with its time, then the
    /// reason and what fixes it. The command then ends with no message of its own. A turn
    /// whose account is out names the other accounts that serve its model and the
    /// command of each (TM-Accounts 1 to 5, TM-Endings 25, 26); efr never switches by
    /// itself.
    pub(super) fn turn_failed(&mut self, event: &Event, size: Size) -> Step {
        let Event::TurnFailed { error, changes, undo, account_out, .. } = event else {
            return Step::default();
        };
        self.ended_with(false, changes.as_ref(), undo.as_ref());
        let took = self.took().filter(|_| self.summary());
        let outcome = end_lines::failed_line(took, self.options.glyphs());
        if let Some(out) = account_out {
            let zone = self.ending.zone.clone().unwrap_or(TimeZone::UTC);
            // NOTE: each event of the turn has its time (`View::envelope`). Time is
            // injected, so with none the reset names its full date, which reads right at
            // any time.
            let now = self.event_at.unwrap_or(Timestamp::UNIX_EPOCH);
            let mut under = vec![vec![(accounts::stop_reason(out, now, &zone), Tone::Text)]];
            let providers = self.ending.providers.as_deref().unwrap_or_default();
            under.extend(accounts::offer_rows(out, providers, now, &zone));
            return self.end(
                TurnEnd::Failed(error.clone()),
                Vec::new(),
                Some(outcome),
                under,
                size,
            );
        }
        // NOTE: a login fix names the login of the provider that ran the turn.
        let provider = self
            .ending
            .settings
            .as_ref()
            .and_then(|settings| settings.provider.clone())
            .unwrap_or_else(|| efr_config::DEFAULT_PROVIDER.to_owned());
        let (reason, fix) = turn_failure(error, &provider);
        let under = end_lines::failure_rows(&reason, fix.as_ref());
        self.end(TurnEnd::Failed(error.clone()), Vec::new(), Some(outcome), under, size)
    }

    /// The end of an interrupted turn (TM-Endings 20): `■ interrupted` with its time
    /// and its gauge.
    pub(super) fn turn_interrupted(&mut self, event: &Event, size: Size) -> Step {
        let Event::TurnInterrupted { context, changes, undo, .. } = event else {
            return Step::default();
        };
        self.ended_with(false, changes.as_ref(), undo.as_ref());
        let glyphs = self.options.glyphs();
        let line = if self.summary() {
            end_lines::interrupted_line(self.took(), context.as_ref(), glyphs)
        } else {
            end_lines::interrupted_line(None, None, glyphs)
        };
        self.end(TurnEnd::Interrupted, Vec::new(), Some(line), Vec::new(), size)
    }

    /// The end of a turn that never ran because the daemon restarted.
    pub(super) fn turn_cancelled(&mut self, size: Size) -> Step {
        self.end(TurnEnd::Cancelled, Vec::new(), None, Vec::new(), size)
    }

    /// The end of the followed prompt, taken back before it ran.
    pub(super) fn withdrawn_end(&mut self, size: Size) -> Step {
        let line = vec![(WITHDRAWN.to_owned(), Tone::Dim)];
        self.end(TurnEnd::Withdrawn, vec![line], None, Vec::new(), size)
    }

    /// A compaction of the conversation: the gauge goes down and one muted line says what
    /// it kept (TM-Endings 10). A `⇄` line that waits takes the counts instead
    /// (TM-Endings 5): `· context compacted 86k → 6k`.
    pub(super) fn compacted(&mut self, event: &Event, size: Size) -> Step {
        let Event::ConversationCompacted(compaction) = event else {
            return Step::default();
        };
        self.context(gauge::after(compaction));
        let before = self.finish_message();
        if let Some(switch) = self.ending.switch.take() {
            let counts = Some((compaction.tokens_before, compaction.tokens_after));
            let options = self.options_of(Block::Row, size);
            let mut rows = switch.render(counts, &options);
            rows.push_str(&self.take_chips(&options));
            let mut committed = before;
            committed.push_str(&self.laned(Block::Row, &rows));
            self.stage(&committed);
            return Step::default();
        }
        let rows = |options: &RenderOptions| gauge::compacted_rows(compaction, options);
        self.rendered_after(before, rows, size)
    }

    /// The end of the turn as `end`: the lines `before` the outcome line (the stop
    /// reason, the changes line), the lines of what undo can take back and of the files
    /// at home, the `outcome` line, and the rows `under` it, 2 columns in.
    pub(super) fn end(
        &mut self,
        end: TurnEnd,
        before: Vec<Pieces>,
        mut outcome: Option<Pieces>,
        mut under: Vec<Pieces>,
        size: Size,
    ) -> Step {
        self.release_start();
        // NOTE: the count of the searches goes last on the cost of the outcome line, and
        // the note of the stored copy under all of it (TM-Web 13).
        let web_note = self.web_end(outcome.as_mut());
        let input = self.running.as_ref().is_some_and(Running::reads_keys);
        let settled = self.asking.take().is_some()
            || self.surface.take().is_some()
            || self.user_question.take().is_some_and(|asked| asked.keys)
            || input
            || self.retained.is_some()
            || self.left_reads_keys();
        // A prompt that this view queued runs next: the view follows it.
        let next = self.input.as_mut().and_then(Input::next);
        let mut step = if next.is_some() {
            self.wrap_up()
        } else {
            let failed = matches!(end, TurnEnd::Failed(_));
            self.end_progress = Some(if failed { progress::FAILED } else { progress::CLEAR });
            // NOTE: the end of the last turn of the view sends a desktop notice when the
            // turn took long; an interrupted turn sends none, because the user stopped
            // it at these keys (spec 4.3).
            if failed || end == TurnEnd::Completed {
                let took = self.took();
                self.notice = self
                    .notices
                    .as_ref()
                    .zip(took)
                    .and_then(|(notices, took)| notices.ended(took, self.event_at, failed))
                    .map(String::into_boxed_str);
            }
            self.close()
        };
        // The steers that this view's interrupt sent again run next: the row under the
        // outcome says so, after all that the interrupted turn showed.
        if std::mem::take(&mut self.resent_note) {
            let text = next.as_ref().map_or("", |next| next.text.as_str());
            under.push(end_lines::resent_row(text, self.options.glyphs().more));
        }
        // NOTE: the files outside the project that the turn changed stand before its end
        // however it ended, also after a failure, and so does what undo can take back.
        let mut lines: Vec<(usize, Pieces)> = before.into_iter().map(|line| (0, line)).collect();
        lines.extend(self.end_lines().into_iter().map(|line| (0, line)));
        lines.extend(outcome.map(|line| (0, line)));
        lines.extend(under.into_iter().map(|row| (UNDER, row)));
        lines.extend(web_note.map(|note| (0, note)));
        // A turn that the daemon's restart cancelled says so when a queued prompt of
        // this view runs next; else it is the command's error.
        if next.is_some() && end == TurnEnd::Cancelled {
            let line = "the turn was cancelled because the daemon restarted".to_owned();
            lines.push((0, vec![(line, Tone::Dim)]));
        }
        if !lines.is_empty() {
            let rows = |options: &RenderOptions| {
                lines.iter().map(|(indent, line)| end_lines::rows(line, *indent, options)).collect()
            };
            let noted = self.rendered_as(Block::End, rows, size);
            step.out.push_str(&noted.out);
            step.err.push_str(&noted.err);
        }
        // NOTE: the done row is the last row of the turn: efr writes no blank row after
        // it. The prompt theme of the shell decides the space above the next prompt
        // (starship `add_newline`), so a blank row of efr would make two.
        if let Some(input) = &mut self.input {
            // A prompt that never ran because the daemon restarted comes back to the
            // row; one that was taken back is already where it went.
            let prompt = input.prompt.take();
            if end == TurnEnd::Cancelled
                && let Some(prompt) = prompt
            {
                input.line.append(&prompt);
            }
            // Steers that no model call read come back too, so nothing typed is lost.
            for text in input.take_unread() {
                input.line.append(&text);
            }
        }
        match next {
            Some(next) => {
                self.advance(next);
                Step { settled, ..step }
            }
            None => {
                let still = self.left_at_end(size);
                step.out.push_str(&still.out);
                step.err.push_str(&still.err);
                Step { settled, end: Some(end), ask: still.ask, ..step }
            }
        }
    }

    /// The row under the outcome of an interrupted turn that ended before the answer of
    /// the interrupt came: its unread steers go again as a new prompt (TM-Endings 20).
    pub(super) fn resent_late(&mut self, size: Size) -> Step {
        let row = end_lines::resent_row("", self.options.glyphs().more);
        self.rendered_as(Block::End, |options| end_lines::rows(&row, UNDER, options), size)
    }

    /// The lines before the outcome of the turn (TM-Endings 17): the end rows of
    /// `format::changes::end_rows`, the same as `efr history` shows, with the lines of
    /// the files outside the roots that the turn changed and that have a line of their
    /// own (not a covered file that the changes row names) before what no snapshot
    /// covers, then what full mode let through, each muted but the changes row. A file
    /// that efr could not copy takes its reason from the names of what no snapshot
    /// covers, so the reason shows once.
    pub(super) fn end_lines(&mut self) -> Vec<Pieces> {
        let home = self.home.as_deref();
        let separator = self.options.glyphs().separator;
        let ended = self.end_facts.take().map(|ended| *ended).unwrap_or_default();
        let order = std::mem::take(&mut self.ending.changed);
        let mut not_covered =
            ended.undo.as_ref().map(|undo| undo.not_covered.clone()).unwrap_or_default();
        let muted = |line: String| vec![(line, Tone::Dim)];
        // NOTE: a covered file that has a line of its own (`changed ~/.zshrc · efr undo
        // reverts it`) does not count again in the line of the turn, which then shows
        // only when something else changed.
        let own: u32 = self
            .ending
            .home_changes
            .iter()
            .filter(|change| change.backup.is_none() && change.covered && change.floor)
            .count()
            .try_into()
            .unwrap_or(u32::MAX);
        let listed = format::changes::lists_files(ended.completed, ended.changes.as_ref());
        let counted: Vec<&str> = ended
            .changes
            .iter()
            .filter(|_| listed)
            .flat_map(|changes| changes.files.iter().map(|file| file.path.as_str()))
            .collect();
        let mut home_lines: Vec<Pieces> = Vec::new();
        for change in std::mem::take(&mut self.ending.home_changes) {
            let real = change.real.as_deref();
            if let Some(backup) = change.backup.as_deref() {
                home_lines.push(muted(sandbox::home_changed(
                    &change.path,
                    real,
                    Some(backup),
                    home,
                    separator,
                )));
                continue;
            }
            // NOTE: the changes row of a completed turn lists a covered file and counts
            // it (D42), so the file gets no line of its own: one row says what undo
            // reverts. An efrd from before D42 lists no file outside the roots, so the
            // line stays.
            let shown = sandbox::tilde(&change.path, home);
            if change.covered && counted.contains(&shown.as_str()) {
                continue;
            }
            let why = if change.covered { None } else { take_reason(&mut not_covered, &shown) };
            home_lines.extend(
                sandbox::home_undo_line(
                    &change.path,
                    real,
                    change.floor,
                    change.covered,
                    why.as_deref(),
                    home,
                    separator,
                )
                .into_iter()
                .map(muted),
            );
        }
        // NOTE: a covered file with a line of its own does not count again in the line
        // of `efr undo`.
        let undo = ended
            .undo
            .map(|undo| TurnUndoInfo { home_files: undo.home_files.saturating_sub(own), ..undo });
        let facts = format::changes::EndFacts {
            completed: ended.completed,
            changes: ended.changes.as_ref(),
            undo: undo.as_ref(),
            order: &order,
            not_covered: &not_covered,
            // NOTE: the view ends the turn that it follows before an undo can take it
            // back.
            undone: false,
        };
        // NOTE: the names go when the changes row does not fit the window (D22).
        let room = format::lane_fit(&self.options_of(Block::End, self.size));
        let rows = format::changes::end_rows(&facts, room, &self.options_now());
        // NOTE: the changes row comes as pieces: the count in `text`, the counts in
        // colour, the names and the hint muted. The files of another program stand
        // below it (LN7-Ends).
        let mut lines: Vec<Pieces> = rows.changed.into_iter().collect();
        lines.extend(rows.muted.into_iter().map(muted));
        lines.extend(home_lines);
        lines.extend(rows.not_covered.map(muted));
        let full = sandbox::full_let_through(&std::mem::take(&mut self.ending.full_exits));
        lines.extend(full.into_iter().map(muted));
        lines
    }

    /// Keeps what the turn's end event says it changed and what `efr undo` can take
    /// back, and whether the turn `completed`, for the lines before the end.
    pub(super) fn ended_with(
        &mut self,
        completed: bool,
        changes: Option<&FileChanges>,
        undo: Option<&TurnUndoInfo>,
    ) {
        self.end_facts =
            Some(Box::new(Ended { completed, changes: changes.cloned(), undo: undo.cloned() }));
    }

    /// Takes a notice of `job` that started turn `turn`. The head row of the turn shows
    /// once, however many notices it takes, and names the jobs of all of them
    /// ([`wake_due`](Self::wake_due)), so it waits for the event after them.
    pub(super) fn wake_mark(&mut self, turn: TurnId, job: &JobId) -> Step {
        if self.jobs.woken.contains(&turn) {
            return Step::default();
        }
        match &mut self.jobs.waking {
            Some((waking, jobs)) if *waking == turn => {
                if !jobs.contains(job) {
                    jobs.push(job.clone());
                }
            }
            waking => *waking = Some((turn, vec![job.clone()])),
        }
        Step::default()
    }

    /// The head row of the turn that job notices started (`format::jobs::wake_head`,
    /// LN7-Wake), once `event` is not one more of its notices: `↪ job j1: a job notice
    /// started this turn (not your input)`. The view knows no title of the
    /// conversation.
    pub(super) fn wake_due(&mut self, event: &Event, size: Size) -> Step {
        let more = |turn: TurnId| matches!(event, Event::JobNotice { turn_id, woke: true, .. } if *turn_id == turn);
        match self.jobs.waking.take() {
            Some((turn, jobs)) if !more(turn) => {
                self.jobs.woken.insert(turn);
                self.rendered_as(
                    Block::Row,
                    |options| {
                        end_lines::rows(
                            &format::jobs::wake_head(&jobs, None, false, options),
                            0,
                            options,
                        )
                    },
                    size,
                )
            }
            waking => {
                self.jobs.waking = waking;
                Step::default()
            }
        }
    }
}

/// What the end event of the followed turn says, for the end rows.
#[derive(Debug, Default)]
pub(super) struct Ended {
    /// The turn completed.
    pub(super) completed: bool,
    /// What it changed.
    pub(super) changes: Option<FileChanges>,
    /// What `efr undo` can take back.
    pub(super) undo: Option<TurnUndoInfo>,
}

/// What the lines at the frame of a turn name, gathered while it runs.
#[derive(Debug, Default)]
pub(super) struct Ending {
    /// The files outside the project that the turn changed (`home_file_changed`), one
    /// entry for each path.
    pub(super) home_changes: Vec<HomeChange>,
    /// What full mode let through in this turn (`exit_judged` with the judge `full`),
    /// each action once.
    pub(super) full_exits: Vec<String>,
    /// The paths that the calls of the turn changed, in the order of the calls, and
    /// whether a shell call changed one: the changes row names the files in this order
    /// and, for a turn that `efr undo` can take back, the hint.
    pub(super) changed: TurnFiles,
    /// The settings of the followed turn: from the `prompt.send` result, then from its
    /// `turn_started`.
    settings: Option<EffectiveSettings>,
    /// The mode that the newest turn that started took from the conversation's pick
    /// ([`mode_file::carried`](crate::mode_file::carried)), for the terminal.
    carried: Option<Mode>,
    /// The `⇄` line of the turn, while it waits in the live zone.
    switch: Option<Box<Switch>>,
    /// The time zone of the user, for the reset of a limit; UTC when the view has none.
    zone: Option<TimeZone>,
    /// The providers that `models.list` names, for the commands of the offer of a turn
    /// whose account is out (`accounts::offer_rows`); `None` until the follow loop
    /// asked efrd, and empty when efrd did not tell.
    providers: Option<Vec<String>>,
    /// The attachments of the prompts of the followed turn and of those that this view
    /// queued, each until its turn starts.
    prompts: Vec<(TurnId, Vec<Attachment>)>,
    /// The chip row of the prompt of the turn, while it waits in the live zone for the
    /// `⇄` line that the batch of the turn's start can bring.
    chips: Option<Chips>,
    /// The attachments that this view saw, for the row of those that efrd stops to send.
    known: attach::Known,
    /// A `file://` link opens a file at this terminal: `efr` runs on the machine of
    /// efrd, not over SSH.
    file_links: bool,
}

/// The chip row of a prompt: its attachments, and those that the turn's model does not
/// read as content.
#[derive(Debug)]
struct Chips {
    attachments: Vec<Attachment>,
    unread: Vec<AttachmentId>,
    /// The blank line above it, taken when the turn started.
    separator: &'static str,
}

impl Chips {
    /// The row, with its newline; with a link on each name when `links`.
    fn rows(&self, links: bool, options: &RenderOptions) -> String {
        attach::chip_rows(&self.attachments, &self.unread, links, options)
    }
}

/// A switch of model that waits in the live zone for the next block.
#[derive(Debug)]
struct Switch {
    from: SwitchedModel,
    to: SwitchedModel,
    /// The blank line above it, taken when the event came.
    separator: &'static str,
}

impl Switch {
    /// The line with its blank line above, with the counts of a compaction that came
    /// first.
    fn render(&self, compacted: Option<(u64, u64)>, options: &RenderOptions) -> String {
        let line = route::model_line(&self.from, &self.to, compacted, options.glyphs());
        format!("{}{}", self.separator, end_lines::rows(&fitted(&line, options), 0, options))
    }
}

/// `pieces` of a row of the lane in `options`, the options of the lane: whole when they
/// fit, else on a terminal cut after the last whole word that fits (D22, D23).
fn fitted(pieces: &[(String, Tone)], options: &RenderOptions) -> Vec<(String, Tone)> {
    let method = options.width_method();
    if format::pieces_width(pieces, method) <= format::lane_fit(options) {
        return pieces.to_vec();
    }
    format::cut_pieces_at_words(pieces, format::lane_room(options), options.glyphs().more, method)
}

/// The reason that `names` (what no snapshot of the turn covers, such as
/// `~/.aws/config (masked)`) gives for `shown`, taken out of `names`; `None` when it
/// names `shown` with no reason, or not at all.
fn take_reason(names: &mut Vec<String>, shown: &str) -> Option<String> {
    let at = names.iter().position(|name| {
        name.strip_prefix(shown).is_some_and(|rest| rest.starts_with(" (") && rest.ends_with(')'))
    })?;
    let name = names.remove(at);
    let rest = &name[shown.len() + 2..name.len() - 1];
    Some(rest.to_owned())
}
