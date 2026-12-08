//! The facts of a command line that a view of a call shows and that the quiet rule of
//! a probe reads ([`facts`]). This is a second pass over the text: [`super::split`]
//! gives the same [`super::Line`] with or without it.
//!
//! The pass reads quotes, substitutions, here-documents and the compound commands of
//! zsh (`if`, `case`, `for`, `select`, `while`, `until`, `{ }`, `( )`, `(( ))` and
//! `[[ ]]`), so that it knows which commands stand at the top level of the line. It
//! never fails: when it cannot place the last command, the facts have no
//! [`LineFacts::last`].

use std::collections::HashMap;

use super::{GIT_VALUE_OPTIONS, arithmetic_end, is_assignment};

/// What [`facts`] finds in a command line.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LineFacts {
    /// The number of top-level pipelines: 4 for
    /// `which rex; systemctl --user list-unit-files | rg -i rex; ...` with two more.
    /// A compound command, such as `if ... fi` or `( ... )`, counts as one.
    pub commands: usize,
    /// The base name of the program of each top-level simple command, pipeline stages
    /// too, in the order of first use, with how often it comes: `which` 1,
    /// `systemctl` 2, `rg` 3. Leading `NAME=value` words do not count, and neither do
    /// the commands inside a compound command or a substitution, nor a program that an
    /// expansion gives.
    pub programs: Vec<(String, usize)>,
    /// The number of body lines of the here-documents of the line, without their end
    /// lines; `None` when the line holds no here-document.
    pub heredoc_lines: Option<usize>,
    /// The byte offsets right after each top-level `;`, `&&`, `||` and newline, where a
    /// view can start a new row. Operators with only blanks between them give one
    /// offset, the last one. No offset has only blanks before it or after it.
    pub breaks: Vec<usize>,
    /// The last command of the line, or `None` when the pass cannot place it: an
    /// unclosed quote or group, a compound command, or a last pipeline that `!` negates
    /// or that `&` runs in the background.
    pub last: Option<LastCommand>,
}

/// A simple command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Stage {
    /// The program as written, past leading `NAME=value` words, unquoted.
    pub program: String,
    /// The words after the program, unquoted, without redirections.
    pub args: Vec<String>,
}

/// Where the standard error of a command goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stderr {
    /// To the stderr of the line, which the terminal shows: no redirection of fd 2.
    Terminal,
    /// Nowhere: fd 2 goes to `/dev/null` or is closed (`2>/dev/null`, `&>/dev/null`,
    /// `>/dev/null 2>&1`, `2>&-`).
    Hidden,
    /// Somewhere else: a file, the output (`2>&1`), another descriptor, or a pipe
    /// (`|&`).
    Elsewhere,
}

impl Stderr {
    /// The stderr of two commands together: elsewhere when one goes elsewhere, else
    /// to the terminal when one goes there, else hidden.
    pub fn and(self, other: Stderr) -> Stderr {
        match (self, other) {
            (Stderr::Elsewhere, _) | (_, Stderr::Elsewhere) => Stderr::Elsewhere,
            (Stderr::Terminal, _) | (_, Stderr::Terminal) => Stderr::Terminal,
            (Stderr::Hidden, Stderr::Hidden) => Stderr::Hidden,
        }
    }
}

/// The last command of a line and the `&&` or `||` list that it ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommand {
    /// The last stage of the last top-level pipeline.
    pub stage: Stage,
    /// The stderr of that whole pipeline: an earlier stage that writes to the terminal
    /// counts too.
    pub stderr: Stderr,
    /// Each pipeline before the last one in the same `&&` or `||` list, in order. The
    /// list starts at the start of the line, or after `;`, a newline or `&`.
    pub list: Vec<Member>,
    /// True when the list starts the line: no command runs before it, so zsh's
    /// `errexit` cannot end the line with the code of an earlier command.
    pub starts_line: bool,
    /// True when the last pipeline or a pipeline of its list has more than one stage:
    /// with zsh's `pipefail`, an earlier stage can give the exit code.
    pub piped: bool,
}

/// A pipeline before the last one in its `&&` or `||` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Member {
    /// What the pipeline is.
    pub kind: MemberKind,
    /// The stderr of the whole pipeline.
    pub stderr: Stderr,
}

/// What a pipeline before the last command is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemberKind {
    /// Its last stage is a probe ([`is_probe`]).
    Probe,
    /// A plain `cd` with at most one argument.
    Cd,
    /// Anything else, also a compound command and a negated pipeline.
    Other,
}

/// True when `stage` only asks a question and says the answer with its exit code: `rg`,
/// `grep`, `which`, `type`, `test`, `[`, `[[`, `diff`, `cmp`, `pgrep`, `pidof`;
/// `command -v`; `git grep` and `git diff --quiet`, past the options of git itself;
/// `systemctl` whose first word that is no option starts with `is-`. A wrapper such as
/// `sudo`, `env` or `timeout` is no probe.
pub fn is_probe(stage: &Stage) -> bool {
    probes(&stage.program, &stage.args)
}

/// [`is_probe`] for the command `program` with `args`.
fn probes(program: &str, args: &[String]) -> bool {
    let program = program.rsplit('/').next().unwrap_or(program);
    match program {
        "rg" | "grep" | "which" | "type" | "test" | "[" | "[[" | "diff" | "cmp" | "pgrep"
        | "pidof" => true,
        "command" => args
            .iter()
            .take_while(|arg| arg.starts_with('-') && !arg.starts_with("--"))
            .any(|arg| arg.contains('v')),
        "git" => {
            let mut args = args.iter();
            while let Some(arg) = args.next() {
                if GIT_VALUE_OPTIONS.contains(&arg.as_str()) {
                    args.next();
                } else if !arg.starts_with('-') {
                    return match arg.as_str() {
                        "grep" => true,
                        "diff" => args.any(|arg| arg == "--quiet"),
                        _ => false,
                    };
                }
            }
            false
        }
        "systemctl" => {
            args.iter().find(|arg| !arg.starts_with('-')).is_some_and(|arg| arg.starts_with("is-"))
        }
        _ => false,
    }
}

/// The facts of `line`. It never fails and never panics; what it cannot read, it reads
/// as text.
pub fn facts(line: &str) -> LineFacts {
    let mut scanner = Scanner::new(line);
    scanner.run();
    scanner.finish()
}

/// A compound command that is open.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Frame {
    If,
    Case,
    /// `for`, `select`, `while` or `until`, up to its `done`.
    Loop,
    Brace,
    Paren,
}

/// A quoted or nested text that [`Scanner::skip`] reads past.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nest {
    Single,
    /// `$'...'`, where a backslash escapes a quote.
    AnsiC,
    Double,
    Backtick,
    Paren,
    Brace,
}

/// Where a redirection sends its descriptor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum To {
    /// `/dev/null`, or a closed descriptor.
    Null,
    File,
    /// A copy of another descriptor.
    Copy(u32),
}

/// Where a descriptor of a stage goes after its redirections.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Dest {
    /// The standard output of the whole line.
    Out,
    /// The standard error of the whole line: the only place that efr can count.
    Err,
    Null,
    /// A file, a pipe or another descriptor.
    Elsewhere,
}

/// Where the word being read goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Word,
    /// The file of a redirection of `fd`, or of fd 1 and fd 2 when `both`.
    Target {
        fd: u32,
        both: bool,
    },
    /// The word after `>&` or `<&`: a descriptor, `-`, or for a `>&` with no number a
    /// file for fd 1 and fd 2.
    Copy {
        fd: u32,
        both: bool,
    },
    /// The end word of a here-document; `strip` for `<<-`.
    Delimiter {
        strip: bool,
    },
}

/// How a pipeline joins the one before it in a list of the shell.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
enum ListJoint {
    /// At the start of the line, or after `;`, a newline or `&`.
    #[default]
    Start,
    And,
    Or,
}

#[derive(Debug, Default)]
struct WordText {
    text: String,
    /// True when a quote or a backslash made part of the word, so it is no keyword.
    quoted: bool,
}

#[derive(Debug, Default)]
struct RawStage {
    words: Vec<String>,
    /// True for a compound command: a group, a subshell or a keyword such as `if`.
    compound: bool,
    redirects: Vec<(u32, To)>,
    stderr: Option<Stderr>,
}

impl RawStage {
    fn is_empty(&self) -> bool {
        self.words.is_empty() && !self.compound && self.redirects.is_empty()
    }

    /// The program and the arguments of the simple command of the stage, borrowed;
    /// `None` for a compound command and for a stage of only assignments or
    /// redirections.
    fn command(&self) -> Option<(&str, &[String])> {
        if self.compound {
            return None;
        }
        let at = self.words.iter().position(|word| !is_assignment(word))?;
        Some((&self.words[at], &self.words[at + 1..]))
    }

    /// The program of the simple command of the stage ([`command`](Self::command)).
    fn program(&self) -> Option<&str> {
        self.command().map(|(program, _)| program)
    }

    /// The simple command of the stage, owned ([`command`](Self::command)).
    fn simple(&self) -> Option<Stage> {
        let (program, args) = self.command()?;
        Some(Stage { program: program.to_owned(), args: args.to_vec() })
    }

    /// Where fd 2 goes after the redirections in order; fd 1 starts at the pipe when
    /// a `|` follows, and `|&` sends fd 2 where fd 1 goes at the end. A copy to fd 1
    /// (`2>&1`) goes elsewhere unless fd 1 goes to `/dev/null` or to fd 2: the error
    /// text then stands in the output, where no count of stderr sees it.
    fn eval_stderr(&self, pipe: Option<bool>) -> Stderr {
        let mut out = if pipe.is_some() { Dest::Elsewhere } else { Dest::Out };
        let mut err = Dest::Err;
        for &(fd, to) in &self.redirects {
            let dest = match to {
                To::Null => Dest::Null,
                To::File => Dest::Elsewhere,
                To::Copy(1) => out,
                To::Copy(2) => err,
                To::Copy(_) => Dest::Elsewhere,
            };
            match fd {
                1 => out = dest,
                2 => err = dest,
                _ => {}
            }
        }
        if pipe == Some(true) {
            err = out;
        }
        match err {
            Dest::Err => Stderr::Terminal,
            Dest::Null => Stderr::Hidden,
            Dest::Out | Dest::Elsewhere => Stderr::Elsewhere,
        }
    }
}

#[derive(Debug, Default)]
struct Pipeline {
    stages: Vec<RawStage>,
    joint: ListJoint,
    negated: bool,
    background: bool,
}

impl Pipeline {
    fn stderr(&self) -> Stderr {
        self.stages
            .iter()
            .map(|stage| stage.stderr.unwrap_or(Stderr::Terminal))
            .fold(Stderr::Hidden, Stderr::and)
    }

    fn member(&self) -> Member {
        let last = self.stages.last().and_then(RawStage::command);
        let kind = match last {
            _ if self.negated => MemberKind::Other,
            Some((program, args)) if probes(program, args) => MemberKind::Probe,
            Some((program, args))
                if self.stages.len() == 1 && program == "cd" && args.len() <= 1 =>
            {
                MemberKind::Cd
            }
            _ => MemberKind::Other,
        };
        Member { kind, stderr: self.stderr() }
    }
}

struct Scanner<'l> {
    line: &'l str,
    chars: Vec<char>,
    /// The byte offset of each character, and the length of the line at the end.
    offsets: Vec<usize>,
    at: usize,
    frames: Vec<Frame>,
    /// True when the pass cannot place the last command.
    broken: bool,
    word: Option<WordText>,
    slot: Slot,
    /// True where a word starts a command, so a keyword there is one.
    command: bool,
    /// True inside `[[ ... ]]`, where `&&`, `<` and parentheses belong to the condition.
    condition: bool,
    stage: RawStage,
    pipeline: Pipeline,
    pipelines: Vec<Pipeline>,
    /// How the next pipeline joins the one before it.
    joint: ListJoint,
    breaks: Vec<usize>,
    /// The offset after the last break, or after blanks and operators at the start.
    mark: usize,
    /// The end words of the here-documents whose bodies start after the next newline.
    heredocs: Vec<(String, bool)>,
    heredoc_lines: Option<usize>,
}

impl<'l> Scanner<'l> {
    fn new(line: &'l str) -> Self {
        let (mut offsets, chars): (Vec<usize>, Vec<char>) = line.char_indices().unzip();
        offsets.push(line.len());
        Scanner {
            line,
            chars,
            offsets,
            at: 0,
            frames: Vec::new(),
            broken: false,
            word: None,
            slot: Slot::Word,
            command: true,
            condition: false,
            stage: RawStage::default(),
            pipeline: Pipeline::default(),
            pipelines: Vec::new(),
            joint: ListJoint::Start,
            breaks: Vec::new(),
            mark: 0,
            heredocs: Vec::new(),
            heredoc_lines: None,
        }
    }

    fn peek(&self) -> Option<char> {
        self.chars.get(self.at).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.at + offset).copied()
    }

    fn current(&mut self) -> &mut WordText {
        self.word.get_or_insert_with(WordText::default)
    }

    fn top_level(&self) -> bool {
        self.frames.is_empty()
    }

    fn run(&mut self) {
        while let Some(c) = self.peek() {
            if self.condition && matches!(c, '&' | '|' | '<' | '>' | '(' | ')') {
                if self.word.as_ref().is_some_and(|word| !word.quoted && word.text == "]]") {
                    self.end_word();
                }
                if self.condition {
                    self.current().text.push(c);
                    self.at += 1;
                    continue;
                }
            }
            match c {
                ' ' | '\t' => {
                    self.end_word();
                    self.at += 1;
                }
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some('\n') => self.at += 1,
                        Some(escaped) => {
                            self.at += 1;
                            let word = self.current();
                            word.text.push(escaped);
                            word.quoted = true;
                        }
                        None => {}
                    }
                }
                '#' if self.word.is_none() => {
                    while self.peek().is_some_and(|c| c != '\n') {
                        self.at += 1;
                    }
                }
                '\n' => self.list_operator(ListJoint::Start, 1, true, false),
                ';' => {
                    // `;;`, `;&` and `;|` end a branch of a `case`.
                    let length =
                        if matches!(self.peek_at(1), Some(';' | '&' | '|')) { 2 } else { 1 };
                    self.list_operator(ListJoint::Start, length, true, false);
                }
                '&' => match self.peek_at(1) {
                    Some('&') => self.list_operator(ListJoint::And, 2, true, false),
                    Some('>') => {
                        self.end_word();
                        self.at += 2;
                        self.output_operator(1, true);
                    }
                    Some('|' | '!') => self.list_operator(ListJoint::Start, 2, false, true),
                    _ => self.list_operator(ListJoint::Start, 1, false, true),
                },
                '|' => match self.peek_at(1) {
                    Some('|') => self.list_operator(ListJoint::Or, 2, true, false),
                    Some('&') => self.pipe(true),
                    _ => self.pipe(false),
                },
                '(' => self.open_paren(),
                ')' => self.close_paren(),
                '<' | '>' => self.redirect(c),
                '\'' => {
                    self.current().quoted = true;
                    self.at += 1;
                    let rest = self.chars.get(self.at..).unwrap_or_default();
                    match rest.iter().position(|&c| c == '\'') {
                        Some(length) => {
                            self.push_chars(self.at, self.at + length);
                            self.at += length + 1;
                        }
                        None => {
                            self.push_chars(self.at, self.chars.len());
                            self.at = self.chars.len();
                            self.broken = true;
                        }
                    }
                }
                '"' => self.double_quoted(),
                '`' => self.raw(self.at, Nest::Backtick, self.at + 1),
                '$' => self.dollar(false),
                c => {
                    self.current().text.push(c);
                    self.at += 1;
                }
            }
        }
    }

    /// Pushes the characters `from..to` onto the word being read.
    fn push_chars(&mut self, from: usize, to: usize) {
        let text: String = self.chars.get(from..to).unwrap_or_default().iter().collect();
        self.current().text.push_str(&text);
    }

    /// Reads past the nested text that starts at `start`, whose body starts at `body`,
    /// and puts it into the word as it is written.
    fn raw(&mut self, start: usize, nest: Nest, body: usize) {
        let end = match self.skip(body, nest) {
            Some(end) => end,
            None => {
                self.broken = true;
                self.chars.len()
            }
        };
        self.push_chars(start, end);
        self.current().quoted = true;
        self.at = end;
    }

    /// Where the nested text `first`, whose body starts at `at`, ends: the index after
    /// its closing character, or `None` when it does not close. A loop with a stack, so
    /// a deep nesting costs no deep recursion.
    fn skip(&self, mut at: usize, first: Nest) -> Option<usize> {
        let mut stack = vec![first];
        while let Some(&nest) = stack.last() {
            let c = *self.chars.get(at)?;
            let next = self.chars.get(at + 1).copied();
            at += 1;
            match (nest, c) {
                (Nest::Single, '\'') | (Nest::AnsiC, '\'') | (Nest::Double, '"') => {
                    stack.pop();
                }
                (Nest::Backtick, '`') | (Nest::Paren, ')') | (Nest::Brace, '}') => {
                    stack.pop();
                }
                (Nest::Single, _) => {}
                (_, '\\') => at += 1,
                (Nest::AnsiC, _) => {}
                (Nest::Double | Nest::Paren | Nest::Brace, '$') if next == Some('(') => {
                    at += 1;
                    stack.push(Nest::Paren);
                }
                (Nest::Double | Nest::Paren | Nest::Brace, '$') if next == Some('{') => {
                    at += 1;
                    stack.push(Nest::Brace);
                }
                (Nest::Paren | Nest::Brace, '$') if next == Some('\'') => {
                    at += 1;
                    stack.push(Nest::AnsiC);
                }
                (Nest::Double | Nest::Paren | Nest::Brace, '`') => stack.push(Nest::Backtick),
                (Nest::Paren, '(') => stack.push(Nest::Paren),
                (Nest::Brace, '{') => stack.push(Nest::Brace),
                (Nest::Paren | Nest::Brace, '\'') => stack.push(Nest::Single),
                (Nest::Paren | Nest::Brace, '"') => stack.push(Nest::Double),
                _ => {}
            }
        }
        Some(at.min(self.chars.len()))
    }

    fn double_quoted(&mut self) {
        self.current().quoted = true;
        self.at += 1;
        while let Some(c) = self.peek() {
            match c {
                '"' => {
                    self.at += 1;
                    return;
                }
                '\\' => {
                    self.at += 1;
                    match self.peek() {
                        Some(escaped @ ('$' | '`' | '"' | '\\')) => {
                            self.at += 1;
                            self.current().text.push(escaped);
                        }
                        Some('\n') => self.at += 1,
                        _ => self.current().text.push('\\'),
                    }
                }
                '$' => self.dollar(true),
                '`' => self.raw(self.at, Nest::Backtick, self.at + 1),
                c => {
                    self.current().text.push(c);
                    self.at += 1;
                }
            }
        }
        self.broken = true;
    }

    /// `$` at the cursor: a substitution or an expansion stays in the word as written.
    fn dollar(&mut self, in_double: bool) {
        let start = self.at;
        match self.peek_at(1) {
            Some('(') => match arithmetic_end(&self.chars, start + 1) {
                Some(end) => {
                    self.push_chars(start, end + 1);
                    self.at = end + 1;
                }
                None => self.raw(start, Nest::Paren, start + 2),
            },
            Some('{') => self.raw(start, Nest::Brace, start + 2),
            Some('\'') if !in_double => self.raw(start, Nest::AnsiC, start + 2),
            Some('"') if !in_double => {
                // `$"..."` is a double-quoted text.
                self.at += 1;
                self.double_quoted();
            }
            _ => {
                self.current().text.push('$');
                self.at += 1;
            }
        }
    }

    /// `;`, `&&`, `||`, `&` or a newline of `length` characters at the cursor; the next
    /// pipeline joins as `joint`.
    fn list_operator(&mut self, joint: ListJoint, length: usize, breaks: bool, background: bool) {
        let newline = self.peek() == Some('\n');
        self.end_word();
        self.slot = Slot::Word;
        self.at += length;
        if self.top_level() {
            self.end_pipeline(joint, background);
        }
        self.command = true;
        self.condition = false;
        if newline {
            self.heredoc_bodies();
        }
        if breaks && self.top_level() {
            self.mark_break();
        }
    }

    /// `|`, or `|&` when `both`, at the cursor.
    fn pipe(&mut self, both: bool) {
        self.end_word();
        self.slot = Slot::Word;
        self.at += if both { 2 } else { 1 };
        if self.top_level() {
            self.end_stage(Some(both));
        }
        self.command = true;
        self.condition = false;
    }

    /// Records a break at the cursor. A break with only blanks since the last one moves
    /// that one here; at the start of the line it records nothing.
    fn mark_break(&mut self) {
        let offset = self.offsets.get(self.at).copied().unwrap_or(self.line.len());
        let blank = self.line.get(self.mark..offset).is_none_or(|text| text.trim().is_empty());
        match self.breaks.last_mut() {
            Some(last) if blank => *last = offset,
            _ if blank => {}
            _ => self.breaks.push(offset),
        }
        self.mark = offset;
    }

    /// Reads the bodies of the here-documents that wait for this newline and counts
    /// their lines.
    fn heredoc_bodies(&mut self) {
        for (delimiter, strip) in std::mem::take(&mut self.heredocs) {
            let mut lines = 0;
            while self.at < self.chars.len() {
                let start = self.at;
                let rest = self.chars.get(start..).unwrap_or_default();
                let end =
                    rest.iter().position(|&c| c == '\n').map_or(self.chars.len(), |at| start + at);
                self.at = (end + 1).min(self.chars.len());
                let mut text = self.chars.get(start..end).unwrap_or_default();
                if strip {
                    let tabs = text.iter().take_while(|&&c| c == '\t').count();
                    text = text.get(tabs..).unwrap_or_default();
                }
                if text.iter().copied().eq(delimiter.chars()) {
                    break;
                }
                lines += 1;
            }
            *self.heredoc_lines.get_or_insert(0) += lines;
        }
    }

    fn open_paren(&mut self) {
        let start = self.at;
        if self.word.is_some() || !self.command {
            // A pattern or the head of a function: `*(.)`, `(a|b)`, `f()`, and the
            // head `(( ... ))` of a `for`.
            self.raw(start, Nest::Paren, start + 1);
            return;
        }
        if self.frames.last() == Some(&Frame::Case) {
            // The `(` before a pattern of a `case`.
            self.at += 1;
            return;
        }
        if let Some(end) = arithmetic_end(&self.chars, start) {
            // An arithmetic command, `(( p > 90 ))`.
            if self.top_level() {
                self.stage.compound = true;
            }
            self.at = end + 1;
            self.command = false;
            return;
        }
        self.at += 1;
        self.open(Frame::Paren);
        self.command = true;
    }

    fn close_paren(&mut self) {
        self.end_word();
        self.at += 1;
        match self.frames.last() {
            Some(Frame::Paren) => {
                self.frames.pop();
                self.command = false;
            }
            // The end of a pattern of a `case`: a command follows.
            Some(Frame::Case) => self.command = true,
            _ => self.broken = true,
        }
    }

    fn open(&mut self, frame: Frame) {
        if self.top_level() {
            self.stage.compound = true;
        }
        self.frames.push(frame);
    }

    fn close(&mut self, frame: Frame) {
        if self.frames.last() == Some(&frame) {
            self.frames.pop();
        } else {
            self.broken = true;
        }
        self.command = false;
    }

    /// A redirection operator that starts with `c` at the cursor; a number right before
    /// it names the descriptor.
    fn redirect(&mut self, c: char) {
        let number = self.word.as_ref().and_then(|word| {
            let digits = !word.quoted
                && !word.text.is_empty()
                && word.text.bytes().all(|byte| byte.is_ascii_digit());
            digits.then(|| word.text.parse::<u32>().unwrap_or(u32::MAX))
        });
        if number.is_some() {
            self.word = None;
        } else {
            self.end_word();
        }
        let start = self.at;
        self.at += 1;
        let default = if c == '<' { 0 } else { 1 };
        let fd = number.unwrap_or(default);
        match (c, self.peek()) {
            (_, Some('(')) if number.is_none() => {
                // `<(...)` and `>(...)`: an argument of the command.
                self.raw(start, Nest::Paren, start + 2);
            }
            ('<', Some('<')) => {
                self.at += 1;
                if self.peek() == Some('<') {
                    // `<<<`: a here-string, a word for the input.
                    self.at += 1;
                    self.slot = Slot::Target { fd, both: false };
                } else {
                    let strip = self.peek() == Some('-');
                    if strip {
                        self.at += 1;
                    }
                    self.slot = Slot::Delimiter { strip };
                    self.heredoc_lines.get_or_insert(0);
                }
            }
            (_, Some('&')) => {
                self.at += 1;
                while matches!(self.peek(), Some('|' | '!')) {
                    self.at += 1;
                }
                self.slot = Slot::Copy { fd, both: c == '>' && number.is_none() };
            }
            ('<', Some('>')) => {
                self.at += 1;
                self.slot = Slot::Target { fd, both: false };
            }
            ('<', _) => self.slot = Slot::Target { fd, both: false },
            _ => self.output_operator(fd, false),
        }
    }

    /// The rest of an output operator after its first `>`: `>`, `|` or `!`.
    fn output_operator(&mut self, fd: u32, both: bool) {
        while matches!(self.peek(), Some('>' | '|' | '!')) {
            self.at += 1;
        }
        self.slot = Slot::Target { fd, both };
    }

    fn add_redirect(&mut self, fd: u32, both: bool, to: To) {
        if !self.top_level() {
            return;
        }
        if both {
            self.stage.redirects.push((1, to));
            self.stage.redirects.push((2, to));
        } else {
            self.stage.redirects.push((fd, to));
        }
    }

    fn end_word(&mut self) {
        let Some(word) = self.word.take() else {
            return;
        };
        let file = |text: &str| if text == "/dev/null" { To::Null } else { To::File };
        match std::mem::replace(&mut self.slot, Slot::Word) {
            Slot::Word => self.word_done(word),
            Slot::Target { fd, both } => self.add_redirect(fd, both, file(&word.text)),
            Slot::Copy { fd, both } => {
                let digits =
                    !word.text.is_empty() && word.text.bytes().all(|byte| byte.is_ascii_digit());
                if word.text == "-" {
                    self.add_redirect(fd, false, To::Null);
                } else if digits {
                    let number = word.text.parse::<u32>().unwrap_or(u32::MAX);
                    self.add_redirect(fd, false, To::Copy(number));
                } else {
                    self.add_redirect(fd, both, file(&word.text));
                }
            }
            Slot::Delimiter { strip } => self.heredocs.push((word.text, strip)),
        }
    }

    /// A word of the command, or a keyword of zsh.
    fn word_done(&mut self, word: WordText) {
        let keyword = !word.quoted;
        let text = word.text;
        if self.condition {
            if keyword && text == "]]" {
                self.condition = false;
            }
            self.push_word(text);
            return;
        }
        if keyword {
            match text.as_str() {
                "{" => {
                    self.open(Frame::Brace);
                    self.command = true;
                    return;
                }
                "}" if self.frames.last() == Some(&Frame::Brace) => {
                    self.close(Frame::Brace);
                    return;
                }
                _ => {}
            }
        }
        if keyword && self.command {
            match text.as_str() {
                "if" => return self.open_keyword(Frame::If, true),
                "while" | "until" => return self.open_keyword(Frame::Loop, true),
                "for" | "select" => return self.open_keyword(Frame::Loop, false),
                "case" => return self.open_keyword(Frame::Case, false),
                "then" | "else" | "elif" | "do" => {
                    if self.top_level() {
                        self.broken = true;
                    }
                    return;
                }
                "fi" => return self.close(Frame::If),
                "done" => return self.close(Frame::Loop),
                "esac" => return self.close(Frame::Case),
                "[[" => {
                    self.condition = true;
                    self.push_word(text);
                    return;
                }
                "!" if !self.top_level() => return,
                "!" if self.stage.is_empty() && self.pipeline.stages.is_empty() => {
                    self.pipeline.negated = true;
                    return;
                }
                _ => {}
            }
        }
        self.push_word(text);
    }

    fn open_keyword(&mut self, frame: Frame, command: bool) {
        self.open(frame);
        self.command = command;
    }

    fn push_word(&mut self, text: String) {
        self.command = self.command && is_assignment(&text);
        if self.top_level() && !self.stage.compound {
            self.stage.words.push(text);
        }
    }

    /// Ends the stage being read; `pipe` is `Some(both)` when `|` or `|&` follows.
    fn end_stage(&mut self, pipe: Option<bool>) {
        let mut stage = std::mem::take(&mut self.stage);
        if stage.is_empty() {
            return;
        }
        stage.stderr = Some(stage.eval_stderr(pipe));
        self.pipeline.stages.push(stage);
    }

    /// Ends the pipeline being read; the next one joins it as `next`.
    fn end_pipeline(&mut self, next: ListJoint, background: bool) {
        self.end_stage(None);
        let mut pipeline = std::mem::take(&mut self.pipeline);
        if pipeline.stages.is_empty() {
            // NOTE: no command between two operators, as in `a &&` and a newline before
            // `b`: a blank keeps the operator before it.
            if pipeline.negated {
                self.broken = true;
            }
            self.joint = match (self.joint, next) {
                (ListJoint::Start, next) => next,
                (joint, ListJoint::Start) => joint,
                (_, next) => {
                    self.broken = true;
                    next
                }
            };
            return;
        }
        pipeline.joint = std::mem::replace(&mut self.joint, next);
        pipeline.background = background;
        self.pipelines.push(pipeline);
    }

    fn finish(mut self) -> LineFacts {
        self.end_word();
        self.slot = Slot::Word;
        self.end_pipeline(ListJoint::Start, false);
        if !self.frames.is_empty() || self.condition {
            self.broken = true;
        }
        if let Some(&last) = self.breaks.last()
            && self.line.get(last..).is_none_or(|rest| rest.trim().is_empty())
        {
            self.breaks.pop();
        }
        let mut programs: Vec<(String, usize)> = Vec::new();
        let mut index: HashMap<String, usize> = HashMap::new();
        for stage in self.pipelines.iter().flat_map(|pipeline| &pipeline.stages) {
            let Some(program) = stage.program() else { continue };
            let name = program.rsplit('/').next().unwrap_or_default();
            // NOTE: a program that an expansion gives, such as `$(which rg)`, has no
            // name to show.
            if name.is_empty() || name.contains(['$', '`']) {
                continue;
            }
            match index.get(name) {
                Some(&at) => {
                    if let Some((_, count)) = programs.get_mut(at) {
                        *count += 1;
                    }
                }
                None => {
                    index.insert(name.to_owned(), programs.len());
                    programs.push((name.to_owned(), 1));
                }
            }
        }
        let last = if self.broken { None } else { self.last_command() };
        LineFacts {
            commands: self.pipelines.len(),
            programs,
            heredoc_lines: self.heredoc_lines,
            breaks: self.breaks,
            last,
        }
    }

    fn last_command(&self) -> Option<LastCommand> {
        let end = self.pipelines.len().checked_sub(1)?;
        let pipeline = self.pipelines.get(end)?;
        if pipeline.negated || pipeline.background {
            return None;
        }
        let stage = pipeline.stages.last()?.simple()?;
        let mut first = end;
        while first > 0 && self.pipelines.get(first).is_some_and(|p| p.joint != ListJoint::Start) {
            first -= 1;
        }
        let members = self.pipelines.get(first..end).unwrap_or_default();
        let list = members.iter().map(Pipeline::member).collect();
        let piped = members.iter().chain([pipeline]).any(|member| member.stages.len() > 1);
        Some(LastCommand { stage, stderr: pipeline.stderr(), list, starts_line: first == 0, piped })
    }
}

#[cfg(test)]
mod tests;
