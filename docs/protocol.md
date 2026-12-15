# Protocol

This page describes the protocol between the efr clients and efrd. It holds a short
summary and the changelog of the protocol. The types and the frozen fixtures are in
`crates/efr-protocol`.

The command `cargo xtask protocol-docs` does not write this page yet, so you edit the
page by hand. Add a line to the changelog below for each change of the protocol.

## Summary

- Transport: a Unix socket at `$XDG_RUNTIME_DIR/efr/daemon.sock`. Each frame is a
  4-byte big-endian length followed by one JSON object, at most 16 MiB. A phone uses
  the tailnet WebSocket of efrd instead, with one JSON frame per text message (see
  "Remote devices").
- Client frames: `{id, method, params}` and `{cancel: id}`. Server frames:
  `{id, item}`, `{id, end}`, `{id, error}`, and `{ack: id}` on streams that ask for it.
- `hello` comes first; both sides send `PROTOCOL_VERSION`, and a mismatch fails with
  `ProtocolMismatch` before any method runs. Additive changes do not bump the version.
- A client may show a path below `paths.scratch_root/<name>/` of the `hello` result
  as `$SCRATCH/...` when `efr_protocol::scratch_name_is_of(name, conversation_id)`
  holds for the conversation of the path. The rule reads only the end of the name: a
  dash and the last 8, 12 or 32 hex digits of the id, or the whole id and `-2` to `-9`.
- A new value of an enum that a released client decodes is not additive. The 0.0.10
  and 0.0.11 apps decode `status` of a conversation with a closed list, and one row
  with a value that they do not know fails the whole list. So a new state travels in a
  new optional member, such as `attention`. An enum that has the value `unknown` reads
  each new value as `unknown`, and the app's generator gives such an enum
  `.catch("unknown")`. `app/src/lib/protocol/frozen/v0.0.11/` holds the decoder of the
  0.0.11 app, and a test reads the fixtures that an old app can get with it.
- The frozen fixtures in `crates/efr-protocol/fixtures/v1/` are compared byte for byte.
  To change one, change its sample in `crates/efr-protocol/src/fixtures_check.rs`,
  rewrite the files with the ignored test `fixtures_check::tests::bless_fixtures` (the
  README of efr-protocol gives the command) and add a line to the changelog below.
- `docs/protocol.schema.json` holds every type of the protocol in the form that a code
  generator reads (JSON Schema draft 2020-12, a root and `$defs`). The phone app makes
  its TypeScript types from it. `cargo xtask protocol-schema` writes it, and
  `just tidy` fails when it is not current. Do not edit it by hand.

## Text offsets

Every offset into text counts bytes of UTF-8. This applies to `offset` in
`assistant_message_updated`, to `offset` in the `text` and `reasoning` drafts, and to
`text_bytes` in the `live` member of a snapshot. An offset is not a count of characters
and not a count of UTF-16 units. A JavaScript client must compare an offset with the
UTF-8 length of its text, never with `text.length`. For example, `größe` is 5
characters, 5 UTF-16 units and 7 bytes of UTF-8; `🙂` is 1 character, 2 UTF-16 units and
4 bytes.

The `index` of a message counts the assistant messages of the turn that have text, from
0. A model answer without text gets no index. Drafts, `assistant_message_updated` and
`assistant_message_completed` use the same `index`.

## Remote devices

A phone connects to the tailnet listener of efrd. The listener treats every connection
as the `phone` origin. Before the proof, the connection may call only `hello`,
`device.enroll` and `device.prove`.

The tailnet WebSocket:

- The URL is `ws://<tailnet IPv4>:<port>/`, with the address and the port of the QR
  payload. efrd listens only on that address, and only with `[remote] enabled`. The
  `f` member of the payload gives the MagicDNS name for display only: a client never
  dials it.
- Before efrd reads a byte, it asks tailscaled who the peer is. It closes the
  connection at once for this machine itself, a tagged node, a node that another
  tailnet shares, a node of another user and a peer that tailscaled does not know.
  It also closes it, with no question to tailscaled, for a peer whose address is not
  in 100.64.0.0/10 or fd7a:115c:a1e0::/48, such as a host behind a subnet route.
- The opening handshake is `GET /` over HTTP/1.1, version 13, with no query, no
  subprotocol and no extension (no permessage-deflate). The `Origin` header must be
  absent, or exactly `http://<tailnet IPv4>:<port>`. Every other request gets a plain HTTP error and no upgrade.
- Each text message holds one JSON frame, the same frames as on the Unix socket,
  without the length prefix. A client message is at most 1 MiB, a server message at
  most 16 MiB. A binary message, a fragmented message and an unmasked client frame
  close the connection.
- efrd sends a ping every 25 s and closes the connection with 1001 when two pings
  wait for their pong. A client that cannot see pongs, such as JavaScript, can send a
  second `hello` as a probe: efrd answers it with `conflict`, and it is not a failed
  proof.
- A revoke, a change of the tailnet and the shutdown of efrd close the connection
  with 1001, and the frames that wait are dropped.

Pairing:

1. `efr device add` calls `device.pair_start` on the Unix socket. The first item,
   `started`, holds the QR payload. Its text is an `efr://pair` URL (see below).
2. The phone scans the code, connects, and calls `hello`. It stops when the `daemon_id`
   or the `protocol` of the result is not the one it expects.
3. The phone calls `device.enroll` with the token, its name and its public key. efrd
   sends the item `pending` with the facts of the phone to the terminal.
4. The user compares the facts and answers. `efr` calls `device.pair_confirm`. The
   stream then sends `paired` or `ended` and ends. The `device.enroll` request gets its
   result after the answer.

Rules of efrd for a pairing:

- The token has 144 random bits. efrd keeps only its SHA-256, and only in memory: a
  restart of efrd ends every pairing. The token is good for one `device.enroll` and for
  5 minutes. At most 4 pairings are open at one time.
- A wrong token is `unauthorized`. While a pairing waits for a phone, efrd counts the
  wrong tokens. After 5 of them, the next one ends each pairing that waits for a phone
  with `attempts`. A pairing that opens while no other one waits for a phone starts
  the count from zero.
- A public key that is not a point of the P-256 curve is `invalid`, and the token
  stays good.
- A key that a device holds that is not revoked is `conflict`, and the token stays
  good, so the phone can make a new key and try again.
- After the phone enrolled, the terminal has until the token expires to answer, but
  at least 2 minutes. When the phone closes its request before the answer, the pairing
  ends with `expired`.
- A cancel of `device.pair_start`, or a closed connection, ends the pairing. A phone
  that waits for the answer then gets `forbidden`.

The key fingerprint of `pending` and of `device.list` is `SHA256:` and the first 8
bytes of the SHA-256 of the 65 bytes of the key, in lowercase hex. For the key `04`,
then the bytes `01` to `40` (hex), it is `SHA256:0ed3a6ab957ff6f5`. The phone shows the
same text, so the user can compare the two.

The QR payload is `efr://pair?v=1&d=<daemon_id>&h=<tailnet IPv4>&p=<port>&f=<fqdn>&t=<token>`.
The members come in this order. `f` is absent when efrd has no MagicDNS name. Each
value is percent-encoded: every byte that is not an ASCII letter, a digit, `-`, `.`,
`_` or `~` becomes `%` and two uppercase hex digits. The fixture `pairing_qr_url.json`
holds a payload and its URL.

Proof: the `hello` result of a remote connection has `challenge` and `prove`
(`peer_node`, `daemon_node`, `daemon_tailnet`). The device signs this message with its
P-256 key (ECDSA with SHA-256, the signature in DER) and sends it with `device.prove`.
The message is seven fields in this order:

1. the domain tag `efr-device-prove-v1`,
2. `challenge`, the string as efrd sent it,
3. `daemon_id`,
4. `protocol`, in decimal, such as `1`,
5. `device_id`,
6. `prove.peer_node`,
7. `prove.daemon_tailnet`.

Each field is its UTF-8 text after its length in bytes as a 4-byte big-endian number.
An id is its lowercase hyphenated form. The fixture `device_prove_message.json` holds a
set of inputs and the message in hex. A client in another language must give exactly
these bytes.

The answers of the tailnet listener:

- The `hello` result has empty `paths`, and efrd ignores the `tty` of the hello: a
  remote device sits at no terminal of the computer.
- Before the proof, every method except `hello`, `device.enroll` and `device.prove` is
  `unauthorized`. After it, the connection holds the `scopes` of the result: those of
  the device that a phone may hold, never `admin` or `terminal`.
- A wrong signature, an unknown or revoked device, or a device of another Tailscale
  user or tailnet gives `unauthorized`, always with the same message.
- A device that paired from another Tailscale node gives `unauthorized` with `data`
  `{"re_pair": true, "device_id": ...}`. Tailscale was installed again on the phone,
  and the phone must pair again. efrd sends it only after a valid signature.
- After three refusals of `device.prove`, efrd closes the connection. A second proof on
  one connection is `conflict`.
- `busy` with `data` `{"starting": true, "retry_after_secs": n}`: efrd cannot check the
  device now. Try again after `n` seconds.
- The Unix socket refuses `device.enroll` and `device.prove` with `forbidden`.

What a phone may do after the proof, whatever its scopes say:

- A `prompt.send` from a phone runs with a `mode` of at most `auto`, and as
  `cautious` when its `settings` name no `mode`.
- A `turn.interrupt` from a phone with `resend_steers` and no `resend_as` sends the
  steers again with the settings of the interrupted turn's prompt, but without its
  `mode`. So the new prompt runs as `cautious`, also after an `auto` turn.
- `sandbox.surface_respond` from a phone is `forbidden` with `keep: true`. The
  question stays open for the user's terminal. `keep: false` (Leave) is allowed.
- A `prompt.send` from a phone whose `context` names a `tty` is `invalid`.
- `approval.respond` is `forbidden` for a question with `local_only`, and for every
  `allow_always` answer. The question stays open for the user's terminal.
- `input.respond` and `turn.undo` are `forbidden`.
- `question.respond` is allowed: a phone holds `operate`, and an answer to the model's
  question approves nothing.
- A phone never holds the `admin` or the `terminal` scope.

## Changelog

No protocol version has shipped yet.

- Before version 1 ships: `assistant_message_updated` carries `offset` and `delta`, the
  text added since the previous update, instead of `text`, the whole message so far,
  which made the event log grow with the square of an answer's length.
- Before version 1 ships: answers to a running command that waits for input. New event
  kind `tool_call_input_changed` with `input` (`none`, `visible` or `hidden`), new
  method `input.respond` (scope `terminal`, no command id) whose `text` is a plain
  string, and a new optional `answers_input` flag on `conversation.subscribe`, false
  when absent. The `conversation_subscribe_params.json` fixture now sets it.
- Before version 1 ships: turn settings. New wire enum `mode` (`manual`, `cautious`,
  `auto`). `prompt.send` and the `prompt_queued` event carry an optional `settings`
  object with an optional `mode`, `model` and `effort`, where the effort is a plain
  string; absent means none. The `turn_started` event and the `prompt.send` result carry
  an optional `settings` object with the effective `mode`, `model` and optional
  `effort`, and an `overridden` object whose `mode`, `model` and `effort` flags say which
  values came from the prompt; absent means not recorded, as in turns from before. The
  fixtures `prompt_send_params.json`, `prompt_send_result.json`,
  `events/prompt_queued.json` and `events/turn_started.json` now set them, and the new
  `modes.json` freezes every mode.
- Before version 1 ships: new method `models.list` (scope `read`, no params) whose
  result lists `models`, each with its `id`, its `efforts` (plain strings), an optional
  `default_effort`, a `default` flag for the model that a turn uses when the prompt
  names none, and its `source` (`builtin` or `config`). New fixtures
  `models_list_params.json` and `models_list_result.json`.
- Before version 1 ships: new method `admin.config_reload` (scope `admin`, no params)
  whose result says whether the config was `applied`, and carries an optional `error`
  (`message`, optional `line`, `column` and dotted `key`) and the `restart_needed` keys,
  absent when empty. New fixtures `admin_config_reload_params.json` and
  `admin_config_reload_result.json`.
- Before version 1 ships: the `admin.status` result gains an optional `roots` object
  (`config`, `data`, `state` and `runtime`, each a `path` and a `source`:
  `dir_variable`, `efr_home`, `xdg` or `run_user`) and an optional `config` object (the
  `path` of `config.toml`, whether it `exists`, an optional `symlink_target`, the
  optional `reload_error` of the last reload in the form of the `admin.config_reload`
  error, and the `restart_needed` keys, absent when empty). Absent means not reported,
  as from an earlier daemon. The `admin_status_result.json` fixture now sets both.
- Before version 1 ships: the daemon applies turn settings and answers `models.list`.
  The `turn_started` event and the `prompt.send` result now always carry `settings`; a
  turn from a remote origin records a `mode` of at most `cautious`. A `prompt.send`
  whose `settings.model` is not in `models.list`, or whose effort (its own or the
  config's) is not one of the model's `efforts`, fails with `invalid` and `data`
  `{setting, value, choices}`, plus `model` for an effort; a turn whose settings no
  longer fit when it starts ends with `turn_failed` and the same error body. No wire
  type changed.
- Before version 1 ships: the daemon answers `admin.config_reload` (it reloads at once and
  reports the outcome), and the `admin.status` result now always carries `roots` and
  `config`. No wire type changed.
- Before version 1 ships: a restart no longer holds queued prompts. At the next start
  the daemon records each prompt that waited, and each one an earlier daemon held, as
  not run with `turn_cancelled` (no `turn_started` before it), and writes a notice to
  its terminal that names it and says to send it again; nothing runs it later.
  `prompt_held` stays in the protocol for older logs, and no daemon writes it any more.
  No wire type changed.
- Before version 1 ships: answers at the edges. The `tool_call_input_changed` event
  gains an optional `looks_secret` flag, false when absent: a `visible` wait whose
  prompt line looks like a password prompt while the terminal is not in line mode, as
  behind a relay such as `sudo`'s own pty, `ssh` or `docker exec`; a client hides what
  the user types and still sends a visible answer. `input.respond` gains an optional
  `manual` flag, false when absent: an answer that the user chose to type for a
  command that reported no wait, which the daemon takes while that call's command runs
  and a job of it holds the terminal, without the check against a reported wait and
  its kind. An answer after the call's `tool_call_completed` gets `not_found`. The
  fixtures `events/tool_call_input_changed.json` (now a `visible` wait that looks
  secret) and `input_respond_params.json` (now a manual visible answer) set the new
  flags.
- Before version 1 ships: the project registry. New wire type `project_info` (`id`,
  `root` and an optional `name`). New method `projects.list` (scope `read`, no params)
  whose result carries the registry `file` and its `projects`. New methods
  `admin.project_add` (scope `admin`; params `path`, an optional `name` and a
  `git_root` flag, false when absent) and `admin.project_remove` (scope `admin`; params
  `path`), whose results carry the `project`, the `file` that was written and the
  `reload` that followed, in the form of the `admin.config_reload` result. A broken
  file or project is `invalid`, a second registration or a file that changed during the
  write is `conflict`, and a root that no project has is `not_found`. New fixtures
  `projects_list_params.json`, `projects_list_result.json`,
  `admin_project_add_params.json`, `admin_project_add_result.json`,
  `admin_project_remove_params.json` and `admin_project_remove_result.json`.
- Before version 1 ships: the `tool_call_started` event gains an optional
  `manual_input` flag, false when absent: the call takes an input that the user chooses
  to type while it reports no wait (`input.respond` with `manual`). A client offers such
  an input only for a call with the flag. A `shell` call has it unless its command types
  into a shell that reads command lines (`nested_shell`, or a command that starts a
  shell or a REPL), and the daemon now refuses a manual answer for such a call with
  `conflict`, and for a job in the foreground that its last look at the command did not
  see. The `events/tool_call_started.json` fixture now sets the flag.
- Before version 1 ships: the `approval_requested` event gains an optional
  `interactive` flag, false when absent: the call may wait for input at the terminal,
  such as a `sudo` password. A client whose user approves such a call with a key may
  keep the keys typed while it runs, for the answer it asks for. The
  `events/approval_requested.json` fixture now sets the flag.
- Before version 1 ships: the wire types of the `auto` sandbox (phase 1). New wire
  types `launch` (`direct`, `contained` with optional `grants`, `unsandboxed`),
  `grant` (`write`, `host`, `open_network`, `socket`, `bus`, `device`, `unmask`),
  `exit_kind` (17 kinds, frozen in `exit_kinds.json`), `exit_source`, `needs`,
  `exit_info`, `mode_fallback`, `sandbox_status`, `sandbox_check`, `sandbox_paths`,
  `sandbox_summary`, `blocked`, `surface_change`, `reported_file`, `question_id`, and
  the classifier's `exit_record` with its facts and `judgement`. `turn_started`
  settings gain an optional `fallback` (`asked` and `reason`). `tool_call_started`
  gains an optional `launch`, `tool_call_completed` an optional `sandbox` summary
  (names only), and `approval_requested` an optional `exit`. Absent means not
  reported, as before. New event kinds `exit_requested`, `exit_judged`,
  `sandbox_surface_changed`, `surface_question_requested`,
  `surface_question_answered`, `turn_surface_report` and `sandbox_unavailable`. New
  methods `sandbox.explain` (scope `read`; params `path` and an optional `cwd`),
  `sandbox.surface_respond` (scope `approve`, a write with a `command_id`; params
  `conversation_id`, `question_id` and `keep`) and `admin.sandbox_check` (scope
  `admin`, no params). The `admin.status` result gains an optional `sandbox` status
  and optional `sandbox_paths`. The daemon answers the three new methods from phase 1;
  `sandbox.explain` needs only the `read` scope.
  The fixtures `admin_status_result.json`, `events/turn_started.json`,
  `events/tool_call_started.json`, `events/tool_call_completed.json` and
  `events/approval_requested.json` now set the new members; `exit_kinds.json`,
  `grants.json` and `launches.json` freeze the new closed sets.
- Before version 1 ships: `sandbox_summary` gains an optional `survivors` list, empty
  when absent: the programs of an approved exit's descendants that efr could not end,
  such as a process that `sudo` left running as root. The daemon then closes the
  conversation's hidden shell, and the next call starts a new one. The
  `events/tool_call_completed.json` fixture now sets the list.
- Before version 1 ships: `sandbox_summary` gains an optional `setup_error`: why the
  sandbox could not start, such as bubblewrap's setup message. The command did not run,
  and the daemon checks the sandbox again. A client shows it on its own line. The
  `events/tool_call_completed.json` fixture now sets it.
- Before version 1 ships: the `tool_call_completed` event gains an optional `refusal`:
  why efr refused the call before it ran, in a few words, such as `efr's config
  (floor)`. It is absent for a call that ran and for one that the user denied. A client
  shows it in place of a plain "failed". The `events/tool_call_completed.json` fixture
  now sets it.
- Version 1, additive: drafts. `conversation.subscribe` takes an optional `drafts`
  flag, false when absent. With it, the stream also carries items of the new kind
  `draft` (`turn_id`, `after_seq`, and a `draft` object): what a running turn got from
  the model before the event log has it. The `draft` object is `text` (`index`,
  `offset`, `delta`, as in `assistant_message_updated`), `reasoning` (`offset` in the
  reasoning of the turn, `delta`, an optional `title`) or `tool_input` (`call`, the
  position of the call in the answer, `tool`, and `bytes` of input so far). `after_seq`
  is the last event that the turn recorded before the draft. A draft has no sequence
  number of its own, the daemon never stores it, drops it when the queue of the
  subscriber is full (a later entry, `drafts_coalesced`, replaces this: the daemon
  merges the drafts that wait), and never closes a subscription for it. A client without the
  flag gets no drafts. The `conversation_subscribe_params.json` fixture now sets the
  flag; the new `conversation_subscribe_item_draft.json` and `draft_parts.json` freeze
  the item and every kind of part.
- Version 1, additive: what the agent changed in files. New types `file_change`
  (`path` as a client shows it: relative to the turn's project root, under `$SCRATCH/`,
  under `~/` or absolute; `kind`, one of `added`, `modified`, `deleted` and `renamed`;
  an optional `from` for a rename; `added` and `removed` line counts; `binary`, false
  when absent) and `file_changes` (`files`, at most 50 and sorted by path, `more`, the
  files left out, and the `added` and `removed` totals). The `tool_call_completed`
  event gains an optional `changes` (a file tool's write, or what changed while a
  `shell` call ran in the turn's project, `$SCRATCH` and, in `auto`, the projects that
  the line names, also a file that another conversation or the user changed then)
  and an optional `diff` (the unified diff of a file tool's write, at most 2000 lines
  and then `... N more lines`). The `turn_completed` event gains an optional `changes`:
  the turn's first snapshot against its last, with the same caveat. New method `conversation.diff` (scope
  `read`, no command id) with an optional `conversation_id` (absent: the conversation
  of the named turn, else the active conversation of the hello's terminal), an
  optional `turn_id` (absent: the newest turn of the conversation that started and
  ended, not a cancelled one) and a `stat`
  flag, false when absent; its result has the `turn_id`,
  the `changes` and, without `stat`, the unified `diff`, at most 20000 lines, where a
  changed ignored file such as `.env` has only a line `<path>: ignored file, content
  not shown`. The
  fixtures `events/tool_call_completed.json` and `events/turn_completed.json` now set
  the new members; `conversation_diff_params.json` and `conversation_diff_result.json`
  are new.
- Version 1, additive: steer, queue and withdraw from the input row of a turn.
  `turn.steer` takes an optional `if_late` object, absent by default: `{kind: "queue"}`
  with an optional `context`, `last_command` and `settings`, as in `prompt.send`. A
  steer is late when the turn makes no more model calls: the model answered without a
  tool call, an interrupt was requested, `turn_id` names a turn that does not run, or
  no turn runs. Without `if_late` a late steer gets `conflict`, as before. With it, the
  daemon records `prompt_queued` (with the steer's `command_id`) instead of
  `turn_steered`, and the result has `queued: true`, the new `turn_id` and the `seq` of
  `prompt_queued`. A late steer is never recorded as `turn_steered`. The `turn.steer`
  result gains `queued`, false when absent. New event kind `steering_delivered`
  (`turn_id` and the `steers`, the seqs of the `turn_steered` events that a model call
  read). New method `prompt.withdraw` (scope `operate`, a write with a `command_id`;
  params `conversation_id` and a `target`: `{kind: "turn", turn_id}` or
  `{kind: "newest_from_tty", tty}`) whose result has the `withdrawn` prompt (`turn_id`,
  `seq` of the event, `text`); a prompt that started gets `conflict`, and a target
  without a waiting prompt gets `not_found`. New event kind `prompt_withdrawn`
  (`turn_id`, `origin`), the last event of a turn that never started. `turn.interrupt`
  takes optional `resend_steers` (seqs of unread `turn_steered` events to send again
  as one prompt that runs next), `resend_as` (`{kind: "queue"}` with the `context`,
  `last_command` and `settings` of that prompt, as in `if_late`; absent: those of the
  interrupted turn, without its `mode` for a phone), `withdraw_steers` (seqs of unread `turn_steered` events to take
  back) and `withdraw` (turns of queued prompts to withdraw), all done in the step
  that records `turn_interrupt_requested`; its result gains an optional `resent`
  (`turn_id`, `seq`, `steers`), `withdrawn` and `withdrawn_steers` (`seq`, `text`),
  absent when empty. New event kind `steering_withdrawn` (`turn_id`, `steers`,
  `origin`): steers taken back that no model call read.
  The `prompt_queued` event gains `steers`, absent when empty: the steers whose text it
  carries. The fixtures `turn_steer_params.json`, `turn_steer_result.json`,
  `turn_interrupt_params.json`, `turn_interrupt_result.json` and
  `events/prompt_queued.json` now set the new members; `prompt_withdraw_params.json`,
  `prompt_withdraw_result.json`, `events/steering_delivered.json`,
  `events/steering_withdrawn.json`, `events/prompt_withdrawn.json` and
  `withdraw_targets.json` are new.
- Version 1, additive: freeform tools, whose input is plain text, such as the patch
  of `apply_patch`. The `tool_call_started` event gains an optional `freeform` flag,
  false when absent. With the flag, `input` is a JSON string that holds the text as
  the model wrote it. Without it, `input` is the JSON that the model wrote, as before
  (or a JSON string with arguments that were not JSON). A client shows a freeform
  input as text. The `tool_input` draft part counts the bytes of that text in
  `bytes`. The new fixture `events/tool_call_started_freeform.json` sets the flag;
  `events/tool_call_started.json` does not change.
- Version 1, additive: a file tool's call can change several files. The `changes` of
  `tool_call_completed` list every file of an `apply_patch` call, with `deleted` for
  a deleted file and `renamed` (and `from`) for a moved one. Its `diff` holds the diff
  of each file in the order the call changed them, one after the other, each with its
  two header lines (`+++ /dev/null` for a deleted file), together at most 2000 lines.
  No member and no fixture changes.
- Version 1, additive: the context window and its compaction. `usage` gains optional
  `cached_input_tokens` and `reasoning_tokens` (sums over the turn's model calls,
  parts of `input_tokens` and `output_tokens`) and `context_tokens` (the last model
  call's input plus its output), each absent when zero. `turn_failed` and
  `turn_interrupted` gain an optional `usage`. `turn_completed`, `turn_failed` and
  `turn_interrupted` gain an optional `context` (`tokens`, `limit`, `window`): how
  full the model's context was at the end, where `limit` is the point that a client
  shows as 100%. A model of `models.list` gains an optional `context_window`. New draft
  parts `context` (the same three members, before and after each model call) and
  `compacting` (`trigger`). New event kind `conversation_compacted` (`compaction_id`,
  optional `turn_id`, `trigger`: `auto`, `manual` or `overflow`, optional `focus`,
  `model`, `window`, `limit`, `tokens_before`, `tokens_after`, `through_turn`,
  optional `through_message`, `kept_turns`, optional `pruned_outputs`,
  `pruned_tokens`, `omitted_turns` and `omitted_messages` (what the summary never
  saw, absent when zero), `summary` and `usage`). New method `conversation.compact` (scope
  `operate`, a command id, `conversation_id`, optional `focus`) whose result has the
  `seq` of the event and the `compaction`. The fixtures `draft_parts.json`,
  `models_list_result.json`, `events/turn_completed.json`, `events/turn_failed.json`
  and `events/turn_interrupted.json` now set the new members;
  `conversation_compact_params.json`, `conversation_compact_result.json` and
  `events/conversation_compacted.json` are new.
- Version 1, additive: the model catalog comes from the provider's backend. A model of
  `models.list` gains an optional `max_context_window` (the largest window that
  `[openai] models` can set) and `prefer_websockets` (false when absent), and its
  `context_window` is the window that efrd uses. The source `builtin` now means the
  provider's catalog. The result of `models.list` and of `admin.status` gains an
  optional `catalog` (`origin`: `backend`, `cache` or `builtin`, and an optional
  `fetched_at`). The fixtures `models_list_result.json` and `admin_status_result.json`
  now set the new members.
- Version 1, additive: cache writes. `usage` gains optional `cache_write_tokens` (the
  part of `input_tokens` that the provider wrote to its prompt cache) and
  `cache_write_1h_tokens` (the part of `cache_write_tokens` written with a time to live
  of one hour), both sums over the turn's model calls and absent when zero. For every
  provider, `cached_input_tokens` and the two write counts are parts of `input_tokens`.
  The fixtures `events/turn_completed.json`, `events/conversation_compacted.json` and
  `conversation_compact_result.json` now set them.
- Version 1, additive: the stored fresh context block. `Compaction` (in
  `conversation_compacted` and in the result of `conversation.compact`) gains an
  optional `fresh`: the fresh context block that every request after a compaction with
  a summary sends before the summary, as efrd read it when the compaction ended. It is
  absent for a compaction without a summary and for one from before the field. The
  fixtures `events/conversation_compacted.json` and `conversation_compact_result.json`
  now set it.
- Version 1, additive: logins with an API key. New method `admin.login_api_key` (scope
  `admin`, unary, no command id) with `provider` (`openai-api` or `anthropic-api`),
  `key` (a plain string that the daemon never logs) and `check` (true when absent),
  whose result has the `provider`, the `key_hint` (the known prefix and the last four
  characters of the key, such as `sk-ant-...a1b2`), `checked` (false when the check was
  skipped) and `active` (true when the provider is the one of new conversations). New
  method `admin.logout` (scope `admin`, unary, no command id) with `provider`, whose
  result has the `provider` and `logged_out` (false when nothing was stored). A
  provider of the `admin.status` result gains `active` (false when absent), an optional
  `login` (`subscription` or `api_key`) and an optional `key_hint`, and the daemon now
  lists `anthropic-api` too. New fixtures `admin_login_api_key_params.json`,
  `admin_login_api_key_result.json`, `admin_logout_params.json` and
  `admin_logout_result.json`; `admin_status_result.json` now sets the new members.
- Version 1, additive: the catalog of each provider. The `catalog` of the `models.list`
  and `admin.status` results gains an optional `provider`, the provider whose catalog
  it is, absent from an earlier daemon. `origin` gains `missing`: no list yet, because
  no fetch worked, no cache is on disk and the provider has no list built into efr
  (`anthropic-api`). The fixtures `models_list_result.json` and
  `admin_status_result.json` now set `provider`.
- Version 1, additive: refused keys and logouts. A provider of the `admin.status`
  result gains an optional `key_refused_at`: when the provider last refused its stored
  API key (a 401 on a model call or on the fetch of the model list). It is absent while
  the key works, after a new login and from an earlier daemon. The result of
  `admin.logout` gains `active` (false when absent): true when the provider is the one
  of new conversations, whose turns fail until a new login. New event kind
  `logout_completed` with the `provider` only; it belongs to no conversation, like
  `login_completed`. New fixture `events/logout_completed.json`;
  `admin_status_result.json` and `admin_logout_result.json` now set the new members.
- Version 1, additive: the classifier, presence, cache deletes and floor file backups of
  the auto mode (phase A). New event kinds `exit_review_started` (`turn_id`, `call_id`,
  `kinds`), `classifier_paused` (`turn_id`, `reason`: `in_a_row` or `per_turn`,
  `denials`), `presence_changed` (`conversation_id`, `presence`: `present` or `away`,
  `source`: `input`, `user` or `timeout`; it belongs to no turn),
  `cache_delete_applied` (`turn_id`, `call_id`, `paths`, `freed_bytes`) and
  `home_file_changed` (`turn_id`, `call_id`, `path`, `floor`, optional `covered` and
  `backup`). `approval_expired` gains `away` (false when absent). `exit_judged` gains an
  optional `chain_step` (`classifier_model`, `turn_model` or `user`) and `skipped` (the
  models that the chain skipped, absent when none), and its `judge` can be
  `presence_expired`. In the exit record, `action` gains an optional `edit` (the payload
  of a file tool edit of a floor file, at most 8 KiB), a target gains
  `backup_before_write` and `masked` (a path that the sandbox hides, such as a
  credential store; both false when absent), `facts` gains `denials_in_a_row` and
  `denials_this_turn` (0 when absent), and a target's `class` can be `cache`,
  `build_output` or `trash`. An exit's `source` can be `cache_delete`: a delete in a
  real cache that a contained call made. The `sandbox` of `tool_call_completed` gains
  `cache_deletes` and `cache_deletes_more`, absent when none. New fixtures
  `events/exit_review_started.json`, `events/classifier_paused.json`,
  `events/presence_changed.json`, `events/cache_delete_applied.json`,
  `events/home_file_changed.json` and `events/exit_requested_floor_edit.json`;
  `events/approval_expired.json`, `events/exit_judged.json`,
  `events/exit_requested.json` and `events/tool_call_completed.json` now set the new
  members.
- Version 1, additive: presence. New method `presence.set` (scope `operate`, unary,
  with a command id) with an optional `conversation_id` (absent: each conversation that
  had input since the daemon started) and `presence` (`present` or `away`), whose result
  has the `presence`, the `changed` conversations (absent when none changed) and the
  `seq` of the last `presence_changed` (absent when none changed). New fixtures
  `presence_set_params.json` and `presence_set_result.json`.
- Version 1, additive: desktop grants. A `grant` can be `desktop` with a `desktop`
  (`wayland`, `x11`, `hyprland`, `sway`, `i3` or `niri`): a bind of the one control
  socket of the desktop of the prompt's terminal. A `shell_context` gains an optional
  `desktop` with the optional members `wayland_display`, `display`,
  `hyprland_instance_signature`, `swaysock`, `i3sock` and `niri_socket`, the values of
  these variables in the user's shell, and `has_xauthority` (true when the shell has
  `$XAUTHORITY`, never its path; false when absent); absent when the shell has none of
  the six variables. `grants.json`
  now holds a desktop grant of each desktop, and `prompt_send_params.json`,
  `turn_steer_params.json`, `turn_interrupt_params.json` and
  `events/prompt_queued.json` now set `desktop`.
- Version 1, additive: why a turn stopped. `turn_completed` gains an optional `stop`
  with a `reason` (`end_turn`, `max_tokens`, `refusal`, `content_filter` or
  `pause_turn`) and `empty` (false when absent): the last model call gave no text and
  no tool call. It is absent for a normal answer and in turns recorded before it.
  `events/turn_completed.json` now sets it.
- Version 1, additive: labels of exits and changed files. In the exit record, `facts`
  gains `outside_commands` (the commands of an `outside` exit that run outside the
  sandbox, absent when none) and `desktop_read` (a desktop command that only reads
  the desktop's state or reloads its config; false when absent). `home_file_changed`
  gains an optional `real`: the real file when `path` reaches it through a link.
  `events/exit_requested.json` and `events/home_file_changed.json` now set the new
  members.
- Version 1, additive: undo of a turn (phase B). New method `turn.undo` (scope
  `operate`, unary, with a command id) with an optional `conversation_id` and
  `turn_id` and the flags `dry_run`, `force`, `redo` and `list` (false when absent).
  Its result has the `conversation_id`, the optional `turn_id`, `title`, `undo_id` and
  `trash`, the flags `applied`, `stopped` (a write failed after the undo changed
  files) and `resumed`, and the lists `entries` (each with an
  `action`: `restore`, `trash`, `delete`, `skip`, `not_covered` or `command`, a `path`
  and an optional `reason`), `entries_more`, `refs` (each with `root`, `name` and the
  optional `from`, `to`, `applied` and `reason`), `notes` and `turns` (with `list`: each
  with `turn_id` and the optional `title`, `auto`, `undone`, `stopped` and `ended`),
  each absent when empty. A refusal is a `conflict` error whose `data` holds the
  refusal as `refused` (`{"kind": "off"}` until undo comes); `undo_refusals.json`
  freezes its forms. New event kinds `snapshot_taken` (`turn_id`, `root`, `phase`: `pre` or
  `post`, `commit`, `files`, `skipped`, `ms`) and `undo_applied` (`conversation_id`,
  `undone_turn_id`, `undo_id`, `redo`, `origin`, `restored`, `trashed`, `deleted`,
  `conflicts`, `not_covered`, optional `refs` and `trash`, and `stopped`, false when
  absent; it belongs to no turn).
  `turn_completed`, `turn_failed` and `turn_interrupted` gain an optional `undo` (the
  optional `undoable`, `roots` with `shown`, `files` and `refs` (0 when absent),
  `home_files`, `not_covered`
  and `not_covered_more`), and `turn_failed` and `turn_interrupted` gain an optional
  `changes`. From phase B, `home_file_changed` has `covered` and no `backup`. New
  fixtures `turn_undo_params.json`, `turn_undo_result.json`,
  `events/snapshot_taken.json`, `events/undo_applied.json`, `undo_actions.json`,
  `undo_reasons.json` and `undo_refusals.json`; `events/turn_completed.json`,
  `events/turn_failed.json` and `events/turn_interrupted.json` now set the new members.
- Version 1, additive: background jobs (phase C). New wire types: `job_id` (a string
  `j1`, `j2`, ... per conversation; any other string is refused), `job_state`
  (`running`, `exited`, `stopped`, `timed_out`, `failed`), `job_stop_by` (`model`,
  `user`, `time_limit`, `daemon_stop`, `daemon_restart`, `guard`), `notice_kind`
  (`exited`, `watch`) and `held_reason` (`wake_limit`, `wake_turn_job`,
  `daemon_restart`, `wakes_off`, and `not_auto`, which only older builds record). A reader takes a value of these enums that it does
  not know as `unknown`. A `job_info` has `id`, `conversation_id`, `turn_id`, `call_id`,
  `command`, `launch`, `state`, `started_at`, `ends_by`, the optional `ended_at`,
  `exit_code`, `stopped_by` and `watch` (`pattern`, `max_wakes`), `output`,
  `output_bytes` and `wakes` (0 when absent). New method `jobs.list` (scope `read`,
  unary, an optional `conversation_id`; the result's `jobs` are newest first, at most
  200, absent when none) and `jobs.stop` (scope `operate`, unary, with a command id, an
  optional `conversation_id` and a `job_id`; the result has the `job`). New event kinds
  `job_started` (`turn_id`, `call_id`, `job`, `launcher_pid`, `launcher_start`),
  `job_watch_matched` (`job_id`, `line`, `wakes_left`), `job_ended` (`job_id`, `state`,
  the optional `exit_code` and `stopped_by`, `output_bytes`, `ran_secs`, `tail`, and the
  optional `surface_changes`, `quarantined`, `survivors`, `launcher_lost` and
  `output_truncated`), `job_notice` (`conversation_id`, `turn_id`, `job_id`,
  `notice_kind`, `woke`, `source_seq`, `not_user_input`, always true, and `text`) and
  `job_notice_held` (`job_id`, `source_seq`, `reason`). `job_started` and `job_notice`
  belong to their turn; the other three belong to no turn. In the exit record, `action`
  gains `background`, `watch` and `wake_turn` (false when absent) and `max_minutes`
  (absent when the call starts no job). New fixtures `jobs_list_params.json`,
  `jobs_list_result.json`, `jobs_stop_params.json`, `jobs_stop_result.json`, the five
  `events/job_*.json`, `job_states.json`, `job_stop_causes.json`, `held_reasons.json`
  and `notice_kinds.json`; `events/exit_requested.json` now sets the new members.
- Version 1, additive: the network view (phase D1). New grant kind `net_view` (no other
  member): the call keeps the host's network namespace but can open only Unix and
  netlink sockets. A reader takes a grant kind that it does not know as `unknown`; efrd
  never sends one, and the launcher refuses a call that holds one. The sandbox status
  gains `netview` (false when absent): true when the probe's network view self-test
  passed. It also gains `netview_off` (false when absent, sent only when true): efrd
  sets it in `admin.status` and `admin.sandbox_check` when the user's
  `network.netview` is false. `grants.json` now holds `net_view` and `unknown`, `launches.json` a launch
  with `net_view`, and `admin_status_result.json` and `admin_sandbox_check_result.json`
  set `netview`.
- Version 1, additive: the proxy's refusals and status (phase D2). `block_reason` gains
  `ip_literal`, `not_tls`, `bad_request`, `limit` and `unknown`; a reader from this
  version on takes a reason that it does not know as `unknown`. An `efr` from before
  this version cannot read `ip_literal`, `not_tls`, `bad_request` or `limit`, and fails
  on the frame that holds one. A `blocked` entry gains `count` (1 when absent,
  sent only when it is not 1): how many connections the proxy refused for that host,
  port and reason. `sandbox_summary` gains `blocked_more` (0 when absent, sent only when
  it is not 0), the refusals that `blocked` leaves out (it lists at most 32), and
  `proxied` (false when absent, sent only when true): the call ran with a proxy plan.
  The `job_ended` event gains the same `blocked` list and `blocked_more`, absent when
  empty. A host fact of the exit record gains `project_remote` (false when absent): the
  host of a remote of a pinned project git dir. The sandbox status gains `proxy` (false
  when absent): true when the probe's proxy self-test passed. The new
  `block_reasons.json` freezes every reason;
  `events/tool_call_completed.json`, `events/job_ended.json`,
  `events/exit_requested.json`, `admin_status_result.json` and
  `admin_sandbox_check_result.json` now set the new members.
- Version 1, additive: the bus filter and always-allow (phase E). `approval_decision`
  gains `allow_always`: run the call and save the rule that the question offered. An
  `efr` or a daemon from before this version cannot read it; a turn that does not know
  it denies the call. The exit info of `approval_requested` gains `always` (absent when
  no rule may cover the call): the rule in words; a client offers `allow_always` only
  when it is set. New event kind `always_rule_saved` (`turn_id`, `call_id`, `outcome`),
  which belongs to its turn; `outcome` is an object tagged by `kind`: `saved` (`index`,
  `rule`), `not_saved` (`reason`: `changed`, `read_only`, `load_check`, `io`,
  `reload_timeout`) or `unknown`, and a reader takes a state or a reason that it does
  not know as `unknown`. `approval_resolved` does not change. New grant kind
  `bus_filter` (`bus`): the call's own filtered socket of that bus, a view like
  `net_view`; a reader that does not know it takes it as `unknown`, and a launcher that
  has no plan step for it refuses the call. The sandbox status gains `bus_proxy` (false
  when absent): true when efrd runs the filtered bus proxy, and `bus_proxy_off` (absent
  when the filter is on): `config`, `no_program`, `self_test`, `old_version` or
  `unknown`. `sandbox_summary` and the `job_ended` event gain `bus_refused` (absent
  when empty, at most 16 entries of `bus`, `name`, `member`, `path` and `count`, 1 when
  absent) and `bus_refused_more` (0 when absent). The new fixtures
  `approval_decisions.json`, `always_saved.json`, `not_saved_reasons.json`,
  `bus_proxy_off_reasons.json` and `events/always_rule_saved.json` freeze them;
  `grants.json`, `launches.json`, `events/approval_requested.json`,
  `events/tool_call_completed.json`, `events/job_ended.json`,
  `admin_status_result.json` and `admin_sandbox_check_result.json` now set the new
  members.
- Version 1, additive: full mode. The wire enum `mode` gains `full`, after `auto`: every
  call runs as the user with no sandbox and no question, and efr still reads each line
  for a small set of floors. An `efr` from before this version cannot read a
  `turn_started` or a `prompt.send` result with `mode: full`; `efr` and `efrd` ship
  together. New wire enum `full_refusal` (`root`, `snapshot_off`, `undo_off`,
  `no_zsh`): why the daemon refuses full mode although `permissions.allow_full` is
  true. The `judge` of `exit_judged` gains `full`: full mode let the exit run with no
  review and no question, or a question of full mode expired. `approval_requested`
  gains `expires_in_secs` (absent when the question has no fixed limit), such as 120
  for a delete that full mode guards; the target and the reason stay in `summary`. The
  `admin.status` result gains `full_mode` (absent when not reported), with `allowed`
  (`permissions.allow_full`) and `refused` (a `full_refusal`, absent when the daemon
  does not refuse it). Its `config` object gains `held` (absent when nothing is held):
  a change of `config.toml` that loosens permissions and came while full mode ran, with
  `loosens`, the config keys that loosen. A turn of a full conversation that a job
  notice starts records the fallback reason `a turn that a job notice starts runs with
  at most auto`. The new fixtures `judge_kinds.json`, `full_refusals.json` and
  `events/exit_judged_full.json` freeze them; `modes.json`,
  `events/approval_requested.json` and `admin_status_result.json` now set the new
  members.
- Before version 1 ships: each `turns` entry of a `turn.undo` result gains `full`
  (false when absent): the turn ran in full mode, and `auto` is true too then.
  `turn_undo_result.json` now sets it.
- Version 1, additive: the recent commands of a terminal. `prompt.send` and the
  `queue` object of `turn.steer` `if_late` and `turn.interrupt` `resend_as` gain
  `recent_commands` (absent when empty): the terminal's recent command lines, oldest
  first, each with `command` and the optional `status`, `cwd`, `ended_at` and
  `duration_ms`. Like `last_command`, they reach only the turn's preamble: never a
  `shell_context`, an event or the store. `prompt_send_params.json`,
  `turn_steer_params.json` and `turn_interrupt_params.json` now set them.
- Version 1, additive: `job_stop_by` gains `full_off`, before `unknown`: a call of full
  mode started the job, and a config reload turned full mode off, so efrd stopped it.
  Its notice starts no turn of its own. A reader from before reads it as `unknown`.
  `job_stop_causes.json` now lists it.
- Version 1, additive: the `facts` of an exit record gain `git_code` (absent when
  efr did not use it): for an `outside` or `upload` exit of a git or gh line, the git
  code that the line runs outside the sandbox, when it made the exit one that only the
  user may approve. It holds `checked` (false when efr could not check it) and `items`
  (absent when empty), each with `repo`, `item` (such as `hooks/pre-push` or
  `core.sshcommand`), `file` and `writable` (a contained call can write the file).
  The record keeps only the writable items, and an `item` never holds the user name
  or password of a URL in a config key.
  `events/exit_requested.json` now sets it.
- Version 1, additive: new method `conversation.context` (scope `read`, no command id)
  with `conversation_id` and an optional `model`: what fills the model's context of a
  conversation. Its result has the model and its limits (`window`, `window_known`,
  `trigger`, `hard_cap`, `auto`), the last real count `counted` (absent when no turn
  has one since the newest compaction), the `estimate` of the next request and its
  `parts` (one per kind of the new wire enum `context_part_kind`), the `largest` items,
  the `compactions` and the `cache` use of the conversation's model calls. It holds
  only sizes, counts and labels, never the text of a message. New fixtures
  `conversation_context_params.json`, `conversation_context_result.json` and
  `context_part_kinds.json`.
- Version 1, additive: `block_reason` gains `denied`, before `unknown`: the proxy
  refused a host that the deny list holds, or that efrd denies for the call because a
  file or a credential helper can give the call a token for it. Such hosts were
  `not_allowed` before. No host grant opens them. A reader from before reads it as
  `unknown`. `block_reasons.json` now lists it.
- Version 1, additive: routing by scope. `conversation_created` gains `route` (absent
  in conversations from before, and for a first prompt without a working directory):
  the scope key of its first prompt, the new wire enum `route_scope`
  (`{"kind": "project", "value": "<project id>"}` or `{"kind": "outside"}`; a kind
  that a reader does not know, with or without a value, reads as `unknown`). New event
  kind `terminal_attached` with `tty`, `route`, `shell_pid` (absent when unknown) and
  `how` (`picked_up`, `resumed`, or `unknown`): the conversation became the
  conversation of that terminal's slot for that key. A reader from before reads it as
  `unknown`. The result of `prompt.send` gains `route` (absent for a prompt with no
  terminal or with a conversation id): the `scope` of the prompt (`scope`, `name` of a
  project, `dir`: the project's root or the prompt's working directory), the
  `switch` (absent when the conversation did not change, at a terminal's first prompt
  and at `,new`; `back` and `picked_up` with `title` and `updated_at`, `new` with
  `from` and a `reason`: `scope`, `idle` with `hours`, or `moved` with `tty` and
  `title`) and `hint` (a git repository that is not a project; absent for now). The
  params of `conversations.list` gain `tty`: only that terminal's conversations, its
  current one first, in one page; a daemon from before ignores it. New fixtures
  `events/terminal_attached.json`, `route_scopes.json`, `route_switches.json` and
  `attach_hows.json`; `events/conversation_created.json`, `prompt_send_result.json`
  and `conversations_list_params.json` now set the new members.
- Version 1, additive: `exit_judged` gains `reasked` (false when absent): the
  classifier model wrote no real reason (empty, too short or a placeholder), and the
  judge asked it once more. `events/exit_judged.json` now sets it.
- Version 1, additive: the result of `admin.config_reload` gains `warnings` (absent
  when empty): what the reload changed that the user should know, one sentence each,
  such as a `[model] name` of another company, an always rule that a floor now
  disables, or a bus filter that is now off. Each comes once, from the reload that
  changed it; a held change stays in `error`. `admin_config_reload_result.json` now
  sets it.
- Version 1, additive: each `providers` entry of the `admin.status` result gains
  `key_checked_at` (absent when unknown): for an API key, when the provider last
  answered a request with the key since the daemon started, refused or not, or when a
  login checked it. `admin_status_result.json` now sets it.
- Version 1, additive: resuming a conversation (`,resume`, `efr resume`). New method
  `conversations.recent` (scope `read`, no command id) with an optional `tty`, `pwd`
  and `limit`: the recent conversations, the ones of the scope key of `pwd` first,
  each part newest first. Its result has the `scope` of `pwd` (absent without one),
  the terminal's `current` conversation (absent without a `tty` or when it holds
  none) and `conversations`, each with its `summary`, `route`, `project` (the name;
  absent at home and for a removed project), `turns` (prompt turns only),
  `open_in` (another open terminal that holds it; absent when none) and `here` (false
  when absent). New method `conversation.resume` (scope `operate`, with a command id)
  with `conversation_id`, the terminal's `context` and `take` (false when absent): the
  conversation becomes the conversation of the terminal's slot for its own scope key,
  and efrd records `terminal_attached` with `how` `resumed`. Its result is `resumed`
  (`conversation_id`, `scope`, `title`, `updated_at`, `shell_dir`, `here` and
  `continues_here`, each flag false when absent) or `held` (`tty` and `title`:
  another open terminal holds it and `take` was not set, so nothing moved); a kind
  that a reader does not know reads as `unknown`. A daemon from before refuses both
  as frames that are not valid. New fixtures `conversations_recent_params.json`,
  `conversations_recent_result.json`, `conversation_resume_params.json`,
  `conversation_resume_result.json` and `conversation_resume_result_held.json`.
- Version 1, additive: port forwards of contained jobs. New event kind
  `job_port_forwarded` (`job_id`, `listen`, the address that the job listens on as
  text such as `127.0.0.1` or `::1`, `port`, `outcome`, and `by_job` and `reason`,
  each absent when not set). It belongs to the conversation, not to a turn. The new
  wire enum `outcome` is `forwarded`, `in_use`, `refused`, `limit` or `stopped`; a
  value that a reader does not know reads as `unknown`. `by_job` names the job of the
  same conversation that holds the port of an `in_use` outcome; `reason` is a short
  text for `refused` and `limit`, such as `a service port`. `JobInfo` gains `forwards`
  (absent when empty), each with `listen` and `port`, so `jobs.list` and `jobs.stop`
  show the ports that efr forwards for a job. New fixtures
  `events/job_port_forwarded.json` and `forward_outcomes.json`;
  `jobs_list_result.json` and `jobs_stop_result.json` now set `forwards`.
- Version 1, additive: a command left running in the hidden shell. Three new event
  kinds of the conversation, not of a turn: `shell_command_detached` (`call_id`,
  `command`, the first 200 characters of the line, `since`, `contained`, `input`, and
  `looks_secret`, `prompt` and `approved_by`, each absent when not set): the command
  of a `shell` call still runs after its call answered the model, and the shell takes
  no other call until it ends; `shell_command_input_changed` (`call_id`, `input`,
  `contained`, and `looks_secret` and `prompt`, each absent when not set): that
  command began or stopped waiting for input; `shell_command_ended` (`call_id`, `how`,
  and `exit_code`, absent when not known). `prompt` is the row of the screen that
  holds the cursor, at most 200 characters. The new wire enum `how` is `ended`,
  `stopped`, `limit`, `closed`, `shell_exited` or `moved`, and the new wire enum
  `approved_by` is `you`, `your_rule`, `reviewer` or `full_mode`; a value that a
  reader does not know reads as `unknown`. `tool_call_completed` gains `left_running`
  (false when absent): true when the call answered while its command still runs. The
  detach event and `tool_call_completed` come in either order; a client links them by
  `call_id`. New fixtures `events/shell_command_detached.json`,
  `events/shell_command_input_changed.json`, `events/shell_command_ended.json`,
  `shell_command_ends.json` and `approved_bys.json`;
  `events/tool_call_completed.json` now sets `left_running`.
- Version 1, additive: the hidden shell's state and a stop of a command left running.
  New method `shell.interrupt` (scope `terminal`, with a command id) with
  `conversation_id`, `call_id` and `close` (false when absent): SIGINT to the group of
  the command that the call left running, or with `close` a close of the hidden shell.
  Its result is empty. New method `shell.status` (scope `read`, no command id) with
  `conversation_id`. Its result has `busy` (absent when the shell is free): `call_id`,
  `command`, `since`, `contained`, `input`, and `looks_secret`, `prompt` and
  `approved_by`, each absent when not set. A daemon from before refuses both as frames
  that are not valid. New fixtures `shell_interrupt_params.json`,
  `shell_interrupt_result.json`, `shell_status_params.json` and
  `shell_status_result.json`.
- Version 1, additive: the move of a running `shell` call to a background job (Ctrl+B
  in `efr`). New method `call.background` (scope `terminal`, with a command id) with
  `conversation_id`, `call_id` and `confirm` (absent when not set). Without `confirm`,
  a call in the sandbox moves at once, and a call outside the sandbox does not move:
  the result is a `preview` (`token`, `command`, `max_minutes`, and `exits`, absent
  when empty), and the client asks the user. A yes sends the method again with the
  token in `confirm`. The result is `moved` (`job_id`) or `preview`; a kind that a
  reader does not know reads as `unknown`. A refusal is `invalid` with a short reason.
  `JobInfo` gains `moved_from` (absent for a job that the model started):
  `call_id`, `turn_id`, `after_secs`, `exits` (absent when empty) and `launcher`
  (true when the call ran through efr's sandbox launcher; absent when false), and
  `waits_input` (true while the command of a running moved job waits for input that is
  not a secret; absent when false). A daemon from before refuses the method as a frame
  that is not valid. New fixtures
  `call_background_params.json`, `call_background_result.json`,
  `call_background_result_preview.json` and `events/job_started_moved.json`.
- Version 1, additive: the search of conversations. New method `conversations.search`
  (scope `read`, no command id) with `query` and, each absent when not set, `tty`,
  `pwd`, `limit` (50 when absent, 200 at most) and `stats` (false when absent). Its
  result has `rows`, best first: each row has `conversation` (a row of
  `conversations.recent` whose `summary.title` is the title with its secrets
  replaced), `short_id`, and `title_ranges` and `hit`, absent when not set. A hit has
  `kind` (`title`, `prompt`, `answer` or `command`; a kind that a reader does not know
  reads as `unknown`), `seq`, `turn_id` (absent outside a turn), `at`,
  `history_cursor` and `lines`, each a `text` with its `ranges`. A range is a half-open
  pair of Unicode code points, `start` and `end`. The result also has `scope`,
  `current`, `partial` (`row_cap` or `time_cap`; an unknown reason reads as
  `unknown`), `index` (`percent`) and `stats` (`rows_scanned`, `conversations_scored`,
  `titles_scored`, `elapsed_us`), each absent when not set. New method
  `conversation.search` (scope `read`, no command id) with `conversation_id`, `query`
  and `limit` (20 when absent, 50 at most). Its result has `hits`, newest first, and
  `title` and `partial`, absent when not set. efrd refuses both methods to a peer that
  is not the user's, and announces them with the new capability `search` in `hello`.
  A daemon from before refuses both as frames that are not valid. New fixtures
  `conversations_search_params.json`, `conversations_search_result.json`,
  `conversation_search_params.json`, `conversation_search_result.json`,
  `search_kinds.json` and `search_partials.json`; `hello_result.json` now sets
  `search`.
- Version 1, additive: the cgroup of a background job (ADR 0021). `JobInfo` gains
  `cgroup` (absent from an efrd before 0.0.5) with `off` (why the job has no cgroup of
  its own), `memory_bytes` (now while the job runs, the most at its end) and
  `cpu_usec`, each absent when not set. The fixtures `jobs_list_result.json`,
  `jobs_stop_result.json`, `events/job_started.json` and
  `events/job_started_moved.json` now set it.
- Version 1, additive: `call.background` also takes the id of a call whose command was
  left running in the hidden shell, and moves that command, with the same preview and
  the same refusals. The command's `shell_command_ended` then has `how: moved`, which
  the enum had already. A daemon from before refuses such a call as one that does not
  run. No fixture changes.
- Version 1, additive: the delete of a conversation. New method `conversation.delete`
  (scope `terminal`, with a command id) with `conversation_id`, and `force` and `stop`
  (each false when absent). Its result is `deleted` (`conversation_id`, and `title`,
  `jobs_stopped` and `not_removed`, each absent when not set) or `held` (`tty`, and
  `title` when set) when another open terminal holds the conversation and `force` is
  not set; a kind that a reader does not know reads as `unknown`. A running turn, a
  queued prompt or a compaction refuses it as `busy` unless `stop` is set, and an undo
  that runs refuses it as `busy` always; the error's `data` is `{"busy": "turn"}` or
  `{"busy": "undo"}`. A conversation that does not exist, or that is deleted, is
  `not_found`. New event kind `conversation_deleted` with `origin`: the last event of
  the conversation and the only one that stays in the log; a subscription of the
  conversation ends after it. A daemon from before refuses the method as a frame that
  is not valid. New fixtures `conversation_delete_params.json`,
  `conversation_delete_result.json`, `conversation_delete_result_held.json` and
  `events/conversation_deleted.json`.
- Version 1, no change of the frames: the `summary.title` of each row of
  `conversations.recent` is now the title with its secrets replaced, the same title
  that the row of `conversations.search` with an empty query shows.
- Version 1, additive: remote devices. New methods `device.pair_start` (scope `admin`,
  a stream, with an optional `name`; its items are `started` with `pairing_id`,
  `expires_at` and `qr`, `pending` with `pairing_id`, `device_name`, `node_name`,
  `user_login`, `key_fingerprint` and an optional `os`, `paired` with `pairing_id` and
  `device_id`, and `ended` with `pairing_id` and `reason`: `refused`, `expired` or
  `attempts`; a reason that a reader does not know reads as `unknown`),
  `device.pair_confirm` (scope `admin`, with `pairing_id` and `accept`; its result has
  `device_id`, absent for a no), `device.enroll` (scope `read`, with `token`, `name` and
  `public_key`, the 65-byte P-256 point as standard base64; its result has `device_id`
  and `scopes`), `device.prove` (scope `read`, with `device_id` and `signature`, DER as
  standard base64; its result has `scopes`), `device.list` (scope `admin`, no params;
  its result has `devices`, each with `device_id`, `name`, `key_fingerprint`, `node`,
  `scopes`, `created_at`, and `last_seen_at` and `revoked_at`, each absent when not
  set) and `device.revoke` (scope `admin`, with `device_id`; its result has
  `revoked_at`). None has a command id. The `hello` result gains an optional `prove`
  (`peer_node`, `daemon_node`, `daemon_tailnet`) for a remote connection. The message
  that a device signs is in the section "Remote devices". A daemon from before refuses
  the methods as frames that are not valid, and this efrd refuses them with `invalid`
  until it pairs devices. New fixtures `device_*_params.json`,
  `device_pair_start_item_started.json`, `device_pair_start_item_pending.json`,
  `device_pair_start_item_paired.json`, `device_pair_start_item_ended.json`,
  `device_pair_confirm_result.json`, `device_enroll_result.json`,
  `device_prove_result.json`, `device_list_result.json`, `device_revoke_result.json`,
  `hello_result_remote.json`, `pair_ends.json`, and the vectors
  `device_prove_message.json` and `pairing_qr_url.json`.
- Version 1, additive: streams for the phone. New capability keys in `hello`:
  `drafts_coalesced` (a slow subscriber gets merged drafts, not gaps),
  `snapshot_live` (the snapshot has `live`), `approval_local_only` (the
  `approval_requested` event has `local_only`) and `device_prove` (the connection takes
  `device.enroll` and `device.prove`). The snapshot of `conversation.subscribe` gains an
  optional `live` with `turn_id`, `after_seq`, `index`, `text`, `text_bytes`, and
  `reasoning` and `reasoning_title`, each absent when not set. The
  `approval_requested` event gains `local_only`, false when absent: only the user's own
  machine may answer the question. New fixtures
  `conversation_subscribe_item_snapshot_live.json` and
  `events/approval_requested_local_only.json`. No fixture changes.
- Version 1, no change of the frames: the docs now say that every text offset counts
  bytes of UTF-8 (section "Text offsets"), and the `index` of `assistant_message_updated`
  and `assistant_message_completed` counts only the messages of the turn that have
  text, as the draft doc said. New file `docs/protocol.schema.json`, the protocol for
  code generators; the schema of `previous_exits_this_turn` in `exit_requested` is now a
  list of two items, not a tuple, and its wire form is the same.
- Version 1, no change of the frames: efrd answers `device.prove` and serves the tailnet
  listener. The section "Remote devices" lists its answers, with the `data` of
  `re_pair` and of `starting`. The `hello` result of a remote connection has
  `capabilities.device_prove`.
- Version 1, no change of the frames: efrd now answers `device.pair_start`,
  `device.pair_confirm`, `device.enroll`, `device.list` and `device.revoke`.
  `device.pair_start` is `conflict` with the data `{"remote": "off"}` when `[remote]
  enabled` is false, and `busy` with `{"remote": "not_listening"}` while the listener
  does not run. The section "Remote devices" now gives the rules of a pairing (the
  token, the count of wrong tokens, the time to answer) and the key fingerprint with its
  test vector.
- Version 1, no change of the frames: efrd announces `drafts_coalesced`,
  `snapshot_live` and `approval_local_only` on every connection. It fills `live` in the
  snapshot while a model call of a turn runs, and sets `local_only` in
  `approval_requested`. A resume (`after_seq`) with `drafts` has no snapshot, so its
  first drafts hold the reasoning of the running turn and the text of its current
  message from offset 0; a client cuts the bytes that it has. efrd refuses
  `input.respond` from a phone with `forbidden`, whatever scopes the phone holds.
- Version 1, no change of the frames: the docs now describe the tailnet WebSocket
  (the URL, the admission, the handshake, the message limits, the pings and the
  `hello` probe) and what a phone may not do, in the section "Remote devices". The
  docs of `draft` now say that the daemon merges the drafts of a slow subscriber; it
  no longer drops them.
- Version 1, no change of the frames: on the tailnet listener, the `hello` result has
  empty `paths`, efrd ignores the `tty` of the hello, and a `prompt.send` whose
  `context` names a `tty` is `invalid`. A held reasoning draft of a slow subscriber now
  waits past the end of a message and the start of a tool call, and goes only at the
  end of its turn. efrd closes a connection from an address outside the ranges of
  Tailscale before its whois. The `Origin` header may no longer name the MagicDNS name
  of the node, and the `f` member of the QR payload is for display only.
  `device.enroll` refuses a public key that is not a point of the P-256 curve with
  `invalid`. The count of wrong tokens starts from zero when a pairing opens while no
  other one waits for a phone.
- Version 1, additive: the `approval_requested` event gains an optional `reason`, one
  plain line that tells why the permission mode of the turn asks, such as `cautious asks
  before any network access.` Absent means no reason, also from an older efrd. A client
  shows it below the summary. No capability key: a client that gets no `reason` shows
  the question as before. efrd makes the line from the reasons of the engine's decision
  and the mode of the turn. The terminal does not show it, so its output does not
  change. New fixture `events/approval_requested_reason.json`. No fixture changes.
- Version 1, additive: the lists of the phone. New streaming method
  `conversations.watch` (scope `read`, no command id) with an optional `limit` (20 by
  default, at most 50). Its first item is `snapshot` with `conversations`, the rows of
  `conversations.recent` without a `tty` and a `pwd`. Then `changed` with
  `conversation` comes each time a commit changes the title, the status, the working
  directory, the scope, the project or the count of turns of a conversation, and
  `removed` with `conversation_id` follows a delete. A watch that falls behind ends
  with `overflow`, and the client watches again. New capability key
  `conversations_watch` in `hello`. A daemon from before refuses the method as a frame
  that is not valid, so a client without the key asks `conversations.recent` again.
  New fixtures `conversations_watch_params.json`,
  `conversations_watch_item_snapshot.json`, `conversations_watch_item_changed.json`,
  `conversations_watch_item_removed.json` and `hello_result_remote_watch.json`. No
  fixture changes.
- Version 1, additive: the effective `settings` of `turn_started` and of the
  `prompt.send` result gain an optional `provider`: the provider that runs the turn,
  such as `anthropic-api`. Absent from a daemon before, and in the events of its turns.
  A later turn uses it to tell a switch of provider. No fixture changes.
- Version 1, additive: the models of more than one provider. A model of `models.list`
  gains an optional `provider`, such as `anthropic-api`. The result gains an optional
  `catalogs`, the status of the catalog of each listed provider, first the provider of
  new conversations. The list holds the models of that provider first, then the models
  of each other provider with a login, which are never the default. With one provider,
  `catalogs` is absent and `catalog` says it all. Absent from a daemon before. No
  fixture changes.
- Version 1, behaviour: each turn goes to the provider of its model, the first one with
  a login that lists it, and `settings.provider` names it. An effort from the config
  that the model does not take no longer fails a prompt or a turn: the turn runs with
  the model's own default effort. A prompt's own effort still fails as before. A
  prompt that names no model while `[model] name` is a model of another company runs
  on that company's provider when one has a login; else it fails as before, and the
  fix in the message names the login. No wire type changed.
- Version 1, additive: a new event, `model_switched` `{turn_id, from, to}`, right after
  the `turn_started` of a turn on another model, or on another provider, than the turn
  before; `from` and `to` are `{provider?, model}`. A client that does not know it
  skips it. A prompt that names no model now runs on the model of the turn before when
  a prompt picked it, while the model list has it; a turn that job notices start does
  too. New fixture `events/model_switched.json`.
- Version 1, behaviour: a provider id can name an account, the kind, a `.` and a name,
  such as `anthropic-api.work`. `admin.login_api_key` and `admin.logout` take one in
  `provider`; a login of a new account runs it at once. A key that another account of
  the kind has already is `invalid`. `admin.status` lists each account after the three
  providers, and `models.list`, `settings.provider` and `model_switched` name the
  account. No wire type changed.
- Version 1, additive: `admin.login_openai` takes an optional `provider`, one more
  ChatGPT account such as `openai-subscription.b`; absent, the login is
  `openai-subscription` as before. The login of an account asks for a new sign-in, and
  a login that comes back with the ChatGPT account of another login fails before
  anything is stored. The fixture `admin_login_openai_params.json` names `provider`.
- Version 1, additive: `TurnSettings` gains an optional `provider`, the provider or
  account of `model` (an id such as `anthropic-api.work`, an account's name such as
  `work`, or a kind). The turn then runs on exactly that one, or the prompt is
  `invalid` with the providers that list the model as choices; `settings.provider`
  of the result names the id. A prompt that names no model takes the provider of the
  conversation's pick with its model. The fixtures with turn settings name `provider`.
- Version 1, behaviour: efrd sends each draft at once to a subscriber on the Unix
  socket. Only a remote subscriber, such as the phone, gets at most one draft of each
  part per `conversation.draft_interval_ms`, the first one at once. No wire type
  changed.
- Version 1, additive: the wait of a model call and the newest part of a tool input.
  Three new draft parts: `connecting` (the model call connects or sends, and no answer
  came yet), `connected` (the provider took the call) and `retrying` (`attempt`,
  `wait_ms`, an optional HTTP `status` and a `reason` in plain words, such as `the
  provider answered 503`): an attempt failed, and the daemon waits, then sends the call
  again. efrd sends them at once, and a subscription that starts during the wait gets
  the newest `connecting` or `retrying` first. The `tool_input` draft gains an optional
  `tail`: at most the newest 256 bytes of the raw input, which end at `bytes`, cut at a
  character, with each control character as spaces of the same length. It is absent
  in the drafts that efrd builds again for a subscriber that starts or falls behind
  while the input grows, until the next draft. A client that does not know the new
  parts skips them, and one that does not read `tail` shows the size as before. The `draft_parts.json` fixture now sets `tail` and holds the three
  new parts.
- Version 1, additive: new method `provider.warm` (scope `operate`, unary, no command
  id) for the zsh plugin while the user types a prompt line. Its params are an
  optional `tty` (else the hello's), `pwd`, `model` and `provider` (as in
  `TurnSettings`), and a `new_conversation` flag, false when absent. They carry no
  text of the prompt. efrd picks the provider, the model and the conversation that the
  terminal's next prompt would use, answers at once with the optional `provider` id,
  and then makes that provider's connection ready: it refreshes a login token that
  ends soon, opens or pings the conversation's WebSocket, or fetches the model list to
  open a pooled HTTP connection (at most once a minute for each provider). It records
  nothing and never sends a model request. An older efrd refuses the unknown method.
  New fixtures `provider_warm_params.json` and `provider_warm_result.json`.
- Version 1, additive: each side of `model_switched` gains an optional `effort`: the
  effort of the turn before in `from`, the effort of this turn in `to`. It is absent
  when the turn sent no effort (the backend's own default), and in the events of a
  daemon before. A client can then name both sides of a switch in full, such as
  `work/claude-opus-5-5 high`. The fixture `events/model_switched.json` names both
  efforts.
- Version 1, additive: the effective settings of a turn (`turn_started.settings`, the
  result of `prompt.send`) and each side of `model_switched` gain an optional
  `default_effort`: the effort that the model uses when the turn sends none, from
  `models.list`. It is for display only and is absent when the turn sends an effort.
  A client then names the model with its effort, as `,model` does, such as
  `b/gpt-5.5 medium`.
- Version 1, additive: web search. The provider runs the search inside the model call,
  so efr does not ask before it and no `tool_call_*` event belongs to it. Three new
  event kinds: `web_call_started` `{turn_id, call_id, action, query?, url?, pattern?}`
  when the provider begins a step of its web tool, `web_call_completed` with the same
  members and an optional `results` (`[{url, title?}]`, at most 20; an empty list
  means that the search found nothing; absent when efr does not know them) and an
  optional `error`, and `turn_web_report` `{turn_id, searches, stored_copy?,
  stored_copy_note?, sources?}` in the batch of the turn's end, before the terminal
  event, as `turn_surface_report` is, only when the turn ran a search or cited a page.
  `searches` counts the searches that ran without an error; `sources` lists the cited
  pages (`[{url, title?}]`, at most 50) in the order of their first citation, so the
  mark `[n]` in the text of an answer is entry `n - 1`. New wire enums `web_action`
  (`search`, `open`, `find`, `unknown`) and `web_error` (`too_many_requests`,
  `limit_reached`, `unavailable`, `invalid`, `not_allowed`, `not_accessible`,
  `unsupported`, `not_finished`, `unknown`); a value that a client does not know reads
  as `unknown`. The daemon cuts a query and a pattern to 1000 characters, a URL to
  2048 and a title to 200. The assistant message before a web step is complete: the
  text after it is the next message, and the drafts made before the step show nothing
  new. The `action` of `web_call_completed` is the whole one; a provider can name it
  only at the end, so a step can start as a `search` without a query and end as an
  `open` or a `find`. A step that was open when efrd stopped ends with `not_finished`
  at the next start, before the `turn_cancelled` of its turn. A client that does not know the new kinds skips
  them and shows the text of the answer; an older daemon sends none of them. No
  capability key. New fixtures `events/web_call_started.json`,
  `events/web_call_started_open.json`, `events/web_call_completed.json`,
  `events/web_call_completed_failed.json`, `events/web_call_completed_find.json`,
  `events/turn_web_report.json`, `events/turn_web_report_stored_copy.json`,
  `web_actions.json` and `web_errors.json`.
- Version 1, additive and one removal: logins as grants (ADR 0024). `needs` gains
  `env` (at most 4 names of variables that hold a tool's login) and `keyring` (a
  boolean). `grant` gains `env` (`{"kind": "env", "name": ...}`, one variable kept for
  the call) and `keyring` (the Secret Service on the call's filtered session bus; efrd
  turns it into the filtered session bus, so a sandbox spec never holds it). The
  `facts` of an exit record lose `git_code`: efrd no longer checks the git code of a
  line, because git and gh run in the sandbox. A reader that knows `git_code` reads its
  absence; a stored record that holds it reads as before, because the record ignores a
  member that it does not know. `grants.json` now holds the two new grants, and
  `events/exit_requested.json` has no `git_code`.
- Version 1, additive: accounts and their limits. New wire type `account_limits`
  `{observed_at, windows?, reached?}`: the limits of one account from the last answer
  of its provider that told them. A window is `{minutes?, used_percent, resets_at?}`
  (`used_percent` is an integer from 0 to 100; a client names the window from
  `minutes`, such as `5-hour` for 300 and `weekly` for 10080). `reached` is
  `{kind, resets_at?}` with the new wire enum `limit_kind` (`usage`, `requests`,
  `tokens`, `input_tokens`, `output_tokens`, `too_many_requests`, `credit`,
  `spend_limit`, `unknown`; a value that a client does not know reads as `unknown`).
  Each entry of `catalogs` in `models.list` gains an optional `label` (the user's name
  for the account, from `[accounts]` in `config.toml`), `signed_out` (false when
  absent; efrd now also lists an account that `[accounts]` names but that has no
  login) and `limits`, so a phone, which has no `admin` scope, can show them. Each
  `providers` entry of `admin.status` gains the same `limits`, but no `label`:
  `efr status` shows the id of an account, and the phone reads the label of
  `models.list`. A new draft
  part `limits` `{provider, limits}` comes when a model call of the running turn
  carried new values. efrd keeps the limits in memory only, removes a value after its
  reset, and sends none for an account that is signed out. An older efrd sends none
  of the new members. The fixtures `admin_status_result.json`,
  `models_list_result.json` and `draft_parts.json` now hold them; new fixture
  `limit_kinds.json`.
- Version 1, additive: the cause of a turn whose account is out. `turn_failed` gains
  an optional `account_out` `{provider, label?, model, reached, others?}`: the
  account of the turn reached a limit or has no credit (`reached` as in
  `account_limits`, with `too_many_requests` when the provider answered "too many
  requests" to each try and told no limit). `others` lists the other accounts that
  list the same model, in the order of `catalogs`, each
  `{provider, label?, state, resets_at?}` with the new wire enum `account_state`
  (`ready`, `signed_out`, `full`, `unknown`). efrd lists a full account only when its
  reset comes before the reset of `reached`. efrd decides the list, so a client
  shows it as it is; efrd never switches by itself. `error` still holds the message,
  so a client that does not read `account_out` shows the failure as before. New
  fixtures `events/turn_failed_account_out.json` and `account_states.json`.
- Version 1, additive: `turn_web_report` gains an optional `stored_copy_reason` with
  the new wire enum `stored_copy_reason` (`mode`: a `cautious` turn with
  `web.search = "mode"`; `setting`: `web.search = "cached"`; `unknown`). It is absent
  without `stored_copy`, and from an older efrd: a client then reads it as `mode`, as
  before. A client names the setting that gives the live web: `,mode auto` for `mode`,
  the config for `setting`. The fixture `events/turn_web_report_stored_copy.json`
  now sets it; new fixture `stored_copy_reasons.json`.
- Version 1, additive: `sandbox_surface_changed` gains `asks`, true when the
  question about the quarantined changes (`surface_question_requested`) follows. It
  is false, and absent, while the reviewer decides alone in `auto`, which asks
  nothing: a client then shows each change under its call, with `moved to quarantine`
  or `left in place`. An older efrd sends none, which reads as false. The fixture
  `events/sandbox_surface_changed.json` now sets it.
- Version 1, additive: new method `conversation.switch_preview` (scope `operate`,
  unary, no command id), for the model sheet of the phone. Its params are the
  `conversation_id`, the target `model` and an optional `provider` (as in
  `TurnSettings`). The result has `cost` with the new wire enum `switch_cost`
  (`none`: the same model on the same account; `cold_cache`: another model or the
  same model on another account, so the provider's cache does not serve the next
  request; `compacts`: the context does not fit the target's window and
  `compaction.auto` is on, so efrd compacts before the next turn, while with it off
  the answer is `cold_cache` and the next turn refuses a full context; `unknown`: the
  `provider` names no account with a login, and the result has no `provider`) and an
  optional `provider`, the id that the target names. A conversation that does not
  exist, or whose delete started, is `not_found`. It changes nothing and records
  nothing. An older efrd refuses the unknown method. New fixtures `conversation_switch_preview_params.json`,
  `conversation_switch_preview_result.json` and `switch_costs.json`.
- Version 1, additive: the effective settings of a turn (`turn_started.settings`, the
  result of `prompt.send`) gain `many_accounts`, true when two or more accounts list
  the model in `models.list` when the turn starts. It is for display only: a client
  then names the account of the turn also when it is the default account of its kind,
  as `,model` takes it (`openai/gpt-6.1-sol`), as the phone does with the list. It is
  absent when false, and from an older efrd. The fixture `events/turn_started.json`
  now sets it.
- Version 1, order only: `models.list` groups `catalogs` and `models` by the kind of
  the account, and `admin.status` sends `providers` in the same order, then the
  accounts that `models.list` does not list. The kinds keep the order in which they
  first come; in a kind, the account of new conversations comes first, then the
  default account of the kind (`efr_protocol::group_by_kind`). So a signed-out account
  stands inside its kind, and every client shows one order. No member changes.
- Version 1, additive: `account_out` of `turn_failed` gains an optional `others_full`
  `{resets_at?}`: other accounts list the model, but efrd leaves them out of `others`,
  because each one is full and its reset does not come first. `resets_at` is the
  soonest reset of those accounts, absent when none is known. When `others` offers no
  account, a client says that no other account has room for the model before that
  time (`no other account has room for gpt-6.1-sol before 16:05`), not that no other
  account runs it. An older efrd sends none. The fixture
  `events/turn_failed_account_out.json` now sets it.
- Version 1, additive: a model of `models.list` gains an optional `legacy` flag, true
  when the same list has a newer model of the same family, such as `claude-opus-5`
  next to `claude-opus-5-5`. efrd keeps some models out of the rule, such as
  `claude-fable-5-1`, and never marks the default model. A date in the id, such as
  `2025-08-07` or `0613`, is no part of the version. A prompt can still name a legacy
  model. It is absent when false,
  and from an older efrd. The fixture `models_list_result.json` now sets it.
- Version 1, behaviour: a `prompt.send` from a phone runs with a `mode` of at most
  `auto` (it was `cautious`), and as `cautious` when its `settings` name no `mode`.
  `sandbox.surface_respond` from a phone takes `keep: false`; `keep: true` stays
  `forbidden`. The prompt that a `turn.interrupt` from a phone sends again with
  `resend_steers` has no `mode` of the interrupted turn's prompt, so it runs as
  `cautious` unless `resend_as` names `auto`. No member changes.
- Version 1, behaviour: efrd answers `conversation.delete` after the tombstone
  commits, and removes the rest of the conversation after the answer. So `not_removed`
  of `deleted` is absent from this efrd: its log names a path that stays, and its next
  start tries again. No member changes.
- Version 1, additive (v0.0.12): the model's question (the tool `ask_user`). New
  event `user_question_requested` `{turn_id, call_id, question_id, question,
  options}`: `question` has at most 300 characters, and `options` holds 2 to 4
  `{label, description?}` (a label of at most 60 characters, a description of at most
  200). In a job notice turn, `question` starts with `(job notice turn) `, as the
  summary of an approval does. New event `user_question_answered`
  `{turn_id, question_id, answer, origin?}`; `origin` is absent unless a person
  answered. `answer` is the new union `user_answer`: `{kind: "replied", reply}`,
  `{kind: "unanswered", away?}` (`away` true when nobody was there: the user was away,
  or no client that answers questions followed), `{kind: "interrupted"}`, or
  `unknown`. `reply` is the new union `question_reply`: `{kind: "option", index}` (from
  0), `{kind: "text", text}` (not empty, at most 1024 bytes, no control character),
  `{kind: "skipped"}`, or `unknown`. New method `question.respond` (scope `operate`,
  unary, with a command id): `{command_id, conversation_id, question_id, answer}`, where
  `answer` is a `question_reply`; the result is `{seq}` of the
  `user_question_answered` event. The scope is `operate`, not `approve`: an answer is
  information for the model, not a permission. Errors: `not_found` (no such question
  waits, or it ended) and `invalid` (an index outside the options; a text that is
  empty, blank, longer than 1024 bytes or with a control character; a reply of the kind
  `unknown`). The question stays open after `invalid`. A retry with the same command id
  answers from the receipt. New capability `user_questions`, which only efrd sends:
  without it, a client shows no answer UI. `conversation.subscribe` gains
  `answers_questions`, false when absent and written only when true: the client can
  answer the model's question. efrd counts it only on a connection that holds
  `operate`, so the flag of a model-side peer never counts. A question that no such
  client follows waits `presence.away_wait_secs`, then ends as unanswered. New
  fixtures `events/user_question_requested.json`,
  `events/user_question_answered.json`, `question_respond_params.json`,
  `question_respond_result.json` and `user_answers.json`; `hello_result.json` and
  `conversation_subscribe_params.json` now set the new members.
- Version 1, additive (v0.0.12): who can act on a conversation. `ConversationSummary`
  (the rows of `conversations.list`, `conversations.recent`, `conversations.watch`,
  `conversations.search` and the subscribe snapshot) gains an optional `attention`
  with the new wire enum `attention`: `answer` (a question of the model waits),
  `terminal` (only the user's own machine can answer: an approval with `local_only`, or
  a command that waits for input, and nothing waits that a phone can answer), `failed`
  (no turn runs, and the last turn that ended failed), or `unknown`. It is absent for
  none of these. `status` keeps its three values: a new value would break the 0.0.10
  and 0.0.11 apps. A quarantine question of the running turn now gives
  `awaiting_approval`; before, it gave `running`. New fixture
  `conversation_attention.json`; the summary fixtures now set `attention`.
- Version 1, additive (v0.0.12): watch batches. Lines of a job's output that match
  its `watch` within 1 second are one `job_watch_matched`: `line` is the first line,
  the new `more` holds the other lines of the batch (absent when empty), and the new
  `dropped` counts the lines that efrd left out (absent when 0). A batch keeps at most
  the first 10 (`BATCH_HEAD`) and the last 10 (`BATCH_TAIL`) lines, and the gap is
  after line 10. `job_ended` gains `matched` and `matched_dropped` in the same form:
  the batch that waited when the job ended, which no `job_watch_matched` names. The
  `max_wakes` of a `watch` counts notices (batches), not lines. The fixtures
  `events/job_watch_matched.json` and `events/job_ended.json` now set them.
- Version 1, additive (v0.0.13): attachments (ADR 0026). New wire types: `attachment`
  (`id` such as `a1`, a number for each conversation; `name`, with no `/` and no
  control character and at most 240 bytes, `NAME_MAX_BYTES`; `media_type` from the
  first bytes of the file; `bytes`; `sha256`, lowercase hex; `kind`; `origin`; an
  optional `copy`, the absolute path of the file in `$SCRATCH/attachments`, absent for
  an image of a tool; an optional `sent`, what a model gets as content). `kind` and
  `origin` are objects with their own `kind` member: `{"kind": "image", "width",
  "height"}`, `{"kind": "pdf", "pages"?}`, `text`, `other` or `unknown`; `{"kind":
  "path", "path"}`, `clipboard`, `phone`, `{"kind": "tool", "path"}` or `unknown`.
  `sent_form` (`media_type`, `bytes`, and `width` and `height` for an image),
  `upload_id` (a UUID that the client makes), `upload_info` (`name`, `media_type`,
  `kind`, `bytes`, optional `sent`), `attachment_limits` (`max_file_bytes`,
  `max_per_message`, `chunk_bytes`, `max_edge_px`) and `withheld_reason` (`budget`,
  `refused`, `unknown`). `efr_protocol::fit_name` cuts a long name: the stem at a
  character border, and an extension of at most 16 bytes (`KEPT_EXTENSION_BYTES`)
  stays. A client cuts a name with it; efrd refuses a longer one and does not cut it.

  New capability `attachments`, which only efrd sends while `attachments.enabled` is
  on: the `attachment_limits` of this efrd (`max_file_bytes` is `max_file_mib` MiB,
  `chunk_bytes` is 512 KiB, `CHUNK_BYTES`). Without it a client sends no attachment.
  An efrd before 0.0.13 drops the unknown member of `prompt.send` with no error.

  New method `attachment.put` (scope `operate`, unary): `upload_id`, `name`,
  `total_bytes`, `offset`, `data` (base64, at most `chunk_bytes`) and an optional
  `origin`. The result is `received`, the bytes that efrd has, and `upload` (an
  `upload_info`) after the last chunk; a repeat after the last chunk gives `upload`
  again. efrd writes a chunk only when `offset` equals `received`. Each other put
  writes nothing and answers `received`, with no error, so a repeat, a lost answer and
  a resume are one case. An empty `data` asks for `received`, and an empty file is
  whole at its first, empty chunk. `invalid`: an empty name, `.`, `..`, a name over
  240 bytes or with a `/` or a control character; `data` over `chunk_bytes`;
  `total_bytes` over `max_file_bytes`; a chunk past `total_bytes`; a `name`,
  `total_bytes` or `origin` that differs from the first chunk of the upload; more than
  20 open uploads of one owner (`MAX_OPEN_UPLOADS`); an origin that the listener does
  not allow (a phone sends none and efrd sets `phone`; a local client sends `path` with
  an absolute path, or `clipboard`); an `@path` of the engine's secret class, with the
  message `the file of the @path is a secret file` and the `data`
  `{"secret_file": true}` (`SecretFile`), so a client can say so in its own words.
  `forbidden`: an upload of another owner. `internal`: a failed write to the disk. The
  owner is the connection on the Unix socket, whose uploads go when it closes, and the
  device of the proof on the tailnet listener, whose upload goes after 1 hour with no
  chunk and no prompt (`UPLOAD_TTL`). efrd removes every upload at its start.

  New method `attachment.discard` (scope `operate`, unary): `upload_id`. The result is
  empty. An unknown id is no error; an upload of another owner is `forbidden`.

  `prompt.send` gains `attachments`, a list of `upload_id`, absent when empty. Its
  check runs after the checks of a blank text and of `new_conversation`, so a blank
  text with attachments is `invalid` first. `attachments.enabled` off, and more than
  `max_per_message` ids, are `invalid`. An id that is not a finished upload of this
  owner is `not_found` with the message `efrd does not have each upload of the prompt`
  and `data` `{"missing_uploads": [...]}`, in the order of the prompt. That answer
  records no receipt, so the client uploads those files again from offset 0 and sends
  again with the same command id. Once the prompt is queued, efrd removes its uploads.
  A failure of the queue step is `internal`, with no receipt, and the uploads stay.

  `prompt_queued` and `tool_call_completed` gain `attachments` (a list of `attachment`,
  absent when empty): the files of the prompt, and the images that `read_file` read.
  `turn_started` gains `unread_attachments` (ids, absent when empty): the attachments
  of the prompt that the model of this turn gets as a path, not as content. New event
  `attachments_withheld` `{turn_id?, attachments, reason}`: from this event on, each
  request of the conversation sends these attachments as a label with the path. An
  old reader skips it. `context_part_kind` gains `attachments`. New fixtures
  `attachments.json`, `withheld_reasons.json`, `attachment_put_params.json`,
  `attachment_put_result.json`, `attachment_discard_params.json`,
  `attachment_discard_result.json`, `events/attachments_withheld.json`,
  `errors/missing_uploads.json` and `hello_result_remote_attach.json`;
  `prompt_send_params.json`, `events/prompt_queued.json`,
  `events/tool_call_completed.json`, `events/turn_started.json`, `hello_result.json`
  and `context_part_kinds.json` now set the new members.
- Version 1, additive (v0.0.13): push (ADR 0028). New method `device.push_set` (scope
  `read`, unary, on the tailnet listener only and after the proof; it acts on the
  device of the proof): an optional `token`, the Expo push token of the app,
  `ExponentPushToken[` and 1 to 128 printable ASCII characters with no blank, `[` or
  `]`, then `]`; another form is `invalid`. An absent token turns push off for the
  device. The result is empty. New method `admin.push_test` (scope `admin`, no params):
  efrd sends `efr: test` to each device with a token and asks for the receipts after
  2, 4 and 8 s, so the answer comes after about 14 s. The result has `devices`, one row
  for each device with a token: `name`, `result` (the new wire enum
  `push_test_result`: `sent`, `no_receipt`, `not_sent`, `unknown`) and an optional
  `code`, the code of the Expo push service for a `not_sent`, absent when Expo gave no
  answer. New capability `push`, which efrd sends only on the tailnet listener and only
  while `presence.push` is on: efrd takes a push token. `device_info` gains `push`,
  true when the device has a token, absent when false. The phone sends
  `device.push_set` on each connection to an efrd with the `push` capability: the
  token while its switch is on and iOS allows notices, else no token, and no token
  before it forgets the machine. The phone now sends `lease.report` on each
  connection, at each change of the app state or of the open conversation, and each
  25 s while it is in front, so efrd sends no push while the user looks at the
  conversation. New fixtures `device_push_set_params.json`,
  `device_push_set_result.json`, `admin_push_test_params.json`,
  `admin_push_test_result.json` and `push_test_results.json`; `device_list_result.json`
  and `hello_result_remote_attach.json` set the new members.
- Version 1, no wire change (v0.0.14): `held_reason` `wake_turn_job` now means a
  job of the second wake turn of a chain. A job of the first wake turn wakes the
  conversation once more, so its `job_notice` says `woke`. Records of older builds
  keep the old meaning. A reader needs no change.
- Version 1, additive (unreleased): new method `admin.project_rename` (scope `admin`,
  unary, no command id) for `efr project rename`. Params: `path`, the new `name` (a
  string) and a `git_root` flag, false when absent, as `admin.project_add` takes them.
  The result carries the `project` with its new name, the `file` and the `reload`, as
  the result of `admin.project_add`. The project keeps its `id`. An empty name or a
  relative path is `invalid`, a root that no project has is `not_found`, and a file
  that changed during the write is `conflict`. A project that has the name already is
  no error. New fixtures `admin_project_rename_params.json` and
  `admin_project_rename_result.json`.
- Version 1, additive (unreleased): new method `admin.project_icon` (scope `admin`,
  unary, no command id) for `efr project icon`. Params: `path`, an optional `icon` (a
  string; absent or null takes the icon away) and a `git_root` flag, false when
  absent, as `admin.project_rename` takes them. The result carries the `project`, the
  `file` and the `reload`, as the result of `admin.project_rename`. The icon is one
  plain emoji or symbol: one grapheme cluster, 1 or 2 columns wide, with no control
  character, no zero width joiner, no regional indicator or tag character (a flag), no
  skin tone and no variation selector. An icon that breaks this rule is `invalid`, and
  its message names the icon and says what to use. The same icon again, or a clear
  without an icon, is no error. The project info (`projects.list` and the results of
  the `admin.project_*` methods) gets an optional `icon`, which a hand edit of the
  registry may give in any form. New fixtures `admin_project_icon_params.json` and
  `admin_project_icon_result.json`; the project of the other project fixtures now has
  an `icon`. A reader that does not know `icon` ignores it.
- Version 1, additive (unreleased, v0.0.15): declared needs (r015). `needs` gains
  `network` (a boolean: the machine's whole network with no proxy), `view` (at most 4
  of `network`, `mounts`, `system_bus`, `session_bus`: read-only views with no review)
  and `desktop` (at most 6 desktop names, the values of `desktop_kind`). `needs` is the
  input of the `shell` tool, not a wire type of its own. efrd now refuses a declaration
  that it cannot use, with a text that tells the model what to change: a need with no
  `reason`, `outside` with another member, `view` `network` with a member that needs a
  socket, and a word of `env` that is no variable name.
- Version 1, additive (unreleased, v0.0.15): the `action` of an exit record gains
  `needs`, a list of `{id, name, kind, grants?}`, one entry for each declared need in
  the order of the record (`id` is `n1`, `n2` and so on), and `contained`, true when
  the call stays in the sandbox with only these grants. Both are absent when empty or
  false, as in records of earlier builds. New fixture `events/exit_requested_needs.json`.
- Version 1, additive (unreleased, v0.0.15): `judgement` (in `exit_info.judged`) and
  `exit_judged` gain `refused`, the ids of the record's needs that the reviewer
  refused, absent when it refused none or the whole call. New fixture
  `events/exit_judged_refused.json`.
- Version 1, additive (unreleased, v0.0.15): `sandbox_summary` gains `no_route`, how
  often the kernel found no route for a send of the call (read from outside the call's
  network namespace, 0 when absent), and `mounts_hidden`, true when efr's own `df` or
  `findmnt` showed the sandbox's mounts (false when absent). `job_watch_matched` and
  `job_ended` gain `no_route` too, 0 when absent. New fixtures
  `events/tool_call_completed_no_route.json`, `events/job_watch_matched_no_route.json`
  and `events/job_ended_no_route.json`.
- Version 1, additive (unreleased, v0.0.15): new event kind `job_refused` (`job_id`,
  `after_secs`, `no_route`): the sandbox refused a running job a send to the network
  outside efr's proxy for the first time after the job's start answer. efrd records it
  at most once for a job; it belongs to the conversation, not to a turn. An older reader
  decodes it as an unknown event. `notice_kind` gains `refused`, the notice of such an
  event, whose `source_seq` names the `job_refused`; a reader that does not know it
  reads `unknown`. New fixture `events/job_refused.json`; `notice_kinds.json` now holds
  `refused`.
- Version 1, no wire change (unreleased, v0.0.15): `exit_source` `predicted` and the
  exit kinds `host_view`, `upload` and `destructive` stay on the wire for stored
  records and full mode.
- Version 1, no wire change (unreleased, v0.0.16): the input of a `shell` call can hold
  `purpose`, a few words of the model that say what the call is for. It rides in
  `tool_call_started.input` as the model wrote it. `purpose` is text of the model with
  no size limit on the wire; a client takes at most its first 200 characters. No
  permission code and no exit record reads it. A call without it is as before.
  `events/tool_call_started.json` now holds a `purpose`.
- Version 1, additive (unreleased, v0.0.16): `tool_call_completed` gains `proof` and
  `quiet`. `proof` (new type `call_proof`) says what efr's snapshots prove about a call
  with no `changes`: `unchanged` when they prove that the call changed nothing, else
  why they cannot: `off` (snapshots are off), `too_large` (a root has more files than
  `snapshot.max_files`), `failed` (a snapshot failed), `runs_on` (the command writes
  on after the call answered), `uncovered` (the call could write a path that no
  snapshot compares, or the compare left out a path that may have changed) or
  `git_changed` (`HEAD`, a ref, a reflog, the git config or the index changed). `off`
  and `too_large` hold for the whole turn, so a call with `changes` keeps them too. A
  call that is not `shell` gets only `off` or `too_large`. Files that git ignores,
  `/tmp` and the tool caches are outside the proof. A reader that does not know a
  value reads `unknown`. `proof` is absent for a call with no proof and in turns
  recorded before. `quiet` is true for a call that is a quiet probe; it is absent when
  false. `events/tool_call_completed.json` sets both; new fixture
  `events/tool_call_completed_unchanged.json`.
- Version 1, additive (unreleased, v0.0.16): the `changes` of a call and of a turn now
  list each file outside the roots that efr copied before the call changed it, under
  `~/` or absolute, with the lines that the call or the turn added and removed. The
  turn counts the copy before the first call that changed the file against the copy
  after the last one, so a file that the turn brings back is not listed. The totals and
  `more` count these files too. A call whose `changes` list such a file has no `proof`,
  but for `off` and `too_large`. `file_change` gains `uncounted`: true when efr has no
  copy of the file to count its lines against (such as a masked file) or a copy is
  larger than 1 MiB; the file counts, its lines are 0. It is absent when false. A state
  that is no file, such as the crontab, is not listed. `undo.home_files` still counts
  the covered files outside the roots, so a client that adds it to the count of
  `changes` counts these files twice; it can leave out each listed file that no entry
  of `undo.roots` counts. The `file_changes` of the fixtures now holds an `uncounted`
  file.
- Version 1, no wire change (unreleased, v0.0.16): efrd now sets `quiet` of
  `tool_call_completed`. A `shell` call is a quiet probe when it exited with a code
  from 1 to 125, its last command is a probe such as `rg`, `grep` or `test`, each
  command before it in its `&&` or `||` list is a probe or a `cd`, and it wrote
  nothing to the terminal's stderr. In `auto` the sandbox's launcher counts the bytes
  on the call's stderr, also when the command hides its stderr (`2>/dev/null`),
  because zsh writes its own errors past it; a call outside the sandbox must write no
  output at all. A call whose exit code an option of the user's zsh (`errexit`,
  `errreturn`, `pipefail`) can change is quiet only when the launcher found none of
  them on. The call is still an error with its exit code for
  the model; `is_error` does not change. New fixture
  `events/tool_call_completed_quiet.json`.
- Version 1, additive (unreleased, v0.0.16): new event kind `thought_ended` (`turn_id`,
  `title`, `words`, `secs`). efrd records it when a phase of reasoning of the model
  ends that ran for 2 s or more: at the text, the tool call or the step of the web tool
  that follows it, or at the end of the answer. It comes before the event that ended
  the phase. `title` is the newest line of the phase that is all bold, without the
  stars; `words` are the first words of the phase when it has no title. Each is on one
  line and at most 80 characters, cut at a word, and absent when the phase has none.
  `secs` is how long the phase ran, in whole seconds. This changes an earlier rule: the
  reasoning text still never goes into the event log, but its title or its first 80
  characters now do. Both are text of the model, so a client removes their marks and
  control characters before it shows them. The search index, the notices and the
  pushes do not read the event. An older reader decodes it as an unknown event. New
  fixtures `events/thought_ended.json` and `events/thought_ended_words.json`.
- Version 1, additive (unreleased, v0.0.17): the mode of a conversation. The effective
  `settings` of `turn_started` and of the `prompt.send` result gain an optional
  `mode_pick`: the newest mode that a prompt of the zsh plugin picked in the
  conversation, which a later local prompt with no mode runs in, at most as `auto`;
  absent means no pick. A pick of `full` that runs as `auto` sets `fallback` with
  `asked: "full"` and the reason `full mode needs ,mode full in this terminal`. The
  `settings` of `prompt.send` and of `prompt_queued` gain `default_mode` (false when
  absent): the prompt asks for the mode of efrd's config and, from the zsh plugin,
  ends the pick. `prompt.send` refuses `default_mode` together with
  `mode` (`invalid`). A phone prompt ignores `default_mode`. The fixtures
  `events/turn_started.json` and `prompt_send_result.json` now set `mode_pick`, and
  `events/prompt_queued.json` sets `default_mode`.
- Version 1, additive (unreleased, v0.0.17): the `resumed` result of
  `conversation.resume` gains an optional `mode`, the `mode_pick` of the newest turn of
  the conversation; absent means no pick. efr gives it to the terminal, also `full`,
  through the plugin's own `,mode` path. The fixture `conversation_resume_result.json`
  now sets it.
- Version 1, additive (unreleased, v0.0.17): the `undo` of `turn_completed`,
  `turn_failed` and `turn_interrupted` gains an optional `other_files` (`files`, the
  count, and `first`, the first path in sorted order in the form of a path of
  `changes`): the files that changed in the turn's roots with no call of the turn, such
  as a file that another program saved between two calls. `efr undo` leaves them, and
  `changes` does not list them. Only files that git does not ignore, in the roots whose
  record of the turn is complete and where no job of the turn runs; absent means none.
  An older reader shows no row for them. The `changes` of a turn and of
  `conversation.diff` now hold only the files that a call of the turn changed. The
  fixtures `events/turn_completed.json`, `events/turn_failed.json` and
  `events/turn_interrupted.json` now set it.
- Version 1, additive (unreleased, v0.0.17): an `undo_entry` of `turn.undo` gains
  `needs_force` (false when absent): true for a skip that `force` acts on. efrd sets it
  for each such skip of a root path, also for an `outside_turn_calls` path that a call
  and another program, or only a job, changed in the turn; `force` reverts that path,
  and the undo trash keeps its bytes. From an older efrd a client reads the reason.
- Version 1, additive (unreleased, v0.0.17): each entry of `undo.roots` of
  `turn_completed`, `turn_failed` and `turn_interrupted` gains `ref_names` (empty when
  absent): the full names of the first 3 refs that `refs` counts, such as
  `refs/heads/main` and `refs/tags/v0.0.17`, in sorted order, with `HEAD` last. A
  client names them in the row of a turn that only moved refs; from an older efrd it
  names the root. The fixtures of these 3 events set it.
- Version 1, additive (unreleased, v0.0.17): the `admin.status` result gains an
  optional `scratch`, the disk use of the scratch dirs as efrd's scratch collector last
  measured it: `total_bytes` (from the block counts), `dirs` (how many) and an optional
  `biggest` (`path`, `bytes`), absent when there is no dir. `scratch` is absent before
  the first pass of the collector after efrd starts, and from an earlier daemon. A
  client warns when `total_bytes` is more than `SCRATCH_WARNING_BYTES` (5 GiB,
  `ScratchUsage::over_limit`). The fixture `admin_status_result.json` now sets it.
- Version 1, additive (unreleased, v0.0.17): an `attachment` and the `upload_info` of
  `attachment.put` gain an optional `reason` and an optional `reason_limit`. `reason`
  says why an image or a PDF goes to every model as a label with its path:
  `broken_image`, `too_many_pixels`, `image_too_large`, `animated`, `pdf_locked`,
  `pdf_too_large`, `pdf_too_many_pages` or `pdf_pages_unknown`; a reason that a reader
  does not know reads as `unknown`. `reason_limit` is the limit that the file passed,
  as efrd counted it that day: the bytes of `pdf_too_large` and the pages of
  `pdf_too_many_pages`. Both are absent for a file that goes as content, for a file of
  another kind and from an older efrd; a client then shows `as a path` with no reason.
  `AttachmentReason::words` gives the words of a chip (`broken image`, `over 5 MiB`).
  New fixtures `attachment_reasons.json` and `attachment_put_result_as_path.json`;
  `attachments.json` now sets both members.
- Version 1, additive (unreleased, v0.0.17): `tool_call_completed` gains an optional
  `refusal_kind`, the parts of `refusal` that a client fits to its row: `{kind:
  "one_command"}` for the rule that a line outside the sandbox or with a login is one
  command alone (a narrow row says `one command only`), or `{kind: "delete", tree, why,
  if_empty}` for a delete of a whole tree: `tree` is the tree with the home directory
  as `~`, `why` the words of the parenthesis, and `if_empty` (empty when absent) the
  names whose empty value makes the delete, as groups: all names of one group must be
  empty, and one group is enough (`rm -rf "$A/$B"/* "$C"/*` is `[["$A", "$B"],
  ["$C"]]`). A kind that a reader does not know reads as `unknown`; the reader then
  shows `refusal`. `RefusalKind::delete_words` gives the words of each form, from the
  whole text to `deletes ~ if empty`. `tool_call_completed` also gains `interrupted`
  (false when absent): true for the call that an interrupt stopped. `turn_interrupted`
  gains an optional `stopped_call` (`call_id`, optional `changes`): what that call
  changed before it stopped, which efr knows only at the end of the turn. All are
  absent from an older efrd. New fixture `refusal_kinds.json`; the fixtures
  `events/tool_call_completed.json` and `events/turn_interrupted.json` now set them.
- Version 1, additive (unreleased, v0.0.17): the `undo` of `turn_completed`,
  `turn_failed` and `turn_interrupted` gains an optional `forced` (`count`, `first`,
  `plain`): `count` is the entries of the changes row that only `efr undo --force`
  reverts, because another program or a job of the turn also changed them, `first` the
  path of the first of them in the form of a path of `changes`, and `plain` the
  entries that a plain `efr undo` reverts. Both numbers count entries of the changes
  row, so a client takes nothing away. Absent when no entry needs `--force`, and from
  an older efrd; a client then shows the undo hint as before. The fixtures of these 3
  events now set it.
- Version 1, additive (unreleased, v0.0.17): `job_notice_held` gains an optional
  `limit` (the number of the hourly limit that held the notice) and an optional
  `limit_of` (`conversation` for `jobs.max_wakes_per_hour`, `daemon` for
  `jobs.max_wakes_per_hour_daemon`; an unknown value reads as `unknown`), so a client
  says which limit held it. The `reason` stays `wake_limit` or `wakes_off`.
  `job_ended` gains an optional `command`, the first line of the job's command, at most
  200 characters, cut with no mark. A client writes its own cut mark after a line of
  200 characters. `job_notice` gains an optional `facts`: the facts of the row of its
  source event, an object with a `kind` member (`ended`, `matched`, `refused`, `held`;
  an unknown kind reads as `unknown` and has no row), because a view that follows the
  turn of the notice never sees that older event. All are absent from an older efrd; a
  client then writes the rows as before. New fixtures `wake_limits.json` and
  `job_facts.json`; the fixtures `events/job_ended.json`, `events/job_notice.json` and
  `events/job_notice_held.json` now set them.
- Version 1, additive (unreleased, v0.0.17): a `SurfaceChange` (in
  `sandbox_surface_changed`, `surface_question_requested`, `job_ended` and the facts
  of a job row) gains an optional `does`, what a new protected path (rule
  `floor_created`) does: `autostart`, `shell_startup`, `path_dir` or `tool_config`;
  an unknown value reads as `unknown`. It also gains an optional `dir`, true when the
  path is a directory. A client shows the words of `does`, such as `a program in it
  runs at login`, and `a new protected path` when `does` is absent or unknown. Both
  are absent from an older efrd, and `dir` is absent for a file. New fixture
  `path_does.json`; the fixtures of these 3 events now carry a new protected folder.
- Version 1, additive (unreleased, v0.0.17): the result of `shell.status` gains an
  optional `call` (`call_id`, `command`, `since`): the `shell` call of a running turn
  that the hidden shell runs now. Its turn view answers it, so `efr shell` takes no
  keys for it. It is never set together with `busy`. Absent when no call runs, and
  from an older efrd. New fixture `shell_status_result_call.json`.
- Version 1, additive (unreleased, v0.0.17): the `loosens` of the `held` of
  `admin.status` can hold the entry `projects.toml`: a change of `projects.toml` that
  adds a project or widens a root while a full turn runs, which efrd holds as it holds
  a change of `config.toml`. The other entries stay config keys. A client shows the
  sentence of the hold as efrd writes it, and it names each file that changed.
