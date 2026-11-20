//! The built-in rows of full mode and of a background job outside `auto` (efr's r014
//! plan, 4.3 and 3.4 item 7).
//!
//! Full mode runs a line with no sandbox. It asks before a program that gives more
//! rights (`privilege`) and before a change that runs code later or outlives the turn
//! (`persistence`). Each [`Row`] names such a command by its program and its verb, with
//! the existing [`CommandPattern`] match. A row marked [`Row::job`] names a command
//! whose process or change outlives a background job: `job_stop` and the time limit do
//! not stop a unit, a container, a cron entry or linger. No job outside `auto` holds
//! such a command, whatever the user answers.
//!
//! The rows read the line, as the delete guard does: the lenient split of the exits, so
//! a substitution or a group hides no command. The program counts as written, by its
//! base name and behind a wrapper such as `nice` ([`command::run_forms`]), and the verb
//! counts after the program's own options. A row can only ask or refuse. It never gives
//! a grant, and `auto` never reads it.

use std::sync::LazyLock;

use efr_protocol::ExitKind;

use crate::command::{self, globals};
use crate::exits;
use crate::policy::{CommandPattern, forbids};

/// One built-in row.
#[derive(Debug)]
pub(crate) struct Row {
    /// The program, the words of its verb (none for every invocation) and the words
    /// that must not stand anywhere after the program.
    pattern: CommandPattern,
    /// The kind of the exit that full mode asks about, and that a job refusal names.
    pub(crate) kind: ExitKind,
    /// True when full mode asks about it in the foreground.
    pub(crate) full: bool,
    /// True when no background job outside `auto` may hold it.
    pub(crate) job: bool,
}

/// One row as the table writes it.
struct Spec {
    program: &'static str,
    /// The verb words, each with alternatives separated by `|` and a trailing `*` for a
    /// prefix, as in [`CommandPattern::args`]. Empty for every invocation.
    verb: &'static [&'static str],
    forbid: &'static [&'static str],
    min_operands: Option<usize>,
    kind: ExitKind,
    full: bool,
    job: bool,
}

const fn spec(program: &'static str, verb: &'static [&'static str], kind: ExitKind) -> Spec {
    Spec { program, verb, forbid: &[], min_operands: None, kind, full: true, job: false }
}

impl Spec {
    const fn job(self) -> Spec {
        Spec { job: true, ..self }
    }

    const fn job_only(self) -> Spec {
        Spec { job: true, full: false, ..self }
    }

    const fn forbid(self, forbid: &'static [&'static str]) -> Spec {
        Spec { forbid, ..self }
    }

    const fn min_operands(self, min: usize) -> Spec {
        Spec { min_operands: Some(min), ..self }
    }
}

const P: ExitKind = ExitKind::Privilege;
const L: ExitKind = ExitKind::Persistence;

/// The verbs of `systemctl` that change the system, the session or a unit: every verb
/// of systemd 258 that is not a read form, and the old names that it still takes.
/// `systemctl` refuses a verb that it does not know.
const SYSTEMCTL_CHANGE: &str = "start|stop|reload|restart|try-restart|enqueue-marked|\
reload-or-restart|try-reload-or-restart|reload-or-try-restart|force-reload|condrestart|\
condreload|condstop|isolate|kill|clean|freeze|thaw|set-property|bind|mount-image|\
service-log-level|service-log-target|reset-failed|enable|disable|reenable|preset|\
preset-all|mask|unmask|link|revert|add-wants|add-requires|edit|set-default|cancel|\
set-environment|unset-environment|import-environment|daemon-reload|daemon-reexec|\
log-level|log-target|service-watchdogs|default|rescue|emergency|halt|poweroff|reboot|\
kexec|soft-reboot|exit|switch-root|sleep|suspend|hibernate|hybrid-sleep|\
suspend-then-hibernate";

/// The verbs of `systemctl --user` whose change outlives the session.
const SYSTEMCTL_PERSIST: &str = "enable|reenable|link|edit|set-environment|unset-environment|\
import-environment|preset|preset-all|mask|add-wants|add-requires|set-property|revert|\
set-default";

/// The verbs of `systemctl --user` that start a unit, whose process is not in the job's
/// process tree.
const SYSTEMCTL_START: &str = "start|restart|try-restart|reload-or-restart|\
try-reload-or-restart|reload-or-try-restart|condrestart|isolate|enqueue-marked";

/// The verbs of `loginctl` that change a session, a user or a seat.
const LOGINCTL_CHANGE: &str = "activate|lock-session|unlock-session|lock-sessions|\
unlock-sessions|terminate-session|kill-session|terminate-user|kill-user|attach|\
flush-devices|terminate-seat";

/// The rows, in order: the first row that a command matches decides it, so a narrower
/// row of a program comes before a wider one.
const SPECS: &[Spec] = &[
    spec("yay", &[], P),
    spec("paru", &[], P),
    spec("pikaur", &[], P),
    spec("aura", &[], P),
    spec("docker", &["run"], P).job(),
    spec("docker", &["container", "run"], P).job(),
    spec("docker", &[], P),
    spec("podman", &["run"], P).job(),
    spec("podman", &["container", "run"], P).job(),
    spec("podman", &[], P),
    spec("machinectl", &[], P),
    spec("nsenter", &[], P),
    spec("passwd", &[], P),
    spec("chsh", &[], P),
    spec("chfn", &[], P),
    spec("newgrp", &[], P),
    spec("busctl", &["call|set-property|emit"], P).job(),
    spec("gdbus", &["call|emit"], P),
    spec("systemctl", &[SYSTEMCTL_CHANGE], P).forbid(&["--user"]).job(),
    spec("systemctl", &[SYSTEMCTL_PERSIST], L).job(),
    spec("systemctl", &[SYSTEMCTL_START], L).job_only(),
    spec("hostnamectl", &["set-*"], P),
    spec("hostnamectl", &["hostname"], P).min_operands(1),
    spec("timedatectl", &["set-*"], P),
    spec("localectl", &["set-*"], P),
    spec("loginctl", &["enable-linger|disable-linger"], L).job(),
    spec("loginctl", &[LOGINCTL_CHANGE], P),
    spec("systemd-run", &[], P).forbid(&["--user"]).job(),
    spec("systemd-run", &[], L).job(),
    spec("crontab", &[], L).forbid(&["-l"]).job(),
    spec("at", &[], L).job(),
    spec("batch", &[], L).job(),
];

/// The rows, built once, and their programs, for the quick check of a line.
static ROWS: LazyLock<(Vec<Row>, Vec<&'static str>)> = LazyLock::new(|| {
    let rows = SPECS
        .iter()
        .map(|spec| {
            let mut pattern = CommandPattern::new(spec.program)
                .with_args(spec.verb.iter().copied())
                .with_forbid(spec.forbid.iter().copied());
            if let Some(min) = spec.min_operands {
                pattern = pattern.with_min_operands(min);
            }
            Row { pattern, kind: spec.kind, full: spec.full, job: spec.job }
        })
        .collect();
    let mut programs: Vec<&'static str> = SPECS.iter().map(|spec| spec.program).collect();
    programs.dedup();
    (rows, programs)
});

/// One command of a line that a row names.
#[derive(Debug, Clone)]
pub(crate) struct Hit {
    /// The command's words, joined by spaces, as a reason shows them.
    pub(crate) part: String,
    /// The row.
    pub(crate) row: &'static Row,
}

/// The commands of `line` that a row names, in the order of the line, each with the
/// first row that it matches.
pub(crate) fn hits(line: &str) -> Vec<Hit> {
    let (rows, programs) = &*ROWS;
    // NOTE: the lenient split costs more than the rest of a short line's decision, so a
    // line that names no program of a row skips it.
    if !command::may_name_any(line, programs) {
        return Vec::new();
    }
    exits::lenient_commands(line)
        .iter()
        .filter_map(|words| {
            let row = rows.iter().find(|row| row.matches(words))?;
            Some(Hit { part: exits::command_text(words), row })
        })
        .collect()
}

impl Row {
    /// True when the simple command `words`, program first, matches this row in one of
    /// its forms.
    fn matches(&self, words: &[String]) -> bool {
        command::run_forms(words)
            .filter(|form| form.head == self.pattern.program)
            .any(|form| self.matches_form(form.head, form.rest))
    }

    /// True when the program `program` with the words `rest` matches: a row with no
    /// verb at once, a row with a verb where the verb may stand after the program's
    /// own options. A word that the row forbids counts before the verb too.
    fn matches_form(&self, program: &str, rest: &[String]) -> bool {
        if self.pattern.args.is_empty() {
            return self.pattern.matches_split(program, rest);
        }
        let forbidden_before = |at: usize| {
            rest[..at]
                .iter()
                .any(|word| self.pattern.forbid.iter().any(|entry| forbids(entry, word)))
        };
        let fits = |at: usize| {
            at <= rest.len()
                && !forbidden_before(at)
                && self.pattern.matches_split(program, &rest[at..])
        };
        match globals::table(program) {
            Some(table) => {
                let readings = globals::readings(table, rest);
                // NOTE: as for a rule that asks: when efr cannot read where the verb
                // stands, the row matches.
                readings.unreadable || fits(0) || readings.subcommands.into_iter().any(fits)
            }
            None => {
                let verb = rest.iter().position(|word| !word.starts_with('-')).unwrap_or(0);
                fits(0) || fits(verb)
            }
        }
    }
}

#[cfg(test)]
mod tests;
