//! What a call or a turn changed in the files of its roots, as the daemon's snapshots
//! see them: the fact on the row of a shell call, the line at the end of a turn and the
//! list of `efr diff --stat`. After an `auto` turn that `efr undo` can take back, the
//! line of the turn names the roots, the files outside them and the hint, then what no
//! snapshot covers; `efr history` names each undo and, with `--verbose`, each snapshot.
//! One builder, [`end_rows`], gives the end rows of a turn to the live view and to `efr
//! history`, so both show the same rows (plan r017 slice 2, section 3).
//!
//! ```text
//! changed Cargo.toml +1 · Cargo.lock +18 · deleted 14 files
//! 3 files changed  +24 -7  crates/app/src/turn.rs, tests/steer.rs, CHANGELOG.md
//! changed 4 files  +12 -3  in app and 2 in ~ · efr undo reverts this turn
//! not covered: target/ (ignored, large), refs of app (shallow)
//! ```
//!
//! The line of a turn names at most three files after its counts, each after the first
//! without the directories that it shares with the first, then how many more. The
//! count of the files is in `text`, the names and the rest in `muted`. `efr diff
//! --stat` starts with a table of the groups of the files ([`groups`]) when a file is
//! not code.
//!
//! Every path comes from the daemon and passes through [`one_line`]. Added lines are in
//! the `success` role and removed lines in the `error` role.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use efr_config::DiffGroups;
use efr_protocol::{
    ChangeKind, Event, FileChange, FileChanges, ForcedFiles, OtherFiles, RefChange, RootFiles,
    SnapshotPhase, TurnId, TurnUndoInfo,
};
use efr_render::{Glyphs, RenderOptions, WidthMethod, text_width};

use super::groups::{self, GroupCount};
use super::{NARROW, Painted, Tone, files, grouped, one_line, paint};

/// A file outside the roots that the calls of a turn changed (`home_file_changed`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HomeChange {
    pub(crate) path: PathBuf,
    pub(crate) real: Option<PathBuf>,
    /// The copy in efr's phase A backup store, in an event from before the home store.
    pub(crate) backup: Option<PathBuf>,
    pub(crate) floor: bool,
    pub(crate) covered: bool,
}

impl HomeChange {
    /// The change that `event` reports; `None` for an event that is not a
    /// `home_file_changed`.
    pub(crate) fn of(event: &Event) -> Option<HomeChange> {
        match event {
            Event::HomeFileChanged { path, real, backup, floor, covered, .. } => Some(HomeChange {
                path: path.clone(),
                real: real.clone(),
                backup: backup.clone(),
                floor: *floor,
                covered: *covered,
            }),
            _ => None,
        }
    }
}

/// Adds `change` to `changes`, which hold one entry for each path, in the order of the
/// first change: efrd reports a file once for each call that changed it, and the end
/// of a turn names it once. The backup and the real file of the last change count. A
/// file is covered only when each change says so, because undo cannot revert a change
/// that efr did not copy.
pub(crate) fn add_home_change(changes: &mut Vec<HomeChange>, change: HomeChange) {
    match changes.iter_mut().find(|known| known.path == change.path) {
        Some(known) => {
            known.covered &= change.covered;
            known.floor |= change.floor;
            known.backup = change.backup;
            if change.real.is_some() {
                known.real = change.real;
            }
        }
        None => changes.push(change),
    }
}

/// The sign of a count of removed lines: a plain hyphen-minus, as a diff writes it.
pub(crate) const MINUS: char = '-';

/// The files of one kind that the fact of a call names; with more, it counts them.
const FACT_FILES: usize = 2;

/// The word of a kind of change, in a call's row and in the list.
fn word(kind: ChangeKind) -> &'static str {
    match kind {
        ChangeKind::Added => "new",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        _ => "changed",
    }
}

/// The name of the file at `path` in the fact of a call and in the changes row, safe to
/// print. A file of the project shows its last part, `desktop.txt` for
/// `packages/desktop.txt`. A file outside the project shows the whole path that efrd
/// gives it: `~/.config/imv/config` below the home directory, `$SCRATCH/notes.md` in
/// the scratch dir, `/etc/hosts` elsewhere.
fn shown_name(path: &str) -> String {
    let path = path.trim_end_matches('/');
    if is_outside(path) {
        return one_line(path);
    }
    one_line(path.rsplit('/').next().unwrap_or(path))
}

/// True when `path` of a [`FileChange`] names a file outside the project root: efrd
/// writes such a path under `~/`, under `$SCRATCH/` or whole.
fn is_outside(path: &str) -> bool {
    path.starts_with('/') || path.starts_with("~/") || path.starts_with("$SCRATCH/")
}

/// The path of `file`, safe to print: `from → path` for a rename.
fn path(file: &FileChange, glyphs: &Glyphs) -> String {
    match (&file.from, file.kind) {
        (Some(from), ChangeKind::Renamed) => {
            format!("{} {} {}", one_line(from), glyphs.arrow, one_line(&file.path))
        }
        _ => one_line(&file.path),
    }
}

/// ` · ` with the separator of `glyphs`.
fn join(glyphs: &Glyphs) -> String {
    format!(" {} ", glyphs.separator)
}

/// `+3 -1` as pieces, a part left out when it is 0; nothing when both are.
pub(crate) fn counts(added: u32, removed: u32) -> Vec<Painted> {
    let mut pieces = Vec::new();
    if added > 0 {
        pieces.push((format!("+{added}"), Tone::Success));
    }
    if removed > 0 {
        if added > 0 {
            pieces.push((" ".to_owned(), Tone::Dim));
        }
        pieces.push((format!("{MINUS}{removed}"), Tone::Failure));
    }
    pieces
}

/// The counts of `file` after its name in the fact of a call, with a space before them:
/// `+6`, `+1 -1`, `-212`. None for a binary file and for a file that efr could not
/// count (`uncounted`).
fn fact_counts(file: &FileChange) -> Vec<Painted> {
    if file.binary || file.uncounted {
        return Vec::new();
    }
    let counts = counts(file.added, file.removed);
    if counts.is_empty() {
        return counts;
    }
    let mut pieces = vec![(" ".to_owned(), Tone::Text)];
    pieces.extend(counts);
    pieces
}

/// The fact of a shell call that changed files, on its row (the spec row "A call that
/// changed something"): `new ~/.config/imv/config +6`, `deleted 14 files`, `changed
/// Cargo.toml +1 · Cargo.lock +18`. Each kind of change in the order that the kinds
/// first come: its word, then its files by their names ([`shown_name`]: the base name
/// of a file of the project, the whole path of a file outside it) with their counts,
/// at most [`FACT_FILES`], else the count of its files. The word and ` · ` are muted, a
/// name in `text`, the
/// counts in colour. A rename names both sides. Files that the list of efrd leaves out
/// end it as `(+2 more)`. When every listed file has one kind and they are too many to
/// name, the fact counts them all, those that the list leaves out too, with the
/// thousands apart, and all of it is muted: `deleted 1 812 files` (LN7-Calls 5). Empty
/// when nothing changed.
pub(crate) fn call_fact(changes: &FileChanges, options: &RenderOptions) -> Vec<Painted> {
    let glyphs = options.glyphs();
    let join = join(glyphs);
    let mut words: Vec<&str> = Vec::new();
    for file in &changes.files {
        if !words.contains(&word(file.kind)) {
            words.push(word(file.kind));
        }
    }
    let all = usize::try_from(changes.count()).unwrap_or(usize::MAX);
    if let [kind_word] = words[..]
        && all > FACT_FILES
    {
        return vec![(format!("{kind_word} {}", files(all)), Tone::Dim)];
    }
    let mut pieces: Vec<Painted> = Vec::new();
    for (at, kind_word) in words.iter().enumerate() {
        if at > 0 {
            pieces.push((join.clone(), Tone::Dim));
        }
        pieces.push(((*kind_word).to_owned(), Tone::Dim));
        let files: Vec<&FileChange> =
            changes.files.iter().filter(|file| word(file.kind) == *kind_word).collect();
        if files.len() > FACT_FILES {
            pieces.push((format!(" {}", super::files(files.len())), Tone::Text));
            continue;
        }
        for (number, file) in files.iter().enumerate() {
            if number > 0 {
                pieces.push((join.clone(), Tone::Dim));
            }
            let name = match (&file.from, file.kind) {
                (Some(from), ChangeKind::Renamed) => {
                    format!("{} {} {}", shown_name(from), glyphs.arrow, shown_name(&file.path))
                }
                _ => shown_name(&file.path),
            };
            // NOTE: the first name follows the word; ` · ` stands before the others.
            let space = if number == 0 { " " } else { "" };
            pieces.push((format!("{space}{name}"), Tone::Text));
            pieces.extend(fact_counts(file));
        }
    }
    let more = usize::try_from(changes.more).unwrap_or(usize::MAX);
    match (pieces.is_empty(), more) {
        (_, 0) => {}
        (true, more) => pieces.push((files_changed(more), Tone::Dim)),
        (false, more) => pieces.push((format!(" (+{} more)", grouped(more)), Tone::Dim)),
    }
    pieces
}

/// `fact` of [`call_fact`] cut to `room` columns by whole items, so that no file loses
/// its counts: the items before the first ` · ` that does not fit, then ` …` muted, such
/// as `changed Cargo.toml +1 …`. The fact as it is when it fits. When not even its
/// first item fits, the path of that item is cut in its middle and keeps its file name
/// whole, `new ~/…/imv.desktop +6`; when no such cut fits, the cut of
/// [`super::cut_pieces`].
pub(crate) fn cut_fact(fact: &[Painted], room: usize, options: &RenderOptions) -> Vec<Painted> {
    let method = options.width_method();
    if super::pieces_width(fact, method) <= room {
        return fact.to_vec();
    }
    let glyphs = options.glyphs();
    let join = join(glyphs);
    let end = (format!(" {}", glyphs.more), Tone::Dim);
    let end_width = text_width(&end.0, method);
    let joins: Vec<usize> =
        fact.iter().enumerate().filter(|(_, piece)| piece.0 == join).map(|(at, _)| at).collect();
    let kept = joins
        .iter()
        .take_while(|at| super::pieces_width(&fact[..**at], method) + end_width <= room)
        .last();
    if let Some(at) = kept {
        let mut out = fact[..*at].to_vec();
        out.push(end);
        return out;
    }
    let (item, tail) = match joins.first() {
        Some(at) => (&fact[..*at], Some(end)),
        None => (fact, None),
    };
    path_cut_item(item, tail, room, options)
        .unwrap_or_else(|| super::cut_pieces(fact, room, glyphs.more, method))
}

/// The first item of a fact, `item`, with the path of its name cut in its middle to
/// fit `room` columns with `tail` after it: `new ~/…/imv.desktop +6`. `None` when the
/// name holds no path of 3 parts or more, or no cut of it fits.
fn path_cut_item(
    item: &[Painted],
    tail: Option<Painted>,
    room: usize,
    options: &RenderOptions,
) -> Option<Vec<Painted>> {
    let method = options.width_method();
    let at = item.iter().position(|piece| piece.1 == Tone::Text)?;
    let tail_width = tail.as_ref().map_or(0, |tail| text_width(&tail.0, method));
    let others = super::pieces_width(item, method) - text_width(&item[at].0, method);
    let left = room.checked_sub(others + tail_width)?;
    let name = super::path_cut(&item[at].0, left, options.glyphs().more, method)?;
    let mut out = item.to_vec();
    out[at].0 = name;
    out.extend(tail);
    Some(out)
}

/// `1 file changed` or `3 files changed`.
fn files_changed(count: usize) -> String {
    format!("{} changed", files(count))
}

/// The number of files in `changes`, those left out of its list too.
fn file_count(changes: &FileChanges) -> usize {
    changes.files.len() + usize::try_from(changes.more).unwrap_or(0)
}

/// The files that the line of a turn names; the rest are counted.
const LINE_FILES: usize = 3;

/// The count of the files and the lines, as the start of the line of a turn: `3 files
/// changed` in `text`, two spaces, `+24 -7` in colour.
fn total_pieces(count: &str, added: u32, removed: u32) -> Vec<Painted> {
    let mut pieces = vec![(count.to_owned(), Tone::Text)];
    let counts = counts(added, removed);
    if !counts.is_empty() {
        pieces.push(("  ".to_owned(), Tone::Plain));
        pieces.extend(counts);
    }
    pieces
}

/// `path` without the directories at its start that it shares with `first`:
/// `crates/app/tests/steer.rs` after `crates/app/src/turn.rs` is `tests/steer.rs`.
pub(crate) fn short_path<'a>(path: &'a str, first: &str) -> &'a str {
    let mut shared = 0;
    for ((at, a), b) in path.char_indices().zip(first.chars()) {
        if a != b {
            break;
        }
        if a == '/' {
            shared = at + 1;
        }
    }
    &path[shared..]
}

/// The names of `paths` for a line: at most `shown`, the first whole and each later one
/// without the directories it shares with the first, joined by `, `, then ` (+N more)`
/// for the rest (`more` names `N more` in the words of the line).
fn names(paths: &[String], hidden: usize, more: impl Fn(usize) -> String) -> String {
    let first = paths.first().map(String::as_str).unwrap_or_default();
    let shown: Vec<&str> = paths
        .iter()
        .take(LINE_FILES)
        .enumerate()
        .map(|(at, path)| if at == 0 { path.as_str() } else { short_path(path, first) })
        .collect();
    let rest = paths.len().saturating_sub(shown.len()) + hidden;
    let mut text = shown.join(", ");
    if rest > 0 && !shown.is_empty() {
        let _ = write!(text, " ({})", more(rest));
    }
    text
}

/// The line at the end of a turn that changed files, as pieces: `3 files changed  +24
/// -7  crates/app/src/turn.rs, tests/steer.rs, CHANGELOG.md (+1 more)`, the count in
/// `text`, the counts in colour and the names muted (TM-Legend 34); empty when it
/// changed none.
pub(crate) fn turn_line(changes: &FileChanges, options: &RenderOptions) -> Vec<Painted> {
    let count = file_count(changes);
    if count == 0 {
        return Vec::new();
    }
    let glyphs = options.glyphs();
    let mut pieces = total_pieces(&files_changed(count), changes.added, changes.removed);
    let paths: Vec<String> = changes.files.iter().map(|file| path(file, glyphs)).collect();
    let more = usize::try_from(changes.more).unwrap_or(usize::MAX);
    let named = names(&paths, more, |rest| format!("+{rest} more"));
    if !named.is_empty() {
        pieces.push(("  ".to_owned(), Tone::Plain));
        pieces.push((named, Tone::Dim));
    }
    pieces
}

/// The files that the calls of a turn changed, in the order of the calls, for the
/// changes row at its end ([`turn_row`]), and whether a shell call changed one. The
/// follow view and `efr history` both keep one.
#[derive(Debug, Default)]
pub(crate) struct TurnFiles {
    /// Each path with its place in the order of the calls.
    order: HashMap<String, usize>,
    /// A shell call of the turn changed a file: the changes row names `efr undo`.
    shell_changed: bool,
}

impl TurnFiles {
    /// Adds the files that a call changed, after the files of the calls before it; a
    /// path keeps the place of its first call. `shell` is true for a shell call.
    pub(crate) fn add(&mut self, changes: &FileChanges, shell: bool) {
        if changes.files.is_empty() {
            return;
        }
        for file in &changes.files {
            let next = self.order.len();
            self.order.entry(file.path.clone()).or_insert(next);
        }
        self.shell_changed |= shell;
    }

    /// True when a shell call of the turn changed a file.
    pub(crate) fn shell_changed(&self) -> bool {
        self.shell_changed
    }

    /// The place of `path` in the order of the calls; `usize::MAX` for a path that no
    /// call changed, so it comes last.
    fn place(&self, path: &str) -> usize {
        self.order.get(path).copied().unwrap_or(usize::MAX)
    }
}

/// What the end of a turn says of a plain `efr undo` (decision D10 of plan r017 slice 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UndoHint {
    /// Undo reverts all that the row names: `efr undo reverts them` on the changes row,
    /// `efr undo reverts this turn` on the line of `efr undo`.
    All,
    /// Undo reverts this many entries of the changes row; the others need `--force`:
    /// `efr undo reverts 2`.
    Some(u32),
}

impl UndoHint {
    /// The hint of the end of `undo`: when some entries need `--force`, the count of
    /// those that plain undo reverts, for every kind of call, and none when it reverts
    /// none; else [`UndoHint::All`] when `plain` holds (for the changes row: a shell
    /// call changed a file), as before v0.0.17.
    fn of(undo: &TurnUndoInfo, plain: bool) -> Option<UndoHint> {
        match undo.forced.as_deref() {
            Some(forced) if forced.count > 0 => {
                (forced.plain > 0).then_some(UndoHint::Some(forced.plain))
            }
            _ => plain.then_some(UndoHint::All),
        }
    }

    /// The words of the hint, with `all` for what plain undo reverts of the whole row:
    /// `efr undo reverts them`, `efr undo reverts 2`.
    fn words(self, all: &str) -> String {
        match self {
            UndoHint::All => format!("efr undo reverts {all}"),
            UndoHint::Some(count) => format!("efr undo reverts {count}"),
        }
    }
}

/// The changes row at the end of a completed turn (the Lanes build), as pieces: `3 files
/// changed  +11 -2  desktop.txt, mimeapps.list, ~/.config/imv/config · efr undo reverts
/// them`.
/// It joins [`turn_line`] and the hint of [`undo_line`]: the count in `text`, the
/// counts in colour, then muted the names and the hint `hint` (`efr undo reverts them`,
/// or `efr undo reverts 2` when the others need `--force`). One file
/// shows its path; more show their names ([`shown_name`]: the base name of a file of
/// the project, the whole path of a file outside it), in the order of the calls that
/// changed them (`order`; a path not in it comes last), at most [`LINE_FILES`] and then
/// how many more. When the row is wider than `room`, a path outside the project is cut
/// in its middle and keeps its file name whole (`~/…/imv.desktop`); when the row is
/// still too wide, the first names stay and ` (+N)` counts the files with no name
/// (`main.rs (+2)`, LN8-Ends 2 at 60), and when not even the first name fits so, the
/// names go ([`fit_names`]). Empty when the turn changed no file.
pub(crate) fn turn_row(
    changes: &FileChanges,
    order: &TurnFiles,
    hint: Option<UndoHint>,
    room: usize,
    options: &RenderOptions,
) -> Vec<Painted> {
    let count = file_count(changes);
    if count == 0 {
        return Vec::new();
    }
    let glyphs = options.glyphs();
    let method = options.width_method();
    let counted = total_pieces(&files_changed(count), changes.added, changes.removed);
    let hint = hint.map(|hint| {
        let them = if count == 1 { "it" } else { "them" };
        (format!(" {} {}", glyphs.separator, hint.words(them)), Tone::Dim)
    });
    let mut names = match changes.files.as_slice() {
        [one] if count == 1 => vec![path(one, glyphs)],
        files => {
            let mut files: Vec<&FileChange> = files.iter().collect();
            files.sort_by_key(|file| order.place(&file.path));
            files.iter().take(LINE_FILES).map(|file| shown_name(&file.path)).collect()
        }
    };
    let mut row = counted.clone();
    if !names.is_empty() {
        let fixed = super::pieces_width(&counted, method)
            + 2
            + hint.as_ref().map_or(0, |hint| text_width(&hint.0, method));
        if let Some(named) = fit_names(&mut names, count, room.saturating_sub(fixed), options) {
            row.push(("  ".to_owned(), Tone::Plain));
            row.push((named, Tone::Dim));
        }
    }
    row.extend(hint);
    row
}

/// `names` of `count` files as the text of the names of the changes row, in `room`
/// columns: joined by `, `, then ` (+N more)` for the files with no name, as they are
/// when they fit, else with each path outside the project cut in its middle until they
/// fit, its file name whole (`~/…/imv.desktop`). When they do not fit even so, as many
/// names as fit from the first, then ` (+N)` for all files with no name in the row:
/// `main.rs (+2)`. `None` when not even the first name fits so.
fn fit_names(
    names: &mut [String],
    count: usize,
    room: usize,
    options: &RenderOptions,
) -> Option<String> {
    let method = options.width_method();
    let more = options.glyphs().more;
    let hidden = count.saturating_sub(names.len());
    let rest = if hidden > 0 { format!(" (+{} more)", grouped(hidden)) } else { String::new() };
    let joined = |names: &[String]| format!("{}{rest}", names.join(", "));
    for at in 0..names.len() {
        let text = joined(names);
        if super::fits(&text, room, method) {
            return Some(text);
        }
        if !is_outside(&names[at]) {
            continue;
        }
        let left = room.saturating_sub(text_width(&text, method) - text_width(&names[at], method));
        let cut = super::path_cut(&names[at], left, more, method).or_else(|| {
            let parts: Vec<&str> = names[at].split('/').collect();
            let (first, last) = (parts.first()?, parts.last()?);
            (parts.len() >= 3).then(|| format!("{first}/{more}/{last}"))
        });
        if let Some(cut) = cut {
            names[at] = cut;
        }
    }
    let text = joined(names);
    if super::fits(&text, room, method) {
        return Some(text);
    }
    // NOTE: the first names that fit, and the count of all files with no name.
    (1..names.len()).rev().find_map(|shown| {
        let text =
            format!("{} (+{})", names[..shown].join(", "), grouped(count.saturating_sub(shown)));
        super::fits(&text, room, method).then_some(text)
    })
}

/// What the end rows of a turn come from ([`end_rows`]).
#[derive(Debug, Clone, Copy)]
pub(crate) struct EndFacts<'a> {
    /// The turn completed: its changes row names its files in the order of its calls.
    pub(crate) completed: bool,
    /// What the turn changed, from its end event.
    pub(crate) changes: Option<&'a FileChanges>,
    /// What `efr undo` can take back, from its end event.
    pub(crate) undo: Option<&'a TurnUndoInfo>,
    /// The files that the calls of the turn changed, in the order of the calls.
    pub(crate) order: &'a TurnFiles,
    /// What no snapshot covers, by name, for the `not covered:` row. The view leaves out
    /// a name whose reason the line of a file at home took.
    pub(crate) not_covered: &'a [String],
    /// `efr undo` already took the turn back, and no redo followed (O1 of plan r017
    /// slice 2): the rows give no undo hint.
    pub(crate) undone: bool,
}

/// The end rows of a turn before its outcome row, as [`end_rows`] builds them.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct EndRows {
    /// The changes row ([`turn_row`]), the line of `efr undo` ([`undo_line`]) or the
    /// count of the files ([`count_line`]), as pieces; `None` when the turn changed
    /// nothing that one of them names.
    pub(crate) changed: Option<Vec<Painted>>,
    /// The muted rows under it: the files of another program ([`other_files_row`]).
    pub(crate) muted: Vec<String>,
    /// The `not covered:` row ([`not_covered_line`]), which the view puts after the
    /// lines of the files at home.
    pub(crate) not_covered: Option<String>,
}

/// True when the end rows of a turn that ended so list the files of `changes` on the
/// changes row ([`turn_row`]): a completed turn that changed a file. A covered file at
/// home that the row lists then needs no line of its own (D42).
pub(crate) fn lists_files(completed: bool, changes: Option<&FileChanges>) -> bool {
    completed && changes.is_some_and(|changes| file_count(changes) > 0)
}

/// The end rows of a turn, the same for the live view and `efr history`, `room` columns
/// wide (the lane), in `options` (the width of the window). A completed turn that changed
/// a file gets the changes row ([`turn_row`]), with the undo hint when undo can take the
/// turn back and a shell call changed a file. Another turn that undo can take back gets
/// the line of `efr undo` ([`undo_line`]), and one that it cannot the count of its files
/// ([`count_line`]): the rows of the calls above name them. When some entries need
/// `--force`, the hint counts the others for every kind of call, and goes when there
/// are none ([`UndoHint::of`], decision D10). A turn that undo already took back has no
/// hint. For a turn that undo can take back the
/// muted rows follow: the `--force` row ([`forced_row`]), the row of the files of
/// another program, then the `not covered:` row.
pub(crate) fn end_rows(facts: &EndFacts<'_>, room: usize, options: &RenderOptions) -> EndRows {
    let undo = facts.undo.filter(|undo| undo.undoable);
    let hint =
        |plain: bool| undo.filter(|_| !facts.undone).and_then(|undo| UndoHint::of(undo, plain));
    let changed = match (facts.changes, undo) {
        (Some(changes), _) if lists_files(facts.completed, Some(changes)) => {
            let hint = hint(facts.order.shell_changed());
            turn_row(changes, facts.order, hint, room, options)
        }
        (changes, Some(undo)) => undo_line(changes, undo, hint(true), room, options),
        (changes, None) => changes.map(count_line).unwrap_or_default(),
    };
    let forced = undo
        .and_then(|undo| undo.forced.as_deref())
        .and_then(|forced| forced_row(forced, room, options));
    let others = undo
        .and_then(|undo| undo.other_files.as_ref())
        .map(|others| other_files_row(others, room, options));
    let muted = forced.into_iter().chain(others).collect();
    let not_covered =
        undo.and_then(|undo| not_covered_line(facts.not_covered, undo.not_covered_more));
    EndRows { changed: Some(changed).filter(|row| !row.is_empty()), muted, not_covered }
}

/// [`turn_line`] without the names of the files: `1 file changed  +5 -3`, for the end of
/// a turn that did not complete and that undo cannot take back, whose rows of the calls
/// name the files above it (TM-Commands 4).
pub(crate) fn count_line(changes: &FileChanges) -> Vec<Painted> {
    let count = file_count(changes);
    if count == 0 {
        return Vec::new();
    }
    total_pieces(&files_changed(count), changes.added, changes.removed)
}

/// [`turn_line`] as plain text, for a caller that prints it as one line.
pub(crate) fn plain(pieces: &[Painted]) -> String {
    pieces.iter().map(|(text, _)| text.as_str()).collect()
}

/// The most names of the `not covered:` line; the rest are counted.
const NOT_COVERED_NAMES: usize = 5;

/// The line at the end of an `auto` turn that `efr undo` can take back, as pieces:
/// `changed 4 files  +12 -3  in app and 2 in ~ · efr undo reverts this turn`
/// (TM-Endings 17): the count in `text`, the counts in colour, then muted the roots
/// that hold the files and the files outside the roots that efr copied first, and the
/// `hint` (`efr undo reverts this turn`, or `efr undo reverts 2` when the others need
/// `--force`). When the line is wider than `room`, the place goes: `changed 213 files
/// +2 -1  efr undo reverts this turn` (LN8-Refusals 3 at 60). For a turn that only
/// moved refs, the row of [`refs_row`] in `room` columns. Empty when the turn changed no
/// file or ref that undo covers, or undo cannot take the turn back now. The count
/// leaves out the files outside the roots that `changes` lists (protocol v0.0.16 on),
/// as `and 2 in ~` names them.
pub(crate) fn undo_line(
    changes: Option<&FileChanges>,
    undo: &TurnUndoInfo,
    hint: Option<UndoHint>,
    room: usize,
    options: &RenderOptions,
) -> Vec<Painted> {
    if !undo.undoable {
        return Vec::new();
    }
    let separator = options.glyphs().separator;
    let in_roots = undo
        .roots
        .iter()
        .map(|root| usize::try_from(root.files).unwrap_or(usize::MAX))
        .fold(0, usize::saturating_add);
    let outside = changes.map_or(0, |changes| changes.files.len().saturating_sub(in_roots));
    let count = changes.map_or(0, file_count).saturating_sub(outside);
    let home = usize::try_from(undo.home_files).unwrap_or(usize::MAX);
    let roots: Vec<String> =
        undo.roots.iter().filter(|root| root.files > 0).map(|root| one_line(&root.shown)).collect();
    let (pieces, place) = match (count, home) {
        // NOTE: a turn that only moved refs, such as `git reset --soft HEAD~1`.
        (0, 0) => return refs_row(&undo.roots, hint.is_some(), room, options),
        (0, home) => (vec![(format!("changed {}", files(home)), Tone::Text)], "in ~".to_owned()),
        (count, home) => {
            let (added, removed) =
                changes.map_or((0, 0), |changes| (changes.added, changes.removed));
            let pieces = total_pieces(&format!("changed {}", files(count)), added, removed);
            let place = match (roots.as_slice(), home) {
                ([], 0) => String::new(),
                ([], home) => format!("and {home} in ~"),
                (roots, 0) => format!("in {}", joined(roots)),
                (roots, home) => format!("in {} and {home} in ~", roots.join(", ")),
            };
            (pieces, place)
        }
    };
    let hint = hint.map(|hint| hint.words("this turn"));
    let row = |place: &str| {
        let tail = match (place.is_empty(), &hint) {
            (true, None) => return pieces.clone(),
            (true, Some(hint)) => hint.clone(),
            (false, None) => place.to_owned(),
            (false, Some(hint)) => format!("{place} {separator} {hint}"),
        };
        let mut row = pieces.clone();
        row.push(("  ".to_owned(), Tone::Plain));
        row.push((tail, Tone::Dim));
        row
    };
    let placed = row(&place);
    if place.is_empty() || super::pieces_width(&placed, options.width_method()) <= room {
        return placed;
    }
    row("")
}

/// The changes row of a turn that only moved refs (LN7-Ends, "Refs only"), in the form
/// of the changes row of files: `2 refs moved  main, tag v0.0.17 · efr undo reverts
/// them`, the count in `text`, then muted the refs by name and, with `hint`, the hint.
/// Below [`NARROW`] columns, or when the row is wider than `room`, a tag loses its word
/// `tag` (`main, v0.0.17`); when it is still too wide, the names go. An efrd before
/// v0.0.17 names no ref, so the row names the roots: `2 refs moved in app`. Empty when
/// no ref moved.
fn refs_row(roots: &[RootFiles], hint: bool, room: usize, options: &RenderOptions) -> Vec<Painted> {
    let moved: Vec<&RootFiles> = roots.iter().filter(|root| root.refs > 0).collect();
    let refs = moved.iter().map(|root| root.refs).fold(0, u32::saturating_add);
    if refs == 0 {
        return Vec::new();
    }
    let method = options.width_method();
    let (unit, them) = if refs == 1 { ("ref", "it") } else { ("refs", "them") };
    let counted = (format!("{refs} {unit} moved"), Tone::Text);
    let hint = hint
        .then(|| (format!(" {} efr undo reverts {them}", options.glyphs().separator), Tone::Dim));
    let names: Vec<&str> =
        moved.iter().flat_map(|root| &root.ref_names).map(String::as_str).collect();
    let places = if names.is_empty() {
        let roots: Vec<String> = moved.iter().map(|root| one_line(&root.shown)).collect();
        vec![format!("in {}", joined(&roots))]
    } else {
        let rest = usize::try_from(refs).unwrap_or(usize::MAX).saturating_sub(names.len());
        let rest = if rest > 0 { format!(" (+{rest} more)") } else { String::new() };
        let listed = |tag: bool| {
            let shown: Vec<String> = names.iter().map(|name| ref_label(name, tag)).collect();
            format!("{}{rest}", shown.join(", "))
        };
        // NOTE: below 80 columns a tag has no word (LN7-Ends at 60). Unlike the rows of
        // `efr status` ([`narrow`]), this also holds when the output is no terminal:
        // `efr history` renders the row at the width of the terminal it writes for.
        if options.width() < NARROW {
            vec![listed(false)]
        } else {
            vec![listed(true), listed(false)]
        }
    };
    let fixed = text_width(&counted.0, method)
        + 2
        + hint.as_ref().map_or(0, |hint| text_width(&hint.0, method));
    let place =
        places.into_iter().find(|place| super::fits(place, room.saturating_sub(fixed), method));
    let mut row = vec![counted];
    if let Some(place) = place {
        row.push(("  ".to_owned(), Tone::Plain));
        row.push((place, Tone::Dim));
    }
    row.extend(hint);
    row
}

/// A ref as the row of a turn that only moved refs names it: a branch by its name, a
/// tag as `tag v0.0.17` (as `v0.0.17` without `tag`), `stash`, `HEAD`, and another
/// ref by its name below `refs/`.
fn ref_label(name: &str, tag: bool) -> String {
    let label = if let Some(branch) = name.strip_prefix("refs/heads/") {
        branch.to_owned()
    } else if let Some(name) = name.strip_prefix("refs/tags/") {
        if tag { format!("tag {name}") } else { name.to_owned() }
    } else {
        name.strip_prefix("refs/").unwrap_or(name).to_owned()
    };
    one_line(&label)
}

/// `a`, `a and b`, `a, b and c`.
fn joined(names: &[String]) -> String {
    match names {
        [] => String::new(),
        [only] => only.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// The muted row of the files that changed in the turn's roots with no call of the
/// turn (LN7-Ends, "Another program"): `1 file changed by another program ·
/// docs/shot.png · efr undo leaves it`, and for more files the first path and `efr undo
/// leaves them`. The path goes when the row is wider than `room` columns.
pub(crate) fn other_files_row(others: &OtherFiles, room: usize, options: &RenderOptions) -> String {
    let separator = options.glyphs().separator;
    let count = usize::try_from(others.files).unwrap_or(usize::MAX);
    let them = if count == 1 { "it" } else { "them" };
    let head = format!("{} changed by another program", files(count));
    let tail = format!("{separator} efr undo leaves {them}");
    let named = format!("{head} {separator} {} {tail}", one_line(&others.first));
    if text_width(&named, options.width_method()) <= room {
        named
    } else {
        format!("{head} {tail}")
    }
}

/// The muted row of the entries of the changes row that only `efr undo --force`
/// reverts, because another program or a job also changed them (LN8-Ends): `also
/// changed by another program · efr undo --force reverts it` when it is all of them,
/// else the count and the first path, `1 also changed by another program · notes.txt ·
/// efr undo --force reverts it`. When the row is wider than `room` columns, the path
/// goes, then the words after `--force`. `None` when no entry needs `--force`.
pub(crate) fn forced_row(
    forced: &ForcedFiles,
    room: usize,
    options: &RenderOptions,
) -> Option<String> {
    if forced.count == 0 {
        return None;
    }
    let separator = options.glyphs().separator;
    let them = if forced.count == 1 { "it" } else { "them" };
    let force = "efr undo --force";
    let (head, path) = if forced.plain == 0 {
        ("also changed by another program".to_owned(), None)
    } else {
        let head = format!("{} also changed by another program", forced.count);
        (head, Some(one_line(&forced.first)))
    };
    let named =
        path.map(|path| format!("{head} {separator} {path} {separator} {force} reverts {them}"));
    let rows = [named, Some(format!("{head} {separator} {force} reverts {them}"))];
    let method = options.width_method();
    rows.into_iter()
        .flatten()
        .find(|row| text_width(row, method) <= room)
        .or_else(|| Some(format!("{head} {separator} {force}")))
}

/// The line of what `efr undo` cannot bring back, such as `not covered: target/
/// (ignored, large), refs of app (shallow)`: at most five names, then how many more.
/// `None` when nothing is left out.
pub(crate) fn not_covered_line(names: &[String], more: u32) -> Option<String> {
    if names.is_empty() && more == 0 {
        return None;
    }
    let shown: Vec<String> =
        names.iter().take(NOT_COVERED_NAMES).map(|name| one_line(name)).collect();
    let rest = names.len().saturating_sub(shown.len()) + usize::try_from(more).unwrap_or(0);
    let mut line = format!("not covered: {}", shown.join(", "));
    if rest > 0 {
        let _ = write!(line, "{}and {rest} more", if shown.is_empty() { "" } else { " " });
    }
    Some(line)
}

/// The line of an undo in `efr history`, such as `undid turn <id>: 2 files restored,
/// 1 moved to the undo trash`.
pub(crate) fn undo_applied_line(
    turn_id: TurnId,
    redo: bool,
    counts: UndoCounts,
    refs: &[RefChange],
) -> String {
    let mut parts = Vec::new();
    if counts.restored > 0 {
        parts.push(format!("{} restored", files(counts.restored)));
    }
    if counts.trashed > 0 {
        parts.push(format!("{} moved to the undo trash", counts.trashed));
    }
    if counts.deleted > 0 {
        let unit = if counts.deleted == 1 { "link" } else { "links" };
        parts.push(format!("{} {unit} removed", counts.deleted));
    }
    let moved = refs.iter().filter(|change| change.applied == Some(true)).count();
    if moved > 0 {
        let unit = if moved == 1 { "ref" } else { "refs" };
        parts.push(format!("{moved} {unit} moved"));
    }
    if counts.conflicts > 0 {
        parts.push(format!("{} skipped (changed after the turn)", counts.conflicts));
    }
    if counts.not_covered > 0 {
        parts.push(format!("{} not covered", counts.not_covered));
    }
    let verb = if redo { "redid the undo of turn" } else { "undid turn" };
    if counts.stopped {
        parts.push("stopped at a write that failed; efr undo finishes it".to_owned());
    }
    if parts.is_empty() {
        return format!("{verb} {turn_id}: nothing changed");
    }
    format!("{verb} {turn_id}: {}", parts.join(", "))
}

/// The counts of an `undo_applied` event.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct UndoCounts {
    pub(crate) restored: usize,
    pub(crate) trashed: usize,
    pub(crate) deleted: usize,
    pub(crate) conflicts: usize,
    pub(crate) not_covered: usize,
    /// True when the undo stopped at a write that failed.
    pub(crate) stopped: bool,
}

/// The root of the copy of files in the home directory that efrd takes before a call
/// (`efr-daemon`, `tools.rs`).
const HOME_ROOT: &str = "home";

/// The line of a snapshot in `efr history --verbose`, such as `snapshot before the
/// turn of app: 120 files, 3 left out, 45 ms (1a2b3c4)`. The copy of files in the home
/// directory is taken before a call, not before the turn, so a turn can have more than
/// one: `home copy before a call: 1 file, 10 ms (06fefe4)` (D34).
pub(crate) fn snapshot_line(
    root: &str,
    phase: SnapshotPhase,
    commit: &str,
    files_in: u32,
    skipped: u32,
    ms: u64,
) -> String {
    let short: String = one_line(commit).chars().take(7).collect();
    let counted = files(usize::try_from(files_in).unwrap_or(usize::MAX));
    let mut line = match phase {
        SnapshotPhase::Pre if root == HOME_ROOT => format!("home copy before a call: {counted}"),
        SnapshotPhase::Pre => format!("snapshot before the turn of {}: {counted}", one_line(root)),
        _ => format!("snapshot after the turn of {}: {counted}", one_line(root)),
    };
    if skipped > 0 {
        let _ = write!(line, ", {skipped} left out");
    }
    let _ = write!(line, ", {ms} ms ({short})");
    line
}

/// The label of the row of the files that a list leaves out.
const NOT_LISTED: &str = "not listed";

/// `efr diff --stat`: the table of the groups when a file is not code
/// ([`group_table`]), then one line per file (its kind, its path and its counts, or
/// `(binary)`), the files left out, then the totals. The paths start in one column.
pub(crate) fn stat(changes: &FileChanges, groups: &DiffGroups, options: &RenderOptions) -> String {
    let method = options.width_method();
    let glyphs = options.glyphs();
    let paths: Vec<String> = changes.files.iter().map(|file| path(file, glyphs)).collect();
    let widest = paths.iter().map(|path| text_width(path, method)).max().unwrap_or(0);
    let mut out = group_table(changes, groups, options);
    if !out.is_empty() {
        out.push('\n');
    }
    for (file, path) in changes.files.iter().zip(&paths) {
        let word = word(file.kind);
        out.push_str(&paint(word, Tone::Dim, options));
        out.push_str(&pad(word, WORD_COLUMN, method));
        out.push_str(path);
        let counts = if file.binary {
            vec![("(binary)".to_owned(), Tone::Dim)]
        } else {
            counts(file.added, file.removed)
        };
        if !counts.is_empty() {
            out.push_str(&pad(path, widest, method));
            out.push_str("  ");
            for (text, tone) in &counts {
                out.push_str(&paint(text, *tone, options));
            }
        }
        out.push('\n');
    }
    if changes.more > 0 {
        let unit = if changes.more == 1 { "file" } else { "files" };
        let count = grouped(usize::try_from(changes.more).unwrap_or(usize::MAX));
        let more = format!("{} {count} more {unit}", glyphs.more);
        let _ = writeln!(out, "{}", paint(&more, Tone::Dim, options));
    }
    let count = file_count(changes);
    if count > 0 {
        let pieces = total_pieces(&files_changed(count), changes.added, changes.removed);
        for (text, tone) in &pieces {
            out.push_str(&paint(text, *tone, options));
        }
        out.push('\n');
    }
    out
}

/// The column where the paths of `efr diff --stat` start: after the longest word of a
/// kind (`changed`, `deleted`, `renamed`) and two spaces (TM-Commands 5).
const WORD_COLUMN: usize = 9;

/// The table of the groups at the top of `efr diff --stat`: one row per group with
/// changed lines, the largest first, then the files that the list leaves out and the
/// total. A muted label, then `+N` in the `success` role and `-N` in the `error` role,
/// each column aligned; a count of 0 is left out. A row without changed lines, such as
/// a group of binary files, is left out, but the total always shows. Empty when every
/// group with changed lines is code, as the line of the turn names no group then.
pub(crate) fn group_table(
    changes: &FileChanges,
    groups: &DiffGroups,
    options: &RenderOptions,
) -> String {
    let all = groups::breakdown(&changes.files, groups);
    let mut rows: Vec<GroupCount> = all.iter().filter(|row| row.lines() > 0).cloned().collect();
    if groups::only_code(&rows) {
        return String::new();
    }
    if changes.more > 0 {
        let added = all.iter().fold(changes.added, |left, row| left.saturating_sub(row.added));
        let removed =
            all.iter().fold(changes.removed, |left, row| left.saturating_sub(row.removed));
        let files = usize::try_from(changes.more).unwrap_or(usize::MAX);
        let more = GroupCount { name: NOT_LISTED.to_owned(), files, added, removed };
        if more.lines() > 0 {
            rows.push(more);
        }
    }
    rows.push(GroupCount {
        name: "total".to_owned(),
        files: file_count(changes),
        added: changes.added,
        removed: changes.removed,
    });
    let method = options.width_method();
    let cells: Vec<(String, String, String)> = rows
        .iter()
        .map(|row| {
            let added = if row.added > 0 { format!("+{}", row.added) } else { String::new() };
            let removed =
                if row.removed > 0 { format!("{MINUS}{}", row.removed) } else { String::new() };
            (one_line(&row.name), added, removed)
        })
        .collect();
    let widest = |column: fn(&(String, String, String)) -> &String| {
        cells.iter().map(|cell| text_width(column(cell), method)).max().unwrap_or(0)
    };
    let label_width = widest(|cell| &cell.0);
    let added_width = widest(|cell| &cell.1);
    let removed_width = widest(|cell| &cell.2);
    let mut out = String::new();
    for (label, added, removed) in &cells {
        out.push_str(&paint(label, Tone::Dim, options));
        if !added.is_empty() || !removed.is_empty() {
            out.push_str(&pad(label, label_width, method));
            out.push_str("  ");
            out.push_str(&" ".repeat(added_width.saturating_sub(text_width(added, method))));
            out.push_str(&paint(added, Tone::Success, options));
        }
        if !removed.is_empty() {
            out.push_str("  ");
            out.push_str(&" ".repeat(removed_width.saturating_sub(text_width(removed, method))));
            out.push_str(&paint(removed, Tone::Failure, options));
        }
        out.push('\n');
    }
    out
}

/// The lines of a file header of a diff, which the call above it names already.
const HEADER_LINES: &[&str] = &[
    "diff --git ",
    "index ",
    "--- ",
    "+++ ",
    "new file mode",
    "deleted file mode",
    "old mode",
    "new mode",
    "similarity index",
    "rename from",
    "rename to",
];

/// A diff, split for the rows under a call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct DiffParts<'a> {
    /// The file headers before the first hunk: they repeat what the call names, but
    /// they give the file's syntax colours.
    pub(crate) head: Vec<&'a str>,
    /// The lines from the first hunk on.
    pub(crate) body: Vec<&'a str>,
    /// The lines that the daemon left out, from its last line `... N more lines`.
    pub(crate) cut: usize,
}

/// `diff` split into its file headers, its lines and the lines that the daemon cut.
/// Headers count only when every line before the first hunk is one.
pub(crate) fn diff_parts(diff: &str) -> DiffParts<'_> {
    parts_of(diff.lines().collect())
}

/// The `lines` of one file's diff split into its file headers, its lines and the lines
/// that the daemon cut, as [`diff_parts`] splits a diff.
pub(crate) fn parts_of(mut lines: Vec<&str>) -> DiffParts<'_> {
    let mut cut = 0;
    if let Some(last) = lines.iter().rposition(|line| !line.is_empty())
        && let Some(count) = cut_lines(lines[last])
    {
        lines.truncate(last);
        cut = count;
    }
    let head = match lines.iter().position(|line| line.starts_with("@@")) {
        Some(at) if lines[..at].iter().all(|line| is_header(line)) => at,
        _ => 0,
    };
    let body = lines.split_off(head);
    DiffParts { head: lines, body, cut }
}

/// True for a line of a file header of a diff, such as `--- a/src/a.rs`.
pub(crate) fn is_header(line: &str) -> bool {
    HEADER_LINES.iter().any(|start| line.starts_with(start))
}

/// `diff` without the daemon's last line `... 12 more lines` of a diff that it cut, and
/// that count; the whole diff and 0 without that line.
pub(crate) fn split_cut(diff: &str) -> (&str, usize) {
    let text = diff.trim_end_matches('\n');
    let (before, last) = match text.rfind('\n') {
        Some(at) => (&text[..=at], &text[at + 1..]),
        None => ("", text),
    };
    match cut_lines(last) {
        Some(count) => (before, count),
        None => (diff, 0),
    }
}

/// The count of the daemon's last line of a diff that it cut, `... 12 more lines`.
fn cut_lines(line: &str) -> Option<usize> {
    let rest = line.trim().strip_prefix("... ")?;
    let (count, unit) = rest.split_once(' ')?;
    if matches!(unit, "more lines" | "more line") { count.parse().ok() } else { None }
}

/// `… 12 more lines`, the row after the lines of a diff that are shown.
pub(crate) fn more_lines(count: usize, glyphs: &Glyphs) -> String {
    let unit = if count == 1 { "line" } else { "lines" };
    format!("{} {count} more {unit}", glyphs.more)
}

/// The spaces that bring `text` to `width` columns.
fn pad(text: &str, width: usize, method: WidthMethod) -> String {
    " ".repeat(width.saturating_sub(text_width(text, method)))
}

#[cfg(test)]
mod tests;
