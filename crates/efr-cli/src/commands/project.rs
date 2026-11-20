//! `efr project`: list, add, rename and remove the projects of the registry,
//! `projects.toml` in the config root, through the daemon.
//!
//! A registered project is where the `auto` mode writes freely and runs the project's
//! build, test and git commands, and where `cautious` writes freely. The daemon owns the
//! change, because `efr-scope` owns the file and the CLI does not depend on it: it keeps
//! the file's comments and its link, and reloads, so the engine trusts the change from
//! the next tool call on.
//!
//! - `add [PATH]` registers PATH, with links resolved. Without PATH, it registers the
//!   root of the git work tree that holds the current directory, or the directory
//!   itself; the daemon then refuses the home directory and `/`, which only a named
//!   PATH registers.
//! - `rename NAME [PATH]` gives the project with the root PATH the name NAME. Without
//!   PATH, it finds the root as `add` does. The project keeps its id, and the reload
//!   after the change writes the projects file of the prompt corner, so the corner
//!   shows the new name at the next prompt line.
//! - `list` prints one line per project: its name and its root.
//! - `remove PATH` takes the project with that root out.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use efr_protocol::{
    AdminConfigReloadResult, AdminProjectAdd, AdminProjectAddResult, AdminProjectRemove,
    AdminProjectRemoveResult, AdminProjectRename, AdminProjectRenameResult, Method, Origin,
    ProjectInfo, ProjectsList, ProjectsListResult,
};
use efr_render::RenderOptions;
use unicode_width::UnicodeWidthStr as _;

use crate::cli::ProjectCommand;
use crate::context::Context;
use crate::error::CliError;
use crate::format::sandbox::tilde;
use crate::format::{self, Tone};
use crate::live::effective_width;
use crate::output::Output;

/// What `list` shows for a project without a name.
const NO_NAME: &str = "-";

pub(crate) async fn run(
    ctx: &Context,
    out: &mut Output,
    command: &ProjectCommand,
) -> Result<(), CliError> {
    match command {
        ProjectCommand::List => {
            let client = ctx.connect(Origin::Cli, None).await?;
            let list: ProjectsListResult =
                client.call(Method::ProjectsList(ProjectsList {})).await?;
            out.out(&listing(&list))
        }
        ProjectCommand::Add { path, name } => {
            let (path, git_root) = target(ctx, path.as_deref())?;
            let client = ctx.connect(Origin::Cli, None).await?;
            let params = AdminProjectAdd { path, name: name.clone(), git_root };
            let added: AdminProjectAddResult = client.call(Method::AdminProjectAdd(params)).await?;
            let options = ctx.render_options(effective_width(ctx.screen.size()));
            out.out(&changed_line("added", &added.project, ctx.home.as_deref(), &options))?;
            reload_outcome(out, &added.reload);
            Ok(())
        }
        ProjectCommand::Rename { name, path } => {
            let (path, git_root) = target(ctx, path.as_deref())?;
            let client = ctx.connect(Origin::Cli, None).await?;
            let params = AdminProjectRename { path, name: name.clone(), git_root };
            let renamed: AdminProjectRenameResult =
                client.call(Method::AdminProjectRename(params)).await?;
            let options = ctx.render_options(effective_width(ctx.screen.size()));
            out.out(&changed_line("renamed", &renamed.project, ctx.home.as_deref(), &options))?;
            reload_outcome(out, &renamed.reload);
            Ok(())
        }
        ProjectCommand::Remove { path } => {
            let path = absolute(ctx, path)?;
            let client = ctx.connect(Origin::Cli, None).await?;
            let removed: AdminProjectRemoveResult =
                client.call(Method::AdminProjectRemove(AdminProjectRemove { path })).await?;
            let options = ctx.render_options(effective_width(ctx.screen.size()));
            out.out(&changed_line("removed", &removed.project, ctx.home.as_deref(), &options))?;
            reload_outcome(out, &removed.reload);
            Ok(())
        }
    }
}

/// The directory that `add` and `rename` send, and whether the daemon takes the git
/// work tree that holds it: `path` against the current directory, or without one the
/// current directory with the work tree.
fn target(ctx: &Context, path: Option<&Path>) -> Result<(PathBuf, bool), CliError> {
    match path {
        Some(path) => Ok((absolute(ctx, path)?, false)),
        None => Ok((ctx.cwd.clone().ok_or(CliError::NoWorkingDirectory)?, true)),
    }
}

/// `path` against the current directory, without resolving anything: the daemon
/// resolves links, so a path through a link names what the user sees.
fn absolute(ctx: &Context, path: &Path) -> Result<PathBuf, CliError> {
    if path.is_absolute() {
        return Ok(path.to_path_buf());
    }
    let cwd = ctx.cwd.as_ref().ok_or(CliError::NoWorkingDirectory)?;
    Ok(cwd.join(path))
}

/// The line after a change of the registry, such as `added the project tool  ~/src/tool`
/// (TM-Scope 21): the name bold in the `text` role, then the root muted, with `~` for
/// the home directory. A project without a name is `added the project at ~/src/tool`.
pub(crate) fn changed_line(
    verb: &str,
    project: &ProjectInfo,
    home: Option<&Path>,
    options: &RenderOptions,
) -> String {
    let root = format::paint(&tilde(&project.root, home), Tone::Dim, options);
    match &project.name {
        Some(name) => {
            let name = format::paint(&format::one_line(name), Tone::TextBold, options);
            format!("{verb} the project {name}  {root}\n")
        }
        None => format!("{verb} the project at {root}\n"),
    }
}

/// Says on stderr when the reload after a change did not apply, so the engine still
/// has the old projects. The change itself is written, so it is no failure.
fn reload_outcome(out: &mut Output, reload: &AdminConfigReloadResult) {
    if reload.applied {
        return;
    }
    let reason = match &reload.error {
        Some(error) => format::config_error(error),
        None => "it was not applied".to_owned(),
    };
    out.err(&format!(
        "efr: config.toml has an error, so the permissions keep the old projects until a reload succeeds: {reason}\n"
    ));
}

/// One line per project: the name, `-` for none, then the root.
pub(crate) fn listing(list: &ProjectsListResult) -> String {
    if list.projects.is_empty() {
        return format!(
            "no project is registered in {}; efr project add registers the one you are in\n",
            format::one_line(&list.file.display().to_string())
        );
    }
    let names: Vec<String> = list
        .projects
        .iter()
        .map(|project| project.name.as_deref().map_or_else(|| NO_NAME.to_owned(), format::one_line))
        .collect();
    let width = names.iter().map(|name| name.width()).max().unwrap_or(0);
    let mut out = String::new();
    for (project, name) in list.projects.iter().zip(&names) {
        let pad = width - name.width();
        let root = format::one_line(&project.root.display().to_string());
        let _ = writeln!(out, "{name}{:pad$}  {root}", "");
    }
    out
}

#[cfg(test)]
mod tests;
