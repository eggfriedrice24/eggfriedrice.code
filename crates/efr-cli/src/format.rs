//! Text that the CLI writes itself: its own styled lines, one-line summaries of tool
//! calls, and the `status` and `history` listings. Markdown goes through `efr-render`;
//! everything here is plain lines.
//!
//! Text that comes from the daemon or the model (titles, summaries, error messages,
//! prompts) goes through [`one_line`] or [`lines`] first, so an escape sequence in it
//! cannot drive the terminal.

use std::borrow::Cow;
use std::path::Path;
use std::time::Duration;

use efr_protocol::{ApprovalDecision, Origin};
use efr_render::{Attrs, ColourMode, RenderOptions, Role, WidthMethod, text_width};
pub(crate) use efr_stdx::text::elapsed;
use efr_stdx::text::{is_format, span};
use jiff::Timestamp;
use jiff::tz::TimeZone;
use serde_json::Value;
use unicode_segmentation::{Graphemes, UnicodeSegmentation as _};

pub(crate) mod accounts;
pub(crate) mod always;
pub(crate) mod attach;
mod call;
pub(crate) mod card;
pub(crate) mod changes;
pub(crate) mod context;
pub(crate) mod context_report;
pub(crate) mod delete;
pub(crate) mod ending;
pub(crate) mod fold;
pub(crate) mod full;
pub(crate) mod groups;
pub(crate) mod hidden_shell;
pub(crate) mod jobs;
pub(crate) mod patch;
pub(crate) mod resume;
pub(crate) mod route;
pub(crate) mod sandbox;
pub(crate) mod search;
pub(crate) mod status;
pub(crate) mod web;

pub(crate) use call::{
    Bases, CallText, CommandRow, EDIT_TOOL, Label, RowEnd, SHELL_TOOL, ScratchDir, WRITE_TOOL,
    call_text, columns, command_line, command_lines, numbered_lines, refused, run_heading,
    tool_result, wrap_command, wrap_spans,
};
pub(crate) use ending::{CACHE_SHOWN_FROM, usage_line};
pub(crate) use status::{
    StatusView, config_error, config_error_place, conversations, reloaded, status,
};
// NOTE: only tests name these from outside their files.
#[cfg(test)]
pub(crate) use call::{WORD_MARK, WRAP_MARK};
#[cfg(test)]
use call::{push_span, runs};

/// How a piece of one of the CLI's own lines looks. Every tone but `Plain` and `Bold`
/// is a colour role of `efr-render` with the attributes it adds
/// ([`Tone::look`]), so the palette decides its colour; [`paint`] paints it through
/// `RenderOptions::paint_with`. The tones after `Accent` are the ones of the design's
/// legend (`TM-Legend`): a slice paints a mark, a badge or a value with them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    /// As it is: plain fact lines.
    Plain,
    /// Bold (SGR 1): the user's own prompt, the keys of a question.
    Bold,
    /// The `muted` role: notes about the turn.
    Dim,
    /// The `warning` role: something waits for the user, or needs their care.
    Attention,
    /// The `error` role: a failure, such as a failed exit code.
    Failure,
    /// The `success` role: a call that went well, an allowed question.
    Success,
    /// The `code` role: what a call runs.
    Code,
    /// The `accent` role: the mark at the start of a call.
    Accent,
    /// The `text` role: a value next to a muted label, the command of a failed call, the
    /// path of an edit, the sentence of an event line.
    Text,
    /// The `text` role in bold: the title of a conversation, a steer after the model
    /// read it.
    TextBold,
    /// The `text` role in italic: the purpose in the label of a real error.
    TextItalic,
    /// The `error` role in bold: the mark of a failed call, `✗ failed`, `efr:` before
    /// an error.
    FailureBold,
    /// The `warning` role in bold: the title of a question and its keys, the `?` of a
    /// command that waits for input.
    AttentionBold,
    /// The `link` role: a page of web search, underlined also without colour.
    Link,
    /// The badge of a question, ` ? `: the `warning` role in reverse video and bold.
    /// Without colour it is bold alone (TM-Questions frame 10: "the badge becomes bold
    /// ?").
    Badge,
    /// The `muted` role in italic: a purpose, a lane note, the title of a thought (the
    /// Lanes build). Without colour it is dim and italic.
    DimItalic,
}

/// A piece of text with its tone, as a row is built before it is painted. Not the same
/// thing as [`Piece`], which names a part of a row of the design.
pub(crate) type Painted = (String, Tone);

/// The painted pieces of a row or a line, in order.
pub(crate) type Pieces = Vec<Painted>;

impl Tone {
    /// The colour role of the tone and the attributes it adds to it, when it has a
    /// role.
    fn look(self) -> Option<(Role, Attrs)> {
        match self {
            Tone::Plain | Tone::Bold => None,
            Tone::Dim => Some((Role::Muted, Attrs::NONE)),
            Tone::Attention => Some((Role::Warning, Attrs::NONE)),
            Tone::Failure => Some((Role::Error, Attrs::NONE)),
            Tone::Success => Some((Role::Success, Attrs::NONE)),
            Tone::Code => Some((Role::Code, Attrs::NONE)),
            Tone::Accent => Some((Role::Accent, Attrs::NONE)),
            Tone::Text => Some((Role::Text, Attrs::NONE)),
            Tone::TextBold => Some((Role::Text, Attrs::BOLD)),
            Tone::TextItalic => Some((Role::Text, Attrs::ITALIC)),
            Tone::FailureBold => Some((Role::Error, Attrs::BOLD)),
            Tone::AttentionBold => Some((Role::Warning, Attrs::BOLD)),
            Tone::Link => Some((Role::Link, Attrs::NONE)),
            Tone::Badge => Some((Role::Warning, Attrs::BADGE)),
            Tone::DimItalic => Some((Role::Muted, Attrs::ITALIC)),
        }
    }
}

/// The pieces of the rows of a turn in the Lanes build (r016), each with its tone: the
/// table of the depths. The role gives the colour; without colour a role keeps what
/// `efr-render` gives it in place of one (muted is dim; accent, warning and error are
/// bold).
///
/// | Piece | Tone | Role | Always | Without colour |
/// |---|---|---|---|---|
/// | `●` of an answer | `Accent` | accent | | bold |
/// | a row of work: label, items, fact, time, `ctx`, the command row, the done row, the `ctrl+o` header, the job rows, the thought row, the `$ ` of a failed `$ cmd` | `Dim` | muted | | dim |
/// | a purpose (a label, a fold item, also of a refusal), a lane note, the title of a thought | `DimItalic` | muted | italic | dim, italic |
/// | `✓` | `Success` | success | | plain |
/// | `✗` of a real error | `FailureBold` | error | bold | bold |
/// | the label of a real error (a purpose in italic) | `Text`, `TextItalic` | text | | |
/// | `exit N` of a real error | `Failure` | error | | bold |
/// | ` · time` and the 3 lines of a real error | `Dim` | muted | | dim |
/// | `✗` of a quiet probe and its `exit N` | `Dim` | muted | | dim |
/// | `(exit N)` in a fold, `!` and `refused · reason` | `Attention` | warning | | bold |
/// | `?` of a question, `›` of an answer or a steer | `Accent` | accent | | bold |
/// | the question | `Text` | text | | |
/// | your answer or steer | `TextBold` | text | bold | bold |
/// | `N files changed` of the changes row | `Text` | text | | |
/// | the rows of a diff | the diff roles of today | | | as today |
///
/// The boards LN5 and LN6 win over the table of the plan where they differ: `✓` is
/// plain without colour (not dim, D33), `exit N` of a real error is in the error role
/// and its time and its lines are muted, the label of a refusal is a purpose, and the
/// count of the changes row is in the text role.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece {
    /// `●` at the start of an answer.
    Answer,
    /// A row of work and its parts.
    Work,
    /// A purpose, a lane note or the title of a thought.
    Purpose,
    /// `✓` of a call or a turn that went well.
    Done,
    /// `✗` of a real error.
    Failed,
    /// The label of a real error that is no purpose.
    FailedLabel,
    /// The purpose of a real error.
    FailedPurpose,
    /// `exit N` of a real error.
    FailedExit,
    /// `✗` and `exit N` of a quiet probe.
    Probe,
    /// `(exit N)` in a fold, `!` of a refusal and `refused · reason`.
    Warning,
    /// `?` of a question and `›` of an answer or a steer.
    Mark,
    /// The text of a question and the count of the changes row.
    Text,
    /// Your answer or steer.
    Reply,
}

impl Piece {
    /// The tone of the piece.
    pub(crate) const fn tone(self) -> Tone {
        match self {
            Piece::Answer | Piece::Mark => Tone::Accent,
            Piece::Work | Piece::Probe => Tone::Dim,
            Piece::Purpose => Tone::DimItalic,
            Piece::Done => Tone::Success,
            Piece::Failed => Tone::FailureBold,
            Piece::FailedLabel | Piece::Text => Tone::Text,
            Piece::FailedPurpose => Tone::TextItalic,
            Piece::FailedExit => Tone::Failure,
            Piece::Warning => Tone::Attention,
            Piece::Reply => Tone::TextBold,
        }
    }
}

/// The kinds of blocks a reply or a transcript is made of.
///
/// The kinds up to `Answer` are today's; the last three are the design's
/// (`DECISIONS.md` and the Calls, LongTurn and Endings boards). A slice moves its blocks
/// to the design's kinds when it builds their new look: a call row, an answer line, a
/// notice, a thought row and an event line become `Row`, a steer in scrollback becomes
/// `Steer`, the stop reason, the changes line and the outcome line become `End`, and an
/// assistant message is `Message` in both rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Block {
    /// The user's prompt.
    Prompt,
    /// An assistant message: prose.
    Message,
    /// A dim note: an answer line, a steer, the end of a turn.
    Note,
    /// A tool call: its command, its output's tail and its result.
    Call,
    /// A question: an approval or the quarantine question.
    Question,
    /// The answer that takes the place of a question about a call of this turn, such as
    /// "allowed" or "denied": the rows of the call follow it at once.
    Settled,
    /// Any other answer that takes a question's place.
    Answer,
    /// One row of the design: a call row with what stands under it, an answer line, a
    /// notice, a thought row or an event line. No blank line stands between two rows,
    /// and one between rows and prose.
    Row,
    /// The user's steer after the model read it, `› text`: one blank line above it and
    /// one below.
    Steer,
    /// A line of the end of a turn: the stop reason, the changes line and the outcome
    /// line. One blank line stands before the first, none between them.
    End,
}

impl Block {
    /// True for the kinds of the design's rules.
    fn designed(self) -> bool {
        matches!(self, Block::Row | Block::Steer | Block::End)
    }

    /// True for a block of the work of a turn, which a terminal shows in the lane,
    /// [`LANE`] columns in: a call and what stands under it, a note, the line of a
    /// verdict and the end rows. The prompt, prose, a steer, a question and the line of
    /// its answer stand at column 0 (the view writes that line with no lane, also when
    /// it is a `Settled` block).
    pub(crate) fn work(self) -> bool {
        matches!(self, Block::Note | Block::Call | Block::Settled | Block::Row | Block::End)
    }
}

/// Separates blocks by a blank line, except consecutive notes, which read as one
/// group, the answer right after the question it answers, the call right after the
/// answer that settled it, and the line of what an `a` answer saved right after that
/// answer.
///
/// When either block is of a kind of the design (`Row`, `Steer`, `End`), the design's
/// rules decide instead ([`Spacing::designed`]): no blank line between two rows (today's
/// `Note`, `Call`, `Settled` and `Answer` count as rows there), one between rows and
/// prose, one above and one below a steer, one before the end lines and none between
/// them, none after the prompt line, and one above a question card.
#[derive(Debug, Default)]
pub(crate) struct Spacing {
    last: Option<Block>,
    /// The prompt line stands right above, on a terminal: the first block gets one
    /// blank line under it (the Lanes build).
    prompt: bool,
}

impl Spacing {
    /// Under the prompt line on a terminal: one blank line stands before the first
    /// block, whatever its kind.
    pub(crate) fn under_prompt() -> Self {
        Spacing { prompt: true, ..Spacing::default() }
    }

    /// What to write before a block of `kind`.
    pub(crate) fn before(&mut self, kind: Block) -> &'static str {
        let separator = self.peek(kind);
        self.set_last(kind);
        separator
    }

    /// Takes a block of `kind` as the last one, with nothing written before it: for
    /// blocks that went out with their own spacing, so the next block is spaced after
    /// them.
    pub(crate) fn set_last(&mut self, kind: Block) {
        self.last = Some(kind);
    }

    /// True when the last block is a row of the design (a call row with what stands
    /// under it, an answer line, a notice): prose after it gets a blank line.
    pub(crate) fn after_row(&self) -> bool {
        matches!(
            self.last,
            Some(Block::Note | Block::Call | Block::Settled | Block::Answer | Block::Row)
        )
    }

    /// True while no block stands under the prompt line: the next block gets the blank
    /// line under it.
    pub(crate) fn fresh(&self) -> bool {
        self.prompt && self.last.is_none()
    }

    /// What [`before`](Self::before) would write before a block of `kind`, for a block
    /// that shows in the live zone before it is written.
    pub(crate) fn peek(&self, kind: Block) -> &'static str {
        if self.prompt && self.last.is_none() {
            return "\n";
        }
        if kind.designed() || self.last.is_some_and(Block::designed) {
            return Spacing::designed(self.last, kind);
        }
        match (self.last, kind) {
            (None, _)
            | (Some(Block::Note), Block::Note)
            | (Some(Block::Question), Block::Settled | Block::Answer)
            | (Some(Block::Settled), Block::Call | Block::Settled) => "",
            _ => "\n",
        }
    }

    /// The design's rule for a block of `kind` after one of `last`.
    fn designed(last: Option<Block>, kind: Block) -> &'static str {
        /// What a block is for the design's rules.
        #[derive(PartialEq)]
        enum Class {
            Prompt,
            Prose,
            Row,
            Steer,
            End,
            Question,
        }
        let class = |block: Block| match block {
            Block::Prompt => Class::Prompt,
            Block::Message => Class::Prose,
            Block::Note | Block::Call | Block::Settled | Block::Answer | Block::Row => Class::Row,
            Block::Steer => Class::Steer,
            Block::End => Class::End,
            Block::Question => Class::Question,
        };
        let Some(last) = last else { return "" };
        match (class(last), class(kind)) {
            (Class::Prompt, _) => "",
            (_, Class::Steer) | (Class::Steer, _) => "\n",
            (Class::End, Class::End) => "",
            (_, Class::End) => "\n",
            (Class::Row, Class::Row) => "",
            // NOTE: the answer takes the place of the card, so it stands where the card
            // stood, after the empty row above it.
            (Class::Question, Class::Row) => "",
            _ => "\n",
        }
    }
}

/// `text` styled as `tone` when the output is a terminal, plain otherwise. The text is
/// written as it is: callers pass text that is already safe.
pub(crate) fn paint(text: &str, tone: Tone, options: &RenderOptions) -> String {
    if !options.is_terminal() || text.is_empty() {
        return text.to_owned();
    }
    match tone.look() {
        // NOTE: reverse video of nothing but the terminal's own colours is a block;
        // without colour the badge is a bold `?`, as the design draws it.
        Some((role, _)) if tone == Tone::Badge && options.colour() == ColourMode::None => {
            options.paint_with(role, Attrs::BOLD, text)
        }
        Some((role, attrs)) => options.paint_with(role, attrs, text),
        // NOTE: bold with no role, so a palette that sets `text` does not colour the
        // user's own prompt.
        None if tone == Tone::Bold => format!("\x1b[1m{text}\x1b[0m"),
        None => text.to_owned(),
    }
}

/// `options` with no width that a row could be cut to: for a finished row that a live
/// layout drew at the width, such as a question's card that goes to the scrollback, and
/// for the lines of a diff. A finished row does not depend on the width of the window
/// (TM-Narrow), so nothing in it is cut or wrapped by efr. Only for efr's own rows:
/// Markdown keeps the real width, which a table and a rule take.
pub(crate) fn unbounded(options: &RenderOptions) -> RenderOptions {
    options.clone().with_width(u16::MAX)
}

/// One of the CLI's own lines of `spans`, with its newline: painted on a terminal,
/// plain elsewhere. It is one logical line, never cut for the width (TM-Narrow): a line
/// wider than the screen wraps where the terminal wraps it, and again when the window
/// changes.
pub(crate) fn own_line(spans: &[(String, Tone)], options: &RenderOptions) -> String {
    let mut line = String::new();
    paint_pieces(&mut line, spans, options);
    line.push('\n');
    line
}

/// Paints `pieces` onto `out`, each in its tone, with the pieces next to each other
/// that have the same tone painted as one, so the row has no SGR that changes nothing.
pub(crate) fn paint_pieces(out: &mut String, pieces: &[(String, Tone)], options: &RenderOptions) {
    let mut run: Option<(String, Tone)> = None;
    for (text, tone) in pieces {
        match &mut run {
            Some((joined, last)) if last == tone => joined.push_str(text),
            _ => {
                if let Some((joined, last)) = run.replace((text.clone(), *tone)) {
                    out.push_str(&paint(&joined, last, options));
                }
            }
        }
    }
    if let Some((joined, last)) = run {
        out.push_str(&paint(&joined, last, options));
    }
}

/// The words of `text`, Markdown that a model wrote, on one line and safe to print,
/// without the marks of Markdown: no backtick, no `*` of emphasis at the limits of a
/// word ([`without_stars`]), and no mark of a heading, a quote or a list item at the
/// start of a line. The text between backticks stays as it is, such as `*.rs`, and so
/// does a `*` or a `_` inside a word, such as `__init__.py`: the words keep what the
/// model said.
pub(crate) fn markdown_words(text: &str) -> String {
    let mut out = String::new();
    // True while the words are inside a code span: a span can hold spaces.
    let mut in_code = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        for word in unmarked(line).split_whitespace() {
            let unstarred = if in_code { word.to_owned() } else { without_stars(word) };
            in_code ^= word.matches('`').count() % 2 == 1;
            let word = unstarred.replace('`', "");
            if word.is_empty() {
                continue;
            }
            if !out.is_empty() {
                out.push(' ');
            }
            out.push_str(&one_line(&word));
        }
        // NOTE: a code span ends with its line.
        in_code = false;
    }
    out
}

/// `word` without the `*` marks of emphasis at its limits, such as `bold,` for
/// `**bold**,`: a run of `*` at its start (after an opening bracket or quote) that a
/// letter, a digit or a backtick follows, and a run at its end (before closing
/// punctuation) after a letter, a digit, a backtick or closing punctuation. A lone `*`
/// (`a * b`), a glob (`*.rs`, `src/*`) and a `*` inside a word stay.
fn without_stars(word: &str) -> String {
    let opening = |c: char| matches!(c, '(' | '[' | '"' | '\'');
    let closing = |c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '"' | '\'');
    let lead = &word[..word.len() - word.trim_start_matches(opening).len()];
    let rest = &word[lead.len()..];
    let body = rest.trim_end_matches(closing);
    let tail = &rest[body.len()..];
    let opened = body.trim_start_matches('*');
    let opens = opened.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '`');
    let body = if opened.len() < body.len() && opens { opened } else { body };
    let closed = body.trim_end_matches('*');
    let closes =
        closed.chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '`' || closing(c));
    let body = if closed.len() < body.len() && closes { closed } else { body };
    format!("{lead}{body}{tail}")
}

/// `line` without the mark of a heading, a quote or a list item at its start.
fn unmarked(line: &str) -> &str {
    let Some((mark, rest)) = line.split_once(char::is_whitespace) else {
        return line;
    };
    let heading = !mark.is_empty() && mark.len() <= 6 && mark.chars().all(|c| c == '#');
    let numbered = mark
        .strip_suffix('.')
        .is_some_and(|digits| !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()));
    if heading || numbered || matches!(mark, ">" | "-" | "+" | "*") {
        rest.trim_start()
    } else {
        line
    }
}

/// `text` on one line and safe to print: newlines and tabs become spaces, other control
/// characters visible stand-ins.
pub(crate) fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            c => visible(c),
        })
        .collect()
}

/// What starts the line of an approval summary that names the parts of a command line
/// that ask, as the daemon writes it.
const ASKS_FOR: &str = "\nasks for: ";

/// What starts the first line of the summary of a question that full mode still asked
/// up to v0.0.16, such as a delete of `~`, as an older daemon writes it.
pub(crate) const FULL_ASKS: &str = "full mode still asks for this: ";

/// The first line of `summary` when it says what full mode still asks for, and the
/// rest of the summary after it; `None` for any other summary.
pub(crate) fn full_guard(summary: &str) -> Option<(&str, &str)> {
    if !summary.starts_with(FULL_ASKS) {
        return None;
    }
    Some(summary.split_once('\n').unwrap_or((summary, "")))
}

/// An approval summary as one line for the question and, when the daemon named them,
/// the parts of a command line that ask, as a line `asks for: hostnamectl, ...`. Both
/// are safe to print.
///
/// NOTE: the daemon escapes every other newline of a summary, and names a part only
/// with letters, digits, spaces and `._/:@%+,-`. A line with anything else is not
/// split off, so a file name with a newline in an older summary cannot pass for it.
pub(crate) fn approval_summary(summary: &str) -> (String, Option<String>) {
    let (first, asking) = split_summary(summary);
    (one_line(first), asking)
}

/// The summary without the line of the parts that ask, and that line.
fn split_summary(summary: &str) -> (&str, Option<String>) {
    let named = |c: char| {
        c.is_ascii_alphanumeric()
            || matches!(c, ' ' | '.' | '_' | '/' | ':' | '@' | '%' | '+' | ',' | '-')
    };
    match summary.rsplit_once(ASKS_FOR) {
        Some((first, parts)) if !parts.is_empty() && parts.chars().all(named) => {
            (first, Some(format!("asks for: {parts}")))
        }
        _ => (summary, None),
    }
}

/// What an approval question shows of the daemon's summary, as [`approval_summary`],
/// but with the lines of a command of several lines each on its own: `call` is the
/// tool and the command of the call, from its `tool_call_started`.
///
/// NOTE: the daemon writes the line as a quoted Rust string (`run "cd src\nls"`). Only
/// a summary with exactly that quote of the call's command as one of its parts gets
/// its lines; what the summary says besides the quote follows on a line of its own
/// after `also:`. The daemon puts the quote first, but an older one put a path first,
/// and `efr history` shows its summaries too. Any other summary shows as before.
pub(crate) fn approval_heading(
    summary: &str,
    call: Option<(&str, &str)>,
) -> (Vec<String>, Option<String>) {
    let (first, asking) = split_summary(summary);
    if let Some((tool, command)) = call
        && command_lines(command).len() > 1
        && let Some(subjects) = first.strip_prefix(&format!("{tool}: "))
        && let Some((before, after)) = around_quote(subjects, &format!("run {command:?}"))
    {
        let mut lines = run_heading(tool, command);
        let rest: Vec<&str> = [before.trim_end_matches("; ").trim(), after.trim()]
            .into_iter()
            .filter(|part| !part.is_empty())
            .collect();
        if !rest.is_empty() {
            lines.push(format!("also: {}", one_line(&rest.join("; "))));
        }
        return (lines, asking);
    }
    (vec![one_line(first)], asking)
}

/// What `subjects` says before and after `quote`, when `quote` is one of its parts:
/// at the start or after `; `, and at the end or before `;`.
fn around_quote<'a>(subjects: &'a str, quote: &str) -> Option<(&'a str, &'a str)> {
    subjects.match_indices(quote).find_map(|(at, _)| {
        let before = subjects.get(..at)?;
        let after = subjects.get(at + quote.len()..)?;
        let starts = before.is_empty() || before.ends_with("; ");
        let ends = after.is_empty() || after.starts_with(';');
        (starts && ends).then(|| (before, after.trim_start_matches(';')))
    })
}

/// The command of a shell call's input, if it has one.
pub(crate) fn command_of(input: &Value) -> Option<&str> {
    input.get("command").and_then(Value::as_str)
}

/// `text` safe to print as lines: newlines stay, tabs become a space, other control
/// characters and format characters visible stand-ins.
pub(crate) fn lines(text: &str) -> Cow<'_, str> {
    if !text.chars().any(|c| (c.is_control() && c != '\n') || is_format(c)) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(
        text.chars()
            .map(|c| match c {
                '\n' => '\n',
                '\t' => ' ',
                c => visible(c),
            })
            .collect(),
    )
}

/// A diff safe to print as it is, for a pipe: newlines and tabs stay, so a tool that
/// reads the diff can apply it, and other control characters and format characters
/// become visible stand-ins.
/// As [`one_line`], for words that a person or a model wrote, such as the query of a
/// web search: the zero-width joiner and non-joiner stay, because an emoji sequence and
/// the words of scripts such as Persian or Hindi need them, and neither moves the cursor
/// or turns the text around. Every other format character becomes `U+FFFD`.
pub(crate) fn one_line_words(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            '\n' | '\r' | '\t' => ' ',
            '\u{200c}' | '\u{200d}' => c,
            c => visible(c),
        })
        .collect()
}

pub(crate) fn diff_text(text: &str) -> Cow<'_, str> {
    let unsafe_char = |c: char| (c.is_control() && c != '\n' && c != '\t') || is_format(c);
    if !text.chars().any(unsafe_char) {
        return Cow::Borrowed(text);
    }
    Cow::Owned(text.chars().map(|c| if unsafe_char(c) { visible(c) } else { c }).collect())
}

/// A control character's visible stand-in, the same mapping `efr-render` uses, and
/// `U+FFFD` for a format character, which draws nothing or turns the text around it.
/// A model's reply in markdown keeps format characters, for the scripts that need
/// them.
fn visible(c: char) -> char {
    match c {
        '\u{0}'..='\u{1f}' => char::from_u32(0x2400 + u32::from(c)).unwrap_or('\u{fffd}'),
        '\u{7f}' => '\u{2421}',
        c if c.is_control() || is_format(c) => '\u{fffd}',
        c => c,
    }
}

/// `body` as a fenced markdown code block labelled `info`. The fence is longer than any
/// run of backticks in the body, so the body cannot close it early.
pub(crate) fn code_block(info: &str, body: &str) -> String {
    let mut longest = 0;
    let mut run = 0;
    for c in body.chars() {
        run = if c == '`' { run + 1 } else { 0 };
        longest = longest.max(run);
    }
    let fence = "`".repeat((longest + 1).max(3));
    let newline = if body.ends_with('\n') { "" } else { "\n" };
    format!("{fence}{info}\n{body}{newline}{fence}\n")
}

/// `text` cut to `columns` with `more` (the glyph of more text, `Glyphs::more`) at the
/// cut, as a terminal that counts widths by `method` shows it; whole when it fits. A
/// grapheme cluster is never cut in two.
pub(crate) fn cut(text: &str, columns: usize, more: &str, method: WidthMethod) -> String {
    if fits(text, columns, method) {
        return text.to_owned();
    }
    let mut out = start(text, columns.saturating_sub(text_width(more, method)), method);
    out.push_str(more);
    out
}

/// The start of `text` that takes at most `columns` columns, cut between two pieces
/// (code points or grapheme clusters, by `method`).
fn start(text: &str, columns: usize, method: WidthMethod) -> String {
    let mut out = String::new();
    let mut used = 0;
    for piece in pieces(text, method) {
        let w = text_width(piece, method);
        if used + w > columns {
            break;
        }
        out.push_str(piece);
        used += w;
    }
    out
}

/// The width of `text` when it takes at most `columns` columns, else `None`. It stops
/// at the first piece past `columns`, so a long text costs only what fits.
fn width_within(text: &str, columns: usize, method: WidthMethod) -> Option<usize> {
    let mut used = 0;
    for piece in pieces(text, method) {
        used += text_width(piece, method);
        if used > columns {
            return None;
        }
    }
    Some(used)
}

/// The column of the rows of work of a turn (the Lanes build, r016): its mark.
pub(crate) const LANE: usize = 2;
/// The column of what a row of work shows under it: the lines of an error, a diff.
pub(crate) const DETAIL: usize = 4;
/// The column of the command row under a row of work: `$ cmd`.
pub(crate) const COMMAND: usize = 6;
/// The widest row of a lane: a wider window keeps its rows at this width (D22).
pub(crate) const ROW_MAX: usize = 100;

/// The columns that a row of a lane can take: the width of the window up to
/// [`ROW_MAX`], less 1, so a row never ends in the last column (D22).
pub(crate) fn row_room(options: &RenderOptions) -> usize {
    usize::from(options.width()).min(ROW_MAX).saturating_sub(1)
}

/// The columns that the text of a row of work can take from its mark on, for the
/// options of the lane, whose width is the window's less [`LANE`]: the room of
/// [`row_room`] after the lane. Off a terminal a row is never cut (D18): no limit.
pub(crate) fn lane_room(options: &RenderOptions) -> usize {
    if options.is_terminal() { row_room(options).min(ROW_MAX - LANE - 1) } else { usize::MAX }
}

/// The widest text of a row of work, from its mark on, that stays whole: a row that
/// fits the window (at most [`ROW_MAX`] columns) is not cut, as the row of 60 columns
/// `! enable rex and check that it runs  refused · session bus` of `rex-60`; a wider
/// one is cut at [`lane_room`], so a cut row never ends in the last column (D22,
/// finding 13). Off a terminal: no limit.
pub(crate) fn lane_fit(options: &RenderOptions) -> usize {
    lane_room(options).saturating_add(1)
}

/// The options of the rows of work at `width` columns: on a terminal the rows stand
/// [`LANE`] columns in, so their text has the width less the lane. Off a terminal no
/// lane stands (D18).
pub(crate) fn lane_options(options: &RenderOptions) -> RenderOptions {
    if options.is_terminal() {
        let lane = u16::try_from(LANE).unwrap_or(u16::MAX);
        options.clone().with_width(options.width().saturating_sub(lane).max(1))
    } else {
        options.clone()
    }
}

/// `text` cut after the last whole word that fits in `room` columns with `more` after
/// it, such as `$ which rex; systemctl --user…`; whole when it fits. The spaces before
/// the cut go. When not even the first word fits, the cut of [`cut`].
pub(crate) fn cut_words(text: &str, room: usize, more: &str, method: WidthMethod) -> String {
    words_cut(text, room, more, method, false).unwrap_or_else(|| cut(text, room, more, method))
}

/// `text` cut after the last whole word that fits in `room` columns with `more` after
/// it, as [`cut_words`] cuts it; with `paths`, a `/` also ends a word, so a path keeps
/// its first directories, such as `FAIL src/…` (LN7-Notices 5). Whole when it fits;
/// `None` when not even the first word fits.
pub(crate) fn words_cut(
    text: &str,
    room: usize,
    more: &str,
    method: WidthMethod,
    paths: bool,
) -> Option<String> {
    if fits(text, room, method) {
        return Some(text.to_owned());
    }
    let left = room.saturating_sub(text_width(more, method));
    let ends = text.char_indices().filter_map(|(at, c)| match c {
        ' ' => Some(at),
        '/' if paths => Some(at + 1),
        _ => None,
    });
    let mut end = None;
    for at in ends {
        let words = text[..at].trim_end();
        if words.is_empty() {
            continue;
        }
        if !fits(words, left, method) {
            break;
        }
        end = Some(words);
    }
    end.map(|words| format!("{words}{more}"))
}

/// `text` cut in the middle to `room` columns: its start, `more`, then its last
/// `keep_end` columns, such as `panicked at crates/efr-daemon/s…rn/tests.rs:212:9:`;
/// whole when it fits. A space at the end of the start goes, so no space stands before
/// `more`. With no room for `keep_end`, the cut of [`cut`].
pub(crate) fn cut_middle(
    text: &str,
    room: usize,
    keep_end: usize,
    more: &str,
    method: WidthMethod,
) -> String {
    if fits(text, room, method) {
        return text.to_owned();
    }
    let more_width = text_width(more, method);
    let Some(first) = room.checked_sub(more_width + keep_end).filter(|first| *first > 0) else {
        return cut(text, room, more, method);
    };
    let all: Vec<&str> = pieces(text, method).collect();
    let mut from = all.len();
    let mut used = 0;
    while let Some(piece) = from.checked_sub(1).and_then(|at| all.get(at)) {
        let w = text_width(piece, method);
        if used + w > keep_end {
            break;
        }
        used += w;
        from -= 1;
    }
    let head = start(text, first, method);
    let head = head.strip_suffix(' ').unwrap_or(&head);
    format!("{head}{more}{}", all.get(from..).unwrap_or_default().concat())
}

/// `text` cut in its middle at its words to `room` columns: its last words in at most
/// half of the room after `more`, and before `more` as many of its first words as fit,
/// such as `fix the…test` for `fix the proxy test` in 12 columns. Whole when it fits;
/// the cut of [`cut_middle`] when a side keeps no whole word.
pub(crate) fn cut_middle_words(text: &str, room: usize, more: &str, method: WidthMethod) -> String {
    if fits(text, room, method) {
        return text.to_owned();
    }
    let left = room.saturating_sub(text_width(more, method));
    let end = left / 2;
    let tail = text
        .char_indices()
        .filter(|(_, c)| *c == ' ')
        .map(|(at, _)| &text[at + 1..])
        .find(|tail| !tail.is_empty() && fits(tail, end, method));
    let head = tail.and_then(|tail| {
        let head = words_cut(text, left - text_width(tail, method), "", method, false)?;
        Some(format!("{head}{more}{tail}"))
    });
    head.unwrap_or_else(|| cut_middle(text, room, end, more, method))
}

/// A command cut in its middle to `room` columns, as [`cut_middle`] cuts it, with 3/5
/// of what stays from its start and the rest from its end: the program, then the
/// target, such as `sudo rm -rf --no-p…stem "$HOME"/` (LN8-Refusals 2). Whole when it
/// fits.
pub(crate) fn cut_command(command: &str, room: usize, more: &str, method: WidthMethod) -> String {
    let kept = room.saturating_sub(text_width(more, method));
    cut_middle(command, room, kept - kept * 3 / 5, more, method)
}

/// `text` with its first path of 3 parts or more cut in its middle at a `/` to fit
/// `room` columns: the first part of the path, `more` in place of the directories after
/// it, and as many of its last parts as fit, such as `write ~/…/applications/imv.desktop`
/// for `write ~/.local/share/applications/imv.desktop`. Whole when it fits; the cut of
/// [`cut`] when no such path fits.
pub(crate) fn cut_path_middle(text: &str, room: usize, more: &str, method: WidthMethod) -> String {
    if fits(text, room, method) {
        return text.to_owned();
    }
    path_cut(text, room, more, method).unwrap_or_else(|| cut(text, room, more, method))
}

/// `text` with its first path of 3 parts or more cut in its middle, as
/// [`cut_path_middle`] cuts it, when that fits `room` columns; `None` when `text` has
/// no such path or no cut of it fits.
pub(crate) fn path_cut(text: &str, room: usize, more: &str, method: WidthMethod) -> Option<String> {
    let mut at = 0;
    for word in text.split(' ') {
        let parts: Vec<&str> = word.split('/').collect();
        if parts.len() >= 3 {
            let (before, after) = (&text[..at], &text[at + word.len()..]);
            return (1..parts.len() - 1).rev().find_map(|kept| {
                let last = parts[parts.len() - kept..].join("/");
                let shown = format!("{before}{}/{more}/{last}{after}", parts[0]);
                fits(&shown, room, method).then_some(shown)
            });
        }
        at += word.len() + 1;
    }
    None
}

/// The rows of a greedy word wrap of `text`, at most `limit` of them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wrapped {
    /// The rows, each without the indent of its column.
    pub(crate) rows: Vec<String>,
    /// True when text is left after the last row, because the wrap stopped at `limit`.
    pub(crate) rest: bool,
}

/// `text` wrapped at its spaces (D24): the first row has `room` columns, and each next
/// row starts at column `hang` of that room, so it has `room - hang` columns; a caller
/// puts `hang` spaces before it. A word wider than a row breaks inside, between two
/// pieces; the spaces at a break go, and the spaces inside a row stay. The wrap stops
/// after `limit` rows, so a caller that shows 4 rows wraps only 4.
pub(crate) fn wrap_words(
    text: &str,
    room: usize,
    hang: usize,
    limit: usize,
    method: WidthMethod,
) -> Wrapped {
    if limit == 0 {
        return Wrapped { rows: Vec::new(), rest: !text.trim().is_empty() };
    }
    let next_room = room.saturating_sub(hang).max(1);
    let mut rows: Vec<String> = Vec::new();
    // NOTE: the spaces before the first word are the indent of the first row: they stay.
    let words = text.trim_start_matches(' ');
    let mut row = text[..text.len() - words.len()].to_owned();
    let mut used = text_width(&row, method);
    // True when the row holds a word, so a word that does not fit goes to the next row.
    let mut has_word = false;
    let mut gap = "";
    let mut rest = words.trim_end_matches(' ');
    while !rest.is_empty() {
        let row_room = if rows.is_empty() { room } else { next_room };
        let (word, after) = rest.split_at(rest.find(' ').unwrap_or(rest.len()));
        // NOTE: the width of a long word counts only up to the room, so a command of
        // 100 KB with no space costs its 4 rows, not its whole length.
        let room_left = row_room.saturating_sub(used);
        let width = width_within(gap, room_left, method)
            .and_then(|gap| width_within(word, room_left - gap, method).map(|word| gap + word));
        if let Some(width) = width {
            row.push_str(gap);
            row.push_str(word);
            used += width;
            has_word = true;
            let after_gap = after.trim_start_matches(' ');
            gap = &after[..after.len() - after_gap.len()];
            rest = after_gap;
            continue;
        }
        if !has_word {
            // A word wider than a whole row breaks inside it, after at least one piece.
            let mut head = start(word, row_room.saturating_sub(used), method);
            if head.is_empty() {
                head = pieces(word, method).next().unwrap_or_default().to_owned();
            }
            row.push_str(&head);
            rest = &rest[head.len()..];
        }
        rows.push(std::mem::take(&mut row));
        used = 0;
        has_word = false;
        gap = "";
        if rows.len() == limit {
            return Wrapped { rows, rest: true };
        }
    }
    if has_word {
        rows.push(row);
    }
    Wrapped { rows, rest: false }
}

/// The columns that each next row of a dim line that wraps whole, such as the trace of
/// the sandbox or a reason of the reviewer, stands further in than its first row.
pub(crate) const DIM_HANG: usize = 2;

/// All of the dim line `text` in the lane of `options`, after `taken` columns: whole
/// when it fits as a row that stays whole ([`lane_fit`]), else wrapped at its words in
/// [`lane_room`] ([`wrap_words`]), so a wrapped row never ends in the last column
/// (D22). Each next row stands [`DIM_HANG`] columns further in than the first row.
pub(crate) fn wrap_dim(text: &str, taken: usize, options: &RenderOptions) -> Vec<String> {
    let method = options.width_method();
    if fits(text, lane_fit(options).saturating_sub(taken).max(1), method) {
        return vec![text.to_owned()];
    }
    let room = lane_room(options).saturating_sub(taken).max(1);
    let rows = wrap_words(text, room, DIM_HANG, usize::MAX, method).rows.into_iter();
    let spaces = " ".repeat(DIM_HANG);
    rows.enumerate().map(|(at, row)| if at == 0 { row } else { format!("{spaces}{row}") }).collect()
}

/// Each row of `rows` after `indent` spaces, such as the rows under a row of a lane;
/// an empty row stays empty. A row that starts on a background, such as a row of a
/// diff on its tint (`patch::push_tinted`), keeps it under the spaces too: the tint
/// starts at column 0, as LN5-Imv draws it.
pub(crate) fn lane_rows(rows: &str, indent: usize) -> String {
    let indent = " ".repeat(indent);
    rows.split_inclusive('\n')
        .map(|row| {
            if row == "\n" {
                return row.to_owned();
            }
            let at = leading_background(row).unwrap_or(0);
            format!("{}{indent}{}", &row[..at], &row[at..])
        })
        .collect()
}

/// The end of the SGR sequence at the start of `row` when it sets a background, such
/// as `ESC [48;2;25;44;23m`; `None` for another start.
fn leading_background(row: &str) -> Option<usize> {
    let params = row.strip_prefix("\x1b[")?;
    let end = params.find('m')?;
    let params = &params[..end];
    if !params.bytes().all(|byte| byte.is_ascii_digit() || byte == b';') {
        return None;
    }
    let background = params
        .split(';')
        .next()
        .is_some_and(|first| matches!(first.parse::<u8>(), Ok(40..=48 | 100..=107)));
    background.then_some(2 + end + 1)
}

/// `text` with each path below the home directory `home` written with `~`, such as
/// `write ~/notes.txt (user data)` for `write /home/u/notes.txt (user data)`. A path
/// that only starts with the same letters, such as `/home/user2`, stays (D25).
pub(crate) fn tilde_in(text: &str, home: &Path) -> String {
    let home = home.display().to_string();
    if home.is_empty() || home == "/" {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(&home) {
        let (before, from) = rest.split_at(at);
        let after = &from[home.len()..];
        // A path starts the text, or stands after a space, a quote or a bracket.
        let starts = before
            .chars()
            .next_back()
            .or_else(|| out.chars().next_back())
            .is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '\'' | '"' | '=' | ':'));
        // The home directory itself, or a path below it.
        let ends = after.chars().next().is_none_or(|c| {
            c == '/' || c.is_whitespace() || matches!(c, ')' | '\'' | '"' | ',' | ';' | ':')
        });
        out.push_str(before);
        out.push_str(if starts && ends { "~" } else { &home });
        rest = after;
    }
    out.push_str(rest);
    out
}

/// The width of `pieces`.
pub(crate) fn pieces_width(pieces: &[(String, Tone)], method: WidthMethod) -> usize {
    pieces.iter().map(|(text, _)| text_width(text, method)).sum()
}

/// `pieces` cut to `columns` from the end, with `more` at the cut; the first piece
/// keeps at least one character. A piece of spaces at the end goes.
pub(crate) fn cut_pieces(
    pieces: &[(String, Tone)],
    columns: usize,
    more: &str,
    method: WidthMethod,
) -> Vec<(String, Tone)> {
    cut_pieces_by(pieces, columns, more, method, cut)
}

/// [`cut_pieces`] with the cut of [`cut_words`] (D23): the piece at the cut ends after
/// its last whole word that fits, for a command row, a purpose or a programs label.
pub(crate) fn cut_pieces_at_words(
    pieces: &[(String, Tone)],
    columns: usize,
    more: &str,
    method: WidthMethod,
) -> Vec<(String, Tone)> {
    cut_pieces_by(pieces, columns, more, method, cut_words)
}

/// [`cut_pieces`] with `cut_one` as the cut of the piece at the cut.
fn cut_pieces_by(
    pieces: &[(String, Tone)],
    columns: usize,
    more: &str,
    method: WidthMethod,
    cut_one: fn(&str, usize, &str, WidthMethod) -> String,
) -> Vec<(String, Tone)> {
    if pieces_width(pieces, method) <= columns {
        return pieces.to_vec();
    }
    let mut out = Vec::new();
    let mut left = columns;
    for (at, (text, tone)) in pieces.iter().enumerate() {
        let width = text_width(text, method);
        if width < left {
            out.push((text.clone(), *tone));
            left -= width;
            continue;
        }
        // NOTE: a piece that fills the room that is left keeps the mark when text follows
        // it, so the row never hides that it lost words. With `more` after it the piece
        // no longer fits, so `cut_one` cuts it and puts the mark at its end.
        let lost = pieces[at + 1..].iter().any(|(text, _)| !text.trim().is_empty());
        let cut = if width == left && lost {
            cut_one(&format!("{text}{more}"), left, more, method)
        } else {
            cut_one(text, left, more, method)
        };
        if !cut.trim().is_empty() {
            out.push((cut, *tone));
        }
        break;
    }
    // A note gap at the end shows nothing.
    while out.last().is_some_and(|(text, _)| text.trim().is_empty()) {
        out.pop();
    }
    out
}

/// The pieces a terminal that counts by `method` gives a width each: code points, or
/// grapheme clusters. They come one at a time, so a caller that stops at a full row
/// does not cut the rest of the text.
fn pieces(text: &str, method: WidthMethod) -> TextPieces<'_> {
    match method {
        WidthMethod::Grapheme => TextPieces::Clusters(text.graphemes(true)),
        _ => TextPieces::CodePoints(text),
    }
}

/// The iterator of [`pieces`].
enum TextPieces<'a> {
    /// The text that is left, cut one code point at a time.
    CodePoints(&'a str),
    Clusters(Graphemes<'a>),
}

impl<'a> Iterator for TextPieces<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        match self {
            TextPieces::CodePoints(left) => {
                let c = left.chars().next()?;
                let (piece, after) = left.split_at(c.len_utf8());
                *left = after;
                Some(piece)
            }
            TextPieces::Clusters(clusters) => clusters.next(),
        }
    }
}

/// True when `text` takes at most `columns` columns on a terminal that counts by
/// `method`. The count stops at the first piece past them, so a long text costs only
/// the start of it.
pub(crate) fn fits(text: &str, columns: usize, method: WidthMethod) -> bool {
    width_within(text, columns, method).is_some()
}

/// The width below which a row of the CLI takes its short form: the accounts and the
/// scratch row of `efr status` (TM-Accounts 9), and the row of a turn that only moved
/// refs (LN7-Ends at 60).
pub(crate) const NARROW: u16 = 80;

/// True when the output is a terminal narrower than [`NARROW`], for the rows of
/// `efr status`: output that is no terminal gets their long form.
pub(crate) fn narrow(options: &RenderOptions) -> bool {
    options.is_terminal() && options.width() < NARROW
}

/// True when the answer runs the call: a "yes", also with an always rule.
pub(crate) fn allows(decision: ApprovalDecision) -> bool {
    matches!(decision, ApprovalDecision::Allow | ApprovalDecision::AllowAlways)
}

/// The surface that did something, as the user knows it.
pub(crate) fn origin(origin: Origin) -> &'static str {
    match origin {
        Origin::Shell => "the shell",
        Origin::Cli => "efr",
        Origin::Proxy => "a terminal proxy",
        Origin::Phone => "the phone",
        _ => "another client",
    }
}

/// How long ago `then` was at `now`, such as `5m ago`; `just now` under a second.
pub(crate) fn ago(then: Timestamp, now: Timestamp) -> String {
    let seconds = now.duration_since(then).as_secs();
    if seconds < 1 {
        return "just now".to_owned();
    }
    format!("{} ago", span(seconds.unsigned_abs()))
}

/// How long until `then` from `now`, such as `in 52m`, or how long ago it passed.
pub(crate) fn until(then: Timestamp, now: Timestamp) -> String {
    let seconds = then.duration_since(now).as_secs();
    if seconds < 0 { ago(then, now) } else { format!("in {}", span(seconds.unsigned_abs())) }
}

/// How long a turn took: tenths of a second under 10 s, such as `4.2s`, else as
/// [`elapsed`] counts.
pub(crate) fn took(time: Duration) -> String {
    if time < Duration::from_secs(10) {
        let tenths = time.as_millis() / 100;
        return format!("{}.{}s", tenths / 10, tenths % 10);
    }
    elapsed(time)
}

/// How long a call or a step ran, as its row of work says it: [`took`] without `.0`
/// from 1 s on (`0.4s`, `7.8s`, `9s`, `38s`, `2m 12s`).
pub(crate) fn row_time(time: Duration) -> String {
    let text = took(time);
    match text.strip_suffix(".0s") {
        Some(whole) if whole != "0" => format!("{whole}s"),
        _ => text,
    }
}

/// A count of tokens: as it is under 1000, then `1.2k`, `18.2k`, `120k`, `1.2M`. The
/// digits are cut, never rounded up, so `999999` is `999k`, not `1000k`.
pub(crate) fn tokens(count: u64) -> String {
    match count {
        0..1_000 => count.to_string(),
        1_000..100_000 => format!("{}.{}k", count / 1_000, count / 100 % 10),
        100_000..1_000_000 => format!("{}k", count / 1_000),
        _ => format!("{}.{}M", count / 1_000_000, count / 100_000 % 10),
    }
}

/// `painted` as an OSC 8 link to `url`. The caller gives a `url` with no byte that ends
/// the sequence: one that efr made, or one with each byte outside printable ASCII
/// percent-encoded.
pub(crate) fn hyperlink(url: &str, painted: &str) -> String {
    format!("\x1b]8;;{url}\x1b\\{painted}\x1b]8;;\x1b\\")
}

/// A size in bytes: `512 B`, `3.2 KB`, `1.4 MB`, `2.1 GB`, counted in thousands.
pub(crate) fn size(bytes: u64) -> String {
    match bytes {
        0..1_000 => format!("{bytes} B"),
        1_000..1_000_000 => format!("{}.{} KB", bytes / 1_000, bytes / 100 % 10),
        1_000_000..1_000_000_000 => format!("{}.{} MB", bytes / 1_000_000, bytes / 100_000 % 10),
        _ => format!("{}.{} GB", bytes / 1_000_000_000, bytes / 100_000_000 % 10),
    }
}

/// `count` with its thousands apart by a space, as the boards write a count of files:
/// `212`, `1 812`, `20 000` (LN7-Calls 5). Every count of files takes this form.
pub(crate) fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (at, digit) in digits.chars().enumerate() {
        if at > 0 && (digits.len() - at).is_multiple_of(3) {
            out.push(' ');
        }
        out.push(digit);
    }
    out
}

/// `1 file`, or `count` files with its thousands apart ([`grouped`]): `1 812 files`.
pub(crate) fn files(count: usize) -> String {
    if count == 1 { "1 file".to_owned() } else { format!("{} files", grouped(count)) }
}

/// `at` in `zone`, to the second, as a person reads it: `2026-10-20 12:00:00 CEST`.
/// A zone that jiff cannot name gives the time in UTC: `2026-10-20T10:00:00Z`.
pub(crate) fn local_time(at: Timestamp, zone: &TimeZone) -> String {
    let zoned = at.to_zoned(zone.clone());
    jiff::fmt::strtime::format("%Y-%m-%d %H:%M:%S %Z", &zoned)
        .unwrap_or_else(|_| format!("{at:.0}"))
}

#[cfg(test)]
mod tests;
