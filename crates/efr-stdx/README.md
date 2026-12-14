# efr-stdx

## Purpose

Small extensions of `std` that every efr crate may use. This crate is the one place
where the workspace touches ambient process state: the wall clock, timers, OS
randomness, environment variables, child processes and the XDG directories.

Modules, in the order of the milestone 1 file map:

- `paths`: `Dirs { config, data, state, runtime }` and the socket, `daemon.json` and
  lock file paths. Each root is its `EFR_*_DIR` variable, else `$EFR_HOME/<root>`,
  else `<XDG base>/efr` through `etcetera`; the runtime root falls back to
  `/run/user/<uid>/efr` when `XDG_RUNTIME_DIR` is unset and that directory is the
  user's own with mode 0700. `Dirs::resolve_with_sources` also says where each root
  came from (`RootSource`), for `efr paths` and `admin.status`.
  `Dirs::checked_socket_path` refuses a socket path longer than the 107 bytes a Unix
  socket holds.
- `time`: the `Clock` trait (`now`, `sleep`, `timeout`) and `SystemClock`, the only
  caller of `SystemTime::now` and `tokio::time::sleep`; `Stopwatch`, the time of one
  phase in milliseconds for the `phase` debug lines of a call.
- `rng`: the `Rng` trait and `SystemRng`, a ChaCha12 generator seeded once from the
  operating system.
- `process`: `command(program, cwd)`, the only constructor of a child process. It
  sets the working directory and `PWD`, and removes the systemd variables of the
  daemon's own unit and the private variables below.
- `fs`: `write_atomic` (temporary file, flush, rename, flush the directory),
  `create_private` (a new file with mode 0600), `claim_dir` (a non-recursive
  `mkdir` with mode 0700, where an existing entry means taken) and `LinkedFile`, the
  file that `config.toml` and the project registry are changed through: read and
  written behind a symbolic link (a link to nothing is refused), and written only when
  it did not change since it was read. `tree_bytes(dir, measure)` adds up what is
  below a dir with no link followed: the length of each file (`Measure::Length`, the
  limit of the sandbox's cache layers) or the disk use from the block count
  (`Measure::DiskUse`, the use of the scratch dirs).
- `env`: typed access to the `EFR_*` variables below; the only reader of the process
  environment.
- `text`: `is_format`, true for a Unicode format character (category `Cf`), which
  draws nothing or turns the text around it; efr shows a stand-in for it in each
  command, path and model text on the user's screen. `one_line(text, max)` gives one
  line of at most `max` characters: a control character becomes a space, a format
  character U+FFFD, and a longer text ends with `...`. `notice_body(place, what)` is
  the one rule of the body of a desktop notice: `<place>: <what>`, with each control
  and format character replaced, cut to `NOTICE_BODY_MAX` (200) characters. efrd (the
  wake of a waiting prompt) and `efr` (the notice of a wait and of the end of a turn)
  both use it, with the two phrases that they share: `QUESTION_WAITS` (`a question
  waits`) and `INPUT_WAITS` (`a command waits for input`). The other texts that efrd
  and `efr` both write: `span(seconds)` (`4m 12s`), `elapsed(time)` (a running time,
  `42s`, `4m 02s`, `1h 05m 00s`, in the status row and a job row), `notice_ended(place, took,
  failed)` (the body of the end of a turn), `byte_size(bytes)` (`14 KB`, `2.1 MB`, for
  the label of an attachment and its row), `omitted_marker(n)` (`[... N bytes omitted
  ...]`, the one marker of a cut output) and `hex(bytes)` (lowercase hex, for a
  SHA-256 and a random id).
- `media`: `sniff(head)`, the type of a file from its first bytes (PNG, JPEG, GIF, WebP
  or PDF), with `MediaType::as_str` (`image/png`), `name` (`PNG`, for a text) and
  `extension` (`png`): the one table of magic bytes and type names of `efr-tools`,
  `efr-media`, efrd and `efr clip`.
- `thread`: `spawn_named(name, stack_size, f)`, a named std thread.
- `panic`: `quiet(f)` runs `f` with the panic message hidden on its thread, and
  `install_quiet_hook()` puts a hook before the current one that, inside `quiet`,
  writes only the thread and the place of a panic. A panic message can quote its text,
  so code that holds a secret before its redaction or a search query runs inside
  `quiet`.
- `id`: `uuid_v7(clock, rng)`, a version 7 UUID whose time and random bits both come
  from the injected `Clock` and `Rng`.
- `mark`: the timing marks of the latency benches (`hit`, `hit_for`, `value`, `text`).
  They are off by default, and a mark that is off reads one atomic. A bench keeps them
  in memory (`enable`, `drain`) or in a file that `efrd` and `efr` share
  (`enable_file`, `EFR_MARK`). No mark stands on a hot path (`feed`, `vt_write`, the
  PTY reader).
- `shell_words`: a zsh command line, read from its text only. It runs no shell and
  never fails. `split(line)` gives each simple command with its words, assignments
  first, the files of its redirections and how it joins the command before it
  (`Joint`); the commands inside substitutions, groups and the body of a
  here-document count too. The shell tool of `efr-tools` declares each path that the
  split finds as a requirement of the call, so a change of the split can change a
  permission decision. `split_with_scratch` reads `$SCRATCH` at the start of a word as
  the scratch dir of the conversation. `facts(line)` is a second pass that changes no
  split: the number of top-level pipelines, their programs with a count (`which`,
  `systemctl` 2, `rg` 3), the line count of the here-documents, the byte offsets
  after each top-level `;`, `&&`, `||` and newline, and the last command with its
  stderr (`Terminal`, `Hidden` or `Elsewhere`) and the pipelines before it in its
  `&&` or `||` list (`Probe`, `Cd` or `Other`). The last command also says whether
  its list starts the line (`starts_line`) and whether a pipeline of the list has more
  than one stage (`piped`): when the list starts the line and nothing is piped, no zsh
  option (`errexit`, `errreturn`, `pipefail`) can change its exit code.
  `Stderr::and` joins the stderr of two stages. `is_probe(stage)` is true for a
  command that only answers with its exit code: `rg`, `grep`, `which`, `type`,
  `test`, `[`, `[[`, `diff`, `cmp`, `pgrep`, `pidof`, `command -v`, `git grep`,
  `git diff --quiet` and `systemctl is-*`. The view of a call names a long command by
  its programs, and the quiet rule of a probe reads the last command.
  `GIT_VALUE_OPTIONS` lists the options of git itself that take a value.

The error type of every module is `StdxError`.

## Tier

Tier 0, the bottom of the workspace. Every other crate may depend on it.

## Allowed dependencies

No workspace crate, ever. Every crate depends on this one, so an edge out of it would
make a cycle or pull a heavy crate into every build. `xtask/src/deps.rs` holds the
empty allowlist.

Third-party crates: `etcetera`, `jiff`, `rand`, `rustix` (the user id, for the
`/run/user/<uid>` fallback), `thiserror`, `tokio`, `uuid`.

## Invariant

Time, randomness, the environment and child processes enter the workspace only here.
`clippy.toml` denies `SystemTime::now`, `tokio::time::sleep`, `std::env::var` and
`Command::new` in every crate and names the replacement in this one. The replacements
are traits (`Clock`, `Rng`) or narrow functions (`env::var`, `process::command`), so
other crates receive time and randomness by injection and their tests never wait on
real time.

## Environment variables

`efr_stdx::env::Var` lists every variable that efr reads, and a test checks that this
table names the same set. An empty value counts as unset.

| Variable | Meaning |
|---|---|
| `EFR_LOG` | The tracing filter for `efrd` and `efr`, in `EnvFilter` syntax. |
| `EFR_SCREEN` | The screen backend: `vt100` or `ghostty`. |
| `EFR_HOME` | An absolute path below which every root lives, in `config/`, `data/`, `state/` and `runtime/`. Each root's own variable wins over it. |
| `EFR_CONFIG_DIR` | An absolute path that replaces `$XDG_CONFIG_HOME/efr`. |
| `EFR_DATA_DIR` | An absolute path that replaces `$XDG_DATA_HOME/efr`. |
| `EFR_STATE_DIR` | An absolute path that replaces `$XDG_STATE_HOME/efr`. |
| `EFR_RUNTIME_DIR` | An absolute path that replaces `$XDG_RUNTIME_DIR/efr`. |
| `EFR_OPEN_BROWSER` | A flag. When it is on, `efr login openai` opens the login URL in a browser. |
| `EFR_TEST_ZSH` | A flag. Tests that drive a real zsh run only when it is on. |
| `EFR_TEST_SBX_BIN` | An absolute path to a built `efr-sbx`. The sandbox tests that need the real launcher run only when it is set; `just test-sandbox` sets it. |
| `EFR_TEST_PROXY_HOSTS` | Test names and the servers behind them, such as `registry.test=127.0.0.2:41001,git.test=127.0.0.3:41002`. An `efrd` built with the test seams sends its proxy's connections for those names to those servers and refuses every other name. Only the smoke sets it. |
| `EFR_TEST_SYSTEM_BUS` | An absolute path to a test's own system bus socket. An `efrd` built with the test seams uses it as the system bus, for the bus filter and for an approved whole bus; without it, that `efrd` has no system bus. Only the smoke sets it. |
| `EFR_TEST_SESSION_BUS` | An absolute path to a test's own session bus socket. An `efrd` built with the test seams uses it as the session bus; without it, that `efrd` has no session bus. Only the smoke sets it. |
| `EFR_BENCH_PROJECT` | An absolute path to the project in which efrd's bench `shell_call_phases_in_a_project` runs its calls. Without it, the bench makes a small git repository. |
| `EFR_MARK` | An absolute path to a file. `efrd` and `efr` append their timing marks (`efr_stdx::mark`) to it, one line for each mark. The streaming benches set it for the processes that they start. Without it, the marks are off. |
| `EFR_RECORD_STREAMS` | A flag. When it is on at the start of `efrd`, efrd writes the body of each model request and the stream of its answer to files below `<state dir>/streams/`, one directory for each start: `<n>.request.json`, `<n>.response.sse` and `index.jsonl`. It never writes a header, so no token, API key or cookie. The files hold your prompts, the output of tools and the answers, so they are private: the directory has mode 0700 and each file 0600. efr never sends them anywhere; delete them when you are done. Off by default. |
| `EFR_EXPO_PUSH_URL` | An `http` or `https` URL that replaces `https://exp.host` for the push requests of `efrd`. efrd reads it once at its start and writes a warning to its log when it is set. Only the tests and the smoke set it, to a fake push server. |
| `EFR_EVAL_CASES` | An absolute path to the cases of the live reviewer eval (`just eval-reviewer`). Without it, the eval does not run. |
| `EFR_EVAL_OUT` | An absolute path where the live reviewer eval writes one result line per case. |
| `EFR_EVAL_ANTHROPIC_KEY` | The Anthropic API key with which the live reviewer eval asks the real reviewer model. It stays out of every child process. |
| `EFR_MODE` | The permission mode that `efr send`, `efr new` and `efr settings` ask for: `manual`, `cautious`, `auto` or `full`, or `default` for the mode of the config. A flag wins over it. The zsh plugin hands over the terminal's choice in it. |
| `EFR_MODEL` | The model that `efr send`, `efr new` and `efr settings` ask for. A flag wins over it. The zsh plugin hands over the terminal's choice in it. |
| `EFR_EFFORT` | The reasoning effort that `efr send`, `efr new` and `efr settings` ask for. A flag wins over it. The zsh plugin hands over the terminal's choice in it. |
| `EFR_CONTEXT` | Private. The shell context JSON that the zsh plugin hands to `efr send` and `efr new`. |
| `EFR_LAST_COMMAND` | Private. The last command line of the user's shell, from the zsh plugin to `efr send` and `efr new`. |
| `EFR_RECENT_COMMANDS` | Private. The recent command lines of the user's terminal as a JSON array, from the zsh plugin to `efr send` and `efr new`. |
| `EFR_PROMPT` | Private. The prompt that the zsh plugin hands to `efr send` and `efr new`. |
| `EFR_TERMINAL_BG` | `dark` or `light`: the background of the terminal, for `render.theme = "auto"`. The zsh plugin asks the terminal once when it loads (OSC 11) and sets it; set it by hand to skip the question. |
| `EFR_DRAFT_FILE` | An absolute path. `efr send` and `efr new` write the text that is still in the input row of a turn there when they end. The zsh plugin sets it and puts the text back on the command line. |
| `EFR_MODE_FILE` | An absolute path. `efr send` writes the mode there that a turn took from the conversation, and `efr resume` the mode of the conversation that it resumed. The zsh plugin sets it and gives the mode to the terminal. |
| `EFR_CORNER` | A flag. On when the user's zsh prompt has efr's corner (`efr_corner`), which shows the scope and the permission mode. The zsh plugin sets it for `efr send` and `efr new`; the status row of the turn then shows neither of them again. |
| `EFR_SHOWN_MODE` | The permission mode that the prompt of the terminal showed when you sent the prompt. The zsh plugin sets it for the one `efr` command. The pick-up row of a turn names the mode of the conversation only when it is not this mode. |
| `EFR_TERMINAL_MODEL` | The model that you picked for this terminal with `,model`. The zsh plugin exports it while the pick is set. `efr models` marks its row with `+`. |
| `EFR_RESUME_WORDS` | Private. The words of `,resume` that are not an option, such as the words of a search, which the zsh plugin hands to `efr resume`. |
| `EFR_QUEUED_PROMPTS` | Private. The prompts that `efr send` and `efr new` queue behind the prompt, one per line. The zsh plugin hands them over for a paste whose lines are all `,` prompts. |
| `EFR_CLIP_EVENT` | Private. The paste event of the terminal (OSC 5522) that the zsh plugin hands to `efr clip`, with the one-time password of the clipboard read. |

A flag accepts `1`, `true`, `yes` or `on` for on and `0`, `false`, `no` or `off` for
off, in any letter case. Any other value is an error.

The private variables (`Var::PRIVATE`) carry what the user typed. They travel in the
environment and not as arguments because any local user can read a command line in
`/proc/<pid>/cmdline`, while `/proc/<pid>/environ` is readable only by the process's
own user. `process::command` removes them from every child, and `Env`'s `Debug` shows
their values only by length.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-stdx
cargo test -p efr-stdx --doc
```

The tests use no network, no real-time sleeps and no Zig.

The tests of `shell_words` are tables of lines with their split and their facts, and
property tests: any text splits, and any bytes give facts without a panic. The bench
of `facts` is in `efr-tools` (`bench_perf_line_facts`), because this crate cannot use
the bench helpers of `efr-test-support`.
