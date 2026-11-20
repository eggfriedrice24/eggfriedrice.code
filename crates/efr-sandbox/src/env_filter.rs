//! [`EnvFilter`]: the environment of a contained call (the spec's section 3.9).
//!
//! The launcher starts from its own environment, which is the trusted shell's, and
//! removes sockets, sessions, secret-like names, git's config from the environment,
//! proxies, efr's own variables and keys, and each variable whose value is a URL with
//! a password unless `sandbox.env_keep` names it. A grant of the call keeps a
//! secret-like name (`Grant::Env`), and a socket variable whose value is a socket that
//! the call got (`Grant::Socket`). It then sets the private `/tmp`, an
//! empty runtime dir, `EFR_SANDBOX=1`, `SCRATCH` (the conversation's scratch dir), the
//! variables that stop credential prompts, the offline hints while there is no network,
//! and for a proxy plan the variables that point every tool at the bridge.
//! `result.json` lists the removed names, never a value.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use efr_protocol::{EFR_KEY_NAMES, Grant};

use crate::names::{
    EFR_NAMES, GIT_CONFIG_NAMES, PROXY_NAMES, SOCKET_NAMES, any_matches, has_url_password,
    secret_like,
};
use crate::paths::is_within;
use crate::plan::MountPlan;
use crate::spec::{NetworkPlan, SandboxSpec};

/// The names that efr removes from every hidden shell (`efr-shell`'s `env.rs`), which
/// the launcher removes again in case the trusted shell set them.
pub const HIDDEN_SHELL_SCRUB: &[&str] = &[
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "TERMINFO",
    "COLORFGBG",
    "WINDOWID",
    "VTE_VERSION",
    "TMUX_PANE",
    "STY",
    "GHOSTTY_*",
    "KITTY_*",
    "WEZTERM_*",
    "ITERM_*",
    "KONSOLE_*",
];

/// The offline hints of phase 1 and of a network view call: a build with a warm cache
/// works with no network. npm's update notifier ignores `npm_config_offline`, and its
/// lookup would count as a refused send (the no-route fact) in a job that needs no
/// network, so it goes off too.
pub const OFFLINE_HINTS: &[(&str, &str)] = &[
    ("CARGO_NET_OFFLINE", "true"),
    ("npm_config_offline", "true"),
    ("npm_config_update_notifier", "false"),
    ("UV_OFFLINE", "1"),
    ("GOPROXY", "off"),
];

/// Build caches that move below `~/.cache` when the user's value lies outside every
/// overlay, so their writes land in the conversation's private layer.
pub const MOVED_CACHES: &[(&str, &str)] =
    &[("CCACHE_DIR", "ccache"), ("SCCACHE_DIR", "sccache"), ("ZIG_GLOBAL_CACHE_DIR", "zig")];

/// The environment filter of one contained call.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvFilter {
    deny: Vec<String>,
    keep: Vec<String>,
    /// The names of the call's [`Grant::Env`] grants.
    granted: Vec<String>,
    /// The paths of the call's [`Grant::Socket`] grants.
    sockets: Vec<PathBuf>,
    set: Vec<(String, String)>,
    home: PathBuf,
    overlays: Vec<PathBuf>,
}

impl EnvFilter {
    /// The filter of `spec`'s call under `plan`.
    pub fn new(spec: &SandboxSpec, plan: &MountPlan) -> EnvFilter {
        let mut set: Vec<(String, String)> = vec![
            ("TMPDIR".to_owned(), "/tmp".to_owned()),
            (
                "XDG_RUNTIME_DIR".to_owned(),
                spec.runtime.user_runtime.to_string_lossy().into_owned(),
            ),
            ("EFR_SANDBOX".to_owned(), "1".to_owned()),
            ("GIT_TERMINAL_PROMPT".to_owned(), "0".to_owned()),
            ("GIT_ASKPASS".to_owned(), "/bin/false".to_owned()),
            ("SSH_ASKPASS".to_owned(), "/bin/false".to_owned()),
            ("SSH_ASKPASS_REQUIRE".to_owned(), "never".to_owned()),
            ("GCM_INTERACTIVE".to_owned(), "never".to_owned()),
            // The conversation's scratch is a write root at the same path inside, so
            // "$SCRATCH" names it there too, whatever the trusted shell holds.
            ("SCRATCH".to_owned(), spec.runtime.scratch.to_string_lossy().into_owned()),
        ];
        // A network view call keeps the host's namespace, but no socket there reaches
        // the network, so the hints hold for it too.
        let offline = spec.env.offline_hints
            && (plan.unshares_network() || plan.net_view())
            && matches!(spec.network, NetworkPlan::None);
        if offline {
            set.extend(
                OFFLINE_HINTS.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
            );
        }
        set.extend(plan.env_overrides().iter().cloned());
        let overlays = plan
            .mounts()
            .iter()
            .filter_map(|mount| match &mount.op {
                crate::MountOp::Overlay { target, .. }
                | crate::MountOp::TmpOverlay { target, .. } => Some(target.clone()),
                _ => None,
            })
            .collect();
        let mut granted = Vec::new();
        let mut sockets = Vec::new();
        for grant in &spec.grants {
            match grant {
                Grant::Env { name } => granted.push(name.clone()),
                Grant::Socket { path } => sockets.push(path.clone()),
                _ => {}
            }
        }
        EnvFilter {
            deny: spec.env.deny.clone(),
            keep: spec.env.keep.clone(),
            granted,
            sockets,
            set,
            home: spec.runtime.home.clone(),
            overlays,
        }
    }

    /// True when the filter removes `name` whatever its value.
    pub fn removes(&self, name: &str) -> bool {
        self.removes_always(name)
            || any_matches(SOCKET_NAMES, name)
            || (secret_like(name) && !self.keeps(name))
    }

    /// True for a name that no grant keeps: efr's own, efr's keys, the terminal's,
    /// the proxies, git's config and `sandbox.env_deny`.
    fn removes_always(&self, name: &str) -> bool {
        any_matches(EFR_NAMES, name)
            || EFR_KEY_NAMES.contains(&name)
            || any_matches(HIDDEN_SHELL_SCRUB, name)
            || any_matches(PROXY_NAMES, name)
            || any_matches(GIT_CONFIG_NAMES, name)
            || any_matches(&self.deny, name)
    }

    /// True when `sandbox.env_keep` or a grant of the call ([`Grant::Env`]) keeps the
    /// secret-like `name`.
    fn keeps(&self, name: &str) -> bool {
        any_matches(&self.keep, name) || self.granted.iter().any(|granted| granted == name)
    }

    /// True when the filter removes `name` with `value`: [`removes`](Self::removes), or
    /// a value with a URL that holds a password, such as `PIP_INDEX_URL`, unless
    /// `sandbox.env_keep` or a grant names the variable. A socket variable, such as
    /// `SSH_AUTH_SOCK`, stays when its value is a socket that the call got
    /// ([`Grant::Socket`]).
    pub fn removes_value(&self, name: &str, value: &OsStr) -> bool {
        if any_matches(SOCKET_NAMES, name) && !self.removes_always(name) {
            return !self.sockets.iter().any(|socket| socket.as_os_str() == value);
        }
        self.removes(name) || (has_url_password(&value.to_string_lossy()) && !self.keeps(name))
    }

    /// The environment of the call, and the names removed from `env` in order.
    pub fn apply(
        &self,
        env: &BTreeMap<OsString, OsString>,
    ) -> (BTreeMap<OsString, OsString>, Vec<String>) {
        let mut out = BTreeMap::new();
        let mut removed = Vec::new();
        for (name, value) in env {
            let text = name.to_string_lossy();
            if name.to_str().is_none() || self.removes_value(&text, value) {
                removed.push(text.into_owned());
            } else {
                out.insert(name.clone(), value.clone());
            }
        }
        for (name, cache) in MOVED_CACHES {
            let Some(value) = out.get(OsStr::new(name)) else { continue };
            let inside = self.overlays.iter().any(|overlay| is_within(Path::new(value), overlay));
            if !inside {
                let moved = self.home.join(".cache").join(cache);
                out.insert(OsString::from(name), moved.into_os_string());
            }
        }
        for (name, value) in &self.set {
            out.insert(OsString::from(name), OsString::from(value));
        }
        (out, removed)
    }
}

#[cfg(test)]
mod tests;
