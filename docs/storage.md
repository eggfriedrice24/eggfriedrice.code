# Storage

`efr-store` is the only crate that opens SQLite. This file describes what is on disk.
The schema lands with `efr-store` in milestone 1; the tables below are the plan.

## Directory layout

| Path | Content | Owner |
|---|---|---|
| `$XDG_DATA_HOME/efr/efr.sqlite` (+ `-wal`, `-shm`) | the one database | `efr-store` |
| `$XDG_DATA_HOME/efr/daemon.lock` | exclusive `flock`; decides single instance | `efr-daemon/src/lock.rs` |
| `$XDG_DATA_HOME/efr/recordings/<pty_id>/<start_seq>.rec` | append-only PTY recording segments. Once an hour, efrd deletes the recording of a hidden shell that exited more than `recording.max_age_days` days ago, and the oldest segments first while all recordings take more than `recording.max_gib` GiB. It never deletes the newest segment, or the last 1 MiB, of a shell that can still write: one that runs, that the database does not know yet, or that exited less than an hour ago. It also removes a segment file that has no row in `recording_segments`. The delete of a conversation removes the dirs of its PTYs | `efr-store/src/recording.rs`, `recording/retention.rs` |
| `$XDG_DATA_HOME/efr/scratch/<YYYY-MM-DD>-<slug>-<idtail>/` | `$SCRATCH` per conversation, claimed with a non-recursive `mkdir` and marked with `.efr-conversation`, which names the conversation. The delete of the conversation removes each dir whose marker names it. Once an hour, and once at the start, efrd removes the dir of a conversation with no activity for `snapshot.max_age_days` days, but efrd does not remove the dir while a job of the conversation runs, or after a turn of the conversation ran since efrd started. The conversation and its history stay, and the next turn makes the dir again. A dir whose marker names no known conversation goes after the same days without a change of the dir itself. A dir with no marker stays. efrd first moves the dir aside to `.efr-gone-<n>` in the scratch root, then deletes that dir. The next pass completes a delete that an earlier pass did not complete. efrd measures the disk use of each dir for `efr status`, which shows a `scratch` row with the total and the biggest dir when all dirs use more than 5 GiB | `efr-conversation/src/scratch.rs`, `efr-daemon/src/scratch.rs` |
| `$SCRATCH/jobs/` (0700, marker `.efr-jobs`), `$SCRATCH/jobs/<id>.out` | the output of each background job of the conversation, which efrd writes from the job's pipe: the first 1 MiB and the last 8 MiB. efrd makes the dir before every contained call; an entry of that name without the marker goes aside to `jobs.moved-<n>`. Every contained call reads it but cannot write it. efr removes an output 7 days after its job ended, and keeps at most 20 outputs of ended jobs per conversation | `efr-daemon/src/jobs/output.rs` |
| `$SCRATCH/attachments/` (0700, marker `.efr-attachments`), `$SCRATCH/attachments/<id>-<name>` (0600) | the copy of each file that a prompt attached, with the bytes of the file when it was sent; an image that `read_file` read has no copy. efrd makes the dir before every contained call and when a prompt with attachments is queued. It writes each copy through the descriptor of the dir as a new file, and moves an entry that has the name already aside to `<name>.moved-<n>`. Every contained call reads the dir but cannot write it. A withdrawn prompt removes its copies; the delete of the conversation removes them with `$SCRATCH`. When efrd removes the scratch dir of a conversation with no activity, this dir and the marker of the scratch dir stay, because the history names the copies | `efr-daemon/src/owned_dir.rs`, `attachments.rs` |
| `$XDG_DATA_HOME/efr/attachments/<conversation-id>/<sha256>` (dir 0700, file 0600) | the bytes that efrd sends to a model for an attachment: the prepared image or the PDF, with no metadata. The name is the SHA-256 of the original file, so the attachments of one conversation with the same bytes share one file. Only an image or a PDF that a model can read as content has one. A withdrawn prompt removes each blob that no other attachment of the conversation names; the delete of the conversation removes the dir | `efr-daemon/src/attachments/store.rs` |
| `$XDG_DATA_HOME/efr/snapshots/<root-id>.git`, `<root-id>.index`, `<root-id>.root` | efr's own snapshot store: one bare git repository per project (`root-id` is the first 16 hex characters of the SHA-256 of the root's canonical path), its persistent index and the root's path. efr takes no snapshot of `$SCRATCH`; efrd deletes each store of a scratch dir from an older efr at its start and at each pass of the collector. Refs per turn: `refs/efr/<conversation>/<turn>/pre` (written at the turn's first snapshot of the root), `/last` (moved after each call, with the record of the turn: the paths that the turn's calls changed, and the paths that a call and another program both changed), `/post` (at the turn's end), `/undone` (after an undo) and `/touched` (a blob with the whole record, only for a record of more than 5000 paths; an undo keeps the same ref below its own prefix). `refs/efr-mirror/<conversation>/<turn>/` holds the project's branches, tags, `refs/stash` and `HEAD` at the turn's start, at most `snapshot.mirror_max_mib` MiB of objects per turn and 4 times that per store. `refs/efr-undo/<conversation>/<undo-id>/` holds the state before an undo (`before`, `started`, `mirror/`), so a redo can take it back. The store holds the project's `.env` files and other small ignored files too, for up to `snapshot.max_age_days` days. The sandbox masks it with the rest of the data root. The collector keeps or drops a turn whole across every store: the newest `snapshot.keep_turns` turns of each conversation. It deletes a store without a snapshot for `snapshot.max_age_days` | `efr-snapshot` |
| `$XDG_DATA_HOME/efr/snapshots/home.git` | efr's home store: before an approved write outside the project and `$SCRATCH` in `auto` (in full mode, before a declared write outside the project), efrd copies each file that the call can change into it, and after the call it records the state after the call. Ref `refs/efr/<conversation>/<turn>/home/<n>` per copy: a commit "before" and a child commit "after", each with `files/<absolute path>` and a manifest `efr-home.json` (the state of each path, its mode, a link's target, the dirs above a missing path that were missing too). efrd streams the bytes to `git fast-import`, so git never reads a home path. At most 16 MiB per file; a directory with more than `snapshot.home_max_files` files or `snapshot.home_max_mib` MiB gets no copy. The collector keeps it with the turns of the root stores | `efr-snapshot/src/home.rs`, `efr-daemon/src/home.rs` |
| `$XDG_DATA_HOME/efr/undo-trash/<undo-id>/` (dirs 0700) | every file that `efr undo` overwrote or removed, written from the store before the write: `root/<root-id>/<path in the root>` and `home/<absolute path without the leading />`. A file keeps its mode without set-id bits. efr's own floor protects it outside full mode, and the sandbox masks it. The collector deletes an undo dir older than `snapshot.max_age_days` | `efr-daemon/src/tools/undo.rs` |
| `$XDG_DATA_HOME/efr/secrets/<provider>.json` (dir 0700, files 0600) | credential records. Push adds no file here: efrd keeps no push key, and the push token of each phone is in the table `device_push` of the database | `efr-credentials/src/file_store.rs` |
| `$XDG_DATA_HOME/efr/backups/efr.sqlite.<user_version>` | copy taken before each migration. Each start of efrd keeps the newest 2 copies by version (`KEPT_BACKUPS`), with the copy of this start among them, and removes the older ones: a copy holds every conversation of its time, also the ones that you deleted later | `efr-store/src/migrations.rs` |
| `$XDG_DATA_HOME/efr/file-backups/<conversation>/<turn>/<n>/<file name>`, `meta.json` (dirs 0700, files 0600) | legacy: the copies of floor files from before the home store. efrd writes no new copy here. The collector deletes a turn older than `snapshot.max_age_days`, and the dir when it is empty. An old event keeps its turn-end line `changed <path>; backup at <path>` | `efr-daemon/src/backups.rs` |
| `$XDG_STATE_HOME/efr/logs/` | optional JSON log file | `efr-daemon/src/telemetry.rs` |
| `$XDG_STATE_HOME/efr/uploads/<upload-id>.part`, `<upload-id>.sent` (dir 0700, files 0600) | the open uploads of `attachment.put`: the bytes of the file, and after the last chunk what a model gets of it. A queued prompt takes them. efrd removes the uploads of a local connection when it closes, the uploads of a phone when you revoke it, an upload of a phone that no chunk and no prompt named for 1 hour (within a minute after that hour), and every upload at its start; the client then uploads the file again | `efr-daemon/src/attachments/uploads.rs` |
| `$XDG_STATE_HOME/efr/clips/<shell pid>.<n>.<ext>` (dir 0700, files 0600) | the image or the long text of a paste into a `,` line (ADR 0027), at most 10 files for each shell, the oldest out first. `efr` removes a clip after its upload, and a clip older than 1 day | `efr-cli/src/clip.rs`, `attach.rs` |
| `$XDG_STATE_HOME/efr/streams/<UTC time>-<pid>/` (0700, files 0600) | only with `EFR_RECORD_STREAMS` on at efrd's start: one directory for each start. For model call `n`, `<n>.request.json` (`transport`, `method`, the URL without its query, and the body as sent: the prompts, the history, the output of tools and the base64 bytes of each image and PDF that the model reads), `<n>.response.sse` (the answer as it came; for a WebSocket, each message as an SSE event) and one line in `index.jsonl` (`n`, `at`, `transport`, `status`, `end`). Never a header, so no token, key or cookie, and no body of an answer with the status 401 or 403, which can quote a part of the key. Private: efr never sends the files anywhere and never deletes them; delete them yourself | `efr-daemon/src/stream_record.rs` |
| `$XDG_STATE_HOME/efr/model_catalog.json` (0600) | the last model catalog that the subscription backend sent, with its base URL, efr's version, the time and the `ETag`; efrd starts with it while the backend does not answer, and replaces it in one step after each fetch | `efr-daemon/src/catalog.rs`, `efr-providers/src/openai/catalog/cache.rs` |
| `$XDG_STATE_HOME/efr/openai_api_model_catalog.json` (0600) | the last model list that the OpenAI API backend sent for the stored key, in the same form; efrd keeps it apart because both OpenAI lists run at once | `efr-daemon/src/catalog.rs`, `efr-providers/src/openai/catalog/cache.rs` |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/tmp/` | the private `/tmp` and `/var/tmp` of the `auto` sandbox, one per conversation | `efr-daemon` makes it, `efr-sbx` binds it |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/cache/<name>/upper/`, `work/` | the private upper layer of one tool cache overlay; efrd deletes it after `sandbox.cache_days` without a call, with the conversation, or when all layers pass `sandbox.cache_max_gib` | `efr-daemon`, `efr-sandbox/src/spec.rs` (`CacheOverlay`) |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/last-call` | an empty file that each call's plan touches; the cache collector counts idle days from its time | `efr-daemon/src/sandbox/gc.rs` |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/cache.gone-<n>/` | cache layers that the collector moved aside under its lock and deletes next; a call that starts meanwhile gets new, empty layers | `efr-daemon/src/sandbox/gc.rs` |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/quarantine/<call>/` | git settings that a call planted, and protected paths that a call made new (such as `~/.config/autostart`), which the surface guard moved away; the quarantine question moves them back | `efr-sbx` |
| `$XDG_STATE_HOME/efr/sandbox/<conversation>/jobs/<call>/` | one contained background job: its own cache layers (`cache/<name>/`), so it never holds the layer lock of a foreground call; `surface-before.json`, the git surface at the job's start; `config-listings.json`, what git listed of each git config content that the job's start or the last check read, so the next `efr-sbx guard-check` runs git only for a new content; `guard.json`, the result of the last `efr-sbx guard-check`. efrd removes the dir at the job's end, and all of `jobs/` at its start after the checks of the jobs that the last efrd left | `efr-daemon`, `efr-sbx` |
| `$XDG_STATE_HOME/efr/sandbox/projects/<root>.json` | the git dir and common dir of a worktree or submodule project, recorded at `efr project add` | `efr-daemon`, `efr-sandbox/src/worktree.rs` |
| `$XDG_STATE_HOME/efr/sandbox/probe/` | the throwaway project of the sandbox probe | `efr-sbx probe` |
| `$XDG_STATE_HOME/efr/held-config.toml`, `held-projects.toml` | only while the config hold keeps a change of `config.toml` or `projects.toml` back (after a full turn loosened them): the settings and the registered projects that efrd runs with. At start efrd runs with them while the files still loosen against them, so the hold lasts over a restart. `efr config reload` loads the files and removes them | `efr-daemon/src/reload/kept.rs` |
| `$XDG_STATE_HOME/efr/repo-hints.json` (0600) | when efrd last showed the hint that a git repository is not a registered project, as a JSON object of the repository's root and the time; efrd reads it at start and writes it by a rename after each hint, without the entries older than a day, so a restart shows no hint again on the same day | `efr-daemon/src/repo_hint.rs` |
| `$XDG_RUNTIME_DIR/efr/daemon.sock` (0600) | the Unix socket | `efr-transport/src/unix_listener.rs` |
| `$XDG_RUNTIME_DIR/efr/daemon.json` | `{pid, socket, protocol, daemon_id, tailnet_endpoint?}` for discovery | `efr-daemon/src/discovery.rs` |
| `$XDG_RUNTIME_DIR/efr/bin/efr-sbx` (0500) | the copy of the sandbox launcher that hidden shells run; efrd copies it at start from the installed `efr-sbx` and checks its SHA-256 | `efr-daemon` |
| `$XDG_RUNTIME_DIR/efr/zsh/efr-child.zsh`, `efr-editor` | the script of the sandboxed child shell, and the editor stub that `EDITOR` names in a call | `efr-shell` assets |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/path` | the hidden shell's `PATH`, where efrd resolves the programs that an exit question names | the hidden shell's precmd hook |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/snapshot.zsh` | the hidden shell's functions, aliases and options, which each sandboxed call replays | the hidden shell's wrapper |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/state.zsh`, `state.json` | what sandboxed calls of the conversation defined (functions, aliases, exports that stay in the sandbox) | `efr-sbx` |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/config-listings.json` | what git listed of each git config content that the last call's surface guard read, so the next call runs git only for a new content | `efr-sbx`, `efr-sandbox/src/surface/listings.rs` |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/<call>/` (0700, files 0600) | one call: `spec.json` and `nonce` from efrd, `line` (the model's line), `mounts` and `mounts.json` (the host's mount table and its sizes, only for a line that runs `df` or `findmnt`), `owned-<n>` (efrd's copy of each root-owned file of `/etc/ssh/ssh_config.d`, which the sandbox binds over the real file, because ssh refuses a config file that shows as owned by `nobody` there; in a call under the proxy also of `/etc/ssh/ssh_config`, with a `ProxyCommand` of efr at its end), `started`, `apply` (`cd` and promoted exports for the hidden shell) and `result.json` from the launcher, `times` (the time of the wrapper's steps, for the debug log) from the hidden shell. A contained call of a conversation whose running jobs forward ports also has `reach.sock` (0600), the socket of its reach, which efrd binds before the launch; the call's reach helper (`efr-reach`) reaches it read-only at `$XDG_RUNTIME_DIR/efr-reach.sock` inside the sandbox, and the call's own commands cannot connect to it. A call with no such job has none. A call that you moved into a background job with Ctrl+B also has `moved`, an empty file (0600) that efrd makes before the move; the launcher that finds it writes no `apply` and no sandbox state at its end, as a job does. Such a dir belongs to the job: efrd removes it at the job's end, and the shell dir above it stays | `efr-daemon`, `efr-shell`, `efr-sbx` |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/<call>/bus/` (0700) and `jobs/<call>/bus/` | the sockets of the call's or the job's bus filters, `system.sock` and `session.sock`, which the sandbox sees at `/run/dbus/system_bus_socket` and `$XDG_RUNTIME_DIR/bus`; holds nothing else. efrd removes a stale socket before each start | `efr-daemon/src/sandbox/bus.rs`, `xdg-dbus-proxy` under `efr-sbx dbus-proxy` |
| `$XDG_RUNTIME_DIR/efr/sbx/bus-test/<id>/` | the throwaway dir of the bus filter's self-test, which efrd removes after the test | `efr-daemon/src/sandbox/bus.rs` |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/env` (0600) | the hidden shell's exported variables, NUL-separated, which its integration writes at each prompt where they changed; efrd copies it into a job's call dir, so a job gets the shell's environment. It holds the values that you export, secrets too, in the runtime root, which the sandbox masks | the hidden shell's integration (`efr-shell`) |
| `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/jobs/<call>/` (0700, files 0600) | one background job: `spec.json` (with the job plan), `nonce`, `line`, `env` (at most 1 MiB) and, for a line that runs `df` or `findmnt`, `mounts` and `mounts.json` from efrd, `launcher.log` (the launcher's stderr), `started` and `result.json` from the launcher. A job with port forwards also has `forward.sock` (0600), the socket of its forwards, which efrd binds before the launcher starts; the job's forwarder (`efr-forward`) reaches it read-only at `$XDG_RUNTIME_DIR/efr-forward.sock` inside the sandbox, and the job's own commands cannot connect to it. Never a direct entry of the shell dir, so no check for a running call counts a job. efrd removes it at the job's end | `efr-daemon`, `efr-sbx` |
| `$XDG_RUNTIME_DIR/efr/projects.tsv` (0600) | the registered projects for the zsh plugin's scope marker: one line per project, `<root>` and a tab and `<name>`, then a tab and `<icon>` for a project with an icon (an icon that breaks the rule of `efr project icon`, from a hand edit, is left out), the deepest root first. A plugin from before the icon reads a line of two fields as before. efrd writes it by a rename at start, at each reload (after `efr project add`, `rename`, `icon` and `remove`, at `efr config reload`, and when `projects.toml` changed by hand), and at a prompt when `projects.toml` changed by hand. A root with a tab or a line break is left out, so the marker shows home there | `efr-daemon/src/projects_file.rs` writes, `shell/zsh/efr.plugin.zsh` reads |
| `$XDG_RUNTIME_DIR/efr/prompt.tsv` (0600) | what the zsh plugin's prompt corner needs from efrd: one `<key>` and a tab and `<value>` line each: `mode` (the default mode of a prompt that names none: `permissions.mode`, or `auto` when efrd refuses full mode), and `color.text`, `color.muted`, `color.accent`, `color.warning` and `color.error` when `[render.colors]` or the theme file sets them (`#rrggbb` or a slot), and `notify` (`on` or `off`, from `notify.terminal`; no line for the default `auto`; the 0.0.11 plugin skips the key). efrd writes it by a rename at start, after each reload of `config.toml`, and at a prompt when it is gone or differs | `efr-daemon/src/prompt_file.rs` writes, `shell/zsh/efr.plugin.zsh` reads |
| `$XDG_RUNTIME_DIR/efr/notices/<tty>` | notices for one terminal, shown and removed by the zsh plugin at the next prompt (`<tty>` is `$TTY` without `/dev/`, with `/` as `-`). A line is muted; a line with tabs is pieces with roles of their own, `<role>` and a tab and `<text>` one after the other, such as a failed exit code in `error`. A line that `efr notice` renders starts with a mark: the role `view:<conversation id>:<first>-<last>` (the range of the events of its rows) with an empty text, then the plain pieces. A plugin of 0.0.16 prints the empty text of the mark as nothing and shows the plain pieces, and the plugin of 0.0.17 runs `efr notice` for such a line when it prints the notices | the daemon writes, `shell/zsh/efr.plugin.zsh` reads |
| `$XDG_RUNTIME_DIR/efr/turns.tsv` (0600) | the turns that run now, for the note `another terminal runs a turn here`: one line for each running turn, `<tty>` and a tab and `<conversation id>` and a tab and `<place>`. `<tty>` is the terminal that sent the prompt (or the terminal of the conversation for a job notice turn), or `-` for a turn with no terminal, such as a turn of the phone; the readers leave `-` out. `<place>` is the root of the turn's project, else the turn's working directory. efrd writes it by a rename at start, when a turn starts or ends, and empty at shutdown, only when its text changed, and then wakes each waiting prompt. The plugin reads it with no fork, and `efr` at most once a second while a turn runs | `efr-daemon/src/turns_file.rs` writes, `shell/zsh/efr.plugin.zsh` and `efr` read |
| `$XDG_RUNTIME_DIR/efr/notices/<tty>.wake` (FIFO, 0600) | the wake of the terminal's waiting prompt. efrd makes it when a `prompt.send` has a shell context that names the tty; it does not wait for it, keeps a file that is already at the path, and never removes it (the runtime root goes at logout). After each line that efrd appends to `notices/<tty>`, it writes one line here: the body of a desktop notice, or an empty line for a row that needs none. The write never blocks: no FIFO, no reader, a full pipe, a symbolic link or a path that is not a FIFO skip the line, and the row then shows at the next prompt. The plugin opens it close-on-exec and reads it while the prompt waits | `efr-daemon/src/notices/wake_fifo.rs` writes, `shell/zsh/efr.plugin.zsh` reads |
| `$XDG_RUNTIME_DIR/efr/calls/<call id>.txt` (dir 0700, files 0600) | the whole command of a call that the full form wrapped or split, on one line: the target of the OSC 8 link of its command rows. `efr` writes a file only when it does not exist yet, and only with links on and not over SSH. The first write of each `efr` process removes the files that are older than 7 days. The sandbox cannot write here, so a command cannot forge a file | `efr-cli/src/follow/call_files.rs` |
| `$XDG_CONFIG_HOME/efr/config.toml`, `projects.toml` | config; the explicit project registry | `efr-config`, `efr-scope/src/registry.rs` |

`EFR_DATA_DIR` and the matching variables for the other roots override each root, which
is how tests and `just run` use temporary directories. Without its own variable, a root
is below `EFR_HOME` when that is set (`$EFR_HOME/config`, `data`, `state`, `runtime`),
else the XDG directory above; the runtime root falls back to `/run/user/<uid>/efr` when
`XDG_RUNTIME_DIR` is unset and `/run/user/<uid>` is the user's own with mode 0700.
`efr paths` shows each root and where it came from. The zsh plugin follows
`EFR_RUNTIME_DIR` too, so a shell pointed at a `just run` daemon shows its notices. It drops
a notice file whose time is before the shell loaded the plugin, unseen: such a file is for
an earlier terminal with the same name, such as one before a reboot. The time of the file is
the time of its last line, so one new line shows the older lines of the file too.
`config.toml` may be a symbolic link (into a dotfiles repository); the daemon watches
the directory of its target too, and `efr config set` writes the target and keeps the
link.

Inside a call of the `auto` sandbox, the data, state and runtime roots are empty: only
the conversation's `$SCRATCH` comes back, with `$SCRATCH/jobs` and
`$SCRATCH/attachments` read-only, and the
database reads as missing. So a
sandboxed command cannot read the call files, the nonce, the cache layers of other
conversations or the daemon's socket. The config root stays readable and read-only.
`efr paths` names the launcher and the sandbox's state and runtime directories;
[`docs/sandbox.md`](sandbox.md) tells what each part does.

## SQLite access

- `rusqlite` with the `bundled` feature, opened only through `efr_store::db::open`
  (clippy's `disallowed-methods` routes `rusqlite::Connection::open*` there).
- Pragmas: `journal_mode=WAL`, `synchronous=NORMAL`, `busy_timeout=5000`,
  `foreign_keys=ON`, `journal_size_limit=64MiB`, `temp_store=MEMORY` and, on the
  connections that write, `secure_delete=ON`: a delete writes zeros over the content
  that it frees. efr runs no `VACUUM`, so the file does not get smaller.
- One writer: `StoreWriter` is an actor that owns the only read-write connection.
  `append(Batch) -> Seq` writes events, projections, receipts and outbox rows in one
  transaction, then broadcasts the new events. Publishing in commit order needs no
  extra lock.
- Readers: a few read-only connections behind `Readers::with(|conn| ...)`, used from
  `spawn_blocking`. Whether one reader thread beats a small pool is still open.
- Search: the reads of conversation search never take one of these readers, so a burst
  of keys in the picker cannot slow a prompt. `SearchLanes` has 3 read-only
  connections of its own (the terminal's list, its preview and a phone at one time),
  with a semaphore of their own; the permit goes back only when the blocking work ends.
  efrd's search indexer has one more read-only connection (`IndexReader`), outside that
  semaphore. Each of these 4 connections sets a page cache of 512 KiB. That is no hard
  cap: the bundled SQLite puts the page caches of all connections in one group whose
  limit is the sum of their sizes, so a lane can also use the room that the writer and
  the readers leave. They open on
  first use. An in-memory store runs them on the writer's connection.

## Schema

- `events(seq INTEGER PRIMARY KEY, conversation_id, turn_id, kind TEXT, payload JSON,
  created_at)`. `seq` is global and only grows. Triggers refuse each `UPDATE` and each
  `DELETE`, except the delete of an event of a deleted conversation from before its
  tombstone (migration 10, below). Events carry full state, never deltas,
  so a subscriber can resume from `after_seq` without the projections. The payload is
  the serde form of `efr_protocol::Event`; an unknown kind reads back as
  `Event::Unknown { kind, payload }` so old readers keep advancing.
- Projections `conversations`, `turns`, `approvals`, `shells`, `compactions`, `jobs`,
  `job_notices`, `waits` and `attachments` are rebuilt from events by
  `WriterHandle::rebuild_projections`, and a test asserts the rebuild matches. They
  serve listing and paging; they are not a second source of truth.
- `receipts(command_id PRIMARY KEY, method, result JSON, seq, created_at)`. A duplicate
  `command_id` returns the stored result; a rejected one stays rejected; nothing is
  replayed automatically after a reconnect. A receipt stays for 7 days
  (`receipts::MAX_AGE`): the hourly pass of the recordings collector deletes older
  ones, at most 2,000 rows per writer job. A retry after that runs as a new command.
  The index `receipts_seq` (migration 13) lets each step of a conversation delete find
  the receipts of its events without a read of the whole table.
- `outbox(id, kind, payload, replay_safe INTEGER, claimed_at, done_at)`. Replay-safe
  rows survive a restart; process-bound rows are cancelled at startup. A row that is
  done or cancelled stays for 1 day (`outbox::ENDED_MAX_AGE`), then the same hourly
  pass deletes it. An open row always stays.
- `recording_segments(pty_id, start_seq, path, bytes, started_at, closed_at)` indexes
  the recording files. The collector reads all rows in one scan in the order of the
  primary key, with the `shells` row of each PTY, so it needs no index of its own. It
  deletes the rows in one writer transaction and unlinks the files after the commit. A
  stop between the two leaves only files without a row, and the next pass removes
  them. When the whole recording of a PTY goes, one row without a file stays at the
  offset after its last byte.
- `turn_messages(conversation_id, turn_id, position, provider, model, message JSON,
  turn_seq)`, keyed by `(turn_id, position)`: the exact messages of a finished turn
  with the provider's own items (`provider_raw`), which no event holds. Saved in the
  batch of the turn's terminal event (`turn_seq` is its sequence number); each
  conversation keeps every turn that no summary covers yet. Not a projection: the log
  cannot rebuild it, so a rebuild leaves it alone and it has no foreign key to
  `turns`. A `conversation_compacted` with a summary deletes the rows of the turns
  before its cut in the same batch.
- `compactions(seq, conversation_id, compaction_id, has_summary, compaction JSON)`:
  one row per `conversation_compacted` event, a projection. A turn reads the newest
  row with a summary and the newest row of any kind with a query of their own, never
  from the page of newest events.
- `jobs(conversation_id, number, turn_id, call_id, command, launch, state, started_at,
  ends_by, ended_at, exit_code, stopped_by, output_bytes, launcher_pid, launcher_start,
  start_seq, info JSON)`, keyed by `(conversation_id, number)`: one row per background
  job, from `job_started`, `job_ended` and `job_watch_matched`. A restart of efrd reads
  the launcher's pid and start time here, never from a file that a job can write, and
  the job ids go on from the highest number. `job_notices` has one row per event that
  a notice tells about, so a start of efrd finds the notices that no turn took.
  `turns.wake` is 1 for a turn that a job notice started; the limits of wake turns per
  hour count these rows, also over a restart.
- `conversations.route`, `shell_pid` and `routed_seq` (migration 8): the slots of the
  terminals. A terminal keeps one conversation per scope key, a registered project or
  home (every place in no registered project). A row with a `tty` is the conversation
  of that terminal's slot for its `route` (the JSON of `efr_protocol::RouteScope`);
  `shell_pid` is the shell that holds the slot, and `routed_seq` the slot's newest
  routed event, so the terminal's current conversation is its row with the highest.
  `conversation_created` with a tty and a route takes the slot from the row of the same
  tty and route; one from before routing by scope has no route and takes every row of
  its tty, as the daemon of then did. `terminal_attached` moves a conversation into a
  slot. A `prompt_queued` whose context names the row's tty sets `routed_seq`, and
  `shell_pid` only when it is unknown. `turn_started` gives a row without a route the
  key of its scope. efrd reads every slot at its start from these columns in one query.
  The index `conversations_tty` covers `(tty, route)`, and `conversations_route` finds
  the newest conversation of a key. Only a row with a `routed_seq`, which a terminal
  held, can be picked up.
- Who can act on a conversation (migration 14, v0.0.12): `approvals.local_only` is 1
  for an approval that only the terminal may answer. `waits(id, conversation_id,
  turn_id, kind)`, with the index `waits_conversation`, holds what a running turn
  waits for apart from an approval: `input` (by call id, from `tool_call_input_changed`
  with a visible or hidden wait; `none` or `tool_call_completed` removes it),
  `question` (by question id, from `user_question_requested`; `user_question_answered`
  removes it) and `surface` (by question id, from `surface_question_requested`;
  `surface_question_answered` removes it). The end of a turn (`turn_completed`,
  `turn_failed`, `turn_interrupted`, `turn_cancelled`) removes the rows of the turn,
  and the delete of a conversation removes its rows. A command left in the hidden
  shell reports its input with `shell_command_input_changed`, which adds no row, so
  its waits do not count in 0.0.12. `conversations.status` and
  `conversations.attention` follow from these rows:
  - `status`: `awaiting_approval` for a pending approval or a quarantine question of
    the running turn, else `running` for a running turn, else `idle`. Before 0.0.12 a
    quarantine question gave `running`.
  - `attention` (the wire name of `efr_protocol::Attention`, NULL for none), in this
    order: a question of the model of the running turn gives `answer`; a pending
    approval with `local_only` or an input wait of the running turn, with no other
    pending approval and no quarantine question, gives `terminal`; no running turn and
    a last ended turn (completed, failed, interrupted or cancelled, in queue order; a
    withdrawn prompt does not count) that failed gives `failed`; else NULL.
  - The store computes both again only after the events that can change them: the
    life of a prompt and a turn, a `job_notice` that starts a turn, the approvals,
    `tool_call_input_changed`, `tool_call_completed` and the question events (the
    predicate `changes_status` in `conversations.rs`). An output update does not. The
    read of pending approvals uses the partial index `approvals_pending`.
- The search index (migration 9): `search_docs(seq, conversation_id, kind, text)`, one
  doc per indexed event, keyed by its sequence number: the text of a prompt (kind 0),
  a steer (1), an answer of the model (2), the command line of a `shell` call (3)
  without the bodies of heredocs, a question of the model with the label of each
  option on a line (4), or an answer that the user typed to that question (5). `search_fts` is an FTS5 table over it: external
  content, `unicode61 remove_diacritics 2`, a prefix index of 3 characters, and merges
  in short steps (`automerge` 8, leaves of 1,000 bytes). `search_titles(conversation_id,
  title, first_seq)` holds the title of each conversation from its first indexed
  prompt. `search_state` holds the cursor (`indexed_seq`) and the version of the
  redaction. efrd writes these tables only from text that it cut, cleaned and
  redacted (the index never holds a secret that the redaction recognises, a control
  character, the output of a command or the contents of a file). They are not
  projections: the log cannot give them back without efrd's redaction, so a rebuild of
  the projections leaves them alone. The batch that ends a turn writes nothing here.
  The index `conversations_updated` (`updated_at, last_seq`) gives the recent list and
  the titles of a search newest first with no sort. The delete of a conversation
  deletes its `search_docs` rows, each with an FTS5 `'delete'`, and its
  `search_titles` row; a page of the indexer that it read before the delete writes no
  doc of a deleted conversation.
- The deletes of conversations (migration 10): `conversation_deletes(conversation_id,
  seq, requested_at, parts JSON, rows_done_at, done_at)`, the tombstone of each
  deleted conversation. `conversation.delete` goes in this order, so a stop of efrd at
  any point never leaves a part of the conversation visible:
  1. efrd stops the conversation's actor, its background jobs (it waits for their
     ends) and its hidden shell;
  2. the event `conversation_deleted` commits with the method's receipt. Its batch
     writes the tombstone row, with the PTYs and the undos that the conversation's
     events name (`parts`), and deletes the conversation's rows of the projections
     (`conversations`, `turns`, `approvals`, `shells`, `compactions`, `jobs`,
     `job_notices`). From this commit on, no list, search or read shows the
     conversation, and every later event of it fails its batch;
  3. writer jobs delete its events before the tombstone, the `receipts` that name
     them and their `search_docs` rows. One job deletes at most 2,000 events and at
     most 10 docs with at most 512 bytes of text; a longer doc takes a job alone. So
     other writes, such as the commit of a turn, run between two jobs. The last job
     deletes its `turn_messages`, its `search_titles` row, its `outbox` rows (by the
     `conversation_id` of their payload) and the `recording_segments` of its PTYs,
     and sets `rows_done_at`;
  4. efrd deletes its snapshot refs in every store (`refs/efr/<conversation>/`,
     `refs/efr-mirror/<conversation>/`, `refs/efr-undo/<conversation>/` and the home
     copies) and each root store that holds refs of no other conversation; then its
     files: `recordings/<pty_id>/` of each PTY, each
     `$SCRATCH` dir whose marker names it, `$XDG_STATE_HOME/efr/sandbox/<conversation>/`,
     `$XDG_RUNTIME_DIR/efr/sbx/<conversation>/`, `file-backups/<conversation>/` and
     `undo-trash/<undo-id>/` of each of its undos;
  5. `done_at` marks the end.
  efrd answers the delete after step 2 and does steps 3 to 5 after the answer, one
  delete at a time, so the answer never waits for the purge of the search docs. Each
  start of efrd finishes the deletes without `done_at`, after the socket opens: their
  tombstones already hide them.
  The tombstone event and the tombstone row stay: they hold no text, and the event
  keeps the sequence numbers above every event that went, so a number never names two
  events. A rebuild of the projections skips every event of a deleted conversation.
  The loose objects of the snapshot stores that only the deleted refs reached go with
  the prune of the delete when they are older than an hour, else at a later
  collection. `secure_delete` writes zeros over the deleted rows in the database
  file. The write-ahead log can keep a page from before the delete until a later
  checkpoint writes over that part of the log. The search index has the FTS5 option
  `secure-delete` (migration 12): the job that deletes a doc also removes its tokens
  from the FTS5 segments (`search_fts_data`), not at a later merge. That costs writer
  time by the text (about 9 ms for a doc of 1 KiB and 47 ms for one of 16 KiB), so
  step 3 bounds the text of a job. Until its
  job runs, a doc keeps its tokens, but no search finds it, because the conversation
  has no row in the projections. A stop of efrd in that time leaves the docs to the
  next start, which finishes the delete. A doc that a delete removed before migration
  12 keeps its tokens, which no query matches, until a merge. Each copy of
  `backups/` from before the delete keeps the conversation, until a later start
  removes that copy (only the newest 2 stay).

- The enrolled devices (migration 11): `devices(device_id, name, public_key BLOB,
  key_fingerprint, node_stable_id, user_id, tailnet_stable_id, scopes JSON,
  created_at, last_seen_at, revoked_at)`, one row per device such as a phone. efrd
  writes the row only after the user confirms the pairing in the terminal. The public
  key is the 65-byte X9.63 form of a P-256 key. `node_stable_id` and `user_id` are the
  Tailscale `Node.StableID` and `UserProfile.ID` of the pairing connection, and
  `tailnet_stable_id` is efrd's own `CurrentTailnet.StableID`; each later connection of
  the device must show the same three. `scopes` is a JSON array of scope names and
  never holds `admin`. A revoke sets `revoked_at` and keeps the row; a revoked device
  never comes back. The partial unique index `devices_active_key` allows one device
  that is not revoked per key. Not a projection: no event holds a device, so a
  rebuild leaves the table alone.
- The push tokens (migration 16): `device_push(device_id, token, updated_at)`, one row
  for each device that sent its Expo push token with `device.push_set` (ADR 0028). The
  token is a secret: no log holds it. An absent token in `device.push_set` deletes the
  row, a revoke deletes it in the same transaction, and a `DeviceNotRegistered` answer
  of the Expo push service deletes it when it still holds the token of that push. Not
  a projection.
- The attachments (migration 15): `attachments(conversation_id, number, sha256,
  attachment JSON, withheld, seq)`, one row for each attachment of a conversation
  (ADR 0026), also when two have the same bytes. A projection of `prompt_queued`,
  `tool_call_completed`, `attachments_withheld` and `prompt_withdrawn`: `withheld` is 1
  after an `attachments_withheld` event named the row, and a withdrawn prompt removes
  its rows. The index `attachments_blob` on `(conversation_id, sha256)` tells whether
  another row still names a blob file. No bytes go into the table, the event log,
  `turn_messages` or the search index: the bytes are in the blob dir and in
  `$SCRATCH/attachments`.

## Migrations

- SQL files in `crates/efr-store/src/migrations/`, named `NNNN_<noun>.sql`, embedded
  with `include_str!` and applied by `rusqlite_migration` (tracked in
  `PRAGMA user_version`, forward-only, one transaction per file).
- Before migrating, the daemon copies the database to `backups/`. The socket opens only
  after migrations finish. Then, at each start, also with no migration, the newest 2
  copies by version stay (`efr_store::KEPT_BACKUPS`), and the older copies go: with
  the copy of the last migration and the one before it, you can go back two schema
  versions. A copy that efrd cannot remove stays, and the log names it.
- Milestone 1 ships `0001_events.sql`, `0002_conversations.sql`,
  `0003_receipts_outbox.sql`, `0004_shells_recordings.sql`,
  `0005_turn_messages.sql`, `0006_compactions.sql`, `0007_jobs.sql` (the jobs of
  phase C), `0008_routes.sql` (the route columns of the conversations, v0.0.4) and
  `0009_search.sql` (the search index, v0.0.4), `0010_deletes.sql` (the tombstones
  of deleted conversations, v0.0.5), `0011_devices.sql` (the enrolled devices of
  the remote milestone), `0012_search_secure_delete.sql` (the FTS5 option
  `secure-delete` of the search index), `0013_receipts_seq.sql` (the index of the
  receipts by their sequence number, for the steps of a delete), `0014_waits.sql`
  (`approvals.local_only`, `conversations.attention` and the `waits` projection,
  v0.0.12), `0015_attachments.sql` (the `attachments` projection, v0.0.13) and
  `0016_device_push.sql` (the push tokens, v0.0.13). Each step has a flag that says whether it
  changes a projection. The first start of an efrd with such a migration rebuilds the
  projections from the log once, after the backup copy: about 3 s for 100,000 events in
  a debug build, and 7.4 s for 500,000 events on a busy machine (the bench
  `bench_perf_rebuild`, budget 10 s). `0014_waits.sql` has the flag and no backfill
  SQL: the rebuild fills the new columns and the new table, so the migrated database
  equals a rebuilt one.
  `0009_search.sql`, `0010_deletes.sql`, `0011_devices.sql`,
  `0012_search_secure_delete.sql`, `0013_receipts_seq.sql`, `0015_attachments.sql` and
  `0016_device_push.sql` have no flag, so they rebuild nothing. No event before
  v0.0.13 holds an attachment, so the new `attachments` table is right when it is
  empty.
- `0009_search.sql` creates the search tables empty, with the cursor at 0. After the
  start, efrd's indexer fills them in the background from the log (the backfill): it
  reads a page of at most 32 texts, 32 KiB of text or 20,000 events, cleans and
  redacts it, and writes it with one short writer job. After each page it waits 4
  times the time of the job, at least 10 ms, so the backfill takes at most a fifth of
  the writer; while a turn runs, it writes at most one page per second. During the
  wait it already reads and cleans the next page. When a round wrote more than one
  page, it then merges the index's segments in steps at the same duty, until a step
  does no work. A store of 20,000 turns takes about two minutes. Until the
  backfill ends, a search finds fewer conversations and says how far the index is.
  After the commit of a search job, when the write-ahead log holds 500 frames or
  more that no checkpoint copied, the job runs SQLite's passive checkpoint. When that
  checkpoint copied every frame, the job also writes one frame at once, so it starts
  the log again and syncs its header itself; the next turn's commit does not pay that
  sync. A turn's commit runs a checkpoint at 1,000 frames, as before; beside the
  indexer it seldom reaches that.
- The index only grows. It takes at most 10 MB per 1,000 turns of the bench corpus
  (whose text has long answers and heredocs), so at 20 turns a day about 73 MB a year.
  The file never gets smaller (no `auto_vacuum`), and each backup of `backups/` before
  a migration holds the index too. A change of what the redaction replaces increases
  `REDACTION_VERSION` (efr-conversation), and the next start empties the index and
  builds it again from the start of the log: a full backfill. The free pages of the
  old index are used again.
- A migration never edits an earlier file. New columns use `ALTER TABLE ... ADD COLUMN`
  with a default so old projections keep reading.
- Tests call `Migrations::validate()` and migrate a copy of every fixture database in
  `crates/efr-store/fixtures/db/`.

## Recording format

Each PTY's output is appended to segment files where the byte offset is the stream
sequence. Every chunk has a 16-byte header with a kind and a timestamp, followed by its
bytes: kind 1 holds raw output bytes, kind 2 holds a new size of the PTY (columns and
rows) at the offset of the next output byte, and takes no stream bytes. A recording
from before kind 2 reads as before. A segment rotates at 8 MiB; a segment that holds
sizes alone never rotates. `pty.attach(since_seq)` and the shell tool's output slices
read through `efr_store::recording::read_range(pty_id, start, end)`. Shell marks carry
recording offsets, so the output of one command is the range between its OSC 133 `C`
and `D` marks.

A recording is a resume buffer and a record of recent output, not a permanent record.
When the collector deleted the first segments of a PTY, a read reports a later start
(`RecordedRange::start`): the offset of the first segment that is left, or for a
recording that went whole, the offset after its last byte. `pty.attach` with an older
`since_seq` then starts with a screen snapshot for a running shell, and replays only
what is left for an exited one.
