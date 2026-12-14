//! The delete guard (DF4; efr's r017 plan, 3.3): the deletes of a line, a delete, a
//! move away, a recursive change of modes or owners, or an `rsync --delete`, of a tree
//! that only the user may risk. `auto` reads [`critical_deletes`]; full mode refuses
//! only [`hard_refusals`].
//!
//! The guard reads the line through the lenient split (`scan.rs`) and looks through
//! the wrappers of `placed.rs` (`sudo`, `env`, `nice`, `xargs`, `timeout`,
//! `setsid`, `nohup` and the rest), into the text of each substitution, into each
//! branch that may never run (`false && rm -rf ~`), and one level into the literal
//! string of `sh -c`, `bash -c`, `zsh -c` and `eval`. It reads only the line: a
//! delete inside a script or a program is not seen.
//!
//! A target is critical when it is `/`, the home directory or a dir above it, a system
//! dir outside home ([`is_system_dir`]), the turn's project root or a registered
//! project root, or a dir that holds what [`Envelope::holds`] counts. A target that efr
//! cannot read is critical too: a word with an expansion (but `$HOME` and `${HOME}` at
//! its start, which read as `~`, and `$PWD`, `${PWD}` and `$(pwd)` at its start, which
//! read as `.`), a pattern of a tree form whose literal dir is critical or unreadable,
//! and a relative word where the dir of the line is not known.
//!
//! Three reads give a path that the line does not show, from the dir where the command
//! runs ([`CriticalDelete::resolved`]): a pattern with no literal dir in a tree form
//! (`rm -rf *`), `$PWD`, and the root of a `find` whose names go to `xargs`. Each delete
//! also says whether it removes the whole tree ([`CriticalDelete::whole`]): not for a
//! change of modes or owners, a pattern of a plain `rm`, or a `find` that a name test
//! narrows ([`find_narrows`]). The fourth read, the empty reading, is for full mode
//! alone ([`hard_refusals`]).

use std::borrow::Cow;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::ptr;

use super::ExitInput;
use super::envelope::{Envelope, resolve};
use super::placed::{placed_commands, wrapper_options};
use super::scan::{self, CdTarget, OPAQUE, Segment, is_assignment};
use crate::command::{base_name, git};
use crate::path_class::normalize;
use crate::tables::is_system_dir;
use crate::{CriticalDelete, CriticalTarget, CriticalWhy, Locations};

/// The deletes of the line of `input` that the delete guard finds, in the order of the
/// line, each target of a simple command once. Pure: it reads the line, the locations
/// and the turn's roots, never the disk.
pub fn critical_deletes(input: &ExitInput<'_>) -> Vec<CriticalDelete> {
    guard(input, false)
}

/// The deletes of the line of `input` that full mode refuses
/// ([`CriticalDelete::is_hard_refusal`]): [`critical_deletes`] with the empty reading
/// too (efr's r017 plan, 3.3, read 4). A word with an expansion that efr cannot read is
/// read a second time with each expansion as the empty string, and a `cd` that efr
/// cannot read goes to `~`, as `cd` with an empty word does (the dir before it counts
/// too, as for each `cd`). No value is read.
pub fn hard_refusals(input: &ExitInput<'_>) -> Vec<CriticalDelete> {
    let mut found = guard(input, true);
    found.retain(CriticalDelete::is_hard_refusal);
    // NOTE: a second read only for a line that is refused: a refusal that the plain
    // read does not find comes from the empty reading ([`CriticalDelete::empty`]). The
    // plain read names nothing, and a delete that it finds needs no empty name.
    if !found.is_empty() {
        let plain: HashSet<CriticalDelete> = guard(input, false).into_iter().collect();
        for delete in &mut found {
            let names = std::mem::take(&mut delete.if_empty);
            delete.empty = !plain.contains(delete);
            if delete.empty {
                delete.if_empty = names;
            }
        }
    }
    found
}

/// Runs the guard on the line of `input`, with the empty reading when `empty` is true.
fn guard(input: &ExitInput<'_>, empty: bool) -> Vec<CriticalDelete> {
    let locations = input.locations;
    let in_home_form =
        |path: &Path| normalize(path).map(|path| locations.rehome(&path).into_owned());
    let mut guard = Guard {
        locations,
        envelope: Envelope::new(locations, input.project_root, input.scratch),
        project_root: input.project_root.and_then(in_home_form),
        empty,
        word_names: Vec::new(),
        dir_names: DirNames::new(),
        found: Vec::new(),
        seen: HashMap::new(),
    };
    let start = input.command_dir.and_then(in_home_form);
    // NOTE: the start is no dir of a `cd`, so it has no names, also when a `cd` of the
    // line goes there too.
    if let Some(start) = start.as_ref().filter(|_| empty) {
        guard.dir_names.insert(start.clone(), Vec::new());
    }
    guard.line(input.line, &[start], 0);
    guard.found
}

/// How deep the guard reads the literal string of `sh -c` or `eval`: the line itself
/// is depth 0, and its strings are read once more.
const NESTED: u8 = 1;

/// The shells whose `-c` string the guard reads as a line.
const SHELLS: &[&str] = &["sh", "bash", "zsh", "dash", "ksh"];

/// The programs that change the modes or the owners of a tree
/// ([`recursive_operands`]).
const MODE_CHANGERS: &[&str] = &["chmod", "chown", "chgrp", "setfacl"];

/// The programs that delete what `find -exec` gives them.
const FIND_DELETERS: &[&str] = &["rm", "shred", "srm", "wipe"];

/// The characters that make a word a pattern of the shell.
const PATTERN: &[char] = &['*', '?', '['];

/// At most this many words come from the brace expansion of one word; a word with more
/// counts as a pattern.
const MAX_BRACE_WORDS: usize = 64;

/// A word with more brace groups than this counts as a pattern, so the expansion stays
/// shallow.
const MAX_BRACE_GROUPS: usize = 8;

/// One word of a simple command: as the split reads it, and as the line wrote it.
#[derive(Debug, Clone, Copy)]
struct Word<'a> {
    text: &'a str,
    raw: &'a str,
}

/// How one found target counts: see [`CriticalDelete::whole`] and
/// [`CriticalDelete::resolved`].
#[derive(Debug, Clone, Copy)]
struct Marks {
    whole: bool,
    resolved: bool,
}

/// How a target's place decides whether it is critical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reach {
    /// A tree form: the target and all it holds go.
    Tree,
    /// A tree form whose target may be the turn's project root, which the project
    /// snapshot covers: `git clean` (DF4, the narrower forms).
    TreeButProject,
    /// The pattern of a plain `rm`: only the files that the pattern names go, so only a
    /// pattern in `/`, `~`, a dir above `~` or a system dir is critical.
    Files,
}

struct Guard<'a> {
    locations: &'a Locations,
    envelope: Envelope<'a>,
    /// The turn's project root, in normal form under the home directory.
    project_root: Option<PathBuf>,
    /// True for the empty reading of [`hard_refusals`].
    empty: bool,
    /// The names of the expansions of the target word that the empty reading reads as
    /// empty right now ([`Self::target`]); empty at any other time.
    word_names: Vec<String>,
    /// The names of the dirs of the walk of the empty reading ([`note_names`]).
    dir_names: DirNames,
    found: Vec<CriticalDelete>,
    /// The deletes of `found` with no names, each with its place in `found`, to add
    /// each once without a scan of the list: a pattern of the dir itself after many
    /// `cd`s gives a target for each dir. A delete that two words give gets the names
    /// of both.
    seen: HashMap<CriticalDelete, usize>,
}

impl Guard<'_> {
    /// Reads `line`, which starts in one of `starts` (`None`: a dir that efr does not
    /// know), at `depth`.
    fn line(&mut self, line: &str, starts: &[Option<PathBuf>], depth: u8) {
        let segments = scan::scan(line);
        // NOTE: the segments of a line see longer and longer lists of the same `cd`s,
        // so the dirs grow by the new `cd`s alone, and the dirs of a segment are the
        // first ones of the walk. A line of 2,000 `cd`s read each list again for each
        // segment and took 41 s in full mode.
        let mut walk = DirWalk::new(starts);
        let mut known: Vec<Option<usize>> = Vec::with_capacity(segments.len());
        for (at, segment) in segments.iter().enumerate() {
            let count = segment
                .cds
                .as_deref()
                .map(|cds| walk.after(cds, self.locations, self.empty, &mut self.dir_names));
            known.push(count);
            let dirs = walk.first(count);
            let part = shown(&segment.raw.join(" ")).into_owned();
            if segment.too_deep {
                // NOTE: a delete may lie in the substitution that the split did not read.
                self.unreadable(&part, part.clone());
                continue;
            }
            let producer = at.checked_sub(1).and_then(|before| {
                Some(Producer { segment: segments.get(before)?, dirs: walk.first(known[before]) })
            });
            let commands = placed_commands(&segment.words);
            let mut moved: Option<Vec<Option<PathBuf>>> = None;
            for (index, (command, _)) in commands.iter().enumerate() {
                let words = with_raw(segment, command);
                let via_xargs =
                    commands[..index].iter().any(|(outer, _)| program(outer) == "xargs");
                // NOTE: `env -C ~ rm -rf .` runs `rm` in `~`, as `cd ~ && rm -rf .`.
                if let Some((outer, _)) = index.checked_sub(1).and_then(|at| commands.get(at))
                    && let Some(cd) = wrapper_dir(segment, outer)
                {
                    let from = moved.as_deref().unwrap_or(dirs);
                    let names = &mut self.dir_names;
                    moved = Some(wrapper_dirs(&cd, from, self.locations, self.empty, names));
                }
                let dirs = moved.as_deref().unwrap_or(dirs);
                let cx = Command { words: &words, dirs, part: &part, depth, whole: true };
                self.command(&cx, segment, via_xargs.then_some(producer));
            }
        }
    }

    /// Reads one simple command. `xargs` is `Some` when `xargs` runs it, with the
    /// command before it in the line, which may give `xargs` its input.
    fn command(
        &mut self,
        cx: &Command<'_>,
        segment: &Segment,
        xargs: Option<Option<Producer<'_>>>,
    ) {
        let Some((first, args)) = cx.words.split_first() else { return };
        let program = base_name(first.text);
        // NOTE: a change of modes or owners removes nothing.
        let changes_modes = MODE_CHANGERS.contains(&program);
        let cx = &Command { whole: cx.whole && !changes_modes, ..*cx };
        let tree_form = match program {
            "rm" => {
                let (recursive, operands) = rm_operands(args);
                let reach = if recursive { Reach::Tree } else { Reach::Files };
                for word in operands {
                    if recursive || is_pattern(word.text) {
                        self.target(cx, word, reach);
                    }
                }
                recursive
            }
            "find" => {
                if let Some(roots) = find_roots(args) {
                    let cx = Command { whole: !find_narrows(args, self.locations.home()), ..*cx };
                    for word in roots {
                        self.target(&cx, word, Reach::Tree);
                    }
                }
                false
            }
            "mv" => {
                for word in mv_sources(args) {
                    self.target(cx, word, Reach::Tree);
                }
                true
            }
            "rsync" => {
                if let Some(word) = rsync_deletes(args) {
                    self.target(cx, word, Reach::Tree);
                }
                false
            }
            _ if changes_modes => match recursive_operands(program, args) {
                Some(operands) => {
                    for word in operands {
                        self.target(cx, word, Reach::Tree);
                    }
                    true
                }
                None => false,
            },
            "shred" | "srm" | "wipe" => match wiped(program, args) {
                Some(operands) => {
                    for word in operands {
                        self.target(cx, word, Reach::Tree);
                    }
                    true
                }
                None => false,
            },
            "git" => {
                self.git_clean(cx, segment, args);
                false
            }
            _ if cx.depth < NESTED => {
                if let Some(line) = nested(program, args) {
                    self.line(&line, cx.dirs, cx.depth + 1);
                }
                false
            }
            _ => false,
        };
        match xargs {
            Some(producer) if tree_form => self.xargs_input(cx, producer, false),
            // NOTE: `find ~ -type f | xargs rm` deletes each file of the tree too.
            Some(producer) if FIND_DELETERS.contains(&program) => {
                self.xargs_input(cx, producer, true);
            }
            _ => {}
        }
    }

    /// Reads what `xargs` gives the delete form of `cx` from `producer`, the command
    /// before it in the line. A `find` whose roots efr reads prints what lies below
    /// them: a root that is `/`, the home directory or a dir above it is the target,
    /// with the `whole` of that `find`, and a plain root is no target. For a tree form,
    /// any other input and any other critical root is a target that efr cannot read.
    /// For a form that deletes only files (`plain`), only such a `find` counts, so
    /// `auto` gets no new refusal for the input of a plain `rm`.
    fn xargs_input(&mut self, cx: &Command<'_>, producer: Option<Producer<'_>>, plain: bool) {
        let find = producer.and_then(|producer| {
            let (command, _) = placed_commands(&producer.segment.words).into_iter().next()?;
            (program(command) == "find").then(|| (producer, with_raw(producer.segment, command)))
        });
        let Some((producer, words)) = find else {
            if !plain {
                self.unreadable(cx.part, cx.part.to_owned());
            }
            return;
        };
        let args = words.get(1..).unwrap_or_default();
        let marks =
            Marks { whole: cx.whole && !find_narrows(args, self.locations.home()), resolved: true };
        let mut unread = false;
        for word in find_roots_of(args) {
            let (text, _) = known_read(word);
            if text.contains(OPAQUE) || is_pattern(&text) {
                unread = true;
                continue;
            }
            for dir in producer.dirs {
                let found = resolve(&text, dir.as_deref(), self.locations)
                    .map(|path| (self.why(&path, Reach::Tree), path));
                match found {
                    Some((None, _)) => {}
                    Some((
                        Some(
                            why @ (CriticalWhy::Root | CriticalWhy::Home | CriticalWhy::AboveHome),
                        ),
                        path,
                    )) => {
                        let target = CriticalTarget::Path { path, why };
                        self.push(cx.part, target, marks, Vec::new());
                    }
                    Some((Some(_), _)) | None => unread = true,
                }
            }
        }
        if unread && !plain {
            self.unreadable(cx.part, cx.part.to_owned());
        }
    }

    /// `git clean` with `-f` and `-d`: the work tree of its dir, or its pathspecs.
    fn git_clean(&mut self, cx: &Command<'_>, segment: &Segment, args: &[Word<'_>]) {
        let Some(clean) = git_clean_args(args) else { return };
        if let Some(steer) = segment.words.iter().zip(&segment.raw).find(|(word, _)| {
            is_assignment(word)
                && (word.starts_with("GIT_DIR=") || word.starts_with("GIT_WORK_TREE="))
        }) {
            self.unreadable(cx.part, shown(steer.1).into_owned());
            return;
        }
        let mut dirs: Vec<Option<PathBuf>> = cx.dirs.to_vec();
        for word in clean.dirs {
            let (text, _) = known_read(word);
            dirs = dirs.iter().map(|dir| resolve(&text, dir.as_deref(), self.locations)).collect();
            if dirs.iter().any(Option::is_none) {
                self.unreadable(cx.part, shown(word.raw).into_owned());
                return;
            }
        }
        if clean.pathspecs.is_empty() {
            let marks = Marks { whole: cx.whole, resolved: false };
            for dir in &dirs {
                match dir {
                    Some(path) => {
                        self.path(cx.part, path, Reach::TreeButProject, marks, Some(path));
                    }
                    None => self.unreadable(cx.part, cx.part.to_owned()),
                }
            }
            return;
        }
        let inner = Command { dirs: &dirs, ..*cx };
        for word in clean.pathspecs {
            self.target(&inner, word, Reach::TreeButProject);
        }
    }

    /// Reads the target `word` of a delete form.
    fn target(&mut self, cx: &Command<'_>, word: Word<'_>, reach: Reach) {
        // NOTE: `{}` is the place of `find -exec`, whose roots the `find` form reads.
        if word.text.is_empty() || word.text == "{}" {
            return;
        }
        let unreadable = shown(word.raw).into_owned();
        let (text, resolved) = known_read(word);
        let marks = Marks { whole: cx.whole, resolved };
        if self.empty && text.contains(OPAQUE) {
            let empty = text.replace(OPAQUE, "");
            // NOTE: an empty word deletes nothing (`rm -rf "$X"`).
            if !empty.is_empty() {
                self.word_names = empty_names(word, &text);
                self.text(cx, &empty, &unreadable, reach, marks);
                self.word_names.clear();
            }
        }
        self.text(cx, &text, &unreadable, reach, marks);
    }

    /// Reads `text`, the target of a delete form as efr reads its word, whose word is
    /// `unreadable` when efr cannot read it.
    fn text(&mut self, cx: &Command<'_>, text: &str, unreadable: &str, reach: Reach, marks: Marks) {
        let Some(texts) = braces(text) else {
            return self.pattern(cx, text, unreadable, reach, marks);
        };
        for text in texts {
            if text.contains(OPAQUE) {
                self.unreadable(cx.part, unreadable.to_owned());
            } else if is_pattern(&text) {
                self.pattern(cx, &text, unreadable, reach, marks);
            } else {
                for dir in cx.dirs {
                    let from = dir.as_deref().filter(|_| is_relative(&text));
                    match resolve(&operand(&text), dir.as_deref(), self.locations) {
                        Some(path) => self.path(cx.part, &path, reach, marks, from),
                        None => self.unreadable(cx.part, unreadable.to_owned()),
                    }
                }
            }
        }
    }

    /// Reads a pattern `text`, whose word is `unreadable` when efr cannot read it. A
    /// pattern with no literal dir of a tree form, such as `rm -rf *`, deletes in the
    /// dir where the command runs: each dir that efr knows is its target, and only an
    /// unknown dir makes it a target that efr cannot read.
    fn pattern(
        &mut self,
        cx: &Command<'_>,
        text: &str,
        unreadable: &str,
        reach: Reach,
        marks: Marks,
    ) {
        let prefix = literal_prefix(text);
        if prefix.contains(OPAQUE) {
            return self.unreadable(cx.part, unreadable.to_owned());
        }
        let here = Path::new(&prefix).components().all(|part| part == std::path::Component::CurDir);
        let marks = Marks { resolved: marks.resolved || (here && reach != Reach::Files), ..marks };
        for dir in cx.dirs {
            let from = dir.as_deref().filter(|_| here || is_relative(&prefix));
            let path = if here {
                dir.clone()
            } else {
                resolve(&operand(&prefix), dir.as_deref(), self.locations)
            };
            match path {
                Some(path) => self.path(cx.part, &path, reach, marks, from),
                None => self.unreadable(cx.part, unreadable.to_owned()),
            }
        }
    }

    /// Adds `path`, a target in normal form under the home directory, when a delete
    /// of `reach` there is critical. A pattern of a plain `rm` never removes the whole
    /// tree. `from` is the dir of the walk that a relative target starts from, whose
    /// names join the names of the word in the empty reading.
    fn path(&mut self, part: &str, path: &Path, reach: Reach, marks: Marks, from: Option<&Path>) {
        if let Some(why) = self.why(path, reach) {
            let marks = Marks { whole: marks.whole && reach != Reach::Files, ..marks };
            let group = self.group(from);
            self.push(part, CriticalTarget::Path { path: path.to_path_buf(), why }, marks, group);
        }
    }

    /// The names of the dir `from` of the walk, then the names of the word that the
    /// empty reading reads now, each once, in the order of the line
    /// ([`CriticalDelete::if_empty`]).
    fn group(&self, from: Option<&Path>) -> Vec<String> {
        let dir = from.filter(|_| self.empty).and_then(|from| self.dir_names.get(from));
        let mut group: Vec<String> = dir.cloned().unwrap_or_default();
        for name in &self.word_names {
            if !group.contains(name) {
                group.push(name.clone());
            }
        }
        group
    }

    /// Why a delete of `reach` at `path` is critical, or `None`.
    fn why(&self, path: &Path, reach: Reach) -> Option<CriticalWhy> {
        let locations = self.locations;
        let home = locations.home();
        let place = if path == Path::new("/") {
            Some(CriticalWhy::Root)
        } else if path == home {
            Some(CriticalWhy::Home)
        } else if locations.is_at_or_above_home(path) {
            Some(CriticalWhy::AboveHome)
        } else if !path.starts_with(home) && is_system_dir(path) {
            Some(CriticalWhy::SystemDir)
        } else {
            None
        };
        if place.is_some() || reach == Reach::Files {
            return place;
        }
        let turn_root = self.project_root.as_deref() == Some(path);
        if turn_root && reach == Reach::TreeButProject {
            return None;
        }
        if turn_root || locations.is_project_root(path) {
            return Some(CriticalWhy::ProjectRoot);
        }
        self.envelope.holds(path)
    }

    /// Adds a delete of `target` by `part`, once, with `group`, the names whose empty
    /// value makes this word delete it ([`CriticalDelete::if_empty`]), when it has some.
    fn push(&mut self, part: &str, target: CriticalTarget, marks: Marks, group: Vec<String>) {
        let Marks { whole, resolved } = marks;
        let delete = CriticalDelete {
            part: part.to_owned(),
            target,
            whole,
            resolved,
            empty: false,
            if_empty: Vec::new(),
        };
        let at = match self.seen.entry(delete) {
            Entry::Occupied(entry) => *entry.get(),
            Entry::Vacant(entry) => {
                self.found.push(entry.key().clone());
                *entry.insert(self.found.len() - 1)
            }
        };
        let groups = &mut self.found[at].if_empty;
        if !group.is_empty() && !groups.contains(&group) {
            groups.push(group);
        }
    }

    /// Adds the target `word` that efr cannot read, on the strict side: the whole tree.
    fn unreadable(&mut self, part: &str, word: String) {
        let marks = Marks { whole: true, resolved: false };
        self.push(part, CriticalTarget::Unreadable { word }, marks, Vec::new());
    }
}

/// One simple command that the guard reads, with where it may run.
#[derive(Clone, Copy)]
struct Command<'c> {
    words: &'c [Word<'c>],
    /// The dirs where it may run; `None` for one that efr does not know.
    dirs: &'c [Option<PathBuf>],
    /// The simple command of the line that holds it, for [`CriticalDelete::part`].
    part: &'c str,
    depth: u8,
    /// False for a form that does not remove the whole tree ([`CriticalDelete::whole`]).
    whole: bool,
}

/// The segment before a command that `xargs` runs, which may give `xargs` its input.
#[derive(Clone, Copy)]
struct Producer<'p> {
    segment: &'p Segment,
    /// The dirs where it may run, as in [`Command::dirs`].
    dirs: &'p [Option<PathBuf>],
}

/// The program of `command`, its base name.
fn program(command: &[String]) -> &str {
    command.first().map_or("", |first| base_name(first))
}

/// The words of `command`, a slice of `segment`'s words, each with its raw form.
fn with_raw<'s>(segment: &'s Segment, command: &'s [String]) -> Vec<Word<'s>> {
    let offset = command
        .first()
        .and_then(|first| segment.words.iter().position(|word| ptr::eq(word, first)))
        .unwrap_or(0);
    command
        .iter()
        .enumerate()
        .map(|(at, text)| Word {
            text,
            raw: segment.raw.get(offset + at).map_or(text.as_str(), String::as_str),
        })
        .collect()
}

/// The options of a wrapper that run its command in another dir: `env -C ~ rm -rf .`.
const CHDIR_OPTIONS: &[(&str, &[&str])] =
    &[("env", &["-C", "--chdir"]), ("sudo", &["-D", "--chdir"]), ("run0", &["-D", "--chdir"])];

/// The dir that the wrapper `command`, a command of `segment`, gives the command that it
/// runs, as the target of a `cd`: the value of `-C dir`, `--chdir dir` or
/// `--chdir=dir`, the last one when there are more. The options of the wrapper come from
/// the walk of `placed.rs` ([`wrapper_options`]), so the value of another option is
/// never read as one (`sudo -u root -D / ...`). `None` for another program and with no
/// such option.
fn wrapper_dir(segment: &Segment, command: &[String]) -> Option<CdTarget> {
    let program = program(command);
    let (_, chdir) = CHDIR_OPTIONS.iter().find(|(name, _)| *name == program)?;
    let options = wrapper_options(program, command.get(1..)?)?;
    let words = with_raw(segment, command);
    let rest = words.get(1..)?;
    let mut found = None;
    for (at, value) in options {
        let word = rest[at];
        if chdir.contains(&word.text) {
            let value = rest.get(value?)?;
            found = Some(CdTarget { word: value.text.to_owned(), raw: value.raw.to_owned() });
        } else if let Some(value) = word.text.strip_prefix("--chdir=") {
            let raw = word.raw.strip_prefix("--chdir=").unwrap_or(value);
            found = Some(CdTarget { word: value.to_owned(), raw: raw.to_owned() });
        }
    }
    found
}

/// The step of [`DirWalk`] after one `cd`: the dir where `cd` goes from `dir`, or `None`.
/// With the `empty` reading, a `cd` that efr cannot read goes to `~`, as `cd $X` does
/// when `X` is empty.
fn after_cd(
    cd: &CdTarget,
    dir: Option<&Path>,
    locations: &Locations,
    empty: bool,
) -> Option<PathBuf> {
    let (text, _) = known_read(Word { text: &cd.word, raw: &cd.raw });
    if !text.contains(OPAQUE) {
        resolve(&operand(&text), dir, locations)
    } else if empty {
        Some(locations.home().to_path_buf())
    } else {
        None
    }
}

/// The names of the dirs of the walk of the empty reading, from the first `cd` that
/// reaches each dir ([`note_names`]); the start of the line has none.
type DirNames = HashMap<PathBuf, Vec<String>>;

/// Notes in `names` the names of `to`, the dir where a `cd` to `cd` goes from `from` in
/// the empty reading: the names of a word that efr cannot read, which goes to `~`; for
/// a relative word the names of `from`; none for an absolute word. So `cd $BUILD && rm
/// -rf *` deletes `~` if `$BUILD` is empty, and a target below a dir of the walk takes
/// its names into its group (efr's r017 slice 2 plan, D23). A readable word notes a dir
/// once, as the walk adds each dir once; a word that efr cannot read notes `~` again,
/// because the last such `cd` decides where the line is: `cd $A && cd $B && rm -rf *`
/// deletes `~` if `$B` is empty, whatever `$A` holds. A dir with no names, such as the
/// start of the line, keeps none: the line can be there whatever the names hold.
fn note_names(names: &mut DirNames, cd: &CdTarget, from: Option<&Path>, to: Option<&Path>) {
    let Some(to) = to else { return };
    let word = Word { text: &cd.word, raw: &cd.raw };
    let (text, _) = known_read(word);
    let opaque = text.contains(OPAQUE);
    if names.get(to).is_some_and(|group| !opaque || group.is_empty()) {
        return;
    }
    let group = if opaque {
        empty_names(word, &text)
    } else if is_relative(&text) {
        from.and_then(|from| names.get(from)).cloned().unwrap_or_default()
    } else {
        Vec::new()
    };
    names.insert(to.to_path_buf(), group);
}

/// True when `text`, a path word as efr reads it, starts from the dir of the command.
fn is_relative(text: &str) -> bool {
    !text.starts_with(['/', '~'])
}

/// The dirs where the command of a wrapper with the dir `cd` runs, from the dirs `from`
/// of its segment, each once and in their order. With the `empty` reading it notes the
/// names of each dir in `names`.
fn wrapper_dirs(
    cd: &CdTarget,
    from: &[Option<PathBuf>],
    locations: &Locations,
    empty: bool,
    names: &mut DirNames,
) -> Vec<Option<PathBuf>> {
    // NOTE: a dir that efr reads with no start (absolute, `~`, or the empty reading)
    // is the same from each dir. The segments of a line see longer and longer lists of
    // the same `cd`s, so a map of each list made a line of `cd`s and `env -C`s
    // quadratic.
    let anchored = after_cd(cd, None, locations, empty);
    if anchored.is_some() && !from.is_empty() {
        if empty {
            note_names(names, cd, None, anchored.as_deref());
        }
        return vec![anchored];
    }
    let mut seen = HashSet::new();
    from.iter()
        .map(|dir| {
            let to = after_cd(cd, dir.as_deref(), locations, empty);
            if empty {
                note_names(names, cd, dir.as_deref(), to.as_deref());
            }
            to
        })
        .filter(|dir| seen.insert(dir.clone()))
        .collect()
}

/// The dirs where the segments of one line may run, in their order, for a line that
/// starts in one of its starts: each start, and the dir after each step of the `cd`s
/// before the segment, because a `cd` can fail, run in a subshell or in a branch that
/// does not run. `None` stands for a dir that efr does not know, and is the only dir
/// when a `cd` goes where efr cannot read. With the `empty` reading such a `cd` goes to
/// `~`.
///
/// Each segment sees the `cd`s of the one before it and more, so the walk reads each
/// `cd` once, and the dirs of a segment are the first ones of the walk ([`Self::first`]).
struct DirWalk {
    /// The dir of each start after the `cd`s read so far.
    dirs: Vec<Option<PathBuf>>,
    /// How many `cd`s it read.
    read: usize,
    /// The dirs so far, each once, in the order that the walk found them.
    found: Vec<Option<PathBuf>>,
    /// The dirs of `found`, to add each once without a scan of the list.
    seen: HashSet<Option<PathBuf>>,
}

impl DirWalk {
    fn new(starts: &[Option<PathBuf>]) -> Self {
        let mut seen = HashSet::new();
        let found = starts.iter().filter(|start| seen.insert((*start).clone())).cloned().collect();
        DirWalk { dirs: starts.to_vec(), read: 0, found, seen }
    }

    /// Reads the `cd`s `cds` of a segment, which start with the `cd`s that the walk
    /// read, and returns how many dirs of the walk the segment may run in. With the
    /// `empty` reading it notes the names of each dir in `names`.
    fn after(
        &mut self,
        cds: &[CdTarget],
        locations: &Locations,
        empty: bool,
        names: &mut DirNames,
    ) -> usize {
        debug_assert!(self.read <= cds.len(), "a later segment sees fewer cds");
        for cd in &cds[self.read..] {
            for dir in &mut self.dirs {
                let to = after_cd(cd, dir.as_deref(), locations, empty);
                if empty {
                    note_names(names, cd, dir.as_deref(), to.as_deref());
                }
                *dir = to;
                if self.seen.insert(dir.clone()) {
                    self.found.push(dir.clone());
                }
            }
        }
        self.read = cds.len();
        self.found.len()
    }

    /// The first `count` dirs of the walk, from [`Self::after`]; with no count, for a
    /// segment whose `cd`s efr cannot read, only a dir that efr does not know.
    fn first(&self, count: Option<usize>) -> &[Option<PathBuf>] {
        const UNKNOWN: &[Option<PathBuf>] = &[None];
        match count {
            Some(count) => &self.found[..count],
            None => UNKNOWN,
        }
    }
}

/// The expansions that efr reads at the start of a word, and what each reads as: the
/// home directory as the shell tool reads it, and the dir where the command runs. True
/// for a read of the dir ([`CriticalDelete::resolved`]).
const KNOWN_EXPANSIONS: &[(&str, &str, bool)] = &[
    ("${HOME}", "~", false),
    ("$HOME", "~", false),
    ("${PWD}", ".", true),
    ("$PWD", ".", true),
    ("$(pwd)", ".", true),
    ("`pwd`", ".", true),
];

/// The variables whose `${NAME<op>...}` form efr reads as the variable itself, and what
/// each reads as, as in [`KNOWN_EXPANSIONS`].
const KNOWN_VARIABLES: &[(&str, &str, bool)] = &[("HOME", "~", false), ("PWD", ".", true)];

/// The operators of `${NAME<op>...}` that give the value of a set variable, or a part
/// of it: `${HOME:?}` (ShellCheck SC2115), `${HOME:-x}`, `${HOME:=x}`, `${HOME%/}` and
/// the rest. `+` and `:+` give their word in place of the value, so they stay
/// [`OPAQUE`].
const KEEPS_VALUE: &[char] = &[':', '?', '-', '=', '%', '#'];

/// `word` with an expansion of [`KNOWN_EXPANSIONS`] at its start, also in double
/// quotes, read as its path, and whether it read the dir of the command. `${HOME:?}`,
/// `${PWD%/}` and the other forms of [`KEEPS_VALUE`] read as the variable. The expansion
/// must end the word or stand before a `/` or the closing quote. Any other expansion
/// stays [`OPAQUE`].
fn known_read(word: Word<'_>) -> (Cow<'_, str>, bool) {
    let raw = word.raw.strip_prefix('"').unwrap_or(word.raw);
    if let Some(rest) = word.text.strip_prefix(OPAQUE)
        && let Some((read, pwd, after)) = known_expansion(raw)
        && (after.is_empty() || after.starts_with(['/', '"']))
    {
        return (Cow::Owned(format!("{read}{rest}")), pwd);
    }
    (Cow::Borrowed(word.text), false)
}

/// The names of the expansions of `word` that the empty reading reads as empty, each
/// once, for the words of a refusal: `$SUB` of `"$HOME/$SUB"`. `text` is the word as
/// [`known_read`] reads it, so an expansion that reads as the home directory or the dir
/// of the command, such as `$HOME`, is no name.
fn empty_names(word: Word<'_>, text: &str) -> Vec<String> {
    let mut names = scan::expansion_names(word.raw);
    if word.text.starts_with(OPAQUE) && !text.starts_with(OPAQUE) && !names.is_empty() {
        names.remove(0);
    }
    let mut seen = HashSet::new();
    names.retain(|name| seen.insert(name.clone()));
    names
}

/// The expansion at the start of `raw` that [`known_read`] reads: what it reads as,
/// whether it is the dir of the command, and the text after it.
fn known_expansion(raw: &str) -> Option<(&'static str, bool, &str)> {
    for (form, read, pwd) in KNOWN_EXPANSIONS {
        if let Some(after) = raw.strip_prefix(form) {
            return Some((read, *pwd, after));
        }
    }
    let inner = raw.strip_prefix("${")?;
    for (name, read, pwd) in KNOWN_VARIABLES {
        let Some(rest) = inner.strip_prefix(name) else { continue };
        if !rest.starts_with(KEEPS_VALUE) || rest.starts_with(":+") {
            return None;
        }
        // NOTE: the word of the operator may hold braces of its own: `${HOME:-${X}}`.
        let mut depth = 1_usize;
        for (at, c) in rest.char_indices() {
            match c {
                '{' => depth += 1,
                '}' if depth == 1 => return Some((read, *pwd, &rest[at + 1..])),
                '}' => depth -= 1,
                _ => {}
            }
        }
        return None;
    }
    None
}

/// `text` as a path word for [`resolve`]: a relative word that starts with `-` (after
/// `--`) gets `./`, so it is not read as an option.
fn operand(text: &str) -> Cow<'_, str> {
    if text.starts_with('-') { Cow::Owned(format!("./{text}")) } else { Cow::Borrowed(text) }
}

/// True when the shell expands `text` as a pattern.
fn is_pattern(text: &str) -> bool {
    text.contains(PATTERN)
}

/// The words of the brace expansion of `text`, such as `~/p` and `~/x` for `~/{p,x}`,
/// or `text` alone when it has none. `None` when efr does not expand it: a range such
/// as `{1..9}`, nested braces, or too many words; the caller reads it as a pattern.
fn braces(text: &str) -> Option<Vec<String>> {
    let Some(open) = text.find('{') else { return Some(vec![text.to_owned()]) };
    if text.matches('{').count() > MAX_BRACE_GROUPS {
        return None;
    }
    let Some(close) = text[open..].find('}').map(|at| open + at) else {
        return Some(vec![text.to_owned()]);
    };
    let inner = &text[open + 1..close];
    if inner.contains('{') || inner.contains("..") {
        return None;
    }
    // NOTE: the rest is expanded once, so the work grows with the length of the word
    // and never with the product of its groups.
    let rest = braces(&text[close + 1..])?;
    if !inner.contains(',') {
        // NOTE: `{x}` is no expansion; the rest may still hold one.
        return Some(rest.into_iter().map(|rest| format!("{}{rest}", &text[..=close])).collect());
    }
    let mut words = Vec::new();
    for choice in inner.split(',') {
        for rest in &rest {
            words.push(format!("{}{choice}{rest}", &text[..open]));
            if words.len() > MAX_BRACE_WORDS {
                return None;
            }
        }
    }
    Some(words)
}

/// The dir part of a pattern before its first component with a pattern character or
/// a brace: `build` for `build/*`, `~` for `~/*`, `/` for `/*`, empty for `*` and
/// `*.o`.
fn literal_prefix(text: &str) -> String {
    let special = |part: &&str| part.contains(PATTERN) || part.contains('{');
    let parts: Vec<&str> = text.split('/').take_while(|part| !special(part)).collect();
    let prefix = parts.join("/");
    if prefix.is_empty() && text.starts_with('/') { "/".to_owned() } else { prefix }
}

/// `text` for the user: what only the shell knows shows as `...`.
fn shown(text: &str) -> Cow<'_, str> {
    if text.contains(OPAQUE) {
        Cow::Owned(text.replace(OPAQUE, "..."))
    } else {
        Cow::Borrowed(text)
    }
}

/// The line that `program` with `args` runs in a shell of its own, one level down: the
/// words of `eval`, or the `-c` string of a shell of [`SHELLS`]. `None` for another
/// program, and for a shell that runs a file or its input.
fn nested(program: &str, args: &[Word<'_>]) -> Option<String> {
    match program {
        "eval" => Some(match args {
            [only] => nested_line(*only),
            _ => args.iter().map(|word| word.text).collect::<Vec<_>>().join(" "),
        }),
        shell if SHELLS.contains(&shell) => shell_string(args).map(nested_line),
        _ => None,
    }
}

/// The commands of `segment`, a segment of the lenient split, into `found`: its
/// command past the reserved words and the assignments, with `behind` also each
/// command behind a wrapper such as `sudo` (for a rule, which does not read wrappers),
/// and one level down the commands of an `eval` or a shell's `-c` string
/// ([`NESTED`]). Each is the words of the command, program first.
pub(super) fn segment_commands(
    segment: &Segment,
    depth: u8,
    behind: bool,
    found: &mut Vec<Vec<String>>,
) {
    for (at, (command, _)) in placed_commands(&segment.words).into_iter().enumerate() {
        if depth < NESTED {
            let words = with_raw(segment, command);
            let line =
                words.split_first().and_then(|(first, args)| nested(base_name(first.text), args));
            for inner in line.iter().flat_map(|line| scan::scan(line)) {
                segment_commands(&inner, depth + 1, behind, found);
            }
        }
        if at == 0 || behind {
            found.push(command.to_vec());
        }
    }
}

/// The literal string of a shell's `-c`, as a line to read: the text of a word in
/// double quotes as the line wrote it, so the nested read sees `$HOME` and `$(...)`
/// as the shell does; else the word with its quotes removed.
fn nested_line(word: Word<'_>) -> String {
    let inner = word.raw.strip_prefix('"').and_then(|rest| rest.strip_suffix('"'));
    match inner {
        Some(inner) if !inner.contains('"') => inner.to_owned(),
        _ => word.text.to_owned(),
    }
}

/// True for an option word: a dash and at least one more character.
fn is_option(text: &str) -> bool {
    text.starts_with('-') && text.len() > 1
}

/// Whether `rm` with `args` is recursive, and its operands.
fn rm_operands<'w>(args: &[Word<'w>]) -> (bool, Vec<Word<'w>>) {
    let mut recursive = false;
    let mut operands = Vec::new();
    let mut options = true;
    for word in args {
        if options && word.text == "--" {
            options = false;
        } else if options && word.text.starts_with("--") {
            recursive |= word.text == "--recursive";
        } else if options && is_option(word.text) {
            recursive |= word.text.contains(['r', 'R']);
        } else {
            operands.push(*word);
        }
    }
    (recursive, operands)
}

/// The roots of `find` with `args` when it deletes what it finds: `-delete`, or an
/// `-exec`, `-execdir`, `-ok` or `-okdir` that runs a program of [`FIND_DELETERS`].
fn find_roots<'w>(args: &[Word<'w>]) -> Option<Vec<Word<'w>>> {
    let mut deletes = false;
    let mut at = 0;
    while let Some(word) = args.get(at) {
        match word.text {
            "-delete" => deletes = true,
            "-exec" | "-execdir" | "-ok" | "-okdir" => {
                // NOTE: the program behind a wrapper too: `-exec sudo rm -rf {} +`.
                let runs: Vec<String> = args[at + 1..]
                    .iter()
                    .map(|word| word.text.to_owned())
                    .take_while(|text| text != ";" && text != "+")
                    .collect();
                deletes |= placed_commands(&runs)
                    .iter()
                    .any(|(command, _)| FIND_DELETERS.contains(&program(command)));
            }
            _ => {}
        }
        at += 1;
    }
    deletes.then(|| find_roots_of(args))
}

/// The tests of `find` that narrow it to some names, each with the characters that
/// make its pattern match every name, and whether it matches the whole path.
const FIND_NAME_TESTS: &[(&str, &str, bool)] = &[
    ("-name", "*?", false),
    ("-iname", "*?", false),
    ("-path", "*?", true),
    ("-ipath", "*?", true),
    ("-wholename", "*?", true),
    ("-iwholename", "*?", true),
    ("-regex", ".*+?", true),
    ("-iregex", ".*+?", true),
];

/// True when a name test narrows `find` with `args` (efr's r017 plan, 3.3): a test of
/// [`FIND_NAME_TESTS`] stands before the first action, outside parentheses and not
/// negated (`!`, `-not`), its pattern is not only wildcards ([`path_narrows`] for a
/// test of the whole path), and no `-o`, `-or` or `,` joins another branch. Each other
/// test (`-type f`, `-maxdepth`, `-user`, the time tests) leaves the whole tree to the
/// action. `home` is the home directory.
fn find_narrows(args: &[Word<'_>], home: &Path) -> bool {
    if args.iter().any(|word| matches!(word.text, "-o" | "-or" | ",")) {
        return false;
    }
    let (mut depth, mut negated) = (0_usize, false);
    let mut words = args.iter().map(|word| word.text);
    while let Some(text) = words.next() {
        match text {
            "-delete" | "-exec" | "-execdir" | "-ok" | "-okdir" => return false,
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "!" | "-not" => {
                negated = true;
                continue;
            }
            test => {
                let found = FIND_NAME_TESTS.iter().find(|(name, _, _)| *name == test);
                if let Some((_, wildcards, whole_path)) = found {
                    let pattern = words.next().unwrap_or_default();
                    let narrows = if *whole_path {
                        path_narrows(pattern, wildcards, home)
                    } else {
                        !pattern.chars().all(|c| wildcards.contains(c))
                    };
                    if depth == 0 && !negated && narrows {
                        return true;
                    }
                }
            }
        }
        negated = false;
    }
    false
}

/// True when `pattern`, of a test of `find` that matches the whole path, names
/// something below the root: a part between two `/` with a character that is none of
/// `wildcards`, besides `.`, `..` and a name of the path of `home` (`/home/*` matches
/// each path below `~`). A variable or a substitution narrows nothing (`"$HOME/*"`).
fn path_narrows(pattern: &str, wildcards: &str, home: &Path) -> bool {
    if pattern.contains(OPAQUE) {
        return false;
    }
    let names: Vec<&str> = home.iter().filter_map(|name| name.to_str()).collect();
    pattern.split('/').any(|part| {
        !matches!(part, "" | "." | "..")
            && !names.contains(&part)
            && !part.chars().all(|c| wildcards.contains(c))
    })
}

/// The roots of `find` with `args`, past its leading options: `.` when it names none.
fn find_roots_of<'w>(args: &[Word<'w>]) -> Vec<Word<'w>> {
    let mut at = 0;
    while let Some(word) = args.get(at) {
        match word.text {
            "-H" | "-L" | "-P" => at += 1,
            "-D" => at += 2,
            text if text.starts_with("-O") => at += 1,
            _ => break,
        }
    }
    let roots: Vec<Word<'w>> = args
        .get(at..)
        .unwrap_or_default()
        .iter()
        .take_while(|word| !word.text.starts_with('-') && !matches!(word.text, "(" | "!" | ","))
        .copied()
        .collect();
    if roots.is_empty() { vec![Word { text: ".", raw: "." }] } else { roots }
}

/// The sources of `mv` with `args`: every operand but the last, or all of them with
/// `-t`.
fn mv_sources<'w>(args: &[Word<'w>]) -> Vec<Word<'w>> {
    let mut operands = Vec::new();
    let mut target_given = false;
    let mut options = true;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if options && text == "--" {
            options = false;
        } else if options && matches!(text, "-t" | "--target-directory" | "-S" | "--suffix") {
            target_given |= matches!(text, "-t" | "--target-directory");
            words.next();
        } else if options && text.starts_with("--") {
            target_given |= text.starts_with("--target-directory=");
        } else if options && is_option(text) {
            // NOTE: in a cluster such as `-ft`, the dir is the rest of the cluster or
            // the next word.
            if let Some(at) = text.find('t') {
                target_given = true;
                if at + 1 == text.len() {
                    words.next();
                }
            }
        } else {
            operands.push(*word);
        }
    }
    if !target_given {
        operands.pop();
    }
    operands
}

/// The options of `rsync` that take the next word as their value.
const RSYNC_VALUES: &[&str] = &[
    "-e",
    "--rsh",
    "-f",
    "--filter",
    "--exclude",
    "--include",
    "--exclude-from",
    "--include-from",
    "--files-from",
    "-B",
    "--block-size",
    "-T",
    "--temp-dir",
    "-M",
    "--remote-option",
    "--partial-dir",
    "--backup-dir",
    "--suffix",
    "--chmod",
    "--chown",
    "--usermap",
    "--groupmap",
    "--compare-dest",
    "--copy-dest",
    "--link-dest",
    "--password-file",
    "--log-file",
    "--out-format",
    "--timeout",
    "--contimeout",
    "--bwlimit",
    "--max-size",
    "--min-size",
    "--port",
    "--info",
    "--debug",
];

/// The destination of `rsync` with `args` when a `--del*` option deletes in it, and it
/// is a local path.
fn rsync_deletes<'w>(args: &[Word<'w>]) -> Option<Word<'w>> {
    let mut deletes = false;
    let mut operands = Vec::new();
    let mut options = true;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if options && text == "--" {
            options = false;
        } else if options && RSYNC_VALUES.contains(&text) {
            words.next();
        } else if options && is_option(text) {
            deletes |= text.starts_with("--del");
        } else {
            operands.push(*word);
        }
    }
    let destination = operands.pop()?;
    (deletes && !is_remote(destination.text)).then_some(destination)
}

/// True for an operand of `rsync` on another host: `host:path`, `host::module` or an
/// `rsync://` URL.
fn is_remote(text: &str) -> bool {
    text.starts_with("rsync://")
        || text.split_once(':').is_some_and(|(before, _)| !before.contains('/'))
}

/// The operands of `chmod`, `chown`, `chgrp` or `setfacl` with `args` that are paths,
/// when it works recursively; `None` when it does not.
fn recursive_operands<'w>(program: &str, args: &[Word<'w>]) -> Option<Vec<Word<'w>>> {
    let (flags, values): (&str, &[&str]) = match program {
        "chmod" => ("cfvR", &[]),
        "setfacl" => (
            "RbkndLPtvh",
            &[
                "-m",
                "-M",
                "-x",
                "-X",
                "--modify",
                "--modify-file",
                "--remove",
                "--remove-file",
                "--set",
                "--set-file",
            ],
        ),
        _ => ("cfvhRHLP", &[]),
    };
    let mut recursive = false;
    let mut first_given = program == "setfacl";
    let mut operands = Vec::new();
    let mut options = true;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if options && text == "--" {
            options = false;
        } else if options && values.contains(&text) {
            words.next();
        } else if options && text.starts_with("--") {
            recursive |= text == "--recursive";
            first_given |= text.starts_with("--reference");
        } else if options && is_option(text) && text[1..].chars().all(|c| flags.contains(c)) {
            recursive |= text.contains('R');
        } else if options && program == "setfacl" && is_option(text) {
            // NOTE: a cluster that ends with a letter that takes a value, such as `-Rm`.
            recursive |= text.contains('R');
            if text.ends_with(['m', 'M', 'x', 'X']) {
                words.next();
            }
        } else if !first_given {
            // NOTE: the mode, owner or group, also a mode such as `-w` for `chmod`.
            first_given = true;
        } else {
            operands.push(*word);
        }
    }
    recursive.then_some(operands)
}

/// The operands of `shred` with `args` when it removes the files (`-u`, `--remove`),
/// and every operand of `srm` and `wipe`; `None` for a `shred` that only overwrites.
fn wiped<'w>(program: &str, args: &[Word<'w>]) -> Option<Vec<Word<'w>>> {
    let mut removes = program != "shred";
    let mut operands = Vec::new();
    let mut options = true;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if options && text == "--" {
            options = false;
        } else if options
            && program == "shred"
            && matches!(text, "-n" | "-s" | "--iterations" | "--size" | "--random-source")
        {
            words.next();
        } else if options && is_option(text) {
            removes |= text.starts_with("--remove")
                || (!text.starts_with("--") && text.contains(['u', 'r']));
        } else {
            operands.push(*word);
        }
    }
    removes.then_some(operands)
}

/// What `git clean` deletes.
struct GitClean<'w> {
    /// The dirs of `-C` and `--work-tree`, in order.
    dirs: Vec<Word<'w>>,
    /// The paths that limit the clean.
    pathspecs: Vec<Word<'w>>,
}

/// `git` with `args` when it is a `git clean` that deletes untracked dirs: `-f` and
/// `-d`, and no `-n`. The positions of git's own options come from the one table
/// ([`git::exact`]), so `git --config-env a.b=HOME -C ~ clean -fdx` is a clean in `~`
/// (DL28).
fn git_clean_args<'w>(args: &[Word<'w>]) -> Option<GitClean<'w>> {
    git_clean_at(args, 0)
}

/// [`git_clean_args`] for an alias of the line `depth` levels deep.
///
/// NOTE: when the line sets an alias for its subcommand with `-c alias.<name>=...`,
/// the guard reads the alias as git does: its value in place of the subcommand, after
/// the line's own options. An alias that efr cannot read (a shell command, a value
/// from `--config-env`, a quote) or that is too deep fails closed: it counts as a
/// clean of the whole work tree.
fn git_clean_at<'w>(args: &[Word<'w>], depth: usize) -> Option<GitClean<'w>> {
    let texts: Vec<&str> = args.iter().map(|word| word.text).collect();
    let parse = git::exact(&texts);
    let mut dirs = Vec::new();
    for global in parse.globals.iter().filter(|g| g.is("-C") || g.is("--work-tree")) {
        match global.option.map(|option| option.form) {
            Some(git::Form::Next) => dirs.extend(args.get(global.at + 1).copied()),
            Some(git::Form::Joined) => {
                if let Some((_, value)) = args[global.at].text.split_once('=') {
                    dirs.push(Word { text: value, raw: value });
                }
            }
            Some(git::Form::Flag) | None => {}
        }
    }
    let at = parse.sub?;
    if args[at].text != "clean" {
        let value = line_alias(args, &parse, args[at].text)?;
        return match value {
            Some(value) if depth < git::MAX_ALIAS_DEPTH => {
                let expanded: Vec<Word<'w>> = args[..at]
                    .iter()
                    .copied()
                    .chain(value.split_whitespace().map(|text| Word { text, raw: text }))
                    .chain(args[at + 1..].iter().copied())
                    .collect();
                git_clean_at(&expanded, depth + 1)
            }
            _ => Some(GitClean { dirs, pathspecs: Vec::new() }),
        };
    }
    let (mut force, mut directories, mut dry) = (false, false, false);
    let mut pathspecs = Vec::new();
    let mut options = true;
    let mut words = args.get(at + 1..).unwrap_or_default().iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if options && text == "--" {
            options = false;
        } else if options && matches!(text, "-e" | "--exclude") {
            words.next();
        } else if options && text.starts_with("--") {
            force |= text == "--force";
            dry |= text == "--dry-run";
        } else if options && is_option(text) {
            force |= text.contains('f');
            directories |= text.contains('d');
            dry |= text.contains('n');
            if text.ends_with('e') {
                words.next();
            }
        } else {
            pathspecs.push(*word);
        }
    }
    (force && directories && !dry).then_some(GitClean { dirs, pathspecs })
}

/// The alias `name` that git's own options in `args` set (the last one wins, and git
/// compares the name without case): `Some(Some(value))` for a value that efr reads,
/// `Some(None)` for one that it cannot read, and `None` when the line sets no alias of
/// that name.
fn line_alias<'w>(args: &[Word<'w>], parse: &git::GitParse, name: &str) -> Option<Option<&'w str>> {
    let mut found = None;
    for global in parse.globals.iter().filter(|g| g.is("-c") || g.is("--config-env")) {
        let value = match global.option.map(|option| option.form) {
            Some(git::Form::Next) => args.get(global.at + 1).map(|word| word.text),
            Some(git::Form::Joined) => args[global.at].text.split_once('=').map(|(_, value)| value),
            Some(git::Form::Flag) | None => None,
        };
        let Some(value) = value else { continue };
        if let Some((alias, text)) = git::alias_setting(value, global.is("--config-env"))
            && alias.eq_ignore_ascii_case(name)
        {
            found = Some(text);
        }
    }
    found
}

/// The literal string of a shell with `args` and `-c`, or `None` when it runs a file
/// or its input.
fn shell_string<'w>(args: &[Word<'w>]) -> Option<Word<'w>> {
    let mut command = false;
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let text = word.text;
        if text == "--" {
            return command.then(|| words.next().copied()).flatten();
        }
        if matches!(text, "-o" | "+o" | "-O" | "+O") {
            words.next();
        } else if (text.starts_with('-') || text.starts_with('+')) && text.len() > 1 {
            command |= text.starts_with('-') && text.contains('c');
        } else {
            return command.then_some(*word);
        }
    }
    None
}

#[cfg(test)]
mod tests;
