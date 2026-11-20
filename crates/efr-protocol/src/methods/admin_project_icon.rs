//! `admin.project_icon`: give a registered project an icon, or take it away, for
//! `efr project icon`.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AdminConfigReloadResult, ProjectInfo};

/// The params of `admin.project_icon`, an admin method (Unix socket only).
///
/// The daemon writes the icon as `icon` in the project's entry of `projects.toml`,
/// apart from its name, keeping the project's id, its place and the file's comments,
/// and reloads, so the prompt corner shows the icon in place of the name at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminProjectIcon {
    /// An absolute directory: the root of the project, as given or with symbolic links
    /// resolved.
    pub path: PathBuf,
    /// The new icon: one plain emoji or symbol, one grapheme cluster of 1 or 2 columns
    /// with no control character. The daemon refuses a sequence joined by U+200D, a
    /// flag, a skin tone and a variation selector, because zsh and the terminal count
    /// their width differently. A Nerd Font glyph is allowed. Absent or null takes the
    /// icon away.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    /// True to find the project by the root of the git work tree that holds `path`
    /// instead, or `path` itself when none does, as `admin.project_add` finds the root
    /// to register. False when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub git_root: bool,
}

/// The result of `admin.project_icon`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminProjectIconResult {
    /// The project with its new icon, or without one.
    pub project: ProjectInfo,
    /// The file that was written: `projects.toml`, or the file behind it when it is a
    /// symbolic link. A project that had the icon already, or had none to take away,
    /// leaves it as it was.
    pub file: PathBuf,
    /// The reload after the write, as for `admin.project_add`.
    pub reload: AdminConfigReloadResult,
}
