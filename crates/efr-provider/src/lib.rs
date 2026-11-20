//! The model boundary: what the conversation sends to a model and what comes back,
//! whatever the provider.
//!
//! A [`Request`] carries canonical [`Message`]s made of [`ContentBlock`]s (text, tool
//! calls, tool results, reasoning, attachments) and [`ToolDefinition`]s, each a function
//! tool with a JSON Schema or a freeform tool with a [`ToolGrammar`], and the
//! [`HostedTool`]s that the provider runs inside the call, such as its web search
//! ([`WebAccess`], [`WebSupport`]). Each assistant
//! message keeps the provider's own items in `provider_raw`, so a provider gets back
//! exactly what it produced. The answer streams back as [`ProviderEvent`]s, ending with
//! a [`StopReason`] and the call's [`TokenUsage`]; the steps of a hosted tool come as
//! [`HostedAction`]s with their [`HostedOutcome`] ([`WebResult`], [`WebError`]).
//!
//! An attachment is an [`AttachmentPart`]: its metadata, and [`EncodedBytes`] only in
//! the copy of a request. [`label`] is the one text that every provider writes around
//! it, [`fit`] the budget of a request, and [`attachment_tokens`] the count that the
//! meter and the prune use. [`ModelInfo::inputs`] ([`InputKinds`]) says what a model
//! reads as content.
//!
//! [`Provider`] is the dyn-compatible trait every model client implements, named by a
//! [`ProviderId`]: [`Provider::stream`] is the one model call it must provide, returning
//! a [`ProviderStream`], and [`Provider::complete`] folds that stream into a
//! [`Completion`] with a [`CompletionBuilder`], which the conversation also uses while
//! it forwards events. [`Provider::stream_with_notices`] also tells a [`CallNotices`]
//! how the call starts ([`CallNotice`]): a connect, and each wait before another
//! attempt.
//!
//! A provider gets its credentials from a [`TokenSource`] ([`StaticToken`] for an API
//! key) as an [`AccessToken`], the token with the account it belongs to, and never
//! learns how a token was obtained. `SecretString` and `ExposeSecret` are re-exported
//! from `secrecy` because they appear in that trait.
//!
//! Allowed dependencies: `efr-protocol` (for `Attachment` and `Usage`) and `efr-stdx`
//! (the text rules of a label). What does not belong here: any provider's API,
//! endpoints or event names (`efr_providers::openai`), HTTP (`efr-http`), how a token
//! is obtained or refreshed (`efr-oauth-openai`), and tools themselves (`efr-tools`).

// NOTE: missing_docs is set here and not in Cargo.toml, because Cargo rejects a
// `[lints]` table that both inherits the workspace lints and adds its own.
#![warn(missing_docs)]

mod attachment;
mod completion;
mod error;
mod event;
mod hosted;
mod message;
mod notice;
mod provider;
mod provider_id;
mod request;
mod token_source;
mod unoffered;
mod usage;

pub use attachment::{
    AttachmentPart, EncodedBytes, IMAGE_MAX_TOKENS, IMAGE_PATCH_PX, LABEL_CLOSE, Label,
    MAX_DATA_BYTES, MAX_IMAGE_BLOCKS, PDF_BYTES_PER_TOKEN, PDF_MAX_BYTES, PDF_MAX_PAGES,
    PDF_PAGE_TOKENS, WINDOW_SHARE_PERCENT, attachment_tokens, block_parts, block_parts_mut,
    content_tokens, fit, label,
};
pub use completion::{Completion, CompletionBuilder};
// NOTE: the limit of an account in `ProviderError::LimitReached`, the windows of
// `ProviderEvent::Limits` and why a hosted step failed are the wire types, so a provider
// crate names them without a dependency of its own on the protocol.
pub use efr_protocol::{LimitKind, LimitReached, LimitWindow, WebError};
pub use error::ProviderError;
pub use event::{ProviderEvent, StopReason};
pub use hosted::{HostedAction, HostedOutcome, HostedTool, WebAccess, WebResult, WebSupport};
pub use message::{ContentBlock, Message, Role};
pub use notice::{CallNotice, CallNotices, NoNotices};
pub use provider::{EditTool, InputKinds, ModelInfo, Provider, ProviderStream, Warmup};
pub use provider_id::ProviderId;
pub use request::{
    FREEFORM_INPUT, GrammarSyntax, OutputSchema, Request, ToolDefinition, ToolGrammar,
    freeform_input_schema,
};
pub use secrecy::{ExposeSecret, SecretString};
pub use token_source::{AccessToken, StaticToken, TokenSource};
pub use unoffered::{unoffered_call_text, unoffered_result_text};
pub use usage::TokenUsage;
