# Permission modes

<!-- sources: README.md "The auto mode", "The full mode", "Use" (`,mode` bullet, approvals); docs/permissions.md "Permission modes", "How the engine decides", "Path classes", "The built-in rules", "Full mode"; docs/config.md [permissions]; shell/zsh/efr.plugin.zsh (`,mode`, EFR_MODE, efr_corner); crates/efr-daemon/src/prompt_file.rs; crates/efr-cli/src/turn_settings.rs; crates/efr-cli/src/commands/settings.rs; crates/efr-cli/src/format/sandbox.rs; crates/efr-permissions/src/policy.rs, full.rs; crates/efr-daemon/src/full.rs; docs/adr/0015-full-mode.md; docs/adr/0031-full-mode-skips-permissions.md -->

Before a tool call of the agent runs, efr decides what to do with it. The call runs,
it runs in the `auto` sandbox, it waits for your answer, or efr denies it. The
permission mode of the turn gives the built-in rules for this decision.

There are four modes:

| Mode | What runs with no question | What asks you |
|---|---|---|
| `manual` | only what your own rules allow | every read, write, command and network access |
| `cautious` (the default) | reads outside secrets, writes in `$SCRATCH` and in the turn's registered project, and read-only commands such as `ls`, `cat` and `rg` | every other write and command |
| `auto` | every shell command, in a kernel sandbox that can write the project; a reviewer model decides each action that leaves the sandbox | only a rule of yours that asks. A delete of a tree such as `~` and a change of efr's settings are refused, and the model gives you the command |
| `full` | every command and file tool call, as you, with no sandbox and no review | nothing. A delete of `~`, `/` or a dir above `~`, and what your own rules deny or ask, are refused (see below) |

In `manual`, `cautious` and `auto`, efr denies secrets and a write of its own config.
Full mode has no such floor.

## Choose a mode

The mode of a turn comes from the first of these that gives one:

1. A flag for one prompt: `efr send --mode auto <prompt>` or `efr new --mode auto
   <prompt>`. `--mode default` (or `EFR_MODE=default`) runs that prompt in the mode
   of `config.toml`.
2. The choice of the terminal: `,mode auto`.
3. The mode of the conversation, at most `auto` (see below).
4. `permissions.mode` in `config.toml`.
5. The default, `cautious`.

`,mode auto` sets the mode for the prompts of this terminal only. Other terminals
keep their own choice, and `,new` keeps the choice of its terminal. efr keeps a value
only when the daemon accepts it. `,mode default` makes the terminal send `default`
with each prompt, so the config file decides again, and the conversation forgets its
mode. Tab completes the names of the modes.

`,mode auto` says in one muted line what the next prompt gets:

```text
,mode: auto for this terminal from the next prompt
```

`,mode` alone shows the mode that the next prompt gets, where it comes from, and the
choices:

```text
mode = auto  # this terminal (,mode); choices: manual, cautious, auto, full
```

To set the default for every terminal, change the config file:

```sh
efr config set permissions.mode auto
```

The daemon reloads the file, and the next turn uses the new value.

`EFR_MODE` gives a new shell its first mode, as `EFR_MODEL` and `EFR_EFFORT` do for
the model and the effort. The zsh plugin ignores `EFR_MODE=full` and says so:
`efr: EFR_MODE=full is ignored here; use ,mode full`.

A turn keeps its mode until it ends. A steer with `,!` takes no settings.

### The mode of a conversation

A conversation keeps the newest mode that a terminal chose for it, as it keeps the
model. Only a prompt of the zsh plugin sets or ends this mode:

| Prompt | What runs | The mode of the conversation |
|---|---|---|
| a `,` prompt of a terminal with a mode, such as `,mode auto` | that mode | becomes that mode |
| a `,` prompt after `,mode default` | the mode of `config.toml` | ends |
| a `,` prompt of a terminal that chose no mode | the mode of the conversation; `full` runs as `auto` | stays |
| `efr send --mode <mode>` | that mode, for this prompt | stays |
| `efr send` with no mode | as a `,` prompt with no mode | stays |
| a prompt from the phone | the rules of the phone; no mode of the conversation | stays |
| a turn that a job notice starts | the rules of a job notice turn | stays |

A conversation with no mode runs a prompt that names none in the mode of
`config.toml`.

So the mode follows the conversation into another terminal:

- `,resume` gives the terminal the mode of the conversation, also `full`. It runs the
  path of `,mode <mode>`: for `full` it checks the gate and prints the two lines of
  `,mode full`, and when efr refuses, the terminal keeps its mode.
- A new terminal that picks up the conversation, or a terminal that chose no mode,
  runs the conversation's mode at most as `auto`. After that prompt, the terminal
  takes the mode that the turn ran in, and prints a muted line, such as `,mode: auto
  for this terminal from the next prompt`. A turn that fell back for another reason,
  such as `auto` with no sandbox, gives the terminal no mode. Until then the prompt
  corner and `efr settings` show the mode of `config.toml`. From its next prompt the
  terminal names the mode that it took, so a conversation in `full` mode then has the
  mode `auto`.

No turn runs in full mode unless its own prompt names `full` (from `,mode full`, from
`,resume`, or from `efr send --mode full`) or `config.toml` makes `full` the default.
A conversation whose mode is `full` runs a prompt with no mode as `auto`, and the turn
says so: `this turn runs as auto: full mode needs ,mode full in this terminal`.

### Where you see the mode

The prompt corner shows the mode of the next prompt at the right edge of your zsh
prompt, after the scope: `app · auto`, `⌂ · cautious`. The mode is muted, and `full`
is in the error colour: `app · full`. It records the mode of each prompt in the
scrollback, 2 columns after the text that you typed. One line in `.zshrc` sets it up, after the setup of your prompt theme:

```zsh
efr_corner
```

The corner reads the mode with no program run: efrd writes the default mode of
`config.toml` to `prompt.tsv` in its runtime directory. Before efrd ever ran, the
corner reads `permissions.mode` from `config.toml` itself.
[Conversations](conversations.md#the-prompt-corner) tells more about the corner.

- Without the corner, sticky mode shows `full` before the scope in full mode, such as
  `full app 🤖 `.
- The status row of a running full turn ends its scope with `· full` in the error
  colour.
- A reply has no line for the settings of its prompt. The status row of a running turn
  shows the model, and a turn on another model than the turn before starts with a `⇄`
  line, such as `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high`.
- A full turn has no line of its own. It shows `full` in red in the status row.

## Registered projects

`cautious` and `auto` write freely in a registered project. A registered project is a
directory that you list with `efr project add`:

```sh
efr project add                     # the git work tree of the current directory
efr project add ~/dotfiles          # a directory that you name
efr project list
efr project rename dots ~/dotfiles  # a new name, which the prompt corner shows
efr project icon 🔧 ~/dotfiles      # an icon, which the corner shows in place of the name
efr project remove ~/dotfiles
```

A turn whose hidden shell is in a project's root, or below it, runs in that project.
The next tool call uses the new set of projects, with no restart. Your home directory
and `/` are a project only when you name them. `auto` never uses your home directory
as a project: register a narrower directory.

## manual

`manual` asks before each read, write, command and network access, except what your
own `[[permissions.rules]]` allow. Secrets are denied. Use it when you want to see
each step.

## cautious

`cautious` is the default. With no question, the agent can:

- read files outside the secrets;
- write in `$SCRATCH`, the scratch directory of the conversation;
- write below the root of the turn's registered project;
- run read-only commands, such as `ls`, `cat`, `head`, `rg`, `grep`, `df`, `ps`,
  `git status`, `git diff` and `git log`.

Every other write and command asks you. A write to the root of the project itself,
or to a directory above it, asks too, because it can replace or remove the whole
project. [Permissions and rules](../permissions.md#the-built-in-rules) lists each
read-only command.

## auto

In `auto`, each shell command of the agent runs at once in a kernel sandbox. The
sandbox holds the command and every program that it starts: build scripts, tests and
git hooks too. The command can write the turn's project, `$SCRATCH`, a private `/tmp`
and private copies of the tool caches. It reaches the package registries and GitHub
through efr's network proxy.

A command gets more than the sandbox only when the agent names it as a need, such as a
host, a write outside the project, the whole network or `outside` for `sudo`. efr
does not read the command to guess its needs. A reviewer model decides each need from
your messages, alone: the command then runs in the sandbox with exactly those grants,
or the model reads why it does not, and efr asks you nothing about it. Only `outside`
runs a command outside the sandbox. When a refused action is one that you want, ask
for it in your next message. The highest risks, such as `npm publish`, run only when a
message of yours names them ([The sandbox](sandbox-basics.md#needs-and-exits)). The file tools (`read_file`, `write_file`, `edit`, `apply_patch`) follow the
rules of `cautious`.

`auto` needs Linux 7.1 or newer and bubblewrap. Without them, `auto` runs as
`cautious`, and efr says why. `,mode auto` warns at once, such as:

```text
efr: auto needs the sandbox; turns run as cautious: Landlock ABI 6 found; auto needs 9 (Linux 7.1). efr sandbox check shows more.
```

Each turn then starts with a dim line, such as `auto is not available here; this turn
runs as cautious: Landlock ABI 6 found`.

[The sandbox](sandbox-basics.md) tells what the sandbox allows, and
[The network proxy](network.md) tells what network it has.

## full

In `full`, efr skips permissions. The agent's commands and file tool calls run as you,
with no sandbox, no question and no review. Full mode is a protection against the most
expensive mistake only. It is not a protection against a hostile model or a prompt
injection. Where `auto` can run, `auto` is the safer choice.

### Turn it on

1. Allow full mode in `config.toml` yourself:

   ```sh
   efr config set permissions.allow_full true
   ```

   The settings tool of the agent never changes this key.
2. Choose full mode where you want it:
   - `,mode full` for the prompts of one terminal, and `,mode default` to stop;
   - `,resume` of a conversation whose mode is `full`, which runs `,mode full` for you;
   - `efr send --mode full` for one prompt;
   - `permissions.mode = "full"` next to `permissions.allow_full = true` for every
     turn that names no mode.

`,mode full` asks the daemon first. When the config does not allow full mode, it fails
with the reason, and the terminal keeps its old mode. If not, it says once what full
mode does, the first line in the error colour:

```text
full mode for this terminal: no sandbox, no questions
efr undo reverts the project and the files efr saw · ,mode default goes back
```

After that, no turn says it again: the prompt corner shows `app · full`, and the
status row shows `full` in the error colour.

`efr status` shows `full mode` with `allowed`, `off (permissions.allow_full is
false)` or `refused (<reason>)`.

### What full mode refuses

Full mode asks no question. It refuses a call, with no question, only in these cases:

- A delete of the whole tree of `/`, `~` or a dir above `~` that the command line
  shows, such as `rm -rf ~`, `rm -rf /*`, `rm -rf /home`, `rm -rf "${HOME:?}"`,
  `cd / && rm -rf *`, `find ~ -type f -delete` or `find ~ -type f | xargs rm`. efr
  also reads a variable as empty: `rm -rf "$X"/*` and
  `rm -rf ~/$X` are refused, because `$X` can be empty. The row says what the line
  deletes, such as `refused · deletes ~ (your home directory)`, and the model gives
  you the command to run yourself. A narrower path runs, such as `rm -rf ~/p` or
  `rm -rf /usr`.
- A rule of yours that denies, and a rule of yours that asks: full mode asks no
  question, so such a rule refuses the call. The rule also reads the command behind
  `sudo`, `if`, `then` and one level of `sh -c` or `eval`. A variable for the
  program (`$GIT push`), a script and an alias still hide a command from it.
- In a background job: `sudo` and the other programs that run as another user, and a
  program whose process or change outlives the job, such as `docker run`,
  `systemctl --user start`, `crontab` or `systemd-run`. `efr jobs stop` cannot end
  such a process. The same line runs in the foreground.
- An input error, such as a relative path.

3 refused deletes in a row stop the turn.

Everything else runs, also what the other modes never allow:

- `sudo` runs. sudo asks for your password itself, and you type it in the turn view.
  A phone cannot type it.
- A command can read your secrets and efr's stored keys, delete efr's snapshots, and
  write `config.toml`: the default mode, the allow list of hosts and the rules.
- A container, a cron entry, a unit, a change of `~/.zshrc` and a delete that
  `efr undo` cannot revert run with no question.
- The settings tool changes efr's settings with no question. It never turns on full
  mode.

### What efr still does in full mode

- It takes a snapshot before each call, so `efr undo` reverts the project and the
  files that efr saw. It copies a file outside the project first when the command line
  names a write of it. A command that deletes efr's snapshot store leaves `efr undo`
  with nothing.
- It records each declared write outside the project. At the end of a turn, one dim
  line lists what efr saw full mode let through, such as `efr saw 2 actions that full
  mode let through: write ~/notes.txt, write ~/Documents/report.md`.
- It makes sudo forget its cached password before and after each call.
- It holds a change of `config.toml` that loosens permissions. When a command of a
  full turn, or you, change the file while full work runs, efrd does not load a
  change that loosens permissions. The change stays held after the turn ends, until
  you run `efr config reload` yourself. `efr status` shows `config held` and the keys
  that loosen. A change that turns full mode off or down applies at once.
- It holds a change of `projects.toml` that adds a project, or that moves a project
  or gives it a wider root, in the same way. `efr status` names `projects.toml`, and
  until you run `efr config reload`, efr uses the old projects. `efr config show` and
  the file show the change. `efr project add` while a full turn runs is held too.

efr does not read a script or a program that a line starts, such as a build step or
`python3 -c`. Such a program can do what you can do: delete your home directory, read
a secret, send an API key to a host, or write `config.toml`.

### Where full mode never runs

- A turn from the phone runs with at most `auto`, and in `auto` only when its prompt
  names `auto`. A phone prompt with no mode runs as `cautious`. See
  [the phone app](phone.md).
- A turn that a job notice starts runs with at most `auto`.
- A prompt that names no mode runs a conversation's `full` as `auto`: a new terminal
  that picks the conversation up, a terminal that chose no mode, and `efr send` with
  no mode. Use `,mode full` or `,resume` in that terminal. After a pick-up, the
  terminal names `auto` from its next prompt, and the mode of the conversation is
  then `auto`. Then only `,mode full` brings full mode back.
- efrd refuses full mode when it runs as root, when `snapshot.enabled` or
  `undo.enabled` is `false`, and when the hidden shell is no zsh.

When efrd refuses full mode, a prompt that names full mode fails with the reason, such
as `full mode cannot run: efrd runs as root`. A turn that gets less than full mode for
another reason starts with `this turn runs as <mode>: <reason>`, such as `this turn
runs as auto: a turn that a job notice starts runs with at most auto` or `this turn
runs as auto: full mode needs ,mode full in this terminal`.
[Permissions and rules](../permissions.md#full-mode) has every detail of full mode.

## Web search

The model can search the web. The provider of the model runs the search inside the
model call: efr loads nothing from the web itself, needs no key of a search company,
and sends no query to one. A search never asks you. efr cannot ask, because the
search runs inside the model call. So the mode decides whether the model gets it:

| Mode | OpenAI model | Claude model |
|---|---|---|
| `manual` | off | off |
| `cautious` | the stored copy of the web | the live web |
| `auto` | the live web | the live web |
| `full` | the live web | the live web |

- The stored copy is OpenAI's own copy of the web. It can be some days old, and a
  page that is not in it stays out of reach. The end line of a turn that read it says
  `stored copy`, and the first such turn of a conversation says what it means. Use
  `,mode auto` for the live web.
- In `manual` the model gets no web search, and efr shows nothing about it. The model
  knows that the search is off and that `,mode cautious` turns it on, so it can say so
  in its answer.
- An OpenAI model can also open a page and find text in it. A Claude model can fetch a
  page. Outside `full`, a Claude model fetches only a page that a search found. It
  does not fetch an address that only your prompt, a command, a file or a note of efr
  named: efr puts the output of a job and other text into the messages of the user,
  and an address there can carry data out. Outside `full`, efr tells a Claude model
  that its web tool opens only pages that its own search found, so for an address that
  you type, the model uses `curl` in the shell, and in `auto` names the host in
  `needs.hosts`. In `full` a Claude model fetches any address of the conversation. An
  OpenAI model has no such limit, so efr does not tell it this.
- The live web is open to every address that the model writes. The sandbox of `auto`
  does not see this traffic, because the provider makes it. `[web] search = "cached"`
  keeps an OpenAI model on the stored copy.
- `[web] search` in `config.toml` overrides the table: `off`, `cached` or `live`. On a
  Claude model `cached` and `live` both mean the live web. `manual` stays off,
  whatever the key says. `[web] max_searches` (default 20) limits the searches of one
  turn on a provider that takes a limit. [config.md](../config.md#web) has both keys.

[The turn view](turn-view.md#web-search) shows how a search looks: one row for each
search, a mark such as `[1]` for each part of the answer that a page backs, the list of
those pages after the answer, and the count of the searches on the end line.

## What holds in every mode but full

Full mode has none of these floors (see [full](#full)):

- Secrets are denied, unless a rule of yours names them. The daemon's own `secrets/`
  is denied even then.
- No tool writes efr's config. A change of efr's settings through the settings tool
  asks you, with the diff of the file.
- A program that runs commands as another user (`sudo`, `doas`, `su`, `pkexec`,
  `run0`) asks, and only your own machine answers. In `auto` the reviewer decides it
  in place of a question, and you type the password in the turn view.

In every mode, your own `[[permissions.rules]]` come after the built-in rules of the
mode, so your rules win where they match. In full mode a rule that asks refuses the
call.

## Answer a question

When the agent asks for approval, `y` allows and `n` denies. Ctrl+C interrupts the
turn. For a long command line, the question names the commands in it that ask, such
as `asks for: hostnamectl, systemctl --failed`.

When you are away, after `,away` or 10 minutes with no input, a question waits only
5 minutes. Then its call does not run, and the agent names it in its answer.

## See also

- [Permissions and rules](../permissions.md): the engine, the path classes and your
  own rules.
- [config.toml reference](../config.md#permissions): the `[permissions]` keys.
- [ADR 0015](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0015-full-mode.md): the first decision for full mode.
- [ADR 0031](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0031-full-mode-skips-permissions.md):
  full mode skips permissions and refuses only a delete of `~` or `/`.
