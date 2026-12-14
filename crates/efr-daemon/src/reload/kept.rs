//! The settings and the projects that run while the config hold keeps a change back,
//! kept on disk so the hold lasts over a restart of efrd (full mode, DF17, and D26 of
//! efr's r017 slice 2 plan).
//!
//! At start efrd reads `config.toml` and `projects.toml` as they are. Without these
//! files, a change that a full turn wrote and that the hold kept back would apply with
//! no warning after a reboot or `systemctl --user restart efrd`, which a full line may
//! run. So while a change is held, the running settings and the running project
//! registry live in the state dir, one TOML file each; at start, when the files still
//! loosen against them, efrd runs with the kept ones and the change stays held until
//! the user runs `efr config reload`.

use std::path::Path;

use efr_config::Settings;
use efr_protocol::{HELD_PROJECTS, HeldConfig};
use efr_scope::Registry;

use super::full_lowered;
use crate::registry::{adds_root, file_as_it_is};

/// The file in the state dir that holds the running settings of a held change.
pub(crate) const KEPT_FILE: &str = "held-config.toml";

/// The file in the state dir that holds the running project registry of a held change.
pub(crate) const KEPT_PROJECTS: &str = "held-projects.toml";

/// The first lines of the settings file, for a person who opens it.
const HEADER: &str = "# The settings that efrd ran with while it held a change of config.toml.\n\
                      # efrd reads this file at start. Run efr config reload to load config.toml.\n";

/// The first lines of the registry file, for a person who opens it.
const PROJECTS_HEADER: &str = "# The projects that efrd ran with while it held a change of \
                               projects.toml.\n# efrd reads this file at start. Run efr config \
                               reload to load projects.toml.\n";

/// What efrd starts with: the settings, the projects and the change that stays held.
#[derive(Debug)]
pub(crate) struct Restored {
    pub(crate) settings: Settings,
    pub(crate) projects: Registry,
    pub(crate) held: Option<HeldConfig>,
}

/// Writes `settings` and `projects`, the settings and the projects that run while a
/// change is held, below `state`.
pub(crate) async fn write(state: &Path, settings: &Settings, projects: &Registry) {
    let texts = toml_edit::ser::to_document(settings).map_err(|error| error.to_string()).and_then(
        |document| {
            let registry = projects.to_toml().map_err(|error| error.to_string())?;
            Ok((format!("{HEADER}{document}"), format!("{PROJECTS_HEADER}{registry}")))
        },
    );
    let (settings, projects) = match texts {
        Ok(texts) => texts,
        Err(error) => {
            tracing::warn!(error = %error, "the settings of the held change could not be kept");
            return;
        }
    };
    let state = state.to_path_buf();
    let written = tokio::task::spawn_blocking(
        move || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
            std::fs::create_dir_all(&state)?;
            efr_stdx::fs::write_atomic(&state.join(KEPT_FILE), settings.as_bytes())?;
            efr_stdx::fs::write_atomic(&state.join(KEPT_PROJECTS), projects.as_bytes())?;
            Ok(())
        },
    )
    .await;
    match written {
        Ok(Ok(())) => {}
        Ok(Err(error)) => {
            tracing::warn!(error = %error, "the settings of the held change could not be kept");
        }
        Err(_) => tracing::warn!("keeping the settings of the held change panicked"),
    }
}

/// Removes the kept settings and projects below `state`, once no change is held.
pub(crate) async fn remove(state: &Path) {
    let state = state.to_path_buf();
    let removed = tokio::task::spawn_blocking(move || remove_files(&state)).await;
    if removed.is_err() {
        tracing::warn!("removing the settings of the held change panicked");
    }
}

/// What to start with: `file`, the settings of `config.toml` with the variables and
/// flags of this start, and the projects of the registry file at `registry`, unless the
/// settings and the projects kept below `state` show that a change is held. Then the
/// kept settings run, laid under the variables and flags of this start, with each key
/// of `file` that turns full mode off or down, while `file` loosens against them; and
/// the kept projects run while the registry file adds a root to them. What loosens
/// stays held.
pub(crate) async fn restore(state: &Path, file: Settings, registry: &Path) -> Restored {
    let read = {
        let (state, registry) = (state.to_path_buf(), registry.to_path_buf());
        tokio::task::spawn_blocking(move || {
            let kept = read_kept(&state.join(KEPT_FILE));
            let kept_projects = kept_projects(&state.join(KEPT_PROJECTS));
            (kept, kept_projects, file_as_it_is(&registry))
        })
        .await
    };
    let Ok((kept, kept_projects, projects)) = read else {
        return Restored { settings: file, projects: Registry::empty(), held: None };
    };
    let kept = kept.and_then(|text| restored(&file, &text));
    let kept_projects = kept_projects.filter(|kept| adds_root(kept, &projects));
    if kept.is_none() && kept_projects.is_none() {
        let state = state.to_path_buf();
        // NOTE: nothing waits for the removal; a file that stays is read and dropped
        // again at the next start.
        let _ = tokio::task::spawn_blocking(move || remove_files(&state)).await;
        return Restored { settings: file, projects, held: None };
    }
    let (settings, mut loosens) = kept.unwrap_or((file, Vec::new()));
    let projects = match kept_projects {
        Some(kept) => {
            loosens.push(HELD_PROJECTS.to_owned());
            kept
        }
        None => projects,
    };
    let held = HeldConfig { loosens };
    tracing::warn!(loosens = ?held.loosens, "{}", held.sentence());
    write(state, &settings, &projects).await;
    Restored { settings, projects, held: Some(held) }
}

/// The text of the kept settings at `path`; `None` when there is none or when it cannot
/// be read.
fn read_kept(path: &Path) -> Option<String> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            tracing::warn!(error = %error, "the settings of a held change could not be read");
            None
        }
    }
}

/// The kept projects at `path`; `None` when there are none or when they do not load.
fn kept_projects(path: &Path) -> Option<Registry> {
    // NOTE: a missing registry file loads as no project, which is not a kept registry.
    if !path.try_exists().unwrap_or(false) {
        return None;
    }
    match Registry::load(path) {
        Ok(kept) => Some(kept),
        Err(error) => {
            tracing::warn!(error = %error, "the projects of a held change do not load; projects.toml applies");
            None
        }
    }
}

/// The kept settings of `text` over `file`, and the keys of `file` that loosen against
/// them; `None` when the text does not load or when `file` loosens nothing.
fn restored(file: &Settings, text: &str) -> Option<(Settings, Vec<String>)> {
    let kept = match Settings::parse(&file.path, Some(text)) {
        Ok(kept) => kept,
        Err(error) => {
            tracing::warn!(error = %error, "the settings of a held change do not load; config.toml applies");
            return None;
        }
    };
    // NOTE: the variables and flags of this start still win, and a key that needs a
    // restart takes the file's value now.
    let kept = match file.reloaded(kept) {
        Ok(reloaded) => reloaded.settings,
        Err(error) => {
            tracing::warn!(error = %error, "the settings of a held change do not load; config.toml applies");
            return None;
        }
    };
    let kept = full_lowered(&kept, file);
    let loosens = crate::loosens::loosening(&kept, file);
    if loosens.is_empty() {
        return None;
    }
    Some((kept, loosens.iter().map(|key| (*key).to_owned()).collect()))
}

fn remove_files(state: &Path) {
    for name in [KEPT_FILE, KEPT_PROJECTS] {
        match std::fs::remove_file(state.join(name)) {
            Ok(()) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => {
                tracing::warn!(error = %error, "the settings of the held change could not be removed");
            }
        }
    }
}
