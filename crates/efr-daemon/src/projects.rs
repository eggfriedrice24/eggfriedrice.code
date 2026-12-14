//! The project registry as clients change it: `projects.list`, `admin.project_add`,
//! `admin.project_rename`, `admin.project_icon` and `admin.project_remove`, for
//! `efr project list`, `add`, `rename`, `icon` and `remove`.
//!
//! The registry file belongs to `efr-scope`; the daemon is the one place that changes
//! it for a client, because the CLI may not depend on `efr-scope`. A change keeps the
//! file's comments and its link into a dotfiles repository (`efr_scope::RegistryEdit`),
//! runs one at a time, and is followed by a reload, so the permission engine trusts a
//! new project from the next tool call on. The model reaches them only by running
//! `efr` in its shell, which no built-in rule of any mode allows, so that asks unless
//! a rule of the user's allows it. The reload after a change also writes the projects
//! again for the zsh plugin's scope marker (`projects_file.rs`). A change that adds a
//! project while full work runs is written, but the config hold keeps it back like a
//! hand edit (`registry.rs`): the reload in the answer says so, and `projects.list`
//! shows the projects that run.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use efr_protocol::{
    AdminProjectAdd, AdminProjectIcon, AdminProjectRemove, AdminProjectRename, ProjectId,
    ProjectInfo,
};
use efr_scope::{Discovery, Project, RegistryEdit, ScopeError, check_icon};
use efr_stdx::id::uuid_v7;

use crate::DaemonError;
use crate::state::State;

/// How often a change is planned again when the file changed between its read and its
/// write.
const ATTEMPTS: usize = 3;

/// `project` as the protocol carries it.
pub(crate) fn info(project: &Project) -> ProjectInfo {
    ProjectInfo {
        id: project.id(),
        root: project.root().to_path_buf(),
        name: project.name().map(str::to_owned),
        icon: project.icon().map(str::to_owned),
    }
}

/// Every registered project, as efrd uses them now: while the config hold keeps a change
/// of the file back, the projects that run (`registry.rs`).
pub(crate) async fn list(state: &State) -> Result<Vec<ProjectInfo>, DaemonError> {
    let registry = state.registry.read().await?;
    Ok(registry.projects().iter().map(info).collect())
}

/// Registers the project that `params` names, and returns it with the file that was
/// written.
pub(crate) async fn add(
    state: &State,
    params: AdminProjectAdd,
) -> Result<(ProjectInfo, PathBuf), DaemonError> {
    let root = root_to_add(state, &params).await?;
    let name = params
        .name
        .filter(|name| !name.trim().is_empty())
        .or_else(|| root.file_name().and_then(|name| name.to_str()).map(str::to_owned));
    let id = ProjectId::from_uuid(uuid_v7(&*state.clock, &*state.rng));
    let file = state.registry.file().to_path_buf();
    let lock = std::sync::Arc::clone(&state.registry_writes);
    let added = blocking("admin.project_add", move || {
        change(&file, &lock, |edit| {
            edit.register(id, root.clone(), name.clone())
                .map(|project| info(&project))
                .map_err(|source| DaemonError::Registry { source })
        })
    })
    .await?;
    Ok(added)
}

/// Gives the project that `params` names the name `params.name`, and returns it with
/// the file that was written. A project that has this name already is returned as it
/// is, and the file stays as it was.
pub(crate) async fn rename(
    state: &State,
    params: AdminProjectRename,
) -> Result<(ProjectInfo, PathBuf), DaemonError> {
    if params.name.trim().is_empty() {
        return Err(DaemonError::InvalidParams { reason: "the name is empty" });
    }
    let AdminProjectRename { path, name, git_root } = params;
    change_project(state, "admin.project_rename", path, git_root, move |edit, root| {
        edit.rename(root, &name)
    })
    .await
}

/// Gives the project that `params` names the icon `params.icon`, or takes its icon
/// away when that is `None`, and returns it with the file that was written. A project
/// that has this icon already, or no icon to take away, is returned as it is, and the
/// file stays as it was. An icon that breaks [`check_icon`] is refused before anything
/// is read.
pub(crate) async fn icon(
    state: &State,
    params: AdminProjectIcon,
) -> Result<(ProjectInfo, PathBuf), DaemonError> {
    if let Some(icon) = &params.icon {
        check_icon(icon).map_err(|problem| DaemonError::Registry {
            source: ScopeError::InvalidIcon { problem },
        })?;
    }
    let AdminProjectIcon { path, icon, git_root } = params;
    change_project(state, "admin.project_icon", path, git_root, move |edit, root| {
        edit.set_icon(root, icon.as_deref())
    })
    .await
}

/// Applies `apply` to the project that the absolute directory `path` names, writes
/// the file, and returns the project with the file that was written. With `git_root`
/// the root is found as `add` finds it; without, a path that matches no root is tried
/// in its real form too, as for a remove. `apply` gets a root and returns the changed
/// project, or `None` when no project has that root.
async fn change_project(
    state: &State,
    task: &'static str,
    path: PathBuf,
    git_root: bool,
    apply: impl Fn(&mut RegistryEdit, &Path) -> Result<Option<Project>, ScopeError> + Send + 'static,
) -> Result<(ProjectInfo, PathBuf), DaemonError> {
    if !path.is_absolute() {
        return Err(DaemonError::InvalidParams { reason: "the path must be absolute" });
    }
    let found = if git_root { Some(root_of(state, &path, true).await?) } else { None };
    let file = state.registry.file().to_path_buf();
    let lock = std::sync::Arc::clone(&state.registry_writes);
    blocking(task, move || {
        let roots: Vec<PathBuf> = match found {
            Some(root) => vec![root],
            None => {
                let real = std::fs::canonicalize(&path).ok();
                std::iter::once(path).chain(real).collect()
            }
        };
        change(&file, &lock, |edit| {
            for root in &roots {
                let changed =
                    apply(edit, root).map_err(|source| DaemonError::Registry { source })?;
                if let Some(project) = changed {
                    return Ok(info(&project));
                }
            }
            let path = roots.first().cloned().unwrap_or_default();
            Err(DaemonError::ProjectNotRegistered { path })
        })
    })
    .await
}

/// Takes the project whose root is `params.path` out of the registry, and returns it
/// with the file that was written.
pub(crate) async fn remove(
    state: &State,
    params: AdminProjectRemove,
) -> Result<(ProjectInfo, PathBuf), DaemonError> {
    let path = params.path;
    if !path.is_absolute() {
        return Err(DaemonError::InvalidParams { reason: "the path must be absolute" });
    }
    let file = state.registry.file().to_path_buf();
    let lock = std::sync::Arc::clone(&state.registry_writes);
    let removed = blocking("admin.project_remove", move || {
        // NOTE: the root is registered with links resolved, and the user may name it
        // through a link, so a path that matches no root is tried in its real form too.
        let real = std::fs::canonicalize(&path).ok();
        change(&file, &lock, |edit| {
            let registry = |source| DaemonError::Registry { source };
            let mut removed = edit.remove_root(&path).map_err(registry)?;
            if removed.is_none()
                && let Some(real) = &real
            {
                removed = edit.remove_root(real).map_err(registry)?;
            }
            match removed {
                Some(project) => Ok(info(&project)),
                None => Err(DaemonError::ProjectNotRegistered { path: path.clone() }),
            }
        })
    })
    .await?;
    Ok(removed)
}

/// The root that `params` registers: the root of [`root_of`], which with `git_root`
/// may not be the home directory, `/` or a directory above the home directory.
async fn root_to_add(state: &State, params: &AdminProjectAdd) -> Result<PathBuf, DaemonError> {
    if !params.path.is_absolute() {
        return Err(DaemonError::InvalidParams { reason: "the path must be absolute" });
    }
    let root = root_of(state, &params.path, params.git_root).await?;
    // NOTE: a project lets the auto mode write freely below its root, so the home
    // directory or `/` is a project only when the user names it, never because a
    // command ran there.
    if params.git_root && state.engine_parts.home.is_at_or_above(&root) {
        return Err(DaemonError::ProjectRootTooWide { root });
    }
    Ok(root)
}

/// The root that the absolute directory `path` names: the directory with links
/// resolved, or with `git_root` the root of the git work tree that holds it, else the
/// directory.
async fn root_of(state: &State, path: &Path, git_root: bool) -> Result<PathBuf, DaemonError> {
    let given = path.to_path_buf();
    let dir = blocking("project root", move || {
        Ok(std::fs::canonicalize(&given).ok().filter(|real| real.is_dir()))
    })
    .await?;
    let Some(dir) = dir else {
        return Err(DaemonError::ProjectRootMissing { path: path.to_path_buf() });
    };
    if !git_root {
        return Ok(dir);
    }
    match state.git.discover(&dir, &state.engine_parts.home).await {
        Ok(Discovery::WorkTree(repo)) => Ok(repo.root),
        Ok(Discovery::NotARepository | Discovery::Guarded { .. }) => Ok(dir),
        Err(source) => Err(DaemonError::Registry { source }),
    }
}

/// Applies `plan` to the registry file at `file` and writes it, one change at a time,
/// planning again when the file changed in between. Returns what `plan` returned and
/// the file that was written. It blocks; async callers run it in `spawn_blocking`.
fn change<T>(
    file: &Path,
    lock: &Mutex<()>,
    mut plan: impl FnMut(&mut RegistryEdit) -> Result<T, DaemonError>,
) -> Result<(T, PathBuf), DaemonError> {
    // The lock guards no data, so a poisoned one still serializes the writes.
    let _writing = lock.lock().unwrap_or_else(PoisonError::into_inner);
    let mut attempt = 0;
    loop {
        attempt += 1;
        let mut edit =
            RegistryEdit::open(file).map_err(|source| DaemonError::Registry { source })?;
        let value = plan(&mut edit)?;
        match edit.save() {
            Ok(()) => return Ok((value, edit.target().to_path_buf())),
            Err(ScopeError::RegistryChanged { .. }) if attempt < ATTEMPTS => {}
            Err(source) => return Err(DaemonError::Registry { source }),
        }
    }
}

/// Runs `work` on the blocking pool.
async fn blocking<T: Send + 'static>(
    task: &'static str,
    work: impl FnOnce() -> Result<T, DaemonError> + Send + 'static,
) -> Result<T, DaemonError> {
    tokio::task::spawn_blocking(work).await.map_err(|_| DaemonError::TaskPanicked { task })?
}

#[cfg(test)]
mod tests;
