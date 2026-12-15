# Architecture

This document is the map. It says which crate owns what, which way dependencies
point, how threads are laid out and what happens at startup and restart. The rules a
contributor follows inside a crate are in `CONVENTIONS.md`.

## Shape

eggfriedrice.code is a Cargo workspace of one crate per bounded context plus `xtask`.
Three binaries ship:

- `efrd`, the daemon, runs as a systemd user service (`systemd/efrd.service`). It owns
  the conversations, the model loop, the hidden shells, the screens and the database.
- `efr`, the CLI, is a thin relay to the daemon. The zsh plugin
  (`shell/zsh/efr.plugin.zsh`) calls it for every `,` line.
- `efr-sbx`, the sandbox launcher of the `auto` mode, is installed next to efrd in
  `~/.local/lib/efr` (`/usr/lib/efr` from the AUR packages) and is never on the `PATH`. The hidden shell runs a copy of it for
  each contained call, and efrd starts a copy for each background job
  (`efr-sbx run --job`), with no terminal, in a session of its own.

All clients speak one protocol, defined in `efr-protocol`, over a Unix socket at
`$XDG_RUNTIME_DIR/efr/daemon.sock`. With `[remote] enabled`, efrd also listens on the
machine's Tailscale IPv4 address for the phone app in `app/` (React Native and Expo,
outside the Cargo workspace). That listener is a WebSocket with the same frames, one
per text message. efrd checks each peer with tailscaled's whois before it reads a
byte, and the phone proves a paired device key before any other method runs
(ADR 0022).

## Crate map

Tiers are a reading aid; the enforced rule is the per-crate allowlist in
`xtask/src/deps.rs`. Kind `dev` means the crate is never a normal dependency of a
shipped binary.

| Crate | Kind | Tier | Owns | Allowed workspace dependencies |
|---|---|---|---|---|
| `efr-stdx` | lib | 0 | XDG paths, `Clock` and `Rng` traits, `process::command`, atomic and 0600 writes, files changed through a link, named threads, UUIDv7, the text helpers (`one_line`, format characters, the span, end and size texts, the marker of omitted bytes) and the one body rule of a desktop notice (`text::notice_body`), the one table of magic bytes (`media::sniff`), the one read of a zsh command line from its text (`shell_words`: the split into simple commands and words that the shell tool declares its paths from, and the facts of a second pass: the top-level commands and their programs, the here-document lines, the breaks at the operators, the last command with its stderr and its list, and the probe rule) | none |
| `efr-protocol` | lib | 0 | everything on the wire: frames, `Method`, params and results, `Event`, ids, `Scope`, `ShellContext`, framing, `PROTOCOL_VERSION`; no tokio, no IO | `efr-stdx` |
| `efr-store` | lib | 1 | the only SQLite owner: migrations, the single writer, readers, events, projections, receipts, outbox, recording index, turn messages, the search index (FTS5) with its reads, its search lanes and the indexer's read connection, the tombstones and steps of conversation deletes, the enrolled devices with the feed of their revokes, the push tokens of the devices, the attachments projection | `efr-protocol`, `efr-stdx` |
| `efr-credentials` | lib | 1 | `SecretStore` and the 0600 file store; optional keyring | `efr-stdx` |
| `efr-permissions` | lib | 1 | pure policy: path classes, the built-in policy of each permission mode (`manual`, `cautious`, `auto`, `full`), config protection, the exits of the `auto` sandbox from the needs that the model declares (never from the line), their checks and binds, the delete guard and the refusal of `sudo` with no need, the exits, policy rows and settle pass of full mode, the views of the host that `needs.view` gives with no exit, the rules of the bus filter (the built-in read methods, the checks of `[[dbus.allow]]` and the proxy's arguments), the always-allow rules with their floor checks and their match, and the Allow / Contain / Ask / Deny decision | `efr-protocol` |
| `efr-scope` | lib | 1 | cwd to `Scope`: git discovery, dotfiles layouts, the project registry and its changes that keep comments | `efr-protocol`, `efr-stdx` |
| `efr-holder` | lib | 1 | the `PtyHolder` trait and holder wire types; no IO, no unsafe | `efr-protocol`, `efr-stdx` |
| `efr-http` | lib | 1 | the reqwest client, SSE parser, WebSocket client, Unix-socket HTTP client, the newline-delimited JSON reader, the typed client of tailscaled's LocalAPI (status, whois, the IPN bus watch), the typed client of the Expo push service (`expo_push`), header redaction | `efr-stdx` |
| `efr-screen` | lib | 1 | the `Screen` trait, `ScreenActor` and `ScreenHandle`, the OSC 133 and OSC 7 scanner, the conformance suite; `vt100`: `Screen` over vt100, the Zig-free default | `efr-protocol`, `efr-stdx` |
| `efr-provider` | lib | 1 | the `Provider` and `TokenSource` traits, canonical messages, function and freeform tool definitions, the hosted tools that a provider runs inside the call (its web search) and the events of their steps; the attachment block with its label, the input kinds of a model, the budget of a request (`fit`) and the token count of attachments | `efr-protocol`, `efr-stdx` |
| `efr-test-support` | dev | 1 | `TestClock`, seeded `TestRng`, temp dirs, in-memory store, NDJSON reader, `ReplayProvider`, `Wait` | `efr-protocol`, `efr-store`, `efr-provider`, `efr-stdx` |
| `efr-render` | lib | 1 | markdown and render events to ANSI: committed and live zones, colour roles and the palette, syntax colours, OSC 8 links, widths by code point or grapheme cluster; no IO, the CLI passes `RenderOptions` | none |
| `efr-sandbox` | lib | 1 | the pure logic of the `auto` sandbox: `SandboxSpec`, `MountPlan` and the bwrap arguments, Landlock and seccomp as data, the environment and export filters, the records, the sandbox state, `result.json`, the surface guard, the worktree record, the probe's result types, the mount table parse and the `df` and `findmnt --df` renderer of the mount view, the rules of job port forwards (the parse of the TCP tables, the loopback listens, the ports that efr never forwards, the debounce, the peer check) and their 28-byte frames; file access only through `FsView`, no tokio, no unsafe | `efr-protocol` |
| `efr-media` | lib | 1 | the images and PDFs of attachments as pure functions of their bytes (ADR 0026): the size from the header, the decode check, the strip of EXIF, GPS, XMP and comment data, the downscale and the facts of a PDF; the `image` crate with PNG and JPEG only, and `miniz_oxide`; no IO, no tokio; only efrd links it | `efr-stdx` |
| `efr-screen-ghostty` | lib | 2 | `Screen` over libghostty-vt; the only crate that needs Zig | `efr-screen` |
| `efr-pty` | lib | 2 | `LocalPtyHolder`: openpty, `setsid` and `TIOCSCTTY` in `pre_exec`; the only unsafe code at milestone 1 | `efr-holder`, `efr-stdx` |
| `efr-shell` | lib | 2 | one hidden zsh per conversation, shell state from marks, `run_command`, the input waits of a command, the watch of a command left running in the shell after its call answered, and the adopted run: the hand-over of a running call and its old shell to a background job when the user moves it with Ctrl+B | `efr-holder`, `efr-screen`, `efr-protocol`, `efr-sandbox`, `efr-stdx` |
| `efr-sbx` | bin `efr-sbx` | 2 | the launcher of the `auto` sandbox: `run` (one call in bwrap with Landlock and seccomp, or the exit child as a subreaper; with `--job` a background job with a lifeline, low priority and a stop), `inner`, `probe`, `guard-check` (the surface guard of a running job), `statvfs` (efrd's helper that measures the mounts, which efrd can kill), `mounts` (the mount view's `df` and `findmnt --df` tables inside a call) `bridge` (the network proxy's bridge inside a call, from `127.0.0.1:3128` to the call's proxy socket, with its own Landlock domain and seccomp filter), `forward` (the forwarder of a contained job: it reads the job's TCP tables, reports each loopback listen to efrd over the job's forward socket and connects inside the job for each of efrd's connections, with its own Landlock domain and seccomp filter), `reach` (the reach helper of a contained call: it listens on the forwarded ports of its conversation's jobs in the call's own network namespace and sends each connection to efrd over the call's reach socket, with its own Landlock domain and seccomp filter) and `dbus-proxy` (runs `xdg-dbus-proxy` for one filtered bus of a call, with its own Landlock domain, seccomp filter and fd limit); checks what comes back and writes `result.json` last; no async runtime; its one `unsafe` module is `fds.rs` (ADR 0007) | `efr-sandbox`, `efr-protocol` |
| `efr-tools` | lib | 2 | the `Tool` trait, the registry, the shell, read_file (text, and the bytes of a PNG, JPEG, GIF or WebP image), write_file, apply_patch and edit tools, the freeform tool spec; knows nothing about permissions; `patch`: the patch engine of apply_patch and edit (the patch text to file operations, its Lark grammar, hunks matched with tolerant passes, every new content computed before anything is written, one exact replacement; no IO, no tokio) | `efr-shell`, `efr-scope`, `efr-protocol`, `efr-stdx` |
| `efr-providers` | lib | 2 | `openai`: the Responses API client over HTTP or a WebSocket for each conversation; the model catalog (the fetch from the backend, its cache file and the built-in table, which the API key backend cuts down to the ids that its key lists), which also says which models take freeform (`custom`) tools and prefer WebSockets; the check of an API key; takes tokens only through `TokenSource`; `anthropic`: the Messages API client with an API key (provider id `anthropic-api`): the request body with its prompt cache markers (a pure function), the stream mapping, the usage sums, the error and retry classifier, the model catalog from `GET /models` with its cache file and no built-in table, the key check; takes the key only through `TokenSource`; the two modules share no code | `efr-provider`, `efr-http`, `efr-protocol`, `efr-stdx` |
| `efr-oauth-openai` | lib | 2 | the subscription login: PKCE, loopback callback, refresh, `OpenAiTokenSource` | `efr-http`, `efr-credentials`, `efr-provider`, `efr-stdx` |
| `efr-snapshot` | lib | 2 | efr's own snapshot store: one bare git repository per project or `$SCRATCH` in the data root, hardened git through `efr_scope::Git::command`, the trees before and after each call that can write, the turn's `pre`, `last` and `post` refs and the paths that its calls touched, the mirror of a project's refs and objects from the git dirs that efrd trusts, the check that a snapshot covers each file below a target, the changes of a call or a turn, the diff of a turn, the plan of an undo or a redo (pure: it writes no file of a root), the home store of the files outside the roots, the collector | `efr-scope`, `efr-protocol`, `efr-stdx` |
| `efr-config` | lib | 2 | `config.toml` for `efrd` and `efr`: the schema of every key, defaults, validation, the effective view with sources, the JSON schema, the example file and the format-preserving writer; no async, no network | `efr-permissions`, `efr-protocol`, `efr-stdx` |
| `efr-proxy` | lib | 2 | the network proxy of the `auto` sandbox, as tokio tasks in efrd: one listener per contained call, the request head and ClientHello parsers, the allow and deny lists before any lookup, the call's host grants, the address guard, the SNI check, plain `GET` and `HEAD` for http hosts, the upload budget and the refusal records; the resolver, the connector and the host's addresses are seams | `efr-protocol`, `efr-stdx`, `efr-permissions` |
| `efr-conversation` | lib | 3 | one actor per conversation: queue, turn loop, the single permission check point, approvals, interrupt, steer, withdraw; the model's question (the tool `ask_user`, which it owns, and the one wait loop of every question, `turn/wait.rs`); in `auto` the launch of each shell call, exit questions and their records (in full mode too, with the judge `full`, the timed question of a guarded delete and the gate before each call), the review of an exit by the `ExitJudge` before the user with the allow rule and the naming rule, the denial pause, the away wait through `PresenceReader`, the cache delete questions, the quarantine question and the fallback to `cautious`; the undo of a turn between turns; the gate of web search (`web.rs`: which hosted tools a turn's requests carry, by the mode and `[web]`, because a hosted search never reaches the check point); the index redaction of search (`redact_for_index`, `REDACTION_VERSION`); the attachments of a turn (`attachments.rs`: the bytes of its request copy, the withheld set, the budget of a request and the recovery after a provider refused one) through its `Attachments` trait; drives tools through its own `Toolbox` trait; `efr-daemon` implements both traits | `efr-provider`, `efr-permissions`, `efr-scope`, `efr-store`, `efr-sandbox`, `efr-protocol`, `efr-stdx` |
| `efr-transport` | lib | 3 | the protocol edge: codec, Unix listener, the WebSocket entry of the phone (handshake, frames, pings; efrd owns its TCP listener and peer check), connection table, subscriptions, the `Dispatcher` trait; `client`: the client side of the protocol for `efr`, tests and the proxy | `efr-protocol`, `efr-stdx` |
| `efr-daemon` | bin `efrd` | 4 | the composition root; one file per protocol method; the settings tool, which needs `efr-config` and so cannot live in `efr-tools`; the `auto` sandbox service: the launcher's copy, the probe, the spec of each call, the plan lock, the facts of the declared needs (with the remotes of the turn's project for a host need), the counts of sends with no route of a call and a job, the turn-end report, the read-only scope of model-side socket peers, the gate of full mode (`full.rs`: whether efrd allows or refuses it, the count of running full work) and the config hold (`loosens.rs`, `reload.rs`), and the network proxy's socket for each call with its lifetime, its host list and the hosts that a token in a project file denies; the bus filter: an `xdg-dbus-proxy` for each filtered bus of a call or a job, with its self-test and the refusals of its log; the writer of always-allow rules, which checks a rule and appends it to `config.toml`; the judge of `auto` exits (the reviewer's request and its chain of models), the presence of each conversation, the table of background jobs (the launch, the output file, the time limit, the stops, the sweep of a job's session and the port forwards of a contained job on `127.0.0.1`), the home copies of the files that an approved exit, or an exit that full mode let through, writes outside the roots, the apply of an undo or a redo with the undo trash, and the deletes in the real tool caches; the search indexer (a background task with its text rules and its duty cycle) and the search methods with their time caps; the open pairings of new devices, in memory (`pairing.rs`), and the device methods; the attachments (`attachments.rs`: the uploads, the intake, the blob dir and its cache) and the dirs that efrd owns in `$SCRATCH` (`owned_dir.rs`); the pushes to the paired phones (`push.rs`); the heap trim (`heap_trim.rs`: one `malloc_trim` after the actors' idle trims), and its one `unsafe` module `malloc.rs` (ADR 0020); the recorder of model streams (`stream_record.rs`, `EFR_RECORD_STREAMS`) | every library crate above except the test crates |
| `efr-cli` | bin `efr` | 4 | `efr send`, `new`, `status`, `history`, `resume`, `conversation delete`, `diff`, `compact`, `context`, `jobs` (list, stop), `shell`, `settings`, `models`, `login` (openai, openai-api, anthropic), `logout`, `config` (show, check, edit, set, unset, schema, reload), `project` (list, add, rename, icon, remove, through the daemon), `paths`, `sandbox` (check, explain, allow), `undo`, `search`, `device` (add with its QR code, list, revoke), `push test`; the `@path` words of a prompt and their uploads; the read of a pasted image (`efr clip`); the fzf picker of `resume`, inline below the command line; renders replies through `efr-render` | `efr-transport`, `efr-config`, `efr-render`, `efr-protocol`, `efr-stdx` |
| `efr-test-daemon` | dev | T | `TestDaemon` and scenario replay; used only from `tests/` of `efr-daemon` and `efr-cli` | `efr-daemon`, `efr-test-support`, `efr-transport`, `efr-protocol`, `efr-stdx` |

None of these crates exists in the first commit; they land in the order of the
milestone 1 file map.

## The dependency rule

Dependencies point down. The only edges inside one tier are `efr-tools -> efr-shell`
and `efr-daemon -> (everything)`.

`cargo xtask deps` reads `cargo metadata` (all features) and fails when:

1. a member depends on a workspace crate that is not on its allowlist, or a member
   has no allowlist entry;
2. one of these edges exists, directly or through any chain of normal dependencies:
   `efr-tools -> efr-permissions`, `efr-providers -> efr-oauth-openai`,
   `efr-conversation -> efr-shell`, `efr-conversation -> efr-transport`,
   `efr-transport -> efr-store`, `efr-protocol -> tokio`,
   `efr-test-support -> efr-daemon`, `efr-sandbox -> tokio`, `efr-sbx -> tokio`,
   `efr-proxy -> efr-daemon`;
3. any member other than `efr-screen-ghostty` reaches `libghostty-vt`, any member
   other than `efr-store` reaches `rusqlite`, or any member other than `efr-media`
   reaches `image`, except through that owner;
4. `efr-test-daemon` is a dev-dependency of anything except `efr-daemon` and
   `efr-cli`, or anything has `efr-daemon` as a direct dev-dependency.

CI runs the same rules a second time with literal `cargo tree` commands, so the two
implementations check each other. A new edge is one line in `xtask/src/deps.rs` plus a
sentence in the crate's README.

What each forbidden edge protects:

- The permission check happens in exactly one place, `efr-conversation/src/turn.rs`,
  so tools cannot ask for or bypass it.
- The model providers never see a refresh token.
- The conversation reaches shells only through `ShellTool`.
- The engine does not know about transports, and the transport does not touch the
  database.
- The protocol crate stays free of a runtime, so any client can compile it.
- The sandbox logic and the launcher stay free of a runtime: the launcher is a small
  process that runs as a foreground job of the hidden shell, and every rule it applies
  is a pure function that tests run without a kernel.
- The proxy is a library that efrd composes. It gets the host list, the call's grants
  and its seams from efrd, and knows nothing of the daemon.
- The patch engine stays pure: it computes every new content from texts that the
  caller read, so a patch over several files is checked whole before the tool writes
  one of them. The engine is the module `efr_tools::patch`, so no crate edge can
  guard it; `cargo xtask tidy` does (`PURE_MODULES` in `xtask/src/tidy.rs`).
- Zig is a build requirement of one crate, SQLite has one owner, and so does the image
  library.

The test for splitting a module into a crate, or folding one back: it gets heavy
dependencies of its own, or a second binary needs it.

## The project's git dir and undo

- A snapshot never writes a project's git dir. git runs on a project's own git dir
  only through `ProjectGit` (`crates/efr-snapshot/src/project_git.rs`), with hooks,
  fsmonitor and automatic gc off, and only on the git dirs that efrd trusts: the work
  tree record of `crates/efr-daemon/src/sandbox/projects.rs` when it matches, else
  `<root>/.git` when it is a directory. The store pins both dirs by their `(dev, ino)`
  and never follows a `.git` file in a root. A repository with alternates, or with a
  `commondir` file where none belongs, gets no mirror and no undo of its refs.
- Only an applied undo writes a project's git dir, and only its refs (compare and swap)
  and the objects that the project lost, while efrd holds the plan lock of the root.
  It never writes the project's config, its hooks or its index.
- `efr-snapshot` plans an undo and writes no file in a root or in the home directory.
  efrd writes them (`crates/efr-daemon/src/tools/undo.rs`): through `DaemonFs`, never
  through a link, after it reads each path again and compares it with the plan. Each
  file that undo overwrites or removes goes to the undo trash
  (`$XDG_DATA_HOME/efr/undo-trash/<undo-id>/`) first.

## Threading model

- One tokio runtime per binary, started in its `main`: `efrd`'s is multi-thread with
  one worker per core and at most four (`efr-daemon/src/runtime.rs`), because its
  work is waiting and the screens and the store writer have threads of their own;
  `efr`'s is current-thread (`efr-cli/src/run.rs`). Library crates never create a
  runtime or call `block_on`.
- State belongs to actors: one actor per conversation, one `StoreWriter`, one
  `ShellSessions`, one `ScreenActor` per screen. Actors talk over bounded `mpsc`
  channels (default capacity 64) with `oneshot` replies; a handle type is the only
  public API of an actor.
- No lock is held across an `.await` (clippy denies it).
- Every `Screen` runs on its own named std thread. libghostty-vt types are
  `!Send + !Sync` and run callbacks synchronously on the calling thread, so a screen
  cannot live in a tokio task. `ScreenActor::spawn` starts the thread and builds the
  screen inside it from a `Send` factory. Commands go in over a bounded
  `std::sync::mpsc::sync_channel(64)`; replies to terminal queries (DA, DSR, DECRQM,
  OSC 10/11) and shell marks come out as `ScreenEvent`s on a tokio channel to the
  shell's async PTY writer. Only the daemon answers terminal queries. A screen can
  ask for idle steps (`Screen::idle_delay`, `Screen::idle`): the actor then waits for
  a command with a timeout and gives the step to the screen when none comes, so a
  ghostty screen compresses its old scrollback without a timer thread and without
  work on the feed path.
- vt100 screens run through the same actor, so the conformance suite tests the same
  code for both backends.
- Cost: N+1 screen threads for N open conversations, each with a 512 KiB stack. A
  single shared screen thread was rejected because one slow `vt_write` would stall
  every conversation. A command whose output moves the cursor also gets a capture
  screen (`replay-<conversation short id>`) that replays the output and is shut down
  as soon as it is read, so a finished run keeps no thread. While it runs, its live
  tail is read the same way on a screen of the shell's size (`tail-<conversation short
  id>`), at most once per `ShellConfig::tail_interval` (200 ms, fixed; the default of
  `conversation.update_interval_ms` is the same, but the key does not change it).
- Non-goals: no `Mutex<Terminal>`, no `spawn_blocking` with a `Terminal`, no `LocalSet`
  inside the main runtime, no `Screen` built outside its actor thread.
- Blocking work (SQLite reads, file hashing) runs in `spawn_blocking`. Time and
  randomness are injected through `Clock` and `Rng`.
- The daemon's settings live in a `watch` of `Arc<Settings>` (`efr-config`), and the
  permission engine in another. A reader takes the latest value when its unit of work
  starts and keeps it: a turn when it starts, a prompt when it arrives, a tool call for
  the engine. A running turn never changes its settings. One reload task
  (`efr-daemon/src/reload.rs`) sends new values: the file watcher (the daemon's own,
  on inotify through rustix), SIGHUP and `admin.config_reload` ask it, so reloads
  never interleave. A file with an error changes nothing, and the keys that need a
  restart keep their running values.
- Every fan-out has a bounded queue per consumer. Overflow closes that consumer with
  `Overflow { last_seq }`; it never slows the producer. Drafts of a running turn are the
  one lossy item: they have a small room of their own in that queue, and a full room
  never closes the consumer. The subscription holds the drafts that do not fit, merged
  per part, and sends them at the next free place.

## Startup and restart order

At milestone 1 there is one unit, `efrd.service` (`Type=notify`, `Restart=always`,
`RestartSec=5`, `OOMPolicy=continue`, `Delegate=yes`, and `ExecReload` sending SIGHUP,
which reloads the config). The hidden shells are children of the daemon, so they end
when the daemon stops. `efrd` starts in this order (the roots come from
`EFR_<ROOT>_DIR`, else `$EFR_HOME/<root>`, else XDG; the socket path is checked first):

1. Take the exclusive `flock` on `$XDG_DATA_HOME/efr/daemon.lock`; exit if another
   daemon holds it. The lock, not `daemon.json`, decides single instance. Then, when
   the unit's cgroup is delegated, move into `<unit>/daemon` before any process
   starts, so each background job can get a cgroup of its own below `<unit>/jobs`
   (ADR 0021).
2. Load the config with `efr-config` (defaults, then `config.toml`, then `EFR_*`
   variables, then flags).
3. Copy the database to `backups/efr.sqlite.<user_version>`, then run the forward-only
   migrations.
4. Reconcile: mark in-flight turns cancelled, expire pending approvals as not
   resumable, record queued prompts as not run (`turn_cancelled`) with a notice to
   their terminal to send them again, cancel process-bound outbox rows. Nothing
   continues automatically.
5. Start the store writer, providers, the tool registry and the shell sessions; copy
   the sandbox launcher to `$XDG_RUNTIME_DIR/efr/bin/efr-sbx` and run the sandbox
   probe, whose status decides whether `auto` turns run as `auto` or as `cautious`.
6. Open the Unix socket (0600) and write `daemon.json` for discovery.
7. Send `READY=1` to systemd.
8. With `[remote] enabled`, start the tailnet listener as a task. It reads the status
   of tailscaled, binds when Tailscale is usable, adds `tailnet_endpoint` to
   `daemon.json`, and binds again when the address or the tailnet changes. A
   tailscaled that is down only delays the listener; efrd serves the Unix socket
   without it.

Clients that connect during a restart get a refused connection and retry; writes carry
a `command_id`, so a retried write returns the stored receipt instead of running twice.

From milestone 5, a second unit, `efr-ptyd.service`, holds the PTY masters and the
shell processes. It starts before `efrd` and survives `efrd` restarts; on start,
`efrd` reattaches the surviving PTYs and replays recording tails into fresh screen
actors. `efr-ptyd` itself restarts through a handoff manifest (validated, restored,
committed, owned). The milestone 5 change removes `efr-daemon`'s `efr-pty` dependency
and adds `efr-daemon -> efr-pty` to the forbidden edges.

## Where to find things

- Wire types and the protocol version: `crates/efr-protocol/src/`.
- One file per protocol method in the daemon: `crates/efr-daemon/src/methods/`, with
  the exhaustive scope match in `methods.rs`.
- The permission check point: `crates/efr-conversation/src/turn.rs`. The permission
  modes, the built-in read-only commands, the `auto` sandbox and its exits, config
  protection and how a command line is read: `docs/permissions.md`. The kind of a
  refusal and the call that an interrupt stopped, on the wire (`RefusalKind`,
  `StoppedCall`), in `crates/efr-protocol/src/refusal.rs`; the row of the call that
  fits them to its width in `crates/efr-cli/src/follow/view/call.rs`.
- The settings tool, the model's only way to change `config.toml`, after an approval
  with the diff: `crates/efr-daemon/src/tools/settings_tool.rs`.
- What a call or a turn changed in files: the snapshot store in `crates/efr-snapshot/`,
  which roots a call snapshots in `crates/efr-daemon/src/tools/snapshot.rs`, and the
  diff of a turn in `crates/efr-daemon/src/methods/conversation_diff.rs`. The groups
  of the changed files (generated, tests, docs, code) in
  `crates/efr-cli/src/format/groups.rs`, the groups of `[diff.groups]` and their globs
  in `crates/efr-config/src/tables/diff.rs`.
- The reviewer of the `auto` exits (the classifier): the approver of each exit
  (`Approver`) in `crates/efr-permissions/src/exits.rs`, and the words that name an
  exit and the one check of them (`names_match`) in
  `crates/efr-permissions/src/exits/names.rs`; every user message of a conversation,
  which the record keeps, in `crates/efr-store/src/user_messages.rs`, and the newest
  turns of them that that check reads (`exit::naming_messages`); the seam
  `ExitJudge` in `crates/efr-conversation/src/judge.rs`; who decides an exit (`exit::route`) and the
  allow rule and the naming rule (`exit::effective`) in
  `crates/efr-conversation/src/exit.rs`; the review and the denial pause in
  `crates/efr-conversation/src/turn/review.rs`. efrd's judge, with the request, the
  chain of models and the check of the answer, is in `crates/efr-daemon/src/judge.rs`.
  What it keeps between exits is in `judge/memory.rs`, and its prompt is in
  `judge/prompt.md`. The small model of each company is `Vendor::classifier_model` in
  `crates/efr-daemon/src/catalog/list.rs`, from the `CLASSIFIER_MODEL` constant of each
  provider crate. `[classifier]` is in `crates/efr-config/src/tables/classifier.rs`. The
  eval of the corpus lines and of the auto prompt is in
  `crates/efr-daemon/tests/it/classifier_eval.rs`.
- Presence and the away wait: the seam `PresenceReader` in
  `crates/efr-conversation/src/presence.rs`; the one wait loop of every question (an
  approval, the quarantine question, the model's question) in
  `crates/efr-conversation/src/turn/wait.rs`; the state of each conversation in
  `crates/efr-daemon/src/presence.rs`; `presence.set` in
  `crates/efr-daemon/src/methods/presence_set.rs`; `efr away` in
  `crates/efr-cli/src/commands/away.rs`; `[presence]` in
  `crates/efr-config/src/tables/presence.rs`.
- Undo and the home store: the store's refs, the mirror (`mirror.rs`), git on the
  project's own git dir (`project_git.rs`), the check that a snapshot covers a target
  (`cover.rs`), the plan of an undo or a redo (`undo.rs`) and the home store
  (`home.rs`) in `crates/efr-snapshot/src/`. What a destructive line or a file tool
  asks to be covered (`CoverAsk`) in `crates/efr-permissions/src/request.rs`; which
  exits get a home copy (`ExitNeed::copies`, `ExitNeed::backup_before_write`) in
  `crates/efr-permissions/src/exits.rs`. efrd's answer to the asks before the decision
  in `crates/efr-daemon/src/tools/snapshot.rs` (`CallSnapshots::covers`) and
  `crates/efr-daemon/src/home.rs` (`coverage`), from the facts of a call
  (`DaemonToolbox::facts`) in `crates/efr-daemon/src/tools.rs`; the home copies before
  and after a call in `crates/efr-daemon/src/home.rs`, from the one hook before a call
  runs (`DaemonToolbox::invoke`); the end of a turn (`TurnUndoInfo`) in
  `crates/efr-daemon/src/tools/snapshot.rs`; the apply of an undo and the undo trash
  in `crates/efr-daemon/src/tools/undo.rs`, through `DaemonFs` in
  `crates/efr-daemon/src/sandbox/fs.rs`; `turn.undo` in
  `crates/efr-daemon/src/methods/turn_undo.rs`; the actor's undo and its refusals in
  `crates/efr-conversation/src/actor/undo.rs`; `home_file_changed` in
  `crates/efr-conversation/src/turn.rs`; `efr undo` in
  `crates/efr-cli/src/commands/undo.rs`; the lines at the end of a turn in
  `crates/efr-cli/src/format/changes.rs` and `crates/efr-cli/src/format/sandbox.rs`.
  The undo of a unit link, a crontab or a linger change from before 0.0.15 (ADR 0029
  ends the named route; the undo side stays for one release): the links in
  `crates/efr-daemon/src/sandbox/units.rs`; the copies of the crontab and the linger
  setting in `crates/efr-daemon/src/home/state.rs`; the `crontab` and `loginctl` that
  efrd runs itself in `crates/efr-daemon/src/trusted_programs.rs`.
  The collector of the phase A backups, which efrd no longer writes, is in
  `crates/efr-daemon/src/backups.rs`. The tests from the prompt to the files are in
  `crates/efr-daemon/tests/it/undo.rs` and `crates/efr-daemon/tests/it/sandbox/undo.rs`.
- Deletes that reach the real tool caches: the walk of the whiteouts in an upper layer
  (`CacheDeletes`) and the read path of a layer (`LayerView`) in
  `crates/efr-sandbox/src/layers/deletes.rs`; the launcher's reads of the uppers that
  the layer helper passed in `crates/efr-sbx/src/deletes.rs`; the engine's decision
  (`Engine::decide_cache_delete`) in `crates/efr-permissions/src/engine.rs`; the
  question in `crates/efr-conversation/src/turn/cache.rs`; efrd's check and delete in
  `crates/efr-daemon/src/tools/cache_deletes.rs`, through `DaemonFs::remove_beneath` in
  `crates/efr-daemon/src/sandbox/fs.rs`.
- Background jobs (ADR 0010): the wire types in `crates/efr-protocol/src/jobs.rs`,
  and the facts and the words of a job row (`JobFacts`, `JobWords`) in
  `crates/efr-protocol/src/jobs/facts.rs`; `[jobs]` in
  `crates/efr-config/src/tables/jobs.rs`; the `jobs` projection, the notices that no
  turn took and the wake turns of the last hour in
  `crates/efr-store/src/jobs.rs`; the kinds that cannot run as a job (`job_refusal`) in
  `crates/efr-permissions/src/jobs.rs`; the launcher's job mode in
  `crates/efr-sbx/src/job.rs` and `guard-check` in `crates/efr-sbx/src/guard_check.rs`;
  the `env` file of the hidden shell in `crates/efr-shell/assets/zsh/efr-integration.zsh`.
  In efrd: the job table in `crates/efr-daemon/src/jobs.rs`, the spawn with the lifeline
  in `jobs/launch.rs`, the output file in `jobs/output.rs`, the sweep by session id in
  `jobs/sweep.rs`, the cgroup of each job below efrd's delegated cgroup (ADR 0021) in
  `jobs/cgroup.rs`, the guard of a running job in `jobs/guard.rs`, the jobs that keep
  an undo from running in `jobs/undo.rs`, the programs that a job wrote in
  `jobs/since.rs`, the daemon-wide window of wake turns in `jobs/wakes.rs` and the
  removal of old job outputs in `jobs/retention.rs`; a job's writes join its start turn
  through `Snapshots::after_job` in `crates/efr-snapshot/src/job.rs`; the start of a job
  and the tools `jobs` and `job_stop` in `crates/efr-daemon/src/tools/job_tools.rs`;
  the running jobs of the hidden shell (the `jobs` builtin) in
  `crates/efr-daemon/src/tools/shell_children.rs`; `jobs.list` and `jobs.stop` in
  `crates/efr-daemon/src/methods/jobs_list.rs` and `jobs_stop.rs`. In the actor: the
  text of a notice in `crates/efr-conversation/src/notice.rs`, the wake turns and their
  limits in `crates/efr-conversation/src/wake.rs` and
  `crates/efr-conversation/src/actor/notices.rs`. `efr jobs` in
  `crates/efr-cli/src/commands/jobs.rs`, and the lines of the view and of `efr history`
  in `crates/efr-cli/src/format/jobs.rs`. The fake launcher of the tests is
  `crates/efr-test-daemon/src/fake_launcher.rs`. The watch batches (v0.0.12): the
  batch follower `JobTable::follow_matches` in `crates/efr-daemon/src/jobs.rs`;
  `MatchWindow` and `Matched` in `crates/efr-daemon/src/jobs/output.rs`; the text and
  the rows of a notice in `crates/efr-conversation/src/notice.rs` (`batch_rows`);
  `BATCH_HEAD` and `BATCH_TAIL` in `crates/efr-protocol/src/jobs.rs`.
- The model's question (ADR 0025): the wire types in
  `crates/efr-protocol/src/question.rs` and `methods/question_respond.rs`; the tool,
  its input check and its results in `crates/efr-conversation/src/ask.rs`; the call in
  `crates/efr-conversation/src/turn.rs` and its wait in `turn/wait.rs`; the answer in
  `crates/efr-conversation/src/actor.rs` (`respond_question`); the reserved name in
  `crates/efr-tools/src/registry.rs`; `question.respond` in
  `crates/efr-daemon/src/methods/question_respond.rs`; who can answer
  (`answers_questions`) in `crates/efr-daemon/src/methods/conversation_subscribe.rs`,
  `connections.rs` and `presence.rs`; the card and its end line in
  `crates/efr-cli/src/format/card.rs` (`user_question`, `question_answer`) and the keys
  in `crates/efr-cli/src/follow/view/asking.rs`; the phone in
  `app/src/features/conversation/`.
- Who can act on a conversation (the row states): `status` and `attention` in
  `crates/efr-store/src/conversations.rs` (`refresh_status`, `changes_status`) and the
  `waits` projection in `crates/efr-store/src/waits.rs`; the words in
  `crates/efr-cli/src/format/status.rs` (`row_state`) and
  `app/src/lib/protocol/status.ts` (`rowState`).
- Desktop notices and the wake of a waiting prompt: the body rule in
  `crates/efr-stdx/src/text.rs` (`notice_body`); efrd's bodies in
  `crates/efr-daemon/src/notices.rs` (`desktop_what`, `place`) and the FIFO in
  `crates/efr-daemon/src/notices/wake_fifo.rs`; the plugin's reader in
  `shell/zsh/efr.plugin.zsh`, section "the wake of a waiting prompt"
  (`_efr_open_wake`, `_efr_notice_wake`, `_efr_notify_wanted`); `efr`'s notices of a
  wait and of the end of a turn in `crates/efr-cli/src/notify.rs`; `[notify]` in
  `crates/efr-config/src/tables/notify.rs`. The rows of a job and of a wake turn above
  a waiting prompt (ADR 0032): the hidden command `efr notice` in
  `crates/efr-cli/src/commands/history/notice.rs`, which builds the rows with
  `history::notice_rows`, and the plugin's `_efr_print_notices` and
  `_efr_notice_rows`.
- The note of another terminal (`another terminal runs a turn here`): the contract
  `TurnsLine` of `turns.tsv` in `crates/efr-protocol/src/turns_file.rs`; efrd's writer
  in `crates/efr-daemon/src/turns_file.rs`; the reader of `efr` for the status row in
  `crates/efr-cli/src/follow/turns_file.rs`; the plugin's reader for the prompt corner
  in `shell/zsh/efr.plugin.zsh`, section "another terminal runs a turn here"
  (`_efr_read_turns_file`, `_efr_update_busy`).
- `efr copy` and `,copy`: the command in `crates/efr-cli/src/commands/copy.rs`, the
  plain text of an answer (`plain_text`) in `crates/efr-render/src/plain.rs`, the test
  of the terminal (`TermFacts::clipboard_writes`) in `crates/efr-cli/src/terminal.rs`,
  and `,copy` in `shell/zsh/efr.plugin.zsh`.
- Job port forwards (ADR 0016). Trust: efrd decodes bytes that come from the sandbox,
  so the frames have a fixed size and a hand decoder with property tests, and every
  other byte is copied opaque. The pure rules (the parse of the TCP tables, the
  loopback listens, `refusal` with the service ports, `Debounce`, `peer_uid`,
  `v6_holds`) and the frames in `crates/efr-sandbox/src/forward.rs`; the job's
  `ForwardPlan` in `crates/efr-sandbox/src/spec.rs`, the read-only bind of the socket
  in `crates/efr-sandbox/src/plan/build.rs`, the forwarder's Landlock domain and
  seccomp profile in `crates/efr-sandbox/src/landlock.rs` and `seccomp.rs`;
  `[jobs] forward_ports` in `crates/efr-config/src/tables/jobs.rs`; the event
  `job_port_forwarded` and `JobInfo::forwards` in `crates/efr-protocol/src/event.rs`
  and `jobs.rs`. In the launcher: the forwarder in `crates/efr-sbx/src/forward.rs`, the
  start and setup that it shares with the bridge in `crates/efr-sbx/src/helper.rs`,
  its start in `crates/efr-sbx/src/inner.rs`, the stop that spares it in
  `crates/efr-sbx/src/job.rs`, and the test server `self-test --echo` in
  `crates/efr-sbx/src/self_test/echo.rs`. In efrd: the plan of a job, the table of held
  ports and the lines in `crates/efr-daemon/src/jobs/forward.rs`, the control
  connection, the checks, the host listeners, the peer check and the copy in
  `jobs/forward/serve.rs`, the machine's ports in `jobs/forward/host.rs` behind the
  seam `HostPorts` of `crates/efr-daemon/src/sandbox/seams.rs`, the socket's bind in
  `crates/efr-daemon/src/sandbox/proxy/bind.rs`, the start note in
  `crates/efr-daemon/src/tools/job_tools.rs`, the stop at a reload in
  `crates/efr-daemon/src/reload.rs` and the key that loosens in
  `crates/efr-daemon/src/loosens.rs`. The projection in `crates/efr-store/src/jobs.rs`;
  the lines of the view and of `efr jobs` in `crates/efr-cli/src/format/jobs.rs` and
  `crates/efr-cli/src/commands/jobs.rs`. The tests of the forwarder alone are in
  `crates/efr-sbx/tests/it/forward.rs`, of efrd alone with the fake forwarder of
  `crates/efr-test-daemon/src/fake_forwarder.rs` in
  `crates/efr-daemon/tests/it/jobs_forward.rs`, and of both on the real launcher in
  `crates/efr-daemon/tests/it/sandbox/forward.rs`.
- The reach of a contained call (ADR 0017): a contained call reaches the forwarded
  ports of its conversation's jobs. The frames `Reach`, `Unreach`, `Bound` and
  `Connect` in `crates/efr-sandbox/src/forward.rs`; `ReachPlan`, `check_reach` and the
  socket's paths in `crates/efr-sandbox/src/spec.rs`, its read-only bind in
  `crates/efr-sandbox/src/plan/build.rs`, the helper's Landlock domain and seccomp
  profile in `crates/efr-sandbox/src/landlock.rs` and `seccomp.rs`, and `InnerPolicy::reach`
  in `crates/efr-sandbox/src/inner.rs`. In the launcher: the helper in
  `crates/efr-sbx/src/reach.rs`, its start in `crates/efr-sbx/src/inner.rs`, and the
  test client `self-test --dial` in `crates/efr-sbx/src/self_test/dial.rs`. In efrd:
  the plan of a call, the control connection, the routes and the fact of a line in
  `crates/efr-daemon/src/jobs/forward/reach.rs`, the routes and the watch of the ports
  in `jobs/forward.rs`, the copy into the job (`Ctx::reach`) in
  `jobs/forward/serve.rs`. The fact `CallFacts::reach_ports` in
  `crates/efr-permissions/src/request.rs`, and its use in `exits.rs` and
  `exits/needs.rs`. The tests of the helper alone are in
  `crates/efr-sbx/tests/it/reach.rs`, of efrd alone with the fake helper of
  `crates/efr-test-daemon/src/fake_reach.rs` in
  `crates/efr-daemon/tests/it/reach.rs`, and of both on the real launcher in
  `crates/efr-daemon/tests/it/sandbox/reach.rs`.
- A busy hidden shell (ADR 0017): a command that still runs in the hidden shell after
  its call answered. The soft flag of a line that may ask for a password through ssh
  in `crates/efr-tools/src/shell_tool/prompts.rs`, `Requirements::may_prompt` in
  `crates/efr-permissions/src/request.rs`, and `CallContext::may_wait` and
  `approved_by` at the check point in `crates/efr-conversation/src/turn.rs`. In
  efr-shell: the run past its timeout while a person can answer (`extension`) and the
  stop of a wait for a secret (`look_for_input`) in
  `crates/efr-shell/src/sessions.rs`, the command left running, its watch, its limit
  and `Followers` in `crates/efr-shell/src/orphan.rs`, the answers and their refusals
  in `crates/efr-shell/src/session.rs`, `looks_secret` in
  `crates/efr-shell/src/input.rs`, and the read of the foreground job that waits in a
  read of the terminal (`ReadsTerminal`, `ProcReads`) in
  `crates/efr-shell/src/reads.rs`. The events in `crates/efr-protocol/src/event.rs`,
  and `shell.status` and `shell.interrupt` in `crates/efr-protocol/src/methods/`. In
  efrd: the events from the shell's notices in `crates/efr-daemon/src/shells/observer.rs`,
  `Followers` over the connections in `crates/efr-daemon/src/shells.rs`, the notices
  in `crates/efr-daemon/src/notices.rs` (`shell_line`), the methods in
  `methods/shell_status.rs` and `methods/shell_interrupt.rs`, and the limits, the
  approver and the model's text of a held shell (`not_ready_text` of
  `crates/efr-tools/src/shell_tool.rs`) in `crates/efr-daemon/src/tools.rs`. The line
  of the preamble in `crates/efr-conversation/src/preamble.rs`. In efr-cli: the view's
  lines and its answer line in `crates/efr-cli/src/follow/view/left.rs`, the words in
  `crates/efr-cli/src/format/hidden_shell.rs`, and `efr shell` in
  `crates/efr-cli/src/commands/shell.rs`; `,shell` in `shell/zsh/efr.plugin.zsh`. The
  tests over a `TestDaemon` are in `crates/efr-daemon/tests/it/input_respond/left.rs`,
  and on the real launcher in `crates/efr-daemon/tests/it/sandbox/busy.rs`.
- Moving a call to the background (ADR 0018): Ctrl+B moves the agent's running
  `shell` call into a background job. The method `call.background` in
  `crates/efr-protocol/src/methods/call_background.rs`, and `JobInfo::moved_from`
  (`MovedCall`) in `crates/efr-protocol/src/jobs.rs`; `MOVED_FILE` in
  `crates/efr-sandbox/src/spec.rs`, and the launcher's
  end of a moved call (`call::moved`) in `crates/efr-sbx/src/call.rs` and
  `crates/efr-sbx/src/exit_child.rs`. In efr-shell: `request_move`, `request_left_move`
  (a command left running in the hidden shell, v0.0.5 OQS16) and the checks of
  the hand-over in `crates/efr-shell/src/sessions.rs` and `session.rs`, the adopted run
  (`AdoptedRun`, its tee and its looks) in `crates/efr-shell/src/adopt.rs`, and the
  streaming cleaner of its output in `crates/efr-shell/src/capture/stream.rs`. The
  model's text `job_moved_text` in `crates/efr-tools/src/shell_tool.rs`. In efrd: the
  registrations, the checks, the previews and the confirm in
  `crates/efr-daemon/src/jobs/moves.rs`, the tool path's side in
  `crates/efr-daemon/src/tools/moves.rs`, the handler in
  `crates/efr-daemon/src/methods/call_background.rs`, the job of a moved call
  (`JobTable::adopt`, `JobProcess::Adopted`) in `crates/efr-daemon/src/jobs.rs`, the
  kill of every process below the old shell (`kill_descendants`) in
  `crates/efr-daemon/src/jobs/sweep.rs`, and the adopted PTY (`Ptys::adopt`) in
  `crates/efr-daemon/src/ptys.rs`. In efr-cli: the key in `crates/efr-cli/src/row.rs`,
  the request and the question (`background_key`) in `crates/efr-cli/src/follow.rs`,
  the card and the block of a moved call in `crates/efr-cli/src/follow/view.rs` and
  `follow/view/call.rs`, and the lines of a moved job in
  `crates/efr-cli/src/format/jobs.rs`. The tests of the hand-over are in
  `crates/efr-shell/src/adopt/tests.rs`, of the launcher's end in
  `crates/efr-sbx/tests/it/moved.rs`, of efrd over a real zsh in
  `crates/efr-daemon/tests/it/jobs_moved.rs`, of the key against a fake daemon in
  `crates/efr-cli/src/follow/tests/row.rs`, and on the real launcher in
  `crates/efr-daemon/tests/it/sandbox/moved.rs`.
- Conversation search (ADR 0019): the tables in
  `crates/efr-store/src/migrations/0009_search.sql`; the writes, the pending read and
  the reads in `crates/efr-store/src/search.rs`, with the pure parts in
  `crates/efr-store/src/search/` (`query.rs`, `fuzzy.rs`, `rank.rs`, `snippet.rs`,
  `marks.rs`) and the lanes and the stop in `lane.rs` and `stop.rs`; the index
  redaction in `crates/efr-conversation/src/index_text.rs` over
  `crates/efr-conversation/src/preamble/secrets.rs`. In efrd: the indexer in
  `crates/efr-daemon/src/search_index.rs` and its text rules in
  `search_index/text.rs`, the methods in `crates/efr-daemon/src/methods/search.rs`,
  `conversations_search.rs` and `conversation_search.rs`. In efr-cli: `efr search` in
  `crates/efr-cli/src/commands/search.rs` and `crates/efr-cli/src/format/search.rs`,
  the picker in `crates/efr-cli/src/picker.rs` and `picker/fzf.rs`, and its use in
  `crates/efr-cli/src/commands/resume.rs`; `,resume <words>` in
  `shell/zsh/efr.plugin.zsh`. The benches are in `crates/efr-store/tests/it/search_bench.rs`,
  `crates/efr-daemon/tests/it/search_index.rs` and `crates/efr-cli/tests/it/search_cost.rs`
  (`just bench-search`); the tests with the real fzf in
  `crates/efr-cli/tests/it/picker.rs` (`just test-fzf`).
- Conversation delete: the method in `crates/efr-protocol/src/methods/conversation_delete.rs`
  and the event `conversation_deleted`; the tombstone, its steps and the trigger in
  `crates/efr-store/src/deletes.rs` and `crates/efr-store/src/migrations/0010_deletes.sql`,
  the guard of the search index in `crates/efr-store/src/search.rs`; in efrd, the
  handler in `crates/efr-daemon/src/methods/conversation_delete.rs`, the steps after
  the tombstone and the end of an open delete at the start in
  `crates/efr-daemon/src/deletes.rs`, the stop of the jobs
  (`JobTable::stop_conversation`) in `crates/efr-daemon/src/jobs.rs`, the end of the
  recordings (`StoreRecording::forget`) in `crates/efr-daemon/src/shells/recording.rs`;
  the snapshot refs (`Snapshots::forget_conversation`) in
  `crates/efr-snapshot/src/gc.rs`; the scratch dirs (`scratch_dirs`) in
  `crates/efr-conversation/src/scratch.rs`; `efr conversation delete` in
  `crates/efr-cli/src/commands/conversation.rs`, its lines in
  `crates/efr-cli/src/format/delete.rs`, and Ctrl-D of the picker in
  `crates/efr-cli/src/commands/resume.rs`. The tests over a `TestDaemon` are in
  `crates/efr-daemon/tests/it/conversation_delete.rs` and `jobs.rs`, the store's in
  `crates/efr-store/src/deletes/tests.rs`, and the real fzf's in
  `crates/efr-cli/tests/it/picker.rs`.
- Enrolled devices (the remote milestone): the table in
  `crates/efr-store/src/migrations/0011_devices.sql`; its rows, the checks of their
  shape and the reads in `crates/efr-store/src/devices.rs`; the insert, the revoke with
  its feed (`WriterHandle::subscribe_revocations`) and the time of the last proof in
  `crates/efr-store/src/writer.rs`.
- The tailnet listener of the phone (ADR 0022): the listener, its rebinds and the
  connection cap in `crates/efr-daemon/src/remote/listener.rs`; the view of
  tailscaled's status and IPN bus in `remote/tailnet.rs`; the whois admission in
  `remote/admission.rs`; `device.prove` in `remote/prove.rs`; the close of a revoked
  device's sockets in `remote/live.rs`; the fake LocalAPI of the tests in
  `remote/fake.rs`. The LocalAPI client is in `crates/efr-http/src/localapi.rs`;
  the WebSocket handshake, frames and pings in `crates/efr-transport/src/ws.rs` and
  `ws/`; the pairings in `crates/efr-daemon/src/pairing.rs`, with the device methods
  in `crates/efr-daemon/src/methods/device_*.rs`; and `efr device` in
  `crates/efr-cli/src/commands/device.rs`. The phone app is in `app/`
  (`app/README.md`).
- The OSC 133 and OSC 7 scanner: `crates/efr-screen/src/shell_marks/`.
- Freeform tools, whose input is text: the definition in
  `crates/efr-provider/src/request.rs`, which models take the freeform form in
  `crates/efr-providers/src/openai/catalog.rs` (`ModelInfo::freeform_tools` from the
  catalog's `apply_patch_tool_type`), the `custom` items in `crates/efr-providers/src/openai/convert.rs`. The patch engine of
  `apply_patch`: `crates/efr-tools/src/patch/`; the tool: `crates/efr-tools/src/apply_patch.rs`
  and its contract in `crates/efr-tools/README.md`; the question for each delete and
  move: `Requirements::destructive` in `crates/efr-permissions/src/engine.rs`.
- The `edit` tool of Claude models: `crates/efr-tools/src/edit.rs` on
  `efr_tools::patch::replace`. Which model gets `apply_patch` and which `edit`:
  `ModelInfo::edit_tool` in `crates/efr-provider/src/provider.rs` (and
  `Provider::default_edit_tool` for a model that the list does not name), read by
  `turn::edit_tool` in `crates/efr-conversation/src/turn.rs`; the list that offers one
  of the two and the refusal of the other in `crates/efr-daemon/src/tools.rs`.
- The model's context window and its compaction: the contract in
  `crates/efr-conversation/README.md`, section "Context"; the numbers and the estimate in
  `crates/efr-conversation/src/context.rs`; pruning, the cut, the summary request and
  its prompt (`compaction/prompt.md`) in `crates/efr-conversation/src/compaction.rs`;
  the fresh context block in `crates/efr-conversation/src/fresh.rs`; the guards and the
  compaction inside a turn in `crates/efr-conversation/src/turn/compact.rs`; the manual
  one in `crates/efr-conversation/src/actor/compact.rs`; the newest compactions in
  `crates/efr-store/src/compactions.rs`; the wire types in
  `crates/efr-protocol/src/compaction.rs`; `[compaction]` in
  `crates/efr-config/src/tables/compaction.rs`. What fills the context
  (`conversation.context`, `efr context`): the measure of each part in
  `crates/efr-conversation/src/context/breakdown.rs`, the actor's read in
  `crates/efr-conversation/src/actor/context.rs`, the method in
  `crates/efr-daemon/src/methods/conversation_context.rs`, the wire types in
  `crates/efr-protocol/src/methods/conversation_context.rs` and the lines in
  `crates/efr-cli/src/format/context_report.rs`.
- The history that only grows, so each request starts with the request before it: the
  contract in `crates/efr-conversation/README.md`, section "The history only grows";
  the list of turns and the byte limit in `crates/efr-conversation/src/history.rs`;
  the redaction of the last command in the kept preamble in
  `crates/efr-conversation/src/preamble/secrets.rs`; the terminal's recent commands
  in the preamble in `crates/efr-conversation/src/preamble/recent.rs`, from the
  plugin's ring in `shell/zsh/efr.plugin.zsh` through `EFR_RECENT_COMMANDS` and
  `prompt.send` `recent_commands`; the measurement on the OpenAI path
  in `crates/efr-daemon/tests/it/cache_prefix.rs`.
- The model catalog: the fetch, the cache file and which models are on offer in
  `crates/efr-providers/src/openai/catalog.rs` and
  `crates/efr-providers/src/anthropic/catalog.rs`; the built-in OpenAI table, the last
  fallback, in `crates/efr-providers/src/openai/models.rs` (Claude models have none);
  the catalog of either company and its cache file name in
  `crates/efr-daemon/src/catalog/list.rs`; when efrd fetches, the wait of a prompt for
  a first Claude list (`Models::ready`), the effective model list, the default model
  and the windows of `[openai] models` and `[anthropic] models` in
  `crates/efr-daemon/src/catalog.rs`; the providers that efrd builds, one per
  provider id, in `crates/efr-daemon/src/providers.rs`; the one model list of every
  provider with a login, which `models.list` shows and the turns check against, in
  `crates/efr-daemon/src/catalogs.rs`; which provider a turn goes to in
  `crates/efr-conversation/src/router.rs` and `crates/efr-daemon/src/providers/routes.rs`.
- Accounts: which accounts efrd runs and the read of the logins from the credential
  store before `models.list` and `admin.status` (`accounts_to_run`,
  `Providers::sync_logins`) in `crates/efr-daemon/src/providers.rs`; the one order of
  the accounts, by kind, that `models.list`, `admin.status`, `efr status`, `efr models`
  and the phone share (`group_by_kind`, and `order_by_list` for the order of
  `models.list` before it), with the kind of an account (`provider_kind`), in
  `crates/efr-protocol/src/methods/models_list.rs`; the labels of
  `[accounts]` in `crates/efr-config/src/tables/accounts.rs`; the limits that each
  account reached, in memory, and the wrapper that notes them in
  `crates/efr-daemon/src/providers/limits.rs`; the answers that are a limit of the
  account (`ProviderError::LimitReached`) in
  `crates/efr-providers/src/openai/responses.rs` and
  `crates/efr-providers/src/anthropic/failure.rs`; the cause and the switch offer of
  `turn_failed` in `crates/efr-conversation/src/turn.rs` (`Turn::model_failure`) and
  `crates/efr-daemon/src/catalogs.rs` (`Catalogs::account_out`); the cost of a switch
  in `crates/efr-daemon/src/methods/conversation_switch_preview.rs`.
- Logins with an API key: where `efr` reads a key (a hidden prompt, stdin or
  `--from-env`) in `crates/efr-cli/src/commands/login/key.rs`; the method in
  `crates/efr-daemon/src/methods/admin_login_api_key.rs`; the checks of the key's text,
  its hint and the check with its provider in
  `crates/efr-daemon/src/providers/api_key.rs`; the requests of the check in
  `crates/efr-providers/src/openai/catalog/client.rs` and
  `crates/efr-providers/src/anthropic/catalog/client.rs` (`check_key`); when the
  provider refused a stored key, for `admin.status`, in
  `crates/efr-daemon/src/providers/refusals.rs`. The user's
  guide to the providers, their logins and the Claude settings: `docs/providers.md`.
- The Responses WebSocket transport: the contract in
  `crates/efr-providers/README.md`, section "WebSocket transport"; the
  connection of each conversation and the fallback to HTTP in
  `crates/efr-providers/src/openai/websocket.rs`; incremental input in
  `crates/efr-providers/src/openai/websocket/continuation.rs`; the WebSocket client in
  `crates/efr-http/src/websocket.rs`; `[openai] websocket` in
  `crates/efr-config/src/tables.rs`.
- The Anthropic provider: the contract (the request, the prompt cache markers, the
  catalog, the token counts and the failures) in `crates/efr-providers/README.md`;
  the placement of the cache markers and their debug line in
  `crates/efr-providers/src/anthropic/convert/breakpoints.rs`, and the gap before each
  model call (`gap_ms`, for the measurement of the time to live) in
  `crates/efr-conversation/src/gap.rs`; which error answers are
  sent again in `crates/efr-providers/src/anthropic/failure.rs`; the fake Messages API
  and model list for daemon tests, `MessagesServer`, in
  `crates/efr-test-daemon/src/test_daemon/messages.rs` (`TestDaemonBuilder::messages`
  runs the real provider against it), and a whole Claude conversation over it in
  `crates/efr-daemon/tests/it/anthropic.rs`; the canonical token counts
  of every provider in `crates/efr-provider/README.md`, section "Token counts".
- The views of the host (ADR 0011, phase D1; declared with `needs.view` since ADR
  0029). The network view: `Grant::NetView` and
  `SandboxStatus::netview` in `crates/efr-protocol/src/sandbox.rs` and
  `sandbox/status.rs`; `[network]` in `crates/efr-config/src/tables/network.rs`; the
  view of `needs.view` in `crates/efr-permissions/src/exits/needs.rs`, the view reason
  (`Subject::View`) in `crates/efr-permissions/src/decision.rs` and its place in the
  engine in `crates/efr-permissions/src/engine.rs`; the union of view and exit grants
  (`exit::grant`) in `crates/efr-conversation/src/exit.rs`; the host namespace and
  the profile in `crates/efr-sandbox/src/plan/build.rs` and
  `crates/efr-sandbox/src/seccomp.rs` (`SeccompProfile::net_view`), the Landlock TCP
  rights in `crates/efr-sandbox/src/landlock.rs`; the launcher's compile of the
  netlink rule in `crates/efr-sbx/src/seccomp.rs`, its self-test in
  `crates/efr-sbx/src/self_test.rs` and the probe's second launch in
  `crates/efr-sbx/src/probe.rs`; efrd's engine after each probe (`Probed`) in
  `crates/efr-daemon/src/engine.rs` and `crates/efr-daemon/src/reload.rs`. The mount
  view: the parse, the rules of the sizes and the renderers in
  `crates/efr-sandbox/src/mounts.rs`; `efr-sbx statvfs` and `efr-sbx mounts` in
  `crates/efr-sbx/src/statvfs.rs` and `crates/efr-sbx/src/mounts.rs`; efrd's snapshot
  with its deadline and the check of its mount namespace in
  `crates/efr-daemon/src/sandbox/mounts.rs`; the `df` and `findmnt` functions of the
  child shell in `crates/efr-shell/assets/zsh/efr-child.zsh`. The tests on the real
  launcher are in `crates/efr-sbx/tests/it/netview.rs`, `mount_view.rs` and
  `crates/efr-daemon/tests/it/sandbox/netview.rs`, `mount_view.rs`; the eval of the
  view prompts in `crates/efr-daemon/tests/it/classifier_eval.rs`.
- The network proxy (ADR 0012, phase D2). Trust: efrd parses bytes that come from the
  sandbox here, in an unconfined process, so `efr-proxy` parses only the request head
  (`crates/efr-proxy/src/head.rs`) and the TLS ClientHello
  (`crates/efr-proxy/src/hello.rs`) with hand parsers, hard caps and proptests, and
  forbids `unsafe`; after the checks it copies opaque bytes. The host list, the
  presets, the pacman mirror parser and the token scanners are pure, in
  `crates/efr-permissions/src/network.rs` and `network/tokens.rs`; the config keys in
  `crates/efr-config/src/tables/network.rs`. The proxy itself: the listener of a call
  with its budget and records in `crates/efr-proxy/src/call.rs`, the order of the
  checks of a `CONNECT` in `crates/efr-proxy/src/tunnel.rs`, plain HTTP in
  `crates/efr-proxy/src/plain.rs`, the lookup and the connect in
  `crates/efr-proxy/src/upstream.rs`, the address guard in
  `crates/efr-proxy/src/guard.rs`, and the system resolver, connector and addresses in
  `crates/efr-proxy/src/system.rs` (the only place that resolves or connects). In efrd:
  the proxy service, the bind of each call's socket, its lifetime and the refusals in
  `crates/efr-daemon/src/sandbox/proxy.rs` (with `proxy/bind.rs`, `proxy/mirrors.rs`
  and `proxy/tokens.rs`), the network plan of a call in
  `crates/efr-daemon/src/sandbox/plan.rs`, the egress of the engine in
  `crates/efr-daemon/src/engine.rs`, the remotes of the turn's project for a host need
  in `crates/efr-daemon/src/sandbox/facts/remotes.rs`, and the test seams of the proxy in
  `crates/efr-daemon/src/sandbox/seams.rs`. In the launcher: the read-only bind of the
  socket and the proxy variables in `crates/efr-sandbox/src/plan/build.rs` and
  `crates/efr-sandbox/src/plan.rs`, the bridge's Landlock domain and seccomp profile in
  `crates/efr-sandbox/src/landlock.rs` and `crates/efr-sandbox/src/seccomp.rs`, the
  bridge in `crates/efr-sbx/src/bridge.rs`, its start in `crates/efr-sbx/src/inner.rs`
  and its self-test in `crates/efr-sbx/src/self_test.rs`. The engine's rules under the
  proxy are in `crates/efr-permissions/src/exits/needs.rs`, and the naming rule with the allow
  list, `project_remote` and `refused_by_proxy` in
  `crates/efr-conversation/src/exit.rs`. The tests on the real launcher are in
  `crates/efr-sbx/tests/it/proxy.rs` and `crates/efr-daemon/tests/it/sandbox/proxy.rs`.
- The bus filter and always-allow rules (ADR 0013, phase E). The bus filter: the
  built-in read methods, the checks of `[[dbus.allow]]` and the proxy's arguments in
  `crates/efr-permissions/src/bus.rs`, with the recorded calls in
  `crates/efr-permissions/tests/fixtures/bus-recording.toml`; the bus view of
  `needs.view` in `crates/efr-permissions/src/exits/needs.rs`; the keys
  in `crates/efr-config/src/tables/dbus.rs`; the plan step with the `/run/dbus` tmpfs
  and `RESOLVE_UNIX` in `crates/efr-sandbox/src/plan/build.rs`, the wrapper's Landlock
  domain and seccomp profile in `crates/efr-sandbox/src/landlock.rs` and `seccomp.rs`;
  the wrapper in `crates/efr-sbx/src/dbus_proxy.rs` and its self-test in
  `crates/efr-sbx/src/self_test/bus_proxy.rs`; the `systemctl` function of the child
  shell in `crates/efr-shell/assets/zsh/efr-child.zsh`; efrd's supervisor, its
  self-test and its status in `crates/efr-daemon/src/sandbox/bus.rs`, the log parser
  in `crates/efr-daemon/src/sandbox/bus/log.rs`, the trusted program in
  `crates/efr-daemon/src/trusted_programs.rs` and the seams of the test buses in
  `crates/efr-daemon/src/sandbox/seams.rs`; the model's note in
  `crates/efr-tools/src/shell_tool.rs` (`bus_note`). Always-allow: the rule type, its
  floor checks and its match in `crates/efr-permissions/src/always.rs`,
  `always/check.rs` and `always/cover.rs`; the key in
  `crates/efr-config/src/tables/sandbox.rs` and the writer's `add_table_entry` in
  `crates/efr-config/src/writer.rs`; the check in the turn in
  `crates/efr-conversation/src/turn/always.rs`; efrd's writer in
  `crates/efr-daemon/src/always.rs`, the reload in `crates/efr-daemon/src/reload.rs`
  and the real-path facts in `crates/efr-daemon/src/sandbox/facts.rs`; the card and
  `efr sandbox allow` in `crates/efr-cli`. The tests on the real launcher and the real
  proxy are in `crates/efr-sbx/tests/it/dbus.rs`,
  `crates/efr-daemon/tests/it/sandbox/dbus.rs` (private `dbus-daemon` buses with the
  fake services of `dbus/fake_bus.py`) and `crates/efr-daemon/tests/it/sandbox/always.rs`;
  the turn-level tests with a fake proxy in `crates/efr-daemon/tests/it/bus.rs`; the
  eval of the bus prompts in `crates/efr-daemon/tests/it/classifier_eval.rs`.
- Full mode (ADR 0015): the user guide in `docs/permissions.md`, section "Full mode";
  the settle pass of a full call in `crates/efr-permissions/src/full.rs` and its place
  in `Engine::decide` (`crates/efr-permissions/src/engine.rs`); the support of a machine
  with no sandbox (`AutoSupport::for_full`) in `crates/efr-permissions/src/support.rs`;
  the delete guard in `crates/efr-permissions/src/exits/critical.rs`, with its types in
  `crates/efr-permissions/src/critical.rs`; the gate key `permissions.allow_full` and
  its load check in `crates/efr-config/src/tables.rs` and `validate.rs`; the gate at
  each resolve, the phone cap and the wake cap in
  `crates/efr-conversation/src/settings.rs`; the gate before each call, the record of
  what full mode let through and the timed question in
  `crates/efr-conversation/src/turn/full.rs`; the model's text in
  `crates/efr-conversation/src/preamble.rs`; efrd's refusals (root, undo off, no zsh)
  and the count of full work in `crates/efr-daemon/src/full.rs`; the config hold in
  `crates/efr-daemon/src/reload.rs` with the keys that loosen in
  `crates/efr-daemon/src/loosens.rs`, the hold of `projects.toml` in
  `crates/efr-daemon/src/registry.rs` (the one reader of the registry file in efrd),
  and the kept settings and projects in `crates/efr-daemon/src/reload/kept.rs`; the
  forget key of sudo before a call in `crates/efr-shell/src/session.rs`; the marker in
  `crates/efr-cli/src/follow/` and `crates/efr-cli/src/format/sandbox.rs`, and the
  plugin's tag in `shell/zsh/efr.plugin.zsh`. The tests over the socket are in
  `crates/efr-daemon/tests/it/full.rs` and, on the real launcher,
  `crates/efr-daemon/tests/it/sandbox/full.rs`.
- Attachments (ADR 0026): the wire types in `crates/efr-protocol/src/attachment.rs`;
  the magic bytes in `crates/efr-stdx/src/media.rs`; the image and PDF functions in
  `crates/efr-media`; the block, the label, the budget and the token count in
  `crates/efr-provider/src/attachment.rs`, and the forms of each provider in the two
  `convert.rs` of `crates/efr-providers`; the image read in
  `crates/efr-tools/src/read_file.rs`; the request copy, the withheld set and the
  recovery in `crates/efr-conversation/src/attachments.rs`, and the queue-step bind in
  the actor; the uploads in `crates/efr-daemon/src/attachments/uploads.rs`, the intake
  in `attachments/intake.rs`, the blob dir in `attachments/store.rs`, the cache in
  `attachments/cache.rs`, the two methods in `methods/attachment_put.rs` and
  `methods/attachment_discard.rs`, and the dirs that efrd owns in `$SCRATCH` in
  `crates/efr-daemon/src/owned_dir.rs`; the table in
  `crates/efr-store/src/attachments.rs`; the read-only floor in
  `crates/efr-sandbox/src/plan/build.rs` (`owned_floors`). In `efr`: the `@path` words
  and the uploads in `crates/efr-cli/src/attach.rs` and `attach/upload.rs`, the row of
  a prompt in `crates/efr-cli/src/format/attach.rs`, and the colour and the completion
  of `@path` in `shell/zsh/efr.plugin.zsh`.
- Paste of an image (ADR 0027): the read of the clipboard on the terminal (OSC 5522)
  and the clip files in `crates/efr-cli/src/clip.rs` (`efr clip`, hidden from the
  help); the remove of a clip file after its prompt went in
  `crates/efr-cli/src/attach.rs`; the paste mode of a `,` line and the paste event in
  `_efr_paste_line` and `_efr_clip_event` of `shell/zsh/efr.plugin.zsh`.
- Push (ADR 0028): the rule, the repeats and the tickets in
  `crates/efr-daemon/src/push.rs`, `push/repeats.rs` and `push/tickets.rs`, and
  `admin.push_test` in `push/check.rs`; the client of the Expo push service in
  `crates/efr-http/src/expo_push.rs`; the tokens in
  `crates/efr-store/src/device_push.rs`; `efr push test` in
  `crates/efr-cli/src/commands/push.rs`.
- On-disk layout and schema: `docs/storage.md`. The libghostty pin: `docs/ghostty-pin.md`.
- Decisions that are expensive to reverse: `docs/adr/`.
