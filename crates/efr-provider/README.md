# efr-provider

## Purpose

The model boundary. The conversation talks to every model through the types in this
crate and never sees a provider's API: `efr_providers::openai` and
`efr_providers::anthropic` convert them to and from the wire.

Modules:

- `message`: canonical `Message { role, content, provider_raw }` with `Role` (user,
  assistant) and `ContentBlock` (text, tool call, tool result, reasoning, attachment).
  `ContentBlock::Attachment` and the `attachments` of a tool result hold an
  `AttachmentPart`: the metadata of an `efr_protocol::Attachment`, and `data`, the
  base64 bytes that only the request copy of a turn holds. `data` is not in the serde
  form, so the history, `turn_messages` and the cache of a turn never hold bytes. The
  image block of earlier versions is gone: no code made one.
  `provider_raw` is native passthrough: the provider's own items for an assistant
  message (for the Responses API, the encrypted `reasoning` item and the exact
  `function_call` items), saved verbatim with the turn's messages in `efr-store`
  (`turn_messages`, not the event log) and sent back unchanged on the next request to
  the same provider and model. Only that provider reads it; when the
  conversation switches providers the history assembler drops it.
- `request`: `Request { model, system, messages, tools, hosted, max_output_tokens,
  effort, side_call, output, one_shot, provider_options }` and `ToolDefinition`, the
  tool as the model sees it. `hosted` holds the tools that the provider runs inside the
  call (`HostedTool`, below); it is left out of the serde form when empty, so every
  recorded request without one keeps its bytes. `Request::has_web_search` says whether
  it holds the web tool: a provider sends the raw items of an earlier web step back
  only in such a request. `effort`
  is the reasoning effort of the call (`low`, `medium`, `high` and so on, one of
  `ModelInfo::efforts`), absent for the provider's default for the model. Every
  provider reads it and maps it to its own field: OpenAI's `reasoning.effort`,
  Anthropic's `output_config.effort`. `provider_options` holds options that only one
  provider reads, such as OpenAI's `prompt_cache_key`; the conversation sends them to
  every provider, so a provider ignores the keys it does not know and never puts them
  into its request body. `side_call` is true for a call whose last message and answer
  never join the history, such as a compaction's summary request; a provider with
  explicit cache markers does not make its tail a long-lived cache entry. `output`
  (`OutputSchema`: a name and a JSON schema) asks for an answer that is one JSON object
  of that schema, such as the classifier's verdict; each provider sends it as its own
  structured output field. `one_shot` is true for a single request that no other
  request builds on, such as a review by the classifier: a provider with explicit
  cache markers puts none on its tail.
  `efr-tools` has its own `ToolSpec`; the conversation converts between the two,
  because neither crate depends on the other. A tool is a function tool
  (`ToolDefinition::function`: a JSON Schema of its input object) or a freeform tool
  (`ToolDefinition::freeform`: its input is plain text that a `ToolGrammar`
  describes, Lark or a regular expression). A freeform tool keeps the schema of its
  function form in `input_schema`: one required string member, `FREEFORM_INPUT`
  (`input`), from `freeform_input_schema`.
- `event`: `ProviderEvent` (`TextDelta`, `ReasoningDelta`, `ToolCallStart`,
  `ToolCallDelta`, `ToolCallEnd`, the hosted steps `HostedCallStart` and
  `HostedCallEnd`, `Citation`, `Usage`, `Done`, `Limits`, `Raw`) and `StopReason`.
  `Limits { windows }` tells how full the usage windows of the account were at the
  start of the call (a ChatGPT plan), as the wire type `efr_protocol::LimitWindow`
  (re-exported here); it mostly comes first, and `CompletionBuilder` ignores it. The order a
  provider keeps is documented on the type: a tool call is start, deltas, end (with
  the complete arguments); a hosted step is one start, then at most one end with the
  complete action, and an end may come without a start in the same answer (its start
  was in an earlier answer of the turn); a `Citation` with `placed` comes right after
  the text that it backs; `Done` is last and carries the message's `provider_raw`;
  provider events with no canonical form become `Raw` instead of being dropped. No
  encrypted content of a provider is in an event: it stays in `provider_raw`.
  `StopReason::PauseTurn` (Anthropic's `pause_turn`) means that the turn sends the
  paused answer back and goes on.
- `hosted`: the hosted tools. `HostedTool::WebSearch { access, max_uses,
  urls_from_conversation }` is the provider's web tool: `WebAccess::Stored` (the
  provider's stored copy of the web, OpenAI's `external_web_access: false`) or `Live`,
  the most searches of a turn for a provider that takes a limit, and whether a page
  fetch may take a URL from any message of the conversation (false unless the turn
  runs in `full`: then a fetch takes only a URL that a search or a fetch found). It is a field of its own and not a `ToolDefinition`: efr does
  not run it, so `Request::offers`, the toolbox and the permission check never see it.
  `WebSupport` (`None`, `Live`, `StoredOrLive`) is what `Provider::web_search` says;
  the default `None` keeps every fake provider of the tests as it is.
  `Provider::web_fetch_limited` says whether the provider's fetch keeps to the pages
  that its own search or fetch found when a request does not allow the URLs of the
  conversation (true for Anthropic's `url_sources`; false by default, as for OpenAI's
  `open_page`, which opens any URL); the preamble's web line depends on it. The steps of a
  hosted tool come back as events: `HostedAction` (`Search { query }`,
  `Open { url }`, `Find { pattern, url }`), `HostedOutcome` (`Done { results }`, with
  `WebResult { url, title }` when the provider gives the results, or
  `Failed { error }`, with the wire's `WebError`: efr's words for every provider's
  codes).
- `usage`: `TokenUsage` with cached, cache write and reasoning parts; usages add with
  saturation and convert to the wire's `efr_protocol::Usage`. See "Token counts"
  below for what each count means.
- `notice`: `CallNotice` (`Connecting`, `Connected`, `Retrying` with the attempt, the
  wait and the HTTP status) and the `CallNotices` trait that hears them, with
  `NoNotices`. `Provider::stream_with_notices` tells them while a model call waits for
  its answer, so a person sees a retry that would look like a slow model. Its default
  calls `stream` and says nothing; `stream` of a provider that tells calls it with
  `NoNotices`.
- `provider`: the `Provider` trait, dyn-compatible through `async-trait`.
  `stream(Request) -> ProviderStream` is the one model call a provider implements;
  `complete` collects it by default, and `models` defaults to an empty list. `warm`
  makes the connection of a next call ready before it (a token that ends soon, a
  WebSocket that the provider keeps), with what a `Warmup` knows of the call (its model
  and its conversation); it never sends a model request and never fails, and by default
  it does nothing and says that the call goes over the shared HTTP pool. `models`
  returns a copy, because the list can change while the provider runs, such as when
  a new model catalog comes from the backend. `id` is also required: a `ProviderId`
  such as `openai-subscription` or `openai-api`, which decides whose `provider_raw` a
  message carries. `ModelInfo` describes a model's limits (its window, the largest
  window that a setting can raise it to, its output limit), the reasoning efforts it
  takes with the backend's default, whether it takes freeform tools, whether the
  backend prefers a WebSocket transport for it, and its `edit_tool`.
- `attachment` (ADR 0026): `AttachmentPart`, `EncodedBytes` (standard base64 in an
  `Arc<str>`, so a request copies no bytes; its `Debug` shows only the length),
  `label` (the one text that every provider writes around an attachment: an
  `<attachment>` tag with the id, the name, the type, the size, the path and the
  origin, each value on one line with `"`, `<`, `>` and `&` as `_`; for a file that
  does not go as content, the line that says so, with the `reason` of the attachment
  and its `reason_limit` when it has one (`[efr: not sent as content: the PDF is over 5
  MiB. Open the file at the path.]`; with no reason the line of 0.0.16, byte for
  byte); `Label::alone` is the label with no
  content, and `LABEL_CLOSE` its end), `AttachmentPart::sent_media_type` (the type of
  the bytes that a model gets), `block_parts` and `block_parts_mut` (the one walk of
  the parts of a block: an attachment block or the attachments of a tool result),
  `fit` (the budget of a request, a
  pure function: at most `MAX_IMAGE_BLOCKS` = 90 images, `MAX_DATA_BYTES` = 100 MB of
  base64 and attachments of at most `WINDOW_SHARE_PERCENT` = 50 percent of the window;
  over a limit, a part that is over it alone loses its data first, then the oldest
  parts lose their data until the request is at half of that limit) and
  `attachment_tokens` (the one count of the meter and the prune, over the parts with
  data, by `content_tokens` of each: an image is `ceil(w/28) * ceil(h/28)` tokens up
  to 4,784, a PDF 4,500 for each page, or its bytes / 4 with no page count). The PDF
  limits `PDF_MAX_BYTES` (5 MiB) and `PDF_MAX_PAGES` (100) are here too.
  `ModelInfo::inputs` (`InputKinds { image, pdf }`) says what a model reads besides
  text.
- `unoffered`: `unoffered_call_text` and `unoffered_result_text`, the text in place of
  a tool call, and of its result, when the request does not offer the call's tool
  (`Request::offers`). The conversation puts this text in the canonical messages and
  keeps `provider_raw`; a provider that sends raw items back sends such a raw call as
  the same text, or sends the canonical content in place of the raw items.
- `provider_id`: `ProviderId`, 1 to 64 bytes of `[a-z0-9-]`, because it appears in
  logs, the config and the event log. An account adds a `.` and a name of
  `[a-z0-9-]` that starts with a letter, such as `anthropic-api.work`; `kind()` and
  `account()` read the two parts.
- `completion`: `Completion` and `CompletionBuilder`, which fold a stream into the
  assistant message by the order rules of `ProviderEvent` and reject a stream that
  breaks them. A `HostedCallStart` is a border of the text: the next text delta starts
  a new text block, and `segment_text()` gives the text after the last border, so the
  turn can end an assistant message before the row of a web step. A hosted end and a
  citation change nothing. The conversation pushes each event into a builder as it forwards it,
  so the stored message and what clients saw come from the same events.
- `token_source`: the `TokenSource` trait (`access_token`, `invalidate`,
  `refreshable`) and `StaticToken` for an API key. `refreshable` is true by default
  and false for a token that never changes, such as an API key: a provider then fails
  at the first 401 and does not send the same key again. A provider holds an `Arc<dyn TokenSource>` and never
  sees a refresh token; `efr-oauth-openai` implements the trait for the subscription
  login. `access_token` returns an `AccessToken`: the token as a
  `secrecy::SecretString` (re-exported with `ExposeSecret`), whose `Debug` is
  redacted, and the account it belongs to, which the subscription path sends as
  `chatgpt-account-id`. The source reads the account from the token's claims, so a
  provider never parses a JWT and the token and its account come from one login.
- `error`: `ProviderError`, the crate's one error type, shared by every provider.
  `Unauthorized { message }` is what a provider reports after a 401 survived one
  `TokenSource::invalidate` and retry, or at the first 401 from a source that is not
  `refreshable`; `message` is the server's own text when it sent one (an expired key,
  a missing scope), never text from the request. `RateLimited` carries the delay the
  provider asked for and, when the headers of the answer showed it, the bucket of the
  key that ran out (`limit`, such as `requests` with its reset). `Overloaded` says that the provider took no new request because
  it is overloaded (Anthropic's 529), after the provider's own retries; it is not a
  limit of the account. `LimitReached { reached, message, windows }` is a limit of the
  account that a short wait does not end: the usage limit of a plan, no credit left, or
  a spend limit, as the wire type `efr_protocol::LimitReached` (re-exported here with
  `LimitKind`) with its reset when the provider told it, and the usage windows that the
  error answer told (empty when it told none); a provider never sends such
  a request again, and efrd offers the other accounts that serve the model. The
  conversation fails a turn with the code `busy` for all three. `ContextOverflow` says that the request does not fit in the model's
  context window; it is never transient, and the conversation compacts before it sends
  again. A provider builds an error answer of its API with `ProviderError::api`, which
  picks `ContextOverflow` for the code `context_length_exceeded`, HTTP 413 or a message
  that starts with `prompt is too long`, and `Api` for the rest.
  `ModelInfo::context_window`, `ModelInfo::max_context_window` and
  `ModelInfo::max_output_tokens` are where a provider reports a model's limits; the
  daemon lays the entries of `[openai] models` over them.

Freeform tools. Which models take the freeform form is a fact about the model, so
each provider knows it in its own model catalog and says it as
`ModelInfo::freeform_tools`; `efr_providers::openai` reads it from the backend's
`apply_patch_tool_type`. A provider sends a freeform tool in its
freeform form only to a model that takes it, and in its function form to every other
model. A call in the freeform form is a `ContentBlock::ToolCall` with `freeform` set
and the text as a JSON string `input`; its stream is a `ToolCallStart` with
`freeform` set, deltas and an end whose `arguments` are that text, which
`CompletionBuilder` keeps as it came. A call in the function form is an ordinary
call whose input is `{"input": "<text>"}`. The flag stays with the call in the
stored turn messages and in the event log (`tool_call_started`), so the next request
sends the call, and its result, back in the form the model wrote it. A tool reads
both forms the same way (`efr_tools::freeform_text`).

Token counts. Every provider reports the counts of one call in the same sense, so the
context gauge, the compaction trigger and the cache hit rate work alike for all of
them:

| Count | Meaning | OpenAI Responses | Anthropic Messages |
|---|---|---|---|
| `input_tokens` | The whole input of the call | `input_tokens` | `input_tokens + cache_creation_input_tokens + cache_read_input_tokens` |
| `cached_input_tokens` | The part of `input_tokens` read from the prompt cache | `input_tokens_details.cached_tokens` | `cache_read_input_tokens` |
| `cache_write_tokens` | The part of `input_tokens` written to the prompt cache, every time to live | `input_tokens_details.cache_write_tokens` | `cache_creation_input_tokens` |
| `cache_write_1h_tokens` | The part of `cache_write_tokens` written for one hour | always 0 | `cache_creation.ephemeral_1h_input_tokens` |
| `output_tokens` | Everything the model produced | `output_tokens` | `output_tokens` |
| `reasoning_tokens` | The part of `output_tokens` spent on reasoning | `output_tokens_details.reasoning_tokens` | `output_tokens_details.thinking_tokens` |

The cache counts are parts of `input_tokens` and are never added to it again. The
Anthropic sum matters: that API's `input_tokens` is only the part after the last cache
breakpoint, and without the sum a warm cache shows a context of about 0% and the
compaction never runs. A missing part counts as zero. The hit rate of a turn is
`cached_input_tokens / input_tokens` over its calls.

Edit tools. `ModelInfo::edit_tool` says with which tool a model changes a file, the
form that it was trained on: `EditTool::ApplyPatch` (`apply_patch`, a patch in the
Codex format, the default of `ModelInfo::new`) for OpenAI's models, and
`EditTool::Replace` (`edit`: `path`, `old_string`, `new_string`, `replace_all`, on
`efr_tools::patch::replace`) for Anthropic's models. The code that builds a request's tool
list offers the model only the tool that `edit_tool` names, beside `write_file` and
`read_file`. The tool list then stays the same while the model stays, so it does not
break the prompt cache. `Provider::default_edit_tool` names the tool of a model that
`Provider::models` does not list, such as before a provider has its list:
`EditTool::ApplyPatch` unless the provider says otherwise (the Anthropic provider says
`EditTool::Replace`).

Serde forms: names are snake_case, internally tagged enums use the member `kind`,
optional members are left out when empty and unknown members are ignored, as on the
daemon's own socket.

## Tier

Tier 1.

## Allowed dependencies

`efr-protocol` (for `Base64Bytes`, `Usage` and the attachment types) and `efr-stdx`,
for `text::one_line` and `text::byte_size` in the label of an attachment, so the label
of efrd and the row of `efr` write one size text. Nothing here reads a clock or draws
randomness; token refresh timing lives in `efr-oauth-openai`. `xtask/src/deps.rs` holds
the allowlist.

Third-party crates: `async-trait`, `futures`, `secrecy`, `serde`, `serde_json` and
`thiserror`.

## Invariant

- The conversation never depends on a provider's API: everything it sends or receives
  is a type from this crate.
- A provider client never sees how its token was obtained: tokens arrive only through
  `TokenSource`, which is why `efr-providers` may not depend on
  `efr-oauth-openai` (a forbidden edge in `xtask/src/deps.rs`). Tokens never reach a
  `Debug` string.
- `provider_raw` is opaque outside the provider that wrote it and survives storage
  unchanged: the same `serde_json::Value` comes back, numbers and strings exactly
  (object members come back sorted by key, so a provider must not depend on their
  order, and floats round trip only as well as serde_json's default parser allows).

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-provider
```

The tests pin the JSON shape of every canonical type and round-trip it, including a
proptest that any JSON value (without floats) survives as `provider_raw`; decision
tables cover the stream order rules of `CompletionBuilder` and the `ProviderId`
naming rules; an in-memory provider that implements only the required methods is
driven through `Arc<dyn Provider>`. They use no network, no real-time sleeps and no
Zig.
