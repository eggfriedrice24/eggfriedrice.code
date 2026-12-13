//! Turn settings: the mode, the model and the effort that a prompt asks for, over the
//! defaults of the config.
//!
//! [`resolve`] runs twice for every prompt: when `prompt.send` arrives, so a value that
//! cannot work fails before anything is recorded, and again when its turn starts,
//! against the settings of that moment, because the config may have changed while the
//! prompt waited. Each value is checked against the effective model list
//! ([`ConversationConfig::models`]): the model must be in it, and the effort of the
//! prompt must be one that the model takes. A model from the config is checked the same
//! way, so a default that no longer fits fails the turn with the choices instead of
//! reaching the backend. An effort from the config is one value for models of more than
//! one company, so a model that does not take it uses its own default effort.
//!
//! `auto` needs the sandbox. Without an available sandbox, or in a registered project at
//! the home directory, which is never a write root, the turn runs as `cautious` and
//! records why ([`ModeFallback`]); there is no `auto` with less. `full` runs only when
//! the daemon allows it ([`ConversationConfig::full_mode`]); else the prompt or the turn
//! fails. The check comes after the cap of a remote origin, so a phone's `full` runs as
//! `cautious` with no error. A `full` that comes from the config default, not from the
//! prompt, does not fail when the daemon refuses full mode (it runs as root, undo or
//! snapshots are off, the shell is no zsh): the turn runs as `auto` and records why, as
//! the config's `permissions.mode = "full"` needs `permissions.allow_full` anyway.
//!
//! A local prompt that names no mode runs in the conversation's mode pick before the
//! config default (`sticky.rs`), but in `auto` at most: a pick of `full` runs as `auto`
//! and records one fallback with [`ModeFallback::CARRIED_FULL_REASON`], plus the reason
//! of `auto` when the turn falls further to `cautious`. So only a prompt that names
//! `full`, or a config default of `full`, runs a turn in full mode.
//!
//! A turn that names no model of its own fails while the config's default model is a
//! model of another company than its provider
//! ([`ConversationConfig::foreign_model`]), with the cause and the fix. efrd refuses
//! such a prompt when it arrives; the check here is for a prompt that queued before a
//! reload made the default foreign.
//!
//! A turn that job notices start (a wake turn) runs with at most `auto`: nobody asked
//! for its steps now, so it never runs in full mode. The cap comes before the check of
//! the daemon's gate, so such a turn needs no gate and never fails for it, and it
//! records one fallback with [`ModeFallback::WAKE_REASON`], plus the reason of `auto`
//! when the turn falls further to `cautious`.

use std::path::Path;

use crate::{ConversationConfig, ConversationError, sticky};
use efr_protocol::{
    EffectiveSettings, ErrorBody, ErrorCode, FullRefusal, Mode, ModeFallback, ModelInfo, Origin,
    OverriddenSettings, SandboxStatus, TurnSettings, is_effort_word,
};

/// Where a turn runs, for the fallback of `auto`: the probe's latest result, the root of
/// the turn's registered project, if any, and the home directory; whether job notices
/// started the turn, for the cap of a wake turn; and the conversation's mode pick.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Place<'a> {
    pub(crate) sandbox: &'a SandboxStatus,
    pub(crate) project_root: Option<&'a Path>,
    pub(crate) home: &'a Path,
    /// True for a turn that job notices started: it runs with at most `auto`.
    pub(crate) wake: bool,
    /// The mode pick of the turn before ([`EffectiveSettings::mode_pick`]), which a
    /// local prompt with no mode runs in (`sticky.rs`).
    pub(crate) pick: Option<Mode>,
}

/// The settings a turn runs with: `asked`, the prompt's own, over the defaults of
/// `config`. A local prompt that names no mode runs in the conversation's pick, at most
/// `auto`, before the config default ([`sticky::mode_pick`]), and the result records
/// the pick after the turn; a pick of `full` records
/// [`ModeFallback::CARRIED_FULL_REASON`]. A turn from a remote origin runs with at most `auto`
/// ([`efr_permissions::effective_mode`]), and only when its prompt names a mode: with
/// no mode it runs as `cautious`, not with the config default, so only a phone that
/// checked its user (Face ID or the passcode) asks for `auto`. An `auto` turn that `place` cannot hold
/// runs as `cautious` with the reason in `fallback`. A wake turn runs with at most
/// `auto`, with [`ModeFallback::WAKE_REASON`]. A `full` turn after those caps fails
/// unless the daemon allows full mode ([`ConversationConfig::full_mode`]); it never
/// falls back, except a `full` of the config default that the daemon refuses: that turn
/// runs as `auto`, or as `cautious` when `auto` cannot run either, with both reasons.
pub(crate) fn resolve(
    asked: &TurnSettings,
    config: &ConversationConfig,
    origin: Origin,
    place: Place<'_>,
) -> Result<EffectiveSettings, ConversationError> {
    // NOTE: a remote prompt without a mode never takes the config default: an `auto`
    // default must not reach a phone that did not check its user.
    let default = if efr_permissions::is_local(origin) {
        config.mode
    } else {
        config.mode.min(Mode::Cautious)
    };
    let pick = sticky::mode_pick(asked, place.pick, origin, place.wake);
    // NOTE: a carried pick is at most `auto`, so a pick of `full` that the turn takes
    // runs as `auto`, and the turn says why (efr's r017 plan, T7).
    let carried_full = pick.carried.is_some() && place.pick == Some(Mode::Full);
    // NOTE: the engine's own cap, so the recorded mode is the one the engine decides by.
    let mode =
        efr_permissions::effective_mode(asked.mode.or(pick.carried).unwrap_or(default), origin);
    // NOTE: before the gate, so a wake turn of a full conversation runs as `auto` also
    // after the user turned full mode off (DF15).
    let woke = place.wake && mode == Mode::Full;
    let mode = if woke { Mode::Auto } else { mode };
    // NOTE: a default of full that the daemon refuses falls back, so no prompt that
    // names no mode fails while efrd runs as root or undo is off (OQF3).
    let refused_default =
        (mode == Mode::Full && asked.mode.is_none()).then_some(config.full_mode.refused).flatten();
    let mode = match refused_default {
        Some(_) => Mode::Auto,
        None => {
            if mode == Mode::Full {
                check_full(config)?;
            }
            mode
        }
    };
    let auto = (mode == Mode::Auto).then(|| auto_fallback(place)).flatten();
    let mode = if auto.is_some() { Mode::Cautious } else { mode };
    let fallback = match refused_default {
        Some(refusal) => Some(full_fallback(refusal, auto)),
        None if woke => Some(capped_fallback(ModeFallback::WAKE_REASON, auto)),
        None if carried_full => Some(capped_fallback(ModeFallback::CARRIED_FULL_REASON, auto)),
        None => auto,
    };
    // NOTE: efrd refuses such a prompt when it arrives; this check is for a prompt
    // that queued before a reload made the default foreign (v0.0.4, C3.5).
    if asked.model.is_none()
        && let Some(foreign) = &config.foreign_model
    {
        return Err(ConversationError::ForeignModel {
            name: foreign.name.clone(),
            company: foreign.company.clone(),
            provider: foreign.provider.clone(),
            login: foreign.login.clone(),
        });
    }
    let model = asked.model.clone().unwrap_or_else(|| config.model.clone());
    let (info, provider) = match &asked.provider {
        Some(name) => {
            let (info, id) = check_provider(name, &model, &config.models)?;
            (info, Some(id))
        }
        None => (check_model(&model, asked.model.is_none(), &config.models)?, None),
    };
    let effort = match &asked.effort {
        Some(effort) => {
            check_effort(effort, false, &model, info)?;
            Some(effort.clone())
        }
        None => config_effort(config, info),
    };
    // NOTE: for display only: the effort that the model takes when none is sent.
    let default_effort =
        effort.is_none().then(|| info.and_then(|info| info.default_effort.clone())).flatten();
    let many_accounts = many_accounts(&model, &config.models);
    Ok(EffectiveSettings {
        mode,
        model,
        effort,
        default_effort,
        provider,
        many_accounts,
        overridden: OverriddenSettings {
            mode: asked.mode.is_some(),
            model: asked.model.is_some(),
            effort: asked.effort.is_some(),
        },
        fallback,
        mode_pick: pick.after,
    })
}

/// Fails unless the daemon allows full mode: `permissions.allow_full` is true, and no
/// refusal of the daemon holds, such as efrd that runs as root.
fn check_full(config: &ConversationConfig) -> Result<(), ConversationError> {
    if !config.full_mode.allowed {
        return Err(ConversationError::FullModeOff);
    }
    match config.full_mode.refused {
        Some(refusal) => Err(ConversationError::FullModeRefused { refusal }),
        None => Ok(()),
    }
}

/// The fallback of a config default of full that the daemon refuses for `refusal`: to
/// `auto`, and further to `cautious` with the reason of `auto` when `auto` cannot run.
fn full_fallback(refusal: FullRefusal, auto: Option<ModeFallback>) -> ModeFallback {
    let mut reason = format!("full mode cannot run: {}", refusal.describe());
    if let Some(auto) = auto {
        reason.push_str("; ");
        reason.push_str(&auto.reason);
    }
    ModeFallback { asked: Mode::Full, reason }
}

/// The fallback of a turn of full mode that runs with at most `auto` for `cap`, such as
/// a wake turn ([`ModeFallback::WAKE_REASON`]): to `auto`, and further to `cautious`
/// with the reason of `auto` when `auto` cannot run.
fn capped_fallback(cap: &str, auto: Option<ModeFallback>) -> ModeFallback {
    let mut reason = cap.to_owned();
    if let Some(auto) = auto {
        reason.push_str("; ");
        reason.push_str(&auto.reason);
    }
    ModeFallback { asked: Mode::Full, reason }
}

/// Why `place` cannot run an `auto` turn, or `None` when it can.
fn auto_fallback(place: Place<'_>) -> Option<ModeFallback> {
    let reason = if !place.sandbox.available {
        place
            .sandbox
            .reason
            .clone()
            .filter(|reason| !reason.trim().is_empty())
            .unwrap_or_else(|| ModeFallback::UNAVAILABLE_REASON.to_owned())
    } else if place.project_root.is_some_and(|root| place.home.starts_with(root)) {
        // NOTE: a project at `~` or above it would make every config below `~` that runs
        // code writable, and every path below it a named project.
        ModeFallback::HOME_PROJECT_REASON.to_owned()
    } else {
        return None;
    };
    Some(ModeFallback { asked: Mode::Auto, reason })
}

/// The model `model` from `models`; any model when the list is empty, because then the
/// provider does not say which models it serves and the backend's answer decides.
fn check_model<'a>(
    model: &str,
    from_config: bool,
    models: &'a [ModelInfo],
) -> Result<Option<&'a ModelInfo>, ConversationError> {
    if let Some(info) = models.iter().find(|info| info.id == model) {
        return Ok(Some(info));
    }
    if models.is_empty() && !model.trim().is_empty() {
        return Ok(None);
    }
    Err(ConversationError::InvalidSetting {
        setting: "model",
        value: model.to_owned(),
        model: None,
        choices: models.iter().map(|info| info.id.clone()).collect(),
        from_config,
    })
}

/// The provider id that the prompt names with `name` for `model`, and the entry of
/// `model` in its list: the provider must be one of `models`
/// ([`efr_protocol::provider_named`]) and list the model. Without a model list any name
/// passes as it is, and the backend's answer decides.
fn check_provider<'a>(
    name: &str,
    model: &str,
    models: &'a [ModelInfo],
) -> Result<(Option<&'a ModelInfo>, String), ConversationError> {
    if models.is_empty() {
        return Ok((None, name.to_owned()));
    }
    let listing = |id: &str| {
        models.iter().find(|info| info.id == model && info.provider.as_deref() == Some(id))
    };
    let providers = |only_model: bool| {
        let mut ids: Vec<String> = models
            .iter()
            .filter(|info| !only_model || info.id == model)
            .filter_map(|info| info.provider.clone())
            .collect();
        ids.dedup();
        ids
    };
    let Some(id) = efr_protocol::provider_named(name, models) else {
        return Err(ConversationError::InvalidSetting {
            setting: "provider",
            value: name.to_owned(),
            model: None,
            choices: providers(false),
            from_config: false,
        });
    };
    match listing(id) {
        Some(info) => Ok((Some(info), id.to_owned())),
        None => Err(ConversationError::InvalidSetting {
            setting: "provider",
            value: name.to_owned(),
            model: Some(model.to_owned()),
            choices: providers(true),
            from_config: false,
        }),
    }
}

/// True when two or more providers of `models` list `model`, such as the ChatGPT plan
/// and `b`: a client then names the account of the turn also when it is the default
/// account of its kind ([`EffectiveSettings::many_accounts`]). The list is the one of
/// `models.list`, so a signed-out account with a list counts too, as on the phone.
fn many_accounts(model: &str, models: &[ModelInfo]) -> bool {
    let mut listing = models.iter().filter(|info| info.id == model).map(|info| &info.provider);
    let Some(first) = listing.next() else {
        return false;
    };
    listing.any(|provider| provider != first)
}

/// The default effort of the config for the model `info`: the one of the model's
/// provider ([`ConversationConfig::provider_efforts`]), else
/// [`ConversationConfig::effort`], while the model takes it; else the model's own
/// default effort, or none. A default is one value for every model, so it never fails
/// a turn on a model that does not take it, as Codex keeps an effort across a switch of
/// model only when the new model takes it.
fn config_effort(config: &ConversationConfig, info: Option<&ModelInfo>) -> Option<String> {
    let provider = info.and_then(|info| info.provider.as_deref());
    let effort = provider
        .and_then(|provider| config.provider_efforts.get(provider))
        .or(config.effort.as_ref());
    match (effort, info) {
        (Some(effort), Some(info)) if !info.takes_effort(effort) => info.default_effort.clone(),
        (Some(effort), _) => Some(effort.clone()),
        (None, _) => None,
    }
}

/// Checks `effort` against the efforts of `info`, the turn's model
/// ([`ModelInfo::takes_effort`]). A model that is not in the list takes any effort
/// word.
fn check_effort(
    effort: &str,
    from_config: bool,
    model: &str,
    info: Option<&ModelInfo>,
) -> Result<(), ConversationError> {
    let fits = info.map_or_else(|| is_effort_word(effort), |info| info.takes_effort(effort));
    if fits {
        return Ok(());
    }
    let efforts = info.map_or(&[][..], |info| info.efforts.as_slice());
    Err(ConversationError::InvalidSetting {
        setting: "effort",
        value: effort.to_owned(),
        model: Some(model.to_owned()),
        choices: efforts.to_vec(),
        from_config,
    })
}

/// The `turn_failed` body of a turn whose settings no longer fit: code `invalid`, the
/// error's sentence, and the setting, its value and the choices as data, so a client
/// can offer them.
pub(crate) fn failure(error: &ConversationError) -> ErrorBody {
    let body = ErrorBody::new(ErrorCode::Invalid, error.to_string());
    match error.data() {
        Some(data) => body.with_data(data),
        None => body,
    }
}

#[cfg(test)]
mod tests;
