//! The mode that the terminal takes from its conversation.
//!
//! The mode of a conversation holds until a prompt of the terminal picks another
//! ([`EffectiveSettings::mode_pick`]). A terminal that names no mode, such as a new
//! terminal that continues the conversation, takes it too, so its corner shows the mode
//! that its prompts run in. The zsh plugin names a file in its runtime directory in
//! `EFR_MODE_FILE`, and `efr` writes one mode word there, mode 0600, without a newline:
//!
//! - `efr send` writes the mode of a turn that ran in the conversation's pick because
//!   its prompt named no mode ([`carried`]). The plugin then sets the terminal's mode
//!   and prints the muted line of `,mode`. That mode is never `full`: a pick of `full`
//!   runs such a turn as `auto`, with a fallback row that says why. A turn that fell
//!   back for another reason, such as `auto` without a sandbox, writes nothing.
//! - `efr resume` writes the pick of the conversation that it resumed, also `full`. The
//!   plugin then runs its own `,mode <mode>` path, which checks the gate of full mode
//!   and prints its lines.
//!
//! The plugin reads the file with no fork, removes it and takes only the 4 mode words.
//! Without the variable, or when the file cannot be written, nothing happens: the
//! daemon runs the next prompt in the pick anyway.

use efr_protocol::{EffectiveSettings, Mode, ModeFallback};
use efr_stdx::env::Var;

use crate::context::Context;

/// The mode that a turn with `settings` took from the conversation's pick, for the
/// terminal: the prompt named no mode, there is a pick, and the turn did not fall
/// back, except from a pick of `full` to `auto`
/// ([`ModeFallback::CARRIED_FULL_REASON`]). Never `full`.
pub(crate) fn carried(settings: &EffectiveSettings) -> Option<Mode> {
    let fell_back = settings
        .fallback
        .as_ref()
        .is_some_and(|fallback| fallback.reason != ModeFallback::CARRIED_FULL_REASON);
    let took = !settings.overridden.mode
        && settings.mode_pick.is_some()
        && !fell_back
        && settings.mode != Mode::Full;
    took.then_some(settings.mode)
}

/// The mode that the `↪` row of a pick-up names (LN8-Pickup): the mode that the turn
/// took from the conversation's pick ([`carried`]) when the prompt corner showed
/// another one, `shown` (`EFR_SHOWN_MODE`). `None` without `shown`, such as for a plain
/// `efr send`, and for a turn that fell back: its fallback row already names the mode,
/// such as `this turn runs as auto: full mode needs ,mode full in this terminal`.
pub(crate) fn runs_as(settings: &EffectiveSettings, shown: Option<Mode>) -> Option<Mode> {
    let shown = shown?;
    if settings.fallback.is_some() {
        return None;
    }
    carried(settings).filter(|mode| *mode != shown)
}

/// Hands `mode` to the plugin's file, when the plugin named one.
pub(crate) async fn hand_over(ctx: &Context, mode: Mode) {
    let path = match ctx.env.path(Var::ModeFile) {
        Ok(Some(path)) => path,
        Ok(None) => return,
        Err(error) => {
            tracing::debug!(%error, "EFR_MODE_FILE cannot be used");
            return;
        }
    };
    let written =
        tokio::task::spawn_blocking(move || crate::draft::write(&path, mode.as_str().as_bytes()))
            .await;
    match written {
        Ok(Ok(())) => {}
        Ok(Err(error)) => tracing::debug!(%error, "the mode could not be handed to the shell"),
        Err(error) => tracing::debug!(%error, "the mode could not be handed to the shell"),
    }
}

#[cfg(test)]
mod tests;
