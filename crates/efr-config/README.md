# efr-config

## Purpose

`config.toml` in the config root, for `efrd` and `efr` alike: one schema, so a key the
client reads never breaks the daemon and the reverse. The file is optional; a missing
file is an empty one, and every value is its default. It holds no secrets, so it can
live in a dotfiles repository behind a symbolic link.

Modules:

- `tables`: one struct per table (`ModelSettings`, `OpenAiSettings`,
  `AnthropicSettings` in `tables/anthropic`,
  `PermissionSettings`, `ShellSettings`, `ConversationSettings`, `CompactionSettings`,
  `SandboxSettings`, `DbusSettings`, `ClassifierSettings`, `UndoSettings`, `SnapshotSettings`, `PresenceSettings`,
  `JobsSettings`, `RemoteSettings`, `ResumeSettings`, `RenderSettings`, `NotifySettings`) with `deny_unknown_fields` and the defaults in its `Default`, plus
  `AutoOnOff` (`auto`, `on`, `off`: the one type of `render.progress` and
  `notify.terminal`, so the rule of `auto` stands once; it took the place of
  `Progress`, with the same wire names), `ScreenChoice`, `SudoCache`, `CacheTtlChoice`, `ResumePicker`, `WriteProjects`, `ModelEntry` and the default constants
  (`DEFAULT_SYSTEM_PROMPT`, `DEFAULT_CACHES` and the rest). An entry of
  `openai.models` and `anthropic.models` (`ModelEntry`) is a model id or a table `{ id, context_window,
  max_output_tokens }` (`ModelLimits`); the key is still a list of strings for
  `efr config set` and an override, and only an editor writes the tables. The doc comment of a field
  is its description in the JSON schema. A new key is one field here, its check in
  `validate` when it needs one, and its line in the example. efrd builds the
  provider of `anthropic-api` from the keys of `[anthropic]`.
- `tables/render`: `[render]` (`RenderSettings`): `theme` (`auto`, `AUTO_THEME`,
  takes `theme_dark` or `theme_light` by the terminal's background), `theme_dark`
  (default `catppuccin-mocha`), `theme_light` (default `catppuccin-latte`), `palette`
  (the path of a theme file), `motion` (the spinner and the band over the state of the status row),
  `turn_summary` (the line at the end of each turn), `diff_lines` and
  `diff_lines_long` (no effect since 0.0.16: efr reads them, and a fixed rule cuts a
  diff), `progress` (`AutoOnOff`: `auto`,
  `on` or `off`, for the progress bar of the terminal's tab), `turn_input` (the input
  row of a running turn: Enter steers, Tab queues, Esc interrupts), `bell` (one BEL
  when a question appears, default `false`), `calls` (`CallsView`: `folded`, the
  default, puts the calls that changed nothing into one row, and Ctrl+O prints the
  newest of these rows in full; `full` folds nothing and shows each call in full; it is
  not the permission mode `full`) and `[render.colors]` (`RenderColors`, with `DiffColors` for the
  `diff.*` roles), one key per colour role of `efr` (`COLOR_ROLES`). The three
  background roles have keys that end in `_bg`, because a TOML key cannot be a value
  and a table: `code.bg` is `code_bg`, `diff.add.bg` is `diff.add_bg` and
  `diff.remove.bg` is `diff.remove_bg`; they take only `"#rrggbb"`. A role colour
  (`ColorValue`) is `"#rrggbb"`, an ANSI slot from 0 to 15 (a number or one or two
  digits in a string), or a lowercase name of the 16 colours, also as
  `bright-<name>`; `ColorValue::color` reads it as a `RoleColor`.
  `RenderColors::over` lays one layer over another, and `RenderColors::colors` lists
  the roles that are set.
- `tables/diff`: `[diff]` (`DiffSettings`): `groups` (`DiffGroups`), the groups of
  your own for the changed files of a turn, `name = ["glob", ...]`. Only `efr` reads
  it (`Kind::Groups`, so only an editor writes it). TOML keeps no order in a table,
  so the load takes the order of the names from the document, and an override or a
  reload keeps it. `DiffGroups::group_of` names the first group with a glob that
  matches a path. `tables/diff/glob` holds the small glob matcher (`*`, `?`, `**`; a
  glob without `/` matches a file name, a glob that ends in `/` a directory) and the
  load checks of a name and a glob. The built-in groups (generated, tests, docs,
  code) are in `efr-cli`.
- `tables/accounts`: `[accounts]` (`AccountsSettings`): `labels`, a name of the user's
  own for each account, keyed by its provider id (`"anthropic-api.work" = "Work"`).
  The load refuses a key that is no provider id and a label that is empty, only white
  space, longer than 40 characters or holds a control character. It is `Kind::Names`
  (a table of names, each with a string), so only an editor writes it. efrd reads it
  live: the labels go into `models.list` and `admin.status`, and each account that
  the table names is listed, also while it has no login.
- `theme_file`: `ThemeFile`, the theme file that `render.palette` names: a `[colors]`
  table with the keys of `[render.colors]`, an optional `code_theme`, the path of a
  `.tmTheme` file (absolute, `~/...`, or relative to the theme file), and an optional
  `code_theme_ansi`, a `.tmTheme` file in bat's ANSI encoding that `efr` uses in 16
  colours in place of `code_theme`. `ThemeFile::load`
  reads and checks it like the config file, with its own errors (`ThemeRead`,
  `ThemeParse`, `ThemeInvalid`) that name the key and the place.
- `tables/compaction`: `[compaction]` (`CompactionSettings`): `auto` (default
  `true`) and `auto_at` (the trigger in percent of the model's window, 1 to 99,
  `DEFAULT_AUTO_AT` 76). The daemon hands them to the conversations as
  `efr_conversation::CompactionConfig`; the rules are in the README of
  `efr-conversation`, section "Context".
- `tables/sandbox`: `[sandbox]`, the keys of the `auto` sandbox (phase 1): the write
  roots, caches, masks, floors, environment and export lists, synced folders and the
  surface report. The daemon turns them into an `efr_sandbox::SandboxSpec` per call;
  this crate only reads and checks them. `ask_destructive` (`AskDestructive`:
  `always` or `unless_undoable`, the default) says whether a line that deletes or
  overwrites files in `auto` asks first when efr's snapshot holds its files (phase B).
  `keep_downloads` (phase D2) keeps the private layer of the caches of
  `DOWNLOAD_CACHES` for the conversation in the `tmp` cache mode; it is not a loosening
  key, because it keeps the same private layer that the `overlay` mode keeps and opens
  nothing of the host. `allow` (phase E) holds the always-allow rules,
  `[[sandbox.allow]]`, each an `efr_permissions::AllowRule` (`host`, `write` or
  `socket`; this crate re-exports the type for `efr-cli`). It is `Kind::Rules`, so only
  an editor and the entry operations of the writer change it. The load checks the shape
  of each rule; efrd checks the floors.
- `tables/dbus`: `[dbus]` (`DbusSettings`, phase E): `proxy` (default `false` while
  phase E is built), whether the read forms of `systemctl`, `loginctl`, `hostnamectl`,
  `timedatectl` and `localectl` run through efr's filtered bus, and `allow`
  (`[[dbus.allow]]`, each an `efr_permissions::BusRule` with `bus`, `name` and `call`;
  `Kind::Rules`), more bus methods on top of the built-in read methods. The load refuses
  an entry that `efr_permissions::check_rules` refuses. Both keys are live.
- `tables/network`: `[network]` (`NetworkSettings`): `netview` (default `true`, a
  live key), whether `ss`, the read forms of `ip`, `nstat` and reads of `/proc/net`
  run in the sandbox with the host's network view and no network socket (phase D1).
  Turning it on loosens permissions. The keys of efr's proxy (phase D2): `mode`
  (`efr_protocol::NetworkMode`: `none`, the default during the build of phase D2, or
  `proxy`), `allow` (default: the six presets of `efr_permissions::Preset`), `deny`,
  `hosts` (`[[network.hosts]]`, each a `NetworkHost` with `host`, `port`, `http` and
  `private`; `Kind::Rules`, so only an editor writes them) and `max_upload_bytes`
  (65536 to 1073741824, default 4194304). `NetworkSettings::host_list` compiles them
  with the pacman mirror hosts that efrd reads into one
  `efr_permissions::HostList`. Every key is live. Nothing reads them before efrd's
  proxy exists.
- `tables/undo`: `[undo]` (`UndoSettings`): `enabled` (default `true`), which
  switches `efr undo` alone (phase B). The snapshots that undo restores from are in
  `[snapshot]`.
- `tables/classifier`: `[classifier]` (`ClassifierSettings`), the reviewer model of
  phase A, which decides most exits of the `auto` sandbox before the user: `enabled`,
  `model` (unset: the small model of the turn's provider), `fallback_to_turn_model`,
  `effort` (one lowercase word, `DEFAULT_CLASSIFIER_EFFORT` `low`) and `timeout_secs`
  (1 to 300, per step of the chain). Only a turn of the daemon reads them.
- `tables/context`: `[context]` (`ContextSettings`): `recent_commands` (0 to 10,
  default 8; 0 shows none), how many of the terminal's recent commands from the zsh
  plugin the preamble of a prompt shows. A live key.
- `tables/presence`: `[presence]` (`PresenceSettings`): `away_after_minutes` (1 to
  1440; no input for so long counts a person away from a conversation),
  `away_wait_secs` (1 to 86400; how long a question waits then) and `push` (default
  `true`: efrd sends a push to a paired phone that has push on, through the Expo push
  service, ADR 0028).
- `tables/notify`: `[notify]` (`NotifySettings`, v0.0.12): `terminal` (`AutoOnOff`,
  default `auto`: the desktop notice of the terminal, OSC 777; `auto` sends it only in
  Ghostty and never through tmux, GNU screen or zellij) and `after_secs` (0 to 86400,
  default 30: the shortest turn whose end sends a notice; 0 is each turn). `terminal` is
  live: efrd writes it into `prompt.tsv` for the zsh plugin, and `efr` reads both keys
  at each run. The plugin and `efr` are the gates; efrd itself sends no desktop notice.
  `after_secs` is live for efrd too: it is also the shortest turn of the phone whose
  end sends a push.
- `tables/attachments`: `[attachments]` (`AttachmentsSettings`, v0.0.13, ADR 0026):
  `enabled` (default `true`), `max_file_mib` (1 to 50, default 20), `max_per_message`
  (1 to 20, default 10), `max_edge_px` (256 to 2576, default 2000) and `paste`
  (`AutoOnOff`, default `auto`: the paste of an image into a `,` line in Ghostty 1.4.0
  or later, never through a multiplexer; efrd writes it into `prompt.tsv`, and `off`
  when `enabled` is false). `[render] images` (`AutoOnOff`) is the key of the small
  pictures of attached images.
- `[conversation]` also has `ask_user` (default `true`, v0.0.12): `false` takes the
  tool `ask_user` away from the model, from its next turn.
- `tables/web`: `[web]` (`WebSettings`): `search` (`WebSearch`: `mode`, the default,
  follows the permission mode of the turn; `off`, `cached` or `live`) and
  `max_searches` (1 to 100, default 20), the web search that the provider runs inside
  the model call. Both apply from the next turn. The name `mode` is not `auto`,
  because `auto` is a permission mode. The daemon turns it into the conversation's
  `WebConfig`, and `efr-conversation`'s `web.rs` decides the tool of each turn.
- `tables/jobs`: `[jobs]` (`JobsSettings`), the background jobs of phase C:
  `enabled`, `default_minutes` (1 to `max_minutes`, default 60), `max_minutes` (1 to
  1440, default 480), `max_running` (1 to 64, default 4, per conversation),
  `max_running_daemon` (1 to 256, default 16), `max_wakes_per_hour` (0 to 60, default
  6, per conversation; 0: a notice never starts a turn), `max_wakes_per_hour_daemon` (0
  to 120, default 12), `max_wakes_per_watch` (0 to 10, default 10 from v0.0.12: the
  notices, or batches, of one watch; a watch that names no `max_wakes` gives 3), `nice` (0 to 19,
  default 19) and `forward_ports` (default `true`: each loopback port that a contained
  job listens on is forwarded to the same port of 127.0.0.1; `false` at a reload also
  stops the forwards of the jobs that run). Each key applies from the next job or
  notice.
- `tables/remote`: `[remote]` (`RemoteSettings`): `enabled` (default `false`: efrd
  opens no port), `port` (1024 to 65535, `DEFAULT_REMOTE_PORT` 7419, below the
  ephemeral range of Linux) and `tailscaled_socket` (an absolute path,
  `DEFAULT_TAILSCALED_SOCKET` `/var/run/tailscale/tailscaled.sock`), the listener for
  the efr phone app on this machine's Tailscale IPv4 address and the LocalAPI socket
  that efrd asks who each peer is (`efr_http::LocalApi`). All three are restart keys.
  This crate only reads and checks them; efrd binds and admits.
- `tables/resume`: `[resume]` (`ResumeSettings`, from v0.0.4): `picker`
  (`ResumePicker`: `auto`, the default, or `list`). `auto` lets `,resume` and
  `efr resume` open a live search picker in fzf when fzf is on the `PATH`; `list`
  always shows the numbered list. Only `efr` reads it (`Applies::Client`), at its next
  run.
- `tables/snapshot`: `[snapshot]` (`SnapshotSettings`), efr's own snapshots of the
  files that the agent can change (the auto spec, section 10): `enabled`,
  `max_file_mib` (files above it are left out), `ignored` (`IgnoredFiles`:
  `none` or `small`), `max_files` (a root with more files is not snapshotted),
  `keep_turns` and `max_age_days` (what the collector keeps), and from phase B
  `mirror_max_mib` (0 to 65536, default 512: the copy of a project's refs and objects),
  `home_max_files` (0 to 100000, default 2000) and `home_max_mib` (0 to 16384, default
  256), the limits of the copy of a directory outside the roots. The spec named some
  of them `undo.*`; they live here because the snapshots come before undo
  (`docs/adr/0008-snapshot-config-keys.md`).
- `tables/recording`: `[recording]` (`RecordingSettings`, from v0.0.5), what efrd's
  hourly collector keeps of the recordings of the hidden shells' terminals:
  `max_age_days` (0 to 3650, default 14; the recording of a shell that exited longer
  ago goes) and `max_gib` (0 to 10000, default 2; past it the oldest segments go
  first). 0 turns a limit off. The newest segment and the last 1 MiB of a shell that
  still runs always stay. Both keys apply from the next pass.
- `settings`: `Settings`, the whole file. `Settings::parse` reads the text with unknown
  keys refused, reads `[[permissions.rules]]` one by one so an error names
  `permissions.rules[N]`, records which keys the file set, and runs the checks.
  `Settings::apply_override` lays an environment variable or a flag over one key, read
  as the file would read it, and records its source. `Settings::load` reads the file
  from the config root.
- `validate`: what the types do not check: the provider names, the form of an effort
  (one lowercase word; the daemon checks it against the model), numeric ranges,
  absolute paths, `~/` secret and sandbox paths (never `~` or `/` as an extra write
  root), variable names and patterns, relative name patterns, http and https URLs,
  non-empty names, `permissions.mode = "full"` only with `permissions.allow_full =
  true`, and the host list of `[network]`: the error names the first entry
  of `allow`, `deny` or `hosts` that `HostList::compile` refuses (`*` alone, a suffix
  of one label, a name outside ASCII, an unknown preset, an IP address outside
  `[[network.hosts]]`, port 0). `validate::entries` checks each entry of
  `sandbox.allow` (`AllowRule::check_shape`) and `dbus.allow` (`check_rules`), and the
  error (`ConfigError::InvalidEntry`) names the entry's place, such as
  `sandbox.allow[1]`, and the reason. A type error in a `sandbox.allow` entry (an
  internally tagged enum, which serde reads whole before it picks the kind) has the
  parser's span of the array or of the first entry; the load then reads each entry
  alone and names the first one that fails, with its index and line
  (`ConfigError::Parse` with the key `sandbox.allow[2]`).
- `keys`: `keys()`, every dotted key in the order the tables declare them; `kind()`,
  what a key holds, and `description()`, its doc comment, both from the JSON schema;
  `json_schema()`; `RESTART_KEYS`, the keys a change applies to only after a restart;
  `Applies`, when a change of a key takes effect (live, restart, or in `efr` only: the
  keys of `[render]`, `[diff]` and `[resume]`).
- `reload`: `Settings::reloaded`, the file read again laid over the running settings:
  a restart key that changed keeps its running value and is listed in
  `Reloaded::restart_needed`, and a key an environment variable or a flag set keeps
  that value, because the override still wins over the file.
- `model_company`: `ModelCompany`, the company of a model id by its form (`claude-` is
  Anthropic; `gpt-`, `chatgpt-`, `codex-` and `o1`, `o3`, `o4` are OpenAI; any other id
  has none) and of a provider, and `Settings::foreign_model`, a `[model] name` of
  another company than `[model] provider` (`ForeignModel`, with the cause as its text
  and `fix`). An id in the config's list of the provider's company is never foreign.
  efrd warns about it at start and at a reload and refuses a prompt that uses it;
  `efr config check` notes it.
- `file`: `FileState`, what is at the file's path (nothing, a file, or a symbolic link
  and its resolved target) and the directories a watcher must watch for it.
- `reference`: `reference()` and `schema_text()`, the text of `docs/config.md` (every
  key, its default, when it applies and its description) and of
  `docs/config.schema.json`. `cargo xtask config-docs` writes both; CI checks that they
  are current.
- `effective`: `Source` (default, file, `env VAR`, `flag --x`), `Entry`,
  `Settings::entries` and `Settings::effective`, the dump of `efrd --print-config`.
  The values come from serializing the typed settings, so a new key is listed without
  more code.
- `location`: byte offsets to lines and columns, and the dotted key at an offset, so an
  error says `line 3, column 1` and `shell.idle_minuets`. `ConfigError::file_error`
  turns an error into the wire `ConfigFileError`.
- `example`: `EXAMPLE`, `examples/config.toml`: every key with a comment and its default
  or an example value commented out.
- `writer`: `ConfigFile` and `Edit`, the format-preserving writer of `efr config set`
  and the settings tool. Comments and layout stay (`toml_edit`). The file is read and
  written through `efr_stdx::fs::LinkedFile`, which the project registry shares: a
  symbolic link is followed and the file behind it is written: a temporary file in the
  target's directory, flushed, renamed (`efr_stdx::fs::write_atomic`, so the new file
  has mode 0600); the link stays. A missing file is created from the example, with its
  directory; a link to nothing is refused. The file as read before the change is
  compared with the file right before the write, so a change made meanwhile is never
  lost: the write fails with `ConfigError::Changed` and the caller plans the change
  again. The new
  text is checked like a load before anything is written. `Edit::add_rule` appends a
  rule after the rules of the file (`[[permissions.rules]]` right below
  `[permissions]`, or the inline array the file already uses) and
  `Edit::remove_rule` removes one by its place; only the settings tool calls them, and
  `efr config set` never changes rules. Both use `Edit::add_table_entry` and
  `Edit::remove_table_entry`, which change any array of tables of the file
  (`permissions.rules`, `sandbox.allow`, `network.hosts`, `dbus.allow`) and keep the
  form that the file uses: tables, an inline array, an inline parent table or a dotted
  key. A parent table that the file lacks is added as an implicit table, so a file with
  no `[sandbox]` table gets no empty `[sandbox]` line above the first
  `[[sandbox.allow]]`; a later plain key of that table brings the header back.
  `add_table_entry` returns the new entry's index; `remove_table_entry` fails with
  `ConfigError::NoEntry` for an index that the file does not have. The settings tool
  never writes `sandbox.allow` or `dbus.allow`.

`permissions.mode` is the mode of a turn whose prompt names none;
`PermissionSettings::policy(mode)` is that mode's built-in policy followed by the
user's rules. The file reads it as the protocol's `Mode`, and the JSON schema gives its
values through `ConfigMode`, with a description of each mode for this file.
`permissions.allow_full` (default `false`, live) is the gate of full mode: a terminal,
a prompt or `permissions.mode` can choose `full` only when it is true. `validate`
refuses `permissions.mode = "full"` without it, with an error that says to set
`permissions.allow_full = true` or another `permissions.mode` (the user who turns the
gate off while full is the default reads it too), so efrd does not start with such a file and a reload
of it changes nothing. The check holds for an override too. The settings tool of efrd
never writes either key; the user sets them by hand or with `efr config set`. The gate
is a config value, not a lock: a program that can write the file can change it. `model.name` and `model.effort` are checked here for their form only: the
model list belongs to the provider, so the daemon checks them against it, with a
warning at start and an `invalid` error for a turn that uses them.
`render.theme`, `render.theme_dark` and `render.theme_light` are checked for a
non-empty name only: the theme list lives in
`efr-render`, which this crate may not depend on, so `efr` checks the name. For the
same reason the role names of `[render.colors]` are listed here and in `efr-render`;
`efr` turns a `RoleColor` into an `efr_render::Colour`. A role colour that is not a
colour is an error that names its key, such as `render.colors.accent`. The colours
apply in this order: `[render.colors]` over the theme file over the 16-colour
defaults of `efr-render`; the theme file's `code_theme` wins over `render.theme`, and
its `code_theme_ansi` wins over both in 16 colours. A background role set to a slot or
a name is an error: a background paints only in truecolor.

## Tier

Tier 2: below `efr-daemon` and `efr-cli`, which both depend on it.

## Allowed dependencies

`efr-permissions` (the rules), `efr-protocol` (the `Mode` and `CacheMode` wire types
and `ConfigFileError`) and `efr-stdx` (variables, atomic writes). `xtask/src/deps.rs` holds
the allowlist. `efr-tools` must never depend on this crate: it reaches
`efr-permissions`, and `efr-tools -> efr-permissions` is forbidden through any chain.

Third-party crates: `serde`, `toml` and `toml_edit` (reading and the writer),
`schemars` and `serde_json` (the JSON schema) and `thiserror`.

## Invariant

One schema serves both programs and denies unknown keys everywhere, so a typo is an
error and never silently does nothing. A value is valid in the file exactly when it is
valid as an override. The writer never writes a file that does not load, never writes
through a link to nothing, and never overwrites a change it did not read. Nothing here
blocks an async worker on its own: `load` and the writer block, and async callers run
them in `spawn_blocking`.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-config
```

The writer's tests run in temporary directories. Tests keep the example, the JSON
schema, the key list and the dump equal: the example names every key once with a
comment, marks exactly the restart keys, holds only defaults as shipped and is valid
with every line uncommented; the schema covers every key with a description; the dump
lists every key. The colour tests read every form of a role colour, refuse the rest
with the key, lay the layers in order, and read a hex theme file with a relative
`code_theme`. No network, no zsh, no Zig.
