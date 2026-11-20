//! ssh control sockets (v0.0.5, OQS17 of the v0.0.4 shell items).
//!
//! An ssh control socket is a logged-in session. A process that connects to it runs
//! commands on the remote host with no key and no password, and the host on the line
//! does not choose the session: `ssh -S sock other-host cmd` runs `cmd` on the host of
//! the master that made `sock`. So the naming rule of the reviewer cannot check a
//! socket of `needs.sockets` that is one, and only the user approves it.
//! [`matches_pattern`] reads a `ControlPath` of the user's ssh config, which efrd gives
//! to [`Locations::with_ssh_control_path`](crate::Locations::with_ssh_control_path): a
//! socket at such a place counts as a credential agent's socket.
//!
//! The DS13 sentence of the shell tool's description still tells the model not to
//! make or use a control socket.

/// The note of the question for an exit of an ssh control socket.
pub(crate) const CONTROL_NOTE: &str = "it makes or uses an ssh control socket: a logged-in session that runs commands on its \
     host with no key";

/// True when `path` matches the ssh `ControlPath` `pattern`, whose `~` the caller
/// expanded. Each `%` token (`%C`, `%h`, `%r@%h:%p`) and each `${NAME}` matches any run
/// of characters, also one with a `/`, so a pattern can only match more paths, which
/// only adds questions. `%%` is a `%`. A pattern of `none` matches nothing.
pub(crate) fn matches_pattern(pattern: &str, path: &str) -> bool {
    if pattern.eq_ignore_ascii_case("none") {
        return false;
    }
    let parts = literal_parts(pattern);
    let Some((first, rest)) = parts.split_first() else { return false };
    let Some(mut tail) = path.strip_prefix(first.as_str()) else { return false };
    let Some((last, middle)) = rest.split_last() else { return tail.is_empty() };
    for part in middle {
        match tail.find(part.as_str()) {
            Some(at) => tail = &tail[at + part.len()..],
            None => return false,
        }
    }
    tail.ends_with(last.as_str())
}

/// The literal parts of a `ControlPath` pattern between its tokens: `/tmp/%r@%h` gives
/// `["/tmp/", "@", ""]`. Two tokens in a row give an empty part between them.
fn literal_parts(pattern: &str) -> Vec<String> {
    let mut parts = vec![String::new()];
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '%' => match chars.next() {
                Some('%') => parts.last_mut().into_iter().for_each(|part| part.push('%')),
                _ => parts.push(String::new()),
            },
            '$' if chars.peek() == Some(&'{') => {
                for c in chars.by_ref() {
                    if c == '}' {
                        break;
                    }
                }
                parts.push(String::new());
            }
            c => parts.last_mut().into_iter().for_each(|part| part.push(c)),
        }
    }
    parts
}

#[cfg(test)]
mod tests;
