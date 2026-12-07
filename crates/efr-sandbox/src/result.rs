//! The files of one call dir and [`SandboxResult`], the launcher's `result.json`.
//!
//! The launcher writes `result.json` last, by an atomic rename, after bwrap exited. So
//! when the file exists, no sandboxed process of the call lives any more; efr-shell
//! ends the run on it together with the nonce mark (the spec's section 3.15).

use std::path::PathBuf;

use efr_protocol::{SandboxSummary, SurfaceChange};
use serde::{Deserialize, Serialize};

use crate::SandboxError;

/// `$CALL/spec.json`: the [`SandboxSpec`](crate::SandboxSpec), written by efrd.
pub const SPEC_FILE: &str = "spec.json";
/// `$CALL/line`: the model's line, written by efr-shell, never typed.
pub const LINE_FILE: &str = "line";
/// `$CALL/nonce`: 128 random bits in hex, written by efrd; the end mark carries it.
pub const NONCE_FILE: &str = "nonce";
/// `$CALL/started`: written by the launcher once every bind source is open and the git
/// surface is recorded; efrd then releases the project's plan lock.
pub const STARTED_FILE: &str = "started";
/// `$CALL/apply`: the filtered `cd` and exports for the trusted shell.
pub const APPLY_FILE: &str = "apply";
/// `$CALL/result.json`: the [`SandboxResult`], written last.
pub const RESULT_FILE: &str = "result.json";
/// `$CALL/times`: how long the trusted shell's wrapper took for the snapshot, the
/// launcher and the apply file, in seconds, as `snapshot 0.001 launcher 0.012 apply
/// 0.0001`; only for efrd's debug log.
pub const TIMES_FILE: &str = "times";
/// `$R/sbx/<conversation>/state.json`: the [`SandboxState`](crate::SandboxState).
pub const STATE_JSON_FILE: &str = "state.json";
/// `$R/sbx/<conversation>/state.zsh`: the state for the child shell.
pub const STATE_ZSH_FILE: &str = "state.zsh";
/// `$R/sbx/<conversation>/snapshot.zsh`: the trusted shell's functions, aliases and
/// options, written by the wrapper and, when it is stale, at a prompt.
pub const SNAPSHOT_FILE: &str = "snapshot.zsh";
/// `env`: the trusted shell's exported variables as NUL-separated `NAME=value`
/// entries, at most [`MAX_ENV_BYTES`]. The zsh integration writes
/// `$R/sbx/<conversation>/env` (0600) at a prompt when it changed; efrd copies it into
/// a job's call dir, and the launcher gives the job this environment.
pub const ENV_FILE: &str = "env";
/// The most bytes of an `env` file.
pub const MAX_ENV_BYTES: usize = 1024 * 1024;
/// `$CALL/launcher.log`: a job launcher's stderr, which efrd opens.
pub const LAUNCHER_LOG_FILE: &str = "launcher.log";
/// `$SBX/jobs/<call>/surface-before.json`: the surface guard's record of a contained
/// job's git surface at its start, for `efr-sbx guard-check`.
pub const SURFACE_BEFORE_FILE: &str = "surface-before.json";
/// `$SBX/jobs/<call>/guard.json`: what `efr-sbx guard-check` found ([`GuardReport`]).
pub const GUARD_FILE: &str = "guard.json";

/// The exit status of `efr-sbx guard-check` when it found a change.
pub const GUARD_CHANGED_STATUS: u8 = 3;

/// `guard.json`: what one check of `efr-sbx guard-check` found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuardReport {
    /// Each change that breaks a rule of the guard.
    pub changes: Vec<SurfaceChange>,
    /// True when an entry moved to the quarantine.
    #[serde(default)]
    pub quarantined: bool,
}

/// The exit status of a call whose sandbox did not start, as bwrap uses it.
pub const SETUP_FAILURE_STATUS: i32 = 125;

/// The most bytes a `result.json` may have.
pub const MAX_RESULT_BYTES: usize = 1024 * 1024;

/// What the launcher reports about one call, for efrd. Names only, never values.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SandboxResult {
    /// True when the launcher got past its checks and started bwrap or the exit child.
    pub started: bool,
    /// The child's exit code.
    pub exit_code: Option<i32>,
    /// The signal that ended the child.
    pub signal: Option<i32>,
    /// Why the sandbox did not start: bwrap's setup message, or the inner stage's.
    pub setup_error: Option<String>,
    /// Why the launcher failed after it started bwrap or the exit child, such as a
    /// failed wait: the command may have run.
    pub launch_error: Option<String>,
    /// The state that changed, by name.
    pub summary: SandboxSummary,
    /// The conversation's directory after the call: where the trusted shell is now,
    /// or the sandbox's own directory in the private tmp.
    pub cwd: Option<PathBuf>,
    /// The shell's directory that the sandbox hides, when the call started in scratch.
    pub hidden_cwd: Option<PathBuf>,
    /// The variable names that the environment filter removed.
    pub env_removed: Vec<String>,
    /// False when the records were dropped: "the shell state of this call was not
    /// kept".
    pub state_kept: bool,
    /// How long each step of the launcher took, in order, for efrd's debug log.
    pub timings: Vec<LaunchTiming>,
    /// Why the launcher stopped a job; `None` when the job ended by itself, and for a
    /// call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stop: Option<JobStop>,
    /// The nice value that a job got; `None` for a call.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub nice: Option<u8>,
    /// How many bytes the call wrote to its stderr, the child shell's own lines too;
    /// `None` when the spec did not ask for the count
    /// ([`SandboxSpec::count_stderr`](crate::SandboxSpec::count_stderr)) or the
    /// command did not run.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stderr_bytes: Option<u64>,
    /// Whether the trusted shell's `snapshot.zsh`, which the child shell replays before
    /// the line, turns on `errexit`, `errreturn` or `pipefail`; false when there is no
    /// snapshot. `None` when the spec did not ask
    /// ([`SandboxSpec::check_options`](crate::SandboxSpec::check_options)) or the
    /// launcher could not read the snapshot.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strict_options: Option<bool>,
}

/// The zsh options that can give a line the exit code of another command than its
/// last one: `errexit` and `errreturn` end the line at a failed command, `pipefail`
/// gives a pipeline the code of a failed earlier stage. They are named as the keys of
/// zsh's `options` table, as `snapshot.zsh` names them.
pub const STRICT_OPTIONS: &[&str] = &["errexit", "errreturn", "pipefail"];

/// True when the snapshot `bytes` of the trusted shell turns on an option of
/// [`STRICT_OPTIONS`]: a line that starts with `builtin setopt` names one, in any case
/// and with any underscores, as zsh reads an option name. The line of the snapshot that
/// replays the user's options starts so. A line in the body of a function is indented
/// and does not count: what a function turns on is a limit of the quiet rule.
pub fn snapshot_is_strict(bytes: &[u8]) -> bool {
    bytes.split(|byte| *byte == b'\n').any(|line| {
        let Some(names) = line.strip_prefix(b"builtin setopt ") else { return false };
        names.split(u8::is_ascii_whitespace).any(|name| {
            let name: Vec<u8> =
                name.iter().filter(|byte| **byte != b'_').map(u8::to_ascii_lowercase).collect();
            STRICT_OPTIONS.iter().any(|option| option.as_bytes() == name.as_slice())
        })
    })
}

/// Why the launcher stopped a job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum JobStop {
    /// SIGTERM or SIGHUP: efrd stopped it.
    Signal,
    /// The lifeline ended: efrd is gone.
    Lifeline,
    /// The launcher's own deadline passed: efrd's limit plus the backstop.
    Deadline,
}

/// How long one step of the launcher took, such as `plan` or `bwrap_setup`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LaunchTiming {
    /// The step.
    pub phase: String,
    /// Its time in microseconds.
    pub us: u64,
}

impl SandboxResult {
    /// The status that the launcher exits with and the shell reports: 125 for a setup
    /// failure, 128 plus the signal, else the exit code.
    pub fn status(&self) -> i32 {
        if self.setup_error.is_some() {
            return SETUP_FAILURE_STATUS;
        }
        match (self.signal, self.exit_code) {
            (Some(signal), _) => 128 + signal,
            (None, Some(code)) => code,
            (None, None) => SETUP_FAILURE_STATUS,
        }
    }

    /// The result as the bytes of `result.json`.
    pub fn to_json(&self) -> Result<Vec<u8>, SandboxError> {
        serde_json::to_vec(self).map_err(|source| SandboxError::Json { what: "result", source })
    }

    /// Reads `result.json`.
    pub fn from_json(bytes: &[u8]) -> Result<SandboxResult, SandboxError> {
        if bytes.len() > MAX_RESULT_BYTES {
            return Err(SandboxError::TooLarge {
                what: "result",
                len: bytes.len(),
                max: MAX_RESULT_BYTES,
            });
        }
        serde_json::from_slice(bytes)
            .map_err(|source| SandboxError::Json { what: "result", source })
    }
}

/// The nonce in lowercase hex, as `$CALL/nonce` and the end mark hold it.
pub fn nonce_hex(nonce: &[u8; 16]) -> String {
    nonce.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The nonce of a hex text of exactly 32 lowercase hex digits.
pub fn parse_nonce_hex(text: &str) -> Option<[u8; 16]> {
    let bytes = text.as_bytes();
    if bytes.len() != 32 || !bytes.iter().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(b)) {
        return None;
    }
    let mut nonce = [0_u8; 16];
    for (at, slot) in nonce.iter_mut().enumerate() {
        let pair = text.get(at * 2..at * 2 + 2)?;
        *slot = u8::from_str_radix(pair, 16).ok()?;
    }
    Some(nonce)
}

#[cfg(test)]
mod tests;
