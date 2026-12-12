use efr_provider::{InputKinds, ModelInfo};
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;
use serde_json::{Value, json};

use super::{
    Applied, CLIENT_VERSION, Catalog, CatalogOrigin, Fetched, ModelCatalog, entries_of, with_extra,
};
use crate::openai::config::Backend;
use crate::openai::testing::{catalog_fixture, start};

const BASE_URL: &str = "https://backend.test/codex";

fn fixture_catalog(backend: Backend, etag: Option<&str>, now: Timestamp) -> Catalog {
    let body: Value = serde_json::from_str(&catalog_fixture("models.json")).unwrap();
    let (entries, _) = entries_of(&body).unwrap();
    Catalog::from_backend(backend, BASE_URL, entries, etag.map(str::to_owned), now)
}

fn ids(models: &[ModelInfo]) -> Vec<&str> {
    models.iter().map(|model| model.id.as_str()).collect()
}

fn model<'a>(models: &'a [ModelInfo], id: &str) -> &'a ModelInfo {
    models.iter().find(|model| model.id == id).unwrap()
}

#[test]
fn every_entry_that_reads_is_kept_and_the_broken_ones_are_counted() {
    let body: Value = serde_json::from_str(&catalog_fixture("models.json")).unwrap();
    let (entries, broken) = entries_of(&body).unwrap();
    let slugs: Vec<&str> = entries.iter().map(|entry| entry.slug.as_str()).collect();
    assert_eq!(
        slugs,
        [
            "gpt-7-sol",
            "gpt-7-luna",
            "gpt-7-hidden",
            "gpt-7-unpicked",
            "gpt-7-codex-version",
            "gpt-7-odd-tool",
            "gpt-7-odd-window"
        ]
    );
    assert_eq!(broken, 2, "the entry without a slug and the one with a bad member");
}

#[test]
fn a_body_without_a_list_of_models_has_no_entries() {
    assert_eq!(entries_of(&json!({"data": []})), None);
    assert_eq!(entries_of(&json!({"models": {}})), None);
    assert_eq!(entries_of(&json!({"models": []})).map(|(entries, _)| entries.len()), Some(0));
}

#[test]
fn the_listed_models_are_offered_best_priority_first() {
    let catalog = fixture_catalog(Backend::Subscription, None, start());
    let models = catalog.models();
    assert_eq!(
        ids(&models),
        ["gpt-7-luna", "gpt-7-sol", "gpt-7-codex-version", "gpt-7-odd-window"]
    );
    assert_eq!(catalog.default_model().as_deref(), Some("gpt-7-luna"));
    assert_eq!(catalog.left_out(), 3);
}

#[test]
fn hidden_models_and_unknown_tool_forms_are_left_out() {
    let models = fixture_catalog(Backend::Subscription, None, start()).models();
    for id in ["gpt-7-hidden", "gpt-7-unpicked", "gpt-7-odd-tool"] {
        assert!(!ids(&models).contains(&id), "{id}");
    }
}

#[test]
fn a_minimal_client_version_does_not_leave_a_model_out() {
    let models = fixture_catalog(Backend::Subscription, None, start()).models();
    let codex = model(&models, "gpt-7-codex-version");
    assert!(!codex.freeform_tools, "the function form");
}

#[test]
fn the_api_backend_leaves_out_the_models_that_it_does_not_serve() {
    let models = fixture_catalog(Backend::Api, None, start()).models();
    assert_eq!(ids(&models), ["gpt-7-sol", "gpt-7-codex-version", "gpt-7-odd-window"]);
}

#[test]
fn each_model_gets_its_window_efforts_and_tool_form() {
    let models = fixture_catalog(Backend::Subscription, None, start()).models();
    let sol = model(&models, "gpt-7-sol");
    assert_eq!(sol.context_window, Some(300_000));
    assert_eq!(sol.max_context_window, Some(900_000));
    assert_eq!(sol.efforts, ["low", "medium", "high"]);
    assert_eq!(sol.default_effort.as_deref(), Some("medium"));
    assert!(sol.freeform_tools);
    assert!(sol.prefer_websockets);
    assert_eq!(sol.max_output_tokens, None, "a catalog has no output limit");

    let luna = model(&models, "gpt-7-luna");
    assert_eq!(luna.context_window, Some(128_000));
    assert_eq!(luna.max_context_window, Some(128_000), "no larger window than its own");
    assert!(!luna.freeform_tools, "no apply_patch_tool_type is the function form");
    assert!(!luna.prefer_websockets);

    let odd = model(&models, "gpt-7-odd-window");
    assert_eq!(odd.context_window, Some(500_000), "a broken window takes the largest one");
    assert_eq!(odd.max_context_window, Some(500_000));
}

/// Codex lists `persistent` with the efforts of gpt-6.3-astra, but it is a mode of
/// Codex: no request of efr can send it.
#[test]
fn a_mode_of_codex_is_not_offered_as_an_effort() {
    let level = |effort: &str| json!({"effort": effort, "description": "a level"});
    let body = json!({"models": [{
        "slug": "gpt-7-astra",
        "supported_reasoning_levels": [level("low"), level("ultra"), level("persistent")],
        "default_reasoning_level": "persistent",
        "apply_patch_tool_type": "freeform",
    }]});
    let (entries, _) = entries_of(&body).unwrap();
    let catalog = Catalog::from_backend(Backend::Subscription, BASE_URL, entries, None, start());
    let models = catalog.models();
    let astra = model(&models, "gpt-7-astra");
    assert_eq!(astra.efforts, ["low", "ultra"]);
    assert_eq!(astra.default_effort, None, "a mode as the default gives no default");
}

#[test]
fn efr_sends_its_own_version() {
    assert_eq!(CLIENT_VERSION, env!("CARGO_PKG_VERSION"));
}

#[test]
fn only_a_list_from_the_same_backend_for_this_efr_sends_its_tag() {
    let fetched = fixture_catalog(Backend::Subscription, Some("\"v1\""), start());
    assert_eq!(fetched.etag_for(BASE_URL), Some("\"v1\""));
    assert_eq!(fetched.etag_for("https://other.test/codex"), None);
    let older = Catalog { client_version: Some("0.0.0-old".to_owned()), ..fetched.clone() };
    assert_eq!(older.etag_for(BASE_URL), None);
    assert_eq!(Catalog::builtin(Backend::Subscription).etag_for(BASE_URL), None);
}

#[test]
fn a_new_list_replaces_the_current_one() {
    let shared = ModelCatalog::new(Catalog::builtin(Backend::Subscription));
    let fetched = fixture_catalog(Backend::Subscription, Some("\"v1\""), start());
    let applied = shared.apply(Fetched::Changed(fetched.clone()), start());
    assert_eq!(applied, Applied::Changed(std::sync::Arc::new(fetched)));
    let current = shared.current();
    assert_eq!(current.origin(), CatalogOrigin::Backend);
    assert_eq!(current.fetched_at(), Some(start()));
    assert_eq!(current.default_model().as_deref(), Some("gpt-7-luna"));
}

#[test]
fn not_modified_confirms_the_current_list_with_a_new_time() {
    let cached = Catalog {
        origin: CatalogOrigin::Cache,
        ..fixture_catalog(Backend::Subscription, Some("\"v1\""), start())
    };
    let shared = ModelCatalog::new(cached);
    let later = start().checked_add(SignedDuration::from_hours(2)).unwrap();
    let Applied::Revalidated(current) = shared.apply(Fetched::NotModified, later) else {
        panic!("not revalidated");
    };
    assert_eq!(current.origin(), CatalogOrigin::Backend);
    assert_eq!(current.fetched_at(), Some(later));
    assert_eq!(current.etag(), Some("\"v1\""));
    assert_eq!(shared.current(), current);
}

#[test]
fn not_modified_without_a_list_changes_nothing() {
    let shared = ModelCatalog::new(Catalog::builtin(Backend::Subscription));
    assert_eq!(shared.apply(Fetched::NotModified, start()), Applied::Ignored);
    assert_eq!(shared.current().origin(), CatalogOrigin::Builtin);
}

#[test]
fn a_list_that_offers_no_model_that_efr_can_use_is_refused() {
    let shared = ModelCatalog::new(Catalog::builtin(Backend::Subscription));
    let body = json!({"models": [
        {"slug": "gpt-8", "visibility": "list", "apply_patch_tool_type": "grammar"},
        {"slug": "gpt-8-hidden", "visibility": "hide"},
    ]});
    let (entries, _) = entries_of(&body).unwrap();
    let fetched = Catalog::from_backend(Backend::Subscription, BASE_URL, entries, None, start());
    assert_eq!(shared.apply(Fetched::Changed(fetched), start()), Applied::Refused { listed: 2 });
    assert_eq!(shared.current().origin(), CatalogOrigin::Builtin);
}

#[test]
fn the_models_of_the_config_lie_over_the_catalog() {
    let catalog = vec![
        ModelInfo::new("a").with_context_window(100_000).with_max_output_tokens(8_000),
        ModelInfo::new("b").with_context_window(200_000),
    ];
    let extra = vec![
        ModelInfo::new("a").with_max_output_tokens(4_000),
        ModelInfo::new("c").with_context_window(50_000),
    ];
    let merged = with_extra(catalog, &extra);
    assert_eq!(ids(&merged), ["a", "b", "c"]);
    assert_eq!(merged[0].context_window, Some(100_000), "a missing value keeps the catalog's");
    assert_eq!(merged[0].max_output_tokens, Some(4_000));
    assert_eq!(merged[2].context_window, Some(50_000));
}

#[test]
fn the_input_kinds_come_from_the_modalities_and_only_the_api_reads_a_pdf() {
    let entry = |slug: &str, modalities: Value| {
        let mut entry =
            json!({"slug": slug, "visibility": "list", "apply_patch_tool_type": "freeform"});
        if !modalities.is_null() {
            entry["input_modalities"] = modalities;
        }
        entry
    };
    let body = json!({"models": [
        entry("missing", Value::Null),
        entry("text", json!(["text"])),
        entry("both", json!(["text", "image"])),
    ]});
    let (entries, _) = entries_of(&body).unwrap();
    let inputs = |backend: Backend| -> Vec<InputKinds> {
        Catalog::from_backend(backend, BASE_URL, entries.clone(), None, start())
            .models()
            .iter()
            .map(|model| model.inputs)
            .collect()
    };
    let api = InputKinds { image: true, pdf: true };
    let plan = InputKinds { image: true, pdf: false };
    let text = InputKinds::default();
    assert_eq!(inputs(Backend::Api), [api, text, api], "a missing value reads text and images");
    assert_eq!(inputs(Backend::Subscription), [plan, text, plan]);
}
