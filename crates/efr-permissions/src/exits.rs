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
//! [`predict`] and [`views`] are the older reads of the line. Nothing in `auto` calls
//! them now; they stay until step 7 of the plan deletes them.
//!
//! [`unsandboxed_line_problem`] is the one-command rule: a line that runs outside the
//! sandbox must be one command plus read-only helpers, or a `sudo -k` that only forgets
//! the cached password.
//!
//! [`critical_deletes`] is the delete guard (`critical.rs`): the deletes of a line of a
//! tree that only the user may risk, such as `~`, `/`, a system dir or a project. Full
//! mode asks before them; `auto` refuses them in the sandbox and notes the delete of a
//! project on a line outside.

mod control;
mod cover;
mod critical;
mod envelope;
mod facts;
mod labels;
mod names;
pub(crate) mod needs;
mod persist;
mod programs;
mod remotes;
mod scan;
mod view;

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{BusKind, ExitKind, ExitSource, Grant, Needs};

pub(crate) use self::cover::set_copies;
pub use self::critical::critical_deletes;
pub(crate) use self::envelope::Envelope;
use self::envelope::{WriteExit, read_exit, resolve};
pub(crate) use self::facts::Facts;
#[cfg(test)]
pub(crate) use self::names::floor_names;
pub use self::names::{GENERIC_STEMS, NAME_PHRASES, names_match};
pub(crate) use self::needs::{is_credential_agent, named_desktop};
pub use self::programs::DESKTOP_IPC_READ;
use self::remotes::RemoteUse;
use self::scan::{OPAQUE, Segment, is_assignment};
use crate::command;
use crate::network::{HostList, Preset};
use crate::path_class::normalize;
use crate::policy::read_only_commands;
use crate::{
    Access, AutoSupport, CallFacts, CoverAsk, Egress, Locations, PathAccess, PathClass,
    Requirements, Source, TargetKind,
};

/// Programs that only the `auto` mode treats as a `privilege` exit, besides the ones
/// that always run as another user (`sudo`, `doas` and the rest of the engine's
/// privileged list). They are not on that list, because it holds the programs that no
/// rule may allow in any mode, and a user's `docker ps` rule must keep working in
/// `cautious`.
pub const PRIVILEGE_EXITS: &[&str] =
    &["yay", "paru", "pikaur", "aura", "docker", "podman", "machinectl", "nsenter"];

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
    /// Exactly what a "yes" opens for one call. Empty for a kind that runs in the exit
    /// child, for `destructive` (the same sandbox runs it), for a floor kind, for a
    /// desktop program that talks to no desktop socket (`ydotool`), and for a file tool,
    /// which efrd runs itself. A `desktop_ipc` grant names the desktop; efrd finds its
    /// one control socket for the terminal of the prompt.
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
    /// The hosts that the exit reaches, in lower case: for a `host` or `upload` exit the
    /// host of each URL of its command, of each remote operand of `scp`, `sftp` or
    /// `rsync`, the destination of `ssh`, and the hosts behind a git remote name when
    /// efrd's facts give them (phase D2); for an `outside` exit of `ssh`, `mosh`,
    /// `autossh` or an ssh git URL or remote under the proxy, that host. The grant can
    /// open more than these, such as the whole network, and a host that the line hides
    /// (a package manager's registry, a remote with no fact) is not here. The naming
    /// rule of the classifier's allow checks each one (spec 9.4).
    pub hosts: Vec<String>,
    /// The package ecosystem whose registry a `host` exit fetches from, when the line
    /// is a package manager's fetch such as `cargo fetch` or `npm ci`. The classifier's
    /// naming rule may then pass the hosts of [`REGISTRY_HOSTS`] without a name (spec
    /// 9.4).
    pub package_fetch: Option<Ecosystem>,
    /// Whether efr predicted it, the model asked for it, or a delete in a cache needs
    /// it.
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
    /// What the persistence form installs, which the record holds so the classifier
    /// reads it (phase B, plan PB19a): the unit file of `systemctl --user enable`, the
    /// source of a link into a unit dir or of a copy into a floor, the file of
    /// `crontab <file>`. Empty for any other exit.
    pub installs: Vec<Installed>,
    /// efr's own notes for the question about this exit, one short sentence each, such
    /// as the file of the git code that a sandboxed command can write, or the project
    /// code that a publish runs (v0.0.4, B4). Empty for most exits.
    pub notes: Vec<String>,
    /// True when an exit of a kind that runs outside the sandbox
    /// ([`ExitKind::runs_unsandboxed`]) runs in the sandbox with its
    /// [`grants`](Self::grants) after a yes: an upload that carries no credential, such
    /// as `curl -d` or `curl -X POST`, which can send only what the sandbox can read, to
    /// its own hosts. The kind and its approver stay. False for every other exit.
    pub contained: bool,
}

/// One file that a persistence form installs, as the classifier reads it.
#[derive(Clone, PartialEq, Eq)]
pub struct Installed {
    /// The real file.
    pub path: PathBuf,
    /// Its text, at most 8 KiB.
    pub text: String,
}

/// The text can hold anything that the file holds, so `Debug` shows its length.
impl fmt::Debug for Installed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Installed")
            .field("path", &self.path)
            .field("text", &format_args!("<{} bytes>", self.text.len()))
            .finish()
    }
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
            package_fetch: None,
            source,
            target: None,
            bind: None,
            link: None,
            copies: Vec::new(),
            covered: None,
            installs: Vec::new(),
            notes: Vec::new(),
            contained: false,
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
            .field("package_fetch", &self.package_fetch)
            .field("source", &self.source)
            .field("target", &self.target)
            .field("bind", &self.bind)
            .field("link", &self.link)
            .field("copies", &self.copies)
            .field("covered", &self.covered)
            .field("installs", &self.installs)
            .field("notes", &self.notes)
            .field("contained", &self.contained)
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
    /// temporary file there and rename it over the target.
    Parent(PathBuf),
    /// The target, an existing file in a shared directory such as `~` or `~/.config`,
    /// is bound alone: writes in place work, a rename over it fails.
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
    /// No contained bind serves the target: a system or masked path, or a new target
    /// in a shared directory that a program other than its maker writes. The line runs
    /// in the exit child, and only the user may approve it.
    ExitChild,
}

/// Everything [`predict`] reads for one shell call.
#[derive(Debug, Clone, Copy)]
pub struct ExitInput<'a> {
    /// The command line, as the model wrote it.
    pub line: &'a str,
    /// The directory the line starts in, when it is known.
    pub command_dir: Option<&'a Path>,
    /// The paths the tool declared.
    pub paths: &'a [PathAccess],
    /// True when the tool declared network access.
    pub network: bool,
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
    /// The host list of efr's proxy, which the prediction reads under
    /// [`Egress::Proxy`] (phase D2).
    pub hosts: &'a HostList,
}

/// The exits of one shell call: the ones efr finds in the line, its declared paths and
/// its network need, then the ones the model asked for in `needs`, each once.
///
/// A missing fact counts as the stricter case: a target exists, and a directory holds
/// tracked files.
pub fn predict(input: &ExitInput<'_>) -> Vec<ExitNeed> {
    let envelope = Envelope::new(input.locations, input.project_root, input.scratch);
    let start = input.command_dir.and_then(normalize);
    let segments = scan::scan(input.line);
    // NOTE: a line of the network view rule runs in the host's network namespace with
    // `Grant::NetView` ([`views`]), so its `ss` and `ip` need no `host_view` exit.
    let net_view = view::net_view(&segments, input.support);
    let rustup_env = segments.iter().any(|segment| programs::sets_rustup_env(&segment.words));
    // NOTE: a remote shell, an ssh git URL or remote, and a git push run outside the
    // sandbox with the user's ssh agent and keys; a variable of the line, such as
    // `GIT_SSH_COMMAND` or `SSH_ASKPASS`, would choose the command that they run there.
    let ssh_env = segments.iter().any(|segment| programs::sets_ssh_env(&segment.words));
    let reach = input.facts.map_or(&[][..], |facts| &facts.reach_ports[..]);
    // NOTE: each exit looks up the facts of its paths, so a line of many paths looks
    // them up in maps, not in the lists of the daemon.
    let facts = input.facts.map(Facts::new);
    let facts = facts.as_ref();
    let mut found = Found::default();
    // NOTE: the first form of a path that the line makes decides, as a scan of a list
    // would.
    let mut made: HashMap<PathBuf, bool> = HashMap::new();
    // NOTE: the text of a part is shared, so a part with many targets is not copied for
    // each one.
    let mut writes: Vec<(PathBuf, Arc<str>)> = Vec::new();
    let mut fetch: Option<Ecosystem> = None;
    let mut linked: Vec<PathBuf> = Vec::new();
    let mut installs: Vec<(PathBuf, Vec<PathBuf>)> = Vec::new();
    for segment in &segments {
        let dir = if segment.after_cd { None } else { start.as_deref() };
        let at = |word: &str| resolve(word, dir, input.locations);
        let part: Arc<str> = Arc::from(part_text(segment));
        let assigned = segment.words.iter().any(|word| is_assignment(word));
        for redirect in &segment.redirects {
            let Some(path) = at(&redirect.target) else { continue };
            // NOTE: a redirection to a node of the sandbox's own `/dev`, such as
            // `2>/dev/null`, writes no file; one to a host device needs its grant. A
            // path through a node, such as `/dev/fd/3/x`, is a write that efr cannot
            // place, which the exit child runs.
            if programs::is_sandbox_device(&path) {
                continue;
            }
            if programs::is_host_device(&path) {
                found.push(predicted(programs::device_exit(path.clone()), &part));
            }
            let bare = match segment.words.as_slice() {
                [] => true,
                [only] => only == ":" || only == "true",
                _ => false,
            };
            if bare && !redirect.append && exists(facts, &path) {
                let targets = [Some(path.clone())];
                let asks = cover::path_asks(&targets);
                found.extend_from(destructive(
                    &envelope,
                    &part,
                    &targets,
                    &asks,
                    facts,
                    input.support,
                ));
            }
            made.entry(path.clone()).or_insert(false);
            writes.push((path, Arc::clone(&part)));
        }
        for (command, by_shell) in programs::placed_commands(&segment.words) {
            fetch = fetch.or_else(|| programs::package_fetch(command));
            let mount_view =
                input.support.mount_view && programs::runs_mount_view(command, by_shell);
            let rustup = command.first().is_some_and(|word| programs::base_name(word) == "rustup");
            // NOTE: the hosts behind the remote names of a git command (DP22); `None`
            // when no fact describes them, which keeps the line's own hosts only.
            let remote = remotes::remote_command(command)
                .filter(|_| !remotes::steers_git(&segment.words))
                .and_then(|remote| {
                    let git_dir = remotes::remote_dir(command, dir, input.locations)?;
                    let chosen = remotes::selected(&remote, &git_dir, input.facts)?;
                    Some((remote.kind, chosen))
                });
            let remote_hosts = |kind: ExitKind| -> Vec<String> {
                match &remote {
                    Some((RemoteUse::Push, chosen)) if kind == ExitKind::Upload => {
                        remotes::hosts(&remotes::urls(RemoteUse::Push, chosen))
                    }
                    Some((use_kind, chosen)) if kind == ExitKind::Host => {
                        remotes::hosts(&remotes::urls(*use_kind, chosen))
                    }
                    _ => Vec::new(),
                }
            };
            // NOTE: an ssh control socket is a logged-in session, and the session, not
            // the host of the line, decides where a command runs, so no host name on the
            // line can name it to the reviewer (OQS17).
            let control = control::makes_or_uses(command);
            for mut exit in programs::classify(command, input.support, input.hosts, reach) {
                // NOTE: each rule here only raises the approver: a guarded exit, such
                // as a publish on the same line, stays guarded.
                if control {
                    exit.approver = exit.approver.max(Approver::User);
                    exit.notes.push(control::CONTROL_NOTE.to_owned());
                }
                if exit.kind == ExitKind::Outside && rustup && rustup_env {
                    exit.approver = exit.approver.max(Approver::User);
                }
                if exit.kind == ExitKind::Outside && !exit.hosts.is_empty() && ssh_env {
                    exit.approver = exit.approver.max(Approver::User);
                }
                // NOTE: a read form of a systemd tool reads the filtered bus of its view
                // (phase E, [`views`]); every other bus form keeps its exit.
                if exit.bus_read && input.support.bus_proxy {
                    continue;
                }
                if exit.kind == ExitKind::Outside && mount_view {
                    continue;
                }
                if exit.kind == ExitKind::HostView && net_view {
                    continue;
                }
                if matches!(exit.kind, ExitKind::Host | ExitKind::Upload) {
                    let mut need = predicted(exit, &part);
                    for host in programs::line_hosts(command) {
                        if !need.hosts.contains(&host) {
                            need.hosts.push(host);
                        }
                    }
                    for host in remote_hosts(need.kind) {
                        if !need.hosts.contains(&host) {
                            need.hosts.push(host);
                        }
                    }
                    // NOTE: a git push whose hosts efr cannot tell, because its remote
                    // facts were dropped (`--git-dir`, `-c`, a `GIT_*` variable, a
                    // `cd` first) or name no host (a local path, a transport that efr
                    // does not read), would pass the naming rule with nothing to check;
                    // and a variable of the line can choose what it runs. With no facts
                    // at all (no sandbox in efrd) the rule of phase A stays.
                    if need.kind == ExitKind::Upload
                        && let Some(rest) = remotes::git_push(command)
                    {
                        if let Some(host) = programs::scp_url_host(rest) {
                            if !need.hosts.contains(&host) {
                                need.hosts.push(host);
                            }
                            // NOTE: the proxy carries no ssh.
                            if input.support.egress == Egress::Proxy {
                                add_grants(&mut need, vec![Grant::OpenNetwork]);
                            }
                        }
                        if (need.hosts.is_empty() && input.facts.is_some()) || ssh_env {
                            need.approver = need.approver.max(Approver::User);
                        }
                    }
                    // NOTE: a contained push reaches the hosts of its remote's push URLs.
                    if need.kind == ExitKind::Upload
                        && input.support.egress == Egress::Proxy
                        && let Some((RemoteUse::Push, chosen)) = &remote
                    {
                        let urls = remotes::urls(RemoteUse::Push, chosen);
                        add_grants(&mut need, remotes::grants(&urls, input.hosts));
                    }
                    found.push(need);
                    continue;
                }
                if exit.kind == ExitKind::Destructive {
                    let targets: Vec<Option<PathBuf>> = match programs::destructive_targets(command)
                    {
                        Some(words) => words.into_iter().map(at).collect(),
                        None => vec![git_dir(command, dir, input.locations)],
                    };
                    let asks = cover::program_asks(command, assigned, dir, input.locations, &at);
                    found.extend_from(destructive(
                        &envelope,
                        &part,
                        &targets,
                        &asks,
                        facts,
                        input.support,
                    ));
                    continue;
                }
                let mut need = predicted(exit, &part);
                if need.kind == ExitKind::Persistence {
                    persist::route(
                        &mut need,
                        command,
                        input.line,
                        &envelope,
                        facts,
                        input.support,
                        &at,
                    );
                }
                found.push(need);
            }
            if let Some((kind, chosen)) = &remote
                && *kind != RemoteUse::Push
                && input.support.egress == Egress::Proxy
            {
                found.extend_from(remotes::proxy_fetch_exit(*kind, chosen, input.hosts, &part));
            }
            installs.extend(persist::installs(command, &at));
            for (word, dir_kind) in programs::made_paths(command) {
                if let Some(path) = at(word) {
                    made.entry(path).or_insert(dir_kind);
                }
            }
            linked.extend(programs::link_paths(command).into_iter().filter_map(at));
            for word in programs::dd_targets(command)
                .into_iter()
                .chain(programs::sed_in_place_targets(command))
            {
                if let Some(path) = at(word) {
                    writes.push((path, Arc::clone(&part)));
                }
            }
            let operands = programs::recursive_rm_operands(command);
            let tracked = operands.iter().any(|word| {
                at(word).and_then(|path| facts?.tracked(&path)).is_none_or(|count| count > 0)
            });
            if tracked {
                let targets: Vec<Option<PathBuf>> = operands.into_iter().map(at).collect();
                let asks = cover::path_asks(&targets);
                found.extend_from(destructive(
                    &envelope,
                    &part,
                    &targets,
                    &asks,
                    facts,
                    input.support,
                ));
            }
        }
    }
    // NOTE: built at the first declared write, so a line with many of them resolves each
    // word once, not once for each write.
    let mut naming: Option<Naming<'_>> = None;
    let whole_line: Arc<str> = Arc::from(input.line);
    for PathAccess { path, access } in input.paths {
        let Some(path) = normalize(path).map(|path| input.locations.rehome(&path).into_owned())
        else {
            continue;
        };
        match access {
            Access::Write => {
                let naming = naming.get_or_insert_with(|| {
                    Naming::new(&segments, start.as_deref(), input.locations)
                });
                let part = naming.part(&path).unwrap_or_else(|| Arc::clone(&whole_line));
                writes.push((path, part));
            }
            Access::Read | Access::ReadTree => {
                if let Some(need) = read_exit(&envelope, &path, *access, ExitSource::Predicted) {
                    found.push(need);
                }
            }
        }
    }
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let cx = WriteFacts { facts, support: input.support, linked: &linked, installs: &installs };
    for (path, part) in writes {
        if !seen.insert(path.clone()) {
            continue;
        }
        let exit = envelope.write_exit(&path, facts, &made);
        if let Some(need) = write_need(&envelope, &cx, exit, &path, &part, ExitSource::Predicted) {
            found.push(need);
        }
    }
    let networked = found.needs.iter().any(|need| {
        matches!(
            need.kind,
            ExitKind::Host
                | ExitKind::HostView
                | ExitKind::Upload
                | ExitKind::Privilege
                | ExitKind::Outside
        )
    });
    // NOTE: a line whose every URL is a forwarded port of the conversation's jobs makes
    // no network use (DS43); a line with no URL keeps the flag's exit.
    let line_urls: Vec<(String, u16)> = segments
        .iter()
        .flat_map(|segment| programs::commands(&segment.words))
        .flat_map(programs::line_urls)
        .collect();
    let reach_only = !line_urls.is_empty()
        && line_urls.iter().all(|(host, port)| programs::reaches_job(reach, host, *port));
    if input.network && !networked && !reach_only && input.support.egress == Egress::None {
        let mut need = ExitNeed::new(ExitKind::Host, input.line, ExitSource::Predicted);
        need.grants = vec![Grant::OpenNetwork];
        for segment in &segments {
            for command in programs::commands(&segment.words) {
                for host in programs::line_hosts(command) {
                    if !need.hosts.contains(&host) {
                        need.hosts.push(host);
                    }
                }
            }
        }
        found.push(need);
    }
    if let Some(asked) = input.needs {
        let dir = start.as_deref();
        let cx = needs::NeedsContext { support: input.support, hosts: input.hosts, reach };
        for need in needs::exits(asked, &envelope, dir, facts, &cx).exits {
            found.push(need);
        }
    }
    let mut found = found.needs;
    // NOTE: the rule of the program words is the same for each `outside` exit of the
    // line, so the call finds it once.
    let mut words_approver: Option<Approver> = None;
    for need in &mut found {
        match need.kind {
            // NOTE: the stricter of the form's approver and the rule of the program
            // words, so a `rustup` form that must be named stays so.
            ExitKind::Outside => {
                let words = *words_approver
                    .get_or_insert_with(|| outside_approver(input, &envelope, &segments));
                need.approver = need.approver.max(words);
            }
            ExitKind::Host => need.package_fetch = fetch,
            ExitKind::Bus if need.grants.contains(&WHOLE_SESSION_BUS) => {
                whole_session_bus(need);
            }
            _ => {}
        }
    }
    named_targets(found, input.locations.home())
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
/// [`Declared::errors`]. A `host` exit of `needs.hosts` whose every host is a registry
/// of one package ecosystem ([`REGISTRY_HOSTS`]) names that ecosystem, for the
/// exception of the request rule. A `bus` exit of the whole session bus is guarded.
/// A missing fact counts as the stricter case: a target exists.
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
    let fetch = (!asked.network).then(|| registry(&asked.hosts)).flatten();
    for need in &mut found {
        match need.kind {
            ExitKind::Host => need.package_fetch = fetch,
            ExitKind::Bus if need.grants.contains(&WHOLE_SESSION_BUS) => whole_session_bus(need),
            _ => {}
        }
    }
    labels::apply(input.line, &mut found);
    Declared {
        exits: named_targets(found, input.locations.home()),
        views: outcome.views,
        errors: outcome.errors,
    }
}

/// The package ecosystem whose registries are every host of `hosts`, words of
/// `needs.hosts` (efr's r014 plan, 3.7), or `None` when there is no host, a word is no
/// host, or the hosts are not all of one ecosystem.
fn registry(hosts: &[String]) -> Option<Ecosystem> {
    let mut hosts = hosts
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
    let cx = WriteFacts { facts, support: input.support, linked: &[], installs: &[] };
    let start = input.command_dir.and_then(normalize);
    let segments = scan::scan(input.line);
    let mut naming = Naming::new(&segments, start.as_deref(), input.locations);
    let whole_line: Arc<str> = Arc::from(input.line);
    let made = HashMap::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut found = Vec::new();
    for path in writes {
        if !seen.insert(path.clone()) {
            continue;
        }
        let part = naming.part(&path).unwrap_or_else(|| Arc::clone(&whole_line));
        let exit = envelope.write_exit(&path, facts, &made);
        found.extend(write_need(&envelope, &cx, exit, &path, &part, ExitSource::Predicted));
    }
    named_targets(found, input.locations.home())
}

/// The notes for the model about the hosts of the call's `needs` that the sandbox
/// reaches with no grant: a forwarded port of a job, and under efr's proxy a host that
/// the allow list holds or the user's config denies (spec 7.3, DP21). A need that efr
/// cannot use is an error of [`exits`], not a note.
pub fn notes(input: &ExitInput<'_>) -> Vec<String> {
    let reach = input.facts.map_or(&[][..], |facts| &facts.reach_ports[..]);
    let cx = needs::NeedsContext { support: input.support, hosts: input.hosts, reach };
    input.needs.map(|asked| needs::host_notes(asked, &cx)).unwrap_or_default()
}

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

/// The views of the host that the shell call of `input` gets with no exit, no
/// classifier and no question.
///
/// - `Grant::NetView` (phase D1) for a line that only reads the host's network, such as
///   `ss -tln | grep 8080` or `cat /proc/net/dev`, on a machine that runs NetView calls
///   ([`AutoSupport::netview`]). [`predict`] then finds no `host_view` exit for it. The
///   launch drops the view beside any grant other than `write` and `unmask`, and the
///   NetView call's seccomp profile and Landlock rights hold whatever code it runs.
/// - `Grant::BusFilter` of a bus (phase E) for a line with at least one simple command,
///   in any place of the line, that is a read form of a systemd tool on that bus, such
///   as `systemctl --failed` or `loginctl list-sessions`, on a machine that runs the
///   filtered bus proxy ([`AutoSupport::bus_proxy`]). [`predict`] then finds no `bus`
///   exit for that command; every other bus form of the line keeps its exit. The
///   proxy's rules hold whatever the line runs: the rule is a fit, not a security layer.
///
/// The bus views come after the network view, and the launch never joins the two.
pub fn views(input: &ExitInput<'_>) -> Vec<Grant> {
    let segments = scan::scan(input.line);
    let mut grants = view::grants(&segments, input.support);
    grants.extend(view::bus_grants(&segments, input.support));
    grants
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

/// Who approves an `outside` exit of `input` (spec 9.1): the user when a program word of
/// the line, or a program that a wrapper runs, changed in this turn or lies in a real
/// write root, so that code the sandbox wrote never gets the user's full rights; the
/// user too when a fact about a program word is missing. The user also when the line
/// runs an interpreter on code that efr cannot read (`python3 -c`, `sh -c`, a script):
/// such code can edit a floor file or read a masked file with no name, no backup and no
/// exit of its own. Else the classifier. A cache overlay and the private tmp are no
/// real write root: the sandbox never writes the real files there.
///
/// `segments` is the lenient split of the line.
fn outside_approver(
    input: &ExitInput<'_>,
    envelope: &Envelope<'_>,
    segments: &[Segment],
) -> Approver {
    let Some(facts) = input.facts else {
        return Approver::User;
    };
    let unread = segments.iter().any(|segment| {
        programs::commands(&segment.words).into_iter().any(programs::runs_interpreter)
    });
    if unread {
        return Approver::User;
    }
    let request = fact_requests(input.line, input.command_dir, input.locations);
    let builtins: HashSet<&str> = request.builtins.iter().map(String::as_str).collect();
    // NOTE: the first fact of a word decides, as a scan of the list would.
    let mut known: HashMap<&str, (Option<&Path>, bool)> = HashMap::new();
    for (word, path, changed) in &facts.programs {
        known.entry(word.as_str()).or_insert((path.as_deref(), *changed));
    }
    let trusted =
        request.programs.iter().filter(|word| !builtins.contains(word.as_str())).all(|word| {
            match known.get(word.as_str()) {
                None | Some((_, true)) => false,
                Some((Some(path), false)) => {
                    normalize(path).is_some_and(|path| !envelope.in_real_root(&path))
                }
                Some((None, false)) => true,
            }
        });
    if trusted { Approver::Classifier } else { Approver::User }
}

/// The `destructive` exit of the simple command `part`, whose paths are `targets` (spec
/// 9.1): the classifier judges it only when efr knows every path and each lies in a
/// real write root; else only the user approves it.
///
/// `None` when the turn's snapshot covers every ask of `asks` and the machine has undo
/// with `sandbox.ask_destructive = "unless_undoable"` ([`AutoSupport::undo`]): `efr undo`
/// brings back what the part destroys, so it runs with no review (spec 10.7). Only this
/// exit goes; every other exit of the line keeps its route.
fn destructive(
    envelope: &Envelope<'_>,
    part: &Arc<str>,
    targets: &[Option<PathBuf>],
    asks: &[CoverAsk],
    facts: Option<&Facts<'_>>,
    support: &AutoSupport,
) -> Option<ExitNeed> {
    if cover::covers_all(asks, envelope, facts, support) {
        return None;
    }
    let mut need = ExitNeed::new(ExitKind::Destructive, Arc::clone(part), ExitSource::Predicted);
    let known = !targets.is_empty()
        && targets
            .iter()
            .all(|target| target.as_ref().is_some_and(|path| envelope.in_real_root(path)));
    need.approver = if known { Approver::Classifier } else { Approver::User };
    Some(need)
}

/// The repository that a `git` command of `words` works on: the directory of its `-C`
/// options before the subcommand, each relative to the one before as git takes them, or
/// the directory the command runs in. `None` when a `-C` or `dir` is not known.
fn git_dir(words: &[String], dir: Option<&Path>, locations: &Locations) -> Option<PathBuf> {
    let args = words.get(1..).unwrap_or_default();
    let mut cwd = dir.map(Path::to_path_buf);
    for global in command::git::exact(args).globals.iter().filter(|global| global.is("-C")) {
        // NOTE: git ignores an empty `-C`.
        match global.value(args) {
            Some("") => {}
            Some(value) => cwd = Some(resolve(value, cwd.as_deref(), locations)?),
            None => return None,
        }
    }
    cwd
}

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
/// [`remotes`](Self::remotes) for a call that names hosts. [`fact_requests`] is the
/// older read of the line, which nothing calls now; step 7 of efr's r014 plan deletes
/// it and the fields that only it fills.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct FactRequest {
    /// Paths whose kind a fact gives: the targets that the line writes or makes
    /// (redirections, `dd of=`, `sed -i`, `tee`, `touch`, `mkdir`), each operand of
    /// `rm -r`, and the paths of `needs.write` ([`FactRequest::with_needs`]). The daemon
    /// adds the declared write paths and the parents of each target up to the first one
    /// that exists.
    pub targets: Vec<PathBuf>,
    /// The directories of `rm -r` whose tracked files a fact counts.
    pub tracked: Vec<PathBuf>,
    /// The program words of the line, each once, also behind wrappers such as `env`
    /// and `sudo`; a word that only the shell can read is left out.
    pub programs: Vec<String>,
    /// The words of [`programs`](Self::programs) that the shell runs itself in every
    /// place of the line: a builtin or a reserved word of zsh, such as `:`, `cd` or
    /// `printf`, where the shell finds the program. Such a word leads to no file, even
    /// when the `PATH` has one of its name. Behind `env`, `sudo` or `find -exec` only a
    /// file runs, so a word there is not here.
    pub builtins: Vec<String>,
    /// What the daemon must say efr holds before the call, so that `efr undo` can
    /// bring it back (phase B, efr's auto spec 10.7 and 10.8). The answers go to
    /// [`CallFacts::covered`]; an ask with no answer is never covered.
    ///
    /// For a destructive part of the line: a [`CoverAsk::Path`] for each target
    /// (`rm -r`, `dd of=`, `truncate`, `: >`, `find -delete`), or the tracked files,
    /// untracked files, refs or stash of the repository of a `git` command, whose
    /// directory the ask names; the daemon finds the root of its work tree. A form that
    /// undo never brings back (`shred`, `git clean -x`, `git reflog expire`,
    /// `git gc --prune`) asks nothing. For each path that the line writes: the
    /// [`CoverAsk::Home`] and [`CoverAsk::HomeDir`] asks of the home store, also for
    /// its parent dir ([`FactRequest::with_writes`] adds the declared write paths). The
    /// engine reads the `Home` and `HomeDir` asks only for a write outside the snapshot
    /// roots, so the daemon may answer one inside a root with no work. For a named
    /// persistence form (plan PB19, PB20): a [`CoverAsk::UnitLinks`] for each unit of
    /// `systemctl --user enable` and the like, [`CoverAsk::CronTable`] for a `crontab`
    /// form that replaces or removes the crontab, [`CoverAsk::Linger`] for `loginctl
    /// enable-linger` and `disable-linger`.
    pub covers: Vec<CoverAsk>,
    /// The files whose bytes a persistence form of the line installs (phase B, plan
    /// PB19a): the unit files of `systemctl --user enable` and the like, the file of
    /// `crontab <file>`, the sources of a `cp` or `ln` into a floor. The answers go to
    /// [`CallFacts::sources`]; the daemon never reads a mask or a secret for them.
    pub sources: Vec<Source>,
    /// The directories whose git remotes a fact gives (phase D2, DP22): efrd names the
    /// turn's project for a call with `needs.hosts`, so the request rule knows a host
    /// of the project's own remotes. The answers go to [`CallFacts::remotes`].
    pub remotes: Vec<PathBuf>,
    /// The paths whose real path, after every link, a fact gives (phase E): each path
    /// that the line writes below the home directory and each of its parents below the
    /// home directory (a write grant binds the target or its nearest existing parent),
    /// the same for each path of `needs.write` ([`FactRequest::with_needs`]) and each
    /// declared write path ([`FactRequest::with_writes`]), and each socket of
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
/// first, without the assignments before it, the commands of its substitutions
/// included: what a rule that asks or denies reads in a line that
/// [`command::analyze`](crate::command::analyze) cannot split (OQL9). A substitution or
/// an expansion stands in its word as [`OPAQUE`].
pub(crate) fn lenient_commands(line: &str) -> Vec<Vec<String>> {
    scan::scan(line)
        .into_iter()
        .filter_map(|mut segment| {
            let at = segment.words.iter().position(|word| !is_assignment(word))?;
            Some(segment.words.split_off(at))
        })
        .collect()
}

/// The facts that [`predict`] reads for `line`, which starts in `command_dir`: the
/// same lenient split, so every path it asks about is here.
pub fn fact_requests(line: &str, command_dir: Option<&Path>, locations: &Locations) -> FactRequest {
    let start = command_dir.and_then(normalize);
    let mut request = FactRequest::default();
    let mut seen = Seen::default();
    // The program words in a place where only a file runs.
    let mut files: HashSet<String> = HashSet::new();
    let home = locations.home();
    // NOTE: the turn's project is not known here; the dir of the line stands in for
    // it, so a copy into an agent config there asks for its source too. A source too
    // many costs one small read.
    let envelope = Envelope::new(locations, start.as_deref(), None);
    let mut covers: Vec<CoverAsk> = Vec::new();
    for segment in scan::scan(line) {
        let dir = if segment.after_cd { None } else { start.as_deref() };
        let at = |word: &str| resolve(word, dir, locations);
        // NOTE: a node of the sandbox's own `/dev` is no exit, whatever the host has,
        // and a path through one leads where the daemon cannot look.
        let written_at = |word: &str| {
            at(word).filter(|path| {
                !programs::is_sandbox_device(path) && !programs::through_open_file(path)
            })
        };
        let assigned = segment.words.iter().any(|word| is_assignment(word));
        let bare = match segment.words.as_slice() {
            [] => true,
            [only] => only == ":" || only == "true",
            _ => false,
        };
        for redirect in &segment.redirects {
            if let Some(path) = written_at(&redirect.target) {
                if bare && !redirect.append {
                    covers.extend(cover::path_asks(&[Some(path.clone())]));
                }
                covers.extend(cover::write_asks(&path, home));
                add_real_paths(&mut request.real_paths, &mut seen.real_paths, &path, home);
                once(&mut request.targets, &mut seen.targets, path);
            }
        }
        for (command, by_shell) in programs::placed_commands(&segment.words) {
            let destroys =
                programs::classify(command, &AutoSupport::default(), &HostList::default(), &[])
                    .iter()
                    .any(|found| found.kind == ExitKind::Destructive);
            if destroys {
                covers.extend(cover::program_asks(command, assigned, dir, locations, &at));
            }
            covers.extend(persist::covers(command));
            if remotes::remote_command(command).is_some()
                && !remotes::steers_git(&segment.words)
                && let Some(git_dir) = remotes::remote_dir(command, dir, locations)
            {
                once(&mut request.remotes, &mut seen.remotes, git_dir);
            }
            for source in persist::sources(command, &envelope, &at) {
                once(&mut request.sources, &mut seen.sources, source);
            }
            if let Some(program) = command.first()
                && !program.contains([OPAQUE, '$'])
            {
                once(&mut request.programs, &mut seen.programs, program.clone());
                if by_shell && programs::is_shell_word(program) {
                    once(&mut request.builtins, &mut seen.builtins, program.clone());
                } else if !files.contains(program) {
                    files.insert(program.clone());
                }
            }
            let written = programs::made_paths(command)
                .into_iter()
                .map(|(word, _)| word)
                .chain(programs::dd_targets(command))
                .chain(programs::sed_in_place_targets(command));
            for word in written {
                if let Some(path) = written_at(word) {
                    covers.extend(cover::write_asks(&path, home));
                    add_real_paths(&mut request.real_paths, &mut seen.real_paths, &path, home);
                    once(&mut request.targets, &mut seen.targets, path);
                }
            }
            let operands = programs::recursive_rm_operands(command);
            let removed: Vec<Option<PathBuf>> = operands.iter().map(|word| at(word)).collect();
            covers.extend(cover::path_asks(&removed));
            for path in removed.into_iter().flatten() {
                covers.extend(cover::write_asks(&path, home));
                once(&mut request.targets, &mut seen.targets, path.clone());
                once(&mut request.tracked, &mut seen.tracked, path);
            }
        }
    }
    request.add_covers(covers);
    // NOTE: a word that runs as a file in one place of the line resolves as a file, so
    // the question shows that file and whether the sandbox wrote it.
    request.builtins.retain(|word| !files.contains(word));
    request
}

impl FactRequest {
    /// Adds the paths of `needs.write`, resolved as [`predict`] resolves them. Without
    /// a fact, a missing target counts as an existing file, and a grant that binds only
    /// that file cannot start.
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
                once(&mut self.real_paths, &mut real, path);
            }
        }
        self
    }

    /// Adds the asks of the home store for each declared write path of a shell call
    /// (`writes`), as [`fact_requests`] adds them for the paths that the line names
    /// (phase B).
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
    /// nothing: the one-command rule refuses it.
    #[must_use]
    pub fn with_programs(mut self, line: &str) -> Self {
        let Ok(commands) = command::analyze_with_redirects(line) else { return self };
        let mut programs: HashSet<String> = self.programs.iter().cloned().collect();
        let mut builtins: HashSet<String> = self.builtins.iter().cloned().collect();
        // The program words in a place where only a file runs.
        let mut files: HashSet<&str> = HashSet::new();
        for simple in &commands {
            for (words, by_shell) in programs::placed_commands(&simple.words) {
                let Some(program) = words.first().filter(|word| !word.contains('$')) else {
                    continue;
                };
                once(&mut self.programs, &mut programs, program.clone());
                if by_shell && programs::is_shell_word(program) {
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

/// The items that the lists of a [`FactRequest`] being built hold, so that each list
/// gets each item once without a scan of the list: a line of many paths stays linear.
#[derive(Default)]
struct Seen {
    targets: HashSet<PathBuf>,
    tracked: HashSet<PathBuf>,
    programs: HashSet<String>,
    builtins: HashSet<String>,
    sources: HashSet<Source>,
    remotes: HashSet<PathBuf>,
    real_paths: HashSet<PathBuf>,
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
/// of the path: the snapshot inside the turn's project and `$SCRATCH`, else the home
/// store. The daemon still adds the kinds of the paths and their parents to `targets`.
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
    /// Adds `need` as [`Found::push`] does, when there is one.
    fn extend_from(&mut self, need: Option<ExitNeed>) {
        if let Some(need) = need {
            self.push(need);
        }
    }

    /// Adds `need`, or merges it into a known exit of the same kind, grants and target:
    /// the stricter approver of the two wins, and the names and hosts of both stay.
    ///
    /// A guarded need ([`Approver::Guarded`]) merges only with a guarded need of the
    /// same names. So the names of a plain upload never name a publish of the same
    /// line: "push" must not let `git push && npm publish` through, and `cargo yank`
    /// must not name `cargo publish`.
    fn push(&mut self, need: ExitNeed) {
        let guard = (need.approver == Approver::Guarded).then(|| need.names.clone());
        let key = (need.kind, need.grants.clone(), need.target.clone(), guard);
        let known = match self.known.get(&key) {
            Some(at) => self.needs.get_mut(*at),
            None => None,
        };
        match known {
            Some(known) => {
                // NOTE: two named persistence forms of one line, such as a unit change and
                // a crontab, are one exit; a message that names one of them must not
                // send the other to the classifier.
                let both_named = known.approver == Approver::ClassifierWhenNamed
                    && need.approver == Approver::ClassifierWhenNamed;
                if known.kind == ExitKind::Persistence && both_named && known.names != need.names {
                    known.approver = Approver::User;
                }
                known.approver = known.approver.max(need.approver);
                // NOTE: one form that must run outside makes the merged exit run outside.
                known.contained &= need.contained;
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
                // NOTE: the one exit copies what both forms copy, and it is covered only
                // when both are.
                for ask in need.copies {
                    if !known.copies.contains(&ask) {
                        known.copies.push(ask);
                    }
                }
                known.installs.extend(need.installs);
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

/// Adds each of `grants` to `need` once. The host's network holds every host, so a
/// host grant beside it goes.
fn add_grants(need: &mut ExitNeed, grants: Vec<Grant>) {
    for grant in grants {
        if !need.grants.contains(&grant) {
            need.grants.push(grant);
        }
    }
    if need.grants.contains(&Grant::OpenNetwork) {
        need.grants.retain(|grant| !matches!(grant, Grant::Host { .. }));
    }
}

/// The predicted exit of the simple command `part` that a program table found.
fn predicted(exit: programs::Found, part: &Arc<str>) -> ExitNeed {
    let mut need = ExitNeed::new(exit.kind, Arc::clone(part), ExitSource::Predicted);
    need.grants = exit.grants;
    need.target = exit.target;
    need.approver = exit.approver;
    need.names = exit.names;
    need.hosts = exit.hosts;
    need.notes = exit.notes;
    need.contained = exit.contained;
    need
}

/// What the exit of a write needs beyond its path: the daemon's facts, the machine's
/// support, the paths that the line makes as symbolic links, and what a `cp` or `ln`
/// of the line puts where (destination, sources).
pub(super) struct WriteFacts<'a, 'f> {
    pub(super) facts: Option<&'a Facts<'f>>,
    pub(super) support: &'a AutoSupport,
    pub(super) linked: &'a [PathBuf],
    pub(super) installs: &'a [(PathBuf, Vec<PathBuf>)],
}

/// The `write` exit, or another kind, of a write of `path` that `exit` describes.
///
/// The classifier judges every `write`, also one that runs in the exit child (spec
/// 9.1); an `above_root` write goes to it only for one path that holds nothing that
/// only the user may risk ([`Envelope::above_root_approver`]), and a floor file edit
/// only when a user message names it and efrd keeps a backup
/// ([`Envelope::floor_edit`]).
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
        ExitKind::Write | ExitKind::SyncedWrite if exit.bind != WriteBind::ExitChild => {
            need.grants = match &exit.bind {
                WriteBind::Parent(dir) | WriteBind::MakeFirstDir(dir) => {
                    vec![Grant::Write { path: dir.clone() }]
                }
                _ => vec![Grant::Write { path: path.to_path_buf() }],
            };
            if exit.kind == ExitKind::Write {
                need.approver = Approver::Classifier;
            }
            need.bind = Some(exit.bind);
        }
        ExitKind::Write => {
            need.approver = Approver::Classifier;
            need.bind = Some(exit.bind);
        }
        ExitKind::AboveRoot => need.approver = envelope.above_root_approver(path),
        ExitKind::Persistence => {
            let linked = cx.linked.iter().any(|link| link == path);
            let from: Vec<Source> = cx
                .installs
                .iter()
                .filter(|(dest, _)| dest == path)
                .flat_map(|(_, sources)| sources.iter().cloned().map(Source::File))
                .collect();
            let from = (!from.is_empty()).then_some(from.as_slice());
            envelope.floor_edit(&mut need, cx.facts, cx.support, linked, from);
        }
        _ => {}
    }
    set_copies(&mut need, cx.facts, cx.support);
    Some(need)
}

/// True when a fact says `path` exists, or none says.
fn exists(facts: Option<&Facts<'_>>, path: &Path) -> bool {
    facts.and_then(|facts| facts.target(path)).is_none_or(|kind| kind.is_some())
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

/// True when a simple command of `line` runs the zsh function `df` or `findmnt` of the
/// mount view: by its bare name, where the shell itself finds the program, such as
/// `df -h` or `time findmnt`. efrd then gives the call a snapshot of the host's mounts.
/// A path or a wrapper, such as `/bin/df` or `watch -n 5 df -h`, runs the file, which
/// reads no snapshot; [`predict`] gives that line an `outside` exit.
pub fn mount_view_line(line: &str) -> bool {
    scan::scan(line).iter().any(|segment| {
        programs::placed_commands(&segment.words)
            .into_iter()
            .any(|(command, by_shell)| programs::runs_mount_view(command, by_shell))
    })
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
/// The words of the exit status (`status_words_as_literals`), such as `$?` in
/// `git push; echo "exit=$?"`, read as the number that they always are.
/// The answer is the text for the model; the call gets no question.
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
    let commands = match command::analyze_with_redirects(&status_words_as_literals(line)) {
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

/// `line` with each exact word of an exit status replaced by `0`: `$?`, `$status`,
/// `$pipestatus`, `$PIPESTATUS`, and each of these three names with a subscript of
/// literal digits, braced or not, such as `${pipestatus[1]}` or `$pipestatus[2]`. Such a
/// word is a number: it hides no program and no path, so the one-command rule reads it
/// as a literal. Any other expansion stays, such as `${pipestatus[$(id)]}`, `$HOME` or
/// `${(e)x}`, in which zsh can run code.
fn status_words_as_literals(line: &str) -> std::borrow::Cow<'_, str> {
    if !line.contains('$') {
        return std::borrow::Cow::Borrowed(line);
    }
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at] == b'$'
            && let Some(len) = status_word_len(&line[at..])
        {
            out.push('0');
            at += len;
            continue;
        }
        // NOTE: a `$` and every name byte are ASCII, so `at` moves by whole chars.
        let ch = line[at..].chars().next().unwrap_or_default();
        out.push(ch);
        at += ch.len_utf8();
    }
    std::borrow::Cow::Owned(out)
}

/// The length of the exit status word at the start of `text`, which starts with `$`, or
/// `None` when it is no such word ([`status_words_as_literals`]).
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
