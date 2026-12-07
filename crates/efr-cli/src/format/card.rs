//! A question as a card (TM-Questions): a badge and a title, then rows four columns in,
//! then the keys. No frame and no bar, so nothing of the card ends up in a copy.
//!
//! ```text
//!  ?  allow outside the sandbox
//!     cd ~/p/app && find target/debug/build \
//!         -path '*ghostty*' -type f
//!     runs with your full rights: files, secrets, network
//!     programs  cd, find
//!     y allow   n deny
//! ```
//!
//! The badge ` ? ` is the `warning` role in reverse video and bold, and the title is the
//! `warning` role in bold: the loudest element of the turn. Without colour the badge is a
//! bold `?`. The rows say what runs (in the `text` role), what it touches (the risk in
//! `warning`, then labels such as `why`, `programs` and `host`, muted, two spaces, and
//! the value in `text`), and what the model says. The keys are in `warning` bold, what
//! they do muted, three spaces between pairs.
//!
//! An exit question for which the daemon offers a rule (`ExitInfo::always`, phase E)
//! gets the key `a` in its last row: `y allow   n deny   a always…`. After an `a`, two
//! rows confirm it: `always saves the rule  write under ~/notes`, then `y save the rule
//! and allow   n back`, until the next key. A question that another client must answer
//! ends with a muted row that says so, with no keys.
//!
//! The model's question (`ask_user`, [`user_question`]) has one row per option: its digit
//! as the key, the label and what it means. The last row is `t type an answer   esc
//! skip`. After `t` the digits are muted, and the line with the typed text, the keys
//! `enter send   esc back to the options` and the fixed hint follow.
//!
//! Every line of a command shows, each on its own, and nothing of what runs is cut: a
//! line wider than the screen goes on in the next row. A cut after a space ends in a
//! muted `\` and the rows from there are four columns further in; a space cuts only a row
//! that is then at least half full. Else a word is cut, with a muted `↩`, and goes on in
//! the next row at the same column, so the rows show no space that the command does not
//! have. A line that ends in a shell's own `\` goes on in the next line, so its `\` is
//! muted too. Text rows go on in the next row, two columns further in. A diff stands at
//! the card's indent: a row with the file and its counts, the short hunk header, and the
//! lines with their sign, one row for each line, never cut, its tint under the text and
//! 1 column after it (TM-Narrow). The cuts are for the live card only: a card that goes
//! to the scrollback is a finished row, rendered with no width (`format::unbounded`), so
//! efr cuts none of its lines. When the output is not a terminal, nothing wraps and
//! nothing is painted.

use efr_render::{
    Attrs, ColourMode, DiffLineKind, Glyphs, RenderOptions, Role, diff_lines, text_width,
};

use efr_protocol::{Origin, QuestionOption, QuestionReply, UserAnswer};

use super::{CommandRow, RowEnd, Tone, columns, lines, paint, wrap_command, wrap_spans};

/// How far each row of a card stands in: under the title's text.
const INDENT: &str = "    ";

/// How far a row of a command that goes on after a space is indented after the card's
/// indent.
const COMMAND_INDENT: &str = "    ";

/// How far a row of text that goes on is indented after the card's indent.
const TEXT_INDENT: &str = "  ";

/// Between a label and its value.
const LABEL_GAP: &str = "  ";

/// Between the pairs of a row of keys.
const KEY_GAP: &str = "   ";

/// The keys of an approval.
pub(crate) const ALLOW_KEYS: &[(&str, &str)] = &[("y", "allow"), ("n", "deny")];

/// The key that saves the rule that an exit question offers (phase E). It asks for a
/// confirm first.
pub(crate) const ALWAYS_KEY: &str = "a";

/// The word of the key `a`, before the mark of more.
const ALWAYS_WORD: &str = "always";

/// The label of the rule that an `a` answer saves.
const ALWAYS_SAVES: &str = "always saves the rule";

/// The keys of the confirm of an `a` answer.
const CONFIRM_KEYS: &[(&str, &str)] = &[("y", "save the rule and allow"), ("n", "back")];

/// The keys of the quarantine question.
pub(crate) const KEEP_KEYS: &[(&str, &str)] = &[("y", "keep"), ("n", "leave in quarantine")];

/// The row of a question that another client must answer.
const WAITING: &str = "waiting for another client to answer";

/// One row of a card, before it is cut into the rows of a screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Row {
    /// One line of a command, safe to print: what runs, in the `text` role.
    Command(String),
    /// Text in pieces with their tone, safe to print.
    Text(Vec<(String, Tone)>),
    /// A diff preview, as the daemon sent it.
    Diff(String),
    /// The diff of one file of a patch, as its headers, its lines and the daemon's line
    /// `... N more lines`: its lines show without the headers.
    FileDiff(String),
}

impl Row {
    /// A row of one piece of text in `tone`.
    pub(crate) fn text(text: impl Into<String>, tone: Tone) -> Row {
        Row::Text(vec![(text.into(), tone)])
    }

    /// A row of a muted `label`, two spaces and `value` in the `text` role, such as
    /// `why  network (github.com)`. Both are safe to print.
    pub(crate) fn labelled(label: impl Into<String>, value: impl Into<String>) -> Row {
        Row::Text(vec![
            (label.into(), Tone::Dim),
            (LABEL_GAP.to_owned(), Tone::Plain),
            (value.into(), Tone::Text),
        ])
    }

    /// The value of the row when it is a row of `label`, such as `network (github.com)`
    /// of the row `why  network (github.com)`.
    pub(crate) fn value_of(&self, label: &str) -> Option<String> {
        let Row::Text(pieces) = self else {
            return None;
        };
        match pieces.as_slice() {
            [(first, Tone::Dim), (gap, _), rest @ ..] if first == label && gap == LABEL_GAP => {
                Some(rest.iter().map(|(text, _)| text.as_str()).collect())
            }
            _ => None,
        }
    }
}

/// The row of a question that waits `secs` seconds at most before its call does not
/// run, such as a delete that full mode guards: `expires in 2 min`, in the `warning`
/// role.
pub(crate) fn expires_row(secs: u32) -> Row {
    let time = if secs >= 60 && secs.is_multiple_of(60) {
        format!("{} min", secs / 60)
    } else {
        super::elapsed(std::time::Duration::from_secs(u64::from(secs)))
    };
    Row::text(format!("expires in {time}"), Tone::Attention)
}

/// What the last row of a card says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Footer {
    /// The keys that answer it here.
    Keys(&'static [(&'static str, &'static str)]),
    /// The keys of an approval and `a`, which saves the rule that the question offers:
    /// `y allow   n deny   a always…`. The rule is safe to print.
    Always(String),
    /// The confirm of an `a` answer: `always saves the rule  write under ~/notes`, then
    /// `y save the rule and allow   n back`. The rule is safe to print.
    Confirm(String),
    /// The open answer line of the model's question with the typed text, then its keys
    /// and [`ANSWER_HINT`] (TM-Questions 0.0.12, frame 3). It is part of the footer, so
    /// it stays in the live zone also when the card went to the scrollback.
    Typing(String),
    /// Another client must answer it.
    Waiting,
}

#[cfg(test)]
thread_local! {
    /// How many cards this thread rendered: a test seam, for the count of the frame
    /// bench (`bench_perf_card_frames`).
    pub(crate) static RENDERS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

/// A question: its title, safe to print, and its rows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Card {
    pub(crate) title: String,
    pub(crate) rows: Vec<Row>,
}

impl Card {
    /// The card as lines, each with its newline, the last row `footer` when there is
    /// one: cut into rows of the screen's width on a terminal, as they are elsewhere.
    pub(crate) fn render(&self, footer: Option<&Footer>, options: &RenderOptions) -> String {
        #[cfg(test)]
        RENDERS.with(|renders| renders.set(renders.get() + 1));
        let columns = columns(options);
        let glyphs = options.glyphs();
        let mut out = String::new();
        let title = vec![
            (format!(" {} ", glyphs.question), Tone::Badge),
            (" ".to_owned(), Tone::Plain),
            (self.title.clone(), Tone::AttentionBold),
        ];
        for (at, row) in spans(&title, columns, 0, INDENT.len()).into_iter().enumerate() {
            if at > 0 {
                out.push_str(INDENT);
            }
            push_pieces(&mut out, &row, options);
            out.push('\n');
        }
        for row in &self.rows {
            push_row(&mut out, row, options);
        }
        if let Some(footer) = footer {
            out.push_str(&footer_row(footer, options));
        }
        out
    }

    /// What the question asked about, for the line that takes its place, such as
    /// `network (github.com)` or `outside the sandbox`: the value of its `why` row, else
    /// the hosts of its `host` rows as `network (index.crates.io)` (TM-Questions 7),
    /// else its title after `allow ` when that is not `this …`.
    pub(crate) fn subject(&self) -> Option<String> {
        self.rows
            .iter()
            .find_map(|row| row.value_of(WHY))
            .or_else(|| {
                let hosts: Vec<String> = self
                    .rows
                    .iter()
                    .filter_map(|row| row.value_of(HOST))
                    .filter_map(|value| value.split(':').next().map(str::to_owned))
                    .collect();
                (!hosts.is_empty()).then(|| format!("network ({})", hosts.join(", ")))
            })
            .or_else(|| {
                // NOTE: `allow this command` names no subject of its own.
                let rest = self.title.strip_prefix("allow ")?;
                (!rest.starts_with("this ")).then(|| rest.to_owned())
            })
            .filter(|subject| !subject.trim().is_empty())
    }
}

/// The label of the row that says why a question asks.
pub(crate) const WHY: &str = "why";

/// The label of the row of a host that a question about network names.
pub(crate) const HOST: &str = "host";

/// The last row of a card, with its newline: the keys, the confirm of an `a` answer,
/// or that another client must answer. A row wider than the screen goes on in the next
/// row, indented, as a text row does.
pub(crate) fn footer_row(footer: &Footer, options: &RenderOptions) -> String {
    let glyphs = options.glyphs();
    let mut out = String::new();
    let pieces = match footer {
        Footer::Keys(keys) => key_pieces(keys),
        Footer::Waiting => vec![(WAITING.to_owned(), Tone::Dim)],
        Footer::Always(_) => {
            let mut pieces = key_pieces(ALLOW_KEYS);
            pieces.push((KEY_GAP.to_owned(), Tone::Plain));
            let word = format!("{ALWAYS_WORD}{}", glyphs.more);
            pieces.extend(key_pieces(&[(ALWAYS_KEY, word.as_str())]));
            pieces
        }
        Footer::Confirm(rule) => {
            push_row(&mut out, &Row::labelled(ALWAYS_SAVES, rule.clone()), options);
            key_pieces(CONFIRM_KEYS)
        }
        Footer::Typing(text) => return typing_row(text, options).0,
    };
    push_text(&mut out, &pieces, options);
    out
}

/// The rows of [`Footer::Typing`] with `text`, each with its newline: the prompt mark
/// and the typed text, the keys and [`ANSWER_HINT`]. The second value is the length of
/// the rows of the typed text; the cursor waits at the end of the last one.
pub(crate) fn typing_row(text: &str, options: &RenderOptions) -> (String, usize) {
    let typed = Row::Text(vec![
        (options.glyphs().prompt.to_owned(), Tone::Attention),
        (" ".to_owned(), Tone::Plain),
        (super::one_line(text), Tone::Text),
    ]);
    let mut out = String::new();
    push_row(&mut out, &typed, options);
    let typed = out.len();
    push_text(&mut out, &key_pieces(TYPING_KEYS), options);
    out.push_str(&hint_row(options));
    (out, typed)
}

/// `keys` as pieces of a row: each key in the `warning` role in bold, a space, what it
/// does muted, three spaces between the pairs.
fn key_pieces(keys: &[(&str, &str)]) -> Vec<(String, Tone)> {
    let mut pieces = Vec::new();
    for (at, (key, what)) in keys.iter().enumerate() {
        if at > 0 {
            pieces.push((KEY_GAP.to_owned(), Tone::Plain));
        }
        pieces.push(((*key).to_owned(), Tone::AttentionBold));
        pieces.push((" ".to_owned(), Tone::Plain));
        pieces.push(((*what).to_owned(), Tone::Dim));
    }
    pieces
}

/// Adds the screen rows of the text `pieces` at the card's indent, the rows after the
/// first two columns further in, with their newlines.
fn push_text(out: &mut String, pieces: &[(String, Tone)], options: &RenderOptions) {
    for (at, row) in
        spans(pieces, columns(options), INDENT.len(), TEXT_INDENT.len()).into_iter().enumerate()
    {
        out.push_str(INDENT);
        if at > 0 {
            out.push_str(TEXT_INDENT);
        }
        push_pieces(out, &row, options);
        out.push('\n');
    }
}

/// Adds the screen rows of `row`, each at the card's indent, with their newlines.
fn push_row(out: &mut String, row: &Row, options: &RenderOptions) {
    let glyphs = options.glyphs();
    match row {
        Row::Command(line) => {
            // NOTE: a line that ends in the shell's own `\` goes on in the next line;
            // its mark is the one of a cut after a space (TM-Questions 1).
            let (body, continued) = match line.strip_suffix(glyphs.wrap) {
                Some(body) if body.is_empty() || body.ends_with(' ') => (body, true),
                _ => (line.as_str(), false),
            };
            let rows = match columns(options) {
                Some((width, method)) => {
                    let mark = if continued { text_width(glyphs.wrap, method) } else { 0 };
                    let room = width.saturating_sub(INDENT.len() + mark).max(1);
                    wrap_command(body, room, COMMAND_INDENT.len(), method)
                }
                None => {
                    vec![CommandRow { text: body.to_owned(), indented: false, end: RowEnd::Last }]
                }
            };
            let last = rows.len().saturating_sub(1);
            for (at, row) in rows.iter().enumerate() {
                out.push_str(INDENT);
                if row.indented {
                    out.push_str(COMMAND_INDENT);
                }
                out.push_str(&paint(&row.text, Tone::Text, options));
                let mark = row.mark_in(glyphs).or((at == last && continued).then_some(glyphs.wrap));
                if let Some(mark) = mark {
                    out.push_str(&paint(mark, Tone::Dim, options));
                }
                out.push('\n');
            }
        }
        Row::Text(pieces) => push_text(out, pieces, options),
        Row::Diff(diff) => push_diff(out, diff, true, options),
        Row::FileDiff(diff) => push_diff(out, diff, false, options),
    }
}

/// Adds the rows of `diff` at the card's indent: with `heading`, a row with the file of
/// its headers and its counts (`hyprland.conf  +1 -1`), then each hunk header in its
/// short form (`@@ 41 input`) and each line with its sign, one space and the code, the
/// row's background to its end, then the lines that the daemon cut.
fn push_diff(out: &mut String, diff: &str, heading: bool, options: &RenderOptions) {
    let glyphs = options.glyphs();
    let parts = super::changes::diff_parts(diff);
    if heading {
        let path = parts
            .head
            .iter()
            .find_map(|line| line.strip_prefix("+++ "))
            .map(|path| path.strip_prefix("b/").unwrap_or(path))
            .filter(|path| *path != "/dev/null");
        let mut pieces: Vec<(String, Tone)> = Vec::new();
        if let Some(path) = path {
            pieces.push((super::one_line(path), Tone::Text));
            pieces.push((LABEL_GAP.to_owned(), Tone::Plain));
        }
        pieces.extend(counts(&parts.body));
        push_text(out, &pieces, options);
    }
    if !options.is_terminal() {
        for line in lines(&parts.body.join("\n")).lines() {
            out.push_str(INDENT);
            out.push_str(line);
            out.push('\n');
        }
    } else {
        // NOTE: the file headers give the lines their syntax colours; they show as the
        // row of the file, not as rows of their own.
        let source: Vec<&str> = parts.head.iter().chain(&parts.body).copied().collect();
        let mut text = source.join("\n");
        text.push('\n');
        // NOTE: one row for each line, never cut for the width (TM-Narrow): a line wider
        // than the screen wraps with its tint.
        let lines = diff_lines(&text, &super::unbounded(options))
            .into_iter()
            .zip(&source)
            .skip(parts.head.len());
        for (line, source) in lines {
            match line.kind {
                DiffLineKind::Hunk => {
                    let header = short_hunk(&super::one_line(source), glyphs);
                    out.push_str(INDENT);
                    out.push_str(&options.paint(Role::DiffHunk, &header));
                    out.push('\n');
                }
                DiffLineKind::Other => {
                    for row in &line.rows {
                        out.push_str(INDENT);
                        out.push_str(row);
                        out.push('\n');
                    }
                }
                // NOTE: without colour the lines have no syntax, so the sign comes from
                // the source line: bold for `+` and `-`, and a removed line dim (TM-Legend
                // 21).
                kind if options.colour() == ColourMode::None => {
                    let (sign, code) = source.split_at(source.len().min(1));
                    let code = super::one_line(code);
                    out.push_str(INDENT);
                    match kind {
                        DiffLineKind::Added | DiffLineKind::Removed => {
                            out.push_str(&paint(sign, Tone::Bold, options));
                            out.push(' ');
                        }
                        _ => out.push_str("  "),
                    }
                    if kind == DiffLineKind::Removed {
                        out.push_str(&options.paint_with(Role::Text, Attrs::DIM, &code));
                    } else {
                        out.push_str(&code);
                    }
                    out.push('\n');
                }
                _ => {
                    let mut row = format!("{INDENT}{} {}", line.sign, line.rows.concat());
                    if line.fill.is_none() {
                        row.truncate(row.trim_end().len());
                    }
                    super::patch::push_tinted(out, &row, line.fill.as_deref());
                }
            }
        }
    }
    if parts.cut > 0 {
        let more = format!("{} {} more lines", glyphs.more, parts.cut);
        out.push_str(INDENT);
        out.push_str(&paint(&more, Tone::Dim, options));
        out.push('\n');
    }
}

/// The counts of the lines of a diff `body` that it adds and removes: `+1` in the
/// `success` role and `-1` in the `error` role.
fn counts(body: &[&str]) -> Vec<(String, Tone)> {
    let added = body.iter().filter(|line| line.starts_with('+')).count();
    let removed = body.iter().filter(|line| line.starts_with('-')).count();
    let mut pieces = Vec::new();
    if added > 0 {
        pieces.push((format!("+{added}"), Tone::Success));
    }
    if removed > 0 {
        if added > 0 {
            pieces.push((" ".to_owned(), Tone::Plain));
        }
        pieces.push((format!("-{removed}"), Tone::Failure));
    }
    pieces
}

/// The short form of the hunk header `line`, `@@ -41,1 +41,1 @@ input`: `@@ 41 input`,
/// the first line of the new side and what git names after the header.
fn short_hunk(line: &str, glyphs: &Glyphs) -> String {
    let rest = line.trim_end().strip_prefix(glyphs.hunk).unwrap_or(line).trim_start();
    let (ranges, context) = rest.split_once(glyphs.hunk).unwrap_or((rest, ""));
    let start = ranges
        .split_whitespace()
        .find_map(|range| range.strip_prefix('+'))
        .map(|range| range.split(',').next().unwrap_or(range))
        .unwrap_or_default();
    let context = context.trim().trim_end_matches('{').trim_end();
    let mut short = glyphs.hunk.to_owned();
    for part in [start, context] {
        if !part.is_empty() {
            short.push(' ');
            short.push_str(part);
        }
    }
    short
}

/// The rows of the preview of an `apply_patch` or `edit` call: for each file of the
/// patch a row that names it, then its diff; an `edit` call has one file. The row of a file that the patch deletes or moves is
/// in the `warning` role (`delete old.rs`, `move a.rs → b.rs`), and a new file's row
/// starts with a muted `new`. Nothing of a diff is left out but what the daemon cut.
pub(crate) fn patch_rows(diff: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for file in super::patch::file_diffs(diff) {
        let mut heading = file.file.heading(true);
        if !heading.is_empty() {
            let counted = counts(&file.parts.body);
            if !counted.is_empty() {
                heading.push((LABEL_GAP.to_owned(), Tone::Plain));
                heading.extend(counted);
            }
            rows.push(Row::Text(heading));
        }
        rows.push(Row::FileDiff(file.text()));
    }
    rows
}

/// `pieces` cut into rows after `before` columns, with `indent` more on each row after
/// the first; one row when nothing wraps.
fn spans(
    pieces: &[(String, Tone)],
    columns: Option<(usize, efr_render::WidthMethod)>,
    before: usize,
    indent: usize,
) -> Vec<Vec<(String, Tone)>> {
    match columns {
        Some((width, method)) => {
            let first = width.saturating_sub(before).max(1);
            let rest = first.saturating_sub(indent).max(1);
            wrap_spans(pieces, first, rest, method)
        }
        None => vec![pieces.to_vec()],
    }
}

/// The card of an approval without an exit: `summary` is the daemon's, `tool` the
/// call's tool and `command` the command of its `tool_call_started`, when they are
/// known.
///
/// A summary that quotes exactly the call's command (`run "cd src\nls"`) shows each
/// line of it on its own; what the summary says besides follows after `why:`. Any
/// other summary shows as one row. The mark of a job notice turn at the start of a
/// summary shows in the title. The line of the parts of a command line that ask
/// follows after `asks for:`.
pub(crate) fn approval(summary: &str, tool: Option<&str>, command: Option<&str>) -> Card {
    // NOTE: the mark of a job notice turn goes to the title, so the rest of the summary
    // reads as any summary and a command keeps its rows.
    if let Some(rest) = strip_wake(summary) {
        let mut card = approval(rest, tool, command);
        mark_wake(&mut card);
        return card;
    }
    // NOTE: a question that full mode still asks starts with a line that says why; it
    // stands first, in the `warning` role, and the rest of the summary follows as for
    // any question, or the command when the summary has nothing more.
    if let Some((guard, rest)) = super::full_guard(summary) {
        let rest = rest.trim();
        let mut card = if rest.is_empty() || rest.starts_with(ASKS) {
            let mut rows = command.map(command_rows).unwrap_or_default();
            if !rest.is_empty() {
                rows.push(asks_row(&super::one_line(rest)));
            }
            Card { title: title(tool).to_owned(), rows }
        } else {
            approval(rest, tool, command)
        };
        card.rows.insert(0, guard_row(guard));
        return card;
    }
    let (first, asking) = super::split_summary(summary);
    let title = title(tool);
    let subjects = tool.and_then(|tool| first.strip_prefix(&format!("{tool}: ")));
    let mut rows = Vec::new();
    let quoted = command.zip(subjects).and_then(|(command, subjects)| {
        let (before, after) = super::around_quote(subjects, &format!("run {command:?}"))?;
        Some((command, before, after))
    });
    match quoted {
        Some((command, before, after)) => {
            rows.extend(command_rows(command));
            let rest: Vec<&str> = [before.trim_end_matches("; ").trim(), after.trim()]
                .into_iter()
                .filter(|part| !part.is_empty())
                .collect();
            if !rest.is_empty() {
                rows.push(Row::labelled(WHY, super::one_line(&rest.join("; "))));
            }
        }
        None => rows.push(Row::text(super::one_line(subjects.unwrap_or(first)), Tone::Plain)),
    }
    if let Some(asking) = asking {
        rows.push(asks_row(&asking));
    }
    Card { title: title.to_owned(), rows }
}

/// The summary of a question in a job notice turn without its mark
/// ([`efr_protocol::WAKE_QUESTION`]); `None` for any other summary.
pub(crate) fn strip_wake(summary: &str) -> Option<&str> {
    summary.strip_prefix(efr_protocol::WAKE_QUESTION)
}

/// Adds the mark of a job notice turn to the title of `card`:
/// `allow this command (job notice turn)`.
pub(crate) fn mark_wake(card: &mut Card) {
    card.title = format!("{} {}", card.title, efr_protocol::WAKE_QUESTION.trim_end());
}

// NOTE: the card of the model's question is its call, so the call has no row of its
// own.
pub(crate) use efr_protocol::ASK_USER;

/// The keys under the options of the model's question.
pub(crate) const QUESTION_KEYS: &[(&str, &str)] = &[("t", "type an answer"), ("esc", "skip")];

/// The keys under the answer line of the model's question.
pub(crate) const TYPING_KEYS: &[(&str, &str)] =
    &[("enter", "send"), ("esc", "back to the options")];

/// The fixed hint under the answer line of the model's question: the answer goes to
/// the log and to the provider, as a prompt does.
pub(crate) const ANSWER_HINT: &str = "Do not type a password or a token here.";

/// How a card of the model's question asks (TM-Questions 0.0.12).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Asks<'a> {
    /// A digit answers here.
    Options,
    /// The answer line is open with this text.
    Typing(&'a str),
    /// Another client must answer.
    Elsewhere,
}

/// The card of the model's question (TM-Questions 0.0.12, frames 1 to 4 and 6): the
/// question as the title, with the mark of a job notice turn after it; then one row per
/// option: its digit as the key (`warning` bold while a digit answers, else muted), the
/// label (`text`) and the description (muted), which goes on under the label. The
/// answer line is in the footer ([`Footer::Typing`]). The model wrote every text, so
/// each one goes through [`one_line`](super::one_line).
pub(crate) fn user_question(question: &str, options: &[QuestionOption], asks: Asks<'_>) -> Card {
    let wake = strip_wake(question);
    let mut card = Card { title: super::one_line(wake.unwrap_or(question)), rows: Vec::new() };
    if wake.is_some() {
        mark_wake(&mut card);
    }
    let digit = if asks == Asks::Options { Tone::AttentionBold } else { Tone::Dim };
    for (key, option) in (1..).zip(options) {
        let mut pieces = vec![
            (key.to_string(), digit),
            (" ".to_owned(), Tone::Plain),
            (super::one_line(&option.label), Tone::Text),
        ];
        if let Some(description) = option.description.as_deref().filter(|text| !text.is_empty()) {
            pieces.push((LABEL_GAP.to_owned(), Tone::Plain));
            pieces.push((super::one_line(description), Tone::Dim));
        }
        card.rows.push(Row::Text(pieces));
    }
    card
}

/// The row of [`ANSWER_HINT`] at the card's indent, with its newline, for an output
/// that writes the rows of the answer line once.
pub(crate) fn hint_row(options: &RenderOptions) -> String {
    let mut out = String::new();
    push_row(&mut out, &Row::text(ANSWER_HINT, Tone::Dim), options);
    out
}

/// The last row of the card of the model's question as `asks` says.
pub(crate) fn user_question_footer(asks: Asks<'_>) -> Footer {
    match asks {
        Asks::Options => Footer::Keys(QUESTION_KEYS),
        Asks::Typing(text) => Footer::Typing(text.to_owned()),
        Asks::Elsewhere => Footer::Waiting,
    }
}

/// How the model's question ended, for the mark of the line that takes the place of its
/// card (TM-Questions 0.0.12, frame 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum QuestionEnd {
    /// A person answered: `✓` in `success`.
    Answered,
    /// A person skipped it: a muted `·`, as a denial.
    Skipped,
    /// Nobody answered in time: `✗` in `error`.
    Unanswered,
    /// The turn was interrupted: `■` in `warning`, as an interrupted turn.
    Interrupted,
}

impl QuestionEnd {
    /// The mark of the end and its tone.
    pub(crate) fn mark(self, glyphs: &Glyphs) -> (&'static str, Tone) {
        match self {
            QuestionEnd::Answered => (glyphs.ok, Tone::Success),
            QuestionEnd::Skipped => (glyphs.denied, Tone::Dim),
            QuestionEnd::Unanswered => (glyphs.failed, Tone::Failure),
            QuestionEnd::Interrupted => (glyphs.interrupted, Tone::Attention),
        }
    }
}

/// What the model goes on with after a skip or a question that nobody answered.
const SAFE_CHOICE: &str = "the model goes on with a choice that is safe and easy to undo";

/// How the model's question with the option `labels` ended as `answer`, which a person
/// gave from `origin`: the end and the words of its line, such as `answered · Postgres
/// 16`, `answered on the phone · SQLite` or `answered · "port 5433"`. `separator` stands
/// between the parts.
pub(crate) fn question_end(
    answer: &UserAnswer,
    origin: Option<Origin>,
    labels: &[String],
    separator: &str,
) -> (QuestionEnd, String) {
    let answered = if origin == Some(Origin::Phone) { "answered on the phone" } else { "answered" };
    let dot = format!(" {separator} ");
    match answer {
        UserAnswer::Replied { reply: QuestionReply::Option { index } } => {
            let label = labels.get(usize::from(*index)).map_or_else(
                || format!("option {}", u16::from(*index) + 1),
                |label| super::one_line(label),
            );
            (QuestionEnd::Answered, format!("{answered}{dot}{label}"))
        }
        UserAnswer::Replied { reply: QuestionReply::Text { text } } => {
            (QuestionEnd::Answered, format!("{answered}{dot}\"{}\"", super::one_line(text)))
        }
        UserAnswer::Replied { reply: QuestionReply::Skipped } => {
            (QuestionEnd::Skipped, format!("skipped{dot}{SAFE_CHOICE}"))
        }
        UserAnswer::Replied { .. } => (QuestionEnd::Answered, answered.to_owned()),
        UserAnswer::Unanswered { away: false } => {
            (QuestionEnd::Unanswered, format!("nobody answered{dot}{SAFE_CHOICE}"))
        }
        UserAnswer::Unanswered { away: true } => (
            QuestionEnd::Unanswered,
            format!("nobody answered while you were away{dot}the model goes on with a safe choice"),
        ),
        UserAnswer::Interrupted => {
            (QuestionEnd::Interrupted, format!("not answered{dot}you interrupted the turn"))
        }
        _ => (QuestionEnd::Unanswered, "not answered".to_owned()),
    }
}

/// The answer row of the model's question with the option `labels` that ended as
/// `answer` from `origin` (the spec row "Questions"): the bold words, such as the label
/// of the option, the typed text, `skipped` or `no answer`, and the muted words after
/// them, `phone` for an answer from the phone.
pub(crate) fn question_answer(
    answer: &UserAnswer,
    origin: Option<Origin>,
    labels: &[String],
) -> (String, Option<&'static str>) {
    let rest = (origin == Some(Origin::Phone)).then_some("phone");
    let words = match answer {
        UserAnswer::Replied { reply: QuestionReply::Option { index } } => labels
            .get(usize::from(*index))
            .map_or_else(|| format!("option {}", u16::from(*index) + 1), |label| label.clone()),
        UserAnswer::Replied { reply: QuestionReply::Text { text } } => text.clone(),
        UserAnswer::Replied { reply: QuestionReply::Skipped } => "skipped".to_owned(),
        UserAnswer::Replied { .. } => "answered".to_owned(),
        _ => "no answer".to_owned(),
    };
    (words, rest)
}

/// The `?` row of an approval (the spec row "Questions"): `allow <subject> for <short
/// name>`, such as `allow network (github.com) for git push`. The short name is the
/// program of `command` and its next word when that word is plain; for a command of
/// several, the first program. With no subject the row is the `title` of the card.
pub(crate) fn approval_question(
    subject: Option<&str>,
    command: Option<&str>,
    title: &str,
) -> String {
    let Some(subject) = subject else {
        return super::one_line(title);
    };
    match command.and_then(short_name) {
        Some(name) => format!("allow {subject} for {name}"),
        None => format!("allow {subject}"),
    }
}

/// The short name of `command`: its program by its base name, and the next word when
/// that word is plain (`git push`, `cargo test`) and the command is one alone.
fn short_name(command: &str) -> Option<String> {
    let line = efr_stdx::shell_words::split(command);
    let first = line.commands.iter().find(|command| !command.program_and_args().is_empty())?;
    let words = first.program_and_args();
    let program = words[0].text.rsplit('/').next().unwrap_or_default();
    if program.is_empty() {
        return None;
    }
    let alone = line.commands.len() == 1;
    let plain = |word: &str| {
        word.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && word.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    };
    let program = super::one_line(program);
    match words.get(1).filter(|word| alone && plain(&word.text)) {
        Some(word) => Some(format!("{program} {}", word.text)),
        None => Some(program),
    }
}

/// What the line after a summary that names the parts that ask starts with.
const ASKS: &str = "asks for: ";

/// The row of the line that names the parts of a command line that ask, `asks for:
/// curl, ssh`, as a label and its value.
fn asks_row(line: &str) -> Row {
    match line.strip_prefix(ASKS) {
        Some(parts) => Row::labelled(ASKS.trim_end_matches([':', ' ']), parts.to_owned()),
        None => Row::text(line.to_owned(), Tone::Dim),
    }
}

/// The title of an approval of a call of `tool`.
pub(crate) fn title(tool: Option<&str>) -> &'static str {
    match tool {
        Some("shell") => "allow this command",
        Some("write_file") => "allow this write",
        Some(super::patch::TOOL) => "allow this patch",
        Some(super::EDIT_TOOL) => "allow this edit",
        Some("read_file") => "allow this read",
        Some("settings") => "allow this change of the settings",
        _ => "allow this call",
    }
}

/// The row of the line of a summary that says what full mode still asks for, such as
/// `full mode still asks for this: delete of ~ (your home directory)`, in the `warning`
/// role.
pub(crate) fn guard_row(line: &str) -> Row {
    Row::text(super::one_line(line), Tone::Attention)
}

/// A row for each line of `command`, safe to print. A carriage return at the end of a
/// line shows as its stand-in, because a shell does not read it as a space.
pub(crate) fn command_rows(command: &str) -> Vec<Row> {
    super::command_lines(command)
        .into_iter()
        .map(|line| Row::Command(super::command_line(line)))
        .collect()
}

fn push_pieces(out: &mut String, pieces: &[(String, Tone)], options: &RenderOptions) {
    for (text, tone) in pieces {
        out.push_str(&paint(text, *tone, options));
    }
}

#[cfg(test)]
mod tests;
