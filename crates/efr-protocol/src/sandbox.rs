//! The `auto` sandbox on the wire: how a shell call runs ([`Launch`]), what an approved
//! exit opens ([`Grant`]), the exits themselves, the probe's status, what a contained
//! call reports back, and the classifier's record and verdict.
//!
//! These are wire types because events, the engine, the tools, the daemon and the view
//! all name them, and this crate is the one place that every one of them can reach.
//! The logic that uses them lives elsewhere: the mount plan in `efr-sandbox`, the
//! prediction of exits in `efr-permissions`, the questions in `efr-conversation`.

use std::path::{Path, PathBuf};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::Mode;

pub(crate) mod exit;
pub(crate) mod record;
pub(crate) mod status;
pub(crate) mod summary;

/// How a shell call runs.
///
/// On the wire: `{"kind": "direct"}`, `{"kind": "contained", "grants": [...]}` or
/// `{"kind": "unsandboxed"}`. `grants` is left out when empty.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Launch {
    /// The line is typed into the hidden shell, as in `manual` and `cautious`.
    Direct,
    /// The line runs in the kernel sandbox (bubblewrap, Landlock and seccomp), widened by
    /// exactly these grants for this one call.
    Contained {
        /// The approved widenings; none for a routine call.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        grants: Vec<Grant>,
    },
    /// The line runs in the exit child, outside the sandbox, with the user's full
    /// rights: an approved privilege, persistence, upload or outside exit.
    Unsandboxed,
}

impl Launch {
    /// A contained launch with no grant: the routine case of `auto`.
    pub const fn contained() -> Self {
        Launch::Contained { grants: Vec::new() }
    }

    /// The grants of a contained launch; none for the other launches.
    pub fn grants(&self) -> &[Grant] {
        match self {
            Launch::Contained { grants } => grants,
            Launch::Direct | Launch::Unsandboxed => &[],
        }
    }

    /// True when the call goes through the launcher (`efr-sbx run`), contained or not.
    pub const fn uses_launcher(&self) -> bool {
        matches!(self, Launch::Contained { .. } | Launch::Unsandboxed)
    }
}

/// The variables that `efr login` reads efr's own keys from. They hold efr's keys, so
/// no [`Grant::Env`] names them and no contained call sees them.
pub const EFR_KEY_NAMES: &[&str] = &["OPENAI_API_KEY", "ANTHROPIC_API_KEY"];

/// The sockets of service managers and container engines, each as the last components
/// of its path: `docker.sock` matches `/run/docker.sock` and `/run/user/1000/docker.sock`,
/// and `podman/podman.sock` matches `/run/user/1000/podman/podman.sock`. Through one, a
/// call starts a unit or a container that runs outside the sandbox. The engine and the
/// mount plan both read this one list.
pub const SERVICE_SOCKETS: &[&str] = &[
    "systemd/private",
    "systemd/io.systemd.Manager",
    "docker.sock",
    "podman/podman.sock",
    "containerd.sock",
    "containerd/containerd.sock",
    "crio.sock",
    "crio/crio.sock",
    "buildkit/buildkitd.sock",
    "lxd/unix.socket",
    "incus/unix.socket",
    "libvirt/libvirt-sock",
    "libvirt/virtqemud-sock",
];

/// One widening of the sandbox for one call, after the user (or, from phase A, the
/// classifier) approved an exit. A grant never lifts a mask of an engine secret and
/// never crosses a floor.
///
/// On the wire an object with a `kind` member, such as
/// `{"kind": "write", "path": "/home/u/notes"}` or `{"kind": "open_network"}`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum Grant {
    /// A writable bind of this one path.
    Write {
        /// The path, absolute.
        path: PathBuf,
    },
    /// TCP to one host through the proxy (phase D).
    Host {
        /// The host name, in lower case.
        host: String,
        /// The port.
        port: u16,
    },
    /// No network namespace for this call: the host's network. Masks, write roots,
    /// `no_new_privs` and the socket rules stay.
    OpenNetwork,
    /// A bind of one Unix socket and the right to connect to it.
    Socket {
        /// The socket, absolute.
        path: PathBuf,
    },
    /// A bind of one message bus socket and the right to connect to it.
    Bus {
        /// Which bus.
        bus: BusKind,
    },
    /// A bind of the one control socket of the user's desktop, from the terminal of
    /// the prompt, and the one variable that names it. Never another socket of that
    /// desktop, such as Hyprland's event socket, and never its directory.
    Desktop {
        /// Which desktop.
        desktop: DesktopKind,
    },
    /// A bind of one device node with read, write and ioctl rights.
    Device {
        /// The node, below `/dev`.
        path: PathBuf,
    },
    /// One read mask removed: a sandbox mask, or a credential of a tool. Never for an
    /// engine secret, which is efr's own.
    Unmask {
        /// The masked path, absolute.
        path: PathBuf,
    },
    /// One variable of the shell that the sandbox removes as secret-like, such as a
    /// tool's token, kept for this call. Never one of efr's own names, a socket or a
    /// session variable, or a name of [`EFR_KEY_NAMES`].
    Env {
        /// The variable's name.
        name: String,
    },
    /// The keyring for this call: the call's filtered session bus also passes every
    /// call to the Secret Service (`org.freedesktop.secrets`), so the call can read each
    /// unlocked entry. efr never keeps its own keys there.
    Keyring,
    /// The host's network view with no way to open a network socket: the call keeps
    /// the host's network namespace, and seccomp allows only `AF_UNIX` and `AF_NETLINK`
    /// sockets, and only the `ROUTE` and `SOCK_DIAG` netlink protocols (phase D1).
    NetView,
    /// The call's own filtered socket of `bus` (phase E), a view like `NetView`: the
    /// plan binds `$CALL/bus/<bus>.sock` read-only where the bus is inside, and the
    /// child may connect to it. Never beside a `Bus` grant of the same bus.
    BusFilter {
        /// Which bus.
        bus: BusKind,
    },
    /// A grant that this build does not know. efrd never makes one; the launcher
    /// refuses a spec that holds one.
    #[serde(other)]
    Unknown,
}

impl Grant {
    /// The path the grant names, for the grants that name one.
    pub fn path(&self) -> Option<&Path> {
        match self {
            Grant::Write { path }
            | Grant::Socket { path }
            | Grant::Device { path }
            | Grant::Unmask { path } => Some(path),
            Grant::Host { .. }
            | Grant::Env { .. }
            | Grant::Keyring
            | Grant::OpenNetwork
            | Grant::Bus { .. }
            | Grant::Desktop { .. }
            | Grant::NetView
            | Grant::BusFilter { .. }
            | Grant::Unknown => None,
        }
    }
}

/// A D-Bus message bus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum BusKind {
    /// The system bus, `/run/dbus/system_bus_socket`.
    System,
    /// The user's session bus, below `$XDG_RUNTIME_DIR`.
    Session,
}

/// A desktop whose control socket a [`Grant::Desktop`] binds: the compositor or the
/// window manager that a program such as `hyprctl` or `swaymsg` talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum DesktopKind {
    /// A Wayland compositor, through `$WAYLAND_DISPLAY`.
    Wayland,
    /// An X server on this machine, through a local `$DISPLAY`.
    X11,
    /// Hyprland's control socket, `$XDG_RUNTIME_DIR/hypr/<signature>/.socket.sock`.
    Hyprland,
    /// Sway's IPC socket, `$SWAYSOCK`.
    Sway,
    /// i3's IPC socket, `$I3SOCK`.
    I3,
    /// niri's socket, `$NIRI_SOCKET`.
    Niri,
}

impl DesktopKind {
    /// Every desktop, in the order the docs list them.
    pub const ALL: [DesktopKind; 6] = [
        DesktopKind::Wayland,
        DesktopKind::X11,
        DesktopKind::Hyprland,
        DesktopKind::Sway,
        DesktopKind::I3,
        DesktopKind::Niri,
    ];

    /// The wire form, such as `hyprland` or `x11`, which `needs.desktop` names.
    pub const fn as_str(self) -> &'static str {
        match self {
            DesktopKind::Wayland => "wayland",
            DesktopKind::X11 => "x11",
            DesktopKind::Hyprland => "hyprland",
            DesktopKind::Sway => "sway",
            DesktopKind::I3 => "i3",
            DesktopKind::Niri => "niri",
        }
    }

    /// The environment variable that names the desktop's socket, such as
    /// `HYPRLAND_INSTANCE_SIGNATURE`. A contained call gets this one variable with a
    /// grant.
    pub const fn variable(self) -> &'static str {
        match self {
            DesktopKind::Wayland => "WAYLAND_DISPLAY",
            DesktopKind::X11 => "DISPLAY",
            DesktopKind::Hyprland => "HYPRLAND_INSTANCE_SIGNATURE",
            DesktopKind::Sway => "SWAYSOCK",
            DesktopKind::I3 => "I3SOCK",
            DesktopKind::Niri => "NIRI_SOCKET",
        }
    }

    /// The desktop's name for a person, such as `Hyprland` or `sway`, as its project
    /// writes it.
    pub const fn name(self) -> &'static str {
        match self {
            DesktopKind::Wayland => "Wayland",
            DesktopKind::X11 => "X11",
            DesktopKind::Hyprland => "Hyprland",
            DesktopKind::Sway => "sway",
            DesktopKind::I3 => "i3",
            DesktopKind::Niri => "niri",
        }
    }
}

/// How the sandbox treats the tool caches (`~/.cargo`, `~/.cache` and the others of
/// `sandbox.caches`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
#[non_exhaustive]
pub enum CacheMode {
    /// An overlay per conversation: the sandbox reads the user's cache and writes to a
    /// private upper layer that the user's own builds never see.
    #[default]
    Overlay,
    /// A tmpfs upper layer per call: writes vanish when the call ends.
    Tmp,
    /// The caches stay read-only.
    Readonly,
}

impl CacheMode {
    /// Every mode, in the order the docs list them.
    pub const ALL: [CacheMode; 3] = [CacheMode::Overlay, CacheMode::Tmp, CacheMode::Readonly];

    /// The wire and config form, such as `overlay`.
    pub const fn as_str(self) -> &'static str {
        match self {
            CacheMode::Overlay => "overlay",
            CacheMode::Tmp => "tmp",
            CacheMode::Readonly => "readonly",
        }
    }
}

/// What network a contained call has.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum NetworkMode {
    /// Loopback only. A network need is a `host` exit.
    #[default]
    None,
    /// TCP through the efr proxy to the hosts of the allow list.
    Proxy,
}

impl NetworkMode {
    /// The wire form, such as `none`.
    pub const fn as_str(self) -> &'static str {
        match self {
            NetworkMode::None => "none",
            NetworkMode::Proxy => "proxy",
        }
    }
}

/// Why a turn that asked for one mode runs with a stricter one: `auto` without a
/// working sandbox, or in a project at the home directory, runs as `cautious`, and a
/// `full` turn that a job notice starts runs with at most `auto`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ModeFallback {
    /// The mode that the prompt or the config asked for.
    pub asked: Mode,
    /// Why it was not used, in one sentence, such as `Landlock ABI 6 found; auto needs
    /// 9 (Linux 7.1)`.
    pub reason: String,
}

impl ModeFallback {
    /// The reason of an `auto` turn in a registered project at the home directory or
    /// above it, which is never a write root, so the turn runs as `cautious`.
    pub const HOME_PROJECT_REASON: &str = "auto cannot use your home directory as a project";

    /// The reason of an `auto` turn when the probe says the sandbox is unavailable but
    /// gives no reason of its own.
    pub const UNAVAILABLE_REASON: &str = "the sandbox is not available";

    /// The reason of a full conversation's turn that a job notice started: such a turn
    /// runs with at most `auto`.
    pub const WAKE_REASON: &str = "a turn that a job notice starts runs with at most auto";

    /// The reason of a local turn whose prompt names no mode while the conversation's
    /// pick is `full` (`EffectiveSettings::mode_pick`): such a turn runs with at most
    /// `auto`, because only a prompt that names `full` runs in full mode.
    pub const CARRIED_FULL_REASON: &str = "full mode needs ,mode full in this terminal";
}

#[cfg(test)]
mod tests;
