//! The questions of a turn in the view: an approval and its card, the answer line that
//! takes its place, the reviewer's verdicts, the always rules, the quarantine, stop and
//! move questions, and the model's question (`ask_user`) with its answer line. The live
//! slice of the terminal look owns this file: an `impl TurnView` block next to
//! `view.rs`.

use efr_protocol::{
    ApprovalDecision, CallId, ExitKind, JobId, JobInfo, JudgeKind, Launch, Origin, QuestionId,
    QuestionOption, QuestionReply, Risk, SurfaceChange, UserAnswer, Verdict,
};
use efr_render::{RenderOptions, text_width};
use jiff::Timestamp;

use super::call::Call;
use super::status::State;
use super::{About, Ask, BLOCKING, Preview, Request, Shown, Step, TurnView, piece_rows};
use crate::format::card::{self, Card, Footer};
use crate::format::{self, Block, Tone, jobs, sandbox};
use crate::live::{effective_width, fits, rows_of};
use crate::terminal::Size;

/// The model's question that the view shows (`ask_user`): what its card needs again
/// while the answer line changes, and the labels for the line of its end.
#[derive(Debug)]
pub(super) struct UserQuestion {
    pub(super) id: QuestionId,
    /// The question, as the event has it.
    question: String,
    options: Vec<QuestionOption>,
    /// Keys answer it here.
    pub(super) keys: bool,
    /// The text of the answer line while it is open. On a terminal it stays empty: the
    /// footer of the shown card keeps the text.
    typing: Option<String>,
}

/// The question that the view showed last, for the rows that take its place.
#[derive(Debug)]
pub(crate) struct Asked {
    about: About,
    /// The text of its `?` row, such as `allow network (github.com) for git push`.
    question: String,
    /// When it showed, on the daemon's clock.
    at: Option<Timestamp>,
}

/// The answer that this client sent to the model's question: its line showed at once,
/// so the end of the question needs no second line when efrd took this answer.
#[derive(Debug)]
pub(super) struct SentAnswer {
    id: QuestionId,
    reply: QuestionReply,
    /// The labels of the options, for the line of an answer of another client.
    labels: Vec<String>,
}

/// What the reviewer said of an exit besides its verdict and its risk, from its
/// `exit_judged` event.
#[derive(Debug, Clone, Copy)]
pub(super) struct Review<'a> {
    /// Why the reviewer judged so.
    pub(super) rationale: Option<&'a str>,
    /// The steps of the chain of reviewers that gave no answer.
    pub(super) skipped: &'a [String],
    /// The needs that the reviewer refused.
    pub(super) refused: &'a [String],
}

/// How the rows of a settled question stand where its card stood
/// ([`TurnView::settled_line`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Settled {
    /// One line, which a call of this turn follows at once.
    Line,
    /// The `?` and `›` rows, between blank rows.
    Rows,
}

impl TurnView {
    pub(super) fn approval(
        &mut self,
        call_id: CallId,
        request: &Request<'_>,
        size: Size,
        can_ask: bool,
    ) -> Step {
        let before = self.finish_message();
        let tool = self.tools.get(&call_id).map(String::as_str);
        let command = self.commands.get(&call_id).map(String::as_str);
        let asked = Approval {
            summary: request.summary,
            tool,
            command,
            exit: request.exit,
            record: self.exits.get(&call_id).map(|exit| &exit.record),
            reviewed: self.reviewed.get(&call_id).map(String::as_str),
            reason: request.reason,
        };
        let guarded = asked.guard().is_some();
        // NOTE: the `?` row of an approval names what it asks for and the call by its
        // short name (the spec row "Questions").
        let call = self.call.as_ref().filter(|call| call.call_id == call_id);
        let (mut card, question) =
            approval_card(&asked, call, self.home.as_deref(), self.options.glyphs());
        // NOTE: a call that may ask for a password says so, but never one in the sandbox,
        // where efr types no secret, and a privilege exit says it in its why row.
        let privilege = request.exit.is_some_and(|exit| exit.kinds.contains(&ExitKind::Privilege));
        let contained =
            request.exit.is_some_and(|exit| matches!(exit.launch, Launch::Contained { .. }));
        if self.interactive.contains(&call_id) && !privilege && !contained {
            card.rows.push(card::Row::text(sandbox::PASSWORD_ROW, Tone::Dim));
        }
        // NOTE: a patch shows the diff of each of its files after a row that names it,
        // so a delete or a move stands out before the user answers. An edit is a patch
        // of one file.
        let diff = request.diff.map(|diff| {
            format::patch::short_paths(diff, self.kept.cwd.as_deref(), self.home.as_deref())
        });
        let diff_rows = match (diff.as_deref(), tool) {
            (Some(diff), Some(format::patch::TOOL | format::EDIT_TOOL)) => card::patch_rows(diff),
            (Some(diff), _) => vec![card::Row::Diff(diff.to_owned())],
            (None, _) => Vec::new(),
        };
        // NOTE: the diff of a file tool's write names the file with its counts, so it
        // takes the place of the row that names the file, right under the title and the
        // line of full mode; why it asks follows it (TM-Questions 2).
        let file_tool =
            matches!(tool, Some(format::WRITE_TOOL | format::patch::TOOL | format::EDIT_TOOL));
        if file_tool && !diff_rows.is_empty() {
            let first = usize::from(guarded);
            if card.rows.len() > first {
                card.rows.remove(first);
            }
            let at = first.min(card.rows.len());
            card.rows.splice(at..at, diff_rows);
        } else {
            card.rows.extend(diff_rows);
        }
        if let Some(secs) = request.expires_in_secs {
            card.rows.push(card::expires_row(secs));
        }
        if self.away {
            card.rows.push(card::Row::text(sandbox::AWAY_ROW, Tone::Dim));
        }
        if request.blocking {
            card.title = format!("{BLOCKING}{}", card.title);
        }
        let mut step = Step { out: before, ..Step::default() };
        // Calls run one after another, so a call that kept keys is over by now.
        self.retained = None;
        let footer = if can_ask {
            self.asking = Some(call_id);
            step.ask = Some(Ask::Approval(call_id));
            self.question_takes_keys();
            // NOTE: only a daemon that knows the `a` answer fills `always` (phase E), so
            // an older one never gets it.
            self.offered = request
                .exit
                .and_then(|exit| exit.always.as_deref())
                .map(format::one_line)
                .filter(|rule| !rule.trim().is_empty());
            match &self.offered {
                Some(rule) => Footer::Always(rule.clone()),
                None => Footer::Keys(card::ALLOW_KEYS),
            }
        } else {
            Footer::Waiting
        };
        self.show_question(step, card, About::Approval(call_id), Some(question), footer, size)
    }

    /// Shows `card`, the question about `about`, with `footer`, after `step`'s output:
    /// in the live zone on a terminal until it is answered, on stderr otherwise. The text
    /// of its `?` row is `question`, else the title of the card.
    pub(super) fn show_question(
        &mut self,
        mut step: Step,
        card: Card,
        about: About,
        question: Option<String>,
        footer: Footer,
        size: Size,
    ) -> Step {
        // NOTE: a question of the turn takes the keys from the question of the stop key
        // or of the background key, which then waits for no key.
        if about != About::StopJob {
            self.jobs.stopping = None;
        }
        if about != About::Move {
            self.jobs.moving = None;
        }
        let question = question.unwrap_or_else(|| card.title.clone());
        self.kept.asked = Some(Asked { about, question, at: self.event_at });
        if self.terminal() {
            let before = std::mem::take(&mut step.out);
            self.stage(&before);
            // One card at a time: one that still waits goes to the scrollback whole.
            self.commit_question();
            self.question = Some(Shown::new(card, about, footer));
            self.dirty = true;
        } else {
            let mut text = self.err_spacing.before(Block::Question).to_owned();
            text.push_str(&card.render(Some(&footer), &self.options_at(size)));
            step.err = self.raw_err(text);
        }
        step
    }

    /// Writes the card of the question to the scrollback when the live zone with it
    /// would not fit on the screen: rows that scroll off the top can never be erased,
    /// and the live zone would show only the card's last rows. Its keys stay live.
    pub(super) fn fit_question(&mut self, size: Size, now: Timestamp) {
        if !self.question.as_ref().is_some_and(|shown| !shown.committed) {
            return;
        }
        // NOTE: the open view of Ctrl+O hides while a card shows.
        let (body, _) = self.live_body(size, now);
        // One row more for a status row under it.
        let rows = rows_of(&body, effective_width(size), self.options.width_method()) + 1;
        if !fits(rows, size) {
            self.commit_question();
        }
    }

    /// Writes the card of the question on the screen to the scrollback once, without
    /// its keys, which stay in the live zone while the question waits. In the scrollback
    /// the card is a finished row, which does not depend on the width of the window
    /// (TM-Narrow): efr cuts none of its lines for the width, as the live card does.
    pub(super) fn commit_question(&mut self) {
        let options = format::unbounded(&self.options_now());
        let text = match &self.question {
            Some(shown) if !shown.committed => shown.card.render(None, &options),
            _ => return,
        };
        let mut committed = self.spacing.before(Block::Question).to_owned();
        committed.push_str(&text);
        if let Some(shown) = &mut self.question {
            shown.committed = true;
        }
        self.stage(&committed);
    }

    /// An `a` answer to the approval about `about`, with the muted words `rest` of its
    /// answer row: on a terminal the card goes, and the answer waits for the line of
    /// what the rule became, so the two make one row, such as `› allow always · saved as
    /// sandbox.allow[2]: network index.crates.io for cargo`. `None` elsewhere, where the
    /// rows go at once.
    pub(super) fn hold_answer(&mut self, about: About, rest: Option<String>) -> Option<Step> {
        let About::Approval(call) = about else {
            return None;
        };
        if !self.terminal() {
            return None;
        }
        if self.question.as_ref().is_some_and(|shown| shown.about == about) {
            self.question = None;
            self.dirty = true;
        }
        self.kept.held = Some((call, rest));
        Some(Step::default())
    }

    /// The rows of a held `a` answer, with `saved` after it when the line of what the
    /// rule became came; `None` when no answer waits.
    pub(super) fn release_answer(&mut self, saved: Option<&str>, size: Size) -> Option<Step> {
        let (call, rest) = self.kept.held.take()?;
        let rest = match (rest, saved) {
            (Some(rest), Some(saved)) => Some(format!("{rest}{}{saved}", options_separator(self))),
            (rest, saved) => rest.or_else(|| saved.map(str::to_owned)),
        };
        Some(self.answer_rows(About::Approval(call), ALLOW_ALWAYS, rest.as_deref(), size))
    }

    /// The question about `about` is settled: on a terminal its card gives its place to
    /// one line, such as `✓ stopping job j3` (`good`) or `✗ the command runs on here`:
    /// the mark in the `success` or the `error` role, the rest muted. The questions of
    /// the stop key and of the background key end so; every other question ends with
    /// [`answer_rows`](Self::answer_rows).
    pub(super) fn answer_line(&mut self, about: About, good: bool, line: &str, size: Size) -> Step {
        let text = answer_text(good, line, &self.options_at(size));
        self.settled_line(about, text, Settled::Line, size)
    }

    /// The question about `about` is settled with `answer` (the spec row "Questions"):
    /// its card gives its place to two rows at column 0, `? <question>` in the text role
    /// and `› <answer>` bold, with `rest` muted after ` · `, such as `› allow · phone`,
    /// between blank rows. Off a terminal the card stays above, so only the `›` row
    /// comes. On a terminal a long question goes on in the next row, and the answer row
    /// is cut to one row.
    pub(super) fn answer_rows(
        &mut self,
        about: About,
        answer: &str,
        rest: Option<&str>,
        size: Size,
    ) -> Step {
        let options = self.options_at(size);
        let question = self.kept.asked.as_ref().filter(|asked| asked.about == about);
        let question = question.filter(|_| self.terminal()).map(|asked| asked.question.as_str());
        let text = answered_rows(question, answer, rest, self.look.full, &options);
        self.settled_line(about, text, Settled::Rows, size)
    }

    /// The question about `about` gives its place to `text`, the rows of its answer
    /// with their newline: the `?` and `›` rows of [`answer_rows`](Self::answer_rows)
    /// ([`Settled::Rows`]), between blank rows, or the line of
    /// [`answer_line`](Self::answer_line), which a call of this turn follows at once.
    fn settled_line(&mut self, about: About, text: String, form: Settled, size: Size) -> Step {
        let rows = form == Settled::Rows;
        if self.question.as_ref().is_some_and(|shown| shown.about == about) {
            self.question = None;
            self.dirty = true;
        }
        let ours = matches!(about, About::Approval(call) if !self.blocking.contains(&call));
        let block = if ours { Block::Settled } else { Block::Answer };
        if !self.terminal() {
            // NOTE: the call's first rows wait for its answer and follow it at once. The
            // `›` row stands right under the card.
            let mut err = self.err_spacing.before(block).to_owned();
            err.push_str(&text);
            if rows {
                // NOTE: the blank row under the answer goes with it, as under a steer.
                err.push('\n');
                self.err_spacing = format::Spacing::default();
            }
            let mut err = self.raw_err(err);
            // NOTE: after an `a` answer, the line of what it saved comes first.
            if let About::Approval(call) = about
                && self.call.as_ref().is_some_and(|shown| shown.call_id == call)
                && self.saving != Some(call)
            {
                err.push_str(&self.due_header(size));
            }
            return Step { err, ..Step::default() };
        }
        // NOTE: the rows of an answer stand where the card stood, at column 0, as a
        // question does.
        let block = if rows { Block::Steer } else { block };
        let mut committed = self.spacing.before(block).to_owned();
        committed.push_str(&text);
        if rows {
            committed.push('\n');
            self.spacing = format::Spacing::default();
        }
        self.stage(&committed);
        Step::default()
    }

    pub(super) fn resolved(
        &mut self,
        call_id: CallId,
        decision: ApprovalDecision,
        origin: Origin,
        size: Size,
    ) -> Step {
        if decision == ApprovalDecision::Deny {
            self.refused.insert(call_id);
        }
        if self.answered == Some(call_id) {
            return Step::default();
        }
        let settled = self.settle(call_id);
        let (answer, rest) = decision_words(decision, origin);
        if decision == ApprovalDecision::AllowAlways {
            self.saving = Some(call_id);
            if let Some(step) = self.hold_answer(About::Approval(call_id), rest.map(str::to_owned))
            {
                return Step { settled, ..step };
            }
        }
        Step { settled, ..self.answer_rows(About::Approval(call_id), answer, rest, size) }
    }

    /// The reviewer judged the exit of call `call_id`. An allow is one row, `✓ allowed ·
    /// <what> · reviewer` (the spec row "efr rows"), which the call's rows follow at once,
    /// as they follow an answer. A refusal of a running call is the row of the call,
    /// `! <label>  refused · <what>` ([`refused_call`](Self::refused_call)); one of no
    /// running call is one `!` row. An unsure verdict shows on the card of the question
    /// that comes next. A verdict without a risk is one that no reviewer model gave:
    /// every step of the chain failed, which the row or the card says with the steps in
    /// `skipped` of `review`. `refused` of `review` names the needs that the reviewer
    /// refused.
    pub(super) fn judged(
        &mut self,
        call_id: CallId,
        verdict: Verdict,
        risk: Option<Risk>,
        review: Review<'_>,
        size: Size,
    ) -> Step {
        let Review { rationale, skipped, refused } = review;
        let ours = self.call.as_ref().is_some_and(|call| call.call_id == call_id);
        let exit = self.exits.get(&call_id);
        let judged = sandbox::Judged {
            judge: JudgeKind::Classifier,
            verdict,
            risk,
            category: None,
            rationale,
            skipped,
        };
        let home = self.home.as_deref();
        if let Some(words) = sandbox::refusal_words(&judged, refused, exit, home).filter(|_| ours) {
            return self.refused_call(call_id, words);
        }
        let options = self.options_of(Block::Settled, size);
        let names_line = sandbox::refusal_names_line(&judged, exit);
        let Some(line) = sandbox::judged_row(&judged, exit, home, &options) else {
            let row = if risk.is_none() {
                sandbox::no_answer_row(skipped)
            } else {
                sandbox::reviewer_row(verdict, rationale.unwrap_or_default())
            };
            self.reviewed.insert(call_id, row);
            return Step::default();
        };
        match verdict {
            Verdict::Allow if ours => {
                if let Some(call) = self.call.as_mut() {
                    call.approved(self.event_at);
                }
                let tool = self
                    .tools
                    .get(&call_id)
                    .map_or_else(String::new, |tool| format::one_line(tool));
                self.state(State::Tool(tool));
            }
            Verdict::Deny => {
                // NOTE: the rows of a call that did not run still show what it was,
                // unless the `!` row named its line already.
                if let Some(call) = self.call.as_mut().filter(|_| ours) {
                    call.awaiting = false;
                }
                if names_line {
                    self.kept.lined.insert(call_id);
                }
                self.refused.insert(call_id);
                self.state(State::Model);
            }
            _ => self.state(State::Model),
        }
        self.verdict_pieces(ours.then_some(call_id), &line, size)
    }

    /// The reviewer or efr's floor refused the exit of running call `call_id`, which
    /// never runs: its row says so when it ends, `! <label>  refused · <words>` (the spec
    /// row "efr rows"), one row with no reason; the reason shows only in `-v`.
    fn refused_call(&mut self, call_id: CallId, words: String) -> Step {
        if let Some(call) = self.call.as_mut() {
            call.awaiting = false;
        }
        self.refused.insert(call_id);
        self.kept.refusals.insert(call_id, words);
        self.state(State::Model);
        Step::default()
    }

    /// efr's own floor refused the exit of call `call_id` before any review or question:
    /// the row of a running call says so ([`refused_call`](Self::refused_call)); for no
    /// running call, one `!` row that leads with `efr:` (TM-Calls 25, errata 9).
    pub(super) fn floor_refused(
        &mut self,
        call_id: CallId,
        rationale: Option<&str>,
        size: Size,
    ) -> Step {
        let ours = self.call.as_ref().is_some_and(|call| call.call_id == call_id);
        let judged = sandbox::Judged {
            judge: JudgeKind::Floor,
            verdict: Verdict::Deny,
            risk: None,
            category: None,
            rationale,
            skipped: &[],
        };
        let exit = self.exits.get(&call_id);
        let home = self.home.as_deref();
        if let Some(words) = sandbox::refusal_words(&judged, &[], exit, home).filter(|_| ours) {
            return self.refused_call(call_id, words);
        }
        let options = self.options_of(Block::Settled, size);
        let names_line = sandbox::refusal_names_line(&judged, exit);
        let Some(row) = sandbox::judged_row(&judged, exit, home, &options) else {
            return Step::default();
        };
        if let Some(call) = self.call.as_mut().filter(|_| ours) {
            call.awaiting = false;
        }
        if names_line {
            self.kept.lined.insert(call_id);
        }
        self.refused.insert(call_id);
        self.verdict_pieces(ours.then_some(call_id), &row, size)
    }

    /// An always rule covered every exit of call `call_id`, which runs with no question
    /// and no review (phase E): one muted `row` before its rows, as a reviewer's allow.
    pub(super) fn covered(&mut self, call_id: CallId, row: &[(String, Tone)], size: Size) -> Step {
        let ours = self.call.as_ref().is_some_and(|call| call.call_id == call_id);
        if ours {
            if let Some(call) = self.call.as_mut() {
                call.approved(self.event_at);
            }
            let tool =
                self.tools.get(&call_id).map_or_else(String::new, |tool| format::one_line(tool));
            self.state(State::Tool(tool));
        }
        self.verdict_pieces(ours.then_some(call_id), row, size)
    }

    /// The muted line of a verdict: right before the rows of call `call`, which follow
    /// it at once, or a note when it is about no running call, such as the deletes of
    /// a tool cache after the call.
    pub(super) fn verdict_line(&mut self, call: Option<CallId>, line: &str, size: Size) -> Step {
        self.verdict_pieces(call, &[(line.to_owned(), Tone::Dim)], size)
    }

    /// The line of a verdict as `pieces`, such as a refusal with its `!` in `warning`:
    /// where [`verdict_line`](Self::verdict_line) puts it.
    pub(super) fn verdict_pieces(
        &mut self,
        call: Option<CallId>,
        pieces: &[(String, Tone)],
        size: Size,
    ) -> Step {
        let block = if call.is_some() { Block::Settled } else { Block::Note };
        let options = self.options_of(block, size);
        // A verdict row is a row of work: on a terminal a row that does not fit the
        // window is cut at the room of the lane (T3, D22); off a terminal it stays whole.
        let room = format::lane_room(&options);
        let method = options.width_method();
        let text = if format::pieces_width(pieces, method) > format::lane_fit(&options) {
            piece_rows(&format::cut_pieces(pieces, room, options.glyphs().more, method), &options)
        } else {
            piece_rows(pieces, &options)
        };
        if !self.terminal() {
            let mut err = self.err_spacing.before(block).to_owned();
            err.push_str(&text);
            let mut err = self.raw_err(err);
            if call.is_some() {
                err.push_str(&self.due_header(size));
            }
            return Step { err, ..Step::default() };
        }
        let mut committed = self.spacing.before(block).to_owned();
        committed.push_str(&self.laned(block, &text));
        self.stage(&committed);
        Step::default()
    }

    /// The approval of call `call_id` expired; `away` when nobody answered while the
    /// user was away.
    pub(super) fn expired(&mut self, call_id: CallId, away: bool, size: Size) -> Step {
        self.refused.insert(call_id);
        let settled = self.settle(call_id);
        // NOTE: the event names no time; the card knows when it showed, on the daemon's
        // clock.
        let waited = self
            .kept
            .asked
            .as_ref()
            .filter(|asked| asked.about == About::Approval(call_id))
            .and_then(|asked| asked.at)
            .zip(self.event_at)
            .and_then(|(asked, now)| std::time::Duration::try_from(now.duration_since(asked)).ok());
        // NOTE: the row of the call that follows says that it did not run.
        let (answer, rest) = expired_words(away, waited);
        let step = self.answer_rows(About::Approval(call_id), answer, rest.as_deref(), size);
        Step { settled, ..step }
    }

    /// The quarantine question `question_id` about `changes`: a git setting that runs
    /// programs, which the last call changed and the launcher moved to quarantine. Like
    /// an approval it waits below the live zone for one key, but no call waits for it.
    pub(super) fn surface_question(
        &mut self,
        question_id: QuestionId,
        changes: &[SurfaceChange],
        size: Size,
        can_ask: bool,
    ) -> Step {
        self.surfaces.insert(question_id);
        let before = self.finish_message();
        let card = sandbox::surface_card(changes, self.home.as_deref());
        let mut step = Step { out: before, ..Step::default() };
        let footer = if can_ask {
            self.surface = Some(question_id);
            step.ask = Some(Ask::Surface(question_id));
            self.retained = None;
            self.question_takes_keys();
            Footer::Keys(card::KEEP_KEYS)
        } else {
            Footer::Waiting
        };
        self.show_question(step, card, About::Surface(question_id), None, footer, size)
    }

    /// The user answered the quarantine question `question_id` with a key here.
    pub(crate) fn surface_answered(
        &mut self,
        question_id: QuestionId,
        keep: bool,
        size: Size,
    ) -> Step {
        if self.surface == Some(question_id) {
            self.surface = None;
        }
        self.surface_answered = Some(question_id);
        self.answer_rows(About::Surface(question_id), surface_answer(keep), None, size)
    }

    /// The quarantine question `question_id` was answered, expired or ended with an
    /// interrupt.
    pub(super) fn surface_resolved(
        &mut self,
        question_id: QuestionId,
        keep: bool,
        origin: Option<Origin>,
        size: Size,
    ) -> Step {
        if self.surface_answered == Some(question_id) {
            return Step::default();
        }
        let settled = self.surface == Some(question_id);
        if settled {
            self.surface = None;
        }
        // NOTE: with no origin nobody answered, and the change stays in quarantine.
        let answer = if keep || origin.is_some() { surface_answer(keep) } else { NO_ANSWER };
        let rest = (origin == Some(Origin::Phone)).then_some(PHONE);
        Step { settled, ..self.answer_rows(About::Surface(question_id), answer, rest, size) }
    }

    /// One question at a time: the key reader of a question replaces the one of an
    /// answer line of the running call.
    fn question_takes_keys(&mut self) {
        if let Some(running) = &mut self.running {
            running.asking = None;
            running.guarding = false;
            running.typed.clear();
            running.hinted = false;
        }
    }

    /// The model's question `question_id` with its `options` (`ask_user`, TM-Questions
    /// 0.0.12): a card that waits below the live zone, as an approval does. A digit
    /// answers it, `t` opens the answer line and Esc skips it; `can_ask` says whether
    /// keys can answer it here.
    pub(super) fn user_question(
        &mut self,
        question_id: QuestionId,
        question: &str,
        options: &[QuestionOption],
        size: Size,
        can_ask: bool,
    ) -> Step {
        let before = self.finish_message();
        let mut step = Step { out: before, ..Step::default() };
        let asks = if can_ask {
            let count = u8::try_from(options.len()).unwrap_or(u8::MAX);
            step.ask = Some(Ask::Question { question_id, options: count });
            self.retained = None;
            self.question_takes_keys();
            card::Asks::Options
        } else {
            self.state(State::Answer);
            card::Asks::Elsewhere
        };
        let card = card::user_question(question, options, asks);
        self.user_question = Some(Box::new(UserQuestion {
            id: question_id,
            question: question.to_owned(),
            options: options.to_vec(),
            keys: can_ask,
            typing: None,
        }));
        let footer = card::user_question_footer(asks);
        self.show_question(step, card, About::User(question_id), None, footer, size)
    }

    /// The answer line of the model's question `question_id` opens with `text`, shows
    /// `text` after a key, or closes (`None`), and the options answer again.
    pub(crate) fn user_typing(
        &mut self,
        question_id: QuestionId,
        text: Option<&str>,
        size: Size,
    ) -> Step {
        let terminal = self.terminal();
        let Some(asked) = self.user_question.as_mut().filter(|asked| asked.id == question_id)
        else {
            return Step::default();
        };
        if terminal {
            // NOTE: the answer line is in the footer, so it shows also under a card
            // that went to the scrollback. The footer keeps the text; the card changes
            // only when the line opens or closes.
            let was_open = asked.typing.replace(String::new()).is_some();
            if text.is_none() {
                asked.typing = None;
            }
            let Some(shown) =
                self.question.as_mut().filter(|shown| shown.about == About::User(question_id))
            else {
                return Step::default();
            };
            let typed = match text {
                Some(text) if was_open => shown.type_text(text),
                _ => false,
            };
            if !typed {
                let asks = text.map_or(card::Asks::Options, card::Asks::Typing);
                let card = card::user_question(&asked.question, &asked.options, asks);
                shown.set(card, card::user_question_footer(asks));
            }
            self.dirty = true;
            return Step::default();
        }
        let before = std::mem::replace(&mut asked.typing, text.map(str::to_owned));
        // NOTE: elsewhere the rows go once, and the typed text as an echo line, as the
        // answer line of a command that waits for input.
        let options = self.options_at(size);
        let err = match (before, text) {
            (None, Some(text)) => {
                let mut rows = card::hint_row(&options);
                rows.push_str(&card::footer_row(&Footer::Keys(card::TYPING_KEYS), &options));
                let mut err = self.raw_err(rows);
                err.push_str(&super::waits::echo_prefix(options.glyphs()));
                err.push_str(&super::echo_edit("", text));
                self.echo_line = true;
                err
            }
            (Some(before), Some(text)) => super::echo_edit(&before, text),
            (_, None) => {
                let rows = card::footer_row(&Footer::Keys(card::QUESTION_KEYS), &options);
                self.raw_err(rows)
            }
        };
        Step { err, ..Step::default() }
    }

    /// The user answered the model's question `question_id` here with `reply`: its line
    /// takes the place of the card at once.
    pub(crate) fn user_replied(
        &mut self,
        question_id: QuestionId,
        reply: &QuestionReply,
        size: Size,
    ) -> Step {
        let labels = self
            .user_question
            .as_ref()
            .filter(|asked| asked.id == question_id)
            .map(|asked| asked.options.iter().map(|option| option.label.clone()).collect())
            .unwrap_or_default();
        self.user_answered =
            Some(Box::new(SentAnswer { id: question_id, reply: reply.clone(), labels }));
        let answer = UserAnswer::Replied { reply: reply.clone() };
        self.user_question_line(question_id, &answer, None, size)
    }

    /// The model's question `question_id` ended as `answer`, which a person gave from
    /// `origin`: answered elsewhere, skipped, unanswered or interrupted. The keys that
    /// waited for it here settle.
    pub(super) fn user_question_ended(
        &mut self,
        question_id: QuestionId,
        answer: &UserAnswer,
        origin: Option<Origin>,
        size: Size,
    ) -> Step {
        if let Some(sent) = self.user_answered.as_ref().filter(|sent| sent.id == question_id) {
            if matches!(answer, UserAnswer::Replied { reply } if *reply == sent.reply) {
                return Step::default();
            }
            // NOTE: efrd took the answer of another client before the one of this
            // client, so the line of this client is wrong: the line of the event tells
            // what the model got.
            return self.user_question_line(question_id, answer, origin, size);
        }
        let settled =
            self.user_question.as_ref().is_some_and(|asked| asked.id == question_id && asked.keys);
        Step { settled, ..self.user_question_line(question_id, answer, origin, size) }
    }

    /// The rows of the end of the model's question `question_id` in the place of its
    /// card: `? <question>` and `› <answer>`, `› skipped` or `› no answer`.
    fn user_question_line(
        &mut self,
        question_id: QuestionId,
        answer: &UserAnswer,
        origin: Option<Origin>,
        size: Size,
    ) -> Step {
        let labels: Vec<String> = match self.user_question.take_if(|asked| asked.id == question_id)
        {
            Some(asked) => asked.options.into_iter().map(|option| option.label).collect(),
            None => self
                .user_answered
                .as_ref()
                .filter(|sent| sent.id == question_id)
                .map(|sent| sent.labels.clone())
                .unwrap_or_default(),
        };
        if self.status.as_ref().is_some_and(|status| *status.state() == State::Answer) {
            self.state(State::Model);
        }
        let (words, rest) = card::question_answer(answer, origin, &labels);
        self.answer_rows(About::User(question_id), &words, rest, size)
    }

    /// The question of the stop key about `job`, the newest running job of the
    /// conversation: `stop job j3 (npm run dev)`, answered with one key. The view holds
    /// the job until [`stop_answered`](Self::stop_answered).
    pub(crate) fn stop_question(&mut self, job: &JobInfo, size: Size) -> Step {
        let before = self.finish_message();
        let card = Card { title: jobs::stop_title(job, self.options.glyphs()), rows: Vec::new() };
        let step = Step { out: before, ask: Some(Ask::StopJob), ..Step::default() };
        self.jobs.stopping = Some(job.id.clone());
        self.retained = None;
        self.question_takes_keys();
        self.show_question(step, card, About::StopJob, None, Footer::Keys(jobs::STOP_KEYS), size)
    }

    /// The user answered the question of the stop key: `stop` with `y`. The job to stop
    /// comes back with a `y`; its end shows when its `job_ended` comes.
    pub(crate) fn stop_answered(&mut self, stop: bool, size: Size) -> (Step, Option<JobId>) {
        let Some(job) = self.jobs.stopping.take() else {
            return (Step::default(), None);
        };
        let line = if stop { format!("stopping job {job}") } else { format!("job {job} runs on") };
        let step = self.answer_line(About::StopJob, stop, &line, size);
        (step, stop.then_some(job))
    }

    /// The daemon did not stop `job`: a note says why.
    pub(crate) fn stop_failed(&mut self, job: &JobId, message: &str, size: Size) -> Step {
        let line = format!("job {job} was not stopped: {}", format::one_line(message));
        self.whole_note(&line, size)
    }

    /// The question of the background key about `call_id`, which runs outside the
    /// sandbox: efrd's preview names its `command`, the time limit of the job in
    /// minutes and the exits of the job decision. `y` moves the call with `token`.
    pub(crate) fn move_question(
        &mut self,
        call_id: CallId,
        preview: &Preview<'_>,
        size: Size,
    ) -> Step {
        let before = self.finish_message();
        let mut rows = card::command_rows(preview.command);
        rows.push(card::Row::text(jobs::move_risk(preview.max_minutes), Tone::Attention));
        for exit in preview.exits {
            rows.push(card::Row::text(jobs::move_exit(exit, self.home.as_deref()), Tone::Dim));
        }
        let card = Card { title: jobs::MOVE_TITLE.to_owned(), rows };
        let ask = Ask::Move { call_id, token: preview.token };
        let step = Step { out: before, ask: Some(ask), ..Step::default() };
        self.jobs.moving = Some(call_id);
        // NOTE: the call keeps what it holds the keys for (a call allowed here that may
        // ask, or one that asked for a password): they go back to it after the answer
        // ([`keys_back`](Self::keys_back)).
        self.show_question(step, card, About::Move, None, Footer::Keys(jobs::MOVE_KEYS), size)
    }

    /// The user answered the question of the background key: `yes` with `y`. The call
    /// to move comes back with a `y`, while the question still asks about it. The keys
    /// go back to the call when it held them before the question.
    pub(crate) fn move_answered(&mut self, yes: bool, size: Size) -> (Step, Option<CallId>) {
        let Some(call_id) = self.jobs.moving.take() else {
            return (Step::default(), None);
        };
        let line =
            if yes { "moving the command to the background" } else { "the command runs on here" };
        let step = self.answer_line(About::Move, yes, line, size);
        (self.keys_back(call_id, step), yes.then_some(call_id))
    }

    /// `step`, after which the keys go back to call `call_id` when it holds them: kept
    /// for a call that the user allowed here as one that may wait for input, or for an
    /// output line that looks like a password prompt ([`Ask::Retain`]), or thrown away
    /// after it asked for a password ([`Ask::Discard`]). Otherwise they go to the input
    /// row.
    pub(super) fn keys_back(&self, call_id: CallId, step: Step) -> Step {
        let running = self.running.as_ref().filter(|running| running.call_id == call_id);
        let ask = if running.is_some_and(|running| running.guarding) {
            Some(Ask::Discard(call_id))
        } else if self.retained == Some(call_id) || running.is_some_and(|running| running.held) {
            Some(Ask::Retain(call_id))
        } else {
            None
        };
        Step { ask: ask.or(step.ask), ..step }
    }

    /// The user answered the approval `call_id` with a key. Allowing a call that may
    /// wait for input at the terminal keeps the keys for it ([`Ask::Retain`]).
    pub(crate) fn answered(
        &mut self,
        call_id: CallId,
        decision: ApprovalDecision,
        size: Size,
    ) -> Step {
        self.asking = None;
        self.answered = Some(call_id);
        if decision == ApprovalDecision::Deny {
            self.refused.insert(call_id);
        }
        if let Some(call) = self.call.as_mut().filter(|call| call.call_id == call_id) {
            call.approved(None);
        }
        let good = format::allows(decision);
        if decision == ApprovalDecision::AllowAlways {
            self.saving = Some(call_id);
        }
        let held = (decision == ApprovalDecision::AllowAlways)
            .then(|| self.hold_answer(About::Approval(call_id), None))
            .flatten();
        let step = match held {
            Some(step) => step,
            None => {
                self.answer_rows(About::Approval(call_id), decision_answer(decision), None, size)
            }
        };
        if good && self.interactive.contains(&call_id) {
            self.retained = Some(call_id);
            return Step { ask: Some(Ask::Retain(call_id)), ..step };
        }
        step
    }

    /// True when the approval `call_id` waits for a key here and its question offers a
    /// rule for an `a` answer (phase E).
    pub(crate) fn offers_always(&self, call_id: CallId) -> bool {
        self.asking == Some(call_id) && self.offered.is_some()
    }

    /// The user pressed `a` at the approval `call_id`: the last row of its card asks to
    /// confirm the rule, `save rule "write under ~/notes"? y/n`. Only `y` then saves it.
    pub(crate) fn confirm_always(&mut self, call_id: CallId, size: Size) -> Step {
        match self.offered.clone().filter(|_| self.asking == Some(call_id)) {
            Some(rule) => self.set_footer(call_id, Footer::Confirm(rule), size),
            None => Step::default(),
        }
    }

    /// A key other than `y` at the confirm of an `a` answer: the question of the approval
    /// `call_id` asks again with its keys, and nothing is answered.
    pub(crate) fn always_cancelled(&mut self, call_id: CallId, size: Size) -> Step {
        match self.offered.clone().filter(|_| self.asking == Some(call_id)) {
            Some(rule) => self.set_footer(call_id, Footer::Always(rule), size),
            None => Step::default(),
        }
    }

    /// The daemon did not take the `a` answer to the approval `call_id`, which stays
    /// open: a note says why, and the question asks again without the `a`.
    pub(crate) fn always_refused(&mut self, call_id: CallId, message: &str, size: Size) -> Step {
        self.offered = None;
        let line = format!("the answer was not taken: {}", format::one_line(message));
        let mut step = self.note(&line, size);
        let keys = self.set_footer(call_id, Footer::Keys(card::ALLOW_KEYS), size);
        step.err.push_str(&keys.err);
        step
    }

    /// The last row of the card of the approval `call_id` becomes `footer`: in the live
    /// zone on a terminal, else the row again on stderr.
    pub(super) fn set_footer(&mut self, call_id: CallId, footer: Footer, size: Size) -> Step {
        if self.terminal() {
            let about = About::Approval(call_id);
            if let Some(shown) = self.question.as_mut().filter(|shown| shown.about == about) {
                shown.footer = footer;
                self.dirty = true;
            }
            return Step::default();
        }
        let text = card::footer_row(&footer, &self.options_at(size));
        Step { err: self.raw_err(text), ..Step::default() }
    }
}

/// The answer row of a question that nobody answered: `› no answer`.
const NO_ANSWER: &str = "no answer";

/// The muted words of the answer row of an approval that expired while the user was
/// away.
const EXPIRED_AWAY: &str = "you were away";

/// The muted words of the answer row of an answer from the phone: `› allow · phone`.
const PHONE: &str = "phone";

/// The answer row of an `a` answer: `› allow always`.
const ALLOW_ALWAYS: &str = "allow always";

/// The answer row of an approval that was answered with `decision`.
fn decision_answer(decision: ApprovalDecision) -> &'static str {
    match decision {
        ApprovalDecision::Allow => "allow",
        ApprovalDecision::AllowAlways => ALLOW_ALWAYS,
        ApprovalDecision::Deny => "deny",
        _ => "answered",
    }
}

/// The answer row of the quarantine question: `keep` or not.
fn surface_answer(keep: bool) -> &'static str {
    if keep { "keep" } else { "leave in quarantine" }
}

/// ` · `, between the parts of an answer line.
fn options_separator(view: &TurnView) -> String {
    format!(" {} ", view.options.glyphs().separator)
}

/// `time` as the line of an expired approval says it: whole minutes from a minute on,
/// such as `10 min`, else seconds.
fn minutes(time: std::time::Duration) -> String {
    let secs = time.as_secs();
    if secs >= 60 { format!("{} min", secs / 60) } else { format::elapsed(time) }
}

/// The line that takes the place of a question: the mark of `good` or not in the
/// `success` or the `error` role, a space, and `line` muted, with its newline; a row
/// wider than the screen goes on in the next one.
pub(super) fn answer_text(good: bool, line: &str, options: &RenderOptions) -> String {
    let glyphs = options.glyphs();
    let (mark, tone) =
        if good { (glyphs.ok, Tone::Success) } else { (glyphs.failed, Tone::Failure) };
    let pieces = [
        (mark.to_owned(), tone),
        (" ".to_owned(), Tone::Plain),
        (format::one_line(line), Tone::Dim),
    ];
    piece_rows(&pieces, options)
}

/// What an approval asks, as the view and `efr history` know it when it comes.
pub(crate) struct Approval<'a> {
    /// The summary of the `approval_requested` event.
    pub(crate) summary: &'a str,
    /// The tool of the call.
    pub(crate) tool: Option<&'a str>,
    /// The command of a shell call.
    pub(crate) command: Option<&'a str>,
    /// What the call would do outside the sandbox, for an exit.
    pub(crate) exit: Option<&'a efr_protocol::ExitInfo>,
    /// The record of the exit, from its `exit_requested` event.
    pub(crate) record: Option<&'a efr_protocol::ExitRecord>,
    /// What the reviewer said of the exit, for its card.
    pub(crate) reviewed: Option<&'a str>,
    /// Why the turn's mode asks, in the daemon's words.
    pub(crate) reason: Option<&'a str>,
}

impl<'a> Approval<'a> {
    /// The summary after the mark of a question of a job notice turn, when it has the
    /// mark (`card::strip_wake`).
    pub(crate) fn wake(&self) -> Option<&'a str> {
        card::strip_wake(self.summary)
    }

    /// The line of a question that full mode still asks, which stands first on its card
    /// (`format::full_guard`); `None` for another question.
    pub(crate) fn guard(&self) -> Option<&'a str> {
        format::full_guard(self.wake().unwrap_or(self.summary)).map(|(guard, _)| guard)
    }
}

/// The card of the approval `asked` of `call`, and the text of its `?` row
/// ([`approval_question`]): the rows of its summary, or of its exit with the whole line
/// from the record and never a shortened summary; the `why` row in the daemon's words
/// when it has none; each path below `home` in the `why` row from `~`.
pub(crate) fn approval_card(
    asked: &Approval<'_>,
    call: Option<&Call>,
    home: Option<&std::path::Path>,
    glyphs: &efr_render::Glyphs,
) -> (Card, String) {
    let mut card = card::approval(asked.summary, asked.tool, asked.command);
    if let Some(exit) = asked.exit {
        // A question that full mode still asks keeps the line that says why first.
        let guard = asked.guard();
        let skip = usize::from(guard.is_some());
        // NOTE: the exit's card says why on its own row, so the subject is only what
        // runs: the lines of the command, else the summary's first row.
        let commands: Vec<card::Row> =
            card.rows.iter().filter(|row| matches!(row, card::Row::Command(_))).cloned().collect();
        let subject = if commands.is_empty() {
            card.rows.into_iter().skip(skip).take(1).collect()
        } else {
            commands
        };
        card = sandbox::exit_card(exit, asked.record, home, subject, asked.reviewed, glyphs);
        if let Some(guard) = guard {
            card.rows.insert(0, card::guard_row(guard));
        }
        if asked.wake().is_some() {
            card::mark_wake(&mut card);
        }
    }
    // The why row names a path below the home directory with `~`, as the rows of the
    // calls do. The `?` row takes its subject from this row.
    if let Some(home) = home {
        for row in &mut card.rows {
            if let Some(value) = row.value_of(card::WHY) {
                let short = format::tilde_in(&value, home);
                if short != value {
                    *row = card::Row::labelled(card::WHY, short);
                }
            }
        }
    }
    // NOTE: the `?` row takes its subject from the rows of the exit or of the summary,
    // never from the row of the mode's reason below, which says why the mode asks
    // (`manual asks before every read`) and names nothing that the call does.
    let question = approval_question(&card, asked.exit.is_some(), call);
    // NOTE: a question with no exit and no `why` row of its summary says why the mode
    // asks in the daemon's words, after what runs (TM-Questions 6, TM-Live 20: `why` in
    // a plain approval).
    if asked.exit.is_none()
        && !card.rows.iter().any(|row| row.value_of(card::WHY).is_some())
        && let Some(reason) = asked.reason.map(format::one_line)
        && !reason.trim().is_empty()
    {
        let at = card.rows.iter().rposition(|row| matches!(row, card::Row::Command(_)));
        let at = at.map_or(card.rows.len().min(1), |at| at + 1);
        let reason = reason.trim().trim_end_matches('.');
        let reason = home.map_or_else(|| reason.to_owned(), |home| format::tilde_in(reason, home));
        card.rows.insert(at, card::Row::labelled(card::WHY, reason));
    }
    (card, question)
}

/// The text of the `?` row of an approval of `call` with `card` (the spec row
/// "Questions"): what it asks for and the call by its short name, such as `allow network
/// (github.com) for git push`. What it asks for comes from the `why` row of an exit
/// (`exit`), else from the host rows, else from the hosts of the call's needs, else from
/// a `why` row of the summary. With no subject the row names the call alone (`allow read
/// README`); with no call either, the title of the card.
fn approval_question(card: &Card, exit: bool, call: Option<&Call>) -> String {
    let title = card.title.strip_prefix(BLOCKING).unwrap_or(&card.title);
    let why = || card.rows.iter().find_map(|row| row.value_of(card::WHY));
    let subject = if exit { why() } else { None }
        .or_else(|| card.hosts())
        .or_else(|| call.and_then(Call::need_subject))
        .or_else(why)
        .or_else(|| card.title_subject())
        .filter(|subject| !subject.trim().is_empty());
    let name = call.and_then(Call::short_name);
    card::approval_question(subject.as_deref(), name.as_deref(), title)
}

/// The words of the `›` row of an approval that was answered with `decision`, and
/// `phone` after ` · ` when the answer came from the phone; an answer from another
/// terminal reads like one from here.
pub(crate) fn decision_words(
    decision: ApprovalDecision,
    origin: Origin,
) -> (&'static str, Option<&'static str>) {
    (decision_answer(decision), (origin == Origin::Phone).then_some(PHONE))
}

/// The words of the `›` row of an approval that expired after `waited`: `no answer`,
/// with `you were away` when it expired because the user was away, else with how long
/// it waited, such as `after 10 min`.
pub(crate) fn expired_words(
    away: bool,
    waited: Option<std::time::Duration>,
) -> (&'static str, Option<String>) {
    let rest = match (away, waited) {
        (true, _) => Some(EXPIRED_AWAY.to_owned()),
        (false, Some(waited)) => Some(format!("after {}", minutes(waited))),
        (false, None) => None,
    };
    (NO_ANSWER, rest)
}

/// The rows of a question that was answered (the spec row "Questions"), with their
/// newlines, at column 0: `? <question>` in the text role when `question` is known, then
/// `› <answer>` bold, with `rest` muted after ` · `, such as `› allow · phone`. On a
/// terminal the answer is cut to the width of the screen. In the `full` form a long
/// question wraps under its text (section 7); else the terminal wraps it.
pub(crate) fn answered_rows(
    question: Option<&str>,
    answer: &str,
    rest: Option<&str>,
    full: bool,
    options: &RenderOptions,
) -> String {
    let glyphs = options.glyphs();
    let method = options.width_method();
    let mut text = String::new();
    if let Some(question) = question {
        let pieces = [
            (glyphs.question.to_owned(), format::Piece::Mark.tone()),
            (" ".to_owned(), Tone::Plain),
            (format::one_line(question), format::Piece::Text.tone()),
        ];
        if full {
            let hang = text_width(glyphs.question, method) + 1;
            text.push_str(&format::full::hung_rows(&pieces, hang, options));
        } else {
            text.push_str(&piece_rows(&pieces, options));
        }
    }
    let rest = rest.map(|rest| format!(" {} {}", glyphs.separator, format::one_line(rest)));
    let mut answer = format::one_line(answer);
    if options.is_terminal() {
        let used = text_width(glyphs.prompt, method)
            + 1
            + rest.as_deref().map_or(0, |rest| text_width(rest, method));
        let room = usize::from(options.width()).saturating_sub(used).max(1);
        answer = format::cut(&answer, room, glyphs.more, method);
    }
    let mut pieces = vec![
        (glyphs.prompt.to_owned(), format::Piece::Mark.tone()),
        (" ".to_owned(), Tone::Plain),
        (answer, format::Piece::Reply.tone()),
    ];
    if let Some(rest) = rest {
        pieces.push((rest, Tone::Dim));
    }
    text.push_str(&piece_rows(&pieces, options));
    text
}
