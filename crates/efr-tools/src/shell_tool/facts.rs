//! The model's notes from the facts of a contained call or job (r015, plan 3.3 and
//! 3.4): the grants of its launch (F4), the sends that found no route (F3) and the
//! `df` that showed the sandbox's mounts (F5).
//!
//! efr never reads the output for these: the sandboxed program wrote it. Each note is
//! built from what efr's own parts counted or launched, and holds no word of the
//! sandbox: a grant comes from efr's launch, the count from the kernel.

use std::path::Path;

use efr_protocol::{BusKind, Grant};

/// The note after the output of a contained call whose `df` or `findmnt` ran with no
/// mount view (F5).
pub(crate) const MOUNTS_NOTE: &str = "[efr: df showed the mounts of the sandbox, not of the machine. If \
                               the task needs the machine's mounts, call shell again with \
                               needs.view mounts.]";

/// The words of one grant for the model, such as `host gitlab.com:443` or
/// `write ~/notes`; `None` for a grant that this build does not know. A path in the home
/// directory `home` starts with `~`.
pub fn grant_words(grant: &Grant, home: &Path) -> Option<String> {
    let path = |path: &Path| match path.strip_prefix(home) {
        Ok(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Ok(rest) => format!("~/{}", rest.display()),
        Err(_) => path.display().to_string(),
    };
    let bus = |bus: &BusKind| match bus {
        BusKind::System => "system",
        _ => "session",
    };
    Some(match grant {
        Grant::Write { path: target } => format!("write {}", path(target)),
        Grant::Host { host, port } => format!("host {host}:{port}"),
        Grant::OpenNetwork => "network".to_owned(),
        Grant::Socket { path: target } => format!("socket {}", path(target)),
        Grant::Bus { bus: which } => format!("bus {}", bus(which)),
        Grant::Desktop { desktop } => format!("desktop {}", desktop.as_str()),
        Grant::Device { path: target } => format!("device {}", path(target)),
        Grant::Unmask { path: target } => format!("unmask {}", path(target)),
        Grant::Env { name } => format!("env {name}"),
        Grant::Keyring => "keyring".to_owned(),
        Grant::NetView => "view network".to_owned(),
        Grant::BusFilter { bus: which } => format!("view {}_bus", bus(which)),
        _ => return None,
    })
}

/// The grants of a launch as one list for the model, such as
/// `host gitlab.com:443, write ~/notes`; empty with no grant.
pub fn grants_list(grants: &[Grant], home: &Path) -> String {
    let mut words: Vec<String> =
        grants.iter().filter_map(|grant| grant_words(grant, home)).collect();
    words.dedup();
    words.join(", ")
}

/// The note after the output of a contained call that failed (F4): the grants that it
/// really had, so the model asks for the one need that is missing.
pub(crate) fn grants_note(grants: &[Grant], home: &Path) -> String {
    let list = grants_list(grants, home);
    if list.is_empty() {
        "[efr: this ran in the auto sandbox with no grants. If it failed for access, call shell \
         again with the narrowest need that fits.]"
            .to_owned()
    } else {
        format!(
            "[efr: this ran in the auto sandbox with these grants: {list}. If it failed for access \
             to something else, call shell again and add that need.]"
        )
    }
}

/// `count` sends as words: `once`, or `3 times`.
fn times(count: u32) -> String {
    if count == 1 { "once".to_owned() } else { format!("{count} times") }
}

/// What the sandbox refused, for `count` sends with no route, with efr's proxy on when
/// `proxied`: `tried 3 times to reach the network outside efr's proxy, and the sandbox
/// refused it (...)`.
fn tried(count: u32, proxied: bool) -> String {
    let times = times(count);
    if proxied {
        format!(
            "tried {times} to reach the network outside efr's proxy, and the sandbox refused it \
             (ping, DNS, UDP, or a tool that does not use the proxy)"
        )
    } else {
        format!("tried {times} to reach the network, and the sandbox has none")
    }
}

/// The need that the model can name after a send with no route: under the proxy a host
/// need adds a host to the proxy only, so it does not help ping, DNS or UDP.
fn need_advice(proxied: bool) -> &'static str {
    if proxied {
        "needs.network. A host need does not help a tool that uses neither the proxy nor \
         the ssh config"
    } else {
        "needs.hosts for a host, or with needs.network for ping, DNS or UDP"
    }
}

/// The note after the output of a contained call whose sends found no route `count`
/// times (F3); `None` for 0.
pub(crate) fn no_route_note(count: u32, proxied: bool) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "[efr: the command {}. What it printed about the network can be wrong. If the task \
             needs this, call shell again with {}.]",
            tried(count, proxied),
            need_advice(proxied)
        )
    })
}

/// The note in a notice of a job whose sends found no route `count` times (F3), for a
/// watch notice and the end notice; `None` for 0.
pub fn job_no_route_note(count: u32, proxied: bool) -> Option<String> {
    (count > 0).then(|| {
        format!(
            "[efr: the job {}. Its output can be wrong. If the job needs this, start it again \
             with {}.]",
            tried(count, proxied),
            need_advice(proxied)
        )
    })
}

/// The text of the notice of its own that a running job `id` gets once, when its sends
/// first found no route after the start answer, `after_secs` after its start (F3).
pub fn job_refused_text(id: &str, after_secs: u64, count: u32, proxied: bool) -> String {
    let advice = if proxied {
        "needs.network"
    } else {
        "needs.hosts for a host, or with needs.network for ping, DNS or UDP"
    };
    format!(
        "[efr: job {id} hit the sandbox {after_secs} s after its start: it {}. The job still \
         runs, and its output can be wrong. If the job needs this, stop it with job_stop and \
         start it again with {advice}.]",
        tried(count, proxied)
    )
}

/// What the sandbox refused a job in the first seconds after its start, for the start
/// answer: the sends with no route and the hosts that efr's proxy refused.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct JobStartFacts {
    /// The sends that found no route.
    pub no_route: u32,
    /// The hosts that efr's proxy refused, as `host:port`.
    pub blocked: Vec<String>,
}

impl JobStartFacts {
    /// The facts with `no_route` sends that found no route and the `blocked` hosts.
    pub fn new(no_route: u32, blocked: Vec<String>) -> Self {
        JobStartFacts { no_route, blocked }
    }
}

/// How a job stood when its start answer was due.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum JobStartState<'a> {
    /// It still runs after `secs` seconds.
    Running {
        /// The seconds of the wait.
        secs: u64,
    },
    /// It ended after `millis` milliseconds, with `exit_code` or as `state` says.
    Ended {
        /// How long it ran.
        millis: u64,
        /// The exit status of its command, when it exited.
        exit_code: Option<i32>,
        /// The word of its end state, such as `failed`.
        state: &'a str,
    },
}

/// The last line of a job's start answer (plan 3.4): the state after the wait, the
/// grants of a contained job, and what the sandbox refused it in that time. `grants` is
/// `None` for a job outside the sandbox.
pub fn job_start_note(
    state: JobStartState<'_>,
    grants: Option<&str>,
    proxied: bool,
    facts: &JobStartFacts,
) -> String {
    let secs = match state {
        JobStartState::Running { secs } => secs,
        JobStartState::Ended { millis, exit_code, state } => {
            let ran = format!("{}.{} s", millis / 1000, (millis % 1000) / 100);
            let how = match exit_code {
                Some(code) => format!("with exit code {code}"),
                None => format!("as {state}"),
            };
            return format!(
                "[efr: the job ended after {ran} {how}. The first lines of its output follow.]"
            );
        }
    };
    let Some(grants) = grants else {
        return format!("[efr: after {secs} s the job still runs.]");
    };
    let mut text = if grants.is_empty() {
        format!(
            "[efr: after {secs} s the job still runs, in the auto sandbox with no grants. Its \
             scripts and programs get nothing more."
        )
    } else {
        format!(
            "[efr: after {secs} s the job still runs, in the auto sandbox with these grants: {grants}."
        )
    };
    let mut refused: Vec<String> = Vec::new();
    if facts.no_route > 0 {
        let tries = if facts.no_route == 1 { "try" } else { "tries" };
        let outside = if proxied { " outside efr's proxy" } else { "" };
        refused.push(format!("{} {tries} to reach the network{outside}", facts.no_route));
    }
    if !facts.blocked.is_empty() {
        refused.push(format!("the proxy refused {}", facts.blocked.join(", ")));
    }
    if refused.is_empty() {
        text.push(']');
        return text;
    }
    let mut needs: Vec<&str> = Vec::new();
    if facts.no_route > 0 {
        needs.push("needs.network (for ping, DNS, UDP)");
    }
    // NOTE: with no proxy no host is known, so the text names none (r015 review, N6).
    if !facts.blocked.is_empty() {
        needs.push("needs.hosts (for that host)");
    } else if facts.no_route > 0 && !proxied {
        needs.push("needs.hosts (for a host)");
    }
    text.push_str(&format!(
        " In that time the sandbox refused it: {}. Its output can be wrong. If the job needs \
         this, stop it with job_stop and start it again with {}.]",
        refused.join("; "),
        needs.join(" or ")
    ));
    text
}

#[cfg(test)]
mod tests;
