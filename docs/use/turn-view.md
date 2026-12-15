# The turn view and its keys

<!-- sources: README.md "Use" (the bullets on the status row, the input row, `ctx`, approvals, commands that wait for input, the diff line, the notice line, `,!`, the hand-back of the row); docs/config.md [render]; crates/efr-cli/README.md (Replies: the status row, the end of a turn, Context, the question card, the input row, Ctrl+X, Ctrl+B, Esc, Ctrl+C, the answer line, Ctrl+\, the progress bar, exit codes); crates/efr-cli/src/row.rs, keys.rs, follow.rs, answer.rs, live.rs, quit.rs, progress.rs, draft.rs, notify.rs, format/card.rs (user_question, question_end), follow/view/status.rs (While the model thinks), follow/view/web.rs, format/web.rs, format/attach.rs, follow/view/ending.rs (the chip row); crates/efr-daemon/src/notices.rs (desktop_what, place); shell/zsh/efr.plugin.zsh ("the wake of a waiting prompt"); docs/config.md [notify]; the Lanes build (r016): crates/efr-cli/src/format.rs (LANE, DETAIL, COMMAND, ROW_MAX, lane_fit), format/call.rs (the label, the purpose, the command row), format/fold.rs (Proof, Talk, row, note_row), format/full.rs, format/changes.rs (call_fact, turn_row), format/ending.rs (done_line), follow/view/call.rs (Outcome, ERROR_END, the running call), follow/view/calls.rs (toggle_fold, fold_view_fit), follow/view/fold.rs, follow/view/input.rs (HINT, FOLD_HINT, FOLD_OPEN_HINT, BACKGROUND_HINT), follow/call_files.rs; crates/efr-tools/src/shell_tool/quiet.rs; crates/efr-stdx/src/shell_words/facts.rs (is_probe); crates/efr-snapshot/src/proof.rs, proof/git.rs; crates/efr-protocol/src/changes.rs (CallProof); the frames in crates/efr-test-support/fixtures/design/lanes; docs/adr/0030-what-efr-proves-before-it-folds-a-call.md -->

The turn view is what efr shows while a turn runs. It is not a full-screen program.
The reply goes into your scrollback like the output of any command, and your prompt
comes back at once when the turn ends. efr writes each row of the scrollback once.
Only the live zone at the bottom of the view draws again.

## The parts of the view

A turn has two columns:

- **Column 0** holds what you read: your prompt line, the answer of the model, your
  steer (`›`), a question (`?`) with your answer (`›`) under it, and the notices of
  efr (`efr:`).
- **The lane**, 2 columns in, holds what efr and the model did: the calls, the notes of
  the model, the rows of efr and the end of the turn. The lane is dim. Under a row of
  the lane, a diff and the lines of an output stand 4 columns in, and the command row
  of a call 6 columns in.

One blank row stands under your prompt line. The done row is the last row of the
turn: efr writes no blank row after it. Your prompt theme sets the space above the
next prompt, such as `add_newline` of starship:

```text
~/p/dots main ❯ , is imv in my installer?                              dots · auto

  ✓ 3 checks  look for imv in the installer (exit 1) · find which image viewer it installs (+1)

● No, imv is not in your installer. It installs swayimg and makes it the viewer for images:

- packages/desktop.txt line 14: swayimg
- config/mimeapps.list: png and jpeg open with swayimg.desktop

Should I add imv and make it the default for images?

  ✓ done  12s · ctx 5%

~/p/dots main ❯                                                        dots · auto
```

While a turn runs, the live zone stands at the bottom of the view, from top to bottom:

1. **The rows that change.** A running call, a row of folded calls that still grows,
   or a text of the model that efr holds.
2. **The status row.** It shows what the turn does now.
3. **The input row.** Here you type a steer or the next prompt.

When the output is not a terminal, such as in a pipe, there is no lane and no live
zone. Nothing folds, no row is cut, and the answer has no mark.

### The answer

The answer of the model starts with `●` at column 0. The mark stands before the first
block of each text that is an answer (see [Lane notes](#lane-notes) for the texts that
are not). A table or a code block gets the mark on a row of its own above it. The
mark is yellow, bold without colour, and `o` in ASCII. The answer keeps its Markdown
look, and the terminal wraps each paragraph at column 0. A code block has no row that
names its language, such as `sh`, above the code. With `NO_COLOR`, the fences of the
block show, so the reply still reads as Markdown.

### Lane notes

A text of the model that a call follows is a lane note: one dim row in italic in the
lane, cut after the last whole word that fits, with `…`. Both notes that tell what
comes and notes that tell what the model found stay:

```text
  I start with where rex could be started from: the units, the autostart files and your…
  ✗ find where rex gets started  exit 2
  The units exist but both are disabled. Now I check the status and the log of rex.
  ✓ read the status and the log of rex
```

While the text streams, efr holds it in the live zone at column 0, with the mark of an
answer. The next event decides its form:

- The start of a call, or of a web search: the text becomes a lane note.
- The model's question (`ask_user`), a steer that the model read, an interrupt or the
  end of the turn: the text is an answer.
- A text that grows past its room is an answer at once. The room is 10 rows or a third
  of the rows of the screen, whichever is less.

When efr ends while it holds a text, it writes the text as an answer. A text before the
model's question is always an answer, because you read it to answer. With
`render.calls = "full"`, a lane note shows whole, wrapped under its first character.

### The status row

The status row stands in the lane, at column 2. It shows a spinner, what the turn
does, its time, how full the model's context is, the model and the scope. Three spaces
stand between the fields:

```text
  ⠼ thinking   4s   ctx 43%   work/claude-opus-5-5 high   app
```

The model shows as `,model` takes it: the account, the model and the effort. The scope
is the project, such as `app`, or `⌂` and the directory at home. A turn in full mode
shows `app · full`, with `full` in red. A turn that waits behind another one shows no
gauge and no model.

When your prompt has the corner (`efr_corner`), the prompt line shows the scope and the
mode already. The status row then shows neither of them:

```text
  ⠼ thinking   4s   ctx 43%   work/claude-opus-5-5 high
```

The states include `waiting for the model`, `thinking`, `writing`, `preparing <tool>`,
`reviewer checks`, `searching`, `opening` and `compacting context`. What comes and goes
stands after the scope, so the time, the context and the scope keep their place:

- The fullest usage window of the account, from 90 %, in yellow, such as
  `5-hour 92%`. Under 90 % nothing shows. Only a ChatGPT plan tells its windows.
- `no data for 25s`, in yellow, after 20 seconds with no data from the model.
- `away`, in yellow, while efr counts you away.
- `another terminal runs a turn here`, in yellow, while a turn of another terminal
  runs in the same project, or outside projects in the same folder. See
  [Another terminal runs a turn here](#another-terminal-runs-a-turn-here).
- What the reviewer checks, such as
  `⠼ reviewer checks   40s   ctx 31%   app   curl -LO https://example.com/x`. The
  words name who decides, so the row does not read as a question to you.

On a narrow screen the row drops fields in this order: the detail at its end, the long
form of the note of another terminal (`another turn here` then stands for it), the
account and the effort of the model, the model, the gauge, the notes. They go before
the words of the state are cut, so `waiting for the model` stays whole at 60 columns.
The state keeps at least 10 columns. The state, the time, the scope and `full` never
go. A long directory is cut from the left, such as `⌂ …/nftables.d`.

When the provider is busy or a connection fails, efr sends the model call again after
a short wait. The row then tells why it waits and counts down:
`trying again in 2s (the provider answered 503)`. A connect that takes half a second or
more shows `connecting`.

While the model writes a tool input, the row ends with its size. For a long input,
such as a long shell command, the newest words of the input follow, after 1 s. The
words are whole words in at most 50 columns. Their start moves some words at a time,
so they stand still while they grow. A newline of the input shows as a space:

```text
  ⠼ preparing shell   39s   ctx 2%   app   3.8 KB  … print(len(s.split()))
```

`ctx 43%` tells how full the model's context is. At 100%, efr compacts the context.
The field is green below 50%, yellow from 50% and red from 90%.
[Conversations, resume and search](conversations.md#the-models-context) tells more.

While the provider searches the web for the model, the row says `searching`, or
`opening` while it opens a page. The time counts from the first search that runs. The
query, or the page, ends the row, and `+2` tells that two more searches run at the
same time:

```text
  ⠼ searching   6s   ctx 22%   work/claude-opus-5-5 high   "ROB RUN" Steam Deck verified  +2
```

A search adds no other row while it runs. On a narrow screen the query goes first: it
is cut with `…` and keeps the `+2`, then it goes.

### Another terminal runs a turn here

Two turns in the same project can change the same files. So efr tells you when a
terminal runs a turn in the same project, or outside projects in the same folder, as
another terminal:

```text
  ⠼ thinking   4s   ctx 43%   work/claude-opus-5-5 high   another terminal runs a turn here
```

- The status row of a turn shows the note in yellow while the other turn runs. efr
  looks for it at most once a second, so the note can come one second late. At 60
  columns the note is `another turn here`. While a command of the turn runs, the row
  of the command shows the note after the context:
  `⠋ $ sleep 6  2s   ctx 0%   another terminal runs a turn here`.
- The corner of a waiting prompt shows the note in front of the scope:
  `another terminal runs a turn here · app · auto`, or `busy · app · auto` below 80
  columns. The note comes and goes while you type, and the text that you typed stays.
- Without the corner, one row above the prompt says so once when the other turn
  starts: `  ⠼ another terminal runs a turn here · /dev/pts/4`. The row stays in the
  scrollback.
- A terminal shows the note in its prompt only after its first prompt to efr, because
  efrd makes the wake of a terminal at that prompt.
- A turn from the phone has no terminal, so it gives no note.

efrd writes the running turns to `turns.tsv` in its runtime directory (see
[Storage](../storage.md)). Neither `efr` nor the plugin starts a program to read it.

### While the model thinks

While the model thinks, the status row says `thinking`:

```text
  ⠼ thinking   4s   ctx 12%   work/claude-opus-5-5 high
```

The turn shows no words of the reasoning, and no row of it. The live zone does not
change its height when a thought starts or ends. Nothing of the thought goes to your
scrollback. `efr history -v` shows one row for each thought of 2 seconds or more, such
as `▸ Looking at how a steer reaches the loop  thought 4s`.

## The calls

Each call of the agent is one row in the lane when it ends, or a part of a row of
folded calls. No blank row stands between calls.

### The name of a call

A shell call shows by one of these names:

- `$ cmd`, when the command is one line of 40 columns or less.
- Else the purpose that the model gave the call, in italic, such as
  `find where rex gets started`. A purpose has at most 40 columns. efr cuts a longer
  one after a whole word, with `…`.
- With no purpose, the programs of the command, such as `which, systemctl ×2, rg ×3`.

A call of a file tool shows by its word and its file, such as `read src/main.rs` or
`write $SCRATCH/plan.md`. A file in the scratch directory of the conversation starts
with `$SCRATCH/`. A file in the directory of the turn is relative to it. A file in your
home directory starts with `~/`, also when the turn runs in your home directory, such
as `read ~/p/app/README`. Other files show with the whole path.

A name that is not the whole command gets a command row under it, at column 6: `$ `
and the start of the command, cut after a whole word. A line of several commands ends
with `(3 commands)`, and a here-document with `(here-doc, 12 lines)`:

```text
  ✓ write the imv desktop file  new ~/.local/share/applications/imv.desktop +6
      $ mkdir -p ~/.local/share/applications && printf '[Desktop…  (3 commands)
  ✗ rg  exit 2
      $ rg -n 'Exec=(imv' ~/.local/share/applications
```

efr shows the text after `$ ` as the model wrote it, and never changes it. efr reads
only the first 200 characters of a purpose. It removes the escape sequences, the
control characters and each `$` at the start. A purpose is text of the model: it names
the call for you, and no permission and no review reads it. A refused call and a call
that did not run have no command row.

### How a call ended

When a call ends, one row stays in the lane. The first column tells how it ended:

```text
  ✓ $ cargo test -p app  38s
  ✗ $ pytest -q tests/api  exit 1 · 6.2s
    FAILED tests/api/test_auth.py::test_refresh_expired - AssertionError: 401 != 200
    1 failed, 37 passed in 6.08s
  ! enable rex and check that it runs  refused · session bus
  · $ cargo update -p rusqlite  did not run
  ✓ reviewer allowed · write ~/.config (for ~/.config/imv/config)
  → $ cargo test --workspace  moved to job j4 after 42s
    job j4 · $SCRATCH/jobs/j4.out
  ■ $ rm -rf dist node_modules/.cache  interrupted · 2s · deleted 212 files
```

- `✓`: the call went well. The row is dim. Its time shows from 2 seconds on. A file
  tool shows no time.
- A red `✗`: a real error. The name is in the text colour, `exit N` is red, and the
  time shows from 0.1 seconds on. Under 0.1 seconds the time would read `0.0s`, which
  tells nothing, so the row has none. The last three lines of the output with text in
  them stay below it, 4 columns in, dim. A line that is too long keeps its start and
  its last 18 columns, so a file name and a line number stay.
- A dim `✗`: a quiet probe that did not fold (see
  [Quiet probes and real errors](#quiet-probes-and-real-errors)).
- `!`: efr or the reviewer refused the call before it ran. The row says what the call
  asked for, such as `refused · session bus`. `efr history -v` shows the reason.
  [Refused calls](#refused-calls) tells more.
- `·`: you denied the call, so it did not run.
- `✓ reviewer allowed · write <path>`: the reviewer let the next call out of the
  sandbox for this one call. The row starts with who allowed, so it never reads as
  your answer. `reviewer allowed` is in the text colour, and the rest is muted.
  Sometimes efr opens another path than the call asked for, such as the nearest
  directory that exists. Then the row names the path that efr opens and, in brackets,
  the path that the call asked for: `write ~/.config (for ~/.config/imv/config)`.
  When the row does not fit, efr first cuts each path that the call asked for to its
  first part and its file name, and keeps the path that it opens whole, such as
  `write ~/.config (for ~/…/config)` at 60 columns. Only then does it cut the path
  that it opens in its middle. `efr history` and `efr history -v` show the same row.
- `■`: an interrupt stopped the call while it ran (see
  [An interrupted call](#an-interrupted-call)).
- `→`: the command runs on as a background job (Ctrl+B), or in the hidden shell. A
  call that you moved with Ctrl+B gets the row of its job under it: the job and its
  output file. A job that the model started keeps the row of its call, with the row
  `job j3 started · output $SCRATCH/jobs/j3.out · ends in 180 min` under it, because
  the model chose its time limit. [Background jobs](jobs.md) tells more.

A path below your home directory shows as `~` in the rows of efr, in the output
lines, in a purpose and in a lane note. The text after `$ ` stays as the model wrote
it.

### Refused calls

A refused call keeps its label, and the short reason follows `refused`. When the row
does not fit, the reason gives way first, so the label keeps its room.

A line outside the sandbox, and a line that gets a login, must be one command (see
[Permissions and rules](../permissions.md)). When efr refuses such a line, the row
keeps the first part of the reason while the label keeps at least 16 columns. Else it
says `one command only`:

```text
  ! enable rex and check that…  refused · one command only
```

The delete guard refuses a delete of a tree that only you may risk, such as `~` or `/`
(see [Permissions and rules](../permissions.md#the-delete-guard)). The row shows `$ `
and the command, then what the line deletes:

```text
  ! $ rm -rf ~  refused · deletes ~ (your home directory)
  ! $ rm -rf "$BUILD"/*  refused · deletes / if $BUILD is empty
```

- In full mode, efr also reads each word with a variable or a substitution a second
  time, with each value that it cannot know as empty. When that reading deletes such
  a tree, the row names the variables, and `$HOME` reads as `~`: `rm -rf "$HOME/$SUB"` gives `deletes ~ if $SUB
  is empty`. A substitution shows with its first words, such as `$(git rev-parse …)`.
- When the line needs all names of a group empty, the row says so, such as `if $A and
  $B are empty`. When one of several names is enough, it says `if $A, $B or $C is
  empty`.
- When the row does not fit, efr cuts the command in its middle first. Then the
  words lose their brackets (`deletes ~`). Then the command keeps only its program,
  such as `$ sudo…`. Last, the names become `if empty`. `!`, `refused` and the tree
  never go.

A pipe, the full form and `efr history -v` show the whole reason.

### An interrupted call

When you press Ctrl+C or Esc while a call runs, the turn stops the call. The row of the
call stays, with `■` and the word `interrupted`, its time, and what it changed:

```text
  ■ $ rm -rf dist node_modules/.cache  interrupted · 2s · deleted 212 files
```

The changes row and the end row `■ interrupted` follow. efr knows what the call
changed only at the end of the turn, so the row waits for that end. The fact shows
only for files in a project root, because efr counts only there. Outside every
project, the row has no fact, and no changes row follows. When the row does not fit,
the time goes first. Then efr cuts the command in its middle. In ASCII the
mark is `#`. `efr history` shows the same row.

After Ctrl+C, efr waits at most 3 seconds from the key for the end of the turn. When
the end does not come in that time, or when you press Ctrl+C again, efr shows the row
with no fact, then the note `interrupted after 2.3s`, and ends. `efr history` then
shows the fact that the live row does not have.

### Calls that fold

Calls that changed nothing and follow each other fold into one row:

```text
  ✓ 3 checks  look for imv in the installer (exit 1) · find which image viewer it installs (+1)
```

- The row names the calls in their order, each by its name. A read names the full
  path of its file. The row holds only whole names while they fit, then `(+n)` for
  the rest.
- A quiet probe that said "no" comes first, with `(exit N)` in yellow. It never goes
  into `(+n)`.
- The size of an image that a read took comes after the names, such as
  `image 1920x1080` or `2 images`.
- The time is the sum of the times of the calls, from 2 seconds on, in whole seconds
  from 10 seconds on.
- A fold of one call is the row of that call alone, with no command row. A quiet
  probe alone keeps its dim `✗` and `exit N`.
- In ASCII the mark is `+`, the calls stand apart by ` // `, and `×2` is `x2`.

The row grows in the live zone while the calls come. efr writes it to the scrollback
when something else comes, and that ends the run: a call that changed a file, an exit
from the sandbox, a real error, a refusal, an allow of the reviewer, a question, a
job, a steer, a lane note or an answer. A thought and the status row end no run.
Ctrl+O shows the newest row of folded calls in full in the live zone (see
[Ctrl+O and the full form](#ctrlo-and-the-full-form)).

These calls fold:

- A read (the `read_file` tool) that went well.
- A shell call that ran in the sandbox with no exit, no job and no question, that ended
  with an exit code, and that efr can prove changed nothing (see below). Its exit code
  is 0, or it is a quiet probe. efr has no note for it: no blocked host, no refusal on
  the bus, no stopped process and no change of a setting.

Nothing folds in these cases, and each call is a row of its own:

| When | Why |
|---|---|
| The output is not a terminal | A pipe gets each row whole. |
| `render.calls = "full"` | You asked to see each call in full. |
| The permission mode `full` | A call runs with your rights, with no sandbox. |
| `manual` or `cautious` outside a project | The calls run in the hidden shell with your rights. |
| `snapshot.enabled = false`, or a project with more files than `snapshot.max_files` (20000) | efr takes no snapshot, so it cannot prove anything. This holds from the first call where efr knows it. |

In `cautious` in a project, reads fold. In `manual`, each read asks, and a call with a
question is a row of its own, so a read folds only when one of your rules allows it. A
shell call never folds in these modes, because it runs in the hidden shell with your
rights.

### What efr proves before it folds a call

An empty compare of two snapshots is no proof that a call changed nothing. So efrd
checks more, and tells on each shell call what it proved. A call folds only when all
of these are true:

- The sandbox let the call write only in the project, which efr compares, and in
  `$SCRATCH`, `/tmp` and the caches of the tools. Outside every project, a call in the
  sandbox that could write only `$SCRATCH`, `/tmp` and the caches can fold too.
- The compare found no file that changed, is new or is gone.
- The compare left out no nested repository and no name that is not UTF-8. A file
  that efr could not read, or that is too large to copy, keeps its size, its times
  and its inode.
- The state of the git dir of the project is the same: `HEAD`, the refs, the reflogs
  of `HEAD` and of the stash, the config and the entries of the index. So
  `git commit`, `git branch`, `git stash` and `git add` each give a row of their own.

The proof does not cover these, and a call that changes only them folds:

- Files that git ignores, such as `target/` and `node_modules/`. So `cargo clean` and
  `rm -rf node_modules` fold. efr ignores `__pycache__/`, `.pytest_cache/` and
  `node_modules/.cache/` in every project, also when the project does not.
- An empty dir, such as of `mkdir newdir`, and a mode change other than the exec bit,
  such as `chmod 600 a.txt`.
- `$SCRATCH`, `/tmp` and the caches of the tools. efr takes no snapshot of
  `$SCRATCH`, the work space of the agent.

A call with a grant that reaches past the files, such as a socket, a whole bus, the
keyring or the network, does not fold. A view (`needs.view`) only reads, so a call with
a view can fold. A bus view goes through efr's bus filter, which lets through only read
methods.

A read before the first snapshot of the turn can fold in a project with more files
than `snapshot.max_files`, unless efr knew the size of the project from an earlier
turn. A read changes nothing, so this changes only the look.

A project with a nested repository or a submodule folds no shell call. A commit that
you make in another terminal while a call runs gives that call a row of its own.
[ADR 0030](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0030-what-efr-proves-before-it-folds-a-call.md)
records the decision.

### Quiet probes and real errors

A probe asks a question and gives the answer as its exit code. `rg TODO src` exits 1
when it finds nothing, and `test -f out/bin` exits 1 when the file is not there. That
is no error. These programs are probes: `rg`, `grep`, `git grep`, `which`,
`command -v`, `type`, `test`, `[`, `[[`, `diff`, `cmp`, `git diff --quiet`, `pgrep`,
`pidof` and `systemctl is-*`.

A call with an exit code other than 0 is a quiet probe when all of these are true:

- Its last command is a probe.
- Each command before the probe in the same `&&` or `||` list is a probe or a `cd`.
- The exit code is from 1 to 125. The codes 126, 127 and 128 plus a signal are never
  a "no".
- The probe does not send its stderr to another place, such as `2>&1` or a file.
- The call wrote nothing to stderr: efr counted no byte on it, or, with no count, the
  call printed nothing at all. `2>/dev/null` is not enough: zsh writes its own errors,
  such as `no matches found: *.nomatch`, past it.
- No option of zsh (`errexit`, `errreturn`, `pipefail`) can give the line the exit
  code of another command.

In `auto` the sandbox counts the bytes on the stderr of the whole call, also a line
that the shell writes at its start. A probe that wrote to stderr, such as
`rg: src: No such file or directory`, is a real error. In `manual` and `cautious` efr
has no count. There a probe is quiet only when the call printed nothing. So `diff`,
`cmp` or `which` that print an answer are real errors there.
[The stderr count of a probe](../sandbox.md#the-stderr-count-of-a-probe) tells more.

A quiet probe folds with its exit code first. When it cannot fold, it is a dim row of
its own:

```text
  ✗ $ rg -n "refresh_expired" tests/api  exit 1
```

The model still gets the exit code. Any other program with an exit code other than 0
is a real error, with a red `✗`:

```text
  ✗ rg  exit 2
      $ rg -n 'Exec=(imv' ~/.local/share/applications
    regex parse error:
        Exec=(imv
    error: unclosed group
```

### A read

A single read names its file. A read of an image names its pixels at the end of its
row, or of the row of folded calls that it joins:

```text
  ✓ read docs/shot.png  image 1920x1080
```

### A call that changed files

A file write names its file and the lines that it added and removed. The diff of the
first edit of a file in the turn follows it, 4 columns in, with no file headers and no
line numbers. A later edit of the same file shows its row only. A hunk starts with a
short header that names its line and its function, unless it is the first hunk and no
line before it names one. In code, that line is the nearest line before the hunk that
starts with a letter at the left edge, such as `impl Turn {`. In Markdown it is the
heading, and in TOML the table. The diff keeps one line around each change. The diff
of a question keeps three lines, because you judge that change before it happens:

```text
  ✓ edit src/turn.rs  +5 -1
    @@ 88 impl Turn
          pub fn finish(&mut self) -> usize {
    -         self.state = State::Done;
    +         while let Ok(msg) = self.rx.try_recv() {
    +             self.pending.push(msg);
    +         }
    … 3 more lines
```

A diff shows its lines up to the 4th changed line and `… n more lines` when that
saves 2 rows or more. Else it shows all of its lines. A row of a diff that is wider
than the window ends with `…`: the turn never wraps it. The full form shows the whole
diff.

The words are `edit`, `write` (with a dim `new` for a new file), `delete`, `move a → b`
and `patch 3 files`. A patch of several files shows one row for each file, each with
its own diff.

A shell call that changed files names them on its row, after its name. efr takes this
fact from its snapshots, not from the output:

```text
  ✓ $ cargo add rusqlite -p efr-store  changed Cargo.toml +1 · Cargo.lock +18
  ✓ tidy the build  deleted 14 files
      $ find tests/fixtures/old -maxdepth 1 -name "*.json" -mtime +7 -print -exec rm -f {} +
  ✓ write the imv desktop file  new ~/.config/imv/config +6
```

Each kind (`changed`, `new`, `deleted`, `renamed a → b`) names at most 2 files, else
it counts them. When all files have one kind and they are more than 2, the row counts
every file of the call and names none, such as
`✓ $ rm -rf ~/.cache/yay  deleted 1 812 files`. A count of files groups its
thousands with a space. A file of the project shows its base name. A file outside the project
shows its path: `~` for your home directory, such as `~/.config/imv/config`, else the
full path. A file in your home directory that efr copied before the call counts too.
A binary file, and a file that efr could not count, show with no line counts. When the
row does not fit, efr removes whole files from its end. When the first file does not
fit, efr cuts its path in the middle and keeps the file name, such as
`new ~/…/imv.desktop +6`.
[Undo and diff](undo-and-diff.md) tells more.

### Web search

The provider of the model runs a web search inside the model call (see
[Permission modes](modes.md#web-search)). Each search is one muted row in the lane
when it ends, with the query as the model sent it, the number of results when the
provider gives it, and the time:

```text
  ✓ web "ROB RUN" Proton Easy Anti-Cheat  10 results · 5s
  ✓ web "ROB RUN" areweanticheatyet  5s
  ✓ web open areweanticheatyet.com/game/rob-run  2s
  ! web "ROB RUN" 1.4 patch notes Linux  too many requests · 1s
```

- A Claude model gets the number of results, also `0 results`. An OpenAI model does
  not, so its row shows only the time.
- A long query is cut after the last whole word that fits, then `…`. The number and
  the time are never cut. `efr history` shows the whole query.
- Several searches give one row each. They never fold, and the rows come in the order
  in which the model started the searches, also when they run at the same time.
- An OpenAI model can open a page: `web open` and the page without `https://` and
  `www.`, as a link to the full address. A search for text inside a page gets no row.
- A failed search shows `!` and the reason in yellow: `too many requests`,
  `search limit of this turn reached` or `web search not available`. The model goes on
  without that source.

An answer of a Claude model marks each part that a page backs with `[1]`, `[2]`, in
the link colour, before the punctuation. Where the terminal supports links, the mark
is a link to the page. After the answer, one blank row, then the list of the pages
that the answer cites, in the order of their first mark:

```text
[1] https://areweanticheatyet.com/game/rob-run  ROB RUN · Are We Anti-Cheat Yet?
[2] https://www.protondb.com/app/2384710  ROB RUN · ProtonDB
```

The list shows the whole address, so you can open or copy it. On a narrow screen the
title is cut, then left out; efr never cuts an address. An answer of an OpenAI model
shows its links as the model wrote them, as normal Markdown links, and the list of
the pages that it cites follows it in the same way.

When the output is not a terminal, such as in a pipe or a file, the answer keeps its
Markdown, but each mark is the plain text `[1]`. The list of pages goes to stderr and
names each address.

## Questions

When the agent asks for approval, a card shows below the reply, after one empty row:

```text
 ?  allow outside the sandbox
    cd ~/p/app && find target/debug/build \
        -path '*ghostty*' -type f | awk '{print $1}'
    runs with your full rights: files, secrets, network
    programs  cd, find, awk
    y allow   n deny
```

The ` ? ` badge is yellow in reverse video, and the title is bold yellow. The card has
no frame and no bar: its rows stand four columns in, so a copy of a command holds
nothing of the card. A label, such as `why` or `programs`, is dim, and its value
follows after two spaces. The `why` row says why the mode asks, such as
`why  cautious asks before a command that is not on its list of read-only commands`.
The keys are bold yellow.

`y` allows, and `n` denies. At some questions, `a always…` saves a rule, so the same
action runs with no question next time. After `a`, the card shows the rule and asks
once more:

```text
    always saves the rule  network index.crates.io for cargo
    y save the rule and allow   n back
```

When you answer, the card gives its place to two rows at column 0, between blank rows:
the question, and your answer in bold. The rows of the call follow in the lane:

```text
? allow network (github.com) for git push
› allow

  ✓ $ git push -u origin fix/steer-race  3.1s
```

The other answers are `› deny`, `› allow always`, `› allow · phone` (an answer from
the phone) and `› no answer` (the question expired). An `a` answer and the rule that
it saved make one row: `› allow always · saved as sandbox.allow[2]: …`. A question
takes the keys first: the input row hides and keeps its text, and comes back after
the question.
With `render.bell = true`, efr rings the bell once when a card shows, so the terminal
can mark the tab.
[Permission modes](modes.md) tells what asks you in each mode.

### The model's question

The model can ask you a question with 2 to 4 options (the tool `ask_user`). The turn
waits for your answer. The card shows the question as its title and one row for each
option:

```text
 ?  Which database should the app use?
    1 Postgres 16  the recommended choice; the server already runs it
    2 SQLite  one file, no server
    3 Keep the current setup
    t type an answer   esc skip
```

- Press a digit to pick that option. It answers at once.
- Press `t` to type an answer of your own. An answer line opens in the card, with the
  row `Do not type a password or a token here.` and the keys `enter send   esc back to
  the options`. An answer has at most 1024 bytes. Enter on an empty line sends nothing.
- Press Esc to skip the question. Ctrl+C interrupts the turn, as at every card.
- A key that you typed before the card showed never answers it, and a key that sends
  an escape sequence, such as an arrow or F5, never counts as a digit.
- In a job notice turn, the title ends with `(job notice turn)`.
- When another client must answer, the card says `waiting for another client to
  answer`, and the digits are muted.

The question has no row of its own as a call. When it ends, the question and your
answer take the place of the card:

```text
? Which database should the app use?
› Postgres 16
```

Your answer can also be the text that you typed, `› SQLite · phone` (an answer from
the phone), `› skipped` or `› no answer`. When you skip a question or nobody answers
it, the model goes on with a choice that is safe and easy to undo.

An answer is information for the model. It allows no command and changes no mode. When
efr refuses an action that your answer asked for, the model tells you, and you ask for
it in a message. When nobody who can answer follows the conversation, the question
waits `presence.away_wait_secs` (300 s); then the model goes on with a safe choice. A
piped `efr send` cannot read keys, so it is no answerer.
[Permissions and rules](../permissions.md#the-models-question) has the rules.
`efr history` shows the same two rows. A question with no end shows with its options.

When efr does not take an answer, such as an answer to a question that ended, the view
says `the answer was not taken: <reason>`.

## The live zone

The live zone is the bottom of the view while a turn runs. efr draws it again at each
change, and nothing of it stays in the scrollback until efr writes it there.

A running call shows its row with the spinner, its name, its time from 1 second on in
whole seconds, and how full the context is. The status row hides meanwhile, because
the row of the call has the spinner. A long command shows its name, and the whole
command under it: `$ ` at column 6 and the next rows at column 8, at most 4 rows. The
4th row ends with `…` when more of the command is left. Each line of a command of
several lines starts a row of its own. The last three lines of the output with text
in them follow at column 4, with the spaces at their start and with `~` for your home
directory:

```text
  ⠹ find where rex gets started  3s   ctx 38%
      $ which rex; systemctl --user list-unit-files | rg -i
        rex; systemctl list-unit-files | rg -i rex; rg -il
        rex ~/.config/systemd ~/.config/autostart
        ~/.config/hypr ~/.config/sway ~/.config/niri …
    ~/.cargo/bin/rex

›   ctrl+b background · enter steer · tab queue · esc interrupt · ctrl+o all
```

- A running edit, write or patch shows its row only. Its diff shows when the call
  ends. While its question waits, the card shows the diff.
- A call whose question waits shows nothing until you answer. Its time counts from
  your answer.
- A row of folded calls grows above the running call while the calls come.
- A text of the model that streams waits here at column 0, with the mark of an answer,
  until the next event gives it its form (see [Lane notes](#lane-notes)).

## The input row

While a turn runs, the input row below the status row shows `› `. One blank row stands
between them. When the row is empty, it shows a hint, one blank column after the
cursor:

```text
›   enter steer · tab queue · esc interrupt · ctrl+o all
```

While a shell call that Ctrl+B can move runs for 2 seconds or more, the hint starts
with `ctrl+b background`. With `render.calls = "full"` the hint does not name Ctrl+O.

When the row is too narrow for all the keys, the hint removes keys in this order until
the other keys fit: `tab queue`, `enter steer`, `esc interrupt`, `ctrl+b background`.
`ctrl+o all` stays the longest. The keys that stay keep their order. At 60 columns,
while a shell call runs:

```text
›   ctrl+b background · esc interrupt · ctrl+o all
```

If the row is too narrow for the last key, efr cuts it. While Ctrl+O shows the calls
in full, the last key is `ctrl+o less`.

| Key | What it does |
|---|---|
| Enter | Steer the turn. The model reads the text at its next call, and the text shows in the reply as `› <text>`, in bold, with one blank line above and below it. |
| Tab | Queue the text as a prompt that runs after the turn. efr follows that prompt too. |
| Alt+Up | Take back the newest prompt that you queued. Its text comes back into the row. |
| Esc | Interrupt the turn. |
| Ctrl+C | Clear the row. On an empty row, interrupt the turn, show its end (at most 3 seconds) and end efr. |
| Ctrl+Z | Stop efr, as for any program of your shell. `fg` brings the view back. |
| Ctrl+X | Stop the newest running background job, after a question. |
| Ctrl+B | Move the running shell call to a background job. In tmux, press it twice. |
| Ctrl+O | Show the newest row of folded calls in full in the live zone, or fold it again (see [Ctrl+O and the full form](#ctrlo-and-the-full-form)). The text in the row stays. |
| Ctrl+J or Alt+Enter | Add a new line. |

The row edits like a shell line: the arrows, Home, End, Ctrl+A, Ctrl+E, Ctrl+U,
Ctrl+W, Ctrl+K, Alt+B and Alt+F. Ctrl+B does not move the cursor back; use the Left
arrow. A paste keeps its newlines and never sends.

Above the status row, each steer that the model did not read yet shows as
`↳ steer  <text> · not read yet`, and each queued prompt as `↳ queued  <text>`. At most
three rows show; more make one row, such as `↳ 2 more queued`.

Keys that you type while the prompt goes out land in the row, so you can type at once.

### Esc and Ctrl+C

Esc interrupts the turn and keeps your work:

- Steers that the model did not read yet go again as a new prompt, with the note
  `interrupted to send your message`.
- The prompts that you queued come back into the row. So nothing runs that you did not
  see.

Esc never stops a background job. Ctrl+C with text in the row clears the text. On an
empty row, Ctrl+C interrupts the turn and ends efr. Before it ends, efr follows the
turn to its end for at most 3 seconds from the key, so the row of the stopped call,
the changes row and the end row show, as after Esc (see
[An interrupted call](#an-interrupted-call)). A second Ctrl+C ends the wait at once.

### Ctrl+Z and fg

Ctrl+Z stops efr while it follows a turn. The turn goes on in efrd. Before efr stops,
it erases the live zone and gives the terminal back its settings, so your shell writes
its stop line where the live zone was, and no old row stays on the screen. After
`fg`, efr draws the live zone again below the lines of your shell and reads keys
again.

From the first turn that efr follows, efr stops with a signal of its own. So zsh says
`suspended (signal)`, not `suspended`, and bash says `Stopped (signal)`.

### Text that is left in the row

Text that is still in the row when efr ends comes back to your command line as
`, <text>`. You can edit it and send it, or remove it. The text never goes back to the
shell through a process argument.

### Steer from another terminal

`,! <text>` steers a running turn from another terminal. It acts on the conversation
of that terminal's last prompt.

## Ctrl+O and the full form

While a turn runs, Ctrl+O shows the newest row of folded calls in full in the live
zone. Press Ctrl+O again to fold the calls again. A dim head row stands in the lane,
and each call of the row follows in the full form. The hint of the input row says
`ctrl+o less` while the calls show:

```text
  ✓ 2 checks  $ cargo test -p efr-daemon steer · lint the daemon  46s
  ctrl+o · the 2 checks in full
  ✓ run the steer tests  38s
      $ cargo test -p efr-daemon steer
    test result: ok. 12 passed; 0 failed
  ✓ lint the daemon  7.8s
      $ cargo clippy -p efr-daemon --all-targets -- -D warnings
        Finished `dev` profile [unoptimized + debuginfo] target(s) in 7.71s

  ⠼ thinking   2s   ctx 41%   work/claude-opus-5-5 high

›   enter steer · tab queue · esc interrupt · ctrl+o less
```

- efr writes nothing of it to the scrollback. The row of folded calls stays as it
  was, and the next calls join it.
- The newest row is the row that grows now, else the newest row that efr wrote. When
  a call joins the row or a new row starts, the calls in full show it at once.
- A fold of one call gets the head `ctrl+o · the check in full`, then that call.
- The calls in full take the rows of the screen that the rest of the live zone does
  not use, but at most half of the rows of the screen. The status row, a running
  call, the input row and the other rows keep their place. When the calls do not fit,
  their last rows show under one dim row, such as
  `… 12 more rows · ,last shows all`. After a resize efr measures again.
- When you make the window much shorter while the calls in full show, the terminal
  can push some of their rows into the scrollback. efr cannot erase rows there. Press
  Ctrl+O to close the calls in full before you make the window shorter.
- The calls in full hide while a question shows. At the end of the turn they go, and
  the rows in the scrollback stay folded. `,last` shows them in full.
- Ctrl+O does nothing before the first row of folded calls, while a question holds
  the keys, and with `render.calls = "full"`.
- On an empty line of the shell, between turns, Ctrl+O runs `,last`.

The full form is one form for Ctrl+O, `,last`, `efr history -v` and
`render.calls = "full"`:

- The mark and the whole name of the call, then how it ended, with its time from a
  tenth of a second on. A shell call with a purpose shows by its whole purpose, also
  when its command is short, and the command stands under it.
- Under a shell call whose name is not its command: the whole command at column 6,
  `$ ` and one command on each row. A row ends at each `;`, `&&`, `||` and line break
  of the command, and a pipe stays in its row. efr never changes the text of the
  command.
- Under a call in the sandbox that had a view of the host (a bus view or the network
  view), at column 4: one muted `sandbox:` row that says where the call could write
  and which views it had, such as `sandbox: writes in the project, $SCRATCH, private
  /tmp; no network; session bus view`. A call with no view has no such row.
- Under it at column 4: the last three lines of the output, with `~` for your home
  directory. When the output has more lines with text, one muted row above them
  counts them, such as `… 212 earlier lines`. An output that efr cut in its middle
  has no such row, because the count would be wrong.
- An edit with its whole diff, also a later edit of the same file.
- A moved call with the row of its job.

On a terminal, efr wraps each row of the full form itself at the window width, at
most 100 columns. A row breaks at a space. It breaks inside a word only when the word
alone is wider than the room. Each next row starts where the text of its row starts:

- a command under the text after `$ `, also a later command of a chain;
- an output line under its first character;
- a `sandbox:` row under its first character;
- a row of a diff under its code, and the background of the row goes on;
- a lane note, a refusal and a job row under the text after the mark;
- the `›` prompt of the `,last` head and a `?` question under their text.

```text
  ✗ find where rex gets started  exit 2 · 0.8s
      $ which rex;
        systemctl --user list-unit-files | rg -i rex;
        systemctl list-unit-files | rg -i rex;
        rg -il rex ~/.config/systemd ~/.config/autostart ~/.config/hypr ~/.config/sway
        ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null
    ~/.cargo/bin/rex
    rex.service                                disabled        enabled
```

The answer keeps the soft wrap of the terminal under `●`. Off a terminal nothing
wraps: a pipe gets whole lines. A copy of a wrapped row holds line breaks. So a
command of more than one row is a link (OSC 8) to a file that holds the whole command
on one line: `$XDG_RUNTIME_DIR/efr/calls/<call id>.txt`. efr writes the file once,
with mode 0600, and removes such files after 7 days. There is no link and no file
when OSC 8 links are off, and when `efr` runs over SSH. The calls that Ctrl+O shows
have no link: `,last` has it.

## A command that waits for input

When a command of the agent waits for an answer, an answer line takes the place of the
input row. Type the answer after `›` and press Enter:

```text
? the command waits for input  enter answers · ctrl+c stops the command
› y
```

- efr does not show a password as you type it, not even as dots:
  `? password for sudo  typing is hidden · enter answers`.
- A prompt that looks like a password prompt behind another program, such as ssh,
  says so: `? looks like a password behind ssh  typing is not shown here; ssh decides
  the rest`.
- When a command prints nothing for 10 seconds and efr sees no prompt, a dim line
  offers `Ctrl+\`: `no output for 10s · ctrl+\ types an input for the command`.
- While the last output line looks like a password prompt, the input row hides. What
  you type then never goes to the model.

[The hidden shell](hidden-shell.md#a-command-that-asks-for-input) has the details.

## The start of a turn

A reply has no first line of its own: your prompt line already shows where the prompt
goes. One blank row stands under it. A row in the lane comes only when something
changed:

```text
  ↪ back to "fix steer race" in app (2 h ago)
  ⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high · context compacted 86k → 6k
```

- `↪` tells that the terminal's conversation changed: back to an older one, a new one
  after a `cd`, one that this terminal picked up. A pick-up names the mode of the turn
  when the corner of your prompt shows another one, such as `↪ picked up "fix the
  proxy test" in app (25 min ago) · runs as cautious · ,new starts fresh`.
  [Conversations, resume and search](conversations.md#the-pick-up-row) has the
  sentences.
- `↪ job j1: a job notice started this turn (not your input)` opens a turn that a job
  notice started, in place of your prompt (see [Background jobs](jobs.md)).
- `⇄` tells that the turn runs on another model, provider or account. When the switch
  made efr compact the context first, the line says so. When only the account or the
  provider changed, it ends with `cache starts cold`: the new provider has no prompt
  cache for the conversation yet. Then both sides name their account as `,model`
  takes it, also the default one: `⇄ b/gpt-6.1-sol medium  was openai/gpt-6.1-sol
  medium · cache starts cold`.
- When both changed, `↪` comes first.

A prompt with attachments (`@path` in a `,` line) gets a row for them, after these
lines and before the reply. `efr history` shows the same rows under the model row of
the prompt:

```text
  @ image shot.png 1920x1080 2.1 MB, pdf report.pdf 3.4 MB, text data.csv 48 KB as a path
```

When efr can tell why an image or a PDF goes as a path, each file gets its own row:

```text
  @ image shot.png 2.1 MB as a path · broken image
  @ pdf report.pdf 3.4 MB
  @ pdf manual.pdf 18 MB as a path · over 5 MiB
```

- Each file shows its kind (`image`, `pdf`, `text` or `file`), its name and its size.
  An image also shows its pixels.
- `as a path` tells that the model of the turn gets the path of the file, not its
  content, and it can open the file with a tool. A text file and each other file always
  go as a path, with no reason. An image or a PDF goes as a path when the model does
  not read that kind, or when efr cannot send it as content.
- The reason after `·` is one of: `broken image`, `too many pixels`, `too large`,
  `animated`, `locked PDF`, `over 5 MiB`, `over 100 pages`, `pages not counted`, `the
  model reads no images` and `the model reads no PDF`. A turn of an older efr shows
  `as a path` with no reason.
- The name is a link to the copy of the file in `$SCRATCH/attachments`: Ctrl+click
  opens it in the viewer of your system. A rule of your window manager can make that
  viewer window float. There is no link when OSC 8 links are off, and when `efr` runs
  over SSH: the copy is on the other machine.
- A row that is too wide goes on 2 columns in. A file never breaks across two rows: a
  row breaks only between two files, or before `as a path` in a row of one file.

When efr stops to send a file as content, one row says so where it happens, also in
`efr history`:

```text
not sent: shot.png. The provider refused it; the model gets the path.
not sent from now on: 46 older images. The request had too many; the model gets the paths.
```

A prompt that sets its own mode, model or effort gets no line for it. A turn in full
mode gets no line either: `,mode full` says once what full mode does.

## The end of a turn

The end of a turn is one blank row, then at most a few rows in the lane with no blank
row between them. The done row is the last row. Your prompt theme sets the space above
your next prompt:

```text
  3 files changed  +11 -2  desktop.txt, mimeapps.list, ~/.config/imv/config · efr undo reverts them
  ✓ done  19s · ctx 7%
```

- The changes row tells which files the turn changed, also the files in your home
  directory. One file shows its path. More files show at most three names, in the
  order of the calls that changed them, then how many more. A file of the project
  shows its base name. A file outside the project shows its `~` path, or its full path
  outside your home directory. When the row does not fit the window, efr first cuts a
  long path outside the project in its middle and keeps the file name, such as
  `~/…/imv.desktop`. When the row still does not fit, the first names that fit stay,
  and `(+2)` counts the files with no name, such as `main.rs (+2)`. When not even the
  first name fits, the names go.
- A completed turn that changed files always has the changes row, also when no row of
  a call named a file, such as a turn whose only write is by a job.
- The row ends with `· efr undo reverts them` (`it` for one file) when `efr undo` can
  take the turn back and a shell call changed a file. The rows of a file tool already
  name what it changed.
- When another program or a job also changed some files of the row, plain `efr undo`
  does not revert them: they need `efr undo --force`. Then the row says how many files
  plain `efr undo` reverts, such as `efr undo reverts 2`, for every kind of call. When
  it reverts none, the row has no hint. A muted row below names the other files:
  `1 also changed by another program · notes.txt · efr undo --force reverts it`, or
  `also changed by another program · efr undo --force reverts them` when it is all of
  them. When this row does not fit, the path goes, then `reverts it`.
- The row counts only the files that a call of the turn changed. A file that another
  program changed in the project during the turn, such as your editor, gets a muted
  row of its own below it:
  `1 file changed by another program · docs/shot.png · efr undo leaves it`. At a
  narrow width the row has no path. [Undo and diff](undo-and-diff.md#at-the-end-of-the-turn)
  tells when it shows.
- A turn that `efr undo` already took back has no undo hint in `efr history`.
- The last row tells how the turn ended: `✓ done`, `■ interrupted` or `✗ failed`. The
  muted part after it is the time and how full the context is. The time shows from 1
  second. `efr history -v` adds the tokens and the part of the turn's input that came
  from the provider's prompt cache:
  `✓ done  4m 12s · ctx 46% · 88.2k in · 5.1k out · cache 91%`.
- An interrupted or failed turn that `efr undo` can take back has the row of
  `efr undo` in its place, such as
  `changed 4 files  +12 -3  in app and 2 in ~ · efr undo reverts this turn`. When
  the row does not fit, the place goes:
  `changed 213 files  +2 -1  efr undo reverts this turn`. An interrupted or failed
  turn that `efr undo` cannot take back counts its files, such as
  `1 file changed  +5 -3`: the rows of the calls above name them.
- A file of your home directory that `efr undo` cannot revert has a row of its own,
  such as `changed ~/.aws/config · efr undo cannot revert it (masked)`. A file that
  runs code later, such as `~/.zshrc`, has the row `changed ~/.zshrc · efr undo
  reverts it` only when the changes row does not name it: in an interrupted or failed
  turn.
- A turn that searched the web counts its searches last on that line: `· 5 searches`,
  or `· 1 search`. Failed searches and opened pages do not count. When the searches
  read the provider's stored copy of the web (an OpenAI model in cautious mode), the
  line says `5 searches, stored copy`. The first time in a conversation, one muted line
  under it says what that means:
  `a stored copy of the web can be some days old · ,mode auto searches the live web`.
  When `web.search = "cached"` in `config.toml` asks for the stored copy, no mode
  changes it, and the line names the setting instead of `,mode auto`.
- When the model stopped for a reason, such as the output limit, a line before the
  end says why: `! stopped: the answer reached the output limit (max_tokens)`.
- Under an interrupted turn whose steers go again as a new prompt, a line says so:
  `your steer "use TurnState" goes again as a new prompt`.

A failed turn names its reason under the last line, and the command that fixes it on
a row of its own, so you can copy it with a double click:

```text
  ✗ failed  9s
    the login of anthropic-api expired at 14:02
    efr login anthropic
```

When the account of the turn is out, such as a ChatGPT plan at its usage limit, the
rows name the other accounts that serve the same model, each with its `,model`
command on a row of its own. efr never switches by itself. See
[Models and login](models-and-login.md#when-a-prompt-fails).

`efr` then exits with code 1 and prints no other message.

When a turn ends, a job ends, or a question waits in a terminal that does not follow
the turn, that terminal shows a notice about it. A question shows one line, in the
warning colour. An approval and a question of the model give the same line:

```text
efr: a question waits in "fix steer race" (/dev/pts/4) · ,resume 019a7c02
```

### Notices at a waiting prompt

At a waiting zsh prompt, the notices of efrd show at once, above the prompt. The text
that you typed stays. zsh draws the prompt and your text again below the notices; the
old prompt line stays above them, as for the job notices of zsh itself. A notice that
comes while a program runs in the terminal shows at the next prompt.

The row of a job and the turn of a job notice show in the form of the turn view: rows
in the lane, the answer with `●` and rendered Markdown, and the end rows:

```text
~/p/app main ❯ git st                                                    app · auto
  ✓ job j3 ended after 4m 12s · npm run build

  ↪ job j1 (CPU monitor): a job notice started this turn (not your input)
  ✓ read $SCRATCH/jobs/j1.out

● The CPU reached 86°C at 14:02, above the 80°C mark of the monitor.

  ✓ done  9s · ctx 12%

~/p/app main ❯ git st                                                    app · auto
```

- The head row names the jobs and the title of the conversation. In a narrow window
  the title is cut first, then the row says `a job notice turn (not you)`.
- A long answer shows its first rows and `… 5 more rows · ,last shows all`. It gets
  the room of a text that the live view holds: 10 rows or a third of the rows of the
  screen, whichever is less.
- For these notices the plugin runs one hidden command, `efr notice`, with a
  deadline of 1 second. It writes all rows at once, or none. When it writes none, such
  as when efrd is slow, the plugin prints the plain line that efrd wrote, such as
  `job j3 ended after 4m 12s · npm run build` or `efr: job notice turn finished (job
  j1): CPU monitor; ,last shows it`. Every other notice prints its line and starts no
  program. [ADR 0032](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0032-one-renderer-for-the-rows-above-a-prompt.md)
  records the decision.

efrd wakes the prompt through a FIFO next to the notice file of the terminal
(`notices/<tty>.wake`, see [Storage](../storage.md)). One shell per terminal reads
it: a nested zsh on the same terminal leaves it to the outer shell while that shell
runs, and shows its lines at its next prompt. A shell after `exec zsh` reads the FIFO
again. No program that you start keeps the FIFO open.

### Desktop notices

efr can send a desktop notice through your terminal (OSC 777, with the title `efr`).
The body names the place and what happened, never a prompt, a command or text of the
model, because your system keeps a history of notices:

| Body | When |
|---|---|
| `app: a question waits` | A card waited 10 seconds here and you typed no key. Also a question of efrd at a waiting prompt. |
| `app: a command waits for input` | An answer line waited 10 seconds here and you typed no key. Also a command left in the hidden shell that waits for your input. |
| `app: done in 4m 12s` | The last turn of the view ended, and it took at least `notify.after_secs` (30). |
| `app: failed after 1m 3s` | The same, for a failed turn. |
| `app: job notice turn finished` | A job notice turn ended (at a waiting prompt). |
| `app: job notice turn failed` | A job notice turn failed (at a waiting prompt). |
| `app: job notices wait for your next prompt · the hourly limit of all conversations (12) is reached` | Job notices reached an hourly limit (at a waiting prompt). The body names the limit: the limit of this conversation (`this conversation reached its 6 notice turns this hour`) or the limit of all conversations, with its number. |

- The place is the name of the project, else the last part of the directory, else
  `~`.
- A question sends one notice per wait. A key, or the end of the wait, stops it. A
  card that another client must answer sends none.
- The end notice needs a turn that ran for at least `notify.after_secs` after you
  last answered a card in this view, or after its start: a wait for your answer does
  not count. The body names the whole time of the turn. An interrupted, cancelled or
  withdrawn turn sends none. `notify.after_secs = 0` sends one at the end of every
  turn.
- No notice goes out within 10 seconds after a key, because you are at the keys. So
  the answer to a card right before the end of a turn sends no end notice. Ghostty
  on Linux shows a notice also in the split that has the focus, so a turn that you
  watch with no key still sends its end notice.
- At a waiting prompt, a line that efrd shows at once sends its notice; a line that
  shows at your next Enter sends none, because you are at that terminal.

`notify.terminal` decides where efr sends them: `auto` (the default) only in Ghostty,
and never inside tmux, GNU screen or zellij; `on` in every terminal; `off` never. The
notice needs stdout to be a terminal. Ghostty on Linux shows the notice also while its
split has the focus, so a question waits 10 seconds with no key first.

Ghostty can also tell you that a command ended (`notify-on-command-finish`). A `,` line
is a command of your shell, so Ghostty and efr would both send a notice at the end of
a turn. Leave that option at its default for efr:

```text
notify-on-command-finish = never
```

Else expect two notices at the end of a turn.

## The progress bar

In Ghostty 1.2 or later, kitty 0.47 or later and Windows Terminal, the tab shows a
progress bar while the turn runs. `render.progress` sets it: `auto` (the default),
`on` or `off`. With `auto`, efr never sends it inside tmux, GNU screen or zellij.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | Success. |
| 1 | The daemon failed the request, the turn failed or was interrupted elsewhere, the connection broke, or a config file has an error. |
| 2 | A usage error. |
| 3 | No daemon listens. |
| 130 | Ctrl+C, or Esc when the turn that it stopped is the last one. |

## Settings

These keys are under `[render]` in `config.toml`. Only `efr` reads them, each time it
runs.

| Setting | Default | What it sets |
|---|---|---|
| `turn_input` | `true` | The input row. `false`: keys that you type during a turn stay for your shell. |
| `motion` | `true` | The spinner and the band in the status row. `false` shows a still dot. |
| `turn_summary` | `true` | The last line of a turn. |
| `calls` | `"folded"` | How a turn shows its calls. `folded` folds the calls that changed nothing into one row, and Ctrl+O shows the newest of these rows in full. `full` folds nothing: each call shows in the full form when it ends, and a lane note shows whole. This is not the permission mode `full`. |
| `bell` | `false` | One bell when a question appears, so the terminal can mark the tab. |
| `progress` | `"auto"` | The progress bar of the tab: `auto`, `on` or `off`. |

`diff_lines` and `diff_lines_long` have no effect since 0.0.16. efr still reads them,
so an older `config.toml` stays valid. `efr history` does not read `calls`.

Under `[notify]` (efrd also hands `terminal` to the zsh plugin at your next prompt):

| Setting | Default | What it sets |
|---|---|---|
| `terminal` | `"auto"` | The desktop notice: `auto` (only Ghostty, never in a multiplexer), `on` or `off`. |
| `after_secs` | `30` | The shortest turn whose end sends a desktop notice, in seconds; `0` is every turn. |

`[render.colors]`, `palette` and `theme` set the colours.
[Settings](../configure/settings.md) and the
[config.toml reference](../config.md#render) tell how. `NO_COLOR` turns colours off.
Then the fences of a code block come back, dim, and a removed line of a diff is dim,
so the reply still reads as Markdown. The rows of the lane are dim. The marks `●`,
`!`, `?`, `›`, the `✗` of a real error and `(exit N)` are bold, and so are the
warning words and your own words. A purpose of the model is in italic.

efr writes each paragraph, heading, list item and quote of the answer as one line, and
the terminal wraps it. When you change the width of the window, the terminal wraps it
again, so no short rows are left. The terminal can wrap inside a word. A copy of a
paragraph is one line. A code block is never wrapped: a long line of code goes on in
the next row of the terminal, and a copy of it is one line. The background of a code
row and of a changed row of a diff is under the text and 1 column after it, not to
the edge of the window.

The rows of the lane are different. A row of work that fits the window stays whole.
A wider row is cut with `…`, one column before the edge of the window and at most at
column 99, so no row of work is wider than 100 columns. A command row, a lane note
and a purpose are cut after a whole word. A row of a diff is cut at a character. A
line of an error output keeps its start and its last 18 columns. The full form wraps
its rows itself (see [Ctrl+O and the full form](#ctrlo-and-the-full-form)). When
the output is not a terminal, efr cuts nothing.

For example, a long turn with 16 calls, a steer, a question of the model and an
approval takes 44 rows at 100 columns and 47 rows at 60 columns, from the blank row
under the prompt line to the done row. Its folds and its lane
notes keep it short.
