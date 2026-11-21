//! The five path classes and the locations that define them.
//!
//! The engine judges a call by the paths that it touches, never by the shell's working
//! directory: a shell in `~` must not make every file in `~` writable. Classification
//! is lexical. `.` and `..` are resolved by name and nothing is read from the disk, so
//! the caller (the tool) resolves symbolic links before it declares a path. A home
//! directory reached through a link therefore arrives in its resolved form, and
//! [`Locations`] knows every form of it.

use std::borrow::Cow;
use std::collections::BTreeMap;
use std::fmt;
use std::path::{Component, Path, PathBuf};

use efr_protocol::ProjectId;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::exits::Rebuild;
use crate::{FloorGroup, PermissionsError};

/// Where a path lives, which sets how freely a call may use it.
///
/// | Class | Examples | Read | Write |
/// |---|---|---|---|
/// | `Scratch` | the conversation's `$SCRATCH` | free | free |
/// | `UserConfig` | `~/.config`, `~/.zshrc`, other dot entries in `~`, a repository's `.git` in `~` or `$SCRATCH` | free | approval |
/// | `UserData` | `~/Documents`, `~/p`, `~/.local/share`, `~/.cache` | free | approval, or free inside the turn's registered project |
/// | `System` | everything outside `~`: `/etc`, `/usr`, `/srv` | free | approval |
/// | `Secrets` | `~/.ssh`, `~/.gnupg`, password stores, credential files such as `~/.aws/credentials`, the daemon's `secrets/` | denied | denied |
///
/// The enum is deliberately exhaustive: a new class must make every consumer decide
/// what it means, instead of falling into a wildcard arm.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum PathClass {
    /// The conversation's own `$SCRATCH` directory.
    Scratch,
    /// The user's configuration: dot entries in `~`, the configured config roots, and
    /// the `.git` of a repository that would otherwise be user data or scratch, whose
    /// config names programs that git runs.
    UserConfig,
    /// The user's files: everything else in `~`.
    UserData,
    /// Everything outside `~`.
    System,
    /// Keys, password stores and credentials. The default policy denies them.
    Secrets,
}

impl PathClass {
    /// Every class, from the freest to the most guarded.
    pub const ALL: [PathClass; 5] = [
        PathClass::Scratch,
        PathClass::UserConfig,
        PathClass::UserData,
        PathClass::System,
        PathClass::Secrets,
    ];

    /// The name of the class in a policy file, such as `user_config`.
    pub const fn as_str(self) -> &'static str {
        match self {
            PathClass::Scratch => "scratch",
            PathClass::UserConfig => "user_config",
            PathClass::UserData => "user_data",
            PathClass::System => "system",
            PathClass::Secrets => "secrets",
        }
    }
}

/// Words for messages to the user and the model, such as `user config`.
impl fmt::Display for PathClass {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            PathClass::Scratch => "scratch",
            PathClass::UserConfig => "user config",
            PathClass::UserData => "user data",
            PathClass::System => "system",
            PathClass::Secrets => "secrets",
        })
    }
}

/// Secret locations relative to the home directory. Checked before every other class,
/// so `~/.local/share/keyrings` is a secret although `~/.local/share` is user data.
/// Besides keys and password stores, the files where common tools keep credentials:
/// read freely as user config, they would go to the model provider with the turn.
const HOME_SECRETS: &[&str] = &[
    ".ssh",
    ".gnupg",
    ".password-store",
    ".local/share/keyrings",
    ".netrc",
    // Cloud, container and cluster credentials.
    ".aws/credentials",
    ".aws/sso/cache",
    ".azure",
    ".config/gcloud",
    ".docker/config.json",
    ".kube/config",
    // Tokens of developer tools and package registries.
    ".codex/auth.json",
    ".git-credentials",
    ".config/git/credentials",
    ".config/gh/hosts.yml",
    // Other GitHub tokens: hub's `oauth_token`, Copilot's token files and the plain
    // store of Git Credential Manager. github.com is open in the sandbox when gh's
    // helper is safe, so they must stay hidden in every mode.
    ".config/hub",
    ".config/github-copilot",
    ".gcm",
    ".npmrc",
    ".config/npm/npmrc",
    ".config/pnpm/rc",
    ".pypirc",
    ".config/pypoetry/auth.toml",
    ".config/composer/auth.json",
    ".cargo/credentials",
    ".cargo/credentials.toml",
    ".gem/credentials",
    ".vault-token",
    ".terraform.d/credentials.tfrc.json",
];

/// Secret locations outside the home directory.
const SYSTEM_SECRETS: &[&str] = &["/etc/shadow", "/etc/gshadow"];

/// Entries of a process directory under `/proc` that expose its environment, its
/// memory, its open files or its view of the file system. Reading through them would
/// bypass every other class: `/proc/self/root/home/u/.ssh/id_ed25519` is the key, and
/// `/proc/self/environ` holds the tokens that `env` would print.
const PROC_SECRETS: &[&str] = &["environ", "root", "cwd", "fd", "map_files", "mem"];

/// Dot entries of the home directory that hold data, not configuration.
const HOME_DATA: &[&str] = &[".local/share", ".local/state", ".cache"];

/// The machine facts that classification needs: the home directory in every form it
/// has, extra secret and configuration roots, and the roots of the registered projects.
///
/// The daemon builds this from its directories and the project registry, and builds a
/// new [`Engine`](crate::Engine) when the registry changes. Every path is stored in its
/// lexical normal form.
///
/// Tools resolve symbolic links before they declare a path, so when `/home` links to
/// `/var/home`, a tool declares `/var/home/u/.ssh/id_ed25519` and never
/// `/home/u/.ssh/id_ed25519`. The daemon therefore passes `efr_scope::Home::path()` to
/// [`Locations::new`] and `efr_scope::Home::canonical()` to
/// [`Locations::with_home_alias`]. A path under an alias is classified as the same path
/// under the home directory, and a root under an alias is stored that way, so every
/// check compares one form. A root outside the home directory whose resolved form
/// differs is added in both forms.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Locations {
    home: PathBuf,
    home_aliases: Vec<PathBuf>,
    secret_roots: Vec<PathBuf>,
    /// The secret roots that no rule opens; each is in `secret_roots` too.
    sealed_roots: Vec<PathBuf>,
    /// The roots that no tool may write and no rule opens for writing, such as efr's
    /// config directory. Reading them follows the rules of their class.
    write_sealed_roots: Vec<PathBuf>,
    user_config_roots: Vec<PathBuf>,
    projects: BTreeMap<ProjectId, PathBuf>,
    /// The write roots of a contained call besides the turn's project and `$SCRATCH`.
    envelope_roots: Vec<PathBuf>,
    /// The envelope roots whose writes stay private to the conversation: the private
    /// tmp and the cache overlays. Each is in `envelope_roots` too.
    private_roots: Vec<PathBuf>,
    /// The private roots that are tool caches, which a tool can fill again.
    cache_roots: Vec<PathBuf>,
    /// The names of dirs that a build makes again (`sandbox.rebuildable`), which count
    /// only below a registered project root.
    rebuildable_names: Vec<String>,
    /// efr's trash.
    trash_roots: Vec<PathBuf>,
    /// Folders that a sync service copies off the machine.
    synced_roots: Vec<PathBuf>,
    /// Paths that run code later outside the sandbox, besides the built-in table.
    floor_roots: Vec<AddedFloor>,
    /// Paths that a contained call reads as empty, besides the built-in table.
    mask_roots: Vec<PathBuf>,
    /// The sockets of the user's credential agents that the daemon knows from the
    /// environment, such as `$SSH_AUTH_SOCK`.
    credential_sockets: Vec<PathBuf>,
    /// The `ControlPath` patterns of the user's ssh config, with `~` expanded: an ssh
    /// control socket there is a logged-in session (OQS17).
    ssh_control_paths: Vec<String>,
    /// The sockets of the user's session bus that the daemon knows from the
    /// environment, such as the `unix:path=` of `$DBUS_SESSION_BUS_ADDRESS`, besides
    /// `/run/user/<uid>/bus`.
    session_buses: Vec<PathBuf>,
    /// efr's own programs: efrd, efr and the launcher with its copy.
    efr_binaries: Vec<PathBuf>,
    /// efr's runtime, data and state roots, each with the places below it that a tool
    /// may still write.
    efr_roots: Vec<EfrRoot>,
}

impl Locations {
    /// Locations for a user whose home directory is `home`.
    ///
    /// Fails when `home` is relative, or when it is `/`, which would make every path on
    /// the machine user data.
    pub fn new(home: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let home = absolute(home.into())?;
        if home.parent().is_none() {
            return Err(PermissionsError::HomeIsRoot);
        }
        Ok(Locations {
            home,
            home_aliases: Vec::new(),
            secret_roots: Vec::new(),
            sealed_roots: Vec::new(),
            write_sealed_roots: Vec::new(),
            user_config_roots: Vec::new(),
            projects: BTreeMap::new(),
            envelope_roots: Vec::new(),
            private_roots: Vec::new(),
            cache_roots: Vec::new(),
            rebuildable_names: Vec::new(),
            trash_roots: Vec::new(),
            synced_roots: Vec::new(),
            floor_roots: Vec::new(),
            mask_roots: Vec::new(),
            credential_sockets: Vec::new(),
            ssh_control_paths: Vec::new(),
            session_buses: Vec::new(),
            efr_binaries: Vec::new(),
            efr_roots: Vec::new(),
        })
    }

    /// Adds another form of the home directory, such as its form with symbolic links
    /// resolved, so that a path a tool resolved through the link is classified like the
    /// same path under the home directory.
    ///
    /// An alias equal to the home directory changes nothing. Fails when `alias` is
    /// relative or `/`, or when it lies inside or above the home directory or another
    /// alias: then one form of a path would sit inside another, and `/home` as an alias
    /// of `/home/u` would make every user's files on the machine this user's.
    pub fn with_home_alias(mut self, alias: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let alias = absolute(alias.into())?;
        if alias.parent().is_none() {
            return Err(PermissionsError::HomeIsRoot);
        }
        if self.home_forms().any(|form| *form == alias) {
            return Ok(self);
        }
        if self.home_forms().any(|form| form.starts_with(&alias) || alias.starts_with(form)) {
            return Err(PermissionsError::HomeAliasOverlaps { alias });
        }
        self.home_aliases.push(alias);
        // NOTE: a root added before the alias may be in the alias's form. Rewriting the
        // roots now keeps the order of the builder calls from mattering.
        let Locations {
            home,
            home_aliases,
            secret_roots,
            sealed_roots,
            write_sealed_roots,
            user_config_roots,
            projects,
            envelope_roots,
            private_roots,
            cache_roots,
            rebuildable_names: _,
            trash_roots,
            synced_roots,
            floor_roots,
            mask_roots,
            credential_sockets,
            ssh_control_paths: _,
            session_buses,
            efr_binaries,
            efr_roots,
        } = &mut self;
        let efr_roots = efr_roots
            .iter_mut()
            .flat_map(|efr| std::iter::once(&mut efr.root).chain(efr.open.iter_mut()));
        let roots = secret_roots
            .iter_mut()
            .chain(sealed_roots)
            .chain(write_sealed_roots)
            .chain(user_config_roots)
            .chain(envelope_roots)
            .chain(private_roots)
            .chain(cache_roots)
            .chain(trash_roots)
            .chain(synced_roots)
            .chain(
                floor_roots
                    .iter_mut()
                    .flat_map(|floor| std::iter::once(&mut floor.root).chain(floor.link.as_mut())),
            )
            .chain(mask_roots)
            .chain(credential_sockets)
            .chain(session_buses)
            .chain(efr_binaries)
            .chain(efr_roots);
        for root in roots.chain(projects.values_mut()) {
            if let Cow::Owned(rehomed) = rehome(home, home_aliases, root) {
                *root = rehomed;
            }
        }
        Ok(self)
    }

    /// Adds a directory or file whose contents are secret, such as the daemon's
    /// `secrets/` directory.
    pub fn with_secret_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.secret_roots.push(root);
        Ok(self)
    }

    /// Adds a directory or file whose contents are secret and that no rule opens, not
    /// even the user's: the daemon's own `secrets/`, whose tokens would let whoever
    /// reads them act as the user at the model provider.
    pub fn with_sealed_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.secret_roots.push(root.clone());
        self.sealed_roots.push(root);
        Ok(self)
    }

    /// Adds a directory or file that no tool may write and no rule opens for writing,
    /// not even the user's: efr's config directory, and the real file or directory
    /// behind each symbolic link in it, such as a `config.toml` in a dotfiles
    /// repository. The config sets the permission rules and the project registry there
    /// defines the project that the `auto` mode trusts, so only the user, or the
    /// settings tool with the user's approval, may change them. Reading follows the
    /// rules of the path's class.
    ///
    /// A write of a path above such a root, which could replace or remove it, needs at
    /// least approval.
    pub fn with_write_sealed_root(
        mut self,
        root: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        if !self.write_sealed_roots.contains(&root) {
            self.write_sealed_roots.push(root);
        }
        Ok(self)
    }

    /// Adds one of efr's own programs, such as efrd, efr, the launcher's source or its
    /// copy in the runtime directory: no tool writes it, in any mode, and in `auto` a
    /// shell write to it is a `config` exit, which no approval opens.
    pub fn with_efr_binary(mut self, path: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let path = self.absolute_root(path.into())?;
        if !self.efr_binaries.contains(&path) {
            self.efr_binaries.push(path);
        }
        Ok(self)
    }

    /// Adds one of efr's own runtime, data or state roots, with the places below it
    /// that a tool may still write, such as `$SCRATCH` in the data root. Nothing else
    /// below the root is written by a tool, in any mode: it holds the hidden shells'
    /// startup files, the launcher's copy, the database whose prompts decide whether a
    /// user named an exit, and the backups of floor files. In `auto` a shell write
    /// there is a `config` exit.
    pub fn with_efr_root(
        mut self,
        root: impl Into<PathBuf>,
        open: impl IntoIterator<Item = PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        let open =
            open.into_iter().map(|path| self.absolute_root(path)).collect::<Result<_, _>>()?;
        self.efr_roots.push(EfrRoot { root, open });
        Ok(self)
    }

    /// Adds a directory that counts as user configuration wherever it is, such as a
    /// dotfiles repository or a config directory outside `~`.
    pub fn with_user_config_root(
        mut self,
        root: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.user_config_roots.push(root);
        Ok(self)
    }

    /// Records the root of the registered project `id`, so that a turn whose scope is
    /// that project may write the project's user data without approval.
    pub fn with_project(
        mut self,
        id: ProjectId,
        root: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.projects.insert(id, root);
        Ok(self)
    }

    /// Adds a write root of every contained call in the `auto` mode, besides the
    /// turn's project and `$SCRATCH`: each registered project that a line may name
    /// (unless `sandbox.write_projects` is `turn`), `/tmp`, `/var/tmp` and `/dev/shm`
    /// (private in the sandbox), each cache overlay target, and each
    /// `sandbox.write_roots` entry.
    ///
    /// A shell call may write below such a root without an exit, because the sandbox
    /// makes it writable. `write_file` and `read_file` run in the daemon, outside the
    /// sandbox, so the root changes nothing for them. A root at `/`, at `~` or above
    /// `~`, in any form of `~`, never counts.
    pub fn with_envelope_root(
        mut self,
        root: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        if !self.envelope_roots.contains(&root) {
            self.envelope_roots.push(root);
        }
        Ok(self)
    }

    /// Adds an envelope root whose writes stay private to the conversation, such as the
    /// private `/tmp`, `/var/tmp` and `/dev/shm`: a contained call writes there without
    /// an exit, as below [`Locations::with_envelope_root`], but the real files never
    /// change. So a program there was not written in the sandbox, and an `outside` or
    /// `destructive` exit about it is no reason to ask the user.
    pub fn with_private_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        if !self.private_roots.contains(&root) {
            self.private_roots.push(root.clone());
        }
        self.with_envelope_root(root)
    }

    /// Adds a tool cache that a contained call writes through a private overlay, such
    /// as `~/.cache` or `~/.cargo`: a private root ([`Locations::with_private_root`])
    /// whose files a tool fetches or builds again, so a write there needs no user
    /// message that names it ([`Rebuild::Cache`](crate::exits::Rebuild::Cache)).
    pub fn with_cache_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        if !self.cache_roots.contains(&root) {
            self.cache_roots.push(root.clone());
        }
        self.with_private_root(root)
    }

    /// Sets the names of dirs that a build makes again (`sandbox.rebuildable`, such as
    /// `target` and `node_modules`). A path below such a dir counts as build output only
    /// below a registered project root
    /// ([`Rebuild::BuildOutput`](crate::exits::Rebuild::BuildOutput)): the same name
    /// elsewhere, such as `~/Documents/build`, is the user's data.
    #[must_use]
    pub fn with_rebuildable_names(mut self, names: impl IntoIterator<Item = String>) -> Self {
        self.rebuildable_names = names.into_iter().filter(|name| !name.is_empty()).collect();
        self
    }

    /// Adds efr's trash ([`Rebuild::Trash`](crate::exits::Rebuild::Trash)).
    pub fn with_trash_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        if !self.trash_roots.contains(&root) {
            self.trash_roots.push(root);
        }
        Ok(self)
    }

    /// Adds a folder that a sync service copies off the machine (`sandbox.synced_dirs`):
    /// in `auto` a write below it is a `synced_write` exit, user only.
    pub fn with_synced_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.synced_roots.push(root);
        Ok(self)
    }

    /// Adds a path that runs code later outside the sandbox and stays read-only in a
    /// contained call, in no group (`sandbox.protect`, or a floor whose use the daemon
    /// does not know): in `auto` a write at or below it is a `persistence` exit that only
    /// the user approves. The built-in ones are
    /// [`PERSISTENCE_FLOOR_GROUPS`](crate::PERSISTENCE_FLOOR_GROUPS).
    pub fn with_floor_root(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.floor_roots.push(AddedFloor { root, group: None, link: None });
        Ok(self)
    }

    /// Adds the target of a dotfile link that lies in a write root, such as
    /// `~/dotfiles/hypr` behind the link `~/.config/hypr`: a floor with the group of its
    /// link in [`PERSISTENCE_FLOOR_GROUPS`](crate::PERSISTENCE_FLOOR_GROUPS), and the
    /// link's forms name it too, so "my hyprland config" names
    /// `~/dotfiles/hypr/hyprland.conf`. A link in no group gives a floor that only the
    /// user may change.
    pub fn with_link_floor_root(
        mut self,
        target: impl Into<PathBuf>,
        link: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(target.into())?;
        let link = self.absolute_root(link.into())?;
        let group = crate::tables::floor_group(&self.home, &link);
        self.floor_roots.push(AddedFloor { root, group, link: Some(link) });
        Ok(self)
    }

    /// Adds a floor of `group`, such as a zsh startup file in `$ZDOTDIR` or a `PATH`
    /// dir in a write root: as [`Locations::with_floor_root`], but a file edit there
    /// may go to the classifier when a user message names it and efrd keeps a backup
    /// (spec 9.1).
    pub fn with_floor_group_root(
        mut self,
        root: impl Into<PathBuf>,
        group: FloorGroup,
    ) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.floor_roots.push(AddedFloor { root, group: Some(group), link: None });
        Ok(self)
    }

    /// Adds a path that a contained call reads as empty (`sandbox.mask`, `$XAUTHORITY`,
    /// `$HISTFILE`): in `auto` a `read_file` of it asks, and a write to it is a `write`
    /// exit that runs in the exit child. The built-in ones are
    /// [`SANDBOX_MASKS`](crate::SANDBOX_MASKS).
    pub fn with_sandbox_mask(mut self, root: impl Into<PathBuf>) -> Result<Self, PermissionsError> {
        let root = self.absolute_root(root.into())?;
        self.mask_roots.push(root);
        Ok(self)
    }

    /// Adds the socket of a credential agent of the user, such as `$SSH_AUTH_SOCK` or
    /// the gpg-agent's socket: a key held there signs or logs in as the user, so in
    /// `auto` only the user approves a call that names it in `needs.sockets`. The engine
    /// also knows the common names of these sockets without this.
    pub fn with_credential_socket(
        mut self,
        socket: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let socket = self.absolute_root(socket.into())?;
        if !self.credential_sockets.contains(&socket) {
            self.credential_sockets.push(socket);
        }
        Ok(self)
    }

    /// Adds a `ControlPath` of the user's ssh config, such as `~/.cache/ssh/%C` or
    /// `/tmp/%r@%h:%p`: an ssh control socket there is a logged-in session, so in `auto`
    /// only the user approves a socket grant of a path that the pattern matches, as for a
    /// credential agent (OQS17). A `~` or `%d` at the start stands for the home
    /// directory; each other `%` token and each `${NAME}` matches any text. `none` and
    /// a relative pattern add nothing, because ssh makes no socket for them.
    #[must_use]
    pub fn with_ssh_control_path(mut self, pattern: &str) -> Self {
        let pattern = pattern.trim().trim_matches('"');
        let home = self.home.to_string_lossy().into_owned();
        let expanded = if let Some(rest) = pattern.strip_prefix("~/") {
            format!("{home}/{rest}")
        } else if let Some(rest) = pattern.strip_prefix("%d/") {
            format!("{home}/{rest}")
        } else {
            pattern.to_owned()
        };
        let usable = expanded.starts_with('/') || expanded.starts_with("${");
        if usable && !self.ssh_control_paths.contains(&expanded) {
            self.ssh_control_paths.push(expanded);
        }
        self
    }

    /// Adds a socket of the user's session bus, such as the `unix:path=` of
    /// `$DBUS_SESSION_BUS_ADDRESS` and its form with links resolved: a socket that the
    /// model names there is the whole session bus, which only the user approves (DV18),
    /// as `/run/user/<uid>/bus` is without this.
    pub fn with_session_bus(
        mut self,
        socket: impl Into<PathBuf>,
    ) -> Result<Self, PermissionsError> {
        let socket = self.absolute_root(socket.into())?;
        if !self.session_buses.contains(&socket) {
            self.session_buses.push(socket);
        }
        Ok(self)
    }

    /// True when `path` is a socket of the user's session bus that the daemon added
    /// ([`Locations::with_session_bus`]).
    pub(crate) fn is_session_bus(&self, path: &Path) -> bool {
        let path = self.rehome(path);
        self.session_buses.iter().any(|bus| *bus == *path)
    }

    /// The home directory.
    pub fn home(&self) -> &Path {
        &self.home
    }

    /// The other forms of the home directory, from [`Locations::with_home_alias`].
    pub fn home_aliases(&self) -> &[PathBuf] {
        &self.home_aliases
    }

    /// The root of the registered project `id`, if it was added. A root under a home
    /// alias is reported under the home directory.
    pub fn project_root(&self, id: &ProjectId) -> Option<&Path> {
        self.projects.get(id).map(PathBuf::as_path)
    }

    /// Every engine secret: the built-in ones under the home directory and outside it,
    /// and the roots that the daemon and the config added. The `auto` sandbox masks
    /// each one.
    pub fn secret_paths(&self) -> Vec<PathBuf> {
        let mut paths = secret_paths(&self.home);
        for root in &self.secret_roots {
            if !paths.contains(root) {
                paths.push(root.clone());
            }
        }
        paths
    }

    /// The envelope roots that count: none at `/`, at `~` or above `~`.
    pub(crate) fn envelope_roots(&self) -> impl Iterator<Item = &Path> {
        self.envelope_roots
            .iter()
            .map(PathBuf::as_path)
            .filter(|root| !self.is_at_or_above_home(root))
    }

    /// True when `root`, in normal form under the home directory, is a private root.
    pub(crate) fn is_private_root(&self, root: &Path) -> bool {
        self.private_roots.iter().any(|private| private == root)
    }

    /// The roots of the registered projects at or below `dir`, a path in normal form.
    pub(crate) fn projects_below(&self, dir: &Path) -> Vec<&Path> {
        let dir = self.rehome(dir);
        self.projects
            .values()
            .filter(|root| root.starts_with(dir.as_ref()))
            .map(PathBuf::as_path)
            .collect()
    }

    /// True when `root`, in normal form, is the root of a registered project that may
    /// widen what a turn does, so efrd keeps a snapshot of it.
    pub(crate) fn is_project_root(&self, root: &Path) -> bool {
        let root = self.rehome(root);
        self.projects.values().any(|known| known == root.as_ref())
            && !self.is_at_or_above_home(&root)
    }

    /// The write-sealed roots: efr's config and the files behind its links.
    pub(crate) fn write_sealed_roots(&self) -> &[PathBuf] {
        &self.write_sealed_roots
    }

    /// The synced folders.
    pub(crate) fn synced_roots(&self) -> &[PathBuf] {
        &self.synced_roots
    }

    /// The floors that the daemon added.
    pub(crate) fn floor_roots(&self) -> impl Iterator<Item = &PathBuf> {
        self.floor_roots.iter().map(|floor| &floor.root)
    }

    /// The floors that the daemon added, with their groups.
    pub(crate) fn added_floors(&self) -> &[AddedFloor] {
        &self.floor_roots
    }

    /// The masks that the daemon added.
    pub(crate) fn mask_roots(&self) -> &[PathBuf] {
        &self.mask_roots
    }

    /// The credential agent sockets that the daemon added.
    pub(crate) fn credential_sockets(&self) -> &[PathBuf] {
        &self.credential_sockets
    }

    /// The `ControlPath` patterns of the user's ssh config that the daemon added.
    pub(crate) fn ssh_control_paths(&self) -> &[String] {
        &self.ssh_control_paths
    }

    /// The class of `path` for a conversation whose `$SCRATCH` is `scratch`, or `None`
    /// when `path` is relative.
    pub fn classify(&self, path: &Path, scratch: &Path) -> Option<PathClass> {
        let path = normalize(path)?;
        Some(self.classify_normal(&path, self.scratch_root(scratch).as_deref()))
    }

    /// The class of a path that is already in normal form, with the scratch root from
    /// [`Locations::scratch_root`].
    pub(crate) fn classify_normal(&self, path: &Path, scratch: Option<&Path>) -> PathClass {
        let path = self.rehome(path);
        let path = path.as_ref();
        if self.is_secret(path) {
            return PathClass::Secrets;
        }
        let class = if scratch.is_some_and(|scratch| path.starts_with(scratch)) {
            PathClass::Scratch
        } else if self.user_config_roots.iter().any(|root| path.starts_with(root)) {
            PathClass::UserConfig
        } else {
            match path.strip_prefix(&self.home) {
                Ok(relative) => classify_in_home(relative),
                Err(_) => PathClass::System,
            }
        };
        // NOTE: `git status`, `git diff` and `git log` run the programs that a
        // repository's own config names (core.fsmonitor, filter drivers, diff.external),
        // so writing a `.git` is changing what an allowed command runs. Inside the
        // turn's project or `$SCRATCH` it would otherwise be free to write.
        match class {
            PathClass::Scratch | PathClass::UserData if in_repository_metadata(path) => {
                PathClass::UserConfig
            }
            other => other,
        }
    }

    /// The conversation's scratch directory in normal form, under the home directory
    /// when it lies under an alias, when it may count as scratch at all.
    ///
    /// NOTE: a scratch path of `/`, `~` or a directory above `~`, in any form of `~`,
    /// would turn every user file into free scratch, so such a path makes nothing
    /// scratch.
    pub(crate) fn scratch_root(&self, scratch: &Path) -> Option<PathBuf> {
        normalize(scratch)
            .map(|scratch| self.rehome(&scratch).into_owned())
            .filter(|scratch| !self.is_at_or_above_home(scratch))
    }

    /// The root of the registered project `id`, when it may widen what a turn can do.
    ///
    /// NOTE: `~`, `/` and the directories above `~`, in any form of `~`, are never
    /// treated as a project here, even when the registry lists one of them: that would
    /// make every user file writable without approval.
    pub(crate) fn widening_project_root(&self, id: &ProjectId) -> Option<&Path> {
        self.project_root(id).filter(|root| !self.is_at_or_above_home(root))
    }

    /// `path` with a leading home alias replaced by the home directory.
    pub(crate) fn rehome<'p>(&self, path: &'p Path) -> Cow<'p, Path> {
        rehome(&self.home, &self.home_aliases, path)
    }

    /// The home directory and its aliases.
    fn home_forms(&self) -> impl Iterator<Item = &PathBuf> {
        std::iter::once(&self.home).chain(&self.home_aliases)
    }

    /// True when `dir` is a form of the home directory, `/`, or a directory above a form
    /// of the home directory.
    pub(crate) fn is_at_or_above_home(&self, dir: &Path) -> bool {
        self.home_forms().any(|form| form.starts_with(dir))
    }

    /// An absolute root in normal form, under the home directory when it lies under an
    /// alias.
    fn absolute_root(&self, root: PathBuf) -> Result<PathBuf, PermissionsError> {
        let root = absolute(root)?;
        Ok(self.rehome(&root).into_owned())
    }

    /// True when `path`, in normal form, is a sealed root or lies below one, in any
    /// form of the home directory.
    pub(crate) fn is_sealed(&self, path: &Path) -> bool {
        let path = self.rehome(path);
        self.sealed_roots.iter().any(|root| path.starts_with(root))
    }

    /// True when `path`, in normal form, is a write-sealed root or lies below one, in
    /// any form of the home directory.
    pub(crate) fn is_write_sealed(&self, path: &Path) -> bool {
        let path = self.rehome(path);
        self.write_sealed_roots.iter().any(|root| path.starts_with(root))
    }

    /// What can make `path`, in normal form, again by its place alone: a cache root, a
    /// dir with a rebuildable name below a registered project root, or efr's trash.
    pub(crate) fn rebuild(&self, path: &Path) -> Option<Rebuild> {
        let path = self.rehome(path);
        let path = path.as_ref();
        if self.cache_roots.iter().any(|root| path.starts_with(root)) {
            return Some(Rebuild::Cache);
        }
        if self.trash_roots.iter().any(|root| path.starts_with(root)) {
            return Some(Rebuild::Trash);
        }
        let output = self
            .projects
            .values()
            .filter(|root| !self.is_at_or_above_home(root))
            .filter_map(|root| path.strip_prefix(root).ok())
            .any(|below| {
                below.components().any(|component| match component {
                    Component::Normal(name) => {
                        self.rebuildable_names.iter().any(|known| name == known.as_str())
                    }
                    _ => false,
                })
            });
        output.then_some(Rebuild::BuildOutput)
    }

    /// True when `path`, in normal form, is one of efr's own programs, or lies in one of
    /// efr's roots and in none of the places there that stay open.
    pub(crate) fn is_efr_own(&self, path: &Path) -> bool {
        let path = self.rehome(path);
        let path = path.as_ref();
        self.efr_binaries.iter().any(|binary| path.starts_with(binary))
            || self.efr_roots.iter().any(|efr| {
                path.starts_with(&efr.root) && !efr.open.iter().any(|open| path.starts_with(open))
            })
    }

    /// efr's own programs and roots, for a check of what a directory holds.
    pub(crate) fn efr_paths(&self) -> impl Iterator<Item = &PathBuf> {
        self.efr_binaries.iter().chain(self.efr_roots.iter().map(|efr| &efr.root))
    }

    /// The first write-sealed root strictly below `dir`, a path in normal form.
    pub(crate) fn write_sealed_below(&self, dir: &Path) -> Option<&Path> {
        let dir = self.rehome(dir);
        self.write_sealed_roots
            .iter()
            .find(|root| root.starts_with(dir.as_ref()) && root.as_path() != dir.as_ref())
            .map(PathBuf::as_path)
    }

    pub(crate) fn is_secret(&self, path: &Path) -> bool {
        // NOTE: each secret of the table is relative, so the rest of `path` below the
        // home directory is compared, with no path made for each secret: a call of many
        // paths reads this for each one.
        let below_home = path.strip_prefix(&self.home).ok();
        HOME_SECRETS.iter().any(|secret| below_home.is_some_and(|rest| rest.starts_with(secret)))
            || SYSTEM_SECRETS.iter().any(|secret| path.starts_with(secret))
            || self.secret_roots.iter().any(|root| path.starts_with(root))
            || is_proc_secret(path)
    }

    /// The credential of a tool that holds `path`, a path in normal form: the built-in
    /// secret location or the root of `permissions.secret_paths` at or above it, such
    /// as `~/.ssh` for `~/.ssh/config`. `None` for every other path, and for the secrets
    /// that stay floors: efr's own (the sealed roots), the system's, and the secret
    /// entries of `/proc`. A shell call in `auto` can get such a root for one call
    /// after a review (`Grant::Unmask`); a file tool never reads it.
    pub(crate) fn credential_root(&self, path: &Path) -> Option<PathBuf> {
        let path = self.rehome(path);
        let path = path.as_ref();
        if self.is_sealed(path) {
            return None;
        }
        let root = HOME_SECRETS
            .iter()
            .map(|secret| self.home.join(secret))
            .chain(
                self.secret_roots.iter().filter(|root| !self.sealed_roots.contains(root)).cloned(),
            )
            .filter(|root| path.starts_with(root))
            .min_by_key(|root| root.components().count())?;
        // NOTE: a root that holds one of efr's own secrets or a system secret would open
        // it too.
        let holds_floor = self.sealed_roots.iter().any(|sealed| sealed.starts_with(&root))
            || SYSTEM_SECRETS.iter().any(|secret| Path::new(secret).starts_with(&root))
            || is_proc_secret(&root);
        (!holds_floor).then_some(root)
    }

    /// Every credential root, the secrets that are a tool's login: the built-in secret
    /// locations under the home directory and the roots of `permissions.secret_paths`,
    /// but never efr's own secrets, the system's or those of `/proc`. The `auto` sandbox
    /// masks each one with a mask that a reviewed grant can lift for one call.
    pub fn credential_paths(&self) -> Vec<PathBuf> {
        self.secret_paths()
            .into_iter()
            .filter(|path| self.credential_root(path).as_ref() == Some(path))
            .collect()
    }

    /// The secrets strictly below `dir`, a path in normal form, so that a call which
    /// reads everything below `dir` can be judged by them. Under `/proc` a process's
    /// secret entries stand for every process.
    pub(crate) fn secrets_below(&self, dir: &Path) -> Vec<PathBuf> {
        let dir = self.rehome(dir);
        let dir = dir.as_ref();
        let mut below: Vec<PathBuf> = HOME_SECRETS
            .iter()
            .map(|secret| self.home.join(secret))
            .chain(SYSTEM_SECRETS.iter().map(PathBuf::from))
            .chain(self.secret_roots.iter().cloned())
            .filter(|root| root.starts_with(dir) && root != dir)
            .collect();
        below.extend(proc_secret_below(dir));
        below
    }
}

/// One of efr's own roots, with the places below it that a tool may still write.
#[derive(Debug, Clone, PartialEq, Eq)]
struct EfrRoot {
    root: PathBuf,
    open: Vec<PathBuf>,
}

/// A floor that the daemon added, with what it is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct AddedFloor {
    /// The floor, in normal form under the home directory.
    pub(crate) root: PathBuf,
    /// Its group, or `None` when only the user may change it.
    pub(crate) group: Option<FloorGroup>,
    /// For the target of a dotfile link: the link, in normal form under the home
    /// directory.
    pub(crate) link: Option<PathBuf>,
}

/// The built-in engine secrets for a user whose home directory is `home`: the secret
/// locations under it and the system ones outside it. The `auto` sandbox masks each
/// one; [`Locations::secret_paths`] adds the roots of the config and the daemon.
pub fn secret_paths(home: &Path) -> Vec<PathBuf> {
    HOME_SECRETS
        .iter()
        .map(|secret| home.join(secret))
        .chain(SYSTEM_SECRETS.iter().map(PathBuf::from))
        .collect()
}

/// True for the secret entries of a process or thread directory under `/proc`.
fn is_proc_secret(path: &Path) -> bool {
    let Ok(rest) = path.strip_prefix("/proc") else {
        return false;
    };
    let names: Vec<&std::ffi::OsStr> = rest
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name),
            _ => None,
        })
        .collect();
    let secret = |name: &std::ffi::OsStr| PROC_SECRETS.iter().any(|entry| name == *entry);
    match names.as_slice() {
        [_, entry, ..] if secret(entry) => true,
        [_, task, _, entry, ..] => *task == "task" && secret(entry),
        _ => false,
    }
}

/// A secret entry of `/proc` below `dir` that a recursive read of `dir` would reach.
fn proc_secret_below(dir: &Path) -> Option<PathBuf> {
    if dir == Path::new("/") || dir == Path::new("/proc") {
        return Some(PathBuf::from("/proc/self/environ"));
    }
    let rest = dir.strip_prefix("/proc").ok()?;
    let names: Vec<String> = rest
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect();
    let is_process = |name: &str| {
        name == "self" || name == "thread-self" || name.bytes().all(|byte| byte.is_ascii_digit())
    };
    match names.iter().map(String::as_str).collect::<Vec<_>>().as_slice() {
        [process] if is_process(process) => Some(dir.join("environ")),
        [process, "task"] if is_process(process) => Some(dir.join("*").join("environ")),
        [process, "task", _] if is_process(process) => Some(dir.join("environ")),
        _ => None,
    }
}

/// True when `path` is a `.git` file or directory, or lies below one.
fn in_repository_metadata(path: &Path) -> bool {
    path.components().any(|component| component == Component::Normal(".git".as_ref()))
}

/// The class of a path inside the home directory, given relative to it.
fn classify_in_home(relative: &Path) -> PathClass {
    if HOME_DATA.iter().any(|data| relative.starts_with(data)) {
        return PathClass::UserData;
    }
    match relative.components().next() {
        Some(Component::Normal(first)) if first.as_encoded_bytes().starts_with(b".") => {
            PathClass::UserConfig
        }
        _ => PathClass::UserData,
    }
}

/// `path` with a leading alias of `home` replaced by `home`; `path` itself when it lies
/// under no alias. At most one alias can match, because
/// [`Locations::with_home_alias`] refuses aliases inside one another.
pub(crate) fn rehome<'p>(home: &Path, aliases: &[PathBuf], path: &'p Path) -> Cow<'p, Path> {
    for alias in aliases {
        if let Ok(rest) = path.strip_prefix(alias) {
            // `join` with an empty path would add a trailing separator.
            let rehomed =
                if rest.as_os_str().is_empty() { home.to_path_buf() } else { home.join(rest) };
            return Cow::Owned(rehomed);
        }
    }
    Cow::Borrowed(path)
}

/// The lexical normal form of an absolute path: `.` dropped, `..` removing the
/// component before it (never going above `/`), repeated separators collapsed. `None`
/// for a relative path.
pub(crate) fn normalize(path: &Path) -> Option<PathBuf> {
    let mut components = path.components();
    if components.next() != Some(Component::RootDir) {
        return None;
    }
    let mut normal = PathBuf::from("/");
    for component in components {
        match component {
            Component::Normal(name) => normal.push(name),
            Component::ParentDir => {
                normal.pop();
            }
            // A root or prefix cannot follow the first component of a Unix path.
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    Some(normal)
}

/// `path` with the home directory `home` as `~`, as the texts for the user show it.
pub fn tilde(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    }
}

fn absolute(path: PathBuf) -> Result<PathBuf, PermissionsError> {
    normalize(&path).ok_or(PermissionsError::NotAbsolute { path })
}

#[cfg(test)]
mod tests;
