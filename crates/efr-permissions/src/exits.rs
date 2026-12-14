//! Exits: what a call of the `auto` mode needs beyond its sandbox.
//!
//! [`exits`] is the one source of the exits of `auto` (efr's r014 plan): it turns the
//! declared `needs` of a call and the paths that a tool declares into exits, the views
//! that a call gets with no exit, and the errors of needs that efr cannot give, such as
//! a write that the sandbox cannot open (`needs.rs`, `envelope.rs`). The line adds no
//! grant: it only labels an exit (`labels.rs`: a privileged program of an `outside`
//! line, a package publish with a login), and the engine refuses `sudo` with no
//! `needs.outside` and a delete of a tree that only the user may give up. Only
//! `needs.outside` leaves the sandbox.
//!
//! `declared_writes` gives the write exits of full mode from the paths that the tool
//! declares (efr's r014 plan, 4.3); the built-in rows of a background job are `rows.rs`.
//!
//! [`unsandboxed_line_problem`] is the one-command rule: a line that runs outside the
//! sandbox must be one command plus read-only helpers, or a `sudo -k` that only forgets
//! the cached password.
//!
//! [`critical_deletes`] is the delete guard (`critical.rs`): the deletes of a line of a
//! tree that only the user may risk, such as `~`, `/`, a system dir or a project.
//! `auto` refuses them and notes the delete of a project on a line outside; full mode
//! refuses only the delete of the whole tree of `/`, `~` or a dir above `~`
//! ([`hard_refusals`]).

mod control;
mod cover;
mod critical;
mod devices;
mod envelope;
mod facts;
mod labels;
mod names;
pub(crate) mod needs;
mod placed;
mod scan;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{BusKind, ExitKind, ExitSource, Grant, NeedView, Needs};

pub(crate) use self::cover::set_copies;
pub use self::critical::{critical_deletes, hard_refusals};
pub(crate) use self::envelope::Envelope;
use self::envelope::{WriteExit, resolve};
pub(crate) use self::facts::Facts;
#[cfg(test)]
pub(crate) use self::names::floor_names;
pub use self::names::{GENERIC_STEMS, NAME_PHRASES, names_match};
pub(crate) use self::needs::{is_credential_agent, named_desktop};
use self::scan::{OPAQUE, Segment};
use crate::command;
use crate::network::{HostList, Preset};
use crate::path_class::normalize;
use crate::policy::read_only_commands;
use crate::{
    Access, AutoSupport, CallFacts, CoverAsk, Locations, PathAccess, PathClass, Requirements,
    TargetKind,
};

/// A package ecosystem whose manager fetches from its own registries.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Ecosystem {
    /// Cargo and crates.io.
    Crates,
    /// npm, pnpm, yarn and bun with the npm registry.
    Npm,
    /// pip and uv with PyPI.
    Pypi,
    /// The Go module proxy.
    Go,
    /// pacman with the mirrors of `/etc/pacman.d/mirrorlist`.
    Pacman,
}

/// The registry hosts of each ecosystem: a view of the network presets of spec 8.3
/// ([`Preset::hosts`]), so the presets are the one source of these hosts. The pacman
/// mirrors depend on the machine, so this table has none, and the `Pacman` exception
/// has no hosts: efrd reads the mirror list ([`crate::network::parse_pacman`]) into
/// the proxy's host list for `@pacman-mirrors`, so under the proxy a listed mirror
/// needs no review at all, and any other mirror host still needs a user message that
/// names it. This is stricter than DP4, which gave the exception the mirror hosts.
///
/// The classifier's naming rule lets a `host` exit of a package manager's fetch reach
/// these hosts without a user message that names them, when a user message asks to
/// build, install, update or fetch (spec 9.4, a proposal behind this table). An empty
/// table turns the exception off.
pub const REGISTRY_HOSTS: &[(Ecosystem, &[&str])] = &[
    (Ecosystem::Crates, Preset::Crates.hosts()),
    (Ecosystem::Npm, Preset::Npm.hosts()),
    (Ecosystem::Pypi, Preset::Pypi.hosts()),
    (Ecosystem::Go, Preset::Go.hosts()),
];

/// What the model reads when a line that would run outside the sandbox holds more than
/// one command. The user sees its first part, before the `;`, as the refusal. It says
/// nothing of an approval, because the refusal comes before any question.
pub const ONE_COMMAND: &str = "a command that must run outside the sandbox must run alone; \
                               run the other parts in a separate call, or name a narrower \
                               need, which lets the whole line run in the sandbox";

/// Who may approve an exit in `auto` (spec 9.1).
///
/// The engine never reads user text, so it cannot finish the route alone: the turn
/// resolves [`Approver::ClassifierWhenNamed`] with [`names_match`] and the user's
/// messages. The enum is deliberately exhaustive: the turn must route every approver.
/// It is ordered from the freest to the strictest, so the approver of a call is the
/// maximum of its exits.
///
/// The names say who answers while the user answers the questions of `auto`
/// (`classifier.enabled = false`). While the reviewer decides alone, which is the
/// default, nobody asks the user: a [`Approver::User`] exit goes to the reviewer too,
/// whose allow then stands only with a clear request of the user, and a
/// [`Approver::Guarded`] exit is refused with no review unless a user message names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Approver {
    /// The classifier judges it first, and may hand it to the user.
    Classifier,
    /// The classifier judges it only when a user message names one of
    /// [`ExitNeed::names`]; else only the user may approve it.
    ClassifierWhenNamed,
    /// Only the user may approve it, whatever the messages say.
    User,
    /// An exit of the highest risk: the socket of a credential agent that efr knows,
    /// the whole session bus, a package publish. Only the user may approve
    /// it, as [`Approver::User`]; and while the reviewer decides alone, the reviewer
    /// may judge it only when a user message names one of [`ExitNeed::names`], so that
    /// no text that the model read can bring it about.
    Guarded,
}

/// One exit of a call: what it needs, what a "yes" opens, and who may approve it.
#[derive(Clone, PartialEq, Eq)]
pub struct ExitNeed {
    /// The kind.
    pub kind: ExitKind,
    /// Exactly what a "yes" opens for one call. Empty for `outside`, which runs the line
    /// outside the sandbox, for a floor kind, for a row of full mode and a write that no
    /// contained bind serves (full mode only), and for a file tool, which efrd runs
    /// itself. A `desktop_ipc`
    /// grant names the desktop; efrd finds its one control socket for the terminal of
    /// the prompt.
    pub grants: Vec<Grant>,
    /// The simple command that needs it, its words joined by spaces, or the whole line
    /// when no one command does. The exits of one part share its text, so a part of
    /// thousands of paths is not copied for each one.
    pub part: Arc<str>,
    /// Who may approve it. [`ExitNeed`] starts with the default of its kind:
    /// [`Approver::User`] for a kind that [`ExitKind::user_only`] names,
    /// [`Approver::Classifier`] for the rest. Only the places that spec 9.1 names
    /// change it.
    pub approver: Approver,
    /// The forms that name this exit in a user message, for [`names_match`]: the path
    /// forms of a target, the words of a file or a unit, the verb, the remote or the
    /// host of an upload. A `User` exit may have them too; they then fill the record
    /// only.
    pub names: Vec<String>,
    /// True when efr copies the file into the home store before the write (phase B):
    /// for every write of a home path that is no secret and no part of efr's config
    /// ([`copies`](Self::copies) is not empty), while [`AutoSupport::floor_backup`] is
    /// true, whoever approves it.
    pub backup_before_write: bool,
    /// The hosts that the exit reaches, in lower case: the host of a `host` exit of
    /// `needs.hosts`. The grant can open more than this, such as the whole network. The
    /// naming rule of the classifier's allow checks each one (spec 9.4).
    pub hosts: Vec<String>,
    /// Whether the model asked for it, a tool's declared path needs it, or a delete in
    /// a cache needs it.
    pub source: ExitSource,
    /// The path it is about, for a write, a read, a device or a socket.
    pub target: Option<PathBuf>,
    /// How a contained call writes [`target`](Self::target), for a `write` exit of a
    /// shell call.
    pub bind: Option<WriteBind>,
    /// The same file below a dotfile link, for a floor edit whose target is the real
    /// file behind the link, such as `~/.config/hypr/x.conf` for
    /// `~/dotfiles/hypr/x.conf`: the path that the user knows. efrd names the backup
    /// by it. `None` when no link of a floor leads to the target.
    pub link: Option<PathBuf>,
    /// What efrd copies into its home store before the call, so that `efr undo` can
    /// bring it back (phase B, efr's auto spec 10.8): [`CoverAsk::Home`] for a file or a
    /// new file, [`CoverAsk::HomeDir`] for a directory, for an `above_root` write and
    /// for a dir that a contained call gets whole ([`WriteBind::Target`],
    /// [`WriteBind::MakeDir`], and the parent of [`WriteBind::Parent`] next to the
    /// target). Empty when it copies nothing.
    pub copies: Vec<CoverAsk>,
    /// Whether every ask of [`copies`](Self::copies) is covered, for the exit record:
    /// `Some(false)` when a fact says that one is not, such as a masked path or a dir
    /// over the limits, or when no fact says. A write that is not covered still runs
    /// when its approver says yes. `None` when the exit has nothing to copy.
    pub covered: Option<bool>,
    /// efr's own notes for the question about this exit, one short sentence each, such
    /// as what the whole session bus can do, or that a package publish can never be
    /// published again (v0.0.4, B4). Empty for most exits.
    pub notes: Vec<String>,
    /// True for the `masked_read` of a `.env` file that the project rule masks, in the
    /// turn's project or a registered project: the one login that a background job may
    /// hold, on the strict route (efr's r015 fix plan, B3). False for every other exit.
    pub project_env: bool,
}

impl ExitNeed {
    /// An exit of `kind` for `part`, with the default approver of its kind and nothing
    /// else.
    pub(crate) fn new(kind: ExitKind, part: impl Into<Arc<str>>, source: ExitSource) -> Self {
        ExitNeed {
            kind,
            grants: Vec::new(),
            part: part.into(),
            approver: if kind.user_only() { Approver::User } else { Approver::Classifier },
            names: Vec::new(),
            hosts: Vec::new(),
            backup_before_write: false,
            source,
            target: None,
            bind: None,
            link: None,
            copies: Vec::new(),
            covered: None,
            notes: Vec::new(),
            project_env: false,
        }
    }

    /// True when the classifier may not judge it on its own: the approver is
    /// [`Approver::User`], or [`Approver::ClassifierWhenNamed`] before the turn finds a
    /// user message that names it.
    pub fn user_only(&self) -> bool {
        self.approver != Approver::Classifier
    }

    /// True when the call runs in the exit child after a "yes": an `outside` exit, or a
    /// `privilege` exit with no grant, which a program such as `sudo` gives (efr's r014
    /// plan, 3.2 and 3.7). Every other exit runs in the sandbox with its grants: a
    /// `privilege` exit with a grant is the socket of a container engine or a service
    /// manager, bound in the sandbox. Full mode has no sandbox, so this tells nothing
    /// there.
    pub fn runs_unsandboxed(&self) -> bool {
        match self.kind {
            ExitKind::Outside => true,
            ExitKind::Privilege => self.grants.is_empty(),
            _ => false,
        }
    }

    /// True when a "yes" gives the call a login of a tool or another hidden secret: a
    /// `masked_read` (a credential file, a variable, the keyring, a mask), or a socket
    /// that only the user, or the reviewer when the user asked, approves, such as a
    /// credential agent's. Such a line follows the one-command rule
    /// ([`login_line_problem`]).
    pub fn carries_login(&self) -> bool {
        match self.kind {
            ExitKind::MaskedRead => true,
            ExitKind::Socket => self.approver >= Approver::User,
            _ => false,
        }
    }
}

/// `part` can hold a token, such as a header of `curl`, so `Debug` shows its length,
/// and only the count of the names that come from it.
impl fmt::Debug for ExitNeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ExitNeed")
            .field("kind", &self.kind)
            .field("grants", &self.grants)
            .field("part", &format_args!("<{} bytes>", self.part.len()))
            .field("approver", &self.approver)
            .field("names", &format_args!("<{} names>", self.names.len()))
            .field("hosts", &self.hosts)
            .field("backup_before_write", &self.backup_before_write)
            .field("source", &self.source)
            .field("target", &self.target)
            .field("bind", &self.bind)
            .field("link", &self.link)
            .field("copies", &self.copies)
            .field("covered", &self.covered)
            .field("notes", &self.notes)
            .field("project_env", &self.project_env)
            .finish()
    }
}

/// The kind and what it is about, such as `write /home/u/notes.txt` or `host`, without
/// the words of the line.
impl fmt::Display for ExitNeed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.kind.as_str())?;
        if let Some(target) = &self.target {
            return write!(f, " {}", target.display());
        }
        match self.grants.first() {
            Some(Grant::Host { host, port }) => write!(f, " {host}:{port}"),
            Some(Grant::Bus { bus }) => write!(f, " ({bus:?} bus)"),
            Some(Grant::Desktop { desktop }) => write!(f, " ({} socket)", desktop.name()),
            _ => Ok(()),
        }
    }
}

/// Where a path stands for a call of the `auto` mode, for the facts of an exit record
/// and the question that the user reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PathFacts {
    /// The path's class.
    pub class: PathClass,
    /// True when the path is a write root of the call or lies below one: the turn's
    /// project, `$SCRATCH` or an envelope root. A program there may have been written
    /// in the sandbox.
    pub in_write_root: bool,
    /// True when the path runs code later outside the sandbox and stays read-only in
    /// it.
    pub floor: bool,
    /// True when the path lies in a folder that a sync service copies off the machine.
    pub synced: bool,
    /// True when a contained call reads the path as empty: a sandbox mask, such as a
    /// credential store, or a project `.env` file.
    pub masked: bool,
    /// What can make the path again, when something can: a tool cache, the build
    /// output of a registered project, or efr's trash. The classifier's naming rule
    /// needs no user message that names such a target (spec 9.4). `None` for a floor, a
    /// mask and a secret, whatever their place.
    pub rebuild: Option<Rebuild>,
}

/// What can make a path again, so that a write there needs no user message that names
/// it (spec 9.4). efr decides it from its own roots and the settings, never from the
/// line or the model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Rebuild {
    /// A tool cache that a contained call writes through an overlay, such as
    /// `~/.cache` or `~/.cargo`: the tool fetches or builds it again.
    Cache,
    /// A dir with a `sandbox.rebuildable` name, such as `target` or `node_modules`,
    /// below a registered project root: the build makes it again. The same name
    /// elsewhere, such as `~/Documents/build`, is the user's data.
    BuildOutput,
    /// efr's trash below its data dir.
    Trash,
}

/// How a contained call gets the right to write the target of a `write` exit (spec
/// 7.5). Every mask and floor stays on top of the bind.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WriteBind {
    /// The target, an existing directory, is bound.
    Target,
    /// The nearest existing parent of the target is bound, so a program may write a
    /// temporary file there and rename it over the target. Only full mode gives it; a
    /// path of `needs.write` opens only itself.
    Parent(PathBuf),
    /// The target, an existing file, is bound alone: writes in place work, a rename
    /// over it fails. A file of `needs.write` gets it in every directory; full mode
    /// gets it in a shared directory such as `~` or `~/.config`.
    TargetOnly,
    /// efrd makes the target as an empty file first, then binds it: the line's program
    /// makes exactly that file.
    MakeFile,
    /// efrd makes the target as an empty directory first, then binds it.
    MakeDir,
    /// efrd makes this directory first, the first one that is missing on the way to the
    /// target of `needs.write`, as an empty directory, then binds it: the call makes the
    /// rest of the way and the target in it.
    MakeFirstDir(PathBuf),
}

/// Everything [`exits`] and the write exits of full mode read for one shell call.
#[derive(Debug, Clone, Copy)]
pub struct ExitInput<'a> {
    /// The command line, as the model wrote it. It only labels an exit or refuses.
    pub line: &'a str,
    /// The directory the line starts in, when it is known.
    pub command_dir: Option<&'a Path>,
    /// The paths the tool declared, which only full mode reads.
    pub paths: &'a [PathAccess],
    /// What the model asked for.
    pub needs: Option<&'a Needs>,
    /// The facts the daemon collected; `None` makes every fact missing.
    pub facts: Option<&'a CallFacts>,
    /// The machine's locations, with the envelope roots.
    pub locations: &'a Locations,
    /// The root of the turn's project, when it may widen what a call does.
    pub project_root: Option<&'a Path>,
    /// The conversation's `$SCRATCH`, when it counts as scratch.
    pub scratch: Option<&'a Path>,
    /// What the machine's sandbox supports.
    pub support: &'a AutoSupport,
    /// The host list of efr's proxy, which [`exits`] reads under
    /// [`Egress::Proxy`](crate::Egress::Proxy) (phase D2).
    pub hosts: &'a HostList,
}

/// What the model's `needs` give one shell call of `auto` ([`exits`]).
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Declared {
    /// The exits, each kind, grant set and target once.
    pub exits: Vec<ExitNeed>,
    /// The views of `needs.view` that are grants: `Grant::NetView` and
    /// `Grant::BusFilter`. They need no exit and no review.
    pub views: Vec<Grant>,
    /// The texts for the model of the needs that efr cannot use or cannot serve in the
    /// sandbox. The call does not run when there is one.
    pub errors: Vec<String>,
}

/// The exits of one shell call of `auto` (efr's r014 plan, section 1): only what the
/// model declared in `needs`, each once. efr reads no line, script or output to find a
/// need. The line only names a kind or makes a route stricter, through the two labels
/// of its one command (`labels.rs`): `privilege` for an `outside` line of `sudo` and
/// the like, and the guarded publish of a line with a login.
///
/// Each exit runs in the sandbox with its grants, except the one of `needs.outside`.
/// A need that efr cannot use or cannot serve in the sandbox is an error in
/// [`Declared::errors`]. A `bus` exit of the whole session bus is guarded. A missing
/// fact counts as the stricter case: a target exists.
pub fn exits(input: &ExitInput<'_>) -> Declared {
    let Some(asked) = input.needs else { return Declared::default() };
    let envelope = Envelope::new(input.locations, input.project_root, input.scratch);
    let start = input.command_dir.and_then(normalize);
    let reach = input.facts.map_or(&[][..], |facts| &facts.reach_ports[..]);
    let facts = input.facts.map(Facts::new);
    let cx = needs::NeedsContext { support: input.support, hosts: input.hosts, reach };
    let outcome = needs::exits(asked, &envelope, start.as_deref(), facts.as_ref(), &cx);
    let mut found = Found::default();
    for need in outcome.exits {
        found.push(need);
    }
    let mut found = found.needs;
    for need in &mut found {
        if need.kind == ExitKind::Bus && need.grants.contains(&WHOLE_SESSION_BUS) {
            whole_session_bus(need);
        }
    }
    labels::apply(input.line, &mut found);
    Declared {
        exits: named_targets(found, input.locations.home()),
        views: outcome.views,
        errors: outcome.errors,
    }
}

/// The package ecosystem whose registries are every host of `needs.hosts`, for the
/// exception of the request rule (efr's r014 plan, 3.7): a call may fetch from them with
/// no user message that names them, when a message asks to build, install, update or
/// fetch. `None` when there is no host, a word is no host, the hosts are not all of one
/// ecosystem, or the call asks for the whole network.
pub fn registry(needs: &Needs) -> Option<Ecosystem> {
    if needs.network {
        return None;
    }
    let mut hosts = needs
        .hosts
        .iter()
        .take(Needs::MAX_HOSTS)
        .map(|word| crate::network::host_and_port(word).map(|(host, _)| host));
    let first = hosts.next()??;
    let (ecosystem, known) =
        REGISTRY_HOSTS.iter().find(|(_, known)| known.contains(&first.as_str()))?;
    hosts.all(|host| host.is_some_and(|host| known.contains(&host.as_str()))).then_some(*ecosystem)
}

/// The write exits of a shell call of full mode (efr's r014 plan, 4.3): one for each
/// path that the tool declared as a write and that is outside the write roots, each
/// once. The kind, the home copy before the write and the names come from the same
/// envelope as in `auto`, so a floor file is a `persistence` exit that asks, a secret
/// or efr's config is a floor, and the record lists each write. The line itself gives
/// no write: the paths come from the tool's declaration only.
pub(crate) fn declared_writes(input: &ExitInput<'_>) -> Vec<ExitNeed> {
    let mut writes = input
        .paths
        .iter()
        .filter(|declared| declared.access == Access::Write)
        .filter_map(|declared| normalize(&declared.path))
        .map(|path| input.locations.rehome(&path).into_owned())
        .peekable();
    if writes.peek().is_none() {
        return Vec::new();
    }
    let envelope = Envelope::new(input.locations, input.project_root, input.scratch);
    let facts = input.facts.map(Facts::new);
    let facts = facts.as_ref();
    let cx = WriteFacts { facts, support: input.support };
    let start = input.command_dir.and_then(normalize);
    let segments = scan::scan(input.line);
    let mut naming = Naming::new(&segments, start.as_deref(), input.locations);
    let whole_line: Arc<str> = Arc::from(input.line);
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut found = Vec::new();
    for path in writes {
        if !seen.insert(path.clone()) {
            continue;
        }
        let part = naming.part(&path).unwrap_or_else(|| Arc::clone(&whole_line));
        let exit = envelope.write_exit(&path, facts);
        found.extend(write_need(&envelope, &cx, exit, &path, &part, ExitSource::Predicted));
    }
    named_targets(found, input.locations.home())
}

/// The notes for the model about the needs of the call that the sandbox serves with no
/// grant: the hosts that it reaches with no grant, a forwarded port of a job, and under
/// efr's proxy a host that the allow list holds or the user's config denies (spec 7.3,
/// DP21); and the network view beside `needs.network`, which holds it. A need that efr
/// cannot use is an error of [`exits`], not a note.
pub fn notes(input: &ExitInput<'_>) -> Vec<String> {
    let Some(asked) = input.needs else { return Vec::new() };
    let reach = input.facts.map_or(&[][..], |facts| &facts.reach_ports[..]);
    let cx = needs::NeedsContext { support: input.support, hosts: input.hosts, reach };
    let mut notes = needs::host_notes(asked, &cx);
    if asked.network && asked.view.contains(&NeedView::Network) {
        notes.push(NETWORK_HOLDS_VIEW_NOTE.to_owned());
    }
    notes
}

/// The note for the model when `needs` names the network view beside `needs.network`.
const NETWORK_HOLDS_VIEW_NOTE: &str = "[efr: needs.network gives the machine's network, so the \
                                       call has the network view with no needs.view entry.]";

/// The paths of `needs.write` of a shell call that starts in `command_dir`, each once
/// and resolved as [`exits`] resolves it, with the variable that a word starts with
/// filled in from `variables`, the values of the hidden shell
/// ([`CallFacts::variables`]). A word that names no path is left out. efrd opens the
/// registered project that holds such a path (`sandbox.write_projects = "named"`,
/// efr's r014 plan, 2.2).
pub fn declared_write_paths(
    needs: &Needs,
    command_dir: Option<&Path>,
    locations: &Locations,
    variables: &[(String, PathBuf)],
) -> Vec<PathBuf> {
    let start = command_dir.and_then(normalize);
    let value = |name: &str| {
        variables.iter().find(|(known, _)| known == name).map(|(_, value)| value.as_path())
    };
    let mut paths: Vec<PathBuf> = Vec::new();
    for word in needs.write.iter().take(Needs::MAX_WRITE) {
        let Some(word) = needs::expand_with(word, value) else { continue };
        if let Some(path) = resolve(&word, start.as_deref(), locations)
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    paths
}

/// The grant of the whole session bus, which a `bus` exit of a session bus program or
/// of `needs.bus = "session"` asks for.
const WHOLE_SESSION_BUS: Grant = Grant::Bus { bus: BusKind::Session };

/// The note of a `bus` exit for the whole session bus.
pub(crate) const WHOLE_SESSION_BUS_NOTE: &str =
    "the whole session bus can start programs outside the sandbox";

/// A `bus` exit for the whole session bus is the user's own question, never the
/// reviewer's (v0.0.4, DV18): the user manager on that bus starts any program outside
/// the sandbox (`StartTransientUnit`), and an unlocked keyring there (the Secret
/// Service) hands out every secret with no prompt. efr does not look for a keyring
/// first, because one that starts on demand has no owner yet. The system bus keeps its
/// approver. While the reviewer decides alone, it judges this exit only when a user
/// message names the bus with a phrase of [`SESSION_BUS_NAMES`]
/// ([`Approver::Guarded`]).
fn whole_session_bus(need: &mut ExitNeed) {
    need.approver = Approver::Guarded;
    for name in SESSION_BUS_NAMES {
        if !need.names.iter().any(|known| known == name) {
            need.names.push((*name).to_owned());
        }
    }
    if !need.notes.iter().any(|note| note == WHOLE_SESSION_BUS_NOTE) {
        need.notes.push(WHOLE_SESSION_BUS_NOTE.to_owned());
    }
}

/// The phrases of a user message that name the whole session bus.
pub const SESSION_BUS_NAMES: &[&str] = &["session bus", "dbus", "d-bus"];

/// `needs` with the forms of each target in [`ExitNeed::names`], where nothing named
/// it yet: the path forms of every target, and the words of a file that runs code later.
pub(crate) fn named_targets(mut needs: Vec<ExitNeed>, home: &Path) -> Vec<ExitNeed> {
    for need in &mut needs {
        let Some(target) = &need.target else { continue };
        if !need.names.is_empty() {
            continue;
        }
        let mut forms = names::path_forms(target, home);
        if need.kind == ExitKind::Persistence {
            forms.extend(names::word_forms(target));
        }
        need.names = names::dedup(forms);
    }
    needs
}

/// `needs` where the target of each need is the real file behind a declared link
/// ([`CallFacts::links`]) with the names of the need of that link added: a file tool's
/// write of `~/dotfiles/zsh/.zshrc` behind `~/.zshrc` is named by "my zshrc", as the
/// write of the link is. The need of the link must be in the same call, so a name never
/// reaches a path that the call does not write through the link.
pub(crate) fn link_names(mut needs: Vec<ExitNeed>, facts: Option<&CallFacts>) -> Vec<ExitNeed> {
    let Some(facts) = facts.filter(|facts| !facts.links.is_empty()) else {
        return needs;
    };
    // NOTE: the links of each real file and the needs of each target, in the order of
    // their lists, so a call of many paths finds each one in a map, not in a scan.
    let mut links: HashMap<&Path, Vec<&Path>> = HashMap::new();
    for (link, real) in &facts.links {
        links.entry(real.as_path()).or_default().push(link.as_path());
    }
    let mut by_target: HashMap<&Path, Vec<usize>> = HashMap::new();
    for (at, need) in needs.iter().enumerate() {
        if let Some(target) = &need.target {
            by_target.entry(target.as_path()).or_default().push(at);
        }
    }
    // NOTE: the names come from the needs as they are before any of them gets more.
    let mut added: Vec<(usize, Vec<String>)> = Vec::new();
    for (at, need) in needs.iter().enumerate() {
        let Some(target) = &need.target else { continue };
        let names: Vec<String> = links
            .get(target.as_path())
            .into_iter()
            .flatten()
            .flat_map(|link| by_target.get(link).into_iter().flatten())
            .flat_map(|other| needs[*other].names.iter().cloned())
            .collect();
        if !names.is_empty() {
            added.push((at, names));
        }
    }
    for (at, names) in added {
        let need = &mut needs[at];
        let mut known: HashSet<String> = need.names.iter().cloned().collect();
        for name in names {
            if known.insert(name.clone()) {
                need.names.push(name);
            }
        }
    }
    needs
}

/// What the daemon looks up on disk before the engine decides, because the engine
/// reads no file: the facts of [`CallFacts`].
///
/// efrd builds the request of a shell call from its declared `needs` only
/// ([`FactRequest::with_needs`]), with the declared write paths of full mode
/// ([`FactRequest::with_writes`]), the programs of a line that runs outside the
/// sandbox or gets a login ([`FactRequest::with_programs`]), and the turn's project in
/// [`remotes`](Self::remotes) for a call that names hosts. A file tool call has its
/// own request ([`tool_fact_requests`]). efr reads no line for a fact.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FactRequest {
    /// Paths whose kind a fact gives: the target of each exit of `needs`, the paths of
    /// `needs.write`, `needs.sockets` and `needs.unmask` and a host device of
    /// `needs.device` ([`FactRequest::with_needs`]). The daemon adds the declared write
    /// paths and the parents of each target up to the first one that exists.
    pub targets: Vec<PathBuf>,
    /// The program words of a line that runs outside the sandbox or gets a login, each
    /// once, also behind wrappers such as `env` and `sudo`
    /// ([`FactRequest::with_programs`]); a word that only the shell can read is left
    /// out.
    pub programs: Vec<String>,
    /// The words of [`programs`](Self::programs) that the shell runs itself in every
    /// place of the line: a builtin or a reserved word of zsh, such as `:`, `cd` or
    /// `printf`, where the shell finds the program. Such a word leads to no file, even
    /// when the `PATH` has one of its name. Behind `env`, `sudo` or `find -exec` only a
    /// file runs, so a word there is not here.
    pub builtins: Vec<String>,
    /// What the daemon must say efr holds before the call, so that `efr undo` can
    /// bring it back (phase B, efr's auto spec 10.8). The answers go to
    /// [`CallFacts::covered`]; an ask with no answer is never covered.
    ///
    /// For each path of `needs.write` ([`FactRequest::with_needs`]) and each declared
    /// write path of full mode ([`FactRequest::with_writes`]): the [`CoverAsk::Home`] and
    /// [`CoverAsk::HomeDir`] asks of the home store, also for its parent dir. The engine
    /// reads them only for a write outside the snapshot roots, so the daemon may answer
    /// one inside a root with no work. For a file tool call ([`tool_fact_requests`]):
    /// the [`CoverAsk::Home`] ask of each write, and the [`CoverAsk::Path`] ask of the
    /// snapshot when it deletes or moves a file.
    pub covers: Vec<CoverAsk>,
    /// The directories whose git remotes a fact gives (phase D2, DP22): efrd names the
    /// turn's project for a call with `needs.hosts`, so the request rule knows a host
    /// of the project's own remotes. The answers go to [`CallFacts::remotes`].
    pub remotes: Vec<PathBuf>,
    /// The paths whose real path, after every link, a fact gives (phase E): each path
    /// of `needs.write` ([`FactRequest::with_needs`]) and each declared write path
    /// ([`FactRequest::with_writes`]) below the home directory, and each of its parents
    /// below the home directory (a write grant binds the target or its nearest existing
    /// parent), and each socket of
    /// `needs.sockets`. The daemon answers each path that it can resolve: for a path
    /// that does not exist, the real path of its nearest existing parent with the rest
    /// joined. The answers go to [`CallFacts::real_paths`]; an always-allow rule covers
    /// no grant whose path has no answer.
    pub real_paths: Vec<PathBuf>,
    /// The variables that a path of `needs` starts with, such as `SSH_AUTH_SOCK` for
    /// `$SSH_AUTH_SOCK` ([`FactRequest::with_needs`]): the model cannot read them in the
    /// sandbox, so efrd gives their values in [`CallFacts::variables`].
    pub variables: Vec<String>,
    /// The sockets of `needs.sockets` ([`FactRequest::with_needs`]), for which efrd
    /// tells whether an ssh process listens there: an ssh control socket (OQS17). The
    /// answers go to [`CallFacts::ssh_sockets`].
    pub sockets: Vec<PathBuf>,
}

/// The words of each simple command that the lenient split finds in `line`, program
/// first, without the reserved words and the assignments before it, the commands of its
/// substitutions included, and one level down the commands of an `eval` or of a shell's
/// `-c` string, as the delete guard reads them: what a row of [`crate::rows`] reads. A
/// substitution or an expansion stands in its word as [`OPAQUE`].
pub(crate) fn lenient_commands(line: &str) -> Vec<Vec<String>> {
    commands_of(line, false)
}

/// [`lenient_commands`] and also each command behind a wrapper such as `sudo`, `doas`
/// or `env`: what a rule that asks or denies reads in a line that
/// [`command::analyze`](crate::command::analyze) cannot split (OQL9), and in full mode
/// in every line.
pub(crate) fn rule_commands(line: &str) -> Vec<Vec<String>> {
    commands_of(line, true)
}

/// See [`lenient_commands`] and [`rule_commands`].
fn commands_of(line: &str, behind: bool) -> Vec<Vec<String>> {
    let mut found = Vec::new();
    for segment in scan::scan(line) {
        critical::segment_commands(&segment, 0, behind, &mut found);
    }
    found
}

impl FactRequest {
    /// Adds the target of each exit of `needs`, resolved as [`exits`] resolves them:
    /// the paths of `needs.write`, `needs.sockets` and `needs.unmask`, and a host device
    /// of `needs.device`. Without a fact, a missing target counts as an existing file:
    /// a grant that binds only that file cannot start, and the exit record says that
    /// the target exists.
    #[must_use]
    pub fn with_needs(
        mut self,
        needs: Option<&Needs>,
        command_dir: Option<&Path>,
        locations: &Locations,
    ) -> Self {
        let Some(needs) = needs else { return self };
        let start = command_dir.and_then(normalize);
        let mut real: HashSet<PathBuf> = self.real_paths.iter().cloned().collect();
        let mut targets: HashSet<PathBuf> = self.targets.iter().cloned().collect();
        let mut asks = Vec::new();
        // NOTE: a path that starts with a variable has no facts of its own: efrd first
        // gives the variable's value, and the exit reads its other facts as missing.
        let words = needs
            .write
            .iter()
            .take(Needs::MAX_WRITE)
            .chain(needs.sockets.iter().take(Needs::MAX_SOCKETS))
            .chain(needs.unmask.iter().take(Needs::MAX_UNMASK));
        for word in words {
            if let Some((name, _)) = needs::variable_word(word)
                && !self.variables.iter().any(|known| known == name)
            {
                self.variables.push(name.to_owned());
            }
        }
        let plain = |word: &&String| needs::variable_word(word).is_none();
        for word in needs.write.iter().take(Needs::MAX_WRITE).filter(plain) {
            if let Some(path) = resolve(word, start.as_deref(), locations) {
                asks.extend(cover::write_asks(&path, locations.home()));
                add_real_paths(&mut self.real_paths, &mut real, &path, locations.home());
                once(&mut self.targets, &mut targets, path);
            }
        }
        self.add_covers(asks);
        for word in needs.sockets.iter().take(Needs::MAX_SOCKETS).filter(plain) {
            if let Some(path) = resolve(word, start.as_deref(), locations) {
                if !self.sockets.contains(&path) {
                    self.sockets.push(path.clone());
                }
                once(&mut self.real_paths, &mut real, path.clone());
                once(&mut self.targets, &mut targets, path);
            }
        }
        // NOTE: the other targets of the exits (H08), so the record says `exists: false`
        // for a path that is missing, not the default of a target with no fact.
        let unmasked = needs.unmask.iter().take(Needs::MAX_UNMASK).filter(plain);
        for path in unmasked.filter_map(|word| resolve(word, start.as_deref(), locations)) {
            once(&mut self.targets, &mut targets, path);
        }
        let device = needs.device.as_deref().and_then(|device| normalize(Path::new(device.trim())));
        if let Some(path) = device.filter(|path| devices::is_host_device(path)) {
            once(&mut self.targets, &mut targets, path);
        }
        self
    }

    /// Adds the asks of the home store for each declared write path of a shell call of
    /// full mode (`writes`), and their real paths, as [`FactRequest::with_needs`] adds
    /// them for the paths of `needs.write` (phase B).
    #[must_use]
    pub fn with_writes(mut self, writes: &[PathBuf], locations: &Locations) -> Self {
        let mut real: HashSet<PathBuf> = self.real_paths.iter().cloned().collect();
        let mut asks = Vec::new();
        for path in writes {
            if let Some(path) = normalize(path) {
                let path = locations.rehome(&path).into_owned();
                asks.extend(cover::write_asks(&path, locations.home()));
                add_real_paths(&mut self.real_paths, &mut real, &path, locations.home());
            }
        }
        self.add_covers(asks);
        self
    }

    /// Adds the program words of `line` for the record of a line that runs outside the
    /// sandbox or gets a login (efr's r014 plan, 3.5): the program of each command of
    /// the strict split and each program behind a wrapper such as `env` or `sudo`, each
    /// word once. The one-command rule lets such a line hold one command and read-only
    /// helpers, so the strict split gives them exactly, and efr reads no other line for
    /// them. A word that the shell runs itself in every place of the line is in
    /// [`builtins`](Self::builtins) too. A line that the strict split cannot read adds
    /// nothing: the one-command rule refuses it. The words of an exit status read as a
    /// number, and `$SCRATCH` as `scratch`, the conversation's scratch dir, which efr
    /// sets in every child, so a program such as `$SCRATCH/run.sh` gets its facts; with
    /// no such dir, or one whose path the line cannot hold as one plain word, a line
    /// with `$SCRATCH` adds nothing.
    #[must_use]
    pub fn with_programs(mut self, line: &str, scratch: Option<&Path>) -> Self {
        // NOTE: a path with a blank or a quote would split or end the word.
        let scratch = scratch.and_then(Path::to_str).filter(|path| {
            path.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"/._-".contains(&byte))
        });
        let line = known_words_as_literals(line, scratch);
        let Ok(commands) = command::analyze_with_redirects(&line) else { return self };
        let mut programs: HashSet<String> = self.programs.iter().cloned().collect();
        let mut builtins: HashSet<String> = self.builtins.iter().cloned().collect();
        // The program words in a place where only a file runs.
        let mut files: HashSet<&str> = HashSet::new();
        for simple in &commands {
            for (words, by_shell) in placed::placed_commands(&simple.words) {
                let Some(program) = words.first().filter(|word| !word.contains('$')) else {
                    continue;
                };
                once(&mut self.programs, &mut programs, program.clone());
                if by_shell && placed::is_shell_word(program) {
                    once(&mut self.builtins, &mut builtins, program.clone());
                } else {
                    files.insert(program);
                }
            }
        }
        // NOTE: a word that runs as a file in one place of the line resolves as a file.
        self.builtins.retain(|word| !files.contains(word.as_str()));
        self
    }

    /// Adds each ask of `asks` that [`covers`](Self::covers) does not hold yet, in
    /// order.
    fn add_covers(&mut self, asks: Vec<CoverAsk>) {
        let mut seen: HashSet<CoverAsk> = self.covers.iter().cloned().collect();
        for ask in asks {
            once(&mut self.covers, &mut seen, ask);
        }
    }
}

/// Pushes `item` to `list` when `seen`, which holds the items of `list`, does not hold
/// it yet.
fn once<T: Clone + Eq + Hash>(list: &mut Vec<T>, seen: &mut HashSet<T>, item: T) {
    if seen.insert(item.clone()) {
        list.push(item);
    }
}

/// Adds `path` and each of its parents strictly below `home` to `list`, each once,
/// when `path` lies strictly below `home`: a contained write grant binds the target or
/// its nearest existing parent, which lies below the home directory (phase E). `seen`
/// holds the paths of `list`. Each parent is checked: a socket of `needs.sockets` is in
/// `list` without its parents.
fn add_real_paths(list: &mut Vec<PathBuf>, seen: &mut HashSet<PathBuf>, path: &Path, home: &Path) {
    for dir in path.ancestors().take_while(|dir| dir.starts_with(home) && *dir != home) {
        if !seen.contains(dir) {
            once(list, seen, dir.to_path_buf());
        }
    }
}

/// The facts that the engine reads for a file tool call (`write_file`, `edit`,
/// `apply_patch`), which has no line, only its declared paths (phase B): for each path
/// that it writes, the [`CoverAsk::Home`] ask of the home store, and when it deletes or
/// moves a file ([`Requirements::destructive`](crate::Requirements)) also the
/// [`CoverAsk::Path`] ask of the snapshot. The engine reads the one that fits the place
/// of the path: the snapshot inside the turn's project, else the home store, and none
/// below `$SCRATCH`, which needs no cover. The daemon still adds the kinds of the paths
/// and their parents to `targets`.
pub fn tool_fact_requests(requirements: &Requirements, locations: &Locations) -> FactRequest {
    let mut request = FactRequest::default();
    for PathAccess { path, access } in &requirements.paths {
        if *access != Access::Write {
            continue;
        }
        let Some(path) = normalize(path).map(|path| locations.rehome(&path).into_owned()) else {
            continue;
        };
        let mut asks = vec![CoverAsk::Home(path.clone())];
        if requirements.destructive {
            asks.push(CoverAsk::Path(path));
        }
        request.add_covers(asks);
    }
    request
}

/// The exits found so far, each kind, grant set and target once. A guarded exit is one
/// with its own names too, so it never takes the names of another exit.
#[derive(Default)]
struct Found {
    needs: Vec<ExitNeed>,
    /// The kind, grants and target of each need of [`needs`](Self::needs), and for a
    /// guarded need its names, with its place there.
    known: HashMap<FoundKey, usize>,
}

/// What makes two needs one exit: see [`Found::push`].
type FoundKey = (ExitKind, Vec<Grant>, Option<PathBuf>, Option<Vec<String>>);

impl Found {
    /// Adds `need`, or merges it into a known exit of the same kind, grants and target:
    /// the stricter approver of the two wins, and the names and hosts of both stay.
    ///
    /// A guarded need ([`Approver::Guarded`]) merges only with a guarded need of the
    /// same names, so the names of one guarded need never name another one.
    fn push(&mut self, need: ExitNeed) {
        let guard = (need.approver == Approver::Guarded).then(|| need.names.clone());
        let key = (need.kind, need.grants.clone(), need.target.clone(), guard);
        let known = match self.known.get(&key) {
            Some(at) => self.needs.get_mut(*at),
            None => None,
        };
        match known {
            Some(known) => {
                known.approver = known.approver.max(need.approver);
                for name in need.names {
                    if !known.names.contains(&name) {
                        known.names.push(name);
                    }
                }
                for host in need.hosts {
                    if !known.hosts.contains(&host) {
                        known.hosts.push(host);
                    }
                }
                // NOTE: the one exit copies what both needs copy, and it is covered only
                // when both are.
                for ask in need.copies {
                    if !known.copies.contains(&ask) {
                        known.copies.push(ask);
                    }
                }
                for note in need.notes {
                    if !known.notes.contains(&note) {
                        known.notes.push(note);
                    }
                }
                known.backup_before_write |= need.backup_before_write;
                known.covered = match (known.covered, need.covered) {
                    (Some(a), Some(b)) => Some(a && b),
                    (a, b) => a.or(b),
                };
            }
            None => {
                self.known.insert(key, self.needs.len());
                self.needs.push(need);
            }
        }
    }
}

/// What the exit of a write needs beyond its path: the daemon's facts and the machine's
/// support.
pub(super) struct WriteFacts<'a, 'f> {
    pub(super) facts: Option<&'a Facts<'f>>,
    pub(super) support: &'a AutoSupport,
}

/// The `write` exit, or another kind, of a write of `path` that `exit` describes.
///
/// The classifier judges every `write` (spec 9.1); an `above_root` write goes to it
/// only for one path that holds nothing that only the user may risk
/// ([`Envelope::above_root_approver`]), and a floor file edit only when a user message
/// names it and efrd keeps a backup ([`Envelope::floor_edit`]).
fn write_need(
    envelope: &Envelope<'_>,
    cx: &WriteFacts<'_, '_>,
    exit: Option<WriteExit>,
    path: &Path,
    part: &Arc<str>,
    source: ExitSource,
) -> Option<ExitNeed> {
    let exit = exit?;
    let mut need = ExitNeed::new(exit.kind, Arc::clone(part), source);
    need.target = Some(path.to_path_buf());
    match exit.kind {
        // NOTE: a write to a synced folder of `needs.write` has a contained bind too; it
        // keeps the user's route of its kind.
        ExitKind::Write | ExitKind::SyncedWrite if exit.bind.is_some() => {
            need.grants = match &exit.bind {
                Some(WriteBind::Parent(dir) | WriteBind::MakeFirstDir(dir)) => {
                    vec![Grant::Write { path: dir.clone() }]
                }
                _ => vec![Grant::Write { path: path.to_path_buf() }],
            };
            if exit.kind == ExitKind::Write {
                need.approver = Approver::Classifier;
            }
            // NOTE: the plan binds the real path behind a link, so the record and the
            // question name it; a dotfile link is normal, so it is no refusal.
            if matches!(exit.bind, Some(WriteBind::Target | WriteBind::TargetOnly))
                && let Some(real) = cx.facts.and_then(|facts| facts.real_path(path))
            {
                let real = crate::path_class::tilde(real, envelope.locations().home());
                need.notes.push(format!("a link to {real}: the call writes that path"));
            }
            need.bind = exit.bind;
        }
        ExitKind::Write => need.approver = Approver::Classifier,
        ExitKind::AboveRoot => need.approver = envelope.above_root_approver(path),
        ExitKind::Persistence => envelope.floor_edit(&mut need, cx.facts, cx.support),
        _ => {}
    }
    set_copies(&mut need, cx.facts, cx.support);
    Some(need)
}

/// The kind of `path` when a fact says that it exists.
fn existing_kind(facts: Option<&Facts<'_>>, path: &Path) -> Option<Option<TargetKind>> {
    facts.and_then(|facts| facts.target(path))
}

/// The words of a segment for a reason's text, with what only the shell knows shown as
/// `...`.
fn part_text(segment: &Segment) -> String {
    command_text(&segment.words)
}

/// The words of a command of [`lenient_commands`] for a reason's text, with what only
/// the shell knows shown as `...`.
pub(crate) fn command_text(words: &[String]) -> String {
    let words: Vec<String> = words.iter().map(|word| word.replace(OPAQUE, "...")).collect();
    words.join(" ")
}

/// The simple commands of a line that name each path: by one of their words or by the
/// target of one of their redirections.
struct Naming<'s> {
    segments: &'s [Segment],
    /// Each path that a word names, with the first segment that names it.
    first: HashMap<PathBuf, usize>,
    /// The [`part_text`] of each segment, made when a path first needs it.
    parts: Vec<Option<Arc<str>>>,
}

impl<'s> Naming<'s> {
    /// The paths that `segments` name, from `start` until a `cd`.
    fn new(segments: &'s [Segment], start: Option<&Path>, locations: &Locations) -> Self {
        let mut first = HashMap::new();
        for (at, segment) in segments.iter().enumerate() {
            let dir = if segment.after_cd { None } else { start };
            let targets = segment.redirects.iter().map(|redirect| &redirect.target);
            for word in segment.words.iter().chain(targets) {
                if let Some(path) = resolve(word, dir, locations) {
                    first.entry(path).or_insert(at);
                }
            }
        }
        Naming { segments, first, parts: vec![None; segments.len()] }
    }

    /// The text of the first simple command that names `path`.
    fn part(&mut self, path: &Path) -> Option<Arc<str>> {
        let at = *self.first.get(path)?;
        let segments = self.segments;
        let part = self.parts[at].get_or_insert_with(|| Arc::from(part_text(&segments[at])));
        Some(Arc::clone(part))
    }
}

/// Why a line may not run outside the sandbox, or `None` when it may.
///
/// The exit child runs the whole line with the user's full rights, so one approved
/// exit must not carry other code with it. The line must be one that the engine can
/// split, with no substitution, `eval`, group or function definition; redirections stay
/// allowed, because their paths are declared and get their own exits. At most one of
/// its simple commands may be other than a helper: a command that the `cautious`
/// read-only table allows, such as `echo` in `echo x | sudo tee /etc/x`, or a `sudo`
/// that only forgets the cached password, such as `sudo -k` in `sudo -k; sudo true`.
/// The words of the exit status, such as `$?` in `git push; echo "exit=$?"`, read as the
/// number that they always are, and `$SCRATCH` as the path that it always is
/// (`known_words_as_literals`). The answer is the text for the model; the call gets no
/// question.
pub fn unsandboxed_line_problem(line: &str) -> Option<String> {
    one_command_problem(line, ONE_COMMAND)
}

/// Why a line may not get a login of a tool for one call ([`ExitNeed::carries_login`]),
/// or `None` when it may: the same rule as [`unsandboxed_line_problem`], because every
/// command of the call could use the login, such as a build before the push in
/// `just check && git push`.
pub fn login_line_problem(line: &str) -> Option<String> {
    one_command_problem(line, ONE_LOGIN)
}

/// The text for the model when a line that gets a login holds more than one command.
pub const ONE_LOGIN: &str = "a command that gets a login must run alone; run the other \
                             parts in a separate call";

fn one_command_problem(line: &str, rule: &str) -> Option<String> {
    // NOTE: the rule counts commands, so any path word stands for `$SCRATCH` here.
    let line = known_words_as_literals(line, Some("/scratch"));
    let commands = match command::analyze_with_redirects(&line) {
        Ok(commands) => commands,
        Err(construct) => {
            return Some(format!(
                "{rule}. This line holds {construct}, so efr cannot see each command in it"
            ));
        }
    };
    let helpers = read_only_commands();
    let carrying = commands
        .iter()
        .filter(|simple| !forgets_password(simple))
        .filter(|simple| {
            command::privileged(simple).is_some()
                || !helpers
                    .iter()
                    .any(|helper| helper.matches_command(&simple.words, simple.pattern))
        })
        .count();
    (carrying > 1).then(|| rule.to_owned())
}

/// The names whose value is the exit status of the last command, or of each command of
/// the last pipeline: zsh's `status` and `pipestatus`, and bash's `PIPESTATUS`.
const STATUS_NAMES: &[&str] = &["status", "pipestatus", "PIPESTATUS"];

/// `line` with each exact word of an exit status replaced by `0`, and each exact word
/// of efr's scratch dir replaced by `scratch`, when it is known.
///
/// The words of an exit status are `$?`, `$status`, `$pipestatus`, `$PIPESTATUS`, and
/// each of these three names with a subscript of literal digits, braced or not, such as
/// `${pipestatus[1]}` or `$pipestatus[2]`. Such a word is a number: it hides no program
/// and no path, so the one-command rule reads it as a literal.
///
/// The words of the scratch dir are `$SCRATCH` and `${SCRATCH}` at the start of a word,
/// outside single quotes and with no backslash before them, when the word goes on with
/// `/`, a quote, a blank, an operator or the end of the line ([`scratch_word_len`]).
/// efr sets the variable to the conversation's scratch dir in every child, in the
/// sandbox and outside it, and the child shell keeps it read-only, so such a word is
/// that path (efr's r015 fix plan, B6). The split of the shell tool reads the same words
/// as the same path, so the engine sees the real paths behind them. When the line names
/// `SCRATCH` in another way too, such as `SCRATCH=/etc`, `print -v SCRATCH` or
/// `$SCRATCH:h`, no word of it is replaced ([`scratch_names`]).
///
/// Any other expansion stays, such as `${pipestatus[$(id)]}`, `$HOME`, `$SCRATCHX`,
/// `${SCRATCH:-/}`, `$$SCRATCH`, `x$SCRATCH` or `${(e)x}`, in which zsh can run code or
/// read a value that efr does not set.
fn known_words_as_literals<'l>(line: &'l str, scratch: Option<&str>) -> std::borrow::Cow<'l, str> {
    if !line.contains('$') {
        return std::borrow::Cow::Borrowed(line);
    }
    let (out, used) = literal_words(line, scratch);
    if scratch.is_some() && used != scratch_names(line) {
        return std::borrow::Cow::Owned(literal_words(line, None).0);
    }
    std::borrow::Cow::Owned(out)
}

/// `line` with the words of [`known_words_as_literals`] replaced, and how many words of
/// the scratch dir it replaced.
fn literal_words(line: &str, scratch: Option<&str>) -> (String, usize) {
    let mut out = String::with_capacity(line.len());
    let mut used = 0;
    let (mut single, mut double, mut word_start) = (false, false, true);
    let mut at = 0;
    while at < line.len() {
        let rest = &line[at..];
        let ch = rest.chars().next().unwrap_or_default();
        if !single && ch == '$' {
            if let Some(len) = status_word_len(rest) {
                out.push('0');
                at += len;
                word_start = false;
                continue;
            }
            if word_start
                && let Some(scratch) = scratch
                && let Some(len) = scratch_word_len(rest)
            {
                out.push_str(scratch);
                used += 1;
                at += len;
                word_start = false;
                continue;
            }
        }
        let mut len = ch.len_utf8();
        if single {
            single = ch != '\'';
        } else if ch == '\\' {
            // NOTE: the character after a backslash is text, whatever it is.
            len += rest[1..].chars().next().map_or(0, char::len_utf8);
            word_start = false;
        } else if ch == '"' {
            // NOTE: a word may start with the quote; it ends at the closing one.
            word_start &= !double;
            double = !double;
        } else if ch == '\'' && !double {
            single = true;
            word_start = false;
        } else {
            word_start = !double
                && matches!(ch, ' ' | '\t' | '\n' | ';' | '&' | '|' | '(' | ')' | '<' | '>');
        }
        out.push_str(&rest[..len]);
        at += len;
    }
    (out, used)
}

/// The length of the word of efr's scratch dir at the start of `text`, which starts
/// with `$`: `$SCRATCH` or `${SCRATCH}`, when `/`, a quote, a blank, an operator or
/// the end of the text follows, so that no longer name, no zsh subscript and no zsh
/// modifier such as `:h` reads it. `None` for any other word
/// ([`known_words_as_literals`]).
fn scratch_word_len(text: &str) -> Option<usize> {
    let len =
        ["${SCRATCH}", "$SCRATCH"].into_iter().find(|word| text.starts_with(word)).map(str::len)?;
    let ends = matches!(
        text[len..].chars().next(),
        None | Some('/' | '"' | ' ' | '\t' | '\n' | ';' | '&' | '|' | '<' | '>' | ')')
    );
    ends.then_some(len)
}

/// How often `line` names `SCRATCH`: each `SCRATCH` with no name character after it
/// and no `/` before it, so also in `SCRATCH=x`, `-vSCRATCH` or `'$SCRATCH'`. A name
/// after `/` is part of a path and names no variable.
// NOTE: `efr-stdx/src/shell_words.rs` has the same function for the split of the
// shell tool, since that crate cannot name this one.
fn scratch_names(line: &str) -> usize {
    line.match_indices("SCRATCH")
        .filter(|(at, name)| {
            let after = line[at + name.len()..].chars().next();
            !line[..*at].ends_with('/')
                && !after.is_some_and(|ch| ch.is_ascii_alphanumeric() || ch == '_')
        })
        .count()
}

/// The length of the exit status word at the start of `text`, which starts with `$`, or
/// `None` when it is no such word ([`known_words_as_literals`]).
fn status_word_len(text: &str) -> Option<usize> {
    if text.starts_with("$?") {
        return Some(2);
    }
    let name_end = |rest: &str| {
        rest.char_indices()
            .find(|(_, ch)| !(ch.is_ascii_alphanumeric() || *ch == '_'))
            .map_or(rest.len(), |(at, _)| at)
    };
    // NOTE: `[digits]`, the subscript that a status word may have.
    let subscript = |rest: &str| -> Option<usize> {
        let digits = rest.strip_prefix('[')?;
        let count = digits.bytes().take_while(u8::is_ascii_digit).count();
        (count > 0 && digits[count..].starts_with(']')).then_some(count + 2)
    };
    if let Some(inner) = text.strip_prefix("${") {
        let end = name_end(inner);
        if !STATUS_NAMES.contains(&&inner[..end]) {
            return None;
        }
        let after = &inner[end..];
        let index = subscript(after).unwrap_or(0);
        return after[index..].starts_with('}').then_some(2 + end + index + 1);
    }
    let rest = &text[1..];
    let end = name_end(rest);
    if !STATUS_NAMES.contains(&&rest[..end]) {
        return None;
    }
    Some(1 + end + subscript(&rest[end..]).unwrap_or(0))
}

/// The options of `sudo` that only forget the cached password and run nothing.
const FORGET_PASSWORD: &[&str] = &["-k", "-K", "--reset-timestamp", "--remove-timestamp"];

/// True for `sudo` with one option that only forgets the cached password, such as
/// `sudo -k`: it runs no program and opens nothing, so the next `sudo` asks for the
/// password again. With any other word, such as `sudo -k make`, it runs a program.
fn forgets_password(simple: &command::SimpleCommand) -> bool {
    match simple.words.as_slice() {
        [program, option] => {
            program == "sudo" && !simple.pattern && FORGET_PASSWORD.contains(&option.as_str())
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests;
