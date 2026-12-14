//! Where the shell finds a program: the commands that a simple command runs, itself and
//! each one that a wrapper such as `env`, `sudo` or `find -exec` runs, and whether the
//! shell itself finds the program of each one, so that a builtin can run there. The
//! delete guard (`critical.rs`) and the program facts of a line that runs outside the
//! sandbox ([`FactRequest::with_programs`](super::FactRequest::with_programs)) read it.

use super::scan::is_assignment;
use crate::command::base_name;

/// A program that runs another one named among its words: the options that take a
/// value as the next word, and how many words follow the options before the program.
type Wrapper = (&'static str, &'static [&'static str], usize);

/// The wrappers that efr looks through, and the programs that run another one as
/// another user, so `sudo rm -rf /` finds `rm` too.
const WRAPPERS: &[Wrapper] = &[
    ("env", &["-u", "--unset", "-C", "--chdir", "-S", "--split-string"], 0),
    ("nice", &["-n", "--adjustment"], 0),
    ("nohup", &[], 0),
    ("time", &["-f", "--format", "-o", "--output"], 0),
    ("timeout", &["-s", "--signal", "-k", "--kill-after"], 1),
    ("command", &[], 0),
    ("builtin", &[], 0),
    ("exec", &["-a"], 0),
    ("stdbuf", &["-i", "-o", "-e", "--input", "--output", "--error"], 0),
    ("ionice", &["-c", "--class", "-n", "--classdata", "-p", "--pid", "-P", "--pgid"], 0),
    ("chrt", &["-T", "-P", "-D"], 1),
    ("taskset", &[], 1),
    ("setsid", &[], 0),
    ("flock", &["-w", "--timeout", "-E", "--conflict-exit-code"], 1),
    (
        "xargs",
        &[
            "-a",
            "--arg-file",
            "-d",
            "--delimiter",
            "-E",
            "-I",
            "-L",
            "-n",
            "--max-args",
            "-P",
            "--max-procs",
            "-s",
            "--max-chars",
        ],
        0,
    ),
    ("watch", &["-n", "--interval"], 0),
    ("unbuffer", &[], 0),
    ("noglob", &[], 0),
    ("nocorrect", &[], 0),
    ("-", &[], 0),
    (
        "sudo",
        &[
            "-u", "--user", "-g", "--group", "-h", "--host", "-p", "--prompt", "-C", "-D",
            "--chdir", "-r", "--role", "-t", "--type", "-T", "-U",
        ],
        0,
    ),
    ("doas", &["-u", "-C"], 0),
    ("run0", &["-u", "--user", "-g", "--group", "--unit", "--property", "-D", "--chdir"], 0),
    ("pkexec", &["--user"], 0),
];

/// The precommand modifiers and reserved words of zsh after which the shell itself
/// still finds the next program, so a builtin runs there: `time printf` runs the
/// builtin `printf`. After `command`, `exec`, any program and `find -exec`, only a
/// file runs.
const SHELL_PREFIXES: &[&str] = &["builtin", "noglob", "nocorrect", "time"];

/// The builtins of zsh: those of `zsh/main`, which every zsh has, and those of the
/// modules that zsh loads when a word first needs them (`zsh/zle`, `zsh/rlimits`,
/// `zsh/sched`, `zsh/zutil`). Where the shell finds a program, it runs one of these
/// before a file of the same name on the `PATH`, as for `printf`, `echo` and `[`.
const ZSH_BUILTINS: &[&str] = &[
    "-",
    ".",
    ":",
    "[",
    "alias",
    "autoload",
    "bg",
    "bindkey",
    "break",
    "builtin",
    "bye",
    "cd",
    "chdir",
    "command",
    "continue",
    "declare",
    "dirs",
    "disable",
    "disown",
    "echo",
    "emulate",
    "enable",
    "eval",
    "exec",
    "exit",
    "export",
    "false",
    "fc",
    "fg",
    "float",
    "functions",
    "getln",
    "getopts",
    "hash",
    "history",
    "integer",
    "jobs",
    "kill",
    "let",
    "limit",
    "local",
    "logout",
    "noglob",
    "popd",
    "print",
    "printf",
    "pushd",
    "pushln",
    "pwd",
    "r",
    "read",
    "readonly",
    "rehash",
    "return",
    "sched",
    "set",
    "setopt",
    "shift",
    "source",
    "suspend",
    "test",
    "times",
    "trap",
    "true",
    "ttyctl",
    "type",
    "typeset",
    "ulimit",
    "umask",
    "unalias",
    "unfunction",
    "unhash",
    "unlimit",
    "unset",
    "unsetopt",
    "vared",
    "wait",
    "whence",
    "where",
    "which",
    "zcompile",
    "zformat",
    "zle",
    "zmodload",
    "zparseopts",
    "zregexparse",
    "zstyle",
];

/// The reserved words of zsh (`man zshmisc`), which the shell reads where a program
/// would stand.
const ZSH_RESERVED: &[&str] = &[
    "do",
    "done",
    "esac",
    "then",
    "elif",
    "else",
    "fi",
    "for",
    "case",
    "if",
    "while",
    "function",
    "repeat",
    "time",
    "until",
    "select",
    "coproc",
    "nocorrect",
    "foreach",
    "end",
    "!",
    "[[",
    "{",
    "}",
];

/// True when the shell runs `word` itself where it finds a program: a builtin or a
/// reserved word of zsh.
pub(super) fn is_shell_word(word: &str) -> bool {
    ZSH_BUILTINS.contains(&word) || ZSH_RESERVED.contains(&word)
}

/// The commands that `words` runs: itself past its assignments, then the command each
/// wrapper runs, and the commands of `find -exec`, outermost first. Each one comes with
/// true when the shell itself finds its program, so a builtin can run there: the first
/// one, and one after a word of [`SHELL_PREFIXES`] there. A program behind any other
/// wrapper, or that `find -exec` runs, is a file.
pub(super) fn placed_commands(words: &[String]) -> Vec<(&[String], bool)> {
    let mut found = Vec::new();
    let mut rest = skip_assignments(words);
    let mut by_shell = true;
    while let Some(first) = rest.first() {
        found.push((rest, by_shell));
        let program = base_name(first);
        if program == "find" {
            for inner in find_exec(&rest[1..]) {
                found.extend(placed_commands(inner).into_iter().map(|(inner, _)| (inner, false)));
            }
            break;
        }
        let looks_up = program == "command" && rest.iter().any(|word| word == "-v" || word == "-V");
        match WRAPPERS.iter().find(|(name, _, _)| *name == program) {
            Some((_, values, positional)) if !looks_up => {
                // NOTE: the word itself, not its base name: `/usr/bin/time` is a file.
                by_shell = by_shell && SHELL_PREFIXES.contains(&first.as_str());
                rest = past_wrapper(&rest[1..], values, *positional);
            }
            _ => break,
        }
    }
    found
}

/// Reserved words that start a compound command, before the command it runs, such as
/// `do` in `for f in *; do curl ...; done`.
pub(super) const KEYWORDS: &[&str] =
    &["do", "then", "else", "elif", "if", "while", "until", "!", "{"];

/// `words` past the assignments and the reserved words before the program.
fn skip_assignments(words: &[String]) -> &[String] {
    let start = words
        .iter()
        .position(|word| !is_assignment(word) && !KEYWORDS.contains(&word.as_str()))
        .unwrap_or(words.len());
    &words[start..]
}

/// The words after a wrapper's options, assignments and positional words.
fn past_wrapper<'a>(words: &'a [String], values: &[&str], positional: usize) -> &'a [String] {
    let at = (walk_options(words, values, |_, _| {}) + positional).min(words.len());
    &words[at..]
}

/// The options of the wrapper `program` in `words`, the words after the program, before
/// the command that it runs: the index of each option word, with the index of its value
/// word when the option takes the next word as its value (the value word may be
/// missing). `None` when `program` is no wrapper of [`WRAPPERS`].
pub(super) fn wrapper_options(
    program: &str,
    words: &[String],
) -> Option<Vec<(usize, Option<usize>)>> {
    let (_, values, _) = WRAPPERS.iter().find(|(name, _, _)| *name == program)?;
    let mut found = Vec::new();
    walk_options(words, values, |at, value| found.push((at, value)));
    Some(found)
}

/// Walks the options and assignments of a wrapper at the start of `words`, the words
/// after its program, where `values` are the options that take the next word as their
/// value. Gives `option` the index of each option word and the index of its value word,
/// if it takes one. Returns the index past the options, which can be past the end.
fn walk_options(
    words: &[String],
    values: &[&str],
    mut option: impl FnMut(usize, Option<usize>),
) -> usize {
    let mut at = 0;
    while let Some(word) = words.get(at) {
        if word == "--" {
            return at + 1;
        }
        if word.starts_with('-') && word.len() > 1 {
            let takes_value = values.contains(&word.as_str());
            option(at, takes_value.then_some(at + 1));
            at += if takes_value { 2 } else { 1 };
        } else if is_assignment(word) {
            at += 1;
        } else {
            break;
        }
    }
    at
}

/// The commands of the `-exec`, `-execdir`, `-ok` and `-okdir` actions of `find`.
fn find_exec(words: &[String]) -> Vec<&[String]> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < words.len() {
        if matches!(words[at].as_str(), "-exec" | "-execdir" | "-ok" | "-okdir") {
            let start = at + 1;
            let end = words[start..]
                .iter()
                .position(|word| word == ";" || word == "+")
                .map_or(words.len(), |n| start + n);
            found.push(&words[start..end]);
            at = end;
        }
        at += 1;
    }
    found
}
