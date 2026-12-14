# efr-test-support

## Purpose

Light helpers for the tests of every efr crate, so that a test gets time, randomness,
directories, a store and provider traffic from one place and never from the machine.

- `clock`: `TestClock`, an `efr_stdx::time::Clock` that moves only when the test moves
  it. It starts at 2026-10-04T12:00:00Z (`TestClock::START`). `advance`, `set` and
  `advance_to_next_deadline` move it; a sleep ends when the clock reaches its deadline.
  `wait_for_sleeps(n)` waits, without real time, until the code under test is asleep,
  so a test does not race the task it drives. `requested_sleeps` lists every duration
  the code asked for, for backoff assertions.
- `rng`: `TestRng::new(seed)`, an `efr_stdx::rng::Rng` over SplitMix64. The same seed
  gives the same ids, PKCE verifiers and scratch names on every run and every machine.
  The algorithm is written out here, not taken from `rand`, because `rand` does not
  promise to keep a seeded sequence across versions; a test pins the first values.
- `dirs`: `TestDirs`, a throwaway tree with the four efr roots (`config/`, `data/`,
  `state/`, `runtime/`, the layout `just run` uses) and a stand-in `home/`, all mode
  0700, removed on drop. `dirs()` gives the `efr_stdx::paths::Dirs`, `env()` an
  `efr_stdx::env::Env` that names them through `EFR_*_DIR`, and `create_dir` makes a
  working directory for a test and refuses a path that could leave the tree. The root is
  the real path of the temporary directory, so code that canonicalizes a path gets back
  the path the test holds. `TestDirs::new_in` puts the tree below another directory,
  such as cargo's target temp dir, for a test of the `auto` sandbox, which replaces the
  host's `/tmp` with a private one.
- `ndjson`: `Transcript`, the reader and validator of NDJSON transcripts, one `Record`
  per line, each `Entry` with its line number. The kinds are those of the structure
  document: `expect_outbound` `provider_request` and `event`, `emit_inbound`
  `provider_sse` and `client_frame`, `pty_bytes` in either direction (bytes the PTY
  produces come in, bytes written to it go out), and `clock_advance` with `ms` and no
  direction. The reader is strict: an unknown member, a wrong direction, a body of the
  wrong JSON type or bad base64 fails with the line number, because a fixture with a
  typo would otherwise test nothing. `to_ndjson` writes a transcript back with `dir`
  and `kind` first. What a body means is checked by the consumer of the record.
- `store`: `TestStore::open(clock)`, the real `efr-store` over a new private in-memory
  database: the same migrations, writer and read functions as the daemon's, with event
  times from the clock the test passes. PTY recordings, which are files, go to a
  temporary directory removed with the value. `events()` reads the whole log.
- `attachments`: `image(n, width, height)`, the one `Attachment` of the tests (a PNG
  that a tool read, sent as it is), which each test changes with the struct update
  syntax, so a new field changes one place; and `PIXEL_PNG`, the smallest whole PNG.
- `design`: the frames of the terminal design as fixtures, and a check of real output
  against them. `cargo xtask design-frames` writes `fixtures/design/TM-<board>.jsonl`
  from the export of the design boards (one JSON object for each frame: its board,
  number, caption, columns, depth, the truecolor frame it draws in another depth, and
  its rows with their segments, fill and live flag; each colour resolved for the
  depth: `#rrggbb` in truecolor, an ANSI slot in 16 colours, none without colour). It
  drops the frames that lose and makes the corrections of the build spec (the module
  of the xtask lists them). The board `TM-Web` (web search) came later and keeps only
  its chosen looks: frames 3 and 5 lose their rejected rows, frame 13 loses today's
  end line, and frame 11 is the `NO_COLOR` form of frame 10. The 0.0.12 frames come
  after the older frames of their boards: `TM-Questions` 12 to 29 (20 and 21 are
  frame 15 in 16 colours and without colour, 25 and 26 frame 22), `TM-Endings` 23 to 33
  and `TM-Commands` 7. The older frames of those boards stay as they were checked in;
  the canvas changed some of them since, so an export adds only the new frames to them.
  `TM-Narrow` (0.0.14) keeps only its frames "after": a finished row does not depend
  on the width of the window. `TM-Live` 6 says `reviewer checks`, as the newer board
  LN7-Calls 1 draws it, with its detail cut to the room that is left (G10 of r017
  slice 2). An export from the design folder writes the other TM boards with the
  changes of the canvas since they were checked in, so a step that changes one TM
  board keeps only that file.
  The Lanes build (r016) adds two kinds. `LN5-<board>.jsonl` and `LN6-<board>.jsonl`
  are frames of the Lanes boards (`--from research/r016-lanes`) with the corrections
  F1 to F11 of its plan and its fix round, in truecolor, 16 colours and `NO_COLOR`;
  the light frames and the rounds that lost are not there. The boards LN5-Imv,
  LN5-Long, LN6-Depths, LN6-Full and LN6-Rules were fixed for 0.0.17 (r017 slice 2,
  D10): they draw the corrections of r016 themselves, so only F4 and F5 stay, with G6
  and G8 for the allow row and the command row of LN5-Imv 2 and 4, G9, which takes
  the time `0.0s` from the rg error of LN6-Fail 9 (a failure under 0.1 s shows no
  time, D14), and G11, which puts the `sandbox:` row of the rex probe, a call with the
  view of the session bus, under its command in LN6-Rules 1 and 2 (`v-rex-*`, D6).
  `LN7-<board>.jsonl` and `LN8-<board>.jsonl` (r017 slice 2, from the same folder)
  keep the frames of the kept list of the xtask, each by number and caption, with the
  corrections G1 to G5 and G7 of the plan of slice 2: today's look and the options
  that lost are not there. G1 cuts the label of LN7-Calls 13 after its last whole word
  (`enable rex and check…`), as a row of work cuts a label, not in the middle of a word
  as the plan drew it. G12 moves the `↪` row of LN8-Pickup 2 columns in, into the
  lane, where the view writes it (as LN7-Wake draws its `↪` row), so at 60 columns the
  row with no mode part drops `in app` too, the ASCII row (its mark `=>` is one cell
  wider) cuts its title at its words, `"fix the...test"`, and no blank row stands
  between it (or the fallback row under it) and the first call. G13 wraps the
  quarantine card of LN8-Floor 7 to 9 as every card wraps: the row that a text row
  goes on in (`moved to quarantine`) stands at column 6, 2 columns further in than the
  rows of the card (TM-Questions 11), and in frame 9 the title goes on after its last
  word that fits (`... that the last`, then `command made`). The phone board AP-Floor is not exported.
  `fixtures/design/lanes/<name>.txt` are plain
  frames: text with no look, one file for each name of `LANES_FRAMES`, cut from the
  boards (a row with only U+200B is an empty row). `Frame::plain(name)` reads one, and
  `LANES_FRAMES` names the board frames that draw it, which a test keeps equal.
  The frames of the long turn and of `,last` (`long-*-note`, `last-*-note`) show the
  text before the first edit as a lane note, as their boards of 0.0.17 draw it.
  `long-100-cautious` is the push of the long turn in `cautious`, where it asks first.
  `frame.row(start)` finds a row by the start of its text, so a test names
  "the fold row" and not a number. `assert_text(frame, range, real)` compares the
  text of a row range only; `assert_rows` does the same for a plain frame.
  `design::turns` gives the turns of the frames as scripts of events, each with the
  time after the prompt at which efrd sends it: `rex()` for `rex-100` and `rex-60`
  (and for `v-rex-100` and `v-rex-60` of `efr history -v`, with its thought row and the
  output of its probe),
  `talk()` for `talk-100` and `talk-60` (the rex turn with a text before each call),
  `imv_first()` and `imv_follow_up()` for the two turns of `imv-100` and `imv-60`
  (the second with the exit of its shell call, which opens `~/.config` for
  `~/.config/imv/config`, and the allow of the reviewer; `imv_config()` is the file
  that the exit writes),
  `long()` for the calls, the edits with their diffs (1 line of context after each
  change), the steer (with its `steering_delivered`, whose seqs a player fills in), the
  model's question and its answer (`LONG_QUESTION`), the call that the user moves to
  job j4 (`LONG_WORKSPACE`) and the push (`LONG_PUSH`) of `long-100-*` and
  `long-60-*`; in `auto` the push asks nothing, and `long_cautious()` is the same turn
  in `cautious`, where the user allows the push (`long-100-cautious`). `long()` is also
  the turn of `last-100-*` and `last-60-*` (`,last`,
  with `LONG_PROMPT`, its thought row, its output lines and the tokens of its done row),
  `probe()` for `fold-cmd-probe`, `ends_forced()` and `ends_some_forced()` for the two
  turns of LN8-Ends (B), whose files another program also changed (all of them, then 1
  of 3, `undo.forced`), `clean_home()` for the calls of LN7-Calls 5 in `full` (a
  delete of `YAY_FILES`, 1 812 files, of which efrd lists 50, and the refused delete of
  the home directory), `suite()` for the call of LN7-Calls 6 (a failed test run whose
  output has `SUITE_EARLIER`, 212, lines with text before its last 3), `rex_status()`
  for the call of LN7-Calls 4 (`REX_STATUS` in the sandbox with the view of the session
  bus, so the full form shows its `sandbox:` row), `rex_one_command()` for the call of
  LN7-Calls 3 (efr refuses `REX_ENABLE` with `ONE_COMMAND_REFUSAL` and the kind
  `one_command`), `refused_deletes()` for the calls of LN8-Refusals 1 A and 2 in
  `full` (each line of `REFUSED_DELETES` with its kind from `delete_kind`;
  `REFUSED_DELETE_FRAMES` names the frames and their first line), `rebuild()` for the
  turn of LN8-Refusals 1 B in `full` (the refused `rm -rf "$BUILD"/*` between a read, a
  delete of 318 files and a build), `stopped_clean()` for the turn of LN8-Refusals 3 A
  in `full` (an interrupt stops `STOPPED_DELETE` after it deleted `STOPPED_FILES`, 212,
  files; its end has `interrupted`, and `turn_interrupted` names the files in
  `stopped_call`), `notice_events()` and `held_notice(limit_of)` for the job events of
  LN7-Notices (the ends of j3, j4 and j2, the matched lines of j5 and j6, and the held
  notice of j7 by the limit of all conversations, 12, or of this one, 6),
  `notices_turn()` for the turn of LN7-Notices "At the next prompt", where the notices
  of those jobs ride with their facts, `floor_job(kinds)` and `floor_turn(kinds)` for
  the job j3 that the surface guard stopped in LN8-Floor 2 (`FloorKinds::Git`,
  `Folder` or `Both`, whose changes `floor_changes(kinds)` gives) and the turn where
  its notice rides, `floor_question(kinds)` for the turn of LN8-Floor 1 A, where the
  quarantine question about those changes asks and the user leaves them in quarantine
  (`FLOOR_MKDIR`, `FLOOR_LEFT`), `background_job(answer,
  split)` for the b1 turn of the real run of slice 1 (a background job that ends
  before the answer or while it streams), `wake(conversation, answer)` for the turn of
  LN7-Wake that the notice of job j1 starts (a read of its output in the scratch dir
  of `conversation` under `SCRATCH_ROOT`, then `WAKE_FINISHED`, `WAKE_LONGER` or,
  with no answer, the failed login of `WAKE_FAILED`), `pickup(mode)` for the turn of
  LN8-Pickup in the mode of the picked-up conversation `PICKUP_TITLE` (`full` runs as
  `auto` with the fallback of a carried full mode; a read, then `PICKUP_ANSWER`), and
  the commands and purposes of their shell calls
  (`REX_FIND`, `IMV_WRITE`, `LONG_TEST`, ...) for a test of one row. Each turn but
  `long_cautious()`, `clean_home()`, `refused_deletes()`, `rebuild()`,
  `stopped_clean()` and `pickup(mode)` runs in `auto`
  (`auto()`), in a project, so its calls that changed nothing fold. A step that
  tests more rows of a frame adds the events of those rows.
  `Frame::load(board,
  number)` reads a frame;
  `cells(ansi)` reads real output as a terminal shows it (SGR, `ESC [ K` and its fill,
  OSC 8); `soft_wrap(out, cols)` wraps a logical line by cell, as a terminal of `cols`
  columns does; `expect(frame, depth)` gives the board's own frame of a `Depth` or
  derives it from the truecolor frame through one table, and gives a row that a board
  fills to the edge tinted under its text and 1 column after it (`narrow`), because
  TM-Narrow wins over the older boards; `assert_rows(frame, range, real,
  depth)` compares text, colour and attributes cell by cell and names the first row
  that differs. `DESIGN_ROLES` gives the 16 roles of efr's palette with the colours of
  the design. `DESIGN_THEME` is the folder of the theme of the design system
  (eggfriedrice): copies of its generated files `efr/eggfriedrice.toml`,
  `bat/eggfriedrice.tmTheme` and `bat/eggfriedrice-ansi.tmTheme`, which a change in
  the design system copies here again. The module does not depend on `efr-render`.
- `fixtures`: `fixtures::path(file!(), "case.ndjson")` is the file in the `fixtures/`
  directory of the crate that holds the calling test, found from `file!()` and never
  from the current directory. `crate_dir` and `dir` give the crate and its fixture
  directory. The file need not exist yet, so a bless step can write it.
- `redact`: `Redactor` replaces the values of one run with placeholders: the
  temporary working directory (`<CWD>`), the scratch path (`<SCRATCH>`), the host name
  (`<HOSTNAME>`), the temporary root (`<TMP>`) and RFC 3339 timestamps
  (`<TIMESTAMP>`). Values match only as whole names, and the longer of two overlapping
  values wins. `restore` puts the real paths back into inbound records. Both work on
  text and on every string and key of a JSON value. `TestDirs::redactor` starts one
  with the temporary root registered.
- `replay_provider`: `ReplayProvider`, an `efr_provider::Provider` driven by a
  transcript. Each `provider_request` record and the `provider_sse` records after it
  form one exchange. Each call to `stream` takes the next exchange, compares the
  request with the record as JSON after redaction on both sides, and streams the
  answer with placeholders restored. Records of other kinds are left to the scenario
  driver of `efr-test-daemon`. The answer format is canonical: each SSE `data` field
  is an `efr_provider::ProviderEvent` in its serde form, and an event of type `error`
  ends the answer with a `ProviderError` (`unauthorized` with an optional `message`,
  `rate_limited`, `not_logged_in`, `incomplete`, `overloaded`, `unknown_model` with
  its `model`, as a provider that does not serve the model, or `api`). An `api` error goes through
  `ProviderError::api`, as a real provider's does, so the code
  `context_length_exceeded` or the status 413 gives `ContextOverflow`. A request that
  does not match, or that
  comes after the last exchange, fails with `ProviderError::Api` and code
  `replay_mismatch` or `replay_exhausted`, not with a panic, because the code under
  test may run in a task whose panic the test never sees. `finish()` then reports the
  line, the JSON pointer of the first difference and both bodies, or the exchanges
  that were never requested. `paced()` holds each `provider_sse` record until the
  harness reports through `handled_through(line)` that it has handled the records
  before it, for an interrupt in the middle of an answer. `with_models(list)` makes
  `models()` answer that list, such as a model that changes files with `edit`; the
  list is empty by default. `with_web_search(support)` makes `web_search(effort)` answer
  `support`, so a turn in a mode that allows web search sends the hosted web tool and
  the expected request names it in `hosted`; a provider has no web tool by default.
  `with_web_fetch_limited()` makes `web_fetch_limited()` true, as for a Claude model,
  so a turn outside `full` gets the preamble's line of URLs.
  The canonical events of a web step (`hosted_call_start`, `hosted_call_end`,
  `citation`) replay as any other event. The transcript is validated
  when the provider is built, so a broken fixture fails before the test runs. A
  provider's own wire format, such as the Responses API, is replayed at the HTTP level
  with wiremock instead.
- `paced_model`: `PacedModel`, an `efr_provider::Provider` for the streaming benches.
  Each call takes the next script of `PacedDelta`s and hands each delta over at its
  real time after the call, from a task of its own into a queue with no limit, as a
  socket takes bytes while its reader is busy. `calls()` gives when each delta went
  out (`PacedCall`), in the Unix nanoseconds of `efr_stdx::mark::now_ns`.
- `search_corpus`: `SearchCorpus::new(size, seed)`, a seeded corpus of conversations
  for the search benches, as `efr_protocol::Event`s per turn and no type of
  `efr-store`. `CorpusSize::S` is 100 conversations of 10 turns, `L` 1,000 of 20 and
  `Xl` 10,000 of 5. A turn holds a prompt of about 200 bytes, three answers of about
  1 KB (each first streamed in four deltas) and eight `shell` commands of about 80
  bytes with an output of about 400 bytes each. The tail: 2% of the commands carry a
  heredoc of about 2 KB, 1% of the answers are about 20 KB, and one prompt in 1,000
  turns is about 100 KB. The words come from a Zipf vocabulary of 5,000 made-up words
  (`word(rank)` gives one), with paths, identifiers and numbers. The corpus makes each
  conversation when asked, so corpus XL never sits in memory. A change of the output
  increases `CORPUS_VERSION`, which names the cached corpus files.
  `SearchCorpus::file` builds the store file of the events once per size, seed, schema
  and `CORPUS_VERSION` below a dir that the caller names, the one file of the search
  benches of `efr-store` and efrd; `SearchCorpus::file_name` gives the name of a file
  of another shape, such as the indexed file of the store's benches.
- `perf_corpus`: `PerfCorpus::new(size, seed)`, a seeded corpus of long conversations
  for the `bench_perf_*` benches, as `PerfTurn`s with their events and their saved
  messages. `PerfSize::S` is one conversation of 20 turns, `M` one of 200, `L` one of
  2,000 with a summary compaction through turn 1,990, and `Xl` 20 conversations of the
  `L` kind, interleaved by turn. `PerfCorpus::of_shape` takes any `PerfShape`. A turn
  holds 48 events: the prompt, five answers in deltas, four `shell` calls with four
  output updates each, and the end. `PerfTurn::batch` is the batch of the turn with
  its messages, as the conversation actor saves them: the prompt with a preamble, each
  answer with its tool call and its Responses items in `provider_raw` (with about
  600 bytes of encrypted reasoning), and each tool result. The compaction goes into the
  turn six turns after its cut, so the writer drops the saved messages before the cut
  as in efrd. `write` and `write_turns` append the corpus to a store.
  `PerfCorpus::file` builds a store file once per shape, seed, schema and
  `PERF_CORPUS_VERSION` below a dir that the caller names, and `copy` gives a copy of
  it for a test that writes. `open_store_file` opens a store file without backups, and
  `copy_store_file` copies a store file of either corpus into a new temp dir. The
  L file holds about 50 MB of events; the XL file is about 2 GB and takes about
  90 s to build once.
- `bench`: the shared parts of the `bench_perf_*` benches. `bench::run(warmup, runs,
  f)` and `run_async` time a body; `Stats::of(samples)` gives the min, p50, p95, max
  and mean; `slope(points)` gives the exponent `k` of a cost that grows as `n^k`, so a
  bench can fail when a linear path turns quadratic. `Memory::of_self()` and
  `Memory::of(pid)` read `VmRSS` and `VmHWM` from `/proc`, and `reset_peak()` sets the
  peak back through `/proc/self/clear_refs`, so memory needs no counting allocator and
  no allocator hook. `Report` collects the lines of one bench: `finish()` prints them to
  stderr after the load average and the CPU governor, and, when `EFR_BENCH_OUT` names a
  directory, appends one JSON object per line to `<dir>/<bench>.jsonl`. The search
  benches print their own lines with `print_lines`, after the load average.
- `wait`: `Wait`, a poll of a condition that another task or thread makes true:
  `Wait::new("the notice").until(|| ...)`, `until_some` for a value, `until_some_async`
  for a check that awaits, `until_ready` for one future such as a read from a socket,
  and `until_blocking` for a thread outside the runtime. The
  first polls only yield, later ones sleep 2 ms, and after a real time limit
  (`WAIT_LIMIT`, 10 s, or `limit(..)`) the wait fails with `TestSupportError::TimedOut`,
  which names what it waited for. A test uses it in place of a loop that counts yields,
  which passes on a fast machine and fails on a busy CI runner. A check that something
  did not happen still lets the other tasks run for a while and then looks once.
- `tailscaled`: `FakeTailscaled`, tailscaled's LocalAPI on a Unix socket in a
  temporary directory, for the tests of efrd's remote listener (`remote.tailscaled_socket`
  names `socket()`). `status` answers the status that the test set (a running node with
  a TUN device at `SELF_IP` by default; `set_status(None)` makes it fail), `whois` the
  identity that the test set for every peer (the phone's node `PHONE_NODE` of `USER` by
  default; `set_whois(None)` answers 404), and the watch of the IPN bus sends the status
  as `InitialStatus`, then each line of `push`, until `end_watches`. `seen` lists the
  target of each request. `status`, `whois` and `sharee_whois` build the answers, so a
  test sets the self node, a tagged node, a sharee node or another user. The whois does
  not look at the peer address, so a test connects from `127.0.0.1` as any node.
- `error`: `TestSupportError`, the crate's one error type.

## Tier

Tier 1. Kind `dev`: crates name it under `[dev-dependencies]` only, and no shipped
binary links it.

## Allowed dependencies

`efr-protocol`, `efr-store`, `efr-provider` and `efr-stdx`. `xtask/src/deps.rs` holds
the allowlist.

Third-party crates: `async-trait`, `base64`, `futures`, `jiff`, `serde`, `serde_json`,
`tempfile`, `thiserror` and `tokio`.

## Invariant

- This crate never depends on `efr-daemon`, `efr-cli` or a holder binary, directly or
  through another crate (a forbidden edge in `xtask/src/deps.rs`). `TestDaemon` and the
  scenario driver live in `efr-test-daemon`, so a leaf crate's tests never compile the
  daemon and never link two copies of a library.
- No test reaches the machine's tailscaled: `FakeTailscaled` is the one LocalAPI of
  the tests, on a socket in a temporary directory.
- Nothing here reads the wall clock. The one wait on real time is the limit of `Wait`,
  which decides only when a test that would fail stops waiting, never the result of a
  test that passes; code under test still takes a `Clock`.
- The `TestRng` sequence never changes: fixtures hold ids made from it, and a test pins
  its first values.
- The transcript format is defined here, in `ndjson`. A recorder in a shipped binary
  may not depend on this crate, so it must write the same shape;
  `Transcript::to_ndjson` is the reference for it.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-test-support
```

The clock tests poll sleeps and timeouts by hand and drive one spawned task with
`wait_for_sleeps`. The generator tests pin the published SplitMix64 values and one
UUIDv7 made from `TestClock` and `TestRng`. The transcript tests parse every record
form, run a decision table of invalid lines against the problem each one names, and
check with a proptest that any transcript survives writing and reading. The fixture
tests find `fixtures/transcripts/single_exchange.ndjson` from `file!()`. The store tests
append through the real writer and read events and a recording back. The redaction tests
cover whole-name matching, the timestamp grammar in both directions, and a proptest that
`restore` undoes `redact`. The replay provider tests replay the fixture through
`Arc<dyn Provider>`, check the failure reports, map every error event, validate broken
transcripts, and step a paced answer with `handled_through`. The corpus tests pin the
first words and the first id of a seed, the turn shape and the tail of corpus S, and
the Zipf share of the most common word. The perf corpus tests check the turn shape,
the seed, the order of interleaved conversations, and that a compaction drops the
saved messages before its cut in a real store. The wait tests see a
condition made true by a task, by a thread after real time and through an awaited
check, a future that is ready or hangs, and check the error at a short limit. The
fake tailscaled tests read its status, whois and IPN bus watch over its socket. The
turn script tests check that each script is one turn whose times rise and whose calls
start before they end. They use no network and no Zig, and only
the wait tests sleep, for at most a third of a second.
