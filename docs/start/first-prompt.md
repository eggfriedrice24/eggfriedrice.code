<!-- sources: README.md "Use", "First use"; shell/zsh/efr.plugin.zsh (header, _efr_toggle_sticky, bindkey ^@, the ,word rules, efr_corner, efr_prompt_info, _efr_warm_line, _efr_paste_line, _efr_clip_event); crates/efr-cli/src/clip.rs; crates/efr-cli/src/commands/send.rs, new.rs; crates/efr-cli/src/format/route.rs; crates/efr-cli/src/error.rs; docs/permissions.md "Permission modes" -->

# Your first prompt

This page tells how to send a prompt, what you see while the agent works, and how to
answer it. It starts after [Install](install.md): the daemon runs, you logged in, and
zsh loaded the plugin.

## Send a prompt

Type a comma, a space and your prompt:

```text
~/p/app $ , why does cargo test fail?
```

The prompt goes to the agent with the context of your terminal:

- the current directory and the terminal,
- the last command and its exit status,
- the recent commands of this terminal (8 by default).

`context.recent_commands` in [`config.toml`](../config.md#context) sets how many recent commands the model
sees, and 0 sends none. A command line that starts with a space never goes to the
model.

zsh never reads a prompt as shell syntax. Quotes, `*` and `$` stay as you typed them,
and history keeps the line as you typed it. A prompt of several lines stays one prompt.
A paste of several lines that all start with `,` sends one prompt for each line. The
first runs, and the others wait behind it in their order. A paste with any other line
stays one prompt.

While you type a prompt line, efr makes the connection to the model provider ready,
so the reply does not wait for a handshake after Enter. This sends the terminal, the
directory and the model, but no text of the prompt, and it runs no model. To turn it
off, set `EFR_WARM=0`, for example `export EFR_WARM=0` in `.zshrc`. The plugin reads
the variable for each line, so a change applies from the next line.

### Attach a file

Put `@` and the path of a file in the line, and the file goes with the prompt:

```sh
, why is the header cut off in @docs/shot.png
```

In Ghostty 1.4 or later, you can also paste an image into a prompt line. Copy the
image, type `, ` and press the paste key: the line gets an `@` word with the path of a
file that holds the image, and the prompt names it `@paste-1.png`. Text that you paste
goes into the line as before. In another terminal, type `@` and drop the file on the
window. [Attachments](../use/attachments.md) tells what a model reads and the limits.

## What you see

The reply goes into your scrollback, like the output of any command. When the turn
ends, your shell prompt comes back at once.

The reply has no line for the scope. The prompt corner records the scope and the mode
of each prompt at the right edge of your prompt line, such as `app · auto`, or
`⌂ · cautious` at home (see [The prompt corner](#the-prompt-corner)). When the
conversation changes, a line tells you, such as `↪ back to "fix the tests" in app
(2 h ago)` (see [Conversations](#conversations)). When the turn runs on another
model, a `⇄` line tells you.

While the turn runs, the status row above the input row shows a spinner, what the turn
does, its time, how full the model's context is, the model and the scope:

```text
  ⠴ writing   12s   ctx 43%   claude-opus-5-5 high   app
```

The work of the turn stands 2 columns in, dim. A command of the agent shows with its
last three output lines below it while it runs. When the command ends, one row stays.
A `✓` marks a command that went well, a `✗` one that failed, with its exit code. Calls
that changed nothing fold into one row, such as `✓ 3 checks`:

```text
  ✓ 3 checks  read src/lib.rs · read src/parse.rs · read tests/parse.rs
  ✓ $ cargo build -p app  2.1s
  ✗ $ cargo test -p app  exit 101 · 6.2s
```

The answer of the model starts with `●` at column 0. The turn ends with one row that
tells how it ended, with its time and how full the context is:

```text
  ✓ done  42s · ctx 43%
```

A turn that failed ends with `✗ failed`, its reason, and the command that fixes it on
a row of its own. `,last` shows the last turn again, with each call in full.
[The turn view](../use/turn-view.md) tells more.

## Answer a question

The default permission mode is `cautious`. In this mode, the agent can read files
outside your secrets and run read-only commands. It writes freely in `$SCRATCH`, its
own scratch directory, and in a registered project. Other actions ask you first.

When the agent asks for approval, press `y` to allow or `n` to deny.

When a command of the agent asks for a password or a `[Y/n]` answer, type it and press
Enter. A password does not show. The agent sees it only if the program that asked
prints it. Read which command asks before you answer. [The hidden
shell](../use/hidden-shell.md) tells more.

## Register a project

A registered project is a directory where the agent can write freely in `cautious`, and
where the `auto` sandbox can write. efr never registers a directory by itself. In a
repository, run:

```sh
efr project add
```

This registers the git work tree that holds the current directory, or the directory
itself. `efr project add PATH` registers PATH,
`efr project list` shows the projects and `efr project remove PATH` removes one.
`efr project rename NAME` gives the project that you are in a new name, and
`efr project icon 🍳` gives it an icon, which the prompt corner shows in place of the
name.

A prompt in a git repository that is not registered shows a hint, at most one time each
day for each repository. `conversation.repo_hint = false` turns it off:

```text
⌂ ~/p/tool is a git repo but not a project: writes there ask you. efr project add ~/p/tool
```

`⌂` is home: every place that is in no registered project. Home has one conversation,
and writes there ask you.

[Permission modes](../use/modes.md) tells what each mode allows.

## Work with a running turn

While a turn runs, your keys go to an input row below it (`› `):

| Key | What it does |
|---|---|
| Enter | Steers the turn. The model reads the text at its next call. |
| Tab | Queues the text as a prompt that runs after the turn. |
| Esc | Interrupts the turn. |
| Ctrl+C | Clears the row. On an empty row, it interrupts the turn. |

When you send a prompt while a turn runs, the prompt waits for that turn. [The turn
view and its keys](../use/turn-view.md) lists all the keys.

## Sticky agent mode

Type `,` alone, or press Ctrl+Space, to switch sticky agent mode on. The marker, the
robot, then stands before the text that you type, and every line goes to the agent.
With the prompt corner, the marker stands alone. Without the corner, the scope of the
next prompt stands before it, and `full` in full mode:

```text
🤖 fix the failing test
app 🤖 fix the failing test
⌂ 🤖 check the disk space
full app 🤖 clean the build caches
```

A terminal that cannot draw the robot shows `◆` in its place.
[Conversations](../use/conversations.md#sticky-mode) tells how to choose another
marker.

In sticky mode:

- `!<command>` runs one shell command.
- A line that starts with `,` runs that `,` command.
- `,` alone switches sticky mode off.

When you press Enter, the marker becomes the first word of the line. History keeps
`› <prompt>`, and the line goes to the agent again when you recall it. In a locale
that is not UTF-8 the marker is `>`, and the line becomes `, <prompt>`.

### The prompt corner

efr never changes your prompt by itself. One line in `.zshrc`, after the setup of your
prompt theme, puts the scope and the mode of the next prompt at the right edge:

```zsh
efr_corner
```

```text
~/p/app main ❯ , why does parse_empty fail?                     app · auto
```

The mode is muted, and `full` is in the error colour. The corner stays on each prompt
line in the scrollback. [Conversations](../use/conversations.md#the-prompt-corner)
tells how it works with a theme, a two-line prompt and `transient_rprompt`.

For a prompt of your own, the function `efr_prompt_info` prints the scope alone, `app`
or `⌂` (`full app` in full mode):

```zsh
setopt prompt_subst
RPROMPT='$(efr_prompt_info)'
```

The variable `$efr_scope` holds the scope, for a prompt with no subshell:
`RPROMPT='${efr_scope}'`. All of them write each `%` of a project's name as `%%`, and
each `!` as `!!` when you set `prompt_bang`, so the prompt shows the name as you typed
it. Before efrd runs for the first time, there is no scope, and the corner shows the
mode alone.

## Commands of the plugin

| Command | What it does |
|---|---|
| `,new [prompt]` | Starts a new conversation for the scope where you are. |
| [`,resume`](../use/conversations.md#continue-an-older-conversation) | Finds a conversation and continues it in this terminal, with its permission mode. |
| `,mode`, [`,model`, `,effort`](../use/models-and-login.md#choose-a-model) | Shows or sets the permission mode, the model or the effort of this terminal. |
| [`,compact [focus]`](../use/conversations.md#the-models-context) | Makes room in the model's context now. |
| [`,context`](../use/conversations.md#the-models-context) | Shows what fills the model's context. |
| [`,away`](../use/conversations.md#when-you-are-away) | Tells efr that you are away from this terminal's conversation. |
| `,shell` | Answers or stops a command that still runs in the hidden shell. |
| [`,last`](../use/conversations.md#the-last-turn) | Shows the last turn with each call in full. Ctrl+O on an empty line runs it too. |
| [`,copy`](../use/conversations.md#copy-the-last-answer) | Copies the last answer to the clipboard as plain text. |
| `,! <text>` | Steers the running turn from another terminal. |

A prompt of one command word alone runs that command. So `, resume` runs `,resume`.
`, resume the build` stays a prompt. `mode`, `model` and `effort` can also have one value
that efr accepts: `, mode auto` runs `,mode auto`.

A `,word` that is not a plugin command, and that zsh cannot run, is a prompt that starts
with the word. `,run make` sends `run make`. Your own `,word` command, function or alias
still runs. A typo of a plugin command, such as `,moed auto`, stays on the line with a
hint. It does not go to the model.

## Conversations

A terminal keeps one conversation for each registered project that you worked in, and
one conversation for all places outside registered projects. A prompt goes to the
conversation of the scope where you send it. The conversation changes when you send a
prompt, not when you `cd`. A line at the start of the reply tells you when it changes:

```text
↪ back to "fix the tests" in app (2 h ago)
```

[Conversations, resume and search](../use/conversations.md) tells more.

## Send a prompt from a script

The plugin runs `efr` for you. You can also run it yourself:

```sh
efr send "why does cargo test fail?"
efr new "start a new conversation with this prompt"
```

Both take `--mode`, `--model` and `--effort`. `efr send --conversation <id>` sends the
prompt to that conversation. The id can be its start, from 4 characters, as `efr
search` and `efr history --list` show it. `efr send --steer <text>` steers the running
turn. `efr --help` lists all the commands.

## When the first prompt fails

- **`unauthorized`.** The provider of `[model]` has no login. efr names the login
  command, such as `efr login openai`.
- **Exit code 3.** No daemon runs. Start it with `systemctl --user start efrd`.
- **The provider refuses the model.** efr says so. Choose another model with
  `,model <model>` for this terminal, or with `efr config set model.name <model>`.

[Troubleshooting](../help/troubleshooting.md) tells more.
