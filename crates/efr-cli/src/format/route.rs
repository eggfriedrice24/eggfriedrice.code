//! The event lines at the start of a reply (DV4, DV52, `DECISIONS.md` "The frame of a
//! turn"): a reply has no first line, and a line comes only when something changed.
//! `↪` names a change of the terminal's conversation, such as `↪ back to "fix the
//! tests" in app (2 h ago)`; `⇄` names a switch of model, provider or account, such as
//! `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high`. A pick-up names the mode that
//! its turn runs in when the corner showed another one (LN8-Pickup): `↪ picked up "fix
//! the proxy test" in app (25 min ago) · runs as cautious · ,new starts fresh`. When
//! both change, `↪` comes first. Each line is pieces with their tones (TM-Legend 4, 5;
//! TM-Scope 19): the mark in `accent`, the sentence in `text`, the age and what follows
//! it `muted`, a command such as `,new` in `code`.
//!
//! The place outside projects is home: the mark `⌂` and the words "at home", "from
//! home". A prompt at home in a git repository gets the repo hint at most once a day
//! (DV53): `⌂ ~/p/tool is a git repo but not a project: writes there ask you.` muted,
//! then `efr project add ~/p/tool` in `code`. The status row of a running turn ends with
//! the scope, such as `app` or `⌂ ~/notes`. `efr history` shows a `terminal_attached`
//! event as `picked up in /dev/pts/7`.
//!
//! Every glyph comes from `efr_render::Glyphs`, which has an ASCII form of each.

use std::path::Path;

use efr_protocol::{
    AttachHow, Mode, NewReason, RepoHint, RouteLabel, RouteScope, Switch, SwitchedModel,
};
use efr_render::{Glyphs, RenderOptions};
use jiff::Timestamp;

use super::context::count;
use super::sandbox::tilde;
use super::{Pieces, Tone, one_line};

/// The `↪` line of a change of the terminal's conversation, for a prompt in `scope`
/// (TM-Scope 19): the mark, the sentence, then the age or the reason in parentheses.
/// A pick-up names `runs_as`, the mode that its turn runs in when the corner showed
/// another one ([`crate::mode_file::runs_as`]), and fits the lane of `options`, the
/// options of the window ([`picked_up_line`]).
pub(crate) fn switch_line(
    switch: &Switch,
    scope: &RouteLabel,
    now: Timestamp,
    home: Option<&Path>,
    runs_as: Option<Mode>,
    options: &RenderOptions,
) -> Pieces {
    let glyphs = options.glyphs();
    let (sentence, rest) = match switch {
        Switch::Back { title, updated_at } => (
            format!("back to {} {}", titled(title.as_deref()), in_scope(scope)),
            format!("({})", age(*updated_at, now)),
        ),
        Switch::PickedUp { title, updated_at } => {
            let picked = PickedUp {
                title: title.as_deref(),
                place: in_scope(scope),
                age: age(*updated_at, now),
                runs_as,
            };
            return picked_up_line(&picked, options);
        }
        Switch::New { from, reason } => {
            let why = match (reason, from) {
                (NewReason::Scope, Some(from)) => format!("(from {})", from_label(from, home)),
                (NewReason::Idle { hours }, _) => {
                    format!("(the last one was idle for {hours} h)")
                }
                (NewReason::Moved { tty, title }, _) => {
                    format!("({} moved to {})", titled(title.as_deref()), one_line(tty))
                }
                _ => String::new(),
            };
            (format!("new conversation {}", for_scope(scope)), why)
        }
        // NOTE: a kind of switch from a newer daemon: the line still says that the
        // conversation changed, with no reason that this efr cannot read.
        _ => (format!("another conversation {}", in_scope(scope)), String::new()),
    };
    event_line(glyphs.conversation, &sentence, &rest)
}

/// An event line: `mark` in `accent`, then ` sentence` in `text`, then ` rest` muted.
fn event_line(mark: &str, sentence: &str, rest: &str) -> Pieces {
    let mut line = vec![(mark.to_owned(), Tone::Accent), (format!(" {sentence}"), Tone::Text)];
    if !rest.is_empty() {
        line.push((format!(" {rest}"), Tone::Dim));
    }
    line
}

/// The parts of the `↪` row of a pick-up.
struct PickedUp<'a> {
    title: Option<&'a str>,
    /// `in app`, or `at home`.
    place: String,
    /// `25 min ago`.
    age: String,
    /// The mode of the turn, when the corner showed another one.
    runs_as: Option<Mode>,
}

/// The parts that a narrow lane drops from a pick-up row, in their order (LN8-Pickup,
/// choice A of "Drop order at 60"): the age, then the place, which the corner names,
/// then ` starts fresh` after `,new`. Each constant is the count of the drops after
/// which its part is gone.
const DROPS_AGE: usize = 1;
const DROPS_PLACE: usize = 2;
const DROPS_STARTS_FRESH: usize = 3;

/// The count of the drop steps of a pick-up row: all its parts that can go.
const PICKUP_DROPS: usize = DROPS_STARTS_FRESH;

impl PickedUp<'_> {
    /// The row without its first `dropped` parts of [`PICKUP_DROPS`], with `title` (in
    /// quotes) for the title.
    fn pieces(&self, title: &str, dropped: usize, glyphs: &Glyphs) -> Pieces {
        let separator = format!(" {} ", glyphs.separator);
        let mut sentence = format!(" picked up {title}");
        if dropped < DROPS_PLACE {
            sentence.push(' ');
            sentence.push_str(&self.place);
        }
        let mut line = vec![(glyphs.conversation.to_owned(), Tone::Accent), (sentence, Tone::Text)];
        if dropped < DROPS_AGE {
            line.push((format!(" ({})", self.age), Tone::Dim));
        }
        if let Some(mode) = self.runs_as {
            line.push((format!("{separator}runs as "), Tone::Dim));
            line.push((mode.to_string(), Tone::Text));
        }
        line.push((separator, Tone::Dim));
        line.push((",new".to_owned(), Tone::Code));
        if dropped < DROPS_STARTS_FRESH {
            line.push((" starts fresh".to_owned(), Tone::Dim));
        }
        line
    }
}

/// The `↪` row of a pick-up (LN8-Pickup): `↪ picked up "fix the proxy test" in app (25
/// min ago) · runs as cautious · ,new starts fresh`, the mark in `accent`, the sentence
/// and the mode in `text` (the mode is the fact of the row), `,new` in `code`, the rest
/// muted. A row wider than the lane drops the age, then the place, then ` starts fresh`,
/// and last cuts the title in its middle: `↪ picked up "fix the proxy test" · runs as
/// cautious · ,new` in a window of 60 columns. Off a terminal it stays whole.
fn picked_up_line(picked: &PickedUp<'_>, options: &RenderOptions) -> Pieces {
    let glyphs = options.glyphs();
    let lane = super::lane_options(options);
    let method = lane.width_method();
    let title = titled(picked.title);
    for dropped in 0..=PICKUP_DROPS {
        let line = picked.pieces(&title, dropped, glyphs);
        if super::pieces_width(&line, method) <= super::lane_fit(&lane) {
            return line;
        }
    }
    let Some(text) = picked.title.map(one_line) else {
        return picked.pieces(&title, PICKUP_DROPS, glyphs);
    };
    // NOTE: the rest of the row with an empty title in quotes.
    let rest = super::pieces_width(&picked.pieces("\"\"", PICKUP_DROPS, glyphs), method);
    let room = super::lane_room(&lane).saturating_sub(rest);
    let cut = super::cut_middle_words(&text, room, glyphs.more, method);
    picked.pieces(&format!("\"{cut}\""), PICKUP_DROPS, glyphs)
}

/// `in app`, or `at home`.
fn in_scope(scope: &RouteLabel) -> String {
    match (&scope.scope, &scope.name) {
        (RouteScope::Project(_), Some(name)) => format!("in {}", one_line(name)),
        (RouteScope::Project(_), None) => "in a removed project".to_owned(),
        _ => "at home".to_owned(),
    }
}

/// `for app`, or `at home`.
fn for_scope(scope: &RouteLabel) -> String {
    match (&scope.scope, &scope.name) {
        (RouteScope::Project(_), Some(name)) => format!("for {}", one_line(name)),
        (RouteScope::Project(_), None) => "for a removed project".to_owned(),
        _ => "at home".to_owned(),
    }
}

/// Where the terminal was before: the project's name, the root of a project that is no
/// longer registered, or `home`.
fn from_label(label: &RouteLabel, home: Option<&Path>) -> String {
    match (&label.scope, &label.name) {
        (RouteScope::Project(_), Some(name)) => one_line(name),
        (RouteScope::Project(_), None) if !label.dir.as_os_str().is_empty() => {
            tilde(&label.dir, home)
        }
        _ => "home".to_owned(),
    }
}

/// The line of the hint at home in a git repository that is not a registered project
/// (DV53, TM-Scope 19): the sentence muted, then the command that registers it in
/// `code`. The command is one that the user can paste: a path that a shell word cannot
/// hold as it is shows in single quotes, in full.
pub(crate) fn hint_line(hint: &RepoHint, home: Option<&Path>, glyphs: &Glyphs) -> Pieces {
    let shown = tilde(&hint.root, home);
    vec![
        (
            format!(
                "{} {shown} is a git repo but not a project: writes there ask you.",
                glyphs.home
            ),
            Tone::Dim,
        ),
        (" ".to_owned(), Tone::Plain),
        (format!("efr project add {}", shell_word(&hint.root, &shown)), Tone::Code),
    ]
}

/// `shown` when a shell reads it as one word for the path `path` (a `~` at its start
/// included), else `path` in single quotes.
fn shell_word(path: &Path, shown: &str) -> String {
    let plain = shown.chars().enumerate().all(|(at, c)| {
        c.is_ascii_alphanumeric() || "/._-+,:@%=".contains(c) || (c == '~' && at == 0)
    });
    if plain {
        return shown.to_owned();
    }
    let full = one_line(&path.display().to_string());
    format!("'{}'", full.replace('\'', r"'\''"))
}

/// The scope at the end of the status row of a running turn: the project's name, or
/// the home mark and the prompt's directory.
pub(crate) fn scope_mark(scope: &RouteLabel, home: Option<&Path>, glyphs: &Glyphs) -> String {
    match (&scope.scope, &scope.name) {
        (RouteScope::Project(_), Some(name)) => one_line(name),
        (RouteScope::Project(_), None) => "removed project".to_owned(),
        _ => format!("{} {}", glyphs.home, tilde(&scope.dir, home)),
    }
}

/// A conversation's title in quotes, or what stands for a missing one.
fn titled(title: Option<&str>) -> String {
    match title {
        Some(title) => format!("\"{}\"", one_line(title)),
        None => "a conversation with no title".to_owned(),
    }
}

/// How long ago `then` was, in one coarse unit: `just now`, `25 min ago`, `2 h ago`,
/// `3 d ago`.
pub(crate) fn age(then: Timestamp, now: Timestamp) -> String {
    let seconds = now.duration_since(then).as_secs().max(0).unsigned_abs();
    match seconds {
        0..60 => "just now".to_owned(),
        60..3_600 => format!("{} min ago", seconds / 60),
        3_600..86_400 => format!("{} h ago", seconds / 3_600),
        _ => format!("{} d ago", seconds / 86_400),
    }
}

/// The line of `efr history` for a `terminal_attached` event.
pub(crate) fn attached(tty: &str, how: AttachHow) -> String {
    let what = match how {
        AttachHow::Resumed => "resumed",
        AttachHow::PickedUp => "picked up",
        _ => "attached",
    };
    format!("{what} in {}", one_line(tty))
}

/// The line of a switch of model, provider or account (TM-Legend 5, TM-Endings 5 to 7,
/// TM-Scope 19): `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high`, the mark in
/// `accent`, the new side in `text`, the rest `muted`. `from` and `to` are the sides of
/// `model_switched`. Then, after the separator, `context compacted 86k → 6k` when a
/// compaction of the turn came before anything else (`compacted`: the tokens before and
/// after), else `cache starts cold` when only the provider or the account changed: the
/// prompt cache of one provider does not serve another.
pub(crate) fn model_line(
    from: &SwitchedModel,
    to: &SwitchedModel,
    compacted: Option<(u64, u64)>,
    glyphs: &Glyphs,
) -> Pieces {
    // NOTE: the same model on another account names the default account too, as
    // `,model` takes it (TM-Accounts 6: `was openai/gpt-6.1-sol medium`); else the two
    // sides read the same.
    let both = from.model == to.model && from.provider != to.provider;
    let mut rest = format!("was {}", side(from, both));
    if let Some((before, after)) = compacted {
        rest.push_str(&format!(
            " {} context compacted {} {} {}",
            glyphs.separator,
            count(before),
            glyphs.arrow,
            count(after)
        ));
    } else if from.model == to.model {
        rest.push_str(&format!(" {} cache starts cold", glyphs.separator));
    }
    vec![
        (glyphs.switch.to_owned(), Tone::Accent),
        (format!(" {}  ", side(to, both)), Tone::Text),
        (rest, Tone::Dim),
    ]
}

/// One side of a switch as `,model` takes it: `work/claude-opus-5-5 high`, the account
/// of the provider id (`anthropic-api.work` names `work`), the model and the effort.
/// A provider id with no account gives the model alone, or with `named` its short name
/// (`openai/gpt-6.1-sol`). A turn that sent no effort gives the model's default effort,
/// as `,model` names it, else no effort.
fn side(model: &SwitchedModel, named: bool) -> String {
    let account = model.provider.as_deref().and_then(|provider| provider.split_once('.'));
    let mut text = match (account, model.provider.as_deref()) {
        (Some((_, account)), _) if !account.is_empty() => {
            format!("{}/{}", one_line(account), one_line(&model.model))
        }
        (None, Some(provider)) if named => {
            format!("{}/{}", super::accounts::account_of(provider), one_line(&model.model))
        }
        _ => one_line(&model.model),
    };
    let effort = model.effort.as_deref().or(model.default_effort.as_deref());
    if let Some(effort) = effort.filter(|effort| !effort.is_empty()) {
        text.push(' ');
        text.push_str(&one_line(effort));
    }
    text
}

#[cfg(test)]
mod tests;
