# 0030: What efr proves before it folds a call

Status: accepted, 2026-12-08. It replaces the shipped look of the thought row, the
done row and the long command row (the TM boards, 0.0.12 to 0.0.15). It changes the
rule of `docs/protocol.md` that no text of the reasoning goes into the event log.
Amended in 0.0.17: decisions 2 and 3 change (see "Amendments", at the end).

## Context

Up to 0.0.15 the turn view gave each call one row, but for reads that followed each
other. A long turn of a developer took about 50 rows, and most of them were reads and
checks that changed nothing. The Lanes design (r016) puts the work of a turn 2 columns
in, dim, and folds the calls that changed nothing into one row, such as:

```text
✓ 3 checks  look for imv in the installer (exit 1) · find which image viewer it installs (+1)
```

A fold hides work. It must never hide a change. Four facts made this hard:

- An empty compare of two snapshots is no proof that a call changed nothing. The
  compare takes no file that git ignores. The capture leaves out a file over the size
  limit, a file that git cannot read, a name that is not UTF-8 and each nested
  repository. It never looks at the git dir of the project, and in the sandbox
  `git add`, `git commit`, `git stash` and a new branch work.
- A probe such as `rg` or `test` exits 1 when the answer is "no". The old view showed
  that as a red error. But the exit code of a line can come from another command: in
  `make build && test -f out/bin` it is the code of `make`. The codes 126, 127 and
  128 plus a signal are never a "no". An `rg` that wrote `No such file or directory`
  failed for real. The child shell replays the zsh options of the user, so
  `errexit`, `errreturn` or `pipefail` can give a line the code of an earlier command.
- A long command filled several rows. The model can name a call in a few words, but
  that name is text of the model, and a model that read a hostile file can write it.
- `,last` and `efr history -v` show a row for each thought of the model. The
  reasoning was in no event, so no client could show such a row later.

## Decision

1. **The fold proof.** One type in efr-cli, `format::fold::Proof`, decides for the
   view and for `efr history`. A call joins a fold only when each fact is present and
   true. A missing fact means no fold:
   1. stdout is a terminal, and `render.calls` is `folded`;
   2. the mode of the turn is known and is not `full`;
   3. the mode is `auto`, or the turn has a project;
   4. no call of the turn so far had the proof `off` or `too_large`.

   A read folds when it went well. A shell call folds also only when:

   5. it ran contained in the sandbox, with any grants;
   6. no `exit_requested`, no job and no question names it;
   7. it ended with an exit code: not left running, not refused, not skipped;
   8. its `proof` is `unchanged`, and it has no `changes`;
   9. its exit code is 0 and it is no error, or efrd marked it `quiet`;
   10. efr has nothing to say under it: no blocked host, no refusal on the bus, no
       stopped background process, no survivor, no change of a surface and no error of
       the setup.

2. **What `unchanged` means.** efrd sets `tool_call_completed.proof` (efr-snapshot
   `CallState`, efr-daemon `proof_of`). `unchanged` holds only when all of these are
   true:
   - The kernel sandbox let the call write only in roots that efr compared (the
     project and `$SCRATCH`), and in `/tmp` and the caches of the tools. A grant that
     reaches past the files (a socket, a whole bus, the desktop, a device, the
     keyring, a host or the whole network) gives `uncovered`: the call could change a
     state that no snapshot holds. The network view, a bus view, an unmasked file and
     an env var only read: efr's bus filter lets through only read methods.
   - The compare found no file that changed, is new or is gone, of the files that git
     does not ignore.
   - The compare left out no nested repository and no name that is not UTF-8. Each
     file that the capture left out because it was too large or not readable has the
     same `lstat` stamp (size, times, inode) after the call.
   - The git stamp of each root is the same. It is read with `lstat` and small reads,
     with no git process: `HEAD`, each entry below `refs/`, `packed-refs`,
     `logs/HEAD`, `logs/refs/stash`, `ORIG_HEAD`, `FETCH_HEAD`, `MERGE_HEAD`,
     `CHERRY_PICK_HEAD`, `REVERT_HEAD`, `BISECT_LOG`, `BISECT_START`, `shallow`,
     `config`, `config.worktree`, `info/exclude`, `info/sparse-checkout`, the dirs
     `worktrees`, `rebase-merge` and `rebase-apply`, and a digest of the entries of
     the index without their stat data. A repository in the reftable format keeps
     its refs in `reftable/`: the stamp also holds `reftable/tables.list` and each
     table. So `git status`, which writes the stat data again, changes nothing, and
     `git add` gives `git_changed`.
   - A root with a `.git` that efr does not trust proves nothing.

   Each other value says why there is no proof: `off`, `too_large`, `failed`,
   `runs_on`, `uncovered` and `git_changed`. A call that changed files keeps only
   `off` and `too_large`, because its changes say the rest.

3. **The named limits of the proof.** These are outside every snapshot, and a call
   that changes only them folds:
   - files that git ignores, such as `target/` and `node_modules/`;
   - an empty dir (git lists no dir), such as of `mkdir newdir`, and the mode bits of
     a file other than the exec bit, such as of `chmod 600 a.txt`;
   - `/tmp` and the caches of the tools.

   efrd learns that a root is too large at the first snapshot of the turn, which comes
   late. A read before that moment can fold, unless the store already knew the root
   as too large. A read changes nothing, so this is a matter of form only.

4. **A file outside the roots counts.** efrd counts the files of the home directory
   that it copied before a call into the `changes` of the call and of the turn
   (`FileChange.uncounted` when it has no copy to count against). Such a call has
   changes, so it never folds.

5. **The quiet probe.** efr-tools decides, and efrd sends the fact as `quiet` on
   `tool_call_completed`. The CLI never guesses it. A call with an exit code other
   than 0 is quiet only when all of these hold:
   - its last command is a probe (`efr_stdx::shell_words::is_probe`: `rg`, `grep`,
     `git grep`, `which`, `command -v`, `type`, `test`, `[`, `[[`, `diff`, `cmp`,
     `git diff --quiet`, `pgrep`, `pidof`, `systemctl is-*`);
   - each pipeline before it in its `&&` or `||` list is a probe or a plain `cd`;
   - the exit code is from 1 to 125;
   - no stage of the last command or of its list sends its stderr elsewhere;
   - the stderr was silent: the launcher of the sandbox counted 0 bytes on the
     stderr of the whole call, or, with no count, the call printed nothing. A stage
     that hides its stderr is not enough: zsh writes its own errors, such as `no
     matches found`, to the shell's stderr and exits 1 without running the probe;
   - no option of zsh changed the exit code: the list starts the line and each of its
     pipelines has one stage, or the launcher read the snapshot of the shell and found
     no `errexit`, `errreturn` or `pipefail`, and the line runs no command that can set
     an option.

   For the count, the launcher gives the call a pipe in place of the terminal on
   stderr, copies each byte to the terminal and counts it. It does so for each
   contained call that ends in a probe. A call in the hidden shell (`manual`,
   `cautious`, an approved exit) has no count. It is quiet only with an empty output,
   and only when no option can change its code. A quiet call stays an error for the
   model, with its exit code.

6. **The purpose.** The `shell` tool takes an optional `purpose`, a few words that
   name the call for the user. The schema asks for at most 80 characters, but efr does
   not enforce it. The wire carries the purpose uncut, as the model wrote it, and each
   client reads at most its first 200 characters, removes escape sequences and control
   characters, and removes each `$` at its start. No permission code, no review and no
   exit record reads the purpose: the requirements, the job and the record of a call
   are the same with and without it. The view shows `$ cmd` for a command of one line
   of 40 columns or less, else the purpose, else the programs of the command. The text
   after `$ ` is never changed, so a quoted path stays as the shell reads it.

7. **The end of a thought.** efrd records the new event `thought_ended` when a phase
   of reasoning that ran for 2 seconds or more ends. It holds the newest bold title of
   the phase, or, with no title, its first words, each at most 80 characters, and the
   seconds. The rest of the reasoning still never goes into the event log. The search
   index, the notices and the pushes do not read the event.

8. **The new look.** The turn shows no thought row: while the model thinks, the status
   row says `thinking`, so the live zone keeps its height (user decision of
   2026-12-09). `efr history -v` shows the thought rows. The done row shows the time and the
   context, and only `efr history -v` adds the tokens. A long command shows by its
   name, with a command row under it that is cut after a word. These replace the
   thought row in the scrollback, the tokens on every done row and the long command
   that the terminal wrapped.

## Consequences

- A fold never stands for a call that changed a file that git tracks, the git state,
  or a file of the home directory that efr copied. `cargo clean` and
  `rm -rf node_modules` fold. The docs name each limit
  (`docs/use/turn-view.md`).
- The proof folds less than a plain compare. A project with a nested repository or a
  submodule folds no shell call. A commit in another terminal while a call runs gives
  that call a row of its own. A later item can compare nested repositories if this
  gives too many rows.
- Each contained call costs the git stamp and an `lstat` of each left-out file. The
  digest of the index is read again only when the index changed on disk.
- In a contained call whose line can be a quiet probe, `[[ -t 2 ]]` is false, also
  when the probe hides its stderr. The text on the terminal is the same.
- A function or an alias of the user, or one that an earlier call defined, can turn
  on an option when the line calls it, and the name of a probe can be a function or an
  alias. efr does not read their bodies. The check of the snapshot reads only its
  `builtin setopt` line.
- The event log holds up to 80 characters of each long thought. An older client skips
  the event. `proof`, `quiet`, `uncounted` and `purpose` are additive members, so an
  older client reads the wire as before.
- A model can leave out the purpose or write a long one. The programs label and the
  cuts at 200 characters and 40 columns cover both.

## Alternatives

- **Fold on an empty compare.** Rejected: `git commit`, `git branch -D`,
  `git stash drop` and a clone into a nested repository would fold as checks.
- **Read the output for an error.** Rejected: efr decides from facts that it collects
  itself, as ADR 0029 does for the refusals. The count of the stderr bytes is such a
  fact; the text is not.
- **Start the child shell without the options of the user.** Rejected: it would
  change what a line does. The quiet rule refuses instead.
- **Keep the whole reasoning in the log.** Rejected: the log keeps what a client must
  show, and the title or the first words are enough for the thought row.

## Amendments

0.0.17 (efr's r017 plan, B2 and B3):

- **Decision 2.** efr takes no snapshot of `$SCRATCH` and compares only the turn's
  project and the named projects. A contained call may write `$SCRATCH`, `/tmp` and
  the caches of the tools, and still prove `unchanged`. A contained call with no
  snapshot root, such as a call of a turn outside every project, proves `unchanged`
  when the sandbox let it write only `$SCRATCH`, `/tmp` and the caches. An unconfined
  call with no root stays `uncovered`.
- **Decision 3.** `$SCRATCH` moves from "compared" to the named limits: a call that
  changes only `$SCRATCH` folds. The caches that efr leaves out of every snapshot are
  named limits too: `__pycache__/`, `.pytest_cache/` and `node_modules/.cache/`, at
  each depth, also when the project's git does not ignore them.
