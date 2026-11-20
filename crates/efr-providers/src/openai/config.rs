//! Which backend a provider talks to, and how.

use efr_http::{HeaderValue, HttpRequest, RetryPolicy};
use efr_provider::ModelInfo;

use crate::openai::OpenAiError;

/// The ChatGPT subscription backend that Codex uses
/// (`codex-rs/model-provider-info/src/lib.rs`, `CHATGPT_CODEX_BASE_URL`; goose
/// `chatgpt_codex.rs`, `CODEX_API_ENDPOINT`).
pub const SUBSCRIPTION_BASE_URL: &str = "https://chatgpt.com/backend-api/codex";

/// The public API, reached with an API key.
pub const API_BASE_URL: &str = "https://api.openai.com/v1";

/// The `originator` header the subscription path sends unless the config names
/// another. Codex sends `codex_cli_rs`, opencode `opencode`; which values the backend
/// accepts from a client other than Codex is an open question of the structure
/// document, so the value is configurable.
pub const DEFAULT_ORIGINATOR: &str = "efr";

/// The two ways of reaching OpenAI's models.
///
/// They differ in the base URL and the headers, and the subscription backend refuses
/// a few request fields that the API accepts. Their `provider_raw` items are not
/// interchangeable: encrypted reasoning is bound to the account that produced it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Backend {
    /// The ChatGPT subscription backend, with a token from the subscription login. It
    /// takes the `chatgpt-account-id` and `originator` headers and no
    /// `max_output_tokens` (Codex never sends one, and opencode removes it to match).
    Subscription,
    /// The public API, with an API key.
    Api,
}

/// Whether model calls go over the Responses WebSocket transport.
///
/// A WebSocket keeps one connection open for each conversation, so a model call skips
/// the TCP and TLS setup and, while the same connection holds the previous answer, sends
/// only the new input. Any call that the socket cannot serve goes over HTTP instead.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum WebSocketMode {
    /// Follow the model: a model that prefers WebSockets uses one, any other model
    /// uses HTTP.
    #[default]
    Auto,
    /// Every model uses a WebSocket.
    On,
    /// Every model uses HTTP.
    Off,
}

/// The settings of one [`OpenAiProvider`](crate::openai::OpenAiProvider), built by the daemon
/// from its config file.
///
/// Start from [`OpenAiConfig::subscription`] or [`OpenAiConfig::api`] and adjust it
/// with the `with_` methods.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenAiConfig {
    backend: Backend,
    base_url: String,
    originator: String,
    organization: Option<String>,
    project: Option<String>,
    models: Vec<ModelInfo>,
    retry: RetryPolicy,
    websocket: WebSocketMode,
}

impl OpenAiConfig {
    /// The ChatGPT subscription backend at [`SUBSCRIPTION_BASE_URL`], with the
    /// [`DEFAULT_ORIGINATOR`], no models of its own (the
    /// [catalog](crate::openai::ModelCatalog) lists them) and the default retry policy.
    pub fn subscription() -> Self {
        OpenAiConfig::with_backend(Backend::Subscription, SUBSCRIPTION_BASE_URL)
    }

    /// The public API at [`API_BASE_URL`], with the defaults of
    /// [`OpenAiConfig::subscription`].
    pub fn api() -> Self {
        OpenAiConfig::with_backend(Backend::Api, API_BASE_URL)
    }

    fn with_backend(backend: Backend, base_url: &str) -> Self {
        OpenAiConfig {
            backend,
            base_url: base_url.to_owned(),
            originator: DEFAULT_ORIGINATOR.to_owned(),
            organization: None,
            project: None,
            models: Vec::new(),
            retry: RetryPolicy::default(),
            websocket: WebSocketMode::Auto,
        }
    }

    /// The same config with requests going to `base_url`, such as a test server or a
    /// proxy. Requests go to `<base_url>/responses`; a trailing `/` is ignored. Fails
    /// unless the result is an absolute `http` or `https` URL.
    pub fn with_base_url(mut self, base_url: &str) -> Result<Self, OpenAiError> {
        let base_url = base_url.trim_end_matches('/');
        HttpRequest::post(&responses_url(base_url))
            .map_err(|source| OpenAiError::InvalidBaseUrl { source })?;
        base_url.clone_into(&mut self.base_url);
        Ok(self)
    }

    /// The same config with `originator` as the value of the `originator` header on the
    /// subscription path. Fails when the value cannot be a header value.
    pub fn with_originator(mut self, originator: &str) -> Result<Self, OpenAiError> {
        if HeaderValue::from_str(originator).is_err() {
            return Err(OpenAiError::InvalidOriginator { originator: originator.to_owned() });
        }
        originator.clone_into(&mut self.originator);
        Ok(self)
    }

    /// The same config billing `organization` on the API path, sent as the
    /// `OpenAI-Organization` header of every request and fetch with an API key. Fails
    /// when the value cannot be a header value.
    pub fn with_organization(mut self, organization: &str) -> Result<Self, OpenAiError> {
        if HeaderValue::from_str(organization).is_err() {
            return Err(OpenAiError::InvalidOrganization { organization: organization.to_owned() });
        }
        self.organization = Some(organization.to_owned());
        Ok(self)
    }

    /// The same config billing `project` on the API path, sent as the `OpenAI-Project`
    /// header of every request and fetch with an API key. Fails when the value cannot
    /// be a header value.
    pub fn with_project(mut self, project: &str) -> Result<Self, OpenAiError> {
        if HeaderValue::from_str(project).is_err() {
            return Err(OpenAiError::InvalidProject { project: project.to_owned() });
        }
        self.project = Some(project.to_owned());
        Ok(self)
    }

    /// The same config with `models` laid over the catalog: a model of the catalog
    /// takes the window and output limit that its entry here gives, and a model that
    /// the catalog does not list is added. The daemon puts the models of
    /// `[openai] models` here.
    #[must_use]
    pub fn with_models(mut self, models: Vec<ModelInfo>) -> Self {
        self.models = models;
        self
    }

    /// The same config retrying with `retry`. Whatever the policy, a request is sent
    /// again only when the server certainly did not act on it (see
    /// `efr_http::RetryPolicy`), so a model call never runs twice.
    #[must_use]
    pub fn with_retry(mut self, retry: RetryPolicy) -> Self {
        self.retry = retry;
        self
    }

    /// The same config choosing with `mode` whether model calls go over a WebSocket.
    #[must_use]
    pub fn with_websocket(mut self, mode: WebSocketMode) -> Self {
        self.websocket = mode;
        self
    }

    /// The backend.
    pub fn backend(&self) -> Backend {
        self.backend
    }

    /// The base URL, without a trailing `/`.
    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    /// The URL requests are posted to.
    pub fn responses_url(&self) -> String {
        responses_url(&self.base_url)
    }

    /// The `originator` header value of the subscription path.
    pub fn originator(&self) -> &str {
        &self.originator
    }

    /// The organization of the API path, when one is set.
    pub fn organization(&self) -> Option<&str> {
        self.organization.as_deref()
    }

    /// The project of the API path, when one is set.
    pub fn project(&self) -> Option<&str> {
        self.project.as_deref()
    }

    /// The URL of the model list: the subscription's catalog or the API's ids.
    pub fn models_url(&self) -> String {
        format!("{}/models", self.base_url)
    }

    /// The models that the config lays over the catalog.
    pub fn models(&self) -> &[ModelInfo] {
        &self.models
    }

    /// The retry policy.
    pub fn retry(&self) -> &RetryPolicy {
        &self.retry
    }

    /// Whether model calls go over a WebSocket.
    pub fn websocket(&self) -> WebSocketMode {
        self.websocket
    }

    /// True when a call for `model` tries a WebSocket first: always with
    /// [`WebSocketMode::On`], never with [`WebSocketMode::Off`], and with
    /// [`WebSocketMode::Auto`] when the catalog says that the model prefers WebSockets
    /// (`prefer_websockets`). A model that the catalog does not list uses HTTP under
    /// [`WebSocketMode::Auto`].
    pub(crate) fn uses_websocket(&self, model: Option<&ModelInfo>) -> bool {
        match self.websocket {
            WebSocketMode::Auto => model.is_some_and(|model| model.prefer_websockets),
            WebSocketMode::On => true,
            WebSocketMode::Off => false,
        }
    }
}

fn responses_url(base_url: &str) -> String {
    format!("{base_url}/responses")
}

#[cfg(test)]
mod tests;
