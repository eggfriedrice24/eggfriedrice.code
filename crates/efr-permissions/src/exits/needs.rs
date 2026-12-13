//! The model's `needs`, normalized into exits.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{
    BusKind, DesktopKind, EFR_KEY_NAMES, ExitKind, ExitSource, Grant, NeedView, Needs,
};

use super::devices::{is_host_device, is_sandbox_device};
use super::envelope::{Envelope, resolve};
use super::{Approver, ExitNeed, Facts, WriteFacts, write_need};
use crate::jobs::service_socket;
use crate::network::{
    HostList, HostVerdict, host_and_port, is_ip_literal, is_web_port, ssh_scheme,
};
use crate::path_class::{normalize, tilde};
use crate::{AutoSupport, Egress};

/// What the exits of `needs` read about the machine: its sandbox's support and the
/// host list of efr's proxy.
pub(super) struct NeedsContext<'a> {
    pub(super) support: &'a AutoSupport,
    pub(super) hosts: &'a HostList,
    /// The forwarded ports of the conversation's running jobs (DS43).
    pub(super) reach: &'a [u16],
}

/// What `needs` gives one shell call (efr's r014 plan, 3.1 and 3.2): its exits, the
/// views that need no exit, and the errors of the needs that efr cannot use or cannot
/// serve in the sandbox.
#[derive(Debug, Default)]
pub(super) struct Outcome {
    pub(super) exits: Vec<ExitNeed>,
    pub(super) views: Vec<Grant>,
    pub(super) errors: Vec<String>,
}

/// What `needs` asks for, each list cut at its limit (efr's r014 plan, 3.1 and 3.2).
///
/// A need that the sandbox gives already is no exit: a write in a write root, a device
/// that every contained call has, a listed host, a forwarded port of a job. A read of
/// efr's own secret and a write of efr's secret or config are floors. A tool's
/// credential (a file, a socket, a variable of `env`, the keyring) is a `masked_read`
/// for one call that only the user, or the reviewer when the user asked for the
/// action, approves.
///
/// Every need that it can serve stays in the sandbox. Only `needs.outside` leaves it.
/// A need that efr cannot use or cannot serve in the sandbox is an error, which the
/// model reads, and the call does not run: a word that names no path, a path that
/// starts with a variable that efr cannot fill in, a write that no contained bind
/// serves (a file that runs code later, a mask, a path at or above a write root or
/// outside the home directory), a word of `hosts` that is no host, a `device` that is
/// no device node, an `unmask` of a folder that no mask hides but that holds hidden
/// paths (an unmask opens exactly the path that it names), and a view that is off on
/// this machine.
///
/// A path of `write` is a contained bind of that path alone (see
/// [`Envelope::declared_write`]): an existing file or directory is bound, and a new
/// path is made by efrd first, as a directory when the word ends with `/`. A synced
/// folder keeps its kind and the user's route.
///
/// A host goes through [`host_and_port`]. With no proxy each host opens the whole
/// network for the call. Under the proxy (DP21) a host that the list denies needs
/// nothing ([`host_notes`] says why). A host name on port 22, or an `ssh://` word on
/// another port, gets a grant of its one host and port on the strict route
/// ([`ProxyRoute::Tunnel`]), also when the list has the host on that port: the proxy
/// carries a raw tunnel for ssh there. When the list has it there with
/// `private = true`, it opens the whole network. Every other host that the list allows
/// on its port needs nothing. `localhost`, an IP address and a port other than 443 and
/// 80 that is no ssh port open the whole network ([`ProxyRoute::Open`]), which only the
/// user, or the reviewer when the user asked for it, approves. An `ssh://` word on port
/// 443 or 80 is an error. Every other host gets a grant of its one host and port. Port
/// 80, from `http://`, means plain `GET` and `HEAD`. `network` opens the whole network
/// on the same strict route.
///
/// A socket of a container engine or a service manager is a `privilege` exit with its
/// socket bound in the sandbox, on the strict route. Each name of `desktop` binds the
/// control socket of that desktop that efrd finds, on the strict route. Each view of
/// `view` is a grant with no exit and no review; the mount view has no grant here,
/// because efrd gives the call its snapshot.
pub(super) fn exits(
    needs: &Needs,
    envelope: &Envelope<'_>,
    dir: Option<&Path>,
    facts: Option<&Facts<'_>>,
    machine: &NeedsContext<'_>,
) -> Outcome {
    let support = machine.support;
    let source = ExitSource::Needs;
    let locations = envelope.locations();
    let mut out = Outcome::default();
    let cx = WriteFacts { facts, support };
    // NOTE: a word that names no path is an error, as is a variable that efr cannot
    // fill in; each word gets one error.
    let path_of = |member: &str, word: &str, errors: &mut Vec<String>| {
        let Some(expanded) = expand(word, facts) else {
            errors.extend(variable_error(word));
            return None;
        };
        let path = resolve(&expanded, dir, locations);
        if path.is_none() {
            errors.push(format!(
                "needs.{member} {:?} is no path that efr can read. Name an absolute path, or \
                 a path that starts with ~/.",
                shown(word)
            ));
        }
        path
    };
    for word in needs.write.iter().take(Needs::MAX_WRITE) {
        let Some(path) = path_of("write", word, &mut out.errors) else { continue };
        let exit = match envelope.declared_write(&path, facts, word.trim().ends_with('/')) {
            Ok(exit) => exit,
            Err(why) => {
                out.errors.push(format!(
                    "needs.write {}: efr cannot open this path in the sandbox ({why}). Use \
                     write_file or edit for a file, or run the one command with \
                     needs.outside.",
                    tilde(&path, locations.home())
                ));
                continue;
            }
        };
        out.exits.extend(write_need(
            envelope,
            &cx,
            exit,
            &path,
            &Arc::from(format!("needs.write {}", path.display())),
            source,
        ));
    }
    for word in needs.hosts.iter().take(Needs::MAX_HOSTS) {
        let Some((host, port)) = host_and_port(word) else {
            out.errors.push(host_error(word));
            continue;
        };
        // NOTE: the call reaches a forwarded port of its jobs on loopback with no
        // grant; [`host_notes`] tells the model.
        if reaches_job(machine.reach, &host, port) {
            continue;
        }
        let (grant, strict) = match support.egress {
            Egress::None => (Grant::OpenNetwork, false),
            Egress::Proxy => match proxy_route(machine.hosts, word, &host, port) {
                ProxyRoute::Listed | ProxyRoute::Denied => continue,
                ProxyRoute::SshOnWebPort => {
                    out.errors.push(format!(
                        "needs.hosts {}: efr's proxy carries only HTTPS on port 443 and plain \
                         HTTP on port 80. Name the host with its ssh port, such as \
                         github.com:22, or needs.network when the server has no other ssh \
                         port.",
                        shown(word)
                    ));
                    continue;
                }
                // NOTE: the whole network takes the strict route, so it never needs
                // less from the user than one host (efr's r014 plan, 3.1).
                ProxyRoute::Open => (Grant::OpenNetwork, true),
                ProxyRoute::Grant => (Grant::Host { host: host.clone(), port }, false),
                // NOTE: the proxy cannot check the bytes of a tunnel that is not TLS, so
                // it keeps the strict route of the whole network that it replaces.
                ProxyRoute::Tunnel => (Grant::Host { host: host.clone(), port }, true),
            },
        };
        let part = match grant {
            Grant::Host { port, .. } if !is_web_port(port) => {
                format!("needs.hosts {host}:{port}")
            }
            _ => format!("needs.hosts {host}"),
        };
        let mut need = ExitNeed::new(ExitKind::Host, part, source);
        need.grants = vec![grant];
        need.hosts = vec![host];
        if strict {
            need.approver = Approver::User;
        }
        out.exits.push(need);
    }
    if needs.network {
        let mut need = ExitNeed::new(ExitKind::Host, "needs.network", source);
        need.grants = vec![Grant::OpenNetwork];
        need.approver = Approver::User;
        need.names = vec!["network".to_owned()];
        out.exits.push(need);
    }
    for view in needs.view.iter().take(Needs::MAX_VIEW) {
        // NOTE: the whole network is the machine's namespace, which holds all that the
        // view shows; [`super::notes`] tells the model.
        if needs.network && *view == NeedView::Network {
            continue;
        }
        match view_grant(*view, support) {
            Ok(Some(grant)) if !out.views.contains(&grant) => out.views.push(grant),
            Ok(_) => {}
            Err(error) => out.errors.push(error),
        }
    }
    for word in needs.sockets.iter().take(Needs::MAX_SOCKETS) {
        let Some(path) = path_of("sockets", word, &mut out.errors) else { continue };
        let ssh = facts.is_some_and(|facts| facts.ssh_sockets.contains(&path));
        out.exits.push(socket(envelope, path, source, ssh));
    }
    if let Some(bus) = needs.bus {
        let mut need = ExitNeed::new(ExitKind::Bus, "needs.bus", source);
        need.grants = vec![Grant::Bus { bus }];
        out.exits.push(need);
    }
    for desktop in needs.desktop.iter().take(Needs::MAX_DESKTOP) {
        let part = format!("needs.desktop {}", desktop.as_str());
        let mut need = ExitNeed::new(ExitKind::DesktopIpc, part, source);
        need.grants = vec![Grant::Desktop { desktop: *desktop }];
        need.approver = Approver::User;
        need.names = vec![desktop.as_str().to_owned()];
        if !out.exits.iter().any(|known| known.grants == need.grants) {
            out.exits.push(need);
        }
    }
    if let Some(device) = &needs.device {
        match normalize(Path::new(device.trim())) {
            Some(path) if is_host_device(&path) => {
                let part = format!("needs.device {}", path.display());
                let mut need = ExitNeed::new(ExitKind::Device, part, source);
                need.grants = vec![Grant::Device { path: path.clone() }];
                need.target = Some(path);
                out.exits.push(need);
            }
            // NOTE: every contained call has this node already.
            Some(path) if is_sandbox_device(&path) => {}
            _ => out.errors.push(format!("needs.device {:?} is no device node.", shown(device))),
        }
    }
    for word in needs.unmask.iter().take(Needs::MAX_UNMASK) {
        let Some(path) = path_of("unmask", word, &mut out.errors) else { continue };
        let part = format!("needs.unmask {}", path.display());
        // NOTE: the envelope's reads also serve the file tools, whose part is the bare
        // path; the part of a need names its member (efr's r014 plan, 3.5).
        let need = if envelope.is_floor_secret(&path) {
            let mut need = ExitNeed::new(ExitKind::Secret, part, source);
            need.target = Some(path);
            need
        } else if let Some(mut need) =
            envelope.credential_read(&path, source).or_else(|| envelope.masked_read(&path, source))
        {
            need.part = part.into();
            need
        } else if let Some(error) = unmask_above_error(&path, locations) {
            // NOTE: an unmask opens exactly the hidden path that it names, so a folder
            // above a hidden path would open nothing with no word to the model (efr's
            // r015 fix plan, C1).
            out.errors.push(error);
            continue;
        } else {
            // NOTE: a path that no built-in mask hides may still be one of the user's
            // mask globs, which only the daemon knows, so it asks all the same.
            let mut need = ExitNeed::new(ExitKind::MaskedRead, part, source);
            need.grants = vec![Grant::Unmask { path: path.clone() }];
            need.target = Some(path);
            need
        };
        out.exits.push(need);
    }
    for name in needs.env.iter().take(Needs::MAX_ENV) {
        out.exits.extend(env_need(name, source));
    }
    if needs.keyring {
        let mut need = ExitNeed::new(ExitKind::MaskedRead, "needs.keyring", source);
        need.grants = vec![Grant::Keyring];
        need.approver = Approver::User;
        need.names = vec!["keyring".to_owned()];
        need.notes.push(KEYRING_NOTE.to_owned());
        out.exits.push(need);
    }
    if needs.outside {
        let mut need = ExitNeed::new(ExitKind::Outside, "needs.outside", source);
        // NOTE: the line then runs with all of the user's rights, and so does the code
        // that it starts and that nobody read, such as a repository's hooks.
        need.approver = Approver::User;
        need.notes.push(OUTSIDE_NOTE.to_owned());
        out.exits.push(need);
    }
    out
}

/// The most hidden paths that the error of a folder unmask names.
const UNMASK_ABOVE_SHOWN: usize = 4;

/// The error for `needs.unmask` of `path`, which no mask hides, when hidden paths are
/// below it, such as `~/.config/gh` above gh's `hosts.yml`; `None` when none is. It
/// names only the logins of tools that an unmask can open, never efr's own secrets or
/// those of the system, such as `/etc/shadow`.
fn unmask_above_error(path: &Path, locations: &crate::Locations) -> Option<String> {
    let below = locations.secrets_below(path);
    if below.is_empty() {
        return None;
    }
    let shown: Vec<String> = below
        .iter()
        .filter(|hidden| locations.credential_root(hidden).as_deref() == Some(hidden.as_path()))
        .take(UNMASK_ABOVE_SHOWN)
        .map(|hidden| tilde(hidden, locations.home()))
        .collect();
    if shown.is_empty() {
        return Some(format!(
            "needs.unmask {} is not hidden, and no unmask opens the hidden paths in it.",
            tilde(path, locations.home())
        ));
    }
    Some(format!(
        "needs.unmask {} is not hidden, but these paths in it are: {}. Name each hidden path \
         that the command needs.",
        tilde(path, locations.home()),
        shown.join(", ")
    ))
}

/// The grant of `view` on a machine with `support`, `None` for the mount view, whose
/// snapshot efrd gives, or the error when the view is off on this machine.
fn view_grant(view: NeedView, support: &AutoSupport) -> Result<Option<Grant>, String> {
    let off = |why: &str, instead: &str| {
        format!("needs.view {view} is off on this machine ({why}). Use needs.{instead}.")
    };
    match view {
        NeedView::Network if support.netview => Ok(Some(Grant::NetView)),
        NeedView::Network => {
            Err(off("network.netview is false, or its self-test failed", "network"))
        }
        NeedView::Mounts if support.mount_view => Ok(None),
        NeedView::Mounts => Err(off("efr has no mount view", "outside")),
        NeedView::SystemBus | NeedView::SessionBus if !support.bus_proxy => {
            Err(off("dbus.proxy is false, or its self-test failed", "bus"))
        }
        NeedView::SystemBus => Ok(Some(Grant::BusFilter { bus: BusKind::System })),
        NeedView::SessionBus => Ok(Some(Grant::BusFilter { bus: BusKind::Session })),
        // NOTE: a view that this build does not know opens nothing.
        _ => Err(format!("needs.view {view} is no view that efr knows.")),
    }
}

/// The error for a word of `needs.hosts` that is no host name in ASCII.
fn host_error(word: &str) -> String {
    let mut error = format!(
        "needs.hosts {:?} is no host. Name a host, or a host and a port, such as gitlab.com or \
         github.com:22.",
        shown(word)
    );
    if !word.is_ascii() {
        error.push_str(" Write a host that is not ASCII in its xn-- form.");
    }
    error
}

/// The error for a path of `needs` that starts with a variable that efr could not fill
/// in, or `None` when it starts with no variable. The text was a note before efr's
/// r014 plan, 3.2.
fn variable_error(word: &str) -> Option<String> {
    let (name, _) = variable_word(word)?;
    Some(format!(
        "${name} in needs names no path: the user's shell has no such variable, or its value \
         is no absolute path. Name the path itself."
    ))
}

/// At most [`NOTE_WORD_CHARS`] characters of a model's word, with no blanks around it.
fn shown(word: &str) -> String {
    word.trim().chars().take(NOTE_WORD_CHARS).collect()
}

/// The variable that `word`, a path of `needs`, starts with, and the rest of the word:
/// `("SSH_AUTH_SOCK", "")` for `$SSH_AUTH_SOCK` and `${SSH_AUTH_SOCK}`, `("XDG_DATA_HOME",
/// "/app")` for `$XDG_DATA_HOME/app`. `None` for a word that starts with no variable
/// name.
pub(crate) fn variable_word(word: &str) -> Option<(&str, &str)> {
    let word = word.trim();
    let rest = word.strip_prefix('$')?;
    let (name, rest) = match rest.strip_prefix('{') {
        Some(braced) => braced.split_once('}')?,
        None => {
            let end =
                rest.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(rest.len());
            rest.split_at(end)
        }
    };
    let valid = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    (valid && (rest.is_empty() || rest.starts_with('/'))).then_some((name, rest))
}

/// `word` with the variable that it starts with ([`variable_word`]) replaced by its
/// value in the hidden shell; the word itself when it starts with none; `None` when
/// efrd gave no value, so the word names nothing ([`variable_error`] tells the model):
/// the hidden shell has no such variable, its value is no absolute path, or its name
/// looks like a secret.
fn expand<'w>(word: &'w str, facts: Option<&Facts<'_>>) -> Option<std::borrow::Cow<'w, str>> {
    expand_with(word, |name| facts?.variable(name))
}

/// `word` with the variable that it starts with replaced by `value` of its name, as
/// [`expand`] does.
pub(super) fn expand_with<'w, 'v>(
    word: &'w str,
    value: impl FnOnce(&str) -> Option<&'v Path>,
) -> Option<std::borrow::Cow<'w, str>> {
    let Some((name, rest)) = variable_word(word) else {
        return Some(std::borrow::Cow::Borrowed(word));
    };
    let value = value(name)?;
    Some(std::borrow::Cow::Owned(format!("{}{rest}", value.display())))
}

/// The note on the question about the keyring.
const KEYRING_NOTE: &str = "the keyring: the call can read every unlocked entry, for this one call";

/// The note on the question about `needs.outside`.
const OUTSIDE_NOTE: &str =
    "runs outside the sandbox with all your rights, with the code that it starts";

/// The exit of a variable that `needs.env` names: a `masked_read` that keeps it for
/// one call ([`Grant::Env`]). A name of efr's own (`EFR_*`, [`EFR_KEY_NAMES`]) is a
/// `config` floor. A word that is no variable name is dropped.
fn env_need(word: &str, source: ExitSource) -> Option<ExitNeed> {
    let name = word.trim().trim_start_matches('$');
    let valid = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !valid {
        return None;
    }
    let part = format!("needs.env {name}");
    let efr_own = name.starts_with("EFR_") || name.starts_with("_EFR_");
    if efr_own || EFR_KEY_NAMES.contains(&name) {
        return Some(ExitNeed::new(ExitKind::Config, part, source));
    }
    let mut need = ExitNeed::new(ExitKind::MaskedRead, part, source);
    need.grants = vec![Grant::Env { name: name.to_owned() }];
    need.approver = Approver::User;
    need.names = vec![name.to_owned()];
    need.notes.push(super::envelope::CREDENTIAL_NOTE.to_owned());
    Some(need)
}

/// The exit of a socket that the model names: a container engine's socket gives root,
/// and so does the socket of a service manager
/// ([`SERVICE_SOCKETS`](crate::SERVICE_SOCKETS), such as
/// `$XDG_RUNTIME_DIR/systemd/private`, which starts any unit outside the sandbox): both
/// are `privilege` exits that only the user approves, with the socket bound in the
/// sandbox ([`Grant::Socket`]). A bus socket is the bus, a
/// display socket the desktop: its grant binds the one control socket that efrd finds
/// for the prompt's terminal, never the named path, and only the user approves it. A
/// socket inside efr's own secret is a `secret` floor, and one of efr's own roots, such
/// as efrd's socket, a `config` floor. A socket in a tool's credential, such as
/// `~/.gnupg/S.gpg-agent`, also lifts that credential's mask. Only the user, or the
/// reviewer when the user asked for the action ([`Approver::User`]), approves a socket
/// under a mask or one of a credential agent ([`is_credential_agent`]), because a key
/// there signs and logs in as the user, and an ssh control socket (`ssh`, a fact of
/// efrd that an ssh process listens there; or a `ControlPath` of the user's ssh
/// config), because it is a logged-in session (OQS17). A credential agent's socket that
/// efrd knows from the environment has the names of [`agent_names`].
fn socket(envelope: &Envelope<'_>, path: PathBuf, source: ExitSource, ssh: bool) -> ExitNeed {
    let part = format!("needs.sockets {}", path.display());
    let locations = envelope.locations();
    let floor = if envelope.is_floor_secret(&path) {
        Some(ExitKind::Secret)
    } else if locations.is_efr_own(&path) || locations.is_write_sealed(&path) {
        Some(ExitKind::Config)
    } else {
        None
    };
    if let Some(kind) = floor {
        let mut need = ExitNeed::new(kind, part, source);
        need.target = Some(path);
        return need;
    }
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or_default();
    let text = path.to_string_lossy();
    let (kind, grant) = if matches!(name, "docker.sock" | "podman.sock" | "containerd.sock")
        || service_socket(&path)
    {
        (ExitKind::Privilege, Grant::Socket { path: path.clone() })
    } else if path == Path::new("/run/dbus/system_bus_socket")
        || path == Path::new("/var/run/dbus/system_bus_socket")
    {
        (ExitKind::Bus, Grant::Bus { bus: BusKind::System })
    } else if (name == "bus" && text.starts_with("/run/user/")) || locations.is_session_bus(&path) {
        (ExitKind::Bus, Grant::Bus { bus: BusKind::Session })
    } else if let Some(desktop) = named_desktop(&path, name) {
        (ExitKind::DesktopIpc, Grant::Desktop { desktop })
    } else {
        (ExitKind::Socket, Grant::Socket { path: path.clone() })
    };
    let mut need = ExitNeed::new(kind, part, source);
    need.grants = vec![grant];
    if kind == ExitKind::Privilege {
        // NOTE: such a socket gives root also in the sandbox, so it takes the strict
        // route, but the call stays in the sandbox with that one socket (efr's r014
        // plan, 3.2), and no job holds it.
        need.approver = Approver::User;
    }
    if kind == ExitKind::Socket {
        // NOTE: a credential agent's socket is a login like any other: the reviewer
        // allows it only when the user asked for the action. So is a socket under a
        // mask, which can be anything, a socket that only looks like an agent's, by a
        // word of its path, and an ssh control socket, as a line with `ssh -S` is.
        // Only a socket that efr knows as an agent's takes the phrases for an agent: a
        // socket under a mask can be anything, so only its own path names it.
        let agent = locations.credential_sockets().iter().any(|known| known == &path);
        let control = ssh || is_ssh_control(&path, locations);
        if agent {
            need.approver = Approver::User;
            need.names = agent_names(&path, locations.home());
            need.notes.push(super::envelope::CREDENTIAL_NOTE.to_owned());
        } else if envelope.is_masked(&path) {
            need.approver = Approver::User;
            need.names = super::names::path_forms(&path, locations.home());
        } else if control || is_credential_agent(&path, locations) {
            need.approver = Approver::User;
        }
        // NOTE: a socket in a tool's credential, such as an agent's socket in
        // `~/.gnupg`, needs the credential's mask lifted to be reached.
        if let Some(root) = locations.credential_root(&path) {
            need.approver = Approver::User;
            need.grants.insert(0, Grant::Unmask { path: root });
        }
        if control {
            need.notes.push(super::control::CONTROL_NOTE.to_owned());
        }
    }
    need.target = Some(path);
    need
}

/// The desktop of a socket path that the model names: an X11 socket in
/// `/tmp/.X11-unix`, a Wayland socket (`wayland-*`), sway's (`sway-ipc*`), i3's
/// (`i3/ipc-socket*`), one of Hyprland's (below a `hypr` dir) or niri's (`niri*`).
pub(crate) fn named_desktop(path: &Path, name: &str) -> Option<DesktopKind> {
    let text = path.to_string_lossy();
    Some(if text.starts_with("/tmp/.X11-unix/") {
        DesktopKind::X11
    } else if name.starts_with("wayland-") {
        DesktopKind::Wayland
    } else if name.starts_with("sway-ipc") {
        DesktopKind::Sway
    } else if name.starts_with("ipc-socket") && text.contains("/i3/") {
        DesktopKind::I3
    } else if text.contains("/hypr/") {
        DesktopKind::Hyprland
    } else if name.starts_with("niri") {
        DesktopKind::Niri
    } else {
        return None;
    })
}

/// The words in a socket's path that mark a credential agent: gpg-agent, ssh-agent,
/// the GNOME keyring and gcr agents, the agents of password managers, and git's
/// credential cache (`~/.cache/git/credential/socket`), which hands out the tokens
/// that it holds.
const AGENT_WORDS: &[&str] =
    &["agent", "ssh", "gnupg", "gpg", "keyring", "gcr", "keyboxd", "credential"];

/// The phrases that name a credential agent's socket in a user message, whatever its
/// path: efr knows such a socket from `$SSH_AUTH_SOCK` or `$GPG_AGENT_INFO`, and the
/// agent of a password manager has a path with no word of its role. "agent" alone
/// names nothing: it is a common word in a prompt to a coding agent.
pub(crate) const AGENT_NAMES: &[&str] =
    &["ssh agent", "ssh-agent", "gpg agent", "gpg-agent", "credential agent"];

/// The forms that name the guarded socket `path` in a user message: its path forms and
/// the phrases of [`AGENT_NAMES`].
fn agent_names(path: &Path, home: &Path) -> Vec<String> {
    let mut forms = super::names::path_forms(path, home);
    forms.extend(AGENT_NAMES.iter().map(|phrase| (*phrase).to_owned()));
    super::names::dedup(forms)
}

/// True when `path` is the place of an ssh control socket that a `ControlPath` of the
/// user's ssh config names
/// ([`Locations::with_ssh_control_path`](crate::Locations::with_ssh_control_path),
/// OQS17).
pub(crate) fn is_ssh_control(path: &Path, locations: &crate::Locations) -> bool {
    let text = path.to_string_lossy();
    locations
        .ssh_control_paths()
        .iter()
        .any(|pattern| super::control::matches_pattern(pattern, &text))
}

/// True when `path` is the socket of a credential agent: one that the daemon knows from
/// the environment ([`Locations::with_credential_socket`](crate::Locations::with_credential_socket)),
/// an ssh control socket of the user's ssh config ([`is_ssh_control`]),
/// or one whose name or dir holds a word of [`AGENT_WORDS`], such as
/// `/run/user/1000/gnupg/S.gpg-agent`, `/tmp/ssh-XXXX/agent.123`,
/// `/run/user/1000/ssh-agent.socket`, `~/.1password/agent.sock` or
/// `~/.cache/git/credential/socket`. A word counts in any
/// case, inside a longer name, so a socket of another program can ask too; that only
/// adds a question.
pub(crate) fn is_credential_agent(path: &Path, locations: &crate::Locations) -> bool {
    if locations.credential_sockets().iter().any(|known| known == path)
        || is_ssh_control(path, locations)
    {
        return true;
    }
    path.components().any(|component| match component {
        std::path::Component::Normal(name) => {
            let name = name.to_string_lossy().to_lowercase();
            AGENT_WORDS.iter().any(|word| name.contains(word))
        }
        _ => false,
    })
}

/// The most characters of a model's word that a note repeats.
const NOTE_WORD_CHARS: usize = 80;

/// The notes for the model about the hosts of `needs` that the sandbox reaches with no
/// grant, one sentence each: a forwarded port of a job, and under the proxy a host that
/// the list allows on its port ([`ProxyRoute::Listed`], so never an ssh port) or that
/// the list denies. A word that is no host is an error of [`exits`].
pub(super) fn host_notes(needs: &Needs, machine: &NeedsContext<'_>) -> Vec<String> {
    let mut notes: Vec<String> = Vec::new();
    for word in needs.hosts.iter().take(Needs::MAX_HOSTS) {
        let note = match host_and_port(word) {
            None => continue,
            Some((host, port)) if reaches_job(machine.reach, &host, port) => format!(
                "[efr: {host}:{port} is a forwarded port of a job of this conversation; a \
                 contained call reaches it on 127.0.0.1 with no needs.hosts entry.]"
            ),
            Some(_) if machine.support.egress == Egress::None => continue,
            Some((host, port)) => match proxy_route(machine.hosts, word, &host, port) {
                ProxyRoute::Listed => format!(
                    "[efr: {host}:{port} is on the allow list of efr's proxy, so the command \
                     reaches it with no needs.hosts entry.]"
                ),
                ProxyRoute::Denied => format!(
                    "[efr: the user's config denies {host}; efr's proxy refuses it, and no \
                     grant opens it.]"
                ),
                ProxyRoute::Open
                | ProxyRoute::Grant
                | ProxyRoute::Tunnel
                | ProxyRoute::SshOnWebPort => continue,
            },
        };
        if !notes.contains(&note) {
            notes.push(note);
        }
    }
    notes
}

/// True when `host` and `port` name a forwarded port of the conversation's running jobs
/// on loopback: `localhost`, `127.0.0.1` or `::1` (as [`host_and_port`] gives `[::1]`)
/// with a port of `reach`. A contained call reaches it through its reach helper, so it
/// needs no grant (DS43).
fn reaches_job(reach: &[u16], host: &str, port: u16) -> bool {
    reach.contains(&port) && matches!(host, "localhost" | "127.0.0.1" | "::1")
}

/// How a host and a port reach the network under efr's proxy (DP20, DP21).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ProxyRoute {
    /// The list allows the host on this port, and it is no ssh route: the proxy lets it
    /// through.
    Listed,
    /// The list denies the host: the proxy refuses it, and no grant opens it.
    Denied,
    /// The proxy cannot serve it: `localhost`, an IP address (the proxy refuses an IP
    /// address that no `[[network.hosts]]` entry lists, and a local or private one in
    /// every case), a port other than 443 and 80 that is no ssh port, or an ssh port
    /// of a host that the list has there with `private = true` (the proxy refuses a
    /// private address for a raw tunnel). Such a host needs the whole network for the
    /// call: a dev server that the user's browser must reach, a service on the host or
    /// the LAN, a client that does not use `HTTPS_PROXY`.
    Open,
    /// A grant of this one host and port for the call.
    Grant,
    /// A grant of this one host and port for ssh: a host name on port 22, or an
    /// `ssh://` word on a port other than 443 and 80, also when the list has the host
    /// on that port. The proxy carries a raw tunnel there, and the call's ssh config
    /// sends ssh through it.
    Tunnel,
    /// An `ssh://` word on port 443 or 80, which the proxy cannot carry: an error.
    SshOnWebPort,
}

/// The route of `host:port`, from the model's `word`, under the proxy's list `hosts`.
/// `host` is in lower case with no trailing dot, as [`host_and_port`] gives it.
///
/// The ssh routes come after a deny and before the allow list (efr's r017 plan, 5.1):
/// the list carries only TLS and plain HTTP, so a host that the list has on its ssh port
/// still needs a grant for its raw tunnel, on the strict route. A host that the list has
/// there with `private = true` takes [`ProxyRoute::Open`], because the proxy refuses a
/// private address for each raw tunnel.
fn proxy_route(hosts: &HostList, word: &str, host: &str, port: u16) -> ProxyRoute {
    let web_port = is_web_port(port);
    let ssh_word = ssh_scheme(word);
    if ssh_word && web_port {
        return ProxyRoute::SshOnWebPort;
    }
    let local = host == "localhost" || host.ends_with(".localhost");
    let name = !local && !is_ip_literal(host);
    let ssh = name && !web_port && (ssh_word || port == 22);
    match hosts.decide(host, port) {
        HostVerdict::Denied => ProxyRoute::Denied,
        HostVerdict::Allowed { private: true, .. } if ssh => ProxyRoute::Open,
        _ if ssh => ProxyRoute::Tunnel,
        HostVerdict::Allowed { .. } => ProxyRoute::Listed,
        HostVerdict::NotListed if name && web_port => ProxyRoute::Grant,
        HostVerdict::NotListed => ProxyRoute::Open,
    }
}
