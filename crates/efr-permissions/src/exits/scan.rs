//! A lenient split of a command line.
//!
//! [`analyze`](crate::command::analyze) fails closed: a line with a substitution, a
//! group or a redirection to a file is one opaque construct. Some readers must still
//! see the commands of such a line: the user's rules that ask or deny (through
//! [`rule_commands`](super::rule_commands)), the rows of a background job (through
//! [`lenient_commands`](super::lenient_commands)), the names of the declared writes of
//! full mode, and the delete guard. So this split reads every line: it takes quotes and
//! escapes as zsh does, splits on `;`, `&`, `|`, newlines, parentheses and braces that
//! stand alone, scans the text of every substitution as commands of its own, records
//! the targets of output redirections, and skips the body of a here-document. A `<` or
//! `>` in an arithmetic `(( ... ))` or `$(( ... ))`, or in a `[[ ... ]]` condition,
//! compares two values and writes no file.
//!
//! It may find a program too many, never one too few where it can see one: text
//! analysis can only add a question, and the sandbox holds what it misses.
//!
//! It reads substitutions inside substitutions down to [`MAX_DEPTH`] levels. Below that
//! level a substitution is code that efr does not read: one segment of its own stands
//! for it, and only the user approves a line that holds one.

use std::ops::Deref;
use std::sync::Arc;

use super::placed::KEYWORDS;

/// Stands in a word for text that only the shell knows: a substitution or a parameter
/// expansion. A word that holds it names no path the engine can resolve.
pub(super) const OPAQUE: char = '\u{1}';

/// How many substitutions deep the split reads, one in another. Each level holds a
/// frame of the split on the stack, and a line of 10,000 nested `$(` overflowed the
/// 2 MiB stack of a tokio worker, which aborted efrd with all its conversations. Below
/// this level the split reads no text and gives a [`Segment::too_deep`] segment.
pub(super) const MAX_DEPTH: usize = 64;

/// One simple command as the lenient split reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Segment {
    /// The words, quotes removed, assignments and redirections included as written.
    pub(super) words: Vec<String>,
    /// Each word of [`words`](Self::words) as the line wrote it, with its quotes and
    /// expansions, such as `"$X"/*`.
    pub(super) raw: Vec<String>,
    /// The targets of its output redirections, in order.
    pub(super) redirects: Vec<Redirect>,
    /// True when a `cd`, `pushd` or `popd` comes before it in the line, so where it
    /// runs is unknown.
    pub(super) after_cd: bool,
    /// The targets of the `cd` and `pushd` commands before it in the line, in order,
    /// when each one names one literal directory (`cd` alone names `~`); `None` when
    /// one of them goes where efr cannot read, such as `popd`, `cd -` or `cd "$X"`.
    /// Empty when no such command comes before it. Only the delete guard reads it
    /// (`critical.rs`); [`after_cd`](Self::after_cd) stays what the exits read.
    pub(super) cds: Option<Cds>,
    /// True for the segment that stands for a substitution below [`MAX_DEPTH`], whose
    /// text the split did not read: its words are `sh -c` and an [`OPAQUE`] script, so
    /// every reader that looks for code it cannot read finds it.
    pub(super) too_deep: bool,
}

/// The target of a `cd` or `pushd`, as [`Segment::words`] and [`Segment::raw`] hold it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct CdTarget {
    /// The word, quotes removed.
    pub(super) word: String,
    /// The word as the line wrote it.
    pub(super) raw: String,
}

/// The targets of the `cd`s before one segment: the first `end` targets of the line,
/// which all its segments share. A line of 10,000 `cd`s copied each list into each
/// segment, the square of its `cd`s: 10.7 s in `auto`.
#[derive(Debug, Clone)]
pub(super) struct Cds {
    all: Arc<[CdTarget]>,
    end: usize,
}

impl Deref for Cds {
    type Target = [CdTarget];

    fn deref(&self) -> &[CdTarget] {
        &self.all[..self.end]
    }
}

impl PartialEq for Cds {
    fn eq(&self, other: &Self) -> bool {
        **self == **other
    }
}

impl Eq for Cds {}

/// The target of an output redirection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Redirect {
    /// The target word, quotes removed.
    pub(super) target: String,
    /// True for `>>`, which appends instead of truncating.
    pub(super) append: bool,
}

/// The simple commands of `line`, in the order the split meets them; the commands of a
/// substitution come before the command that holds it.
pub(super) fn scan(line: &str) -> Vec<Segment> {
    scan_to(line, MAX_DEPTH)
}

/// [`scan`] with `max_depth` in place of [`MAX_DEPTH`].
fn scan_to(line: &str, max_depth: usize) -> Vec<Segment> {
    let chars: Vec<char> = line.chars().collect();
    let mut out = Vec::new();
    scan_into(&chars, &mut out, Depth { at: 0, max: max_depth });
    // NOTE: the targets of the line in one list, and for each segment whether a `cd`
    // came before it and how many targets it sees: `None` once a `cd` went where efr
    // cannot read, for that segment and every later one.
    let mut targets: Vec<CdTarget> = Vec::new();
    let mut each: Vec<(bool, Option<usize>)> = Vec::with_capacity(out.len());
    let (mut after_cd, mut lost) = (false, false);
    for segment in &out {
        each.push((after_cd, (!lost).then_some(targets.len())));
        let Some(at) = segment.words.iter().position(|word| !is_assignment(word)) else {
            continue;
        };
        let Some(at) = past_builtin(&segment.words, at) else { continue };
        // NOTE: `chdir` is the zsh name of `cd`.
        let program = match segment.words[at].as_str() {
            "chdir" => "cd",
            program => program,
        };
        if matches!(program, "cd" | "pushd" | "popd") {
            after_cd = true;
            let target = if program == "popd" { None } else { cd_target(segment, at + 1) };
            match target {
                Some(target) if !lost => targets.push(target),
                Some(_) => {}
                None => lost = true,
            }
        }
    }
    let all: Arc<[CdTarget]> = targets.into();
    for (segment, (after_cd, end)) in out.iter_mut().zip(each) {
        segment.after_cd = after_cd;
        segment.cds = end.map(|end| Cds { all: Arc::clone(&all), end });
    }
    out
}

/// Where the program of `words` stands, from `at`: past `builtin` and `command` with
/// their options, so `builtin cd ~` is a `cd`. `None` for `command -v` and `command
/// -V`, which only look a name up.
fn past_builtin(words: &[String], mut at: usize) -> Option<usize> {
    while words.get(at).is_some_and(|word| matches!(word.as_str(), "builtin" | "command")) {
        at += 1;
        while let Some(option) =
            words.get(at).filter(|word| word.starts_with('-') && word.len() > 1)
        {
            if matches!(option.as_str(), "-v" | "-V") {
                return None;
            }
            at += 1;
        }
    }
    (at < words.len()).then_some(at)
}

/// The one literal directory that a `cd` or `pushd` whose operands start at `from`
/// goes to: its operand past the options, or `~` with no operand. `None` for `cd -`,
/// a stack entry such as `+1`, two operands (the replace form of zsh) and a word with
/// a pattern; a word with an expansion keeps it, and the reader decides.
fn cd_target(segment: &Segment, from: usize) -> Option<CdTarget> {
    let words = segment.words.get(from..).unwrap_or_default();
    let operands: Vec<usize> = words
        .iter()
        .enumerate()
        .filter(|(_, word)| !(word.starts_with('-') && word.len() > 1))
        .map(|(at, _)| from + at)
        .collect();
    match operands.as_slice() {
        [] => Some(CdTarget { word: "~".to_owned(), raw: "~".to_owned() }),
        [at] => {
            let word = &segment.words[*at];
            let plain = !word.is_empty()
                && word != "-"
                && !word.starts_with('+')
                && !word.contains(['*', '?', '[']);
            plain.then(|| CdTarget {
                word: word.clone(),
                raw: segment.raw.get(*at).cloned().unwrap_or_else(|| word.clone()),
            })
        }
        _ => None,
    }
}

/// True when `word` is `NAME=value` or `NAME+=value`.
pub(super) fn is_assignment(word: &str) -> bool {
    let Some((name, _)) = word.split_once('=') else {
        return false;
    };
    let name = name.strip_suffix('+').unwrap_or(name);
    let mut chars = name.chars();
    chars.next().is_some_and(|first| first.is_ascii_alphabetic() || first == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// What the next word is, after a redirection operator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pending {
    /// The target of an output redirection.
    Output { append: bool },
    /// A file that the command reads, or a here-string: no target.
    Input,
    /// The delimiter of a here-document.
    HereDocument { strip_tabs: bool },
}

/// How deep the text being read lies: `at` substitutions in, of at most `max`.
#[derive(Debug, Clone, Copy)]
struct Depth {
    at: usize,
    max: usize,
}

/// The segment that stands for a substitution below [`MAX_DEPTH`]: `sh -c` with a
/// script that efr does not read, which only the user approves.
fn unread_segment() -> Segment {
    let words: Vec<String> = ["sh", "-c", &OPAQUE.to_string()].map(str::to_owned).into();
    Segment { raw: words.clone(), words, too_deep: true, ..Segment::default() }
}

/// The simple command being read.
#[derive(Debug, Default)]
struct Building {
    words: Vec<String>,
    /// The words of [`words`](Self::words) as the line wrote them.
    raw: Vec<String>,
    redirects: Vec<Redirect>,
    word: String,
    /// Where the word being read starts in the line.
    start: usize,
    /// True when the word being read has a quote, so an empty word still counts.
    quoted: bool,
    pending: Option<Pending>,
    /// The here-documents whose bodies follow the next newline.
    here_documents: Vec<(String, bool)>,
    /// True inside a `[[ ... ]]` condition, also past its `&&` and `||`.
    condition: bool,
}

impl Building {
    fn in_word(&self) -> bool {
        !self.word.is_empty() || self.quoted
    }

    /// Ends the word being read, which ends before `end` in `chars`.
    fn end_word(&mut self, chars: &[char], end: usize) {
        if !self.in_word() {
            return;
        }
        let word = std::mem::take(&mut self.word);
        self.quoted = false;
        match self.pending.take() {
            Some(Pending::Output { append }) => {
                self.redirects.push(Redirect { target: word, append });
            }
            Some(Pending::Input) => {}
            Some(Pending::HereDocument { strip_tabs }) => {
                self.here_documents.push((word, strip_tabs));
            }
            None if self.words.is_empty() && matches!(word.as_str(), "{" | "}") => {}
            None => {
                let raw: String = chars
                    .get(self.start..end.min(chars.len()))
                    .unwrap_or_default()
                    .iter()
                    .collect();
                // NOTE: only `[[` without quotes, as the first word past the reserved
                // words, starts a condition; `"[["` is a program, and its `>` writes.
                if raw == "[[" && leads(&self.raw, &[]) {
                    self.condition = true;
                } else if raw == "]]" {
                    self.condition = false;
                }
                self.raw.push(raw);
                self.words.push(word);
            }
        }
    }

    /// Ends the simple command being read, which ends before `end` in `chars`.
    fn end_segment(&mut self, chars: &[char], end: usize, out: &mut Vec<Segment>) {
        self.end_word(chars, end);
        self.pending = None;
        if self.words.is_empty() && self.redirects.is_empty() {
            return;
        }
        out.push(Segment {
            words: std::mem::take(&mut self.words),
            raw: std::mem::take(&mut self.raw),
            redirects: std::mem::take(&mut self.redirects),
            after_cd: false,
            cds: None,
            too_deep: false,
        });
    }
}

fn scan_into(chars: &[char], out: &mut Vec<Segment>, depth: Depth) {
    let mut building = Building::default();
    let mut at = 0;
    while let Some(&c) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        if !building.in_word() {
            building.start = at;
        }
        match c {
            ' ' | '\t' => {
                building.end_word(chars, at);
                at += 1;
            }
            '\n' => {
                building.condition = false;
                building.end_segment(chars, at, out);
                at += 1;
                let bodies = std::mem::take(&mut building.here_documents);
                at = skip_here_documents(chars, at, &bodies);
            }
            '(' if !building.in_word()
                && building.pending.is_none()
                && leads(&building.raw, &["for"])
                && let Some(end) = arithmetic_end(chars, at) =>
            {
                // NOTE: an arithmetic command, such as `(( p > 90 ))` or the head of
                // `for (( i = 0; i < 3; i++ ))`, runs no command and writes no file.
                building.end_segment(chars, at, out);
                at = end + 1;
            }
            ';' | '|' | '(' | ')' => {
                if c != '|' {
                    building.condition = false;
                }
                building.end_segment(chars, at, out);
                at += 1;
            }
            '&' if next == Some('>') => {
                building.end_word(chars, at);
                at += 2;
                let append = chars.get(at) == Some(&'>');
                if append {
                    at += 1;
                }
                if matches!(chars.get(at), Some('|' | '!')) {
                    at += 1;
                }
                building.pending = Some(Pending::Output { append });
            }
            '&' => {
                building.end_segment(chars, at, out);
                at += 1;
            }
            '<' | '>' if next == Some('(') && !building.in_word() => {
                at = substitution(chars, at + 1, out, &mut building, depth);
            }
            '<' | '>' if building.condition => {
                // NOTE: in `[[ a > b ]]` the operator compares two strings.
                building.end_word(chars, at);
                at += 1;
            }
            '<' | '>' => {
                if !building.quoted && building.word.chars().all(|c| c.is_ascii_digit()) {
                    // NOTE: digits right before the operator name a descriptor.
                    building.word.clear();
                } else {
                    building.end_word(chars, at);
                }
                at = redirection(chars, at, &mut building);
            }
            '\'' => {
                building.quoted = true;
                at += 1;
                while let Some(&quoted) = chars.get(at) {
                    at += 1;
                    if quoted == '\'' {
                        break;
                    }
                    building.word.push(quoted);
                }
            }
            '"' => {
                building.quoted = true;
                at = double_quoted(chars, at + 1, out, &mut building, depth);
            }
            '\\' => {
                match next {
                    Some('\n') | None => {}
                    Some(escaped) => {
                        building.quoted = true;
                        building.word.push(escaped);
                    }
                }
                at += 2;
            }
            '$' => at = dollar(chars, at, out, &mut building, depth),
            '`' => at = backquoted(chars, at + 1, out, &mut building, depth),
            '=' if next == Some('(') && !building.in_word() => {
                at = substitution(chars, at + 1, out, &mut building, depth);
            }
            '#' if !building.in_word() => {
                while chars.get(at).is_some_and(|&c| c != '\n') {
                    at += 1;
                }
            }
            c => {
                building.word.push(c);
                at += 1;
            }
        }
    }
    building.end_segment(chars, chars.len(), out);
}

/// A redirection operator at `at`, which is `<` or `>`; returns where it ends.
fn redirection(chars: &[char], mut at: usize, building: &mut Building) -> usize {
    let first = chars.get(at).copied().unwrap_or('>');
    at += 1;
    let next = chars.get(at).copied();
    building.pending = match (first, next) {
        ('<', Some('<')) => {
            at += 1;
            if chars.get(at) == Some(&'<') {
                at += 1;
                Some(Pending::Input)
            } else {
                let strip_tabs = chars.get(at) == Some(&'-');
                if strip_tabs {
                    at += 1;
                }
                Some(Pending::HereDocument { strip_tabs })
            }
        }
        ('<', Some('>')) => {
            at += 1;
            Some(Pending::Output { append: false })
        }
        (_, Some('&')) => {
            at += 1;
            let start = at;
            while chars.get(at).is_some_and(|c| c.is_ascii_digit() || *c == '-') {
                at += 1;
            }
            if at > start || first == '<' {
                // A copy or a close of a descriptor writes no file.
                None
            } else {
                Some(Pending::Output { append: false })
            }
        }
        ('<', _) => Some(Pending::Input),
        (_, Some('>')) => {
            at += 1;
            if matches!(chars.get(at), Some('|' | '!')) {
                at += 1;
            }
            Some(Pending::Output { append: true })
        }
        (_, Some('|' | '!')) => {
            at += 1;
            Some(Pending::Output { append: false })
        }
        _ => Some(Pending::Output { append: false }),
    };
    at
}

/// The rest of a double-quoted string from `at`; returns where it ends.
fn double_quoted(
    chars: &[char],
    mut at: usize,
    out: &mut Vec<Segment>,
    building: &mut Building,
    depth: Depth,
) -> usize {
    while let Some(&c) = chars.get(at) {
        match c {
            '"' => return at + 1,
            '\\' => {
                match chars.get(at + 1) {
                    Some(escaped @ ('$' | '`' | '"' | '\\')) => building.word.push(*escaped),
                    Some('\n') | None => {}
                    Some(other) => {
                        building.word.push('\\');
                        building.word.push(*other);
                    }
                }
                at += 2;
            }
            '$' => at = dollar(chars, at, out, building, depth),
            '`' => at = backquoted(chars, at + 1, out, building, depth),
            c => {
                building.word.push(c);
                at += 1;
            }
        }
    }
    at
}

/// A `$` at `at`: a substitution, an expansion or a quote; returns where it ends.
fn dollar(
    chars: &[char],
    at: usize,
    out: &mut Vec<Segment>,
    building: &mut Building,
    depth: Depth,
) -> usize {
    match chars.get(at + 1) {
        Some('(') => match arithmetic_end(chars, at + 1) {
            // NOTE: `$(( p > 90 ))` is a number, not a command.
            Some(end) => {
                building.word.push(OPAQUE);
                end + 1
            }
            None => substitution(chars, at + 1, out, building, depth),
        },
        Some('{') => {
            building.word.push(OPAQUE);
            closing(chars, at + 1, '{', '}') + 1
        }
        Some('\'') => {
            // `$'...'`: a quote with escapes, whose text is plain.
            building.quoted = true;
            let mut end = at + 2;
            while let Some(&c) = chars.get(end) {
                end += 1;
                match c {
                    '\'' => break,
                    '\\' => {
                        if let Some(&escaped) = chars.get(end) {
                            building.word.push(escaped);
                            end += 1;
                        }
                    }
                    c => building.word.push(c),
                }
            }
            end
        }
        next => {
            building.word.push(OPAQUE);
            parameter_end(chars, at + 1, next.copied())
        }
    }
}

/// Where the name of a plain parameter expansion that starts at `at` ends, after its
/// `$`: a name of letters, digits and `_`, or one special character such as `?` or
/// `1`. So `$X/y` gives one [`OPAQUE`] and `/y`, and the empty reading of the delete
/// guard drops the whole expansion.
fn parameter_end(chars: &[char], at: usize, first: Option<char>) -> usize {
    match first {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {
            let mut end = at;
            while chars.get(end).is_some_and(|c| c.is_ascii_alphanumeric() || *c == '_') {
                end += 1;
            }
            end
        }
        Some(c) if c.is_ascii_digit() || matches!(c, '?' | '$' | '#' | '@' | '*' | '!' | '-') => {
            at + 1
        }
        _ => at,
    }
}

/// A substitution whose `(` is at `open`: its text is scanned as commands of its own,
/// and the word gets [`OPAQUE`]. Returns where it ends.
fn substitution(
    chars: &[char],
    open: usize,
    out: &mut Vec<Segment>,
    building: &mut Building,
    depth: Depth,
) -> usize {
    let close = closing(chars, open, '(', ')');
    let inner = chars.get(open + 1..close.min(chars.len())).unwrap_or_default();
    nested(inner, out, depth);
    building.word.push(OPAQUE);
    close + 1
}

/// A backquoted substitution whose text starts at `at`; returns where it ends.
fn backquoted(
    chars: &[char],
    at: usize,
    out: &mut Vec<Segment>,
    building: &mut Building,
    depth: Depth,
) -> usize {
    let mut end = at;
    while let Some(&c) = chars.get(end) {
        match c {
            '`' => break,
            '\\' => end += 2,
            _ => end += 1,
        }
    }
    let inner = chars.get(at..end.min(chars.len())).unwrap_or_default();
    nested(inner, out, depth);
    building.word.push(OPAQUE);
    end + 1
}

/// Reads `inner`, the text of a substitution in text at `depth`, as commands of its
/// own; below the deepest level it reads, one [`unread_segment`] stands for it.
fn nested(inner: &[char], out: &mut Vec<Segment>, depth: Depth) {
    if depth.at < depth.max {
        scan_into(inner, out, Depth { at: depth.at + 1, ..depth });
    } else {
        out.push(unread_segment());
    }
}

/// The names of the expansions of `raw`, one word as the line wrote it, in the order
/// of the [`OPAQUE`] marks that the split gives the word: `$BUILD` for `$BUILD` and
/// `${BUILD:-x}`, `$1` for `$1`, and for a substitution its opening, its first word and
/// its second word when that is no option, such as `$(git rev-parse …)`. The delete
/// guard names them in a refusal of the empty reading (efr's r017 slice 2 plan, D23).
/// It reads the word with the rules of the split; only the names change, never what
/// the split reads.
pub(super) fn expansion_names(raw: &str) -> Vec<String> {
    let chars: Vec<char> = raw.chars().collect();
    let mut names = Vec::new();
    let mut quoted = false;
    let mut at = 0;
    // NOTE: a process substitution starts a word, as the split reads it.
    if let ['<' | '>' | '=', '(', ..] = chars.as_slice() {
        let close = closing(&chars, 1, '(', ')');
        names.push(command_name(&chars, 0, close));
        at = close + 1;
    }
    while let Some(&c) = chars.get(at) {
        match c {
            '\\' => at += 2,
            '\'' if !quoted => at = closing_quote(&chars, at + 1),
            '"' => {
                quoted = !quoted;
                at += 1;
            }
            '`' => {
                let mut end = at + 1;
                while let Some(&c) = chars.get(end) {
                    match c {
                        '`' => break,
                        '\\' => end += 2,
                        _ => end += 1,
                    }
                }
                let end = end.min(chars.len());
                names.push(command_name(&chars, at, end));
                at = end + 1;
            }
            '$' => at = dollar_name(&chars, at, &mut names),
            _ => at += 1,
        }
    }
    names
}

/// Reads the expansion whose `$` is at `at`, adds its name to `names` when the split
/// gives it an [`OPAQUE`] mark, and returns where it ends.
fn dollar_name(chars: &[char], at: usize, names: &mut Vec<String>) -> usize {
    match chars.get(at + 1) {
        Some('(') => {
            if let Some(end) = arithmetic_end(chars, at + 1) {
                names.push("$((…))".to_owned());
                return end + 1;
            }
            let close = closing(chars, at + 1, '(', ')');
            names.push(command_name(chars, at, close));
            close + 1
        }
        Some('{') => {
            let close = closing(chars, at + 1, '{', '}');
            let name: String = chars
                .get(at + 2..close)
                .unwrap_or_default()
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || **c == '_')
                .collect();
            names.push(if name.is_empty() { "${…}".to_owned() } else { format!("${name}") });
            close + 1
        }
        Some('\'') => {
            // NOTE: `$'...'` is a quote, with no mark.
            let mut end = at + 2;
            while let Some(&c) = chars.get(end) {
                end += if c == '\\' { 2 } else { 1 };
                if c == '\'' {
                    break;
                }
            }
            end
        }
        next => {
            let end = parameter_end(chars, at + 1, next.copied());
            let name: String = chars.get(at..end).unwrap_or_default().iter().collect();
            names.push(name);
            end
        }
    }
}

/// The name of the substitution that opens at `open` and whose closing mark is at
/// `close`: its opening, its first word, its second word when that is no option, and
/// ` …` when it leaves words out, such as `$(git rev-parse …)` or `` `pwd` ``.
fn command_name(chars: &[char], open: usize, close: usize) -> String {
    let opening: String = chars[open..=open + usize::from(chars[open] != '`')].iter().collect();
    let closing = if chars[open] == '`' { "`" } else { ")" };
    let inner: String =
        chars.get(opening.chars().count() + open..close).unwrap_or_default().iter().collect();
    let mut words = inner.split_whitespace();
    let mut shown: Vec<&str> = words.next().into_iter().collect();
    let mut rest = words.peekable();
    if let Some(second) = rest.next_if(|second| !second.starts_with('-')) {
        shown.push(second);
    }
    let more = if rest.peek().is_some() { " …" } else { "" };
    format!("{opening}{}{more}{closing}", shown.join(" "))
}

/// Where the single-quoted text that starts at `at` ends, past its closing quote.
fn closing_quote(chars: &[char], at: usize) -> usize {
    chars
        .get(at..)
        .and_then(|rest| rest.iter().position(|&c| c == '\''))
        .map_or(chars.len(), |end| at + end + 1)
}

/// True when `raw`, the words of a simple command before a `((` or `[[`, as the line
/// wrote them, are only reserved words of [`KEYWORDS`] or of `also`, as in
/// `if (( p > 90 ))`: then the `((` or `[[` starts a compound command.
fn leads(raw: &[String], also: &[&str]) -> bool {
    raw.iter().all(|word| KEYWORDS.contains(&word.as_str()) || also.contains(&word.as_str()))
}

/// The most characters that [`arithmetic_end`] reads for one `((`. Each `(` of a line
/// may start a scan, so without a cap a line of many `(` costs the square of its length.
const MAX_ARITHMETIC: usize = 256;

/// Where the `))` that ends the arithmetic `((` at `open` ends, as the shell reads
/// `(( p > 90 ))`: the `)` that closes the inner `(` comes right before the one that
/// closes the outer. `None` when the text is a nested subshell, such as
/// `((cd x) && ls)`, when it holds a quote, a backslash or a substitution, and past
/// [`MAX_ARITHMETIC`] characters; the split then reads the text as commands as before.
// NOTE: `efr-stdx/src/shell_words.rs` has the same function for the paths that
// the shell tool declares, since that crate cannot name this one.
fn arithmetic_end(chars: &[char], open: usize) -> Option<usize> {
    if chars.get(open + 1) != Some(&'(') {
        return None;
    }
    let chars = chars.get(..open.saturating_add(MAX_ARITHMETIC).min(chars.len()))?;
    let mut depth = 0usize;
    let mut at = open + 2;
    while let Some(&c) = chars.get(at) {
        match c {
            '(' => depth += 1,
            ')' if depth > 0 => depth -= 1,
            ')' => return (chars.get(at + 1) == Some(&')')).then_some(at + 1),
            '\'' | '"' | '\\' | '`' => return None,
            '$' if chars.get(at + 1) == Some(&'(') => return None,
            _ => {}
        }
        at += 1;
    }
    None
}

/// The position of the bracket that closes the one at `open`, past nested pairs and
/// quotes, or the end of the line.
fn closing(chars: &[char], open: usize, left: char, right: char) -> usize {
    let mut depth = 0usize;
    let mut at = open;
    while let Some(&c) = chars.get(at) {
        match c {
            '\\' => at += 1,
            '\'' => {
                at += 1;
                while chars.get(at).is_some_and(|&c| c != '\'') {
                    at += 1;
                }
            }
            '"' => {
                at += 1;
                while let Some(&c) = chars.get(at) {
                    match c {
                        '"' => break,
                        '\\' => at += 1,
                        _ => {}
                    }
                    at += 1;
                }
            }
            c if c == left => depth += 1,
            c if c == right => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at;
                }
            }
            _ => {}
        }
        at += 1;
    }
    chars.len()
}

/// Skips the bodies of `bodies`, the here-documents of the line that just ended, from
/// `at`; returns where the next command starts.
fn skip_here_documents(chars: &[char], mut at: usize, bodies: &[(String, bool)]) -> usize {
    for (delimiter, strip_tabs) in bodies {
        while at < chars.len() {
            let end = chars[at..].iter().position(|&c| c == '\n').map_or(chars.len(), |n| at + n);
            let line: String = chars[at..end].iter().collect();
            let line = if *strip_tabs { line.trim_start_matches('\t') } else { line.as_str() };
            at = (end + 1).min(chars.len());
            if line == delimiter {
                break;
            }
        }
    }
    at
}

#[cfg(test)]
mod tests;
