//! Command lines split into simple commands, failing closed.
//!
//! A command rule names a program and its arguments, so it can only judge a line whose
//! every part is a plain program with plain arguments. [`analyze`] splits a line on
//! `;`, `&&`, `||`, `|` and newlines, with single quotes, double quotes and backslashes
//! read as zsh reads them, and returns the words of each simple command. Anything whose
//! meaning depends on the shell's state or that could run a second command it does not
//! show is a [`Construct`] instead: a command substitution, a process substitution, a
//! parameter or history expansion, a group, a here-document, an output redirection to
//! anything but `/dev/null`, a background job, an assignment that is not on the short
//! list of harmless ones, or a builtin such as `eval`, `source` or `alias`. Such a line
//! is judged only by the rules for every command line, which ask by default.
//!
//! The lexer is an allowlist. A character it does not know makes the line a construct,
//! which costs an approval; a character wrongly known would let an allowed program
//! smuggle in another command.

pub(crate) mod git;
pub(crate) mod globals;
mod lexer;

use std::fmt;

use self::lexer::{Lexer, Token, Word};

/// Why a command line cannot be split into simple commands that a command rule judges.
///
/// The line is then judged only by the rules whose resource is `any`, which ask by
/// default.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Construct {
    /// `$(...)` or backquotes: the output of a command the rules do not see becomes part
    /// of the line.
    CommandSubstitution,
    /// `<(...)`, `>(...)` or `=(...)`: a command the rules do not see runs beside the
    /// line.
    ProcessSubstitution,
    /// `$NAME`, `${...}`, `$((...))` or `$'...'`: the word depends on the shell's state.
    Expansion,
    /// `!` outside single quotes: zsh replaces it with an earlier command line.
    HistoryExpansion,
    /// `(`, `)`, `{` or `}`: a subshell, a group, a function definition, a glob
    /// qualifier or a brace expansion.
    Grouping,
    /// A pattern at the start of a word, or in a word that starts with `-`: it may
    /// expand to a file name that the program reads as an option.
    Glob,
    /// `<<` or `<<<`: input written inside the line.
    HereDocument,
    /// An output redirection to anything but `/dev/null`, or a redirection that opens a
    /// file for writing or closes a descriptor.
    Redirection,
    /// `&` at the end of a command, `&|` or `&!`: a job that outlives the call.
    Background,
    /// An assignment without a command, which changes the shell for later commands, or
    /// before a command to a variable that is not on the list of harmless ones, such as
    /// `PATH` or `LD_PRELOAD`.
    Assignment,
    /// A builtin that runs a string as commands or changes how later commands run, such
    /// as `eval`, `exec`, `source`, `.` or `alias`.
    Builtin {
        /// The builtin.
        program: String,
    },
    /// An unclosed quote, a backslash at the end, or a backslash before a newline.
    Unfinished,
    /// A character that the shell may treat specially where it stands, such as `#`, a
    /// `~` that is not the start of `~/`, an `=` at the start of a word, a control
    /// character or a non-ASCII character outside quotes.
    Character {
        /// The character.
        character: char,
    },
    /// An operator without a command on each side, such as `&& ls` or `ls |`, or `;;`.
    Syntax,
    /// Nothing to run.
    Empty,
}

impl fmt::Display for Construct {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Construct::CommandSubstitution => f.write_str("a command substitution"),
            Construct::ProcessSubstitution => f.write_str("a process substitution"),
            Construct::Expansion => f.write_str("a parameter or arithmetic expansion"),
            Construct::HistoryExpansion => f.write_str("a history expansion"),
            Construct::Grouping => f.write_str("a group, subshell or brace expansion"),
            Construct::Glob => f.write_str("a pattern that may expand to an option"),
            Construct::HereDocument => f.write_str("a here-document"),
            Construct::Redirection => f.write_str("a redirection to a file"),
            Construct::Background => f.write_str("a background job"),
            Construct::Assignment => f.write_str("a variable assignment"),
            Construct::Builtin { program } => write!(f, "the builtin {program:?}"),
            Construct::Unfinished => f.write_str("an unfinished quote or line"),
            Construct::Character { character } => write!(f, "the character {character:?}"),
            Construct::Syntax => f.write_str("an operator without a command on each side"),
            Construct::Empty => f.write_str("no command"),
        }
    }
}

/// One simple command of a line: the program and its arguments, unquoted, without the
/// harmless assignments and the redirections before or among them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SimpleCommand {
    /// The program first, then its arguments. Never empty.
    pub(crate) words: Vec<String>,
    /// True when one of the words holds a pattern outside quotes, such as `src/*.rs`.
    /// zsh replaces it with the names it matches: several words, a name the line does
    /// not show, or none at all under `NULL_GLOB`. It never starts with `-`, because
    /// the lexer refuses a pattern in a word that does.
    pub(crate) pattern: bool,
}

impl SimpleCommand {
    /// The words joined by spaces, for a reason's text.
    pub(crate) fn text(&self) -> String {
        self.words.join(" ")
    }
}

/// Builtins that run a string as commands, or change how later commands run, so no
/// command rule may judge them: aliases, functions, options, traps, the command hash
/// table and the variables, `PATH` among them.
const BUILTINS: &[&str] = &[
    "eval",
    "exec",
    "source",
    ".",
    "alias",
    "unalias",
    "builtin",
    "fc",
    "r",
    "trap",
    "functions",
    "unfunction",
    "autoload",
    "enable",
    "disable",
    "zmodload",
    "emulate",
    "setopt",
    "unsetopt",
    "set",
    "unset",
    "export",
    "typeset",
    "declare",
    "local",
    "readonly",
    "integer",
    "float",
    "hash",
    "unhash",
    "rehash",
    "coproc",
    "noglob",
    "nocorrect",
    "bindkey",
    "zle",
    "zstyle",
    "compdef",
    "-",
];

/// Programs that run a command as another user. They always need approval: no rule
/// allows them, not even a rule for every command line.
pub(crate) const PRIVILEGED: &[&str] = &["sudo", "sudoedit", "doas", "su", "pkexec", "run0"];

/// Programs that run the program named among their arguments.
pub(crate) const WRAPPERS: &[&str] = &[
    "env",
    "nice",
    "nohup",
    "time",
    "timeout",
    "command",
    "builtin",
    "exec",
    "stdbuf",
    "ionice",
    "chrt",
    "taskset",
    "setsid",
    "flock",
    "xargs",
    "watch",
    "unbuffer",
    "noglob",
    "nocorrect",
    "-",
];

/// Variables that may be set for one command without changing which program runs or
/// what it executes.
const HARMLESS_VARIABLES: &[&str] =
    &["LANG", "LANGUAGE", "TZ", "COLUMNS", "LINES", "NO_COLOR", "TERM", "CLICOLOR"];

/// The simple commands of `line`, or the construct that keeps a command rule from
/// judging it.
pub(crate) fn analyze(line: &str) -> Result<Vec<SimpleCommand>, Construct> {
    commands(Lexer::new(line).tokens()?)
}

/// Like [`analyze`], but an output redirection to a file is no construct: the words
/// stay as they are, and the target is left out of them. The one-command rule of an
/// unsandboxed exit uses it, because the tool declares each target as a write.
pub(crate) fn analyze_with_redirects(line: &str) -> Result<Vec<SimpleCommand>, Construct> {
    commands(Lexer::new(line).with_file_redirects().tokens()?)
}

/// The simple commands of a line's tokens.
fn commands(tokens: Vec<Token>) -> Result<Vec<SimpleCommand>, Construct> {
    let mut commands = Vec::new();
    let mut words: Vec<Word> = Vec::new();
    // NOTE: an operator that joins two commands needs a command on each side; a
    // separator may stand alone, as at the end of a line or between blank lines.
    let mut joined = false;
    for token in tokens {
        match token {
            Token::Word(word) => words.push(word),
            Token::Redirect => {}
            Token::Separator | Token::Join => {
                let is_join = matches!(token, Token::Join);
                if words.is_empty() {
                    if joined || is_join {
                        return Err(Construct::Syntax);
                    }
                } else {
                    commands.push(simple_command(std::mem::take(&mut words))?);
                }
                joined = is_join;
            }
        }
    }
    if words.is_empty() {
        if joined {
            return Err(Construct::Syntax);
        }
    } else {
        commands.push(simple_command(words)?);
    }
    if commands.is_empty() {
        return Err(Construct::Empty);
    }
    Ok(commands)
}

/// The program of `command` or of a wrapper's command that runs as another user, by
/// base name, so `/usr/bin/sudo` counts.
pub(crate) fn privileged(command: &SimpleCommand) -> Option<&str> {
    let mut words = command.words.iter().map(|word| base_name(word));
    let program = words.next()?;
    if PRIVILEGED.contains(&program) {
        return Some(program);
    }
    if WRAPPERS.contains(&program) {
        return words.find(|word| PRIVILEGED.contains(word));
    }
    None
}

/// True when `line` runs a program as another user, such as `sudo`, as the engine reads
/// it: in a simple command or behind a wrapper, or anywhere in a line that it cannot
/// split. Only the user's own machine answers the question of such a line.
pub fn runs_as_another_user(line: &str) -> bool {
    match analyze(line) {
        Ok(commands) => commands.iter().any(|command| privileged(command).is_some()),
        Err(_) => privileged_anywhere(line).is_some(),
    }
}

/// Where a change of directory goes, as [`directory_change`] reads it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DirChange<'w> {
    /// To the home directory: `cd` with no operand.
    Home,
    /// To the one directory that the word names: an absolute path, `~` or `~/...`.
    To(&'w str),
    /// To a directory that the text does not show: `cd -`, a stack entry such as `+1`,
    /// `popd`, `pushd` with no operand, a relative path (`CDPATH` and `cdable_vars` may
    /// move it), two operands (zsh's replace form), a pattern, or a `cd` behind a
    /// wrapper such as `time`, which zsh runs in the shell itself.
    Unknown,
}

/// The programs that change the hidden shell's directory.
const CD_PROGRAMS: &[&str] = &["cd", "chdir", "pushd", "popd"];

/// Where `command` moves the shell's directory, or `None` when it does not change it.
/// The commands after it may run there, or where they ran before, because a `cd` can
/// fail or run in a pipeline (efr's v0.0.4 live items plan, OQL9).
pub(crate) fn directory_change(command: &SimpleCommand) -> Option<DirChange<'_>> {
    let (program, args) = command.words.split_first()?;
    let program = base_name(program);
    if !CD_PROGRAMS.contains(&program) {
        // NOTE: `time cd /x` moves the shell, and a wrapper's values are not known, so
        // any form that names a `cd` program leaves the directory unknown.
        let behind = run_forms(&command.words).skip(1).any(|form| CD_PROGRAMS.contains(&form.head));
        return behind.then_some(DirChange::Unknown);
    }
    if program == "popd" || command.pattern {
        return Some(DirChange::Unknown);
    }
    // NOTE: zsh's `cd` and `pushd` take `-q`, `-s`, `-L` and `-P`, also in one word,
    // and `--` ends them; any other word is an operand.
    let operands = args
        .iter()
        .position(|word| {
            !(word.len() > 1
                && word.starts_with('-')
                && word[1..].chars().all(|c| matches!(c, 'q' | 's' | 'L' | 'P')))
        })
        .map_or(&[][..], |at| &args[at..]);
    let operands = match operands.split_first() {
        Some((first, rest)) if first == "--" => rest,
        _ => operands,
    };
    Some(match operands {
        [] if program == "pushd" => DirChange::Unknown,
        [] => DirChange::Home,
        [word] if word.starts_with('/') || word == "~" || word.starts_with("~/") => {
            DirChange::To(word)
        }
        _ => DirChange::Unknown,
    })
}

/// A privileged program named anywhere in a line that [`analyze`] could not split, by a
/// coarse scan that would rather find one too many.
pub(crate) fn privileged_anywhere(line: &str) -> Option<&'static str> {
    line.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '/')))
        .map(base_name)
        .find_map(|word| PRIVILEGED.iter().copied().find(|program| *program == word))
}

/// True when a word of `line`, by a coarse scan that would rather find one too many,
/// may be one of `programs`, as written or by its base name. Quotes and backslashes are
/// dropped first, so `g'i't` reads as `git`.
pub(crate) fn may_name_any(line: &str, programs: &[&str]) -> bool {
    let unquoted: String = line.chars().filter(|c| !matches!(c, '\\' | '\'' | '"')).collect();
    unquoted
        .split(|c: char| !is_plain_char(c))
        .any(|word| programs.contains(&word) || programs.contains(&base_name(word)))
}

/// The last component of a program word, such as `sudo` for `/usr/bin/sudo`.
pub(crate) fn base_name(word: &str) -> &str {
    word.rsplit('/').next().unwrap_or(word)
}

/// One form of a simple command that [`run_forms`] gives: a program and the words
/// after it, borrowed from the command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct RunForm<'w> {
    /// Where the program of the form stands in the command's words.
    pub(crate) at: usize,
    /// The program: the word as written in the first form, else its base name.
    pub(crate) head: &'w str,
    /// The words after the program.
    pub(crate) rest: &'w [String],
}

impl RunForm<'_> {
    /// The words of the form, program first.
    pub(crate) fn words(&self) -> Vec<String> {
        std::iter::once(self.head.to_owned()).chain(self.rest.iter().cloned()).collect()
    }
}

/// The forms of the simple command `words` (program first) that a rule which asks or
/// denies reads (efr's v0.0.4 live items plan, OQL3): the words as they are; the words
/// with the program's base name, so `/usr/bin/git push` reads as `git push`; and when
/// the program is a wrapper of [`WRAPPERS`], each later word that does not start with
/// `-` as the program, by its base name, so `env X=1 nice -n 5 git push` reads as
/// `git push`. efr does not know which words a wrapper takes as values, so a form may
/// name a program that does not run, which only asks or denies more.
///
/// The forms borrow the words, so a long line behind a wrapper costs one form for each
/// word, not a copy of the rest of the line for each word. Each form comes once: a
/// form behind a wrapper is shorter than the forms before it.
pub(crate) fn run_forms(words: &[String]) -> impl Iterator<Item = RunForm<'_>> {
    let split = words.split_first();
    let raw = split.map(|(program, rest)| RunForm { at: 0, head: program, rest });
    let named = split
        .filter(|(program, _)| base_name(program) != program.as_str())
        .map(|(program, rest)| RunForm { at: 0, head: base_name(program), rest });
    let wrapped =
        split.filter(|(program, _)| WRAPPERS.contains(&base_name(program))).into_iter().flat_map(
            move |_| {
                (1..words.len()).filter(move |at| !words[*at].starts_with('-')).map(move |at| {
                    RunForm { at, head: base_name(&words[at]), rest: &words[at + 1..] }
                })
            },
        );
    raw.into_iter().chain(named).chain(wrapped)
}

/// One simple command from its words: assignments first, then the program.
fn simple_command(words: Vec<Word>) -> Result<SimpleCommand, Construct> {
    let mut words = words.into_iter().peekable();
    while let Some(name) = words.peek().and_then(Word::assigned_name) {
        let harmless = name.starts_with("LC_") || HARMLESS_VARIABLES.contains(&name);
        if !harmless {
            return Err(Construct::Assignment);
        }
        words.next();
    }
    let mut pattern = false;
    let words: Vec<String> = words
        .map(|word| {
            pattern |= word.pattern;
            word.text
        })
        .collect();
    let Some(program) = words.first() else {
        // Only assignments: they change the shell itself for every later command.
        return Err(Construct::Assignment);
    };
    if BUILTINS.contains(&program.as_str()) {
        return Err(Construct::Builtin { program: program.clone() });
    }
    Ok(SimpleCommand { words, pattern })
}

/// Characters that neither bash nor zsh treat specially inside a word outside quotes.
/// The list is an allowlist on purpose: a character that is missing makes a line fall
/// back to the rules for every command line, which is safe; a character wrongly present
/// would let an allowed program smuggle in another command.
pub(crate) fn is_plain_char(c: char) -> bool {
    c.is_ascii_alphanumeric()
        || matches!(c, '-' | '_' | '.' | '/' | ':' | ',' | '+' | '@' | '%' | '=')
}

#[cfg(test)]
mod tests;
