//! The two labels of a declared call (efr's r014 plan, 3.7).
//!
//! A label reads the one command of a line that must hold one command: a line with
//! `needs.outside`, or one that gets a login. The one-command rule of the conversation
//! refuses such a line when it holds more than one command, a variable or a
//! substitution, so the strict split gives that command exactly. A label can name a
//! kind or make a route stricter. It never gives a grant, and a line that it misses
//! keeps the strict route of `outside` or of its login.
//!
//! - `privilege`: the `outside` exit of a line whose command runs a program as another
//!   user, such as `sudo`, gets the kind `privilege`. The record then holds the fact,
//!   and the reviewer takes the ask of the privileged program beside it.
//! - A package publish: each login of a line whose command publishes, yanks or changes
//!   the owners of a package gets [`Approver::Guarded`], with the verb as its one name.
//!   A version can never be published again, so the reviewer judges it only when a
//!   user message names the verb.

use efr_protocol::ExitKind;

use super::{Approver, ExitNeed};
use crate::command::{self, SimpleCommand, base_name};

/// The programs that publish a package, each with the verbs that do it.
const PUBLISH: &[(&str, &[&str])] = &[
    ("npm", &["publish"]),
    ("pnpm", &["publish"]),
    ("yarn", &["publish"]),
    ("cargo", &["publish", "yank", "owner"]),
    ("twine", &["upload"]),
    ("gem", &["push"]),
];

/// The note of a guarded publish.
pub(crate) const PUBLISH_NOTE: &str = "a package publish: a version can never be published again";

/// Sets the labels of `found`, the exits of the declared call of `line`.
pub(super) fn apply(line: &str, found: &mut [ExitNeed]) {
    let outside = found.iter().any(|need| need.kind == ExitKind::Outside);
    let login = found.iter().any(ExitNeed::carries_login);
    if !outside && !login {
        return;
    }
    // NOTE: the split reads `$SCRATCH` as a path, as the one-command rule does, which
    // let the line through: else a sudo line that writes into `$SCRATCH` kept the kind
    // `outside`, and the ask of `sudo` beside it went to the user (r015 run, H25).
    let line = super::known_words_as_literals(line, Some("/scratch"));
    let Ok(commands) = command::analyze_with_redirects(&line) else { return };
    if outside && let Some(privileged) = commands.iter().find(|c| command::privileged(c).is_some())
    {
        for need in found.iter_mut().filter(|need| need.kind == ExitKind::Outside) {
            need.kind = ExitKind::Privilege;
            need.part = privileged.text().into();
        }
    }
    if login && let Some(verb) = commands.iter().find_map(publish_verb) {
        for need in found.iter_mut().filter(|need| need.carries_login()) {
            need.approver = Approver::Guarded;
            need.names = vec![verb.to_owned()];
            if !need.notes.iter().any(|note| note == PUBLISH_NOTE) {
                need.notes.push(PUBLISH_NOTE.to_owned());
            }
        }
    }
}

/// The verb of `command` when it publishes a package: the first word after the program
/// that is no option, and for `yarn npm publish` the one after `npm`. The program counts
/// by its base name and behind a wrapper such as `env`.
fn publish_verb(command: &SimpleCommand) -> Option<&'static str> {
    command::run_forms(&command.words).find_map(|form| {
        let (_, verbs) = PUBLISH.iter().find(|(program, _)| *program == base_name(form.head))?;
        let mut words = form.rest.iter().filter(|word| !word.starts_with('-'));
        let mut verb = words.next()?;
        if form.head == "yarn" && verb == "npm" {
            verb = words.next()?;
        }
        verbs.iter().find(|known| **known == verb.as_str()).copied()
    })
}

#[cfg(test)]
mod tests;
