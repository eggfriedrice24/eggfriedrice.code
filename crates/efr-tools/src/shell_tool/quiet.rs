//! The quiet rule of a probe (efr's r016 plan, section 5): a `shell` call that exited
//! with a code other than 0 is a quiet probe, not a real error, when its line ends in a
//! check such as `rg` or `test` that said "no" and wrote nothing to the terminal's
//! stderr. The model still reads the exit code; a client shows the call as a check.
//!
//! A call with a code other than 0 is quiet only when all of these hold:
//!
//! 1. The call ended, and its exit code is from 1 to 125: 126, 127 and 128 plus a
//!    signal are never a probe that says "no".
//! 2. The last command is a probe ([`shell_words::is_probe`]).
//! 3. Each pipeline before it in its `&&` or `||` list is a probe or a plain `cd`.
//! 4. No stage of the last command and of its list sends its stderr elsewhere (a file,
//!    the output, a pipe).
//! 5. The stderr was silent: the sandbox's launcher counted 0 bytes on the call's
//!    stderr, or, with no count, the whole output of the call is empty. The count is
//!    the stderr of the whole call, the child shell's own lines too. A stage that hides
//!    its stderr (`2>/dev/null`) is not enough: zsh writes its own errors, such as `no
//!    matches found: *.nomatch` or `no such file or directory: nofile`, to the shell's
//!    stderr and exits 1 without running the probe.
//! 6. No option of zsh changed the exit code (see below).
//!
//! How a contained line runs: the child shell (`efr-child.zsh`) starts as `zsh -f`, then
//! replays the trusted shell's `snapshot.zsh`, which holds the user's options from the
//! startup files. So a line can run with the user's `errexit`, `errreturn` or
//! `pipefail`, and then the exit code can be the one of another command: of a command
//! before the list, or of an earlier stage of a pipeline. efr does not start the child
//! shell without the user's options, because that would change what the line does.
//! The rule refuses instead, unless one of these holds:
//!
//! - The options cannot change the code: the list starts the line, and each of its
//!   pipelines has one stage.
//! - The launcher read the snapshot and found none of the three options on
//!   ([`ProbeAsk::check_options`]), and the line itself runs no command that can set an
//!   option ([`OPTION_SETTERS`], an `options[...]` assignment, or a program that an
//!   expansion gives).
//!
//! A line typed into the hidden shell (`manual`, `cautious`, an approved exit) has no
//! launcher fact: its stderr is not counted, and its options are not known. It is quiet
//! only with an empty output, and only when the options cannot change its code.
//!
//! Limits: a function or an alias of the user, or one that an earlier call defined, can
//! turn on an option when the line calls it, and a probe's name can be a function or an
//! alias of something else. efr does not read their bodies.

use efr_shell::{CommandResult, Completion};
use efr_stdx::shell_words::{self, Line, MemberKind, Stderr};

use crate::ProbeAsk;

/// The commands that can turn on an option of the shell that runs them, as a line
/// names them: `set -e`, `setopt pipefail`, `emulate`, a sourced file, an `eval` and a
/// `builtin` in front of any of these.
pub(crate) const OPTION_SETTERS: &[&str] =
    &["set", "setopt", "unsetopt", "emulate", "source", ".", "eval", "builtin"];

/// A line whose last command is a probe that rules 2 to 4 allow, with what rules 5 and
/// 6 need to know about it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ProbeLine {
    /// True when no option of zsh can change the exit code (see the module doc).
    plain: bool,
}

impl ProbeLine {
    /// The probe line of `command`, split as `line`; `None` when the line cannot be
    /// quiet, whatever its exit code.
    pub(crate) fn of(command: &str, line: &Line) -> Option<ProbeLine> {
        let last = shell_words::facts(command).last?;
        if !shell_words::is_probe(&last.stage) {
            return None;
        }
        if last.list.iter().any(|member| member.kind == MemberKind::Other) {
            return None;
        }
        let stderr = last.list.iter().fold(last.stderr, |stderr, member| stderr.and(member.stderr));
        if stderr == Stderr::Elsewhere {
            return None;
        }
        let plain = last.starts_line && !last.piped;
        // NOTE: a line that may set an option itself is never quiet when an option could
        // change its code: the snapshot does not show what the line turns on.
        if !plain && sets_options(line) {
            return None;
        }
        Some(ProbeLine { plain })
    }

    /// What the probe asks of the sandbox's launcher: always the count of the stderr,
    /// because a hidden stderr of each stage does not hide the errors of zsh itself.
    pub(crate) fn ask(&self) -> ProbeAsk {
        ProbeAsk { count_stderr: true, check_options: !self.plain }
    }

    /// True when `result` of a call of this line is a quiet probe: rules 1, 5 and 6 of
    /// the module doc.
    pub(crate) fn quiet(&self, result: &CommandResult) -> bool {
        if result.completion != Completion::Finished {
            return false;
        }
        if !result.exit_code.is_some_and(|code| (1..=125).contains(&code)) {
            return false;
        }
        let launcher = result.sandbox.as_ref();
        let silent = match launcher.and_then(|sandbox| sandbox.stderr_bytes) {
            Some(bytes) => bytes == 0,
            None => result.output.is_empty(),
        };
        let options =
            self.plain || launcher.and_then(|sandbox| sandbox.strict_options) == Some(false);
        silent && options
    }
}

/// True when a command of `line`, at any depth, may turn on an option of the shell:
/// one of [`OPTION_SETTERS`], an assignment to zsh's `options` table, or a program
/// that an expansion gives.
fn sets_options(line: &Line) -> bool {
    line.commands.iter().any(|command| {
        // NOTE: `options[errexit]=on` is no plain assignment for the split, so it may
        // stand as the program word.
        let assigns = command
            .words
            .iter()
            .any(|word| word.text.starts_with("options[") && word.text.contains('='));
        let program = command.program_and_args().first();
        assigns
            || program.is_some_and(|program| {
                program.expansion || OPTION_SETTERS.contains(&program.text.as_str())
            })
    })
}

#[cfg(test)]
mod tests;
