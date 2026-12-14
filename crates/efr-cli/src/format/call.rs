//! The text of a tool call: the words that name it (`$`, `read`, `write`, ...), what it
//! does, the rows of a long command cut to the width with their marks, and the lines of
//! a call's end. The calls slice of the terminal look owns this file; `format.rs`
//! re-exports its items, so callers name them as `format::...`.
//!
//! A shell call has a label (the Lanes build, r016, "Naming"): the command itself when
//! it is one line of [`LABEL_COLUMNS`] columns or less, else the purpose that the model
//! gave it, else the programs that it runs (`which, systemctl ×2, rg ×3`), else the
//! start of the command. A long command has its command row under the label: `$ `, the
//! start of its first line, and how many commands or lines it holds.
//!
//! ```text
//! ✓ $ cat ~/.config/imv/config
//! ✓ write the imv config  new ~/.config/imv/config +3
//!     $ mkdir -p ~/.config/imv && cat…  (here-doc, 3 lines)
//! ✗ rg  exit 2
//!     $ rg -n 'Exec=(imv' ~/.local/share/applications
//! ```

use std::path::{Component, Path, PathBuf};

use efr_protocol::{ConversationId, scratch_name_is_of};
use efr_render::{Glyphs, RenderOptions, WidthMethod, text_width};
use efr_stdx::shell_words::{self, LineFacts};
use efr_stdx::text::is_format;
use serde_json::Value;

use super::{Tone, cut_words, fits, one_line, patch, pieces, visible};

/// The most characters of a text of the model that a view reads, such as the purpose of
/// a call (D39): the wire carries the whole text, and each client takes its start.
pub(crate) const MODEL_TEXT: usize = 200;

/// The widest label of a call: a command of one line up to this width shows as it is,
/// and a purpose or the programs are cut to it.
pub(crate) const LABEL_COLUMNS: usize = 40;

/// The name of the shell tool, for every row of the client that names it.
pub(crate) const SHELL_TOOL: &str = "shell";

/// The name of the tool that reads a file; its calls fold as reads (`format::fold`).
pub(crate) const READ_TOOL: &str = "read_file";

/// The name of the tool that writes a whole file.
pub(crate) const WRITE_TOOL: &str = "write_file";

/// `text`, words that a model wrote, as plain words on one line: its first `max`
/// characters, with no escape sequence (CSI, OSC and the other strings, a lone ESC), no
/// control character, no C1 control and no format character, and each run of white
/// space as one space. Safe to print.
pub(crate) fn plain_words(text: &str, max: usize) -> String {
    let mut out = String::new();
    let mut chars = text.chars().take(max).peekable();
    let mut space = false;
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            skip_escape(&mut chars);
            continue;
        }
        if c.is_whitespace() {
            space = !out.is_empty();
            continue;
        }
        if c.is_control() || is_format(c) {
            continue;
        }
        if std::mem::take(&mut space) {
            out.push(' ');
        }
        out.push(c);
    }
    out
}

/// Skips the rest of an escape sequence after its ESC: a CSI to its final byte, a
/// string (OSC, DCS, SOS, PM, APC) to its BEL or ST, else the intermediate bytes and
/// the final byte of any other sequence. A lone ESC skips nothing more.
fn skip_escape(chars: &mut std::iter::Peekable<impl Iterator<Item = char>>) {
    match chars.peek() {
        Some('[') => {
            chars.next();
            for c in chars.by_ref() {
                if ('\u{40}'..='\u{7e}').contains(&c) {
                    break;
                }
            }
        }
        Some(']' | 'P' | 'X' | '^' | '_') => {
            chars.next();
            while let Some(c) = chars.next() {
                if c == '\x07' || (c == '\x1b' && chars.next_if_eq(&'\\').is_some()) {
                    break;
                }
            }
        }
        _ => {
            while chars.next_if(|c| ('\u{20}'..='\u{2f}').contains(c)).is_some() {}
            chars.next_if(|c| ('\u{30}'..='\u{7e}').contains(c));
        }
    }
}

/// The purpose of a call of the shell tool, from its `input`, as [`plain_words`] gives
/// it, without the `$` marks and the spaces after them at its start: on every surface `$` means
/// the real command. `None` when the input has none, or nothing is left.
pub(crate) fn purpose(input: &Value) -> Option<String> {
    let words = plain_words(input.get("purpose")?.as_str()?, MODEL_TEXT);
    // NOTE: each `$` at the start goes, also of `$$ ls` and `$ $ ls`.
    let words = words.trim_start_matches(|c: char| c == '$' || c.is_whitespace());
    (!words.is_empty()).then(|| words.to_owned())
}

/// Keys of a tool's input that best describe a call in one line, in order of
/// preference.
const DETAIL_KEYS: &[&str] = &["command", "cmd", "path", "file", "url", "query"];

/// The width a line is cut to on a terminal, with the terminal's way to count widths;
/// none when the output is not a terminal.
pub(crate) fn columns(options: &RenderOptions) -> Option<(usize, WidthMethod)> {
    options.is_terminal().then(|| (usize::from(options.width()), options.width_method()))
}

/// The name of the tool with which a Claude model changes a file: the exact text
/// `old_string` of the file at `path` becomes `new_string`. A call of it names its file
/// as a `write_file` call does, and its diff and its question show as those of a patch
/// of one file.
pub(crate) const EDIT_TOOL: &str = "edit";

/// The words that name a call of `tool`: `$` for a shell call, `read` and `write` for
/// the file tools, `settings`, `apply_patch` and `edit` for those tools, else the
/// tool's name and a colon.
fn call_name(tool: &str) -> String {
    match tool {
        SHELL_TOOL => "$".to_owned(),
        READ_TOOL => "read".to_owned(),
        WRITE_TOOL => "write".to_owned(),
        "settings" => "settings".to_owned(),
        patch::TOOL => patch::TOOL.to_owned(),
        EDIT_TOOL => EDIT_TOOL.to_owned(),
        other => format!("{}:", one_line(other)),
    }
}

/// What a call of `tool` with `input` does, before it is split into lines: the files of
/// an `apply_patch` call with their counts, else the first of [`DETAIL_KEYS`] that the
/// input has, else the input as JSON.
fn call_detail(tool: &str, input: &Value) -> String {
    if tool == patch::TOOL
        && let Some(text) = patch::text(input)
    {
        return patch::summary(&patch::files(text));
    }
    match input {
        Value::Object(members) => DETAIL_KEYS
            .iter()
            .find_map(|key| members.get(*key).and_then(Value::as_str))
            .map_or_else(|| input.to_string(), str::to_owned),
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    }
}

/// What a call does, for the block of a call: the words that name it (`$`, `read`,
/// `write`, `settings`, `apply_patch`, `edit`, else the tool and a colon) and each line of what
/// it does, safe to print. Nothing of it is ever left out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CallText {
    pub(crate) name: String,
    pub(crate) lines: Vec<String>,
    /// The files of an `apply_patch` call, from its patch: the row of the call names
    /// one file with the word of what the patch does to it (`edit`, `write`, `delete`,
    /// `move`), or counts them (`patch 3 files`). Empty for other calls.
    pub(crate) files: Vec<patch::PatchFile>,
    /// The purpose that the model gave a shell call, as [`purpose`] gives it.
    pub(crate) purpose: Option<String>,
    /// The facts of the command of a shell call (`efr_stdx::shell_words::facts`): its
    /// programs, its commands, its here-documents.
    pub(crate) facts: Option<LineFacts>,
    /// The whole command of a shell call as the model wrote it, which the offsets of
    /// `facts` point into. Not safe to print as it is.
    pub(crate) command: Option<String>,
    /// The hosts that a shell call names in `needs.hosts`, safe to print: the `?` row
    /// of a question about it names them (`allow network (github.com) for git push`).
    pub(crate) hosts: Vec<String>,
}

/// The text of a call of `tool` with `input`, such as `$` and `cargo test -p app`.
pub(crate) fn call_text(tool: &str, input: &Value) -> CallText {
    let detail = call_detail(tool, input);
    let lines = command_lines(&detail).into_iter().map(command_line).collect();
    let files = match patch::text(input).filter(|_| tool == patch::TOOL) {
        Some(text) => patch::files(text),
        None => Vec::new(),
    };
    let shell = tool == SHELL_TOOL;
    CallText {
        name: call_name(tool).trim_end_matches(':').to_owned(),
        lines,
        files,
        purpose: if shell { purpose(input) } else { None },
        facts: shell.then(|| shell_words::facts(&detail)),
        command: shell.then_some(detail),
        hosts: if shell { need_hosts(input) } else { Vec::new() },
    }
}

/// The hosts of `needs.hosts` of a shell call's `input`, each on one line and safe to
/// print, at most [`MODEL_TEXT`] characters each.
fn need_hosts(input: &Value) -> Vec<String> {
    let hosts = input.get("needs").and_then(|needs| needs.get("hosts")).and_then(Value::as_array);
    hosts
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(|host| plain_words(host, MODEL_TEXT))
        .filter(|host| !host.is_empty())
        .collect()
}

/// What names a shell call on its row (the rule of [`CallText::label`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Label {
    /// The command, one line of [`LABEL_COLUMNS`] columns or less: `$ cmd`.
    Command(String),
    /// The purpose that the model gave the call, cut to [`LABEL_COLUMNS`] columns.
    Purpose(String),
    /// The programs of the command, such as `which, systemctl ×2, rg ×3`, cut to
    /// [`LABEL_COLUMNS`] columns.
    Programs(String),
    /// `$ ` and the start of the command, for a command with no program that the facts
    /// find, cut to [`LABEL_COLUMNS`] columns.
    Start(String),
}

impl Label {
    /// True when the label is not the whole command, so the command row stands under it.
    pub(crate) fn long(&self) -> bool {
        !matches!(self, Label::Command(_))
    }

    /// The text of the label as a row shows it: `$ cmd` for a command, else its text.
    pub(crate) fn text(&self) -> String {
        match self {
            Label::Command(command) => format!("$ {command}"),
            Label::Purpose(text) | Label::Programs(text) | Label::Start(text) => text.clone(),
        }
    }
}

impl CallText {
    /// The label of a shell call (the spec row "Naming"):
    ///
    /// 1. A command of one line and [`LABEL_COLUMNS`] columns or less: `$ cmd`.
    /// 2. Else the purpose, cut after a whole word to [`LABEL_COLUMNS`] columns.
    /// 3. Else the programs of the command: `which, systemctl ×2, rg ×3`, cut the same
    ///    way.
    /// 4. Else `$ ` and the start of the command, cut the same way.
    ///
    /// `None` for a call of another tool.
    pub(crate) fn label(&self, glyphs: &Glyphs, method: WidthMethod) -> Option<Label> {
        let facts = self.facts.as_ref()?;
        let first = self.lines.first().map_or("", String::as_str);
        if self.lines.len() <= 1 && fits(first, LABEL_COLUMNS, method) {
            return Some(Label::Command(first.to_owned()));
        }
        let cut = |text: &str| cut_words(text, LABEL_COLUMNS, glyphs.more, method);
        if let Some(purpose) = &self.purpose {
            return Some(Label::Purpose(cut(purpose)));
        }
        if !facts.programs.is_empty() {
            let programs: Vec<String> = facts
                .programs
                .iter()
                .map(|(program, count)| match count {
                    0 | 1 => one_line(program),
                    count => format!("{} {}{count}", one_line(program), glyphs.times),
                })
                .collect();
            return Some(Label::Programs(cut(&programs.join(", "))));
        }
        Some(Label::Start(cut(&format!("$ {first}"))))
    }

    /// The label of a shell call in the full form (section 7 of the r016 plan): the
    /// whole purpose when the call has one, also over a short command, because the
    /// command stands under it; else [`CallText::label`]. `None` for a call of another
    /// tool.
    pub(crate) fn full_label(&self, glyphs: &Glyphs, method: WidthMethod) -> Option<Label> {
        self.facts.as_ref()?;
        match &self.purpose {
            Some(purpose) => Some(Label::Purpose(purpose.clone())),
            None => self.label(glyphs, method),
        }
    }

    /// The command of a shell call as the rows of the full form, before they wrap: one
    /// command for each row, cut after each top-level `;`, `&&`, `||` and line break
    /// (`LineFacts::breaks`), so the operator ends its row and a pipe stays in it. Each
    /// line of a command of several lines, such as a here-document, is a row too. Each
    /// row is the text of the model without the blanks at its ends, safe to print and
    /// never rewritten (D25). Empty for a call of another tool.
    pub(crate) fn command_parts(&self) -> Vec<String> {
        let (Some(command), Some(facts)) = (&self.command, &self.facts) else {
            return Vec::new();
        };
        let mut rows = Vec::new();
        let mut start = 0;
        let ends = facts.breaks.iter().copied().chain(std::iter::once(command.len()));
        for end in ends {
            let Some(part) = command.get(start..end).map(str::trim) else { continue };
            start = end;
            if !part.is_empty() {
                rows.extend(part.split('\n').map(|line| command_line(line.trim_end())));
            }
        }
        rows
    }

    /// The command row under the label of a long shell command, as pieces in `room`
    /// columns: `$ `, the start of its first line cut after a whole word, then two
    /// spaces and `(n commands)` for a line of 2 or more commands, or `(here-doc, n
    /// lines)` for a line with a here-document. A single long command has no count. The
    /// command is the text of the model, safe to print and never rewritten (D25).
    /// `None` for a call of another tool.
    pub(crate) fn command_row(
        &self,
        room: usize,
        glyphs: &Glyphs,
        method: WidthMethod,
    ) -> Option<Vec<(String, Tone)>> {
        let facts = self.facts.as_ref()?;
        let first = self.lines.first().map_or("", String::as_str);
        let count = match (facts.heredoc_lines, facts.commands) {
            (Some(lines), _) => {
                let unit = if lines == 1 { "line" } else { "lines" };
                Some(format!("  (here-doc, {lines} {unit})"))
            }
            (None, commands) if commands > 1 => Some(format!("  ({commands} commands)")),
            _ => None,
        };
        let left = room
            .saturating_sub(2)
            .saturating_sub(count.as_deref().map_or(0, |count| text_width(count, method)));
        let mut row =
            vec![(format!("$ {}", cut_words(first, left, glyphs.more, method)), Tone::Dim)];
        row.extend(count.map(|count| (count, Tone::Dim)));
        Some(row)
    }

    /// The same text, with the path of a file tool's call as the user knows it
    /// ([`short_path`]): `$SCRATCH/plan.md` in the conversation's scratch dir,
    /// `crates/app/src/lib.rs` in the turn's directory and `~/.ssh/config` in the home
    /// directory, as the Calls board draws them, also when the model wrote the whole
    /// path.
    #[must_use]
    pub(crate) fn shortened(mut self, bases: &Bases<'_>) -> CallText {
        if PATH_WORDS.contains(&self.name.as_str())
            && let Some(path) = self.lines.first_mut()
        {
            *path = short_path(path, bases);
        }
        // NOTE: an `apply_patch` names its files by whole path too, such as a file in
        // `$SCRATCH`.
        for file in &mut self.files {
            file.path = short_path(&file.path, bases);
            if let patch::Op::Move(to) = &mut file.op {
                *to = short_path(to, bases);
            }
        }
        self
    }
}

/// The words of a call whose first line is the path of one file.
const PATH_WORDS: &[&str] = &["read", "write", EDIT_TOOL];

/// The `$SCRATCH` of one conversation as a client knows it: the scratch root that
/// `hello` names and the conversation. The name of the dir is the conversation's when
/// [`scratch_name_is_of`] says so; no file is read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ScratchDir {
    root: PathBuf,
    conversation: ConversationId,
}

impl ScratchDir {
    /// The scratch dirs of `conversation` below `root`; `None` for an empty root, which
    /// a connection that names no paths gets.
    pub(crate) fn new(root: &Path, conversation: ConversationId) -> Option<ScratchDir> {
        (!root.as_os_str().is_empty())
            .then(|| ScratchDir { root: root.to_path_buf(), conversation })
    }

    /// The part of `path` below the conversation's dir, with no `..` in it; `None` for
    /// the dir itself and for a path outside it.
    fn rest<'p>(&self, path: &'p Path) -> Option<&'p Path> {
        let mut parts = path.strip_prefix(&self.root).ok()?.components();
        let Some(Component::Normal(name)) = parts.next() else { return None };
        let rest = parts.as_path();
        let plain = rest.components().all(|part| matches!(part, Component::Normal(_)));
        (plain
            && !rest.as_os_str().is_empty()
            && name.to_str().is_some_and(|name| scratch_name_is_of(name, self.conversation)))
        .then_some(rest)
    }
}

/// The places that a path of a file tool shows from, in this order: the conversation's
/// scratch dir as `$SCRATCH/`, the turn's directory, the home directory as `~/`.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Bases<'a> {
    pub(crate) scratch: Option<&'a ScratchDir>,
    pub(crate) cwd: Option<&'a Path>,
    pub(crate) home: Option<&'a Path>,
}

/// `path` as `$SCRATCH/<rest>` when it is an absolute path below the conversation's
/// scratch dir, else relative to `cwd` when it is below that, else with `~` for `home`
/// when it is below that, else as it is. A scratch dir comes first, so a turn whose
/// directory is in `$SCRATCH` still names its files there as `$SCRATCH/...`. A turn
/// that runs in the home directory names a path from `~`, as `~/p/app/README`, and not
/// as `p/app/README` (D13 of plan r017 slice 2), also for a relative input: such a path
/// is below the turn's directory, so the home directory is its base. A relative path
/// with `.` or `..` stays as it is.
pub(crate) fn short_path(path: &str, bases: &Bases<'_>) -> String {
    let whole = Path::new(path);
    if !whole.is_absolute() {
        let at_home = bases.cwd.is_some() && bases.cwd == bases.home;
        let plain = whole.components().all(|part| matches!(part, Component::Normal(_)));
        return if at_home && plain && !path.is_empty() {
            format!("~/{path}")
        } else {
            path.to_owned()
        };
    }
    if let Some(rest) = bases.scratch.and_then(|scratch| scratch.rest(whole)).and_then(Path::to_str)
    {
        return format!("$SCRATCH/{rest}");
    }
    let below = |root: Option<&Path>| {
        root.and_then(|root| whole.strip_prefix(root).ok())
            .filter(|rest| !rest.as_os_str().is_empty())
            .and_then(Path::to_str)
    };
    if let Some(rest) = below(bases.cwd.filter(|cwd| Some(*cwd) != bases.home)) {
        return rest.to_owned();
    }
    match below(bases.home) {
        Some(rest) => format!("~/{rest}"),
        None => path.to_owned(),
    }
}

/// What ends a row of a command that is cut after a space (`Glyphs::wrap`). The rows
/// after it are indented: the cut falls between two words, so the indent reads as the
/// space that is there. The mark is muted and is not part of the command.
#[cfg(test)]
pub(crate) const WRAP_MARK: &str = Glyphs::UNICODE.wrap;

/// What ends a row of a command that is cut inside a word, because no space fits in
/// the row (`Glyphs::word_cut`). The next row goes on at the same column as this one,
/// so no space shows where the command has none. The mark is muted, is not part of the
/// command, and is no shell syntax.
#[cfg(test)]
pub(crate) const WORD_MARK: &str = Glyphs::UNICODE.word_cut;

/// How a row of a command ends.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowEnd {
    /// The line ends in this row.
    Last,
    /// The row is cut after a space, and `Glyphs::wrap` follows.
    Space,
    /// The row is cut inside a word, and `Glyphs::word_cut` follows.
    Word,
}

/// One row of a line of a command, as [`wrap_command`] cuts it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CommandRow {
    pub(crate) text: String,
    /// The row comes after a cut at a space, so it is indented.
    pub(crate) indented: bool,
    pub(crate) end: RowEnd,
}

impl CommandRow {
    /// The mark after the row in `glyphs`, if any.
    pub(crate) fn mark_in(&self, glyphs: &Glyphs) -> Option<&'static str> {
        match self.end {
            RowEnd::Last => None,
            RowEnd::Space => Some(glyphs.wrap),
            RowEnd::Word => Some(glyphs.word_cut),
        }
    }
}

/// The widest mark that ends a cut row in either table of glyphs: a row keeps room for
/// it whatever the locale.
fn mark_width(method: WidthMethod) -> usize {
    [Glyphs::UNICODE, Glyphs::ASCII]
        .iter()
        .flat_map(|glyphs| [glyphs.wrap, glyphs.word_cut])
        .map(|mark| text_width(mark, method))
        .max()
        .unwrap_or(1)
}

/// The operators of a shell line after which a cut starts the next command on a row of
/// its own.
const OPERATORS: &[&str] = &["|", "||", "|&", "&&", ";"];

/// The rows of `line`, one line of a command that is safe to print, as a terminal that
/// counts widths by `method` shows them. A row has `room` columns, less `indent` from
/// the first cut at a space on, because the rows from there are indented. A row is cut
/// after the last pipe or other operator that fits when that fills at least half of the
/// row, else after the last space that fits when that does; else it is cut inside a
/// word, and the next row goes on at the same column. Its text and its
/// mark fit the row. Nothing of the line is left out.
pub(crate) fn wrap_command(
    line: &str,
    room: usize,
    indent: usize,
    method: WidthMethod,
) -> Vec<CommandRow> {
    let mark = mark_width(method);
    let mut rows = Vec::new();
    let mut left = line;
    let mut indented = false;
    loop {
        let here = if indented { room.saturating_sub(indent) } else { room }.max(1);
        if fits(left, here, method) {
            rows.push(CommandRow { text: left.to_owned(), indented, end: RowEnd::Last });
            return rows;
        }
        let budget = here.saturating_sub(mark);
        // `after_space` holds the end of the last space after a word, and the width up
        // to it; `after_operator` the same for the last space after a shell operator.
        let (mut end, mut used, mut after_space, mut word) = (0, 0, None, false);
        let mut after_operator = None;
        let mut previous = "";
        for piece in pieces(left, method) {
            let width = text_width(piece, method);
            // One piece at least, so every row takes something.
            if end > 0 && used + width > budget {
                break;
            }
            end += piece.len();
            used += width;
            if piece == " " {
                // NOTE: only a space after a word cuts: a row of spaces alone says
                // nothing.
                if word {
                    after_space = Some((end, used));
                }
                if OPERATORS.contains(&previous) {
                    after_operator = Some((end, used));
                }
            } else {
                word = true;
            }
            previous = piece;
        }
        // NOTE: a cut at a space early in the row would leave a short first word alone,
        // such as `cp \`, with the rest of the row empty: a space cuts only a row that
        // is at least half full, or one that the word after it cannot reach. A cut after
        // a pipe or another operator that fills half the row comes first, so the next
        // command starts a row (TM-Questions 11: `-type f | \`, then `awk ...`).
        let half = |width: usize| width * 2 >= here;
        let (cut, kind) = match (after_operator, after_space) {
            (Some((at, width)), _) if half(width) => (at, RowEnd::Space),
            (_, Some((at, width))) if at == end || half(width) => (at, RowEnd::Space),
            _ => (end, RowEnd::Word),
        };
        if cut >= left.len() {
            rows.push(CommandRow { text: left.to_owned(), indented, end: RowEnd::Last });
            return rows;
        }
        let (row, after) = left.split_at(cut);
        rows.push(CommandRow { text: row.to_owned(), indented, end: kind });
        left = after;
        indented |= kind == RowEnd::Space;
    }
}

/// The rows of `spans`, pieces of text with their tone, at `first` columns for the
/// first row and `rest` for each row after it: cut at spaces, and inside a word only
/// when the word alone is wider than a row. The spaces at a cut go. Nothing else of
/// the text is left out.
pub(crate) fn wrap_spans(
    spans: &[(String, Tone)],
    first: usize,
    rest: usize,
    method: WidthMethod,
) -> Vec<Vec<(String, Tone)>> {
    let mut rows: Vec<Vec<(String, Tone)>> = vec![Vec::new()];
    let mut used = 0;
    let mut room = first;
    for (text, tone) in spans {
        for token in runs(text) {
            let width = text_width(token, method);
            let space = token.starts_with(' ');
            if space && used == 0 && rows.len() > 1 {
                continue;
            }
            if used + width <= room {
                push_span(&mut rows, token, *tone);
                used += width;
                continue;
            }
            // NOTE: a row with nothing in it yet takes the word that does not fit, cut
            // to its room, so no row stays empty.
            if used > 0 {
                rows.push(Vec::new());
                used = 0;
                room = rest;
            }
            if space {
                continue;
            }
            let mut left = token;
            while !fits(left, room, method) {
                let mut end = 0;
                let mut taken = 0;
                for piece in pieces(left, method) {
                    let width = text_width(piece, method);
                    if end > 0 && taken + width > room {
                        break;
                    }
                    end += piece.len();
                    taken += width;
                }
                // NOTE: one piece that is wider than a row has the row to itself and shows
                // once.
                if end == left.len() {
                    break;
                }
                let (row, after) = left.split_at(end);
                push_span(&mut rows, row, *tone);
                rows.push(Vec::new());
                room = rest;
                left = after;
            }
            push_span(&mut rows, left, *tone);
            used = text_width(left, method);
        }
    }
    for row in &mut rows {
        if let Some((text, _)) = row.last_mut() {
            let kept = text.trim_end_matches(' ').len();
            text.truncate(kept);
        }
        row.retain(|(text, _)| !text.is_empty());
    }
    while rows.len() > 1 && rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
    rows
}

/// `text` as runs of spaces and runs of other characters.
pub(super) fn runs(text: &str) -> Vec<&str> {
    let mut tokens = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (at, c) in text.char_indices() {
        let is_space = c == ' ';
        if space.is_some_and(|was| was != is_space) {
            tokens.push(&text[start..at]);
            start = at;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        tokens.push(&text[start..]);
    }
    tokens
}

/// Adds `text` in `tone` to the last row, joined with a piece of the same tone.
pub(super) fn push_span(rows: &mut [Vec<(String, Tone)>], text: &str, tone: Tone) {
    if text.is_empty() {
        return;
    }
    let Some(row) = rows.last_mut() else { return };
    match row.last_mut() {
        Some((last, last_tone)) if *last_tone == tone => last.push_str(text),
        _ => row.push((text.to_owned(), tone)),
    }
}

/// The lines of a command, split at each newline, without the blank lines at its start
/// and its end, which run nothing. A command of only blanks has none.
pub(crate) fn command_lines(command: &str) -> Vec<&str> {
    let lines: Vec<&str> = command.split('\n').collect();
    let blank = |line: &&str| line.trim().is_empty();
    match (lines.iter().position(|line| !blank(line)), lines.iter().rposition(|line| !blank(line)))
    {
        (Some(start), Some(end)) => lines[start..=end].to_vec(),
        _ => Vec::new(),
    }
}

/// One line of a command, safe to print: a tab becomes a space, and every other control
/// character, a carriage return too, a visible stand-in, because the shell does not
/// read a carriage return as a space.
pub(crate) fn command_line(line: &str) -> String {
    line.chars().map(|c| if c == '\t' { ' ' } else { visible(c) }).collect()
}

/// Each line of a command of several lines, numbered and after `indent`, so the start
/// of each line shows also where a terminal wraps a long one; `None` for a command of
/// one line.
pub(crate) fn numbered_lines(command: &str, indent: &str) -> Option<Vec<String>> {
    let lines = command_lines(command);
    if lines.len() < 2 {
        return None;
    }
    let digits = lines.len().to_string().len();
    let numbered = lines
        .iter()
        .enumerate()
        .map(|(at, line)| {
            let number = at + 1;
            format!("{indent}{number:>digits$}  {}", command_line(line)).trim_end().to_owned()
        })
        .collect();
    Some(numbered)
}

/// The heading of a question about `tool` running `command`: `shell: run "ls -la"`, or
/// for a command of several lines `shell: run 2 lines:` and then each line on its own,
/// numbered. The whole command shows: the user approves exactly what runs.
pub(crate) fn run_heading(tool: &str, command: &str) -> Vec<String> {
    let tool = one_line(tool);
    match numbered_lines(command, "  ") {
        Some(numbered) => {
            let mut lines = vec![format!("{tool}: run {} lines:", numbered.len())];
            lines.extend(numbered);
            lines
        }
        None => {
            let line = command_lines(command)
                .first()
                .map_or_else(String::new, |line| command_line(line.trim_end_matches('\r')));
            vec![format!("{tool}: run \"{line}\"")]
        }
    }
}

/// The end of a tool call worth a line: a failure or a non-zero exit. `None` for a
/// call that went well.
pub(crate) fn tool_result(tool: &str, is_error: bool, exit_code: Option<i32>) -> Option<String> {
    match exit_code {
        Some(code) if code != 0 => Some(format!("{tool} exited with {code}")),
        _ if is_error => Some(format!("{tool} failed")),
        _ => None,
    }
}

/// The line of a call that efr refused before it ran, such as `shell refused: efr's
/// config (floor)`, with the daemon's reason.
pub(crate) fn refused(tool: &str, reason: &str) -> String {
    format!("{} refused: {}", one_line(tool), one_line(reason))
}

#[cfg(test)]
mod tests;
