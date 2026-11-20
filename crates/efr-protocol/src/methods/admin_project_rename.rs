//! `admin.project_rename`: give a registered project a new name, for
//! `efr project rename`.

use std::path::PathBuf;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{AdminConfigReloadResult, ProjectInfo};

/// The params of `admin.project_rename`, an admin method (Unix socket only).
///
/// The daemon changes the name in `projects.toml` in its config root, keeping the
/// project's id, its place and the file's comments, and reloads, so the prompt corner
/// shows the new name at once.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminProjectRename {
    /// An absolute directory: the root of the project, as given or with symbolic links
    /// resolved.
    pub path: PathBuf,
    /// The new name for people. The daemon refuses a name that is empty or only blanks.
    pub name: String,
    /// True to find the project by the root of the git work tree that holds `path`
    /// instead, or `path` itself when none does, as `admin.project_add` finds the root
    /// to register. False when absent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub git_root: bool,
}

/// The result of `admin.project_rename`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AdminProjectRenameResult {
    /// The project with its new name.
    pub project: ProjectInfo,
    /// The file that was written: `projects.toml`, or the file behind it when it is a
    /// symbolic link. A project that had the name already leaves it as it was.
    pub file: PathBuf,
    /// The reload after the write, as for `admin.project_add`.
    pub reload: AdminConfigReloadResult,
}
