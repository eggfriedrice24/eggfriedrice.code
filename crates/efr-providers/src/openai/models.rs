//! The model table built into efr: the last fallback of the model catalog.
//!
//! efr reads the subscription's models from the backend (`catalog`): the list, each
//! model's window, its efforts and its tool forms. This table stands in only when no
//! catalog came from the backend and no cache of one is on disk, such as at the first
//! start while offline. It is a copy of Codex's bundled catalog
//! (`codex-rs/models-manager/models.json`), which Codex uses for the same purpose.
//!
//! The API key backend reads its list from this table too, because its `/v1/models`
//! gives only ids: a model is on offer when the key lists its id (`catalog`). Its
//! efforts are the API's, which the model pages give: the subscription's list without
//! `ultra`, and `medium` as the default of every model.

use crate::openai::catalog::{CatalogEntry, Visibility};
use crate::openai::config::Backend;

/// The model that reviews an action of efr's `auto` sandbox first, on both backends:
/// the small, fast model of the table. It names an id, not a fact about the model; the
/// catalog decides at run time whether the backend serves it, and efrd falls back to
/// the turn's model when it does not.
pub const CLASSIFIER_MODEL: &str = "gpt-6-luna";

/// The input budget Codex gives most listed models
/// (`codex-rs/models-manager/models.json`, `context_window`).
const CONTEXT_WINDOW: u64 = 272_000;

/// The larger input budget of gpt-6.2-sol, gpt-6.1-terra and gpt-6.1-sol.
const LARGE_CONTEXT_WINDOW: u64 = 500_000;

/// The largest window that a setting can raise the window of the newer models to
/// (`max_context_window`).
const MAX_CONTEXT_WINDOW: u64 = 872_000;

/// The efforts of the models that take every level up to `ultra`.
const UP_TO_ULTRA: &[&str] = &["low", "medium", "high", "xhigh", "max", "ultra"];

/// The efforts of the models that stop at `max`.
const UP_TO_MAX: &[&str] = &["low", "medium", "high", "xhigh", "max"];

/// The efforts of gpt-5.5.
const UP_TO_XHIGH: &[&str] = &["low", "medium", "high", "xhigh"];

/// The effort that only the subscription offers. No model page of the API lists it.
const SUBSCRIPTION_ONLY: &str = "ultra";

/// The default effort of every model on the API, which its model pages state (the
/// page of gpt-6-astra states none, and the API's own default is `medium`).
const API_DEFAULT_EFFORT: &str = "medium";

/// One model of the built-in table.
struct Builtin {
    slug: &'static str,
    display_name: &'static str,
    description: &'static str,
    priority: i64,
    context_window: u64,
    max_context_window: u64,
    efforts: &'static [&'static str],
    default_effort: &'static str,
    /// False for a model that only the API serves: the subscription backend refuses
    /// it, so its list leaves it out.
    subscription: bool,
}

/// The models of Codex's bundled catalog with `visibility: "list"`, in the order of
/// their `priority`.
///
/// Read at 219674a3 of openai/codex (2026-12-11), `codex-rs/models-manager/models.json`.
/// Every listed entry has `apply_patch_tool_type: "freeform"`, `prefer_websockets:
/// true` and `supported_in_api: true`. The hidden entries (`gpt-daybreak-*`,
/// `codex-auto-review`) are left out, and so is the `persistent` effort of
/// gpt-6.3-astra (see `catalog::MODE_EFFORTS`). The descriptions are the catalog's
/// own; gpt-5.5 is the legacy model.
const TABLE: &[Builtin] = &[
    Builtin {
        slug: "gpt-6.3-astra",
        display_name: "GPT-6.3-Astra",
        description: "Our most capable and intuitive model.",
        priority: 1,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6.2-sol",
        display_name: "GPT-6.2-Sol",
        description: "Fast, go-to model for coding and everyday work.",
        priority: 2,
        context_window: LARGE_CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6.2-astra",
        display_name: "GPT-6.2-Astra",
        description: "Previous generation model for complex coding and professional work.",
        priority: 3,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6.1-terra",
        display_name: "GPT-6.1 Terra",
        description: "Efficient model that excels at visual understanding and computer use.",
        priority: 4,
        context_window: LARGE_CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6.1-sol",
        display_name: "GPT-6.1-Sol",
        description: "Previous generation model for coding and everyday work.",
        priority: 5,
        context_window: LARGE_CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6-astra",
        display_name: "GPT-6-Astra",
        description: "Previous generation model for complex coding and professional work.",
        priority: 6,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6-sol",
        display_name: "GPT-6-Sol",
        description: "Legacy model for coding and everyday work.",
        priority: 7,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "medium",
        subscription: true,
    },
    Builtin {
        slug: "gpt-6-luna",
        display_name: "GPT-6-Luna",
        description: "Fast and affordable model for easier tasks.",
        priority: 8,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_MAX,
        default_effort: "medium",
        subscription: true,
    },
    Builtin {
        slug: "gpt-5.6-sol",
        display_name: "GPT-5.6-Sol",
        description: "Legacy model for coding and everyday work.",
        priority: 9,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "low",
        subscription: true,
    },
    Builtin {
        slug: "gpt-5.6-terra",
        display_name: "GPT-5.6-Terra",
        description: "Legacy balanced model for agentic coding.",
        priority: 10,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_ULTRA,
        default_effort: "medium",
        subscription: true,
    },
    Builtin {
        slug: "gpt-5.6-luna",
        display_name: "GPT-5.6-Luna",
        description: "Legacy fast model for simpler tasks.",
        priority: 11,
        context_window: CONTEXT_WINDOW,
        max_context_window: MAX_CONTEXT_WINDOW,
        efforts: UP_TO_MAX,
        default_effort: "medium",
        subscription: true,
    },
    Builtin {
        slug: "gpt-5.5",
        display_name: "GPT-5.5",
        description: "Legacy coding model.",
        priority: 14,
        context_window: CONTEXT_WINDOW,
        max_context_window: CONTEXT_WINDOW,
        efforts: UP_TO_XHIGH,
        default_effort: "medium",
        // NOTE: the ChatGPT backend refused it in a live test on 2026-11-05.
        subscription: false,
    },
];

/// Model id prefixes of the reasoning families. Every model the subscription serves is
/// one of them; on the API, older chat models are not, and they refuse the `reasoning`
/// parameter and encrypted reasoning.
const REASONING_PREFIXES: &[&str] = &["gpt-5", "gpt-6", "o1", "o3", "o4", "codex-"];

/// The entries of the built-in table for `backend`, as a catalog from the backend
/// would list them.
pub(crate) fn builtin_entries(backend: Backend) -> Vec<CatalogEntry> {
    let api = backend == Backend::Api;
    TABLE
        .iter()
        .filter(|builtin| api || builtin.subscription)
        .map(|builtin| CatalogEntry {
            slug: builtin.slug.to_owned(),
            display_name: Some(builtin.display_name.to_owned()),
            description: Some(builtin.description.to_owned()),
            priority: builtin.priority,
            visibility: Visibility::List,
            context_window: Some(builtin.context_window),
            max_context_window: Some(builtin.max_context_window),
            supported_reasoning_levels: builtin
                .efforts
                .iter()
                .filter(|effort| !api || **effort != SUBSCRIPTION_ONLY)
                .map(|effort| (*effort).into())
                .collect(),
            default_reasoning_level: Some(
                if api { API_DEFAULT_EFFORT } else { builtin.default_effort }.to_owned(),
            ),
            apply_patch_tool_type: Some(crate::openai::catalog::FREEFORM.to_owned()),
            prefer_websockets: true,
            supported_in_api: true,
            input_modalities: None,
        })
        .collect()
}

/// True when `model` belongs to a reasoning family, so a request for it carries the
/// `reasoning` parameter and asks for encrypted reasoning back. Chat variants of a
/// reasoning family (such as `gpt-5-chat-latest`) do not reason.
pub(crate) fn is_reasoning_model(model: &str) -> bool {
    REASONING_PREFIXES.iter().any(|prefix| model.starts_with(prefix)) && !model.contains("-chat")
}

#[cfg(test)]
mod tests;
