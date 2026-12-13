//! `hello`: the first request on every connection.

use std::ops::RangeInclusive;
use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{Capabilities, ConversationId, DaemonId, DeviceId, Origin, ProveContext};

/// The params of `hello`, the first request on every connection.
///
/// The daemon answers a `protocol` other than its own with `protocol_mismatch` before any
/// other method runs, and it records the rest as the connection's context for logs and
/// for the origin of the prompts that the connection sends.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Hello {
    /// The client's [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
    pub protocol: u32,
    /// The kind of surface the client is. A connection on the tailnet listener is always
    /// treated as [`Origin::Phone`], whatever it claims.
    pub origin: Origin,
    /// The client program and its version, such as `efr 0.1.0`, for logs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client: Option<String>,
    /// What the client supports.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// The client's terminal, when it runs in one. The daemon ignores it on the
    /// tailnet listener: a remote device sits at no terminal of the computer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tty: Option<String>,
    /// The client's process id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pid: Option<u32>,
    /// The enrolled device that is connecting. Only remote connections send it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<DeviceId>,
}

/// The result of `hello`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HelloResult {
    /// The daemon's identity. Clients pin it and warn when it changes.
    pub daemon_id: DaemonId,
    /// The daemon's [`PROTOCOL_VERSION`](crate::PROTOCOL_VERSION).
    pub protocol: u32,
    /// The daemon's build version, such as `0.1.0`.
    pub version: String,
    /// What the daemon offers on this connection.
    #[serde(default)]
    pub capabilities: Capabilities,
    /// Where the daemon keeps its files. A connection of the tailnet listener gets
    /// empty paths: they name local directories that a remote device has no use for.
    pub paths: DaemonPaths,
    /// A fresh random nonce for this connection, as unpadded base64url. A remote device
    /// proves its key by signing it together with `daemon_id`, `protocol` and the facts
    /// of `prove` (see [`ProveMessage`](crate::ProveMessage)); the Unix socket ignores
    /// it.
    pub challenge: String,
    /// The Tailscale facts that a remote device signs with `challenge` for
    /// `device.prove`. Only a connection of the tailnet listener gets it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prove: Option<ProveContext>,
}

/// Directories of the daemon that clients show to the user.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct DaemonPaths {
    /// The parent of every conversation's `$SCRATCH` directory.
    pub scratch_root: PathBuf,
    /// The daemon's data directory: the database, recordings and secrets.
    pub data_dir: PathBuf,
}

/// The id tails that the name of a scratch directory ends in, in hex digits, in the
/// order that efrd tries them. A UUIDv7 ends in random bits, so 8 digits rarely collide
/// and the whole id never does.
pub const SCRATCH_TAILS: [usize; 3] = [8, 12, 32];

/// The counters that efrd tries after the whole id, for a name that something else
/// holds: `<...>-<whole id>-2` to `-9`.
pub const SCRATCH_COUNTERS: RangeInclusive<u32> = 2..=9;

/// True when `name`, one directory below [`DaemonPaths::scratch_root`], can be the
/// `$SCRATCH` of conversation `id` by its tail: the name ends in `-` and the last 8, 12
/// or 32 hex digits of the id, or in `-<whole id>-<n>` for an `n` of
/// [`SCRATCH_COUNTERS`]. The part before the tail (the day and the title) does not
/// count, because a title that changed gives another name. It reads no file, so the
/// marker in the directory stays the only proof; two ids with the same last 8 digits
/// are rare, but each passes for the dir of the other.
///
/// ```
/// use efr_protocol::{ConversationId, scratch_name_is_of};
///
/// let id: ConversationId = "019a9b11-2c3d-7e4f-8a5b-6c7d8e9f0a1b".parse().unwrap();
/// assert!(scratch_name_is_of("2026-10-04-fix-tests-8e9f0a1b", id));
/// assert!(scratch_name_is_of("2026-10-04-6c7d8e9f0a1b", id));
/// assert!(scratch_name_is_of("2026-10-04-fix-tests-019a9b112c3d7e4f8a5b6c7d8e9f0a1b-2", id));
/// assert!(!scratch_name_is_of("2026-10-04-fix-tests-00000000", id));
/// assert!(!scratch_name_is_of("8e9f0a1b", id));
/// assert!(!scratch_name_is_of("2026-10-04-fix-tests-019a9b112c3d7e4f8a5b6c7d8e9f0a1b-10", id));
/// ```
#[must_use]
pub fn scratch_name_is_of(name: &str, id: ConversationId) -> bool {
    let mut buffer = uuid::Uuid::encode_buffer();
    let hex: &str = id.as_uuid().simple().encode_lower(&mut buffer);
    let ends_in = |name: &str, tail: &str| {
        name.strip_suffix(tail)
            .and_then(|head| head.strip_suffix('-'))
            .is_some_and(|head| !head.is_empty())
    };
    let counted = name
        .rsplit_once('-')
        // NOTE: efrd writes the counter as one plain digit; `+5` and `05` parse too.
        .filter(|(_, counter)| {
            !counter.starts_with(['0', '+'])
                && counter.parse::<u32>().is_ok_and(|counter| SCRATCH_COUNTERS.contains(&counter))
        })
        .is_some_and(|(head, _)| ends_in(head, hex));
    counted || SCRATCH_TAILS.iter().any(|len| ends_in(name, &hex[hex.len().saturating_sub(*len)..]))
}
