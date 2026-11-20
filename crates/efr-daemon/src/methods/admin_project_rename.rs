//! `admin.project_rename`: give a registered project a new name, for
//! `efr project rename`.
//!
//! The reload after the write also writes the projects file of the zsh plugin, so the
//! prompt corner shows the new name at the next prompt line.

use efr_protocol::{AdminProjectRename, AdminProjectRenameResult};
use efr_transport::Responder;

use crate::DaemonError;
use crate::projects;
use crate::reload;
use crate::state::State;

pub(crate) async fn handle(
    state: &State,
    params: AdminProjectRename,
    responder: &Responder,
) -> Result<(), DaemonError> {
    let (project, file) = projects::rename(state, params).await?;
    tracing::info!(
        root = %project.root.display(),
        name = project.name.as_deref().unwrap_or_default(),
        "project renamed"
    );
    let reload = reload::reload(state, "admin.project_rename").await?;
    responder.item(&AdminProjectRenameResult { project, file, reload }).await?;
    Ok(())
}
