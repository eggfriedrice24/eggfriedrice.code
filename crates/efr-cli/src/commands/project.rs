//! `efr project`: list, add, rename and remove the projects of the registry,
//! `projects.toml` in the config root, and set their icons, through the daemon.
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
//! - `icon ICON [PATH]` gives the project an icon, which the prompt corner shows in
//!   place of its name, and `icon --clear [PATH]` takes it away. The daemon checks the
//!   icon (one plain emoji or symbol), so a refused one exits 1 with its reason.
//! - `list` prints one line per project: its name and its root, after a column of
//!   icons when a project has one.
//! - `remove PATH` takes the project with that root out.
//!
//! A change that adds a project while a full turn runs is written, but efrd holds it
//! as it holds a hand edit of the file: the command prints efrd's sentence of the hold
//! on stderr, and `efr config reload` applies the change after the turn.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use efr_protocol::{
    AdminConfigReloadResult, AdminProjectAdd, AdminProjectAddResult, AdminProjectIcon,
    AdminProjectIconResult, AdminProjectRemove, AdminProjectRemoveResult, AdminProjectRename,
    AdminProjectRenameResult, ErrorCode, Method, Origin, ProjectInfo, ProjectsList,
    ProjectsListResult,
};
use efr_render::RenderOptions;
use efr_transport::client::{Client, ClientError};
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

/// The width of the icon column of `list`: an icon is at most 2 columns wide.
const ICON_CELLS: usize = 2;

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
            reload_outcome(&client, out, &added.reload).await;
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
            reload_outcome(&client, out, &renamed.reload).await;
            Ok(())
        }
        ProjectCommand::Icon { icon, path, clear } => {
            let (icon, path) = icon_and_path(icon.as_deref(), path.as_deref(), *clear)?;
            let (path, git_root) = target(ctx, path)?;
            let client = ctx.connect(Origin::Cli, None).await?;
            let params = AdminProjectIcon { path, icon: icon.map(str::to_owned), git_root };
            let set: AdminProjectIconResult =
                client.call(Method::AdminProjectIcon(params)).await.map_err(icon_refusal)?;
            let options = ctx.render_options(effective_width(ctx.screen.size()));
            out.out(&icon_line(&set.project, ctx.home.as_deref(), &options))?;
            reload_outcome(&client, out, &set.reload).await;
            Ok(())
        }
        ProjectCommand::Remove { path } => {
            let path = absolute(ctx, path)?;
            let client = ctx.connect(Origin::Cli, None).await?;
            let removed: AdminProjectRemoveResult =
                client.call(Method::AdminProjectRemove(AdminProjectRemove { path })).await?;
            let options = ctx.render_options(effective_width(ctx.screen.size()));
            out.out(&changed_line("removed", &removed.project, ctx.home.as_deref(), &options))?;
            reload_outcome(&client, out, &removed.reload).await;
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

/// The icon and the path of `efr project icon`: with `--clear` no icon, and the one
/// word, when there is one, is the PATH, which clap reads as the ICON.
fn icon_and_path<'a>(
    icon: Option<&'a str>,
    path: Option<&'a Path>,
    clear: bool,
) -> Result<(Option<&'a str>, Option<&'a Path>), CliError> {
    match (clear, icon, path) {
        (false, icon, path) => Ok((icon, path)),
        (true, None, path) => Ok((None, path)),
        (true, Some(word), None) => Ok((None, Some(Path::new(word)))),
        (true, Some(_), Some(_)) => Err(CliError::IconWithClear),
    }
}

/// The daemon's refusal of an icon as its own message, which names the icon and says
/// what to use (TM-Scope 29); every other failure as it is.
fn icon_refusal(error: ClientError) -> CliError {
    match error {
        ClientError::Server { body } if body.code == ErrorCode::Invalid => {
            CliError::IconRefused { reason: body.message }
        }
        other => CliError::from(other),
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
    let (the_project, root) = named(project, home, options);
    format!("{verb} {the_project}{root}\n")
}

/// The line after `efr project icon` (TM-Scope 29), in the form of [`changed_line`]:
/// `set the icon of the project app to 🍳  ~/p/app`, or after `--clear`
/// `removed the icon of the project app  ~/p/app`. The icon is plain text.
fn icon_line(project: &ProjectInfo, home: Option<&Path>, options: &RenderOptions) -> String {
    let (the_project, root) = named(project, home, options);
    match &project.icon {
        Some(icon) => {
            format!("set the icon of {the_project} to {}{root}\n", format::one_line(icon))
        }
        None => format!("removed the icon of {the_project}{root}\n"),
    }
}

/// How a line after a change names `project`: `the project app` (the name bold in the
/// `text` role) and the root muted after two blanks, or for a project without a name
/// `the project at ~/src/tool` and nothing after it.
fn named(project: &ProjectInfo, home: Option<&Path>, options: &RenderOptions) -> (String, String) {
    let root = format::paint(&tilde(&project.root, home), Tone::Dim, options);
    match &project.name {
        Some(name) => {
            let name = format::paint(&format::one_line(name), Tone::TextBold, options);
            (format!("the project {name}"), format!("  {root}"))
        }
        None => (format!("the project at {root}"), String::new()),
    }
}

/// Says on stderr when the reload after a change did not apply, so the engine still
/// has the old projects. The change itself is written, so it is no failure. A change
/// that the config hold keeps back, such as a new project while a full turn runs, says
/// the daemon's sentence of the hold, which names the file.
async fn reload_outcome(client: &Client, out: &mut Output, reload: &AdminConfigReloadResult) {
    if reload.applied {
        return;
    }
    if let Some(error) = &reload.error
        && super::config::held(client, reload).await
    {
        out.err(&format!("efr: {}\n", format::one_line(&error.message)));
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

/// One line per project: the name, `-` for none, then the root. When a project has an
/// icon, each line starts with a column of [`ICON_CELLS`] cells: the icon, or blanks
/// (TM-Scope 30).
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
    let icons = list.projects.iter().any(|project| project.icon.is_some());
    let mut out = String::new();
    for (project, name) in list.projects.iter().zip(&names) {
        if icons {
            let icon = project.icon.as_deref().map(format::one_line).unwrap_or_default();
            let pad = ICON_CELLS.saturating_sub(icon.width());
            let _ = write!(out, "{icon}{:pad$} ", "");
        }
        let pad = width - name.width();
        let root = format::one_line(&project.root.display().to_string());
        let _ = writeln!(out, "{name}{:pad$}  {root}", "");
    }
    out
}

#[cfg(test)]
mod tests;
