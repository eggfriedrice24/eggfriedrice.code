# Undo and diff

<!-- sources: README.md "Use" (the diff and undo bullet), "The auto mode" (deletes in the project, config files that run code); docs/sandbox.md "Undo", "Undo and jobs"; ARCHITECTURE.md "The project's git dir and undo"; docs/config.md [undo], [snapshot], [diff], [render]; crates/efr-cli/src/cli.rs (diff, undo); crates/efr-cli/README.md (the rows of efr diff and efr undo, the changes row, the end of a turn, groups of changed files); crates/efr-cli/src/commands/undo.rs, diff.rs and their snapshots; docs/adr/0008-snapshot-config-keys.md, 0009-undo-and-home-store.md -->

efr takes its own snapshots of your files while the agent works. With them, efr shows
what each turn changed, and `efr undo` takes a turn back. This works in every
registered project, with or without git. efr keeps the snapshots in its own store and
never writes the project's `.git` to take one.

efr takes no snapshot of `$SCRATCH`, the scratch directory of the conversation. It is
the agent's work space, like `/tmp`. A file there is in no changes row, in no
`efr diff` and in no undo. The row of a file tool call still names a scratch file
that it wrote, such as `write $SCRATCH/plan.md`.

## What a turn changed

### While the turn runs

- When the agent writes a file with a file tool, the row of the call names the file
  and counts its lines, such as `✓ edit src/a.rs  +3 -1`. The diff follows. It shows
  its lines up to the 4th changed line, then a dim `… 12 more lines`, when that saves
  2 rows or more. Else it shows all of its lines. Only the first edit of a file in a
  turn shows its lines. A later edit of the same file shows its row only. `efr diff`
  shows all of the diff. A deleted file shows no diff: the row under it says
  `deleted; its lines are in efr diff`.
- When a shell command changes files in the project, its row names them after its
  command. The row names 2 files of a kind, or counts them. A file of the project
  shows its base name. A file outside the project shows its path, such as
  `~/.config/imv/config`:

  ```text
  ✓ $ cargo add rusqlite -p efr-store  changed Cargo.toml +1 · Cargo.lock +18
  ✓ tidy the build  deleted 14 files
  ```

These lines say what changed while the call ran, not who changed it. A file that your
editor saved at the same time shows too (see "Limits", below).

efr leaves out 3 cache dirs in every project, at each depth: `__pycache__/`,
`.pytest_cache/` and `node_modules/.cache/`. This is also true when the project's git
does not ignore them or tracks their files. Their files are in no row, in no
`efr diff` and in no undo. The tools make them again. Each other dir follows the
project's git: a `.cache/` dir that git does not ignore shows.

### At the end of the turn

A turn that changed files ends with a line that counts the files and the lines, and
names at most three files. A later name leaves out the directories that it shares with
the first:

```text
3 files changed  +24 -7  crates/app/src/turn.rs, tests/steer.rs, CHANGELOG.md
```

This line counts only the turn's own files: the files that a call of the turn changed.
efr keeps a record of them for each turn, and the changes row, `,last`,
`efr history`, `efr diff` and `efr undo` all read the same record. A file that
another program changed in the project between the calls of the turn, or after the
last call, is not counted. It gets a muted row of its own, below the changes row:

```text
1 file changed by another program · docs/shot.png · efr undo leaves it
2 files changed by another program · notes.md · efr undo leaves them
```

The row names the first file. In a narrow terminal it shows no path. "Another
program" means "no call of this turn": you in your editor, a screenshot tool,
`,shell`, or a turn of another conversation in the same project. The row counts no
file that git ignores, and no file outside the project (see "Limits"). It does not
show while a background job of the turn runs, when a command of the turn still runs
after its call, or when a snapshot failed, because such a file can still be the
turn's own.

When another program or a job also changed some files of the changes row, plain
`efr undo` does not revert them: they need `efr undo --force`. The changes row then
says how many files plain `efr undo` reverts, and a muted row below it names the
others:

```text
3 files changed  +9 -2  main.rs, lib.rs, notes.txt · efr undo reverts 2
1 also changed by another program · notes.txt · efr undo --force reverts it
```

- The count shows for every kind of call, also for a turn of file tools only. When
  plain `efr undo` reverts no file of the row, the changes row has no hint, and the
  muted row says `also changed by another program · efr undo --force reverts them`.
- When the muted row does not fit, the path goes, then `reverts it`.
- The muted row comes first, then the row of the files of another program.
- A file outside the project counts too, when efr copied it and a job or a call that
  did not finish also changed it.

`efr diff --stat` puts the files in groups. The built-in groups are:

- `generated`: lock files such as `Cargo.lock` and `package-lock.json`, `*.snap`
  files, and files below `fixtures/`;
- `tests`: files below `tests/`, `test/`, `__tests__/` or `spec/`, and names such as
  `a_test.go` or `a.spec.ts`;
- `docs`: `*.md` files and files below `docs/`;
- `code`: every other file.

You can add your own groups in `config.toml`. Your groups match first, in the order of
the file:

```toml
[diff.groups]
evals = ["evals/", "*.eval.toml"]
```

A glob without `/` matches the name of a file in any directory. A glob that ends in
`/` matches every file below a directory of that name. Other globs match the whole
path from the project root.

## efr diff

`efr diff` prints the whole diff of the last turn of this terminal's conversation into
your scrollback.

| Command | What it shows |
|---|---|
| `efr diff` | The diff of the last turn. |
| `efr diff --stat` | A table of the groups, then each file with its counts. |
| `efr diff --stat --all` | The totals of every turn of the conversation that was not undone. |
| `efr diff --turn <id>` | The diff of another turn. |
| `efr diff --conversation <id>` | The last turn of another conversation. |

```text
$ efr diff --stat
code   +1  -1
docs   +1
total  +2  -1

changed  src/main.rs  +1 -1
new      notes.md     +1
2 files changed  +2 -1
```

In a pipe, `efr diff` writes the plain diff, for `git apply` or a pager. An ignored
file such as `.env` shows in the list, but efr does not show its contents.

`efr diff` shows only the turn's own files, as the changes row does. Its patch holds
no line of a file that another program changed, and it pairs a rename only between
the turn's own files. So when the turn deleted `a.txt` and another program added a
file with the same bytes, `efr diff` shows the delete of `a.txt` and not the other
file.

## efr undo

`efr undo` takes back the newest turn of this terminal's conversation that is not
undone. It shows what it will do, and then asks:

```text
$ efr undo
undo turn 0193...: change a.txt and add notes.md
restore     a.txt
trash       notes.md
skip        b.txt (changed after the turn; --force overwrites it)
not covered .env.large (the snapshot left it out)
ref         main 1a2b3c4 -> 5d6e7f8
your git index is unchanged; git status can show staged changes
undo? y = yes, n = no
undone: 1 file restored, 1 file moved to ~/.local/share/efr/undo-trash/u-0193.../, 1 ref moved
```

The rows of the preview:

| Row | Meaning |
|---|---|
| `restore` | efr writes the file back as it was before the turn. The current file goes to the undo trash first. |
| `trash` | The turn made the file. efr moves it to the undo trash. |
| `delete` | efr removes a link or an empty entry that the turn made, after a copy in the undo trash. |
| `command` | efr runs a command that undoes a change, such as `crontab` for your crontab. |
| `skip` | Undo leaves the file. The words in brackets say why. `changed after the turn; --force overwrites it`: the file changed after the turn. `changed outside the turn's calls`: no call of the turn changed the file, and undo leaves it also with `--force`. `changed by a job or another program; --force reverts it`: a call and another program both changed the file, or only a background job changed it. |
| `not covered` | The snapshot left the file out, such as a large ignored file. Undo never touches it. |
| `ref` | A branch, a tag or `HEAD` that the turn moved goes back. |

### What undo does and does not do

- Undo acts only on the files in the turn's record: the files that a call of the turn
  changed. A file that you saved between two calls stays, also with `--force`.
- A file that a call and another program both changed during the turn is skipped.
  `--force` reverts it to the state before the turn. This is true in both orders:
  you edit a file that a call wrote, or a call edits a file that you made. The changes
  row of the turn counts such a file, and the muted row below it names it with
  `efr undo --force reverts it` (see "At the end of the turn").
- The preview leaves out the ignored files that another program made, such as the
  output of a build, as the muted row does. A preview of a turn of an efr before
  0.0.17 still lists them.
- A call that you interrupted is in the record too: undo reverts its files with no
  `--force`.
- Every file that undo overwrites or removes goes to the undo trash first:
  `~/.local/share/efr/undo-trash/<undo-id>/`. So you can get them back.
- Undo moves back the branches, tags, `refs/stash` and `HEAD` that the turn moved.
  Your git index stays as it is.
- Undo is a stack. You cannot undo a turn while a newer turn of the conversation is
  not undone, unless you add `--force`.
- An undo that did not complete, such as at a stop of efrd, goes on at the next
  `efr undo`.

### Options

| Option | What it does |
|---|---|
| `--list` | List the turns, and which are undone or stopped. Change nothing. |
| `--turn <id>` | Undo this turn. |
| `--conversation <id>` | Undo a turn of another conversation. |
| `--dry-run` | Show the preview. Change nothing. |
| `--yes`, `-y` | Undo with no question. Without a terminal, `efr undo` needs it. |
| `--force` | Also overwrite a file that changed after the turn, revert a file that a call and another program both changed or that only a background job changed, and undo a turn below a newer one. It never acts on a file that no call of the turn changed. |
| `--redo` | Take back the newest undo. |

When only `--force` can act on the rows of the preview, `efr undo` changes nothing and
says so:

```text
efr undo changed nothing: 1 path acts only with --force; efr undo --force acts on it
```

### When undo refuses

Undo refuses while one of these runs in the conversation:

- a turn, a compaction or another undo;
- a command that still runs after its timeout;
- a background job. A job of another conversation that can write in the same project
  blocks undo too. Stop it first: `efr jobs stop j3`.

A prompt that you send during an undo waits for it.

When a job ends after its turn, the turn has no record after it, and the undo of that
turn needs `--force` for each file. When the job ended before its turn did, undo
needs `--force` only for a file that only the job changed.
[Background jobs](jobs.md#jobs-and-undo) has more.

## Limits

efr compares the project before and after each call. It has no data on who wrote a
file in between. These limits follow:

- **A file that another program writes while a call runs.** In a dir that git does not
  ignore, it counts as the call's. Undo reverts or removes it. For a background job the
  time is the whole job. The preview of `efr undo` lists the file, and the undo trash
  keeps its bytes, so you can get it back. A file that only a job changed needs
  `--force`.
- **Two changes of one file during one call.** A call changes a file and another
  program then edits it, both while the call runs: undo reverts the file to its state
  before the turn. The other order is the same: another program makes or edits a file
  and the call then changes it. The undo trash keeps the bytes. When more than 5000
  files changed between two calls of a turn, efr cannot mark each of them, and this
  limit holds for the whole turn.
- **A new ignored file of a shell command**, such as a fresh `.env`, is not the
  turn's. It is in no row, and undo leaves it. A file tool's write of an ignored file
  is the turn's.
- **A command that runs on** in the hidden shell after its call answered: what it
  writes after that is not the turn's. Undo leaves it.
- **A file outside the project**, such as `~/Pictures/shot.png` in a turn of a
  project, is not seen. It is not counted, it is not in the muted row, and undo never
  touches it. A file outside the project that a call wrote is covered only when efr
  copied it first (see "Files outside the project").
- **A turn from before efr 0.0.17 with more than 5000 changed files** keeps only 5000
  paths in its record. Undo acts on them and names the rest as `not covered`.

## Files outside the project

In `auto`, before the agent writes a file outside the project, such as `~/.zshrc`, efr
copies it into its store. In full mode, efr copies such a file when the command line
names it. In `manual` and `cautious`, efr makes no copy. After a copy, the turn ends
with a line such as:

```text
  1 file changed  +1  ~/.zshrc · efr undo reverts it
```

An interrupted or failed turn ends with `changed ~/.zshrc · efr undo reverts it`.

efr copies such files before the call that writes them, not before the turn. So a
turn can have more than one copy. `efr history -v` shows one line for each copy, such
as `home copy before a call: 1 file, 10 ms (06fefe4)`, next to the line of the
snapshot of the project, such as `snapshot before the turn of app: 120 files, 3 left
out, 45 ms (1a2b3c4)`.

When a call can write a whole directory outside the project, efr copies the directory
first, up to `snapshot.home_max_files` (2000) files and `snapshot.home_max_mib`
(256 MiB). A larger directory gets no copy, and the end of the turn says so.

## Undo in each mode

Undo works for a turn of every mode that has a snapshot. The hint `efr undo reverts
them` shows only after an `auto` or `full` turn in which a shell call changed a file.
When some files of the row need `--force`, the hint counts the others, such as `efr
undo reverts 2`, for every kind of call. After an interrupted or failed `auto` or
`full` turn, the row says `efr undo reverts this turn`, or `efr undo reverts 2` when
some files need `--force`. `efr history` shows no hint for a turn that `efr undo`
already took back.

In `manual` and `cautious`, a command runs in your own shell, and its writes outside
the project are not covered. The preview of such a turn says so.

In `auto`, a delete in the project, such as `git reset --hard` or `rm -r build`, runs
with no question when efr's snapshot holds every file that it can touch, because
`efr undo` brings them back. The turn then says:

```text
  4 files changed  +12 -3  turn.rs, steer.rs, Makefile (+1 more) · efr undo reverts them
```

`shred`, `git clean -x` and a file that the snapshot left out still go to the
reviewer. [Undo](../sandbox.md#undo) has the full rules.

A phone cannot undo. The agent has no undo tool, and only you can change the `undo.*`
and `snapshot.*` settings.

## Settings

| Setting | Default | What it sets |
|---|---|---|
| `undo.enabled` | `true` | `false` turns undo off. In `auto`, deletes then go to the reviewer. |
| `snapshot.enabled` | `true` | `false` takes no snapshot: no changed files, no `efr diff`, no undo. |
| `snapshot.max_file_mib` | `10` | Files above this size stay out of a snapshot. |
| `snapshot.ignored` | `"small"` | Which ignored files a snapshot takes: `none`, or `small` ones such as `.env`. |
| `snapshot.max_files` | `20000` | A project with more files gets no snapshot. |
| `snapshot.keep_turns` | `50` | The turns of each conversation whose snapshots stay. |
| `snapshot.max_age_days` | `30` | Days with no snapshot before efr deletes the store of a project. Also the days with no activity before efr removes the `$SCRATCH` of a conversation; the copies of your attachments stay. |
| `snapshot.mirror_max_mib` | `512` | The most MiB of git objects that efr copies, so undo can move refs back. `0`: no ref undo. |
| `diff.groups` | `{}` | Your own groups of changed files. |

[config.toml reference](../config.md#snapshot) lists every key.
