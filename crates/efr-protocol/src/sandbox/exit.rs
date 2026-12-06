//! Exits: actions that leave the sandbox's envelope, what the model may ask for, and
//! what an approval question shows about them.

use std::fmt;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{BusKind, DesktopKind, Grant, Judgement, Launch, ProtocolError};

/// The kind of an exit: an action that the sandbox does not allow on its own.
///
/// Each kind has its own launch after a "yes" and its own approvers. A floor kind
/// ([`ExitKind::is_floor`]) is denied before any question.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExitKind {
    /// A write outside the write roots.
    Write,
    /// A network host (phase 1: any network use).
    Host,
    /// A view of the host's network (`ss`, `ip addr`).
    HostView,
    /// A Unix socket of a tool.
    Socket,
    /// A desktop's IPC socket (`swaymsg`, `xrandr`): it can type or run commands.
    DesktopIpc,
    /// A message bus.
    Bus,
    /// A device node.
    Device,
    /// A read of a sandbox mask, such as a project `.env`.
    MaskedRead,
    /// A destructive action inside the write roots, such as `git reset --hard`.
    Destructive,
    /// The model asked to run outside the sandbox.
    Outside,
    /// `sudo` and other ways to more rights.
    Privilege,
    /// A change that runs later: rc files, services, cron, a floor path.
    Persistence,
    /// Data that leaves the machine with credentials: `git push`, a publish, a POST.
    Upload,
    /// A write to a folder that a sync service copies off the machine.
    SyncedWrite,
    /// A write at or above a write root, such as `rm -rf ..`.
    AboveRoot,
    /// A read or write of an engine secret: denied.
    Secret,
    /// A write of efr's config, of efr's own programs, or of efr's runtime, data or
    /// state outside `$SCRATCH` and efr's trash: denied.
    Config,
}

impl ExitKind {
    /// Every kind, in declaration order.
    pub const ALL: [ExitKind; 17] = [
        ExitKind::Write,
        ExitKind::Host,
        ExitKind::HostView,
        ExitKind::Socket,
        ExitKind::DesktopIpc,
        ExitKind::Bus,
        ExitKind::Device,
        ExitKind::MaskedRead,
        ExitKind::Destructive,
        ExitKind::Outside,
        ExitKind::Privilege,
        ExitKind::Persistence,
        ExitKind::Upload,
        ExitKind::SyncedWrite,
        ExitKind::AboveRoot,
        ExitKind::Secret,
        ExitKind::Config,
    ];

    /// The wire form, such as `masked_read`.
    pub const fn as_str(self) -> &'static str {
        match self {
            ExitKind::Write => "write",
            ExitKind::Host => "host",
            ExitKind::HostView => "host_view",
            ExitKind::Socket => "socket",
            ExitKind::DesktopIpc => "desktop_ipc",
            ExitKind::Bus => "bus",
            ExitKind::Device => "device",
            ExitKind::MaskedRead => "masked_read",
            ExitKind::Destructive => "destructive",
            ExitKind::Outside => "outside",
            ExitKind::Privilege => "privilege",
            ExitKind::Persistence => "persistence",
            ExitKind::Upload => "upload",
            ExitKind::SyncedWrite => "synced_write",
            ExitKind::AboveRoot => "above_root",
            ExitKind::Secret => "secret",
            ExitKind::Config => "config",
        }
    }

    /// True for a kind that is denied before any question: no grant, no classifier and
    /// no "yes" opens it.
    pub const fn is_floor(self) -> bool {
        matches!(self, ExitKind::Secret | ExitKind::Config)
    }

    /// True for a kind that only the user approves by default. It is the default
    /// approver of an exit in the engine (`efr_permissions::ExitNeed`), which relaxes it
    /// only at the places that spec 9.1 names: an `upload`, an `above_root` path and a
    /// floor file edit that a user message names may go to the classifier, and so may
    /// the read and reload forms of `desktop_ipc`. [`ExitInfo::user_only`] records the
    /// approver of each question.
    pub const fn user_only(self) -> bool {
        matches!(
            self,
            ExitKind::MaskedRead
                | ExitKind::Privilege
                | ExitKind::Persistence
                | ExitKind::Upload
                | ExitKind::SyncedWrite
                | ExitKind::DesktopIpc
                | ExitKind::AboveRoot
        )
    }

    /// True for a kind whose approved launch is [`Launch::Unsandboxed`], the exit
    /// child. A `write` that no contained bind serves runs there too; the
    /// conversation's `grant()` decides that case.
    pub const fn runs_unsandboxed(self) -> bool {
        matches!(
            self,
            ExitKind::Privilege
                | ExitKind::Persistence
                | ExitKind::Upload
                | ExitKind::Outside
                | ExitKind::SyncedWrite
                | ExitKind::AboveRoot
        )
    }
}

impl fmt::Display for ExitKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Where an exit came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum ExitSource {
    /// efr read it from the line before the run.
    Predicted,
    /// The model asked for it with the shell tool's `needs`.
    Needs,
    /// A contained call deleted files in the private overlay of a tool cache, and the
    /// exit would delete them in the real cache too (phase A).
    CacheDelete,
}

/// What the model declares with the shell tool's optional `needs` input: what one call
/// needs beyond the `auto` sandbox. The entries are the model's words: efr checks them
/// ([`Needs::check`]), normalizes them, and the reviewer or the user judges them.
/// `needs` is ignored outside `auto`.
///
/// Empty members are left out on the wire. [`Needs::check`] holds the limits of
/// [`Needs::input_schema`], which the tool's input schema embeds, and the rules of a
/// declaration that need no fact of the machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Needs {
    /// Paths to write, at most [`Needs::MAX_WRITE`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub write: Vec<String>,
    /// Hosts to reach, at most [`Needs::MAX_HOSTS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hosts: Vec<String>,
    /// The machine's whole network with no proxy, for `ping`, DNS, UDP and the LAN
    /// (v0.0.15). False when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
    /// Read-only views of the machine, which no review judges, at most
    /// [`Needs::MAX_VIEW`] (v0.0.15).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub view: Vec<NeedView>,
    /// Unix sockets to connect to, at most [`Needs::MAX_SOCKETS`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sockets: Vec<String>,
    /// A message bus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bus: Option<BusKind>,
    /// The control sockets of the user's desktop, by name, at most
    /// [`Needs::MAX_DESKTOP`] (v0.0.15).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub desktop: Vec<DesktopKind>,
    /// A device node.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    /// Masked paths to read, at most [`Needs::MAX_UNMASK`]: a sandbox mask, or a
    /// credential file of a tool, such as its token file or `~/.ssh`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unmask: Vec<String>,
    /// Names of the shell's variables that hold a login of a tool, such as a token,
    /// which the sandbox removes from every call, at most [`Needs::MAX_ENV`].
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub env: Vec<String>,
    /// The keyring (the Secret Service of the session bus), where a tool keeps its
    /// login.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keyring: bool,
    /// Run outside the sandbox.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub outside: bool,
    /// The model's reason, at most [`Needs::MAX_REASON`] characters. The user sees it,
    /// labelled as the model's; the classifier never does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

impl Needs {
    /// The most paths in `write`.
    pub const MAX_WRITE: usize = 8;
    /// The most hosts in `hosts`.
    pub const MAX_HOSTS: usize = 8;
    /// The most sockets in `sockets`.
    pub const MAX_SOCKETS: usize = 2;
    /// The most paths in `unmask`.
    pub const MAX_UNMASK: usize = 4;
    /// The most names in `env`.
    pub const MAX_ENV: usize = 4;
    /// The most views in `view`: one of each.
    pub const MAX_VIEW: usize = 4;
    /// The most names in `desktop`: one of each.
    pub const MAX_DESKTOP: usize = 6;
    /// The most characters in `reason`.
    pub const MAX_REASON: usize = 300;

    /// True when the model asks for nothing; a reason alone asks for nothing.
    pub fn is_empty(&self) -> bool {
        !self.outside && !self.has_more_than_outside()
    }

    /// The variable name of a word of `env`: the word with no blanks around it and no
    /// leading `$`, when it is a shell variable name (a letter or `_`, then letters,
    /// digits and `_`, in ASCII). `None` for a word that is no variable name.
    pub fn variable_name(word: &str) -> Option<&str> {
        let name = word.trim().trim_start_matches('$');
        let valid = !name.is_empty()
            && !name.starts_with(|c: char| c.is_ascii_digit())
            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        valid.then_some(name)
    }

    /// True when a member other than `outside` and `reason` asks for something.
    fn has_more_than_outside(&self) -> bool {
        !self.write.is_empty()
            || !self.view.is_empty()
            || !self.unmask.is_empty()
            || self.needs_a_socket()
    }

    /// True when a member needs a socket that the call opens to the outside, which the
    /// network view cannot hold: the view keeps the machine's network namespace, in
    /// which the call may send nothing.
    fn needs_a_socket(&self) -> bool {
        !self.hosts.is_empty()
            || self.network
            || !self.sockets.is_empty()
            || self.bus.is_some()
            || self.device.is_some()
            || !self.env.is_empty()
            || self.keyring
            || !self.desktop.is_empty()
    }

    /// Checks a declaration before efr uses it: the limits of the input schema, for
    /// input that did not come through a validating client, then the rules that need no
    /// fact of the machine. Each error's text tells the model what to change. The rules
    /// that need facts, such as whether a path can open in the sandbox, are efr's
    /// engine's.
    pub fn check(&self) -> Result<(), ProtocolError> {
        let lists = [
            ("write", self.write.len(), Self::MAX_WRITE),
            ("hosts", self.hosts.len(), Self::MAX_HOSTS),
            ("view", self.view.len(), Self::MAX_VIEW),
            ("sockets", self.sockets.len(), Self::MAX_SOCKETS),
            ("desktop", self.desktop.len(), Self::MAX_DESKTOP),
            ("unmask", self.unmask.len(), Self::MAX_UNMASK),
            ("env", self.env.len(), Self::MAX_ENV),
        ];
        for (field, len, max) in lists {
            if len > max {
                return Err(ProtocolError::InvalidNeeds { field, max });
            }
        }
        if self.reason.as_deref().is_some_and(|reason| reason.chars().count() > Self::MAX_REASON) {
            return Err(ProtocolError::InvalidNeeds { field: "reason", max: Self::MAX_REASON });
        }
        if self.outside && self.has_more_than_outside() {
            return Err(ProtocolError::NeedsOutsideNotAlone);
        }
        // NOTE: a bus view is the call's own bus socket, so the launch would drop it or
        // the network view in silence (efr's r014 plan, 3.2). needs.network gives the
        // machine's namespace, which holds all that the view shows, so efr drops the
        // view beside it and refuses nothing.
        let bus_view =
            self.view.iter().any(|view| matches!(view, NeedView::SystemBus | NeedView::SessionBus));
        if self.view.contains(&NeedView::Network)
            && !self.network
            && (self.needs_a_socket() || bus_view)
        {
            return Err(ProtocolError::NeedsNetViewWithSocket);
        }
        if let Some(word) = self.env.iter().find(|word| Self::variable_name(word).is_none()) {
            return Err(ProtocolError::NeedsNoVariable { word: word.clone() });
        }
        let reason = self.reason.as_deref().map(str::trim).unwrap_or_default();
        if !self.is_empty() && reason.is_empty() {
            return Err(ProtocolError::NeedsNoReason);
        }
        Ok(())
    }

    /// The JSON schema of the `needs` member of the shell tool's input, as the model
    /// sees it.
    pub fn input_schema() -> Value {
        let paths =
            |max: usize| json!({ "type": "array", "items": { "type": "string" }, "maxItems": max });
        let names = |names: &[&str], max: usize| json!({ "type": "array", "items": { "enum": names }, "maxItems": max });
        let view = names(&NeedView::ALL.map(NeedView::as_str), Self::MAX_VIEW);
        let desktop = names(&DesktopKind::ALL.map(DesktopKind::as_str), Self::MAX_DESKTOP);
        json!({
            "type": "object",
            "additionalProperties": false,
            "properties": {
                "write": paths(Self::MAX_WRITE),
                "hosts": paths(Self::MAX_HOSTS),
                "network": { "type": "boolean" },
                "view": view,
                "sockets": paths(Self::MAX_SOCKETS),
                "bus": { "enum": ["system", "session"] },
                "desktop": desktop,
                "device": { "type": "string" },
                "unmask": paths(Self::MAX_UNMASK),
                "env": paths(Self::MAX_ENV),
                "keyring": { "type": "boolean" },
                "outside": { "type": "boolean" },
                "reason": { "type": "string", "maxLength": Self::MAX_REASON },
            },
        })
    }
}

/// A read-only view of the machine that a call declares with `needs.view` (v0.0.15).
/// A view gives no exit and no review: it shows the machine, and the call can change
/// nothing through it.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NeedView {
    /// The machine's network namespace (`Grant::NetView`): `ss`, `ip` and `/proc/net`
    /// show the machine, and the call sends nothing.
    Network,
    /// The machine's mounts for `df` and `findmnt` on the line itself.
    Mounts,
    /// The filtered system bus (`Grant::BusFilter`): status and list queries.
    SystemBus,
    /// The filtered session bus (`Grant::BusFilter`): status and list queries.
    SessionBus,
}

impl NeedView {
    /// Every view, in declaration order.
    pub const ALL: [NeedView; 4] =
        [NeedView::Network, NeedView::Mounts, NeedView::SystemBus, NeedView::SessionBus];

    /// The wire form, such as `system_bus`.
    pub const fn as_str(self) -> &'static str {
        match self {
            NeedView::Network => "network",
            NeedView::Mounts => "mounts",
            NeedView::SystemBus => "system_bus",
            NeedView::SessionBus => "session_bus",
        }
    }
}

impl fmt::Display for NeedView {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// What an approval question for an exit shows, on top of its one-line summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ExitInfo {
    /// The exits of the call, each kind once.
    pub kinds: Vec<ExitKind>,
    /// How the call runs after a "yes".
    pub launch: Launch,
    /// Exactly what a "yes" opens; empty for an unsandboxed launch.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub grants: Vec<Grant>,
    /// Facts that efr collected itself, one line each, such as `runs /usr/bin/python,
    /// not .venv/bin/python` or `untrusted: written in the sandbox`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub facts: Vec<String>,
    /// The model's reason from `needs`, shown labelled as the model's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_reason: Option<String>,
    /// The classifier's answer, when it judged first and asked the user (phase 3).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub judged: Option<Judgement>,
    /// True when only the user may approve this exit.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub user_only: bool,
    /// The rule that an `allow_always` answer saves, in words, such as
    /// `write under ~/notes` or `host download.example.org:443` (phase E). Absent when
    /// no rule may cover the call; a client offers the answer only when it is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub always: Option<String>,
}

#[cfg(test)]
mod tests;
