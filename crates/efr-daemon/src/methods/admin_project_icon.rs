//! `admin.project_icon`: give a registered project an icon, or take it away, for
//! `efr project icon`.
//!
//! The reload after the write also writes the projects file of the zsh plugin, so the
//! prompt corner shows the icon in place of the name at the next prompt line.

use efr_protocol::{AdminProjectIcon, AdminProjectIconResult};
use efr_transport::Responder;

use crate::DaemonError;
use crate::projects;
use crate::reload;
use crate::state::State;

pub(crate) async fn handle(
    state: &State,
    params: AdminProjectIcon,
    responder: &Responder,
) -> Result<(), DaemonError> {
    let (project, file) = projects::icon(state, params).await?;
    tracing::info!(
        root = %project.root.display(),
        icon = project.icon.as_deref().unwrap_or_default(),
        "project icon set"
    );
    let reload = reload::reload(state, "admin.project_icon").await?;
    responder.item(&AdminProjectIconResult { project, file, reload }).await?;
    Ok(())
}
