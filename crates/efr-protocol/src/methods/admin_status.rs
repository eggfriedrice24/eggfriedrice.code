//! `admin.status`: the daemon's health, for `efr status`, and where it keeps its files
//! and reads its config, for `efr paths` and `efr config show`.

use std::path::PathBuf;

use jiff::Timestamp;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    AccountLimits, CatalogStatus, ConfigFileError, DaemonId, FullRefusal, SandboxPaths,
    SandboxStatus,
};

/// The params of `admin.status`, an admin method (Unix socket only). It takes none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminStatus {}

/// The result of `admin.status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminStatusResult {
    /// The daemon's identity.
    pub daemon_id: DaemonId,
    /// The daemon's build version.
    pub version: String,
    /// The daemon's [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
    pub protocol: u32,
    /// The daemon's process id.
    pub pid: u32,
    /// When the daemon started.
    pub started_at: Timestamp,
    /// The screen backend in use: `vt100` or `ghostty`.
    pub screen_backend: String,
    /// Conversations with a live actor.
    pub conversations: u32,
    /// Hidden shells that are running.
    pub shells: u32,
    /// The configured model providers, in the order of `catalogs` in `models.list`, then
    /// the ones that it does not list, grouped by kind
    /// ([`group_by_kind`](crate::group_by_kind)).
    pub providers: Vec<ProviderStatus>,
    /// Where the model catalog of the active provider came from. Absent when the
    /// daemon does not report it, as before the catalog came from the backend.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub catalog: Option<CatalogStatus>,
    /// The daemon's four root directories and where each came from, so a client can
    /// warn when its own differ. Absent when the daemon does not report them, as before
    /// `efr paths`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub roots: Option<DaemonRoots>,
    /// The config file that the daemon reads and the state of its last reload. Absent
    /// when the daemon does not report it, as before live reload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub config: Option<ConfigStatus>,
    /// The sandbox of the `auto` mode, as the last probe found it. Absent when the
    /// daemon does not report it, as before the sandbox.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox: Option<SandboxStatus>,
    /// Where the sandbox keeps its launcher and its files, for `efr paths`. Absent when
    /// the daemon does not report it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sandbox_paths: Option<SandboxPaths>,
    /// Whether a turn may run in full mode. Absent when the daemon does not report it,
    /// as before full mode.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub full_mode: Option<FullModeStatus>,
    /// How much disk the scratch dirs of the conversations use, as the scratch
    /// collector last measured it. Absent before its first pass after the daemon's
    /// start, and from an earlier daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scratch: Option<ScratchUsage>,
}

/// Over this many bytes of [`ScratchUsage::total_bytes`] (5 GiB), a client warns that
/// the scratch dirs use much disk.
pub const SCRATCH_WARNING_BYTES: u64 = 5 * 1024 * 1024 * 1024;

/// The disk use of the scratch dirs, one per conversation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScratchUsage {
    /// The disk use of all scratch dirs, in bytes, from their block counts.
    pub total_bytes: u64,
    /// How many scratch dirs there are.
    pub dirs: u32,
    /// The scratch dir that uses the most disk. Absent when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub biggest: Option<ScratchDirUsage>,
}

impl ScratchUsage {
    /// True when the scratch dirs use more than [`SCRATCH_WARNING_BYTES`].
    pub fn over_limit(&self) -> bool {
        self.total_bytes > SCRATCH_WARNING_BYTES
    }
}

/// The disk use of one scratch dir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ScratchDirUsage {
    /// The scratch dir, an absolute path.
    pub path: PathBuf,
    /// Its disk use in bytes.
    pub bytes: u64,
}

/// Whether a turn may run in full mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FullModeStatus {
    /// `permissions.allow_full` of the daemon's config.
    pub allowed: bool,
    /// Why the daemon refuses full mode although it is allowed. Absent when it does
    /// not refuse it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub refused: Option<FullRefusal>,
}

/// The state of one model provider.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ProviderStatus {
    /// The provider, such as `openai-subscription`.
    pub provider: String,
    /// True when credentials are stored.
    pub logged_in: bool,
    /// When the current access token expires, for a provider with refreshable tokens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expires_at: Option<Timestamp>,
    /// True for the provider of new conversations, `[model] provider` of the running
    /// daemon. False when absent, as from an earlier daemon.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub active: bool,
    /// How the provider is logged in. Absent when it is not, or from an earlier daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login: Option<LoginKind>,
    /// For an API key: its known prefix and its last four characters, such as
    /// `sk-ant-...a1b2`. Never the key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_hint: Option<String>,
    /// For an API key: when the provider last refused it (a 401 on a model call or on
    /// the fetch of the model list). Absent while the key works, after a new login, and
    /// from an earlier daemon. A request with the key that works again removes it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_refused_at: Option<Timestamp>,
    /// For an API key: when the provider last answered a request with the key, refused
    /// or not, since the daemon started. Absent before the first such answer, after a
    /// login that did not check the key, and from an earlier daemon. With neither this
    /// nor `key_refused_at`, the daemon does not know whether the provider takes the
    /// key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_checked_at: Option<Timestamp>,
    /// How full the limits of the account are, as [`CatalogStatus::limits`]. Absent
    /// when efr knows none, and from an earlier daemon.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<AccountLimits>,
}

/// How a provider is logged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum LoginKind {
    /// A subscription login in a browser, with tokens that the daemon refreshes.
    Subscription,
    /// An API key, which cannot refresh.
    ApiKey,
}

/// The daemon's four root directories.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonRoots {
    /// The config root, which holds `config.toml` and `projects.toml`.
    pub config: RootDir,
    /// The data root: the database, recordings, scratch directories and secrets.
    pub data: RootDir,
    /// The state root: the logs.
    pub state: RootDir,
    /// The runtime root: the socket and `daemon.json`.
    pub runtime: RootDir,
}

/// One root directory and where its path came from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct RootDir {
    /// The directory.
    pub path: PathBuf,
    /// Where the path came from.
    pub source: RootSource,
}

/// Where a root directory's path came from, in the order the daemon looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum RootSource {
    /// The root's own variable, such as `EFR_DATA_DIR`.
    DirVariable,
    /// A directory below `EFR_HOME`, such as `$EFR_HOME/data`.
    EfrHome,
    /// The XDG base directory, such as `$XDG_DATA_HOME/efr`.
    Xdg,
    /// `/run/user/<uid>/efr`, for the runtime root when `XDG_RUNTIME_DIR` is unset.
    RunUser,
}

/// The config file that the daemon reads, and the state of its last reload.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ConfigStatus {
    /// `config.toml` in the daemon's config root.
    pub path: PathBuf,
    /// True when `path` names a file, directly or through a symlink. A missing file is
    /// an empty config: every value is its default.
    pub exists: bool,
    /// The file that `path` points to when it is a symlink, as an absolute path, also
    /// when that file is missing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub symlink_target: Option<PathBuf>,
    /// What was wrong with the file at the last reload, which kept the old settings.
    /// Absent once the file loads again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reload_error: Option<ConfigFileError>,
    /// The dotted keys whose new values in the file apply only after efrd restarts,
    /// such as `screen`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub restart_needed: Vec<String>,
    /// A change of the file that the daemon did not load because it loosens
    /// permissions and came while full mode ran. Absent once a reload applies the file
    /// or the file no longer loosens.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<HeldConfig>,
}

/// A change of `config.toml`, of `projects.toml` or of both that the daemon holds back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HeldConfig {
    /// The config keys whose change loosens permissions, such as `permissions.rules`.
    /// From v0.0.17 the entry [`HELD_PROJECTS`] says that a change of `projects.toml`
    /// adds a project or widens a root.
    pub loosens: Vec<String>,
}

/// The entry of [`HeldConfig::loosens`] for a change of `projects.toml` that adds a
/// project or widens a root (v0.0.17).
pub const HELD_PROJECTS: &str = "projects.toml";

impl HeldConfig {
    /// The sentence of the hold, for the log, the terminals, `efr status` and the
    /// result of a reload. It names the file that changed: `config.toml` with its keys
    /// that loosen, `projects.toml`, or both. A client shows it as text that efrd
    /// wrote, on one line.
    ///
    /// ```
    /// use efr_protocol::{HELD_PROJECTS, HeldConfig};
    ///
    /// let held = HeldConfig { loosens: vec![HELD_PROJECTS.to_owned()] };
    /// assert!(held.sentence().starts_with("projects.toml changed while a full turn ran"));
    /// ```
    pub fn sentence(&self) -> String {
        let keys: Vec<&str> =
            self.loosens.iter().map(String::as_str).filter(|key| *key != HELD_PROJECTS).collect();
        let projects = keys.len() < self.loosens.len();
        let changed = match (keys.is_empty(), projects) {
            (true, true) => "projects.toml changed while a full turn ran, and the change adds a \
                             project"
                .to_owned(),
            (false, true) => format!(
                "config.toml and projects.toml changed while a full turn ran: the change of \
                 config.toml loosens {}, and the change of projects.toml adds a project",
                keys.join(", ")
            ),
            (_, false) => format!(
                "config.toml changed while a full turn ran, and the change loosens {}",
                keys.join(", ")
            ),
        };
        let take = if keys.is_empty() || !projects {
            "If you did not make this change, take it out of the file."
        } else {
            "If you did not make these changes, take them out of the files."
        };
        format!("{changed}. {take} Then run efr config reload.")
    }
}
