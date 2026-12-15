# Conversations, resume and search

<!-- sources: README.md "Use" (scopes, sticky scope, the prompt corner, home, repo hint, tty_idle_hours, pick-up, `,new`, `,resume`, the fzf picker, `,away`, `ctx`, `,compact`, `,context`, the commands by hand); docs/config.md [conversation], [compaction], [presence], [resume]; crates/efr-cli/src/cli.rs (history, resume, conversation delete, search, compact, context, away); crates/efr-cli/README.md (the rows of efr history, compact, context, resume, search, away; Context); crates/efr-cli/src/commands/resume.rs, search.rs, conversation.rs; crates/efr-daemon/src/methods/conversation_delete.rs, crates/efr-daemon/src/deletes.rs; crates/efr-cli/src/picker.rs; crates/efr-cli/src/format/route.rs, resume.rs, search.rs and their snapshots; shell/zsh/efr.plugin.zsh (,resume, efr_corner, the sticky marker, the home mark); docs/adr/0019-conversation-search.md; the Lanes build (r016): crates/efr-cli/src/commands/history.rs (--verbose, --last, the footer, the note rule), format/full.rs, format/fold.rs (Talk, Proof), shell/zsh/efr.plugin.zsh (,last, _efr_last_key), the frames last-*-note and v-rex-* in crates/efr-test-support/fixtures/design/lanes -->

A conversation is the record of your prompts, the model's answers and the tool calls
in between. efr keeps your conversations, so you can continue one later, find it by
its text, or start a new one.

## One conversation for each scope

A terminal keeps one conversation for each registered project that you worked in. It
also keeps one conversation for home. Home is every place that is in no registered
project: `~`, `/etc`, or a git repository that is not registered. It has the mark
`⌂`, and writes there ask you. A directory below a project's root is that project.
[Permission modes](modes.md#registered-projects) tells how to register a project.

A prompt goes to the conversation of the scope where you send it. The conversation
changes when you send a prompt, not when you `cd`. For example:

1. A prompt in `~/p/app` continues this terminal's `app` conversation.
2. `cd ~` and a prompt go back to the home conversation.
3. `cd ~/p/app` and a prompt continue the `app` conversation again.

A prompt about two projects stays in the conversation of the project where you are.

A reply has no line for its scope: the prompt line shows it. A line at the start of
the reply names each change of conversation, and only a change:

```text
  ↪ back to "fix steer race" in app (2 h ago)
  ↪ back to "nftables rules" at home (2 h ago)
  ↪ new conversation for app (from home)
  ↪ new conversation at home (from app)
  ↪ new conversation for app (the last one was idle for 13 h)
  ↪ new conversation for app ("fix the tests" moved to /dev/pts/7)
  ↪ picked up "fix the proxy test" in app (25 min ago) · ,new starts fresh
```

The mark is in the accent colour, the sentence in the text colour, and the part in
parentheses and what follows it are muted.

The status row of a running turn shows the scope too, such as `app` or
`⌂ /etc/nftables.d`. The scope cannot change in a turn: a `cd` of the model does not
move it.

### The prompt corner

The prompt corner shows the scope and the permission mode of the next prompt at the
right edge of your zsh prompt, before you press Enter:

```text
~/p/app main ❯ , why does parse_empty fail?                     app · auto
~ ❯ , is the firewall up?                                     ⌂ · cautious
```

The scope is in the text colour, the mode is muted, and `full` is in the error
colour. The corner stays on each prompt line in the scrollback, so it records where
each prompt went and in which mode. When you make the window narrower, the terminal
wraps an old prompt line, and its corner goes to a row of its own. Set it up with one
line in `.zshrc`, after the setup of your prompt theme (starship, a framework, `PROMPT` or `RPROMPT`):

```zsh
efr_corner
```

- The right side of your theme stays before the corner, with two blanks between them.
  The corner ends at the right edge.
- `efr_corner` turns on `prompt_subst`. A `$` in a plain prompt string of your theme
  then expands.
- A project name of more than 24 columns is cut, and ends with `…`.
- Before efrd ever ran, the corner shows the mode alone, such as `auto`.
- A long typed line hides the corner, as zsh hides any right prompt. Then the
  scrollback has no corner on that line.
- `setopt transient_rprompt` removes the corner from the scrollback.
- In a two-line prompt, the corner stands on the line where you type. For the corner
  on line 1, `efr_corner export` exports `EFR_CORNER_SCOPE` and `EFR_CORNER_MODE` (or
  `EFR_CORNER_FULL` in full mode) at each prompt, and leaves `RPROMPT` alone. Your
  theme then shows them, such as starship with `$fill` before
  `${env_var.EFR_CORNER_SCOPE}`.
- In 16 colours the mode is dim and `full` is red. With `NO_COLOR` the mode is dim and
  `full` is bold.
- In a locale that is not UTF-8, `⌂` is `~` and `·` is `-`.

A project can have an icon. The corner then shows the icon in place of the name:

```text
~/p/app main ❯ , why does parse_empty fail?                      🍳 · auto
~/src/tool main ❯ , add a CI job for just build                tool · auto
```

```sh
efr project icon 🍳           # the project that you are in
efr project icon 🍳 ~/p/app   # the project with this root
efr project icon --clear      # the corner shows the name again
```

- The icon is one emoji or symbol, 1 or 2 columns wide. A Nerd Font glyph is also
  correct. efr refuses joined emoji (such as 👩‍💻), flags, skin tones and variation
  selectors, because zsh and the terminal count their width differently. Then the
  corner would not end at the right edge.
- Only the corner shows the icon. The marker of sticky mode, `efr_prompt_info`,
  `$efr_scope`, the status rows, the lines of a change of conversation, `efr history`
  and the list of `,resume` show the name.
- In a locale that is not UTF-8, the corner shows the name.
- `efr project list` shows the icons in a column before the names.
- The icon is `icon = "🍳"` in the entry of the project in `projects.toml`, apart from
  its name. `efr project rename` keeps the icon.

The corner starts no program: efrd writes the registered projects to `projects.tsv`
and the default mode and its colours to `prompt.tsv` in its runtime directory, and the
plugin reads them again only when they change. Without the corner, you get the lines
of each change of conversation, and nothing else.

### Sticky mode

Ctrl+Space, or a line of only `,`, turns on sticky mode: each line that you type goes
to the agent. The marker, the robot 🤖, stands before the typed text. With the prompt
corner, the marker stands alone. Without the corner, it carries the scope of the next
prompt: `app 🤖 ` in a project, `⌂ 🤖 ` at home, and `full app 🤖 ` in full mode.

Where a terminal cannot draw the robot, the marker is `◆` (bold, in the accent
colour). efr knows this for the Linux console and for a dumb terminal. In a locale
that is not UTF-8 the marker is `*`. To choose your own marker, set
`EFR_STICKY_MARKER` to one word before the plugin loads, for example
`export EFR_STICKY_MARKER='◆'` in `.zshrc`.

### A repository that is not a project

A prompt in a git repository that is not a registered project shows one line, at most
once a day for each repository. The sentence is muted, and the command that registers
the repository is in the colour of code, so you can copy it:

```text
⌂ ~/p/tool is a git repo but not a project: writes there ask you. efr project add ~/p/tool
```

efr never registers a repository by itself. The prompt goes to the home conversation.
`conversation.repo_hint = false` turns the line off. After `efr project add`, the
corner shows the new project at the next prompt.

### When a conversation ends

A conversation of a scope ends after `conversation.tty_idle_hours` (12 by default)
with no activity. Then the next prompt in that scope starts a new conversation. Each
scope of a terminal has its own clock. A background job that still writes keeps its
conversation active. `0` continues a conversation forever.

### A new terminal

A new terminal in a registered project picks up the project's newest conversation
when these conditions are true:

- No open terminal holds the conversation.
- The conversation was active within `conversation.tty_idle_hours`.

The hidden shell of the conversation starts in its last directory, and a row tells
you (see [The pick-up row](#the-pick-up-row)):

```text
  ↪ picked up "fix the proxy test" in app (25 min ago) · ,new starts fresh
```

A conversation is never open in two terminals. A terminal holds a conversation while
its shell runs, or while it follows the conversation. A terminal that is gone, such
as a closed window, holds nothing: efrd checks that its shell runs, or that its
terminal device exists. The home conversation is never picked up. A conversation that
no terminal held, such as one of an `efr send` in a script, is never picked up.

A picked-up conversation keeps its permission mode, but at most `auto`. When the new
terminal chose no mode, its first prompt runs in the conversation's mode, and the
terminal then takes that mode and prints a muted line, such as `,mode: auto for this
terminal from the next prompt`. A conversation in full mode runs that prompt as `auto`
and says so: `this turn runs as auto: full mode needs ,mode full in this terminal`.
From its next prompt the terminal names `auto`, and the mode of the conversation is
then `auto`. `,mode full` brings full mode back. `,resume` brings it back only before
that next prompt. Until the first prompt, the prompt corner of the new terminal shows
the mode of `config.toml`. [Permission modes](modes.md#the-mode-of-a-conversation)
tells more.

### The pick-up row

The pick-up row names the mode of the turn when it is not the mode that the corner of
your prompt showed, such as when the conversation runs in `cautious` and the corner
showed `auto`:

```text
  ↪ picked up "fix the proxy test" in app (25 min ago) · runs as cautious · ,new starts fresh
```

The mode is in the text colour. The plugin tells `efr` the mode of the corner for each
command, in `EFR_SHOWN_MODE`. With no such value, such as in a script, the row names no
mode. A turn in full mode that runs as `auto` names no mode on this row: the line under
it says so.

When the row does not fit the lane, it drops the age first, then the project, then
` starts fresh` (`,new` stays). Last, it cuts the title in its middle, between whole
words, such as `"fix the…test"`. In a narrow lane the line of full mode is short too:
`this turn runs as auto: full needs ,mode full here`.

`conversation.follow_project = false` keeps one conversation per terminal, in all
scopes.

## Start a new conversation

`,new` starts a new conversation for the scope where you are:

```sh
,new                      # the next , line starts it
,new fix the flaky test   # start it with this prompt
```

The other scopes of the terminal keep their conversations. `efr new <prompt>` does
the same by hand.

## Continue an older conversation

`,resume` shows your recent conversations. The conversations of the current project
come first. Each row has a title, the place (the project, or `⌂ home` for a
conversation outside every project), the age, the count of turns, and a mark when a
terminal holds it.

### Without fzf

Without fzf, `,resume` prints a numbered list. On a terminal, efr cuts the titles so
that each row fits:

```text
  1  fix steer race in turn loop   app      25 min ago  6 turns  this terminal
  2  nftables rules                ⌂ home   2 h ago     5 turns  open in /dev/pts/4
  3  why is the build slow         home     3 d ago     2 turns
,resume N continues one here
```

The mark `⌂` stands for home, so a project named `home` stays a bare `home`. In a
locale that is not UTF-8, the mark is `~`.

`,resume 2` makes conversation 2 this terminal's conversation for its project again.
You can also give a conversation id, or its first 4 characters or more.

The next `,` prompt in that project continues the conversation, with its context. Its
hidden shell starts in its last directory, and its background jobs report here. A
project conversation stays in its project. When you resume it from another
directory, the line says where it continues:

```text
↪ resumed "fix the tests" (app, 2 h ago); it continues at your next prompt in ~/p/app
↪ resumed "nftables rules" (⌂ home, 2 h ago); it continues at your next prompt at home
```

When another open terminal holds the conversation, efr asks first:

```text
"why is the build slow" is open in /dev/pts/4. Move it here? [y/N]
```

`y` moves it. The next prompt in the other terminal says where it went.
`,resume --take 2` moves it with no question.

`,resume` also gives this terminal the permission mode of the conversation, also
`full`. It runs the same path as `,mode <mode>`, so it prints the same lines. For
`full` it checks first that `config.toml` allows full mode and prints the two lines
of `,mode full`. When efr refuses the mode, the terminal keeps its old mode and the
line says why. [Permission modes](modes.md#the-mode-of-a-conversation) tells more.

### The search picker

With fzf 0.46 or newer on your `PATH`, `,resume` opens a live search picker. The
picker opens below the command line, in 40% of the terminal's height. It never takes
the full screen, and it clears its rows when it closes. The first line is the prompt,
`> `, with the count of the rows at its right end. A dim line under it names the keys:
`enter resumes · ctrl-o prints · ctrl-d deletes · esc closes`. The rows follow, in the
columns of the list.

- Before you type, the picker shows the recent conversations, the ones of the current
  project first.
- Type words to search the titles and the text of your conversations. The best match
  comes first.
- The preview shows the matching lines of the selected conversation. It is on the
  right in a wide terminal (about 100 columns or more), and below in a narrow one.

| Key | What it does |
|---|---|
| Enter | Continue the conversation here, as `,resume N` does. |
| Ctrl+O | Print the conversation into your scrollback, as `efr history` does. It moves nothing. |
| Ctrl+D | Delete the conversation, after a question on one line. Then the picker opens again with its query, without that row. |
| Esc | Close the picker. Nothing changes. |

`,resume <words>` opens the picker with the words as its query. Without fzf, it prints
the best matches. `[resume] picker = "list"` in `config.toml` turns the picker off, so
`,resume` always prints the numbered list.

### What the search finds

efrd keeps a search index of your conversations. The index holds:

- your prompts and steers,
- the model's answers,
- the model's questions with the labels of their options, and the answers that you
  typed to them (a picked option adds no text),
- the command lines that the agent ran.

It never holds the output of a command, the contents of a file, a diff, the command of
a background job, or a compaction summary.

The rules of a query:

- Every word must match in one prompt, answer or command.
- A `"quoted phrase"` matches as one.
- The last word matches as the start of a word, from 3 characters.
- A query can have at most 256 characters and 16 words and phrases.

Before text goes into the index, efrd removes the secrets that it recognises and puts
`[***]` in their place. It cannot recognise every secret. For example, it misses
prose such as "my password is hunter2". The raw text stays in the conversation's log,
as before. The titles in the picker, in `efr search` and in the numbered list without
fzf come from the same redaction.

After an upgrade, efrd builds the index of your old conversations in the background.
Until it ends, a search finds fewer conversations, and the list shows how far the
index is, such as `indexing: 40%`.

The model cannot search your conversations: efrd refuses a search from the model's
side. [ADR 0019](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0019-conversation-search.md) records the decision.

### Search by hand

`efr search <words>` prints the same matches as a list, best first. Each row has the
start of the conversation's id, which `efr resume` takes:

```text
rsync the photos to the laptop  app     25 min ago  6 turns   this terminal        019a9b11
    please rsync ~/photos to the laptop and check its disk
efr resume <id> continues one here
```

`--limit N` sets the number of rows (10 by default, 200 at most). `--json` prints the
daemon's answer for scripts.

Other users of the machine can read the arguments of a process. So the words of
`efr search` show in the process list. `,resume <words>` keeps them out of it: the
plugin gives the words to efr, and efr gives them to fzf, in the environment.

## Delete a conversation

`efr conversation delete <id>` deletes a conversation and everything that efr keeps of
it. The id can be the start of an id, from 4 characters, as `efr search` shows it.
Ctrl+D in the `,resume` picker does the same for the selected row.

efr asks first, on one line:

```text
Delete "why is the build slow"? Nothing takes a delete back. [y/N]
deleted "why is the build slow"; efrd stopped its background job
```

`y` deletes it. Any other key, Enter or Esc deletes nothing. `--yes` deletes with no
question. Without a terminal, such as in a script, efr deletes only with `--yes`.

efrd deletes these parts of the conversation:

- its events, with your prompts, the model's answers and the tool calls,
- its rows in the search index, so `efr search` and `,resume` never find its text
  again,
- the recordings of its hidden shell,
- its `$SCRATCH`, with the output files of its background jobs,
- its sandbox dirs, with its private `/tmp` and its cache layers,
- its snapshots,
- its undo trash.

Before the delete, efrd stops the background jobs of the conversation and waits for
their end. Then it closes the conversation's hidden shell.

efr asks again in these two cases:

- Another open terminal holds the conversation:
  `"fix the tests" is open in /dev/pts/4. Delete it there too? [y/N]`. The next
  prompt in that terminal starts a new conversation.
- A turn runs in the conversation, or a prompt waits in its queue:
  `A turn runs in "fix the tests". Stop it and delete? [y/N]`.

`--force` deletes in both cases with no question. efr never stops an undo that runs:
wait until the undo ends, then delete.

A stop of efrd in the middle of a delete never shows half a conversation. The
conversation goes from every list and search at the first step. The next start of
efrd removes the rest. When efrd cannot remove a file, efr names it, and the next
start of efrd tries again.

A copy of the database that efrd took before a migration (`backups/` in the data root)
keeps the conversation. [Storage](../storage.md) tells what stays on the disk after a
delete.

## See a conversation

`efr history` shows the newest conversation of this terminal, as the view showed it.
`efr history <id>` shows another one. The id can be the start of an id, from 4
characters. `efr history --list` lists your recent conversations with their ids. Its
state column tells who must act: `needs approval`, `needs an answer` (a question of
the model waits) and `answer in the terminal` (only your computer can answer) in the
warning colour, `running` muted, and `failed` (the last turn failed) in the error
colour. An idle conversation has no word. In a pipe the rows have no colour.

```text
rex does not start at login · app · 019a9b11 · 2 turns

› rex is not running after a reboot  14:31
  work/claude-opus-5-5 high · auto

  ✓ 2 checks  find where rex gets started (exit 2) · read the status and the log of rex
  ! enable rex and check that it runs  refused · session bus

● rex is installed and its units are fine, but nothing starts them at login:

- rex.service and rex.socket are disabled for your user
- no autostart names rex: nothing in ~/.config/hypr, ~/.config/autostart or ~/.zprofile

  ✓ done  41s · ctx 9%

⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high · context compacted 86k → 6k · 14:40

› what stopped rex at 18:40?  14:40
  b/gpt-5.5 medium · auto

  ✓ $ journalctl --user -u rex -S 18:30

● Your logout stopped it: systemd stops each user service when your session ends.

  ✓ done  9s · ctx 6%

efr history --verbose adds the whole commands, the output lines, the diffs and the tokens
```

The first row names the conversation, its place (`⌂ home` outside every project), the
start of its id and its turns. Each prompt shows its time, and the row under it the
model, as `,model` takes it, the effort and the mode. One blank row follows. The rows
of the turn are the rows that the turn showed, in the same lane: the calls, the rows
of folded calls, the lane notes, the `?` and `›` rows of each question, your steers,
the answer with its mark and the end rows. A call shows no diff and no output lines:
`efr diff` shows the diff. A switch of model stands between the turns, before the
prompt of the turn on the new model, with the compaction that came with it.

On a terminal, a text of the model that a call follows is a lane note when it takes
10 rows or less at the width of the window. A longer text is an answer. The turn
decided this with the screen that it had, so on a small screen a text can be an
answer in the turn and a note in `efr history`. In a pipe nothing folds, no row is
cut, each text of the model is whole, and the rows have no colour and no mark.

- Without an id, and when this terminal has no conversation, it shows the newest of
  all, after a muted line that says so.
- `--limit N` and `--cursor` page through a long conversation.
- `--json` prints the daemon's answer for scripts, as it came, so a field of a newer
  efrd stays. It goes with `--list`, `--last`, `--limit`, `--cursor` and an id, but
  not with `--verbose`. With `--list` it prints the list of conversations. Else it
  prints the page of events of the conversation, with `next_cursor`, and with `--last`
  only the events of the last turn. With no conversation it prints an empty page,
  `{"events":[]}`, so a script always reads JSON. The line that names the conversation
  that efr picked goes to stderr.

`efr history` only shows a conversation. It never moves it to this terminal.

### Copy the last answer

`,copy` copies the last answer of this terminal's conversation to the clipboard.
`,copy <id>` copies the last answer of another one. `efr copy` is the command that
`,copy` runs:

```text
~/p/app main ❯ ,copy
copied the last answer (1.2 KB)
```

- efr copies plain text: no `●`, no Markdown marks such as `**` or backticks, and no
  rows of work. A list item keeps its `- `. A citation mark stays as ` [1]`.
- efr writes the text to the terminal (OSC 52), and the terminal puts it on the
  clipboard. efr reads no key and never reads the clipboard.
- In tmux the write needs `set -g set-clipboard on`. When the option has another value
  (the default of tmux is `external`), in GNU screen and on the Linux console, efr says
  `efr: this terminal does not take clipboard writes (OSC 52); in tmux: set -g
  set-clipboard on` and copies nothing.
- When the last turn has no answer, such as a turn that you stopped, efr copies the
  answer of the last turn that has one. When no turn has an answer, efr says
  `efr: no answer to copy yet`.
- In a pipe, `efr copy` prints the text, so `efr copy | wl-copy` works too.

### Each call in full

`efr history --verbose` (`-v`) shows each call in the full form of
[the turn view](turn-view.md#ctrlo-and-the-full-form). Nothing folds. It adds:

- the whole command of each shell call, one command on each row, wrapped under its
  text, and the last three lines of its output, with a row that counts the earlier
  lines, such as `… 212 earlier lines`;
- the `sandbox:` row under a call that had a bus view or the network view;
- the whole diff of each edit, also of a later edit of the same file;
- each lane note whole;
- a row for each thought of the model of 2 seconds or more, such as
  `▸ Checking how rex gets started  thought 3s`;
- the reasons of the reviewer under the row of its call;
- the records of each exit from the sandbox, the needs that each call declared, the
  last lines of the output of each job and the text of each notice;
- the tokens on the done row, such as
  `✓ done  41s · ctx 9% · 18k in · 1.1k out · cache 91%`. An interrupted or failed
  turn has one muted row of tokens under its last row.

```text
  ▸ Checking how rex gets started  thought 3s
  ✗ find where rex gets started  exit 2 · 0.8s
      $ which rex;
        systemctl --user list-unit-files | rg -i rex;
        systemctl list-unit-files | rg -i rex;
        rg -il rex ~/.config/systemd ~/.config/autostart ~/.config/hypr ~/.config/sway
        ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null
    ~/.cargo/bin/rex
    rex.service                                disabled        enabled
    rex.socket                                 disabled        enabled
  ✓ read the status and the log of rex  0.2s
      $ systemctl --user status rex.socket rex.service --no-pager;
        systemctl --user cat rex.service rex.socket --no-pager;
        journalctl --user -u rex.service -u rex.socket -b --no-pager | tail -40
  ! enable rex and check that it runs  refused · session bus
      $ systemctl --user enable --now rex.socket &&
        systemctl --user status rex.socket --no-pager
```

The transcript of `--verbose` ends with the done row. Your prompt theme sets the space
above your next prompt, as after a turn.

### The last turn

`efr history --last` shows only the last turn of the conversation. Its head row ends
with `turn 4 of 4`, or with `last turn` when the conversation is not among the 50
newest. On a terminal each answer is one row: the mark, its first words and how many
rows it has.

`,last` runs `efr history --last -v`: the last turn with its work in full. It does
not show the rows that only record a call: the snapshots, the needs of a call and the
record of an exit. `efr history -v` without `--last` shows them. On an empty
command line, Ctrl+O runs `,last` too. Words after `,last` go to `efr history`, such
as the id of another conversation. `,last` starts no turn and hands nothing over.

```text
~/p/app fix/steer-race ❯ ,last                                         app · auto
fix steer race in turn loop · app · 019a9b11 · turn 4 of 4
› a steer sometimes lands after the turn ended. find the race  14:31
  work/claude-opus-5-5 high · auto

  ▸ Looking at how a steer reaches the loop  thought 4s
  ✓ read crates/efr-daemon/src/turn.rs
  ✓ find where a steer meets the end  0.1s
      $ rg -n 'fn steer|fn finish|pending' crates/efr-daemon/src
    crates/efr-daemon/src/turn.rs:61:    pub fn steer(&mut self, text: String) {
    crates/efr-daemon/src/turn.rs:88:    pub fn finish(&mut self) -> usize {
  ...
  ✓ push the branch  3.1s
      $ git push -u origin fix/steer-race

● Pushed. A steer that lands during the last call now starts the next turn instead of… (5 rows)

  1 file changed  +13 -5  crates/efr-daemon/src/turn.rs
  ✓ done  4m 12s · ctx 46% · 88.2k in · 5.1k out · cache 91%

~/p/app fix/steer-race ❯                                               app · auto
```

With text on the command line, Ctrl+O does what it did before the plugin loaded. In
the `vicmd` keymap of vi mode, Ctrl+O keeps its own action. `, last`, and `last` in
sticky mode, run `,last` too.

These commands act on the conversation of this terminal's last prompt, also after a
`cd`: `efr history --verbose`, `,last`, `efr undo`, `efr diff`, `efr jobs`,
`efr compact`, `efr context`, `efr away`, `,copy` and `,!`.

## The model's context

The status row of a running turn shows how full the model's context is, such as
`ctx 43%`. At 100%, efr compacts the context: it writes a summary of the earlier
turns and keeps the newest turns as they are. Then the turn goes on, and one dim
line stays:

```text
context compacted (auto): 231k → 24k tokens · kept 3 turns · summary 3.2k
```

`[compaction] auto_at` sets the point, as a percent of the model's window (76 by
default). With `[compaction] auto = false`, efr compacts only when you tell it to.

`,compact` compacts the context of this terminal's conversation now, between turns.
It starts no turn. Give a focus to tell the summary what it must keep:

```sh
,compact the failing test
```

`,context` shows what fills the context of this terminal's conversation:

- the model's last count, with its `ctx N%`,
- efr's estimate of the next request by part: the system prompt, the tools, the
  summary, the prompts, the attachments, the answers, the tool calls and their
  outputs. An image or a PDF that the model gets as content counts as the model
  counts it: an image by its pixels, a PDF by its pages,
- the five largest items,
- the compactions and the use of the prompt cache.

The sizes are estimates. `,context` shows no text of a message. `,context <id>` shows
another conversation, and `efr context --model <id>` counts for another model.

## When you are away

`,away` tells efr that you are away from this terminal's conversation. A question then
waits only 5 minutes, and its call does not run. The model goes on without it and
names it in its answer. The status row shows `away`.

efr also counts you away after 10 minutes with no input in the conversation. Input is
a prompt, a steer, an answer, or keys for the hidden shell. Your next input ends the
away state.

| Setting | Default | What it sets |
|---|---|---|
| `presence.away_after_minutes` | `10` | The minutes with no input before efr counts you away. |
| `presence.away_wait_secs` | `300` | How long a question waits while you are away. |

## Settings

| Setting | Default | What it sets |
|---|---|---|
| `conversation.tty_idle_hours` | `12` | Hours with no activity before a scope starts a new conversation. |
| `conversation.follow_project` | `true` | One conversation for each scope. `false`: one per terminal. |
| `conversation.repo_hint` | `true` | The line about a git repository that is not a project. |
| `conversation.ask_user` | `true` | The model can ask you a question with options. `false` takes the tool away. |
| `compaction.auto` | `true` | Compact on its own at `auto_at`. |
| `compaction.auto_at` | `76` | The percent of the model's window where efr compacts. |
| `resume.picker` | `"auto"` | `auto` opens the fzf picker when it can. `list` always prints the list. |

[config.toml reference](../config.md#conversation) lists every key.
