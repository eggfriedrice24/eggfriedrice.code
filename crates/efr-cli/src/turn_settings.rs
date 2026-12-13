//! The turn settings that a command asks for, and where each value comes from.
//!
//! A prompt may ask for a permission mode, a model and a reasoning effort. Each comes
//! from its flag (`--mode`, `--model`, `--effort`), else from its variable (`EFR_MODE`,
//! `EFR_MODEL`, `EFR_EFFORT`, which the zsh plugin hands over for the terminal), else
//! from the daemon's config when the turn starts. An empty variable counts as unset.
//! The mode can also be `default`: the prompt then asks for the config's mode, not for
//! the mode that the conversation picked, and `efr settings` shows the config's mode.
//!
//! The CLI checks only the mode's name. The model and the effort belong to the daemon's
//! model list, so the daemon checks them at `prompt.send`; `efr settings` checks them
//! against `models.list` ahead of a prompt.

use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use efr_protocol::{Mode, ProtocolError, TurnSettings};
use efr_stdx::env::Var;

use crate::cli::TurnSettingsArgs;
use crate::context::Context;
use crate::error::CliError;

/// One value that a command asks for, and the flag or variable it came from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Given<T> {
    pub(crate) value: T,
    pub(crate) source: SettingSource,
}

/// A mode as a flag or a variable names it: one of the modes, or `default`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ModeWord {
    /// The mode.
    Mode(Mode),
    /// `default`: the config's mode, not the mode of the conversation's pick. The zsh
    /// plugin sends it after `,mode default`, which also ends the pick.
    Default,
}

impl ModeWord {
    /// The word that asks for the config's mode.
    pub(crate) const DEFAULT: &str = "default";

    /// Every word, the modes from the strictest to the loosest, then `default`.
    pub(crate) fn words() -> impl Iterator<Item = &'static str> {
        Mode::ALL.map(Mode::as_str).into_iter().chain([ModeWord::DEFAULT])
    }
}

impl FromStr for ModeWord {
    type Err = ProtocolError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        if text == ModeWord::DEFAULT {
            return Ok(ModeWord::Default);
        }
        text.parse().map(ModeWord::Mode)
    }
}

/// The turn settings that a command asks for. A value left out comes from the config.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) mode: Option<Given<Mode>>,
    /// True when the mode's flag or variable is `default`: the prompt asks for the
    /// config's mode ([`TurnSettings::default_mode`]), and `mode` is `None`.
    pub(crate) default_mode: bool,
    pub(crate) model: Option<Given<String>>,
    pub(crate) effort: Option<Given<String>>,
}

impl Asked {
    /// The settings that `args` and, for each one without a flag, its variable ask for.
    pub(crate) fn read(ctx: &Context, args: &TurnSettingsArgs) -> Result<Asked, CliError> {
        let var = |var| ctx.env.var(var).map_err(|source| CliError::Environment { source });
        let word = match args.mode {
            Some(word) => Some((word, SettingSource::Flag("--mode"))),
            None => match var(Var::Mode)? {
                Some(value) => match value.parse::<ModeWord>() {
                    Ok(word) => Some((word, SettingSource::Var(Var::Mode))),
                    Err(_) => return Err(CliError::UnknownMode { input: Var::Mode, value }),
                },
                None => None,
            },
        };
        let (mode, default_mode) = match word {
            Some((ModeWord::Mode(value), source)) => (Some(Given { value, source }), false),
            Some((ModeWord::Default, _)) => (None, true),
            None => (None, false),
        };
        let text = |flag: &Option<String>, name: &'static str, variable: Var| {
            Ok::<_, CliError>(match flag {
                Some(value) => {
                    Some(Given { value: value.clone(), source: SettingSource::Flag(name) })
                }
                None => var(variable)?
                    .map(|value| Given { value, source: SettingSource::Var(variable) }),
            })
        };
        Ok(Asked {
            mode,
            default_mode,
            model: text(&args.model, "--model", Var::Model)?,
            effort: text(&args.effort, "--effort", Var::Effort)?,
        })
    }

    /// The settings as `prompt.send` carries them: a model of the form
    /// `provider/model`, such as `work/claude-opus-5-5`, names its provider too.
    pub(crate) fn to_wire(&self) -> TurnSettings {
        let (provider, model) = match &self.model {
            Some(given) => {
                let (provider, model) = split_model(&given.value);
                (provider.map(str::to_owned), Some(model.to_owned()))
            }
            None => (None, None),
        };
        TurnSettings {
            mode: self.mode.as_ref().map(|given| given.value),
            model,
            provider,
            effort: self.effort.as_ref().map(|given| given.value.clone()),
            default_mode: self.default_mode,
        }
    }
}

/// The provider and the model of `value`: `work/claude-opus-5-5` names the provider
/// `work`, one of two accounts that list the model; a value without `/` names only the
/// model.
pub(crate) fn split_model(value: &str) -> (Option<&str>, &str) {
    match value.split_once('/') {
        Some((provider, model)) if !provider.is_empty() && !model.is_empty() => {
            (Some(provider), model)
        }
        _ => (None, value),
    }
}

/// Where the value of a turn setting comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum SettingSource {
    /// A flag of the command line, such as `--mode`.
    Flag(&'static str),
    /// A variable, such as `EFR_MODE`, which the zsh plugin hands over for the terminal.
    Var(Var),
    /// `config.toml` at this path.
    File(PathBuf),
    /// The built-in default.
    Default,
    /// The model that the daemon marks as its default in `models.list`.
    DaemonDefault,
    /// The model's own default effort.
    ModelDefault { model: String },
    /// No effort is sent, so the backend chooses one for the model.
    Backend { model: String },
}

impl fmt::Display for SettingSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SettingSource::Flag(flag) => f.write_str(flag),
            SettingSource::Var(var) => f.write_str(var.name()),
            SettingSource::File(path) => write!(f, "{}", path.display()),
            SettingSource::Default => f.write_str("default"),
            SettingSource::DaemonDefault => f.write_str("the daemon's default"),
            SettingSource::ModelDefault { model } => write!(f, "the default of {model}"),
            SettingSource::Backend { model } => {
                write!(f, "none is sent; the backend chooses for {model}")
            }
        }
    }
}

#[cfg(test)]
mod tests;
