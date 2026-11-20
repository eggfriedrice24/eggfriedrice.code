//! [`Settings`]: the whole file, typed, with the defaults filled in and the source of
//! every value.

use std::io;
use std::path::{Path, PathBuf};

use efr_permissions::{AllowRule, Policy, Rule};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use toml_edit::{Document, DocumentMut, Item};

use crate::keys::{self, Kind};
use crate::location::{key_at, location, span_of, span_of_entry, span_of_rule};
use crate::validate::{self, BadEntry, Invalid};
use crate::{
    AccountsSettings, AnthropicSettings, AttachmentsSettings, ClassifierSettings,
    CompactionSettings, ConfigError, ContextSettings, ConversationSettings, DEFAULT_LOG,
    DbusSettings, DiffSettings, JobsSettings, Location, ModelSettings, NetworkSettings,
    NotifySettings, OpenAiSettings, PermissionSettings, PresenceSettings, RecordingSettings,
    RemoteSettings, RenderSettings, ResumeSettings, SandboxSettings, ScreenChoice, ShellSettings,
    SnapshotSettings, Source, UndoSettings, WebSettings,
};

/// The file name under the config root.
pub const CONFIG_FILE: &str = "config.toml";

/// The effective settings: the built-in defaults, then `config.toml`, then whatever
/// environment variables and flags the program applies with
/// [`apply_override`](Self::apply_override).
///
/// A missing file is an empty one, so every value is its default. The fields are
/// public so a test can start from [`Settings::default`] and change what it needs; a
/// changed field keeps the source it had.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(default, deny_unknown_fields)]
#[non_exhaustive]
pub struct Settings {
    /// The file these settings were read from, whether or not it exists.
    #[serde(skip)]
    pub path: PathBuf,
    /// The tracing filter of the daemon, in `EnvFilter` syntax, such as `info` or
    /// `info,efr_=debug`.
    pub log: String,
    /// The screen backend of the hidden shells: `auto`, `vt100` or `ghostty`. Needs a
    /// restart.
    pub screen: ScreenChoice,
    /// The provider, the default model of a turn and what each request carries.
    pub model: ModelSettings,
    /// The OpenAI providers.
    pub openai: OpenAiSettings,
    /// The Anthropic provider.
    pub anthropic: AnthropicSettings,
    /// Your own names for the accounts of the providers.
    pub accounts: AccountsSettings,
    /// The permission mode, extra secrets and the user's rules.
    pub permissions: PermissionSettings,
    /// How hidden shells start and when idle ones stop.
    pub shell: ShellSettings,
    /// Queues, approvals, streaming and terminals.
    pub conversation: ConversationSettings,
    /// What a prompt tells the model about your terminal: its recent commands.
    pub context: ContextSettings,
    /// The files that go with a prompt: their limits and the paste of an image.
    pub attachments: AttachmentsSettings,
    /// When efrd compacts a conversation's context on its own.
    pub compaction: CompactionSettings,
    /// The kernel sandbox of the `auto` mode.
    pub sandbox: SandboxSettings,
    /// What network a contained call of the `auto` mode sees.
    pub network: NetworkSettings,
    /// The filtered message bus of the `auto` mode.
    pub dbus: DbusSettings,
    /// The reviewer model that decides each action that leaves the `auto` sandbox.
    pub classifier: ClassifierSettings,
    /// `efr undo`, which takes back the changes of a turn from efr's snapshots.
    pub undo: UndoSettings,
    /// efr's own snapshots, which show what a call and a turn changed in files.
    pub snapshot: SnapshotSettings,
    /// How long efrd keeps the recordings of the hidden shells' terminals.
    pub recording: RecordingSettings,
    /// When efr counts you away from a conversation, and how long a question waits
    /// then.
    pub presence: PresenceSettings,
    /// When efr sends a desktop notice through your terminal.
    pub notify: NotifySettings,
    /// Background jobs: whether the model can start them, their limits, and how often
    /// their notices may start a turn.
    pub jobs: JobsSettings,
    /// When the model can search the web.
    pub web: WebSettings,
    /// The listener for the efr phone app on this machine's Tailscale address.
    pub remote: RemoteSettings,
    /// What `,resume` and `efr resume` show: a search picker in fzf or the numbered
    /// list.
    pub resume: ResumeSettings,
    /// How `efr` groups the changed files of a turn.
    pub diff: DiffSettings,
    /// How `efr` shows replies.
    pub render: RenderSettings,
    #[serde(skip)]
    sources: Vec<(String, Source)>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            path: PathBuf::from(CONFIG_FILE),
            log: DEFAULT_LOG.to_owned(),
            screen: ScreenChoice::Auto,
            model: ModelSettings::default(),
            openai: OpenAiSettings::default(),
            anthropic: AnthropicSettings::default(),
            accounts: AccountsSettings::default(),
            permissions: PermissionSettings::default(),
            shell: ShellSettings::default(),
            conversation: ConversationSettings::default(),
            context: ContextSettings::default(),
            attachments: AttachmentsSettings::default(),
            compaction: CompactionSettings::default(),
            sandbox: SandboxSettings::default(),
            network: NetworkSettings::default(),
            dbus: DbusSettings::default(),
            classifier: ClassifierSettings::default(),
            undo: UndoSettings::default(),
            snapshot: SnapshotSettings::default(),
            recording: RecordingSettings::default(),
            presence: PresenceSettings::default(),
            notify: NotifySettings::default(),
            jobs: JobsSettings::default(),
            web: WebSettings::default(),
            remote: RemoteSettings::default(),
            resume: ResumeSettings::default(),
            diff: DiffSettings::default(),
            render: RenderSettings::default(),
            sources: Vec::new(),
        }
    }
}

impl Settings {
    /// Reads `config.toml` from the config root `config_dir`; a missing file, or a link
    /// to nothing, is an empty one. This blocks: async code calls it in
    /// `spawn_blocking`, or reads the file itself and calls [`parse`](Self::parse).
    pub fn load(config_dir: &Path) -> Result<Settings, ConfigError> {
        let path = config_dir.join(CONFIG_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(source) if source.kind() == io::ErrorKind::NotFound => None,
            Err(source) => return Err(ConfigError::Read { path, source }),
        };
        Settings::parse(&path, text.as_deref())
    }

    /// The settings of the file at `path` with contents `text`, `None` when it does not
    /// exist. Every key is checked: unknown keys, types, sets, ranges, rules, and the
    /// shape of each `dbus.allow` and `sandbox.allow` entry.
    pub fn parse(path: &Path, text: Option<&str>) -> Result<Settings, ConfigError> {
        let Some(text) = text else {
            return Ok(Settings { path: path.to_path_buf(), ..Settings::default() });
        };
        let mut settings: Settings = toml::from_str(text).map_err(|source| {
            let start = source.span().map(|span| span.start);
            let document = Document::parse(text.to_owned()).ok();
            let key = start.zip(document.as_ref()).and_then(|(start, doc)| key_at(doc, start));
            if let Some((entries, index, source)) =
                key.as_deref().and_then(|key| bad_entry(text, key))
            {
                return ConfigError::Parse {
                    path: path.to_path_buf(),
                    location: document
                        .as_ref()
                        .and_then(|document| span_of_entry(document, entries, index))
                        .map(|span| location(text, span.start)),
                    key: Some(format!("{entries}[{index}]")),
                    source: Box::new(source),
                };
            }
            ConfigError::Parse {
                path: path.to_path_buf(),
                location: start.map(|start| location(text, start)),
                key,
                source: Box::new(source),
            }
        })?;
        // The text parsed as TOML above, so it parses here too; without the document
        // only the places of later errors are lost.
        let document = Document::parse(text.to_owned()).ok();
        settings.path = path.to_path_buf();
        settings.permissions.rules = rules(path, text, document.as_ref())?;
        if let Some(document) = &document {
            settings.sources = file_keys(document);
            settings.diff.groups.order_as(&group_names(document));
        }
        validate::check(&settings).map_err(|Invalid { key, value, expected }| {
            let location = document
                .as_ref()
                .and_then(|document| span_of(document, key))
                .map(|span| location(text, span.start));
            ConfigError::Invalid { path: path.to_path_buf(), key, value, expected, location }
        })?;
        validate::entries(&settings).map_err(|BadEntry { key, index, source }| {
            let location = document
                .as_ref()
                .and_then(|document| span_of_entry(document, key, index))
                .map(|span| location(text, span.start));
            ConfigError::InvalidEntry { path: path.to_path_buf(), key, index, location, source }
        })?;
        Ok(settings)
    }

    /// Where `key` (a dotted key, as [`keys`](crate::keys) lists it) came from.
    pub fn source(&self, key: &str) -> Source {
        self.sources
            .iter()
            .find(|(known, _)| known == key)
            .map(|(_, source)| source.clone())
            .unwrap_or_default()
    }

    /// Records that `key` came from `source`, for a program that sets a field itself.
    pub fn set_source(&mut self, key: &str, source: Source) {
        self.sources.retain(|(known, _)| known != key);
        // A key without an entry is a default, so equal settings compare equal.
        if source != Source::Default {
            self.sources.push((key.to_owned(), source));
        }
    }

    /// Takes from `from` what a parse of the TOML form of the settings does not give
    /// back: the path, the source of every key, the permission rules and the diff groups.
    pub(crate) fn keep_unserialized(&mut self, from: &Settings) {
        self.path.clone_from(&from.path);
        self.sources.clone_from(&from.sources);
        self.permissions.rules.clone_from(&from.permissions.rules);
        // NOTE: TOML keeps no order in a table, so the groups keep the order of the file.
        self.diff.groups.clone_from(&from.diff.groups);
    }

    /// Sets `key` to `text`, the value of an environment variable or a flag, as the file
    /// would: a string as it is, a number, `true` or `false`, a list as a TOML array or
    /// as words separated by commas. The value is checked like one from the file.
    pub fn apply_override(
        &mut self,
        key: &str,
        text: &str,
        from: Source,
    ) -> Result<(), ConfigError> {
        let refuse = |expected: String| ConfigError::InvalidOverride {
            key: key.to_owned(),
            value: text.to_owned(),
            from: from.clone(),
            expected,
        };
        let kind = keys::kind(key).ok_or_else(|| ConfigError::unknown_key(key))?;
        let value = value_from_text(&kind, text).ok_or_else(|| refuse(kind.to_string()))?;
        let mut document = to_document(self)?;
        let mut item = document.as_item_mut();
        for part in key.split('.') {
            item = &mut item[part];
        }
        *item = Item::Value(value);
        let mut next: Settings = toml::from_str(&document.to_string())
            .map_err(|source| refuse(source.message().to_owned()))?;
        next.keep_unserialized(self);
        validate::check(&next).map_err(|invalid| refuse(invalid.expected.to_owned()))?;
        *self = next;
        self.set_source(key, from);
        Ok(())
    }

    /// The name of the default model when the effective model list `known` does not
    /// hold it. The daemon warns at load; a prompt that names an unknown model fails.
    pub fn unknown_model<'a>(&'a self, known: &[&str]) -> Option<&'a str> {
        self.model.name.as_deref().filter(|name| !known.contains(name))
    }
}

/// The TOML document of `value`.
pub(crate) fn to_document<T: Serialize + ?Sized>(value: &T) -> Result<DocumentMut, ConfigError> {
    toml_edit::ser::to_document(value).map_err(|source| ConfigError::Encode { source })
}

/// A value of kind `kind` from `text`, or `None` when `text` is not one.
pub(crate) fn value_from_text(kind: &Kind, text: &str) -> Option<toml_edit::Value> {
    match kind {
        Kind::String => Some(text.into()),
        Kind::Choice(names) => names.iter().any(|name| name == text).then(|| text.into()),
        Kind::Integer => text.trim().parse::<i64>().ok().map(Into::into),
        Kind::Boolean => text.trim().parse::<bool>().ok().map(Into::into),
        Kind::List => {
            let trimmed = text.trim();
            if trimmed.starts_with('[') {
                let value = trimmed.parse::<toml_edit::Value>().ok()?;
                let all_strings =
                    value.as_array().is_some_and(|array| array.iter().all(|item| item.is_str()));
                return all_strings.then_some(value);
            }
            let words = trimmed.split(',').map(str::trim).filter(|word| !word.is_empty());
            Some(toml_edit::Value::Array(words.collect()))
        }
        Kind::Rules | Kind::Groups | Kind::Names => None,
    }
}

/// The rules of `permissions.rules`, read one by one so an error names the rule's
/// place.
fn rules(
    path: &Path,
    text: &str,
    document: Option<&Document<String>>,
) -> Result<Policy, ConfigError> {
    #[derive(Default, Deserialize)]
    struct RulesOnly {
        #[serde(default)]
        permissions: RulesTable,
    }
    #[derive(Default, Deserialize)]
    struct RulesTable {
        #[serde(default)]
        rules: Vec<toml::Value>,
    }
    let at = |index: usize| -> Option<Location> {
        document
            .and_then(|document| span_of_rule(document, index))
            .map(|span| location(text, span.start))
    };
    let only: RulesOnly = toml::from_str(text).map_err(|source| ConfigError::Parse {
        path: path.to_path_buf(),
        location: None,
        key: Some("permissions.rules".to_owned()),
        source: Box::new(source),
    })?;
    let mut policy = Policy::empty();
    for (index, value) in only.permissions.rules.into_iter().enumerate() {
        let rule: Rule = value.try_into().map_err(|source| ConfigError::ParseRule {
            path: path.to_path_buf(),
            index,
            location: at(index),
            source: Box::new(source),
        })?;
        // NOTE: each rule is pushed onto a policy of the ones before it, so the index in
        // the error is the rule's place in the file.
        policy.push(rule).map_err(|source| ConfigError::InvalidRule {
            path: path.to_path_buf(),
            index,
            location: at(index),
            source,
        })?;
    }
    Ok(policy)
}

/// The arrays of tagged entries, whose type errors the parser cannot place: serde reads
/// a whole entry before it picks the kind, so its error has the span of the array or of
/// the first entry.
const TAGGED_ENTRIES: &[&str] = &["sandbox.allow"];

/// The first entry of a [`TAGGED_ENTRIES`] array that fails when it is read alone, when
/// the parser's error names that array (`key`, such as `sandbox.allow[0]`): the array's
/// key, the entry's index and its error. `None` when every entry reads alone, so the
/// parser's own error stays.
fn bad_entry(text: &str, key: &str) -> Option<(&'static str, usize, toml::de::Error)> {
    let entries = TAGGED_ENTRIES.iter().copied().find(|entries| {
        key.strip_prefix(entries).is_some_and(|rest| rest.is_empty() || rest.starts_with('['))
    })?;
    let (parent, name) = entries.split_once('.')?;
    let table = text.parse::<toml::Table>().ok()?;
    let array = table.get(parent)?.get(name)?.as_array()?;
    array.iter().enumerate().find_map(|(index, entry)| {
        let error = match entries {
            "sandbox.allow" => entry.clone().try_into::<AllowRule>().err(),
            _ => None,
        };
        error.map(|source| (entries, index, source))
    })
}

/// The names of `[diff.groups]` in the order that `document` writes them.
fn group_names(document: &Document<String>) -> Vec<String> {
    document
        .as_table()
        .get("diff")
        .and_then(|diff| diff.get("groups"))
        .and_then(Item::as_table_like)
        .map(|groups| groups.iter().map(|(name, _)| name.to_owned()).collect())
        .unwrap_or_default()
}

/// Every dotted key that `document` sets, each with [`Source::File`].
fn file_keys(document: &Document<String>) -> Vec<(String, Source)> {
    let mut found = Vec::new();
    for (name, item) in document.as_table().iter() {
        add_file_keys(name.to_owned(), item, &mut found);
    }
    found
}

/// Adds `key` when it holds a value, or the keys below it when it is a table of keys
/// (`[shell]`, `[render.colors]`). A key whose value is itself a table, such as the
/// rules, counts as one key.
fn add_file_keys(key: String, item: &Item, found: &mut Vec<(String, Source)>) {
    let table_of_keys = keys::is_table(&key);
    match item {
        Item::Table(table) if table_of_keys => {
            for (name, inner) in table.iter() {
                add_file_keys(format!("{key}.{name}"), inner, found);
            }
        }
        Item::Value(toml_edit::Value::InlineTable(table)) if table_of_keys => {
            for (name, inner) in table.iter() {
                add_file_keys(format!("{key}.{name}"), &Item::Value(inner.clone()), found);
            }
        }
        _ => found.push((key, Source::File)),
    }
}

#[cfg(test)]
mod tests;
