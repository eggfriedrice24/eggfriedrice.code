use pretty_assertions::assert_eq;
use rstest::rstest;

use super::{CLASSIFIER_MODEL, is_reasoning_model};
use crate::openai::{Backend, Catalog};

/// A model as the table test compares it: id, efforts, default effort, largest window.
type Row = (String, Vec<String>, Option<String>, Option<u64>);

#[test]
fn the_builtin_table_is_codexs_listed_catalog_in_priority_order() {
    let models: Vec<Row> = Catalog::builtin(Backend::Subscription)
        .models()
        .into_iter()
        .map(|model| (model.id, model.efforts, model.default_effort, model.max_context_window))
        .collect();
    let ultra = ["low", "medium", "high", "xhigh", "max", "ultra"];
    let max = ["low", "medium", "high", "xhigh", "max"];
    let entry = |id: &str, efforts: &[&str], default: &str, most: u64| {
        (
            id.to_owned(),
            efforts.iter().map(|effort| (*effort).to_owned()).collect::<Vec<_>>(),
            Some(default.to_owned()),
            Some(most),
        )
    };
    assert_eq!(
        models,
        [
            entry("gpt-6.3-astra", &ultra, "low", 872_000),
            entry("gpt-6.2-sol", &ultra, "low", 872_000),
            entry("gpt-6.2-astra", &ultra, "low", 872_000),
            entry("gpt-6.1-terra", &ultra, "low", 872_000),
            entry("gpt-6.1-sol", &ultra, "low", 872_000),
            entry("gpt-6-astra", &ultra, "low", 872_000),
            entry("gpt-6-sol", &ultra, "medium", 872_000),
            entry("gpt-6-luna", &max, "medium", 872_000),
            entry("gpt-5.6-sol", &ultra, "low", 872_000),
            entry("gpt-5.6-terra", &ultra, "medium", 872_000),
            entry("gpt-5.6-luna", &max, "medium", 872_000),
        ]
    );
}

/// The ChatGPT backend refuses gpt-5.5, so only the API's built-in list names it.
#[test]
fn the_legacy_model_is_listed_for_the_api_only() {
    let ids = |backend| -> Vec<String> {
        Catalog::builtin(backend).models().into_iter().map(|model| model.id).collect()
    };
    assert!(!ids(Backend::Subscription).contains(&"gpt-5.5".to_owned()));
    assert!(ids(Backend::Api).contains(&"gpt-5.5".to_owned()));
}

#[test]
fn the_builtin_default_is_codexs_first_model_and_not_the_legacy_model() {
    assert_eq!(
        Catalog::builtin(Backend::Subscription).default_model().as_deref(),
        Some("gpt-6.3-astra")
    );
}

/// Codex gives three models a window of 500000 and the others 272000.
#[rstest]
#[case("gpt-6.2-sol", 500_000)]
#[case("gpt-6.1-terra", 500_000)]
#[case("gpt-6.1-sol", 500_000)]
#[case("gpt-6.3-astra", 272_000)]
#[case("gpt-6.2-astra", 272_000)]
#[case("gpt-6-astra", 272_000)]
#[case("gpt-6-luna", 272_000)]
fn each_builtin_model_has_the_window_of_codexs_catalog(#[case] id: &str, #[case] window: u64) {
    let models = Catalog::builtin(Backend::Subscription).models();
    let model = models.iter().find(|model| model.id == id).unwrap();
    assert_eq!(model.context_window, Some(window));
}

#[test]
fn every_builtin_model_reasons_takes_freeform_tools_and_has_a_window() {
    let models = Catalog::builtin(Backend::Subscription).models();
    let mut ids: Vec<&str> = models.iter().map(|model| model.id.as_str()).collect();
    for model in &models {
        assert!(is_reasoning_model(&model.id), "{}", model.id);
        assert!(model.freeform_tools, "{}", model.id);
        assert!(model.prefer_websockets, "{}", model.id);
        assert!(model.context_window.is_some(), "{}", model.id);
        let default = model.default_effort.as_deref().unwrap();
        assert!(model.efforts.iter().any(|effort| effort == default), "{}", model.id);
    }
    let count = ids.len();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), count);
}

#[test]
fn the_api_backend_has_the_same_models_without_ultra_and_with_medium_by_default() {
    // NOTE: gpt-5.5 is the API's only, which a test of its own covers.
    let api: Vec<_> =
        Catalog::builtin(Backend::Api).models().into_iter().filter(|m| m.id != "gpt-5.5").collect();
    let subscription = Catalog::builtin(Backend::Subscription).models();
    let ids = |models: &[efr_provider::ModelInfo]| -> Vec<String> {
        models.iter().map(|model| model.id.clone()).collect()
    };
    assert_eq!(ids(&api), ids(&subscription));
    for (api, subscription) in api.iter().zip(&subscription) {
        let expected: Vec<&String> =
            subscription.efforts.iter().filter(|effort| *effort != "ultra").collect();
        assert_eq!(api.efforts.iter().collect::<Vec<_>>(), expected, "{}", api.id);
        assert_eq!(api.default_effort.as_deref(), Some("medium"), "{}", api.id);
        assert_eq!(api.context_window, subscription.context_window, "{}", api.id);
        assert_eq!(api.max_context_window, subscription.max_context_window, "{}", api.id);
    }
    let gpt_6_1 = api.iter().find(|model| model.id == "gpt-6.1-sol").unwrap();
    assert_eq!(gpt_6_1.efforts, ["low", "medium", "high", "xhigh", "max"]);
}

#[rstest]
#[case("gpt-5.5", true)]
#[case("gpt-6-sol", true)]
#[case("gpt-5-codex", true)]
#[case("o3-mini", true)]
#[case("o4-mini", true)]
#[case("codex-mini-latest", true)]
#[case("gpt-5-chat-latest", false)]
#[case("gpt-4.1", false)]
#[case("gpt-4o", false)]
#[case("", false)]
fn reasoning_families(#[case] model: &str, #[case] reasons: bool) {
    assert_eq!(is_reasoning_model(model), reasons, "{model}");
}

#[test]
fn the_classifier_model_is_a_listed_model_that_takes_low_on_both_backends() {
    for backend in [Backend::Subscription, Backend::Api] {
        let models = Catalog::builtin(backend).models();
        let model = models.iter().find(|model| model.id == CLASSIFIER_MODEL);
        let model = model.unwrap_or_else(|| panic!("{CLASSIFIER_MODEL} on {backend:?}"));
        assert!(model.efforts.iter().any(|effort| effort == "low"), "{backend:?}");
        assert!(is_reasoning_model(&model.id));
    }
}
