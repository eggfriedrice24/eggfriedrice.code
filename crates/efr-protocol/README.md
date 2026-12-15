# efr-protocol

## Purpose

The contract. Everything that crosses the daemon's sockets is defined here: frames,
the `Method` enum with one params type per method, results and stream items, `Event`
and its envelope, ids, `Scope`, `ShellContext`, turn settings, screen snapshots, wire
errors, the length-prefix framing and `PROTOCOL_VERSION`. The daemon, `efr`, the tests, the PTY
proxy and the WebSocket clients compile against these types. The phone app reads
`docs/protocol.md` and the frozen fixtures in `fixtures/v1/`.

The crate has no runtime: serde types, pure functions and one pure state machine.

Where things are:

| File | Holds |
|---|---|
| `src/version.rs` | `PROTOCOL_VERSION` |
| `src/ids.rs` | `ConversationId`, `TurnId`, `CommandId`, `CallId`, `PtyId`, `DeviceId`, `PairingId`, `QuestionId`, `CompactionId`, `UndoId` (shown as `u-<uuid>`), `DaemonId` (UUID newtypes), `Seq`, `RequestId`; the macro `numbered_id`, which declares the id of the `n`th item of one conversation (`JobId` `j3`, `AttachmentId` `a3`): a string on the wire, any other string is `ProtocolError::InvalidNumberedId` |
| `src/attachment.rs` | attachments (v0.0.13, ADR 0026): `AttachmentId`, `UploadId`, `Attachment` (metadata only: no bytes), `AttachmentKind` and `AttachmentOrigin` (objects with their own `kind` member; an unknown kind reads as `Unknown`), `SentForm`, `UploadInfo`, `AttachmentLimits`, `WithheldReason`; from v0.0.17 `AttachmentReason` (why an image or a PDF goes as a path, with the `reason_limit` that the intake used; an unknown value reads as `Unknown`) and its `words(limit)`, the words of a chip that efrd and every client use (`over 5 MiB`), and `unread_words` (`the model reads no images`); `fit_name` (a long name cut at a character border, with its extension of at most `KEPT_EXTENSION_BYTES` = 16 bytes); the limits `NAME_MAX_BYTES` (240), `CHUNK_BYTES` (512 KiB), `MAX_OPEN_UPLOADS` (20) and `UPLOAD_TTL` (1 hour) |
| `src/scope.rs` | `Scope`, `ProjectId`, `Origin`, `ScopeName` |
| `src/shell_context.rs` | `ShellContext`, the zsh plugin's observed state, and `DesktopEnv`, the desktop variables of the shell and whether it has `$XAUTHORITY` |
| `src/settings.rs` | `Mode` (`manual`, `cautious`, `auto` and `full`), `FullRefusal` (why the daemon refuses full mode although the config allows it), `TurnSettings` (what a prompt asks for), `EffectiveSettings` and `OverriddenSettings` (what a turn runs with) |
| `src/sandbox.rs` | the `auto` sandbox: `Launch`, `Grant` (it reads a grant kind that it does not know as `Unknown`; `NetView` is the host's network view of phase D1; `BusFilter` is the call's own filtered bus of phase E; `Env` and `Keyring` are a tool's login, ADR 0024), `EFR_KEY_NAMES` (the variables of efr's own keys, which no grant keeps), `BusKind`, `DesktopKind` (with the variable that names its socket and its name for a person), `CacheMode`, `NetworkMode`, `ModeFallback` |
| `src/sandbox/exit.rs` | `ExitKind`, `ExitSource`, `Needs` (the shell tool's `needs` input and its schema; `Needs::check` holds the limits and the rules of a declaration that need no fact of the machine, each with a text that tells the model what to change; from v0.0.15 with `network`, `view` and `desktop`), `NeedView` (a read-only view that `needs.view` names, v0.0.15), `ExitInfo` (with `always`, the rule that an `AllowAlways` answer saves, from phase E) |
| `src/sandbox/record.rs` | the classifier's `ExitRecord` and its facts (from v0.0.15 the action's `needs`, each a `NeedFact` with its id `n1`, `n2` and so on, and `contained`), `PathClassName`, `Judgement` (from v0.0.15 with `refused`, the ids of the needs that the reviewer refused), `Verdict`, `Risk`, `UserAuthorization`, `JudgeKind` (with `Full`: full mode let the exit run), `ChainStep` (the step of the classifier's chain that judged), `PauseReason` (why the classifier stops for the rest of a turn) |
| `src/refusal.rs` | from v0.0.17: `RefusalKind` (the parts of the `refusal` of `tool_call_completed`: `one_command`, or `delete` with its `tree`, `why` and `if_empty`, the names of the empty reading as groups; an unknown kind reads as `Unknown`), `DeleteForm` and `RefusalKind::delete_words`, the one rule of the words of a refused delete for efrd's text and each row, `ONE_COMMAND_SHORT` (`one command only`), and `StoppedCall`, the call that an interrupt stopped with what it changed (`turn_interrupted.stopped_call`) |
| `src/route.rs` | routing by scope (v0.0.4): `RouteScope` (a registered project or `outside`; a reader takes a key that it does not know, with or without a value, as `Unknown`), `RouteLabel`, `Routed` (the `route` of the `prompt.send` result), `Switch`, `NewReason`, `RepoHint` and `AttachHow` (the `how` of `terminal_attached`) |
| `src/turns_file.rs` | from v0.0.17: the contract of `<runtime root>/turns.tsv`, the turns that run now, for efrd, which writes it, and `efr`, which reads it: `TURNS_FILE`, `TURNS_NO_TTY` (`-`, a turn with no terminal) and `TurnsLine` with its `parse` and its `write` (a field with a tab, a line break or a carriage return is not written) |
| `src/presence.rs` | `Presence` (whether a person is at a conversation to answer its questions) and `PresenceSource` (what changed it) |
| `src/sandbox/status.rs` | the probe's `SandboxStatus` (with `netview`, the result of the network view self-test, and `netview_off`, which efrd sets when the user's `network.netview` is false, and `proxy`, the result of the proxy self-test of phase D2, and from phase E `bus_proxy` and `bus_proxy_off`), `BusProxyOff` (why the bus filter is off), `SandboxCheck`, `CheckOutcome`, `SandboxPaths` |
| `src/sandbox/summary.rs` | what a call reports back: `SandboxSummary` (with the paths that it deleted in a private cache layer, and from phase D2 `blocked_more` and `proxied`, and from phase E `bus_refused` and `bus_refused_more`, and from v0.0.15 `no_route`, the sends of the call for which the kernel found no route, and `mounts_hidden`), `Blocked` (one entry per host, port and reason, with a `count`), `BlockReason` (from v0.0.4 with `Denied` for a host that a deny holds; it reads a reason that it does not know as `Unknown`), `SurfaceChange` (from v0.0.17 with `does` and `dir`, and `is_created`, the one check for a protected path that the call made), `PathDoes` (from v0.0.17: what a new protected path does, with `words`, the one text of the card, the job row and the phone; an unknown value reads as `Unknown`), `ReportedFile`, `BusRefusal` (one bus call that the bus filter refused, with a `count`) |
| `src/screen.rs` | `ScreenSnapshot`, `RowCells`, `Cell`, `Color`, `Cursor`, `Size` |
| `src/capabilities.rs` | `Capabilities`: known keys (`admin`, `screen_snapshots`, `search` from v0.0.4, and for the phone `drafts_coalesced`, `snapshot_live`, `approval_local_only`, `device_prove` and `conversations_watch`; from v0.0.12 `user_questions`, which only efrd sends: it answers `question.respond`; from v0.0.13 `attachments`, the `AttachmentLimits` of an efrd that takes attachments, and `push`, which efrd sends only on the tailnet listener while `presence.push` is on) plus extras |
| `src/question.rs` | the model's question (the tool `ask_user`, v0.0.12): `QuestionOption` (a label of at most 60 characters and an optional description of at most 200), `QuestionReply` (what a person answered: `option` with a 0-based `index`, `text` of at most 1024 bytes, `skipped`; an unknown kind reads as `Unknown`, which efrd refuses), `UserAnswer` (how the question ended: `replied`, `unanswered` with `away`, `interrupted`; an unknown kind reads as `Unknown`), and the limits `MAX_QUESTION_CHARS` (300), `MIN_QUESTION_OPTIONS` (2) and `MAX_QUESTION_OPTIONS` (4) |
| `src/device.rs` | enrolled devices: `ProveContext` (the Tailscale facts of a remote `hello`), `ProveMessage` and `PROVE_DOMAIN` (the bytes that a device signs for `device.prove`), `PairingQr` (the QR payload and its `efr://pair` URL), `DeviceInfo` (a row of `device.list`; from v0.0.13 with `push`, true when the device has a push token) and `PairEnd` (why a pairing ended; an unknown value reads as `Unknown`) |
| `src/compaction.rs` | the model's context: `ContextUse` (how full it is against the point where efrd compacts), `CompactionTrigger` and `Compaction`, the body of `conversation_compacted` and of the `conversation.compact` result; the rules are in the README of `efr-conversation`, section "Context" |
| `src/changes.rs` | what a call or a turn changed in files: `FileChanges` (from v0.0.16 `with_files` adds the files outside the roots), `FileChange` (from v0.0.16 `uncounted`: a file outside the roots whose lines efr cannot count), `ChangeKind`, from v0.0.16 `CallProof` (what efr's snapshots prove about a call with no changes, `tool_call_completed.proof`; an unknown value reads as `Unknown`), and the caps `MAX_LISTED_FILES`, `MAX_CALL_DIFF_LINES` and `MAX_TURN_DIFF_LINES` |
| `src/undo.rs` | the undo of a turn (phase B): `SnapshotPhase`, `HOME_ROOT` (from v0.0.17: `home`, the root of a `snapshot_taken` for the copy of files outside the roots), `RootFiles`, `TurnUndoInfo` (what `efr undo` can take back, at the end of a turn), `OtherFiles` (the files that changed with no call of the turn), `ForcedFiles` (from v0.0.17: the entries of the changes row that only `efr undo --force` reverts, the first of them, and the entries that a plain undo reverts), `UndoAction`, `UndoReason`, `UndoEntry`, `RefChange`, `UndoableTurn`, `UndoRefused` (why `turn.undo` changes nothing), and the caps `MAX_UNDO_ENTRIES` and `MAX_NOT_COVERED` |
| `src/jobs.rs` | background jobs (phase C): `JobId` (`j1`, `j2`, ... per conversation), `JobState`, `JobStopBy`, `NoticeKind` (from v0.0.15 with `Refused`, the notice of the event `job_refused`), `HeldReason` (why a job notice started no turn), `Watch`, `JobInfo` with the job's port forwards (`PortForward`) and, for a job that the user moved from a running `shell` call with Ctrl+B, `MovedCall` (from v0.0.4; `launcher` says whether the call ran through efr's sandbox launcher) and `waits_input` while its command waits for plain input, and `JobCgroup` (from v0.0.5, ADR 0021: the memory and the CPU time of the job's own cgroup, or why it has none), and `ForwardOutcome`, what efr did with a loopback port that a contained job listens on (the event `job_port_forwarded`); each enum reads an unknown value as `Unknown`; `WAKE_QUESTION`, the start of the summary of a question in a job notice turn, also of the model's question; `BATCH_HEAD` and `BATCH_TAIL` (10 each, v0.0.12): a batch of matched lines in `job_watch_matched` and `job_ended` keeps the first and the last lines of the batch, and counts the lines between them as dropped; from v0.0.17 `HeldReason::words`, the one rule of the words of a held notice (`the hourly limit of all conversations (12) is reached`), `WakeLimitOf` (which hourly limit held it: `conversation` or `daemon`; an unknown value reads as `Unknown`), and `command_line` with `JOB_COMMAND_CHARS` (200), the command of a job as `job_ended` carries it |
| `src/jobs/facts.rs` | from v0.0.17: `JobFacts`, the facts of a job row (`ended`, `matched`, `refused`, `held`; an unknown kind reads as `Unknown`), with `JobFacts::of(&Event)`, `JobFacts::matched` (the facts of a batch of matched lines) and `words`, the one source of the words of the row that efrd writes and each client paints, in its parts (`JobWords`: the head, the first matched line, the exit code, what the surface guard found, the reason of a held notice, the command as the wire has it, `STILL_RUNS` and `OUTPUT_HINT`), so a client can paint and cut each part; `JobWords::parts(GuardForm)` is the one ordered list of the parts (`JobPart`), each with its gap (`JobGap`), from which the painted notice of efrd and the fitted row of `efr` are made; `GuardFound::words(GuardForm)` names what the guard found in its whole form (`it made ~/.config/autostart (quarantined)`), bare (no `(quarantined)`) or short (`git settings and ~/.config/autostart`); `refused_tries` is the words of the tries that the sandbox refused; the caller gives the text of a running time, because this crate reaches no other crate |
| `src/home.rs` | from v0.0.17: `tilde`, the one rule that writes a path below the home directory as `~/...` (`~` for the home directory itself), for the texts of efrd, of each client and of a job row |
| `src/error.rs` | `ErrorCode`, `ErrorBody`, `ErrorFrame`, and `ProtocolError`, the crate's error type |
| `src/event.rs` | `Event`, `EventEnvelope`, `ApprovalDecision` (with `AllowAlways` from phase E), `AlwaysSaved` and `NotSavedReason` (what became of the rule of an `AllowAlways` answer; each reads an unknown value as `Unknown`), `InputWait`, `Usage`, `TurnStop` and `StopReason` (why the model of a completed turn stopped); from v0.0.4 the events of a command that a `shell` call left running in the hidden shell (`shell_command_detached`, `shell_command_input_changed`, `shell_command_ended`), with `ShellCommandEnd` (how it ended) and `ApprovedBy` (who approved its call); from v0.0.12 the model's question (`user_question_requested`, `user_question_answered`, with the types of `question.rs`); from v0.0.13 the `attachments` of `prompt_queued` and `tool_call_completed`, the `unread_attachments` of `turn_started` and the event `attachments_withheld`; from v0.0.16 the `proof` and `quiet` of `tool_call_completed`, and the event `thought_ended` (the end of a phase of reasoning of 2 s or more, with its title or its first words, never its text); each reads an unknown value as `Unknown` |
| `src/method.rs` | `Method` and `ScopeName::for_method` |
| `src/methods.rs` | the types that several methods share: `PageCursor`, `Base64Bytes`, `ConfigFileError` |
| `src/methods/*.rs` | one file per method: its params, and its result or stream item; `hello.rs` also holds `scratch_name_is_of` with `SCRATCH_TAILS` and `SCRATCH_COUNTERS` (from v0.0.17: the end of the name of a dir below `DaemonPaths::scratch_root` that tells a client the `$SCRATCH` of a conversation, with no file read; efr-conversation names the dirs with the same constants); `prompt_send.rs` also holds `RecentCommand` (one of the terminal's recent command lines, which travel like `last_command`), `turn_steer.rs` `LateSteer`, `turn_interrupt.rs` `ResentSteers` and `prompt_withdraw.rs` `WithdrawTarget` and `WithdrawnPrompt`; `conversation_subscribe.rs` also holds `LiveTurn`, the text and the reasoning of the running turn in a snapshot; `device_*.rs` hold the pairing (`device.pair_start`, `device.pair_confirm`), the enroll and the proof of a remote device (`device.enroll`, `device.prove`), and the list and revoke of devices (`device.list`, `device.revoke`); `conversation_context.rs` also holds the parts of the report of what fills the model's context (`ContextPartKind`, `ContextPart`, `ContextItem`, `CountedUse`, `CompactionSummary`, `CompactionBrief`, `CacheSummary`, `MAX_LARGEST`), which hold sizes and labels, never the text of a message; `conversations_recent.rs` also holds `RecentConversation`, one row of the list of `,resume`, which the snapshot and the `changed` items of `conversations_watch.rs` (the feed of the phone's lists, scope `read`) carry too; `shell_status.rs` also holds `BusyShell`, the command that a `shell` call left running in the hidden shell (from v0.0.4), and `ShellCall`, the `shell` call of a running turn that the hidden shell runs now (from v0.0.17); `call_background.rs` holds the move of a running `shell` call to a background job, whose result is `moved` or, for a call outside the sandbox, a `preview` that the user must answer first (from v0.0.4); `conversations_search.rs` (from v0.0.4) also holds the types of a search that `conversation_search.rs` shares: `SearchRow`, `SearchHit`, `SearchLine`, `TextRange` (a half-open range of Unicode code points, which a client cuts to its text), `SearchKind` and `SearchPartial` (each reads an unknown value as `Unknown`), `SearchIndexState` and `SearchStats`; the two search methods need `read`, and efrd answers them only to a peer that is the user's; `conversation_switch_preview.rs` also holds `SwitchCost` (what a switch of the model or the account costs the next turn: `none`, `cold_cache`, `compacts`; an unknown cost reads as `Unknown`); `models_list.rs` also holds `provider_named`, `provider_id_named`, `provider_kind` (the kind of an account id), and `order_by_list` and `group_by_kind`, the one order of the accounts by kind that efrd and every client use; `conversations_list.rs` also holds `ConversationStatus` and, from v0.0.12, `Attention` (`answer`, `terminal`, `failed`; an unknown value reads as `Unknown`), who can act on a conversation, in the optional `attention` of `ConversationSummary`; `question_respond.rs` (v0.0.12) holds `QuestionRespond` and `QuestionRespondResult`, the answer to the model's question (scope `operate`); `attachment_put.rs` and `attachment_discard.rs` (v0.0.13) hold the upload of a file in chunks and its drop (scope `operate`), and `prompt_send.rs` holds `MissingUploads`, the `data` of a `not_found` for uploads that efrd does not have; `device_push_set.rs` (v0.0.13) holds the push token of a phone and `is_expo_push_token`; `admin_push_test.rs` (v0.0.13) holds `PushTestRow` and `PushTestResult` (`sent`, `no_receipt`, `not_sent`; an unknown value reads as `Unknown`); `admin_status.rs` (v0.0.17) also holds `HeldConfig::sentence`, the one sentence of the config hold for efrd and `efr status`, which names the file that changed, with `HELD_PROJECTS`, the entry of `loosens` for a change of `projects.toml`, and `ScratchUsage` and `ScratchDirUsage`, the disk use of the scratch dirs in the `scratch` of `admin.status`, and `SCRATCH_WARNING_BYTES` (5 GiB) with `ScratchUsage::over_limit`, the one limit over which a client warns |
| `src/secret_text.rs` | `SecretText`, typed text such as a password: a plain string on the wire, redacted in `Debug`; its own buffer and each clone's are zeroed on drop, copies made outside it are not |
| `src/frame.rs` | `ClientFrame`, `ServerFrame` |
| `src/framing.rs` | `encode` and `Decoder`: the 4-byte big-endian length prefix, 16 MiB cap |
| `src/schema.rs` | the JSON Schema documents, behind the `schema` feature: `document` (the reference with the method table) and `codegen_document` (the form for code generators, `docs/protocol.schema.json`) |
| `src/web.rs` | the web search of the model, which the provider runs inside the model call (the events `web_call_started`, `web_call_completed` and `turn_web_report` are in `event.rs`): `WebAction` (`search`, `open`, `find`), `WebError` (why a step failed) and `StoredCopyReason` (why the searches of a turn read the stored copy: the mode or the setting), each reading an unknown value as `Unknown`; `WebResult` (a result of a search) and `WebSource` (a page that the answer cites); the caps `MAX_WEB_RESULTS` (20) and `MAX_WEB_SOURCES` (50) and the lengths at which the daemon cuts a query or a pattern (`MAX_WEB_TEXT_CHARS`), a URL (`MAX_WEB_URL_CHARS`) and a title (`MAX_WEB_TITLE_CHARS`) |
| `src/accounts.rs` | the accounts of the model providers: `AccountLimits` (how full the limits of one account are, from its last model call, in `models.list`, `admin.status` and the `limits` draft), `LimitWindow` (a usage window of a plan, with its percent and reset), `LimitReached` and `LimitKind` (a limit that stops the account; an unknown kind reads as `Unknown`); `AccountOut` (the `account_out` of `turn_failed`: why the account of the turn could not serve it, and the other accounts that list its model), `OtherAccount` and `AccountState` (`ready`, `signed_out`, `full`; an unknown state reads as `Unknown`), and `OthersFull` (the other accounts of the model that are full for longer, with the soonest of their resets) |
| `src/fixtures_check.rs` | the samples behind `fixtures/v1/` and their checks (tests only) |

### Wire rules

- A frame on the Unix socket is a 4-byte big-endian length and then one JSON object of
  at most 16 MiB. The WebSocket transport (a later milestone) sends the same JSON
  object as one text message.
- Client frames: `{id, method, params}` and `{cancel: id}`. Server frames:
  `{id, item}`, `{id, end: true}`, `{id, error}` and `{ack: id}`. Every request gets
  zero or more `item` frames and then exactly one `end` or `error`. A unary method sends
  exactly one item.
- `hello` comes first. Both sides send `PROTOCOL_VERSION`; a mismatch fails with
  `protocol_mismatch` before any other method runs.
- Names on the wire are snake_case. Optional fields are left out when empty, unknown
  fields are ignored, and ids are lowercase hyphenated UUIDs. `Seq` and `RequestId` are
  JSON numbers. Timestamps are RFC 3339 strings in UTC. PTY bytes are standard base64.
- Every internally tagged enum uses the member `kind` as its tag.
- Every offset into text counts bytes of UTF-8, never characters or UTF-16 units:
  `offset` of `assistant_message_updated` and of the drafts, and `text_bytes` of the
  snapshot's `live`. `docs/protocol.md` gives examples.
- `conversation.subscribe` with `drafts` also streams `draft` items: parts of a running
  turn before the event log has them. A draft has no sequence number of its own, the
  daemon never stores it, and it is best effort. Its `after_seq` names the last event
  that the turn recorded before it.
- An event of a kind that this build does not know decodes as `Event::Unknown` and
  encodes back to the same JSON, so old readers keep advancing their cursor.
- `ErrorCode` is a closed set; a new code bumps the protocol version. New optional
  fields, capability keys and event kinds do not.
- A new value of an enum that a released client decodes is not additive. The 0.0.10
  and 0.0.11 apps read `ConversationStatus` with a closed list, and one row with a new
  value fails the whole list. So a new state travels in a new optional member, as
  `attention` did in v0.0.12. An enum with the value `unknown` lets each new value
  read as `unknown`, and the app's generator gives such an enum `.catch("unknown")`.

### Turn input: steer, queue, withdraw

The input row of a turn (`render.turn_input` in `efr`) uses `turn.steer`,
`prompt.send`, `prompt.withdraw` and `turn.interrupt`. This section is the contract
between efrd and `efr`. The doc comments of the types say the same per member.

Words:

- A steer is a `turn.steer` that efrd records as `turn_steered`. It is unread until a
  `steering_delivered` event names its seq. A model call reads it after that.
- A queued prompt is a `prompt_queued` event whose turn did not start. Its id is its
  `turn_id`.
- A steer is late when the turn makes no more model calls: the model answered without
  a tool call and steering closed, an interrupt was requested, `turn_id` names a turn
  that does not run, or no turn runs.

efrd must:

1. `turn.steer` without `if_late`: refuse a late steer with `conflict`
   (`NoRunningTurn`), as before. Never record a late steer as `turn_steered`. A steer
   after `turn_interrupt_requested` is late, so the model never reads it.
2. `turn.steer` with `if_late: {kind: "queue", ...}`: in the actor step that finds the
   steer late, record `prompt_queued` with a new `turn_id`, the steer's `command_id`
   and text, the origin of the connection, and the `context` and `settings` of
   `if_late`. Hand `last_command` and `recent_commands` to the turn in memory only, as
   `prompt.send` does.
   The prompt waits behind the queue, or starts at once when no turn runs. The result
   has `queued: true`, the new `turn_id` and the seq of `prompt_queued`. A steer that is
   not late ignores `if_late`.
3. Record `steering_delivered` (`turn_id`, the `turn_steered` seqs in order) before or
   in the same append as the model call that sends those steers. Each `turn_steered`
   is named by at most one `steering_delivered`.
4. `prompt.withdraw`: take one queued prompt out of the queue and record
   `prompt_withdrawn` (`turn_id`, origin of the connection). That turn never starts, and
   `prompt_withdrawn` is its last event: projections, `conversation.subscribe`
   followers and `efr history` must treat it as the end of the turn. Target `turn`:
   that turn. Target `newest_from_tty`: the newest queued prompt whose `prompt_queued`
   context has that `tty`. Errors: `conflict` for a turn that started, ended or was
   withdrawn; `not_found` for a turn that the conversation never queued, and for a tty
   without a queued prompt. Keep a receipt, so a retry with the same `command_id`
   returns the first result.
5. `turn.interrupt` with `resend_steers`, `withdraw_steers` or `withdraw`: do all of
   it in the one actor step that records `turn_interrupt_requested`, in one append, so
   no queued prompt can start and no model call can read a listed steer in between.
   Record in this order: `turn_interrupt_requested`, then one `prompt_withdrawn` per
   withdrawn prompt in queue order, then the `steering_withdrawn` of the steers taken
   back, then the `prompt_queued` of the resent steers.
   - `withdraw`: withdraw each listed turn that is still queued in this conversation.
     Skip the others (started, ended, withdrawn, unknown). Prompts that are not listed
     stay queued, also those of other terminals.
   - `resend_steers`: take the listed seqs that are unread `turn_steered` events of
     this turn. Skip the others. When one or more remain, record one `prompt_queued`:
     a new `turn_id`, the texts joined with `\n` in seq order, `steers` set to those
     seqs, the origin of the connection and the interrupt's `command_id`. Its
     `context` and `settings` come from `resend_as` (`{kind: "queue", context,
     last_command, recent_commands, settings}`, as `if_late`); without `resend_as`, from the interrupted
     turn's own `prompt_queued`. This prompt runs next, before the prompts that wait in
     the queue.
   - `withdraw_steers`: take the listed seqs that are unread `turn_steered` events of
     this turn and that `resend_steers` does not take. Skip the others. When one or
     more remain, record one `steering_withdrawn` (`turn_id`, the seqs in order, the
     origin of the connection). No model call reads them, and the history and the exit
     record leave them out.
   - When the turn does not run, answer `conflict` and do none of it.
   - The result has `resent` (absent when no steer was unread), `withdrawn` (the
     texts, in queue order) and `withdrawn_steers` (`seq` of each `turn_steered` and
     its text, in seq order).
6. efrd implements points 1 to 5. An older efrd ignores `if_late`, `resend_steers`,
   `resend_as`, `withdraw_steers` and `withdraw`, and refuses `prompt.withdraw` with
   `invalid`. `efr` must accept these answers too.

`efr` must:

1. Enter: send `turn.steer` with the followed `turn_id` and
   `if_late: {kind: "queue", context, last_command, recent_commands, settings}`, with
   the values that
   `prompt.send` from this terminal would carry. With `queued: false`, keep the
   result's `seq` as an unread steer. With `queued: true`, keep the result's `turn_id`
   as a queued prompt.
2. Tab: send `prompt.send` to the followed conversation. Keep the result's `turn_id`
   as a queued prompt.
3. `steering_delivered`: move each named steer of this view from the unread list to
   the scrollback, in the style of a user message. `prompt_queued` with `steers`: those
   steers are now that prompt.
4. Esc: send `turn.interrupt` with the followed `turn_id`, `resend_steers` set to the
   unread steers of this view, `resend_as` with the values of point 1, and `withdraw`
   set to the queued prompts of this view. Put the `withdrawn` texts back into the
   input row. When `resent` is present, show the note "interrupted to send your
   message". When the followed prompt did not start yet, send `prompt.withdraw` for
   the queued prompts of this view, the newest first and the followed prompt last, so
   no later prompt can start before it. When the followed prompt gets `conflict`, it
   started: send `turn.interrupt` for it as above.
5. Alt+Up: send `prompt.withdraw` with target `turn` and the newest queued prompt of
   this view. Put the text back into the input row. On `conflict` the prompt already
   started: keep it in the list, so the view follows it until its end event. On
   `not_found`, drop it from the list.
6. Ctrl+C with an empty input row: send `turn.interrupt` with the followed `turn_id`,
   `withdraw_steers` set to the unread steers of this view and `withdraw` set to the
   queued prompts of this view. Hand back to the shell the texts of `withdrawn` and
   `withdrawn_steers` only: a steer that the result does not name was read or is
   still part of the turn. When the followed prompt did not start yet, do as point 4,
   with `withdraw_steers` in place of `resend_steers`.
7. Keep following until the followed turn and every queued prompt of this view ended:
   `turn_completed`, `turn_failed`, `turn_interrupted`, `turn_cancelled` or
   `prompt_withdrawn`. When the connection ends before that, connect again and
   subscribe after the last event shown, so a `turn_cancelled` of a restarted efrd
   puts the text of a cancelled prompt or of an unread steer back into the input
   row. Retry a request that got no answer with the same `command_id`.

Outside the protocol, the zsh plugin gets back the text that is still in the input
row when `efr` ends. The plugin sets `EFR_DRAFT_FILE` to a path in its runtime
directory. `efr` writes the text there as UTF-8, mode 0600, without the leading `, `
and without a final newline. The plugin's `precmd` reads the file, removes it and
pushes `, <text>` with `print -z`. Without `EFR_DRAFT_FILE`, `efr` prints the text as
one muted note.

The plugin also sets `EFR_MODE_FILE` to a path in the same directory. `efr` writes one
mode word there, mode 0600, without a newline: after a turn that ran in the
conversation's `mode_pick` because its prompt named no mode (never `full`), and after
a `conversation.resume` whose result names a `mode` (also `full`). The plugin reads
the file after `efr` returns, removes it and takes only the 4 mode words: after a
resume through its own `,mode` path, which checks the gate of full mode.

### Frozen fixtures

`fixtures/v1/` holds one JSON file per method's params (the `method` and `params`
members of a request frame), per result or stream item variant, per event kind, per
frame shape, every kind of input wait, every mode, and the closed sets of error codes
and scope names. Two tests guard them:

- every sample in `src/fixtures_check.rs` encodes to exactly the bytes of its file;
- every file decodes as its type and encodes back to exactly the same bytes.

Another test fails when a method or an event kind has no fixture, or when a file has no
sample. To change a fixture on purpose, change the sample, rewrite the files and add a
line to the changelog in `docs/protocol.md`:

```sh
cargo test -p efr-protocol --lib -- --ignored --exact fixtures_check::tests::bless_fixtures
```

The comparison is a plain byte comparison of the files, not `insta`: an insta snapshot
file starts with a metadata header, and the phone repository needs plain JSON files.

### The schema feature

`--features schema` builds `efr_protocol::schema::document()`, a JSON Schema document of
every frame, method, result, item and event, for `cargo xtask protocol-docs`, and
`codegen_document()`, the same types as a root and `$defs` with top unions
(`ClientFrame`, `ServerFrame`, `MethodParams`, `MethodResults`), which
`cargo xtask protocol-schema` writes to `docs/protocol.schema.json` for the phone app's
TypeScript generator. That command fails on a tuple (`prefixItems`), which the generator
cannot read, so no wire type may be a Rust tuple in its schema. The
`JsonSchema` derives on the wire types are always compiled, so `schemars` is a normal
dependency: the tidy rule allows `cfg(feature)` in this crate only on the one
`mod schema;` line of `lib.rs`, which rules out a `cfg_attr` derive on each type, and
the alternative, a hand-kept copy of every wire type inside `schema.rs`, would drift.

## Tier

Tier 0. Every crate that speaks the protocol depends on it.

## Allowed dependencies

`xtask/src/deps.rs` allows `efr-stdx`, but the crate uses no workspace crate at all:
`efr-stdx` depends on tokio, and `efr-protocol -> tokio` is a forbidden edge, checked
through every chain of dependencies. So ids are built from a UUID that the caller mints
with `efr_stdx::id::uuid_v7(clock, rng)`, and timestamps come from the caller's `Clock`.

Third-party crates: `base64`, `jiff`, `schemars`, `serde`, `serde_json`, `strum`,
`thiserror`, `uuid`, `zeroize`.

## Invariant

The protocol crate stays free of a runtime and of IO, so any client can compile it and
the framing can be tested without sockets. It is also the only place that knows the
wire form of a type: other crates exchange these types, never hand-written JSON.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-protocol
cargo test -p efr-protocol --doc
cargo test -p efr-protocol --features schema schema
```

The tests use no network, no sockets, no real-time sleeps and no Zig. The framing tests
include a proptest that any split of a byte stream into chunks decodes to the same
frames.
