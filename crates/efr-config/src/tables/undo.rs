//! `[undo]`: `efr undo`, which takes back the file and ref changes of a turn from efr's
//! snapshots (efr's auto spec, section 10.5, phase B).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// `[undo]`: whether `efr undo` can take back a turn. The snapshots themselves are in
/// `[snapshot]`. Every key applies from the next call or undo.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct UndoSettings {
    /// `false` turns undo off: `efr undo` refuses, and the end of a turn shows no undo
    /// hint. `auto` still does not review a delete inside the write roots, so nothing
    /// brings such files back: efrd logs one warning at start, and `efr status` shows
    /// it.
    pub enabled: bool,
}

impl Default for UndoSettings {
    fn default() -> Self {
        UndoSettings { enabled: true }
    }
}
