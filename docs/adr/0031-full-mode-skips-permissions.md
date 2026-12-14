# 0031: Full mode skips permissions

Status: accepted, 2026-12-13 (0.0.17). It amends ADR 0015 (decisions 2, 3, 4, 6 and 7)
and ADR 0029 (decision 10).

## Context

Up to 0.0.16, full mode ran each command as the user with no sandbox, but it kept a
list of floors and questions (ADR 0015, decision 2; ADR 0029, decision 10). It denied
secrets, efr's config and efr's own dirs. It asked before `sudo`, before a fixed list
of programs that give more rights or outlive the turn, before a write of a file that
runs code later, before a settings change, before a delete that undo cannot revert,
and before a read or write of a whole dir with a secret below it. Its delete guard
asked before a delete of `~`, `/`, a system dir, a project or a dir that holds efr's
files, and the question waited 2 minutes.

The user who turns full mode on wants the rule of `--dangerously-skip-permissions`:
the agent does the work with no question. The questions of full mode stopped long
work while nobody watched, and they gave no real guard: each floor of a shell line is
text, and a script that the line starts gets past it (ADR 0015, Consequences). One
mistake is too expensive to leave to a text rule with no guard at all: a delete of the
home dir or of `/`. A model writes it by accident in a few known forms.

## Decision

1. **Full mode skips permissions.** A call of a full turn runs as the user, with no
   sandbox, no question and no review. The engine judges it as an `auto` call on a
   machine with no sandbox (`AutoSupport::for_full`), with only the declared writes as
   the exits of a shell call. Then the settle pass (`efr-permissions/src/full.rs`)
   decides each reason by its cause, in one `match` with no wildcard arm. A cause that
   a later change adds does not compile until someone decides it for full mode.
2. **The blocks that stay.** Full mode refuses a call, with no question, only for:
   - the hard refusal (decision 3);
   - a `deny` rule of the user or of the conversation;
   - an `ask` rule of the user or of the conversation. Full mode asks no question, so
     the rule refuses the call (`Cause::AskRuleInFull`), and the model reads `full
     mode asks no question, so it did not run`;
   - the job rule (decision 5);
   - an input error: a relative path, or a need that efr cannot use.

   Everything else runs: each floor, each built-in rule and each question of the
   other modes. This amends ADR 0015 decision 2 and ADR 0029 decision 10.
3. **The hard refusal.** One detector, `exits::critical_deletes`, serves `auto` and
   full mode. Full mode refuses only a delete (`exits::hard_refusals`) whose target is
   `/`, the home dir or a dir above the home dir (`rm -rf /home`), and that removes the
   whole tree. A delete does not remove the whole tree for `chmod -R`, `chown -R`,
   `chgrp -R` and `setfacl -R`, for a pattern of a plain `rm` (`rm ~/*`), and for a
   `find` that a name test narrows. `-type f`, `-maxdepth` and the other tests do not
   narrow. The refusal holds in the foreground and in a background job, and no rule
   of the user lifts it. This amends ADR 0015 decision 3: the guard no longer asks,
   and it covers fewer trees in full mode.
4. **The reads of the guard.** Three reads give a target that the line does not show,
   from the dir where the command runs: a pattern of a tree form with no dir
   (`rm -rf *`), `$PWD`, `${PWD}` and `$(pwd)`, and the root of a `find` whose names
   go to `xargs`. That dir follows a `cd` of the line, also `builtin cd`, `command cd`
   and `chdir`, and the dir that `env -C`, `sudo -D` and `run0 -D` give to the command
   that they run. In full mode a fourth read, the empty reading, reads each word with
   an expansion that efr cannot read a second time, with each expansion as the empty
   string, and a `cd` to such a word as a `cd` to `~`. When that reading is a delete of
   the whole tree of `/`, `~` or a dir above `~`, it is the hard refusal. No value is
   read. In `auto` a contained call still runs such a target, because the sandbox
   holds it. A line with `needs.outside` is refused, now with the path as the reason.
5. **The job rule.** A background job refuses, in every mode outside `auto`, a program
   that runs commands as another user (`sudo`, `doas`, `su`, `pkexec`, `run0`) and a
   program whose process or change outlives the job (`docker run`, `podman run`,
   `busctl call`, a `systemctl` verb that changes or starts a unit, linger,
   `systemd-run`, `crontab`, `at`, `batch`). `efr jobs stop` and the stop when the gate
   goes off cannot end such a process. The same line runs in the foreground. A full
   job runs a write of a file that runs code later, as the foreground does.
6. **No floor on efr's own files.** A full call can read efr's stored keys in
   `secrets/`, delete the snapshot store and the undo trash, and edit `config.toml`
   by shell or by a file tool. With `config.toml` it can change the default mode, the
   allow list of hosts and the rules. The settings tool writes a change of a full call
   with no question, but it never changes `permissions.allow_full` and never sets
   `permissions.mode = "full"`.
7. **The config hold.** A change of `config.toml` that loosens permissions and that
   efrd saw while full work ran stays held until the user runs `efr config reload`.
   The end of the full work never loads it, also when the work ended before the file
   watcher's quiet time did. A change that turns full mode off or down still applies
   at once. The rest of ADR 0015 decision 6 does not change. The hold also covers
   `projects.toml`: a registry that adds a root to the projects that run (a
   new project, or a project that moved or got a wider root) loosens, also when `efr
   project add` made it. Its entry in the held keys is `projects.toml`, and one
   sentence names the file that changed. A removed project, a new name or a new icon
   applies at once. While the change is held, every part of efrd that reads the
   registry (the engine, routing, `efr project list`, the projects of the prompt
   corner, the scope of a turn, search) gets the projects that run, from one place.
   efrd keeps them in `held-projects.toml` in its state dir, so a restart keeps the
   hold.
8. **3 refusals in a row stop the turn.** A refusal of the delete guard counts toward
   the 3 refusals in a row that stop a turn, in `auto` and in full mode. The row of a
   refused delete says what the line deletes: `refused · deletes ~ (your home
   directory)`.
9. **What stays.** The gate `permissions.allow_full`; the reads of the gate before
   each call; the refusal of full mode as root, with snapshots or undo off, and with
   no zsh; the cap of a phone turn and of a job notice turn at `auto`; the snapshot
   before and after each call and `efr undo`; the home copy before a declared write
   outside the roots; the record (`exit_judged` with the judge `full`); the sudo
   forget before and after each call. sudo asks for the user's password at the
   terminal of the hidden shell. A phone cannot type it.
10. **Where a mode comes from.** A turn is full only when its own prompt names `full`,
    or when the config default is `full`. A conversation keeps its mode for its next
    local prompt, but a carried `full` runs as `auto`. `,resume` of a full conversation
    gives the terminal `full` through the `,mode full` path, with its gate check and its
    two lines. A pick-up of a conversation in a new terminal never gives `full`. This
    amends ADR 0015 decision 4: a terminal becomes full only through the `,mode full`
    path, which `,resume` of a full conversation also runs.
11. **The words.** Every text of full mode says the same (ADR 0015 decision 7, which
    this amends): full mode runs every command as the user with no question; it
    refuses a delete of `~` or `/`; it guards against that one mistake, not against a
    hostile model or a prompt injection; a script or a program that a line starts is
    not read; undo and the record cover what efr saw. The model reads: `do what the
    user asks. Commands run as the user, with no sandbox and no question. efr refuses
    only a delete of ~ or / (such as rm -rf ~ or rm -rf /*); delete narrower paths that
    you can name.`

### The settle pass

| Cause | In full mode |
|---|---|
| `GuardedDelete` (the hard refusal) | refused |
| `Rule`, `Part`, `Opaque` of a built-in rule, with any effect (the secrets row too) | runs |
| `Rule`, `Part`, `Opaque` of the user or the conversation, with `Allow` | runs |
| the same with `Deny` | refused |
| the same with `Ask` | refused, as `AskRuleInFull` |
| `Exit` of any kind | runs, and keeps its cause for the record and the home copy |
| `Contained`, `ExitDecides`, `NoRequirements`, `Full` | runs |
| `Privileged`, `Interactive`, `SettingsChange`, `Destructive`, `ReachesSecret`, `ReachesWriteSealed` | runs |
| `Sealed`, `WriteSealed`, `EfrOwn`, `NoRule` | runs |
| `NotAbsolute`, `NeedError` | refused |
| `NotAsJob` | refused |
| `RemoteOrigin`, `RemoteSettings` | stays as the engine gave it: a second guard if the cap of a remote turn ever breaks |
| `NestedShell`, `NotCacheFile`, `NeedsOutside`, `JobAsks` | stays as the engine gave it; a full call does not meet them |

### The forms of the hard refusal

The guard refuses, among others: `rm -rf ~`, `~/*`, `"$HOME"`, `rm -rf /`, `/*`,
`/home`, `rm -rf --no-preserve-root /`, the same behind `sudo`, `env`, `nice`,
`timeout` or `/bin/rm`, `sh -c 'rm -rf ~'`, `eval 'rm -rf /'`, `false && rm -rf ~`,
`find / -delete`, `find ~ -type f -delete`, `find ~ -exec sudo rm -rf {} +`,
`find / | xargs rm -rf`, `find ~ -type f | xargs rm`, `mv ~ /tmp/x`,
`rsync -a --delete empty/ ~/`, `rm -rf *` and `rm -rf $PWD` in `~` or `/`,
`rm -rf "${HOME:?}"`, `cd / && rm -rf *`, `builtin cd ~ && rm -rf *`,
`env -C ~ rm -rf .`, and by the empty reading `rm -rf "$X"/*`, `rm -rf ~/$X`,
`rm -rf ~/../$USER` and `cd $BUILD && rm -rf *`.

It cannot see: `rm -rf "$X"`, `$(echo ~)`, `~root`, a loop or a pipe that hands the
names over (`for f in ~/*; do rm -rf "$f"; done`, `ls ~ | xargs rm -rf`,
`echo 'rm -rf ~' | sh`), a script, `python3 -c`, `perl -e`, `busybox rm`, a program
that the model wrote, a second level of `sh -c`, and `xargs` with input that efr
cannot read.

It does not refuse on purpose: `rm ~/*`, `chmod -R 000 ~`, `rm -rf /usr` and the other
system dirs, `rm -rf ~/p`, a delete of a project root, of efr's own dirs or of a
secret.

`docs/permissions.md`, "The delete guard", lists every form and the false blocks.

## Consequences

- A command of full mode can do what the user can do: read a secret and efr's stored
  keys, use `sudo`, start a process that outlives the turn, write `~/.zshrc`, delete
  efr's snapshots and the undo trash, and write `config.toml`. After a delete of the
  snapshot store, `efr undo` has nothing. The docs say so in plain words.
- A script, `python3 -c`, a build step or a program that the model wrote is not read.
  It can delete `~` too. The hard refusal is no wall against a hostile model: it stops
  the forms that a model writes by accident.
- The empty reading gives false blocks in full mode: `rm -rf "$d"/*` in a loop,
  `cd "$BUILD" && rm -rf *` and `rm -rf ~/$NAME` are refused also when the variable has
  a value. So is `cd build && rm -rf *` in `~`, because a `cd` can fail, and a `find`
  on `~` or `/` with no name test. The model then writes the path, and 3 refusals in a
  row stop the turn.
- A change of `config.toml` or `projects.toml` by a full turn that loosens
  permissions never reaches a later turn of `auto` or `cautious` without the user's
  own `efr config reload`. A process that runs as the user can still run that command
  after the turn ends.
- `auto`, `cautious` and `manual` do not change, except that a refusal of the delete
  guard counts toward the 3 refusals in a row, its row names the tree, and an
  `outside` line of `auto` names the path of a target that efr found from the dir of
  the command.
- The built-in rows of programs that full mode asked about went. Only the rows of a
  background job outside `auto` stay (`efr-permissions/src/rows.rs`).
- Old turns hold the question line `full mode still asks for this: `. The clients
  still read it.
