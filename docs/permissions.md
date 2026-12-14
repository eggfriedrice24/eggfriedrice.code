# Permissions

Before a tool call runs, the daemon decides one of four effects: `allow` (the call
runs), `contain` (the call runs at once in the `auto` sandbox), `ask` (the turn waits
until you approve or deny the call) or `deny` (the model gets an error that names the
reason). `efr-permissions` holds the rules and the
engine. `efr-conversation/src/turn.rs` is the only place that applies them. This file
describes the permission modes, the rules of each, how the engine reads a command
line, how efr keeps its own config out of reach, and how you add your own rules in
`config.toml`.

## Permission modes

Every turn runs in one of four modes. The mode is the built-in policy of the turn,
and your `[[permissions.rules]]` come after it, so your rules win where they match in
every mode.

| Mode | What runs without a question |
|---|---|
| `manual` | Nothing, except what your rules allow. Every read, write, command and network access asks; secrets are denied. |
| `cautious` | The default: reading outside secrets, writing in `$SCRATCH` and in the turn's registered project, and the read-only commands of the table below. |
| `auto` | Every shell command, in a kernel sandbox: it writes only in the turn's project, the registered project of the shell's directory, `$SCRATCH`, a private `/tmp` and private tool caches, and it reaches only the hosts of your allow list through efr's proxy. It gets more only for a need that the model declares (an exit), which the reviewer judges. The file tools follow `cautious`. See "The auto sandbox". |
| `full` | Every command and file tool call, as you, with no sandbox, no question and no review, after you allow the mode with `permissions.allow_full = true`. efr has no floors in full mode: a command can read secrets and efr's stored keys and write efr's config. efr still reads each line, and refuses only a delete of the whole tree of `/`, `~` or a dir above `~`, what your own `deny` and `ask` rules match, and in a background job `sudo` and a program that outlives the job. A script or a program that a line starts is not read. See "Full mode". |

`permissions.mode` in `config.toml` sets the mode of a turn when the prompt names none
and the conversation has no mode of its own (see "Full mode" and docs/use/modes.md).
It can be `full` only next to `permissions.allow_full = true`; see "Full mode". A turn
keeps its mode until it ends. In `auto`, the kernel holds what a command does,
not the engine's reading of the line: build scripts, tests, git hooks and code that the
model wrote in the same turn run in the same sandbox, so they cannot write your
config, reach the network or use `sudo` either. When the sandbox cannot run on this
machine, or the turn's project is your home directory, `auto` runs as `cautious` and
says why; see "The auto sandbox".

A registered project is a directory that you list in `projects.toml` in efr's config
directory. A turn whose hidden shell is in a project's root or below it runs in that
project: `cautious` writes freely below the root, and in `auto` the sandbox can write
the project, so its build, test and git commands run there. `efr project add` registers the git work tree
that holds the current directory (or the directory itself), `efr project add PATH`
registers PATH, `efr project list` shows the projects and `efr project remove PATH`
takes one out. `efr project rename NAME [PATH]` gives a project a new name. Without
PATH, it finds the project as `efr project add` does. The project keeps its id, and the
prompt corner shows the new name at once. `efr project icon ICON [PATH]` gives a
project an icon, which the prompt corner shows in place of its name, and
`efr project icon --clear [PATH]` takes it away. The icon is one emoji or symbol;
efr refuses joined emoji, flags, skin tones and variation selectors. An icon changes
no permission. The daemon makes the change: it keeps the
comments of the file and a link to it, and the next tool call uses the new set of
projects. A change of `projects.toml` by hand shows in the prompt corner after the
next reload: efrd reloads soon after the file changes, and `efr config reload`
reloads at once. The home directory
and `/` are a project only when you name them. No tool may write `projects.toml`; see
"Config protection".

A turn from the phone runs with at most `auto`: `full` there counts as `auto`. It runs
in `auto` only when the phone asks for `auto`, and the app asks for `auto` only while
its Face ID unlock is on (Settings of the app; Face ID or the iPhone passcode when the
app opens). A phone prompt that names no mode runs as
`cautious`, also when your default is `auto`. In `cautious` the engine asks for
everything outside `$SCRATCH` for a phone turn. In `auto` a phone turn follows the
rules of an `auto` turn of your shell; only a call that declares nothing still asks.

## How the engine decides

A tool call declares what it needs: the paths it reads or writes, the command line it
runs, network access, and input at the terminal. The engine gives each requirement an
effect. The strictest effect decides the call, in the order
`allow < contain < ask < deny`.

1. The machine policy sets the effect of each requirement. It is the built-in policy
   of the turn's mode, then your `[[permissions.rules]]`. The last rule that matches
   wins, so your rules win where they match. A requirement that no rule matches is
   denied. For a secret, only a rule that names secrets decides; see "Your rules".
2. The rules of one conversation come after the machine policy. They can make any
   decision stricter. They can never loosen a decision about a secret or a system
   path.
3. Outside `auto`, a turn from the phone asks for everything outside `$SCRATCH`, also
   when a rule allows it.

Some floors hold in `manual`, `cautious` and `auto`, whatever the rules say. Full mode
has no floors. Each item of this list says what holds in full mode; see "Full mode":

- a call that can wait for input at the terminal, such as `sudo`, asks, except in
  full mode, where it runs with no question. A line that may
  ask for a password through ssh (`rsync` to another host, `scp`, `sftp`, `sshfs`,
  `git` over ssh and the others of "A command left running", below) asks nothing for
  that alone. Once either runs outside the sandbox, it may run past the model's
  timeout while a terminal that can type your answer follows the turn, up to
  `interactive_timeout_minutes` under `[shell]` (60 by default), whoever approved it:
  you, your rule, the reviewer or full mode. Any command that waits for input when its
  timeout passes goes on the same way. A call in the sandbox never gets this limit;
- a program that runs commands as another user (`sudo`, `doas`, `su`, `pkexec`,
  `run0`) asks, and only your own machine answers the question, never a phone; in
  `auto` it needs `needs.outside`, the reviewer decides it in place of a question,
  and a contained line with such a program is refused at once; in full mode it runs
  with no question, and `sudo` asks for your password itself;
- a turn from the phone never runs in full mode, and in `cautious` it asks outside
  `$SCRATCH`;
- in `auto` and full mode, the delete guard refuses a delete of a tree that only you
  may give up, with no review and no question. In full mode it refuses only a delete
  of the whole tree of `/`, `~` or a dir above `~`; see "The delete guard";
- full mode never runs while efrd runs as root, while `snapshot.enabled` or
  `undo.enabled` is `false`, or when the hidden shell is no zsh;
- outside full mode, secrets are denied unless a rule of yours names them, and the
  daemon's own `secrets/` is denied even then;
- the rules of a conversation only make a decision stricter;
- your own `deny` rules deny in every mode, and in full mode your `ask` rules refuse
  too, because full mode asks no question;
- outside full mode, no tool writes efr's config; see "Config protection";
- a change of efr's settings through the settings tool asks outside full mode, and a
  turn from the phone cannot make one. In full mode it runs with no question, but it
  never turns on full mode, and the config hold keeps a change that loosens
  permissions; see "The settings tool";
- a background job asks before it starts in `manual` and `cautious`, and its question
  is local only; in `auto` and full mode it starts with no question; in `auto`,
  `outside`, a login or an unmask, the whole bus, the desktop and container engine or
  service manager sockets never run as a job; in every other mode, a privileged
  program and a program that outlives the job never run as a job, and in `manual` and
  `cautious` a write of a file that runs code later does not either; see "Background
  jobs";
- a delete or a move of a file through `apply_patch` asks in `manual` and `cautious`;
  in `auto` it runs when efr's snapshot holds each file, so `efr undo` brings it back,
  and in full mode it always runs; see "Edits with apply_patch".

## Path classes

Every path has one class. The target path decides the class, never the directory the
shell is in.

| Class | Examples | Read | Write |
|---|---|---|---|
| Scratch | the conversation's `$SCRATCH` | free | free |
| User config | `~/.config`, `~/.zshrc`, other dot entries in `~`, a repository's `.git` in `~` or `$SCRATCH` | free | approval |
| User data | `~/Documents`, `~/p`, `~/.local/share`, `~/.cache` | free | approval, free below the root of the turn's registered project |
| System | everything outside `~` | free | approval |
| Secrets | `~/.ssh`, `~/.gnupg`, password stores, credential files such as `~/.aws/credentials`, `/etc/shadow`, a process's `environ`, `root`, `cwd`, `fd`, `map_files` and `mem` under `/proc`, the daemon's `secrets/`, and `permissions.secret_paths` | denied | denied |

The columns show the `cautious` mode; `manual` asks where this table says free.
`crates/efr-permissions/src/path_class.rs` lists every secret location. No rule opens
the daemon's own `secrets/`, where efr keeps your login, not even one of yours. Full
mode has no floors: there a call reads and writes each class, `secrets/` too. In
`auto` a shell call can get a tool's login, such as `~/.ssh` or a token file, as a
grant for that one call after a review (docs/sandbox.md, "Logins"); a file tool never
reads one. A
repository's `.git` is user config, also inside the turn's project or `$SCRATCH`:
`git status`, `git diff` and `git log` run without approval, and they run the programs
that the repository's config names (`core.fsmonitor`, filter drivers,
`diff.external`), so a write to `.git/config` or `.git/hooks` asks.

A write to the root of the project itself, or to a directory above it, asks: it could
replace or remove the whole project. A write of a directory asks when a secret, or
efr's config, lies below it, even when a rule allows the write.

## The built-in rules

The `cautious` mode, the default, decides by these rules:

| # | Action | Resource | Effect |
|---|---|---|---|
| 0 | any | any | ask |
| 1 | read | any | allow |
| 2 | write | class user data | ask |
| 3 | write | project | allow |
| 4 | write | class user config | ask |
| 5 | write | class system | ask |
| 6 | write | class scratch | allow |
| 7 | any | class secrets | deny |
| 8 and on | execute | a read-only command below | allow |

The `manual` mode keeps only rule 0 and rule 7, as its rules 0 and 1. The `auto` mode
has its own table; see "The auto sandbox".

Rule 0 makes every command line and all network access ask. The rules from 8 on allow
read-only commands. A command matches a row when it starts with the program and the
words in `args`, holds none of the words in `forbid`, has at least `min` and at most
`max` operands and at most `options` options after `args`, and passes the `check`:

| # | Program | Args | Forbid | Min | Max | Options | Check |
|---|---|---|---|---|---|---|---|
| 8 | `ls` |  |  |  |  |  |  |
| 9 | `pwd` |  |  |  |  |  |  |
| 10 | `cat` |  |  |  |  |  |  |
| 11 | `head` |  |  |  |  |  |  |
| 12 | `tail` |  | `-f` `-F` `--follow` |  |  |  |  |
| 13 | `wc` |  |  |  |  |  |  |
| 14 | `file` |  | `-C` `--compile` |  |  |  |  |
| 15 | `stat` |  |  |  |  |  |  |
| 16 | `du` |  |  |  |  |  |  |
| 17 | `df` |  |  |  |  |  |  |
| 18 | `lsblk` |  |  |  |  |  |  |
| 19 | `blkid` |  | `-g` `--garbage-collect` `-c` `--cache-file` |  |  |  |  |
| 20 | `findmnt` |  | `-p` `--poll` |  |  |  |  |
| 21 | `free` |  | `-s` `--seconds` |  |  |  |  |
| 22 | `uptime` |  |  |  |  |  |  |
| 23 | `uname` |  |  |  |  |  |  |
| 24 | `whoami` |  |  |  |  |  |  |
| 25 | `id` |  |  |  |  |  |  |
| 26 | `groups` |  |  |  |  |  |  |
| 27 | `hostname` |  | `-F` `--file` `-b` `--boot` |  | 0 |  |  |
| 28 | `date` |  | `-s` `--set` |  |  |  |  |
| 29 | `which` |  |  |  |  |  |  |
| 30 | `type` |  |  |  |  |  |  |
| 31 | `command` | `-v\|-V` |  |  |  |  |  |
| 32 | `echo` |  |  |  |  |  |  |
| 33 | `printf` |  | `-v` |  |  |  |  |
| 34 | `realpath` |  |  |  |  |  |  |
| 35 | `readlink` |  |  |  |  |  |  |
| 36 | `basename` |  |  |  |  |  |  |
| 37 | `dirname` |  |  |  |  |  |  |
| 38 | `tree` |  | `-o` `-R` |  |  |  |  |
| 39 | `rg` |  | `--pre` `--hostname-bin` |  |  |  |  |
| 40 | `grep` |  |  |  |  |  |  |
| 41 | `egrep` |  |  |  |  |  |  |
| 42 | `fgrep` |  |  |  |  |  |  |
| 43 | `diff` |  |  |  |  |  |  |
| 44 | `cmp` |  |  |  |  |  |  |
| 45 | `sort` |  | `-o` `--output` `--compress-program` `--files0-from` |  |  |  |  |
| 46 | `uniq` |  |  |  | 1 |  |  |
| 47 | `cut` |  |  |  |  |  |  |
| 48 | `tr` |  |  |  |  |  |  |
| 49 | `column` |  |  |  |  |  |  |
| 50 | `jq` |  | `-i` `--in-place` `-f` `--from-file` `-L` `--library-path` `env` `ENV` `include` `import` |  |  |  |  |
| 51 | `ps` |  | `e` `-e` `--format` |  |  |  |  |
| 52 | `ps` | `-e\|-ef\|-eF\|-ely\|-eLf\|-ejH` |  |  | 0 | 0 |  |
| 53 | `pgrep` |  |  |  |  |  |  |
| 54 | `ss` |  | `-K` `--kill` `-D` `--diag` |  |  |  |  |
| 55 | `ip` | `addr\|address\|a` |  |  | 0 |  |  |
| 56 | `ip` | `addr\|address\|a` `show\|list` |  |  |  |  |  |
| 57 | `ip` | `route\|r` |  |  | 0 |  |  |
| 58 | `ip` | `route\|r` `show\|list` |  |  |  |  |  |
| 59 | `ip` | `link\|l` |  |  | 0 |  |  |
| 60 | `ip` | `link\|l` `show\|list` |  |  |  |  |  |
| 61 | `journalctl` |  | `--vacuum*` `--rotate` `--flush` `--sync` `--relinquish-var` `--smart-relinquish-var` `--setup-keys` `--update-catalog` `--cursor-file` `-f` `--follow` |  |  |  |  |
| 62 | `systemctl` | `status\|list-units\|list-unit-files\|is-active\|is-enabled\|is-failed\|cat` | `-H` `--host` |  |  |  |  |
| 63 | `systemctl` | `--user` `status\|list-units\|list-unit-files\|is-active\|is-enabled\|is-failed\|cat` | `-H` `--host` |  |  |  |  |
| 64 | `systemctl` | `show` | `-H` `--host` `-p` `-P` `--property` | 1 |  |  |  |
| 65 | `systemctl` | `--user` `show` | `-H` `--host` `-p` `-P` `--property` | 1 |  |  |  |
| 66 | `git` | `status\|diff\|log\|show\|rev-parse\|ls-files\|blame` | `--output` |  |  |  |  |
| 67 | `git` | `--no-pager` `status\|diff\|log\|show\|rev-parse\|ls-files\|blame` | `--output` |  |  |  |  |
| 68 | `git` | `branch` | `-d` `-D` `--delete` `-m` `-M` `--move` `-c` `-C` `--copy` `-f` `--force` `-u` `--set-upstream-to` `--unset-upstream` `--edit-description` `-t` `--track` `--no-track` `--create-reflog` |  | 0 |  |  |
| 69 | `git` | `--no-pager` `branch` | `-d` `-D` `--delete` `-m` `-M` `--move` `-c` `-C` `--copy` `-f` `--force` `-u` `--set-upstream-to` `--unset-upstream` `--edit-description` `-t` `--track` `--no-track` `--create-reflog` |  | 0 |  |  |
| 70 | `git` | `remote` |  |  | 0 |  |  |
| 71 | `git` | `--no-pager` `remote` |  |  | 0 |  |  |
| 72 | `pacman` | `-Q*\|--query` |  |  |  |  |  |
| 73 | `pacman` | `-Ss\|-Ssq\|-Sqs\|-Si\|-Sii` | `-y` `-u` `-w` `-c` `--refresh` `--sysupgrade` `--downloadonly` `--clean` |  |  |  |  |
| 74 | `lspci` |  |  |  |  |  |  |
| 75 | `lsusb` |  |  |  |  |  |  |
| 76 | `sensors` |  | `-s` `--set` |  |  |  |  |
| 77 | `nproc` |  |  |  |  |  |  |
| 78 | `find` |  | `-exec` `-execdir` `-ok` `-okdir` `-delete` `-fprint*` `-fls` |  |  |  |  |
| 79 | `cd` |  |  |  |  |  |  |
| 80 | `pushd` |  |  |  |  |  |  |
| 81 | `popd` |  |  |  |  |  |  |
| 82 | `sed` |  |  |  |  |  | `sed_print_only` |

The `forbid` words and `max` stop what would change the machine or never end: an
option that writes a file (`sort -o`, `tree -o`, `git diff --output`), runs another
program (`rg --pre`, `find -exec`, `sort --compress-program`), deletes
(`find -delete`, `journalctl --vacuum-size`), changes a setting (`date -s`,
`hostname NAME`), reads the files that another file names (`sort --files0-from`), or
waits forever and keeps the hidden shell busy (`tail -f`, `journalctl -f`). `env` and
`printenv` are not in the table, because they print every variable, tokens included.
For the same reason no argument of `ps` but a long option may hold an `e`: in BSD
syntax `e` shows each process's environment, and `ps` reads the whole line as BSD
syntax when one word is not valid UNIX syntax, so `ps -ex` and `ps -e -x` show it too.
The `environ` output field shows it as well, so `--format` may not appear either.
The UNIX forms `ps -e`, `ps -ef`, `ps -eF`, `ps -ely`, `ps -eLf` and `ps -ejH` run
alone, with nothing after them. A `jq` program may not use `env` or `$ENV`, nor come
from a file (`-f`) or a module (`include`, `import`, `-L`) that the line does not
show, and `systemctl show` must name a unit (without one it shows the service
manager's environment).

`cd`, `pushd` and `popd` change only the hidden shell's directory. The shell tool
declares the target of `cd` and `pushd` as a read, so `cd ~/.ssh` is denied like
`ls ~/.ssh`, and the engine follows the change for the rest of the line (see "Your
rules" for what that means for `under`).

`sed` runs only in its print-only form, which the check `sed_print_only` proves:

- `-n`, `--quiet` or `--silent` is given;
- the only other options are `-e` and `--expression` with a script, `-E`, `-r`,
  `--regexp-extended`, `-u`, `--unbuffered`, `--posix` and `--sandbox`, written in
  full: no `-i` or `--in-place`, no `-f` or `--file`, no `-s`, `-z`, `-l` or
  `--debug`;
- each script holds only addresses (line numbers, `$`, `first~step`, `/regex/` with
  the flags `I` and `M`, ranges of them, `addr,+N` and `addr,~N`), `!`, and the
  commands `p`, `l`, `=`, `q` and `Q`, separated by `;` or newlines.

So `sed -n '1,20p' f` runs, and `sed -n 'w out' f`, `sed -n '1e date' f`,
`sed -n 's/a/b/p' f` and `sed -i ...` ask: `w` and `W` write a file, `r` and `R`
read one, `e` runs a program, and the `s` command has flags that do both. A regex
with a bracket expression asks too, because GNU and BSD sed end such a regex at
different places. What the check cannot prove matches no row.

`crates/efr-permissions/src/policy/defaults.rs` holds the table as data. A test keeps
this file, the table in the crate and the data equal.

## The auto sandbox

In `auto`, efr runs each shell command of the model in a kernel sandbox: bubblewrap,
Landlock and seccomp. The sandbox holds the command and every program that it starts.
[`docs/sandbox.md`](sandbox.md) tells what the sandbox allows, the exits, the
fallback and the limits. This section tells how the engine decides in `auto`.

The rule of `auto`: every shell call runs in the sandbox, and the sandbox alone
decides what the call can do. efr gives a call more only for a need that the model
declared for that call in the shell tool's `needs`. The reviewer judges each declared
need against your messages. The call runs only when every need passes, and then it
runs in the sandbox with exactly those grants. Only `needs.outside` leaves the
sandbox. efr never reads the line, a script or the output to find a need. When the
sandbox refuses something, efr reports what its own parts counted, and the model
declares. [ADR 0029](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0029-declared-needs-only.md)
records the decision.

- A command line gets the effect `contain`, between `allow` and `ask`: it runs at
  once, in the sandbox, with no question. Text analysis never lifts the sandbox.
- No rule lifts the sandbox. A rule of yours that allows a command still contains it,
  and a rule cannot have the effect `contain`. A rule of yours that asks or denies
  keeps its effect, and the reason names your rule. Such a rule also reads each path
  of a declared need: the path of `needs.write`, `needs.unmask` and `needs.sockets`,
  and the directory that efr binds for a declared file. A rule `deny` for writes under
  `~/Documents/tax` refuses a call that declares `needs.write` of a file there, also
  when the line itself names no path.
- Each declared need is an exit with the effect `ask`, and the reason names its kind,
  such as `exit: write`. The reviewer (below) decides each exit, and efr asks you
  nothing about it. After an allow, the call runs in the sandbox with exactly that
  path, host, socket, device, bus or the network opened for this one call. Only
  `needs.outside` runs the line outside the sandbox.
- A need that efr cannot use, or cannot serve in the sandbox, is an error with a text
  that tells the model what to change, such as a write of a file that runs code later
  or of a path outside your home directory. docs/sandbox.md, "Exits", lists the texts.
- A read of the line can refuse a call or make its route stricter. It never gives a
  grant. The reads that stay: your `ask` and `deny` rules, efr's built-in deny of its
  own secret and config, the one-command rule, the delete guard, the refusal of
  `sudo` with no need, and two labels (`privilege` and a publish, below).
- The floors hold, as in `manual` and `cautious`: a secret is denied unless a rule of
  yours names it; efr's config, efr's own programs (`efrd`, `efr`, `efr-sbx` and its
  copy) and efr's own dirs (`$XDG_RUNTIME_DIR/efr`, `~/.local/state/efr`, and
  `~/.local/share/efr` except `$SCRATCH` and efr's trash) are denied; a change of the
  settings asks you.
- A privileged program (`sudo`, `doas`, `su`, `pkexec`, `run0`) needs
  `needs.outside`. When efr finds one as a command of a contained line, it refuses the
  call at once: `sudo does not work in the auto sandbox. Call again with
  needs.outside, with this command alone in the line.` A contained call never asks
  for this cause. With `needs.outside`, the exit of that one command has the kind
  `privilege`.
- `nested_shell` is denied in `auto`.
- `read_file`, `write_file`, `edit` and `apply_patch` run in efrd, outside the
  sandbox. They follow the rules of `cautious`, plus these: a read of a sandbox mask,
  such as a project `.env`, is a `masked_read` exit; a write outside the turn's project
  and `$SCRATCH` that a built-in rule asks about is an exit of its kind (`write`,
  `synced_write`, `above_root` or `persistence`); and a write to a floor path, such as
  `~/.zshrc` or `.git/hooks`, is a `persistence` exit, and the reviewer reads the new
  text. A rule of yours keeps its effect and makes no exit. The file tools are the way
  for a file that runs code later: a shell call cannot write one.

The `auto` mode has its own table. It is not the `cautious` table: the private `/tmp`
and the cache overlays are write roots of the sandbox, so a write there must not ask.

| # | Action | Resource | Effect |
|---|---|---|---|
| 0 | any | any | ask |
| 1 | read | any | allow |
| 2 | write | project (the turn's project) | allow |
| 3 | write | class scratch | allow |
| 4 | write | a root of the sandbox: a named project, `/tmp`, `/var/tmp`, `/dev/shm`, a cache overlay, `sandbox.write_roots`; shell calls only | allow |
| 5 | any | class secrets | deny |
| 6 | execute | any | contain |

For a shell call, a path or a network need that rule 0 makes `ask` becomes `contain`:
the sandbox holds it, and only a need that the model declares is an exit. For
`read_file`, `write_file` and `edit`, rule 4 does not match, because efrd would write
the host's real `/tmp` and caches. So rule 0 makes such a write an exit, which the
reviewer decides or you decide, as for the same write of a shell call.

**Exits.** A need that the model declares is an exit. The engine reads the needs and
the facts that the daemon collects for them, and gives each exit its own reason and a
class: the reviewer, the reviewer when a message of yours names the target, or only
you. `secret` and `config` are denied.

The class says who answered while you answered the exits yourself, and it still does
with `classifier.enabled = false`. While the reviewer is on, which is the default, efr
asks you nothing about an exit, and the class says how strict efr is:

- "the reviewer": the reviewer's allow runs the action.
- "only you", and "the reviewer when a message names it" with no such message: the
  reviewer still decides, but its allow stands only with your clear request (the
  request rule, below).
- Two exits of the highest risk run only by name: a package publish and the whole
  session bus. efr refuses them with no review unless a message of yours names them.
  The publish guard holds for a call with a login grant whose one command is `npm`,
  `pnpm` or `yarn` `publish`, `cargo` `publish`, `yank` or `owner`, `twine upload` or
  `gem push`.
- No exit asks you. The delete guard ("The delete guard", below) reads each shell
  line of `auto`. A delete of `~`, `/`, a directory above `~`, a system directory,
  and a directory that holds efr's files, a secret, a file that runs code later or
  more than one project is refused with no review, also in a contained call and in an
  `outside` line, and the model gives you the command to run yourself
  (`Turn::refused_in_auto`). Such a refusal counts toward the 3 refusals in a row that
  stop the turn. A delete of one project root runs in a contained call, and goes to
  the reviewer with a note in an `outside` line. A target that efr cannot read, or
  that efr finds only from the dir where the command runs (`rm -rf *`, `$PWD`, the
  root of a `find` whose names go to `xargs`), runs in a contained call and is refused
  in an `outside` line. A change of efr's
  settings by the model is refused the same way, and a git setting that the surface
  guard moved to quarantine stays there with a note. A rule of yours with the effect
  `ask` still asks.
- `auto` does not review a delete inside the write roots. The snapshot before each
  call and `efr undo` bring the files back. With `undo.enabled = false` nothing does,
  and efr warns.
- For an `auto` call that runs outside the sandbox, efr makes sudo forget its cached
  password before and after the call, as for a full call, whatever `shell.sudo_cache`
  says.
- An `outside` line whose command runs project code, such as `sudo ./setup.sh`,
  `sudo make install` or `bash < ./install.sh`, has the class "only you" by its kind,
  so the request rule holds, and the reviewer's prompt says that such a line runs code
  that nobody read. Project code next to it never runs outside: the one-command rule
  refuses the line, and the model runs each part in its own call. The rule reads the
  exit status words (`$?`, `${pipestatus[1]}`) as numbers.
- An HTTP upload with no login (`curl -d`, `curl -X POST`, `wget --post-data`) to a
  host of the allow list needs no need: it runs under the upload budget of the proxy.
  It can send only what the sandbox can read.

Each declared need gives an exit of a kind. In the table, "only you" names the class:

| Need | Kind and class |
|---|---|
| `write` | `write`: a bind of the declared path in the sandbox; the reviewer, or only you when no message names the target and it is no cache, build output or trash. `synced_write` in a synced folder: only you. A floor file, a mask, a path at or above a write root or outside your home directory is an error, never an exit |
| `hosts` | `host`: one host and port through the proxy; the reviewer, or only you for a host that no message names. A host name on port 22, or an `ssh://` word, is one ssh tunnel to that host and port through the proxy: only you. Another port other than 443 and 80, an IP address, `localhost`, and every host with `network.mode = "none"` open the whole network: only you. A host of the allow list (but not on an ssh port), of the deny list, or the forwarded port of a job of the conversation makes no exit |
| `network` | `host` with the grant `open_network`: the whole network, no proxy; only you |
| `view` | no exit: `Subject::View`, no review ("Views", below) |
| `sockets` | `socket`: the reviewer; only you for a login socket, an ssh control socket or a socket under a mask. The socket of a container engine or a service manager is `privilege`: only you, never a job |
| `bus` | `bus`: the system bus, the reviewer; the session bus only by name |
| `desktop` | `desktop_ipc`: one grant for each name; only you |
| `device` | `device`: the reviewer |
| `unmask`, `env`, `keyring` | `masked_read`: only you (docs/sandbox.md, "Logins") |
| `outside` | `outside`, or `privilege` when its one command is a privileged program: only you; one command; never a job |

A path of efr's own secret or config that the line or a need names is denied
(`secret`, `config`), as before. A script meets the floor instead: such a path reads
as empty or is read-only. The file tools keep their exits of the kinds `write`,
`synced_write`, `above_root` and `persistence`.

Stored records of earlier releases keep the kinds that efr read from the line then
(`ExitSource::Predicted`), such as `host_view`, `destructive` and `upload`. They read
and show as before. Full mode still records the kinds of its declared writes ("Full
mode", below).

**ssh control sockets.** An ssh control socket is a logged-in session. A process that
connects to it runs commands on the remote host with no key and no password. The host
on the line does not choose the session: `ssh -S sock other-host cmd` runs `cmd` on the
host of the master that made `sock`. So the reviewer cannot check such a line against
your messages, and only you approve a socket grant of a control socket
(`needs.sockets`):

- a socket that an ssh process
  listens on (efrd reads `/proc`; it never connects to the socket), or a socket at a
  `ControlPath` of your ssh config (`~/.ssh/config`, `/etc/ssh/ssh_config` and their
  `Include` files, read when efrd starts; each `%` token and `${NAME}` matches any
  text). Such a socket counts as a credential agent's socket, so an always-allow rule
  cannot name it either. When efrd cannot read `/proc`, each named socket counts as a
  control socket.

The shell tool still tells the model not to start an ssh ControlMaster or use a
control socket: efr shows each password prompt to you.

**Views.** A view is a read-only view of the host that a contained call gets with no
exit, no review and no question, when the model names it in `needs.view`. The engine
gives it as a reason of its own (`Subject::View`), never as an exit. efr reads no line
for a view. There are three:

- `network`: the host's network view (`Grant::NetView`). The call runs in the sandbox
  in your network namespace, where seccomp allows only Unix and netlink sockets
  (docs/sandbox.md, "The host's network view"). It cannot go with a need that sends;
  such a declaration is an error. With `network.netview = false`, or when the probe's
  self-test of the view failed, `needs.view network` is an error that names
  `needs.network`.
- `mounts`: the snapshot of your mounts for efr's `df` and `findmnt` on the line
  (docs/sandbox.md, "The host's mounts").
- `system_bus`, `session_bus`: the filtered bus (`Grant::BusFilter { bus }`), which
  lets through only read methods (docs/sandbox.md, "The bus filter"). With the filter
  off, the view is an error that names `needs.bus`.

A view is the namespace or the bus of the call, so a script of the line gets it too.
A background job keeps its views for its whole life; the whole bus stays refused for
jobs.

The model names its needs in `shell`: paths to write, hosts, the whole network, views,
sockets, a bus, the desktop, a device, masked paths, variables, the keyring, or
`outside`. It names them on the first call when it knows them, and after a failure or
a note of efr it calls again with the narrowest need that fits. Each entry other than
a view is an exit, which the reviewer decides or which asks you. Other modes ignore
`needs`. With the proxy, efr reads each host of `needs.hosts` as `host:port`:
`http://host` means port 80 (plain `GET` and `HEAD`), else the port of the word, else
443. A host on the allow list for that port drops out with a note, because the proxy
already allows it; a host on the deny list drops out with the note `the user's config
denies <host>`; a name that is not ASCII drops out with the note "write the host in
its ASCII (xn--) form". A host name on port 22, or an `ssh://` word on a port other
than 443 and 80, gives a grant of that one host and port with the strict route: the
proxy carries one ssh tunnel there, and the `ProxyCommand` that efrd puts in the call's
ssh config sends ssh to it. This is the same for a host that the allow list has on
that port, because the list carries no ssh; with `private = true` there, the host
gets the whole network for the call. An `ssh://` word on port 443 or 80 is an error.
`localhost`, a loopback, private or link-local address, and another port other than
443 and 80 give the whole network for the call, as `needs.network` does, with the
strict route. Every other host gives a grant of that one host and port.

**The reviewer.** In `auto`, the user's request is the permission. A reviewer model
decides each exit alone, so efr asks you nothing about an exit. It reads your messages
and the facts that efr collects (the line, each need with its id, its name and the
grants that it opens, whether the call stays in the sandbox, the targets, the hosts,
and the program of an `outside` or login line), and never the output of a command, a
file of the project or the model's reason. It judges each need alone and allows the
call only when it allows every need. A need that is wider than the request needs is a
refusal. It names the ids of the needs that it refuses, and the model reads which need
it refused, so it can ask again with a narrower need. An `allow` that names a refused
id counts as a refusal. The model tells you what is blocked; your next message can ask
for the action. efr then applies two rules of its own to an allow:

- The allow rule: a `critical` risk never allows.
- The request rule: with one of these marks, the allow stands only when the reviewer
  also rates your authorization as `medium` or `high`, that is, a message of yours
  asks for the action itself, or for a goal that needs it as a normal and direct step.
  The marks are a `high` risk; an exit of the class "only you"; a write to a target
  that no message of yours names, unless the target is in a tool cache, in build
  output below a registered project or in efr's trash, which a tool or efr can make
  again; and a host of `needs.hosts` that is not on the allow list and that no message
  names, except when every host of the need is a registry of one ecosystem and a
  message of yours asks to build, install, update or fetch (with the proxy on, those
  registries are on the list, so this matters only with `network.mode = "none"`). With
  a mark and no clear request, the action does not run. A host is on the allow list
  (`on_allow_list` in the record) only with the proxy, only for an exit whose grant for
  that host is a grant of that one host, and only on the exit's own port; an exit with
  the whole network and an `outside` exit have no such name. efr knows a host only
  from `needs.hosts`. A host that a script connects to has nothing to check until the
  proxy refuses it.

A message of yours names a target, a host or an upload only when it is in the current
turn or in your turn before it. An older message does not count, so a "now do it" three
turns after "commit and push" needs a clear request again. After another terminal picked up the
conversation, or you resumed it, only your messages since then count. In a turn that a
job notice started, your newest turn before it and the turn before that count. The
reviewer still reads every message of the conversation.

**Git remote facts.** For a call with `needs.hosts`, efrd reads the remotes of the
turn's project once, with one hardened `git config` run (`remote.*.url`,
`remote.*.pushurl`, `url.*.insteadOf` and `url.*.pushInsteadOf`; git applies your
global files and includes). efr does not read the line for a remote.

- `project_remote`: the host belongs to a remote of a git dir that the plan pins (the
  top `.git` of a registered project, or a registered git dir), whose URLs are the
  ones that efrd saw at the conversation's first call. Such a host counts as named by
  you for a `host` exit. A remote of a repository that a command made, a nested
  repository and a URL of `.gitmodules` never count.
- `refused_by_proxy`: the proxy refused the host in the conversation's last command or
  in one of its jobs. This is a fact for the record and the question, never a name:
  it shows only that a command tried the host, never that you want it.

The reviewer is the reviewer model of your provider, then the turn's model:
[`docs/providers.md`](providers.md) tells which models and what they cost. A missing
model, an error, a timeout or an answer that does not fit goes to the next step, and
never allows. An answer that does not fit first gets one more ask of the same model
(see [the reviewer](providers.md#the-reviewer)). When no step answers, the action does not run, and after 3 such reviews
in a row the turn stops. The `[classifier]` keys turn the reviewer off, choose the model, the
effort and the timeout. While it works, the status row shows `reviewer checks` and the
command, and its answer shows as one row: `✓ reviewer allowed · <what the call gets>`,
or the row of the call with `refused · <what it asked for>`. `efr history -v` shows the
risk and the reason.

After 3 refusals in a row, or 10 in one turn, the reviewer pauses for the rest of the
turn. The model can finish the work that stays in the sandbox, and its next exit stops
the turn. An error is no refusal; an allow starts the count in a row again. A refusal
counts in the row only when the call repeats a need that an earlier refusal of the
turn refused, or when the refusal names no need. So a narrower call after a refusal
for width does not count in the row.

**Away.** efr counts you away from a conversation after `presence.away_after_minutes`
(10) without input, or after `efr away` or `,away`. Your next input there ends it.
The reviewer decides an exit in the same way while you are away. A question, of the
few that are left, then waits `presence.away_wait_secs` (300); then the call
does not run, and the model goes on without it and names it in its answer. A question
that already waits when you leave gets the same wait, from the moment efr sees that you
are away (it looks every 15 seconds). The quarantine question and the model's
question (`ask_user`) wait in the same way: while you are away, the quarantine
question ends after `presence.away_wait_secs`, and the change stays in quarantine.

Only `needs.outside` runs a line outside the sandbox. Such a line, and a line that
gets a login, must be one command, plus read-only helpers from the table above, such
as `echo` in `echo x | sudo tee /etc/x.conf`, and `sudo -k`, `sudo -K` or
`sudo --reset-timestamp` alone, which only forget the cached password:
`sudo -k; sudo true` asks once. The line holds no variable but `$SCRATCH`, which efr
sets to the conversation's scratch dir, no substitution and no here-document.
`sudo -v && ./helper` gets an error with no question, which also says that a narrower
need lets the whole line run in the sandbox. An `outside` line never runs as a job,
and a login line runs as a job only with the unmask of a project's `.env`.

A turn from the phone in `auto` is contained as a turn of your shell. A phone prompt
that names no mode runs as `cautious`.
`crates/efr-permissions/src/exits.rs` holds the exit rules, and
`crates/efr-permissions/tests/fixtures/auto-corpus.toml` holds the result for each
line of the command corpus.

`auto` needs a working sandbox. When the probe fails, when `sandbox.enabled` is
`false`, or when the turn's project is your home directory, the turn runs as
`cautious`. The turn records why, `efr history` shows it, and the model is told the
mode that it really has.

## Always-allow rules

In `auto`, an `a` (always) answer at an exit question saves a standing rule in
`[[sandbox.allow]]` of `config.toml`, after a confirm (`a`, then `y`). The card offers
`a` only when a rule may cover the exit (`ExitInfo.always`), and only from a terminal on
your machine. A later shell call that the rules cover runs with no review and no
question, with the same grants that a "yes" gives, also while you are away, in a job
and in a turn that a job notice started. docs/sandbox.md, "Always-allow rules", shows
the confirm, the lines and the commands.

The rules sit below every floor and above the reviewer. The order is: the floors, your
`deny` and `ask` rules, the always rules, the reviewer, you. A rule has one of three
kinds:

- `host`: one host and port through the proxy. It never covers the whole network, so
  with `network.mode = "none"` it does nothing. `network.deny` still wins.
- `write`: one dir below your home; it covers a contained write whose binds all lie at
  or below it. With `project`, only in turns of that project.
- `socket`: one socket, never a link, never in a write root, and never a service,
  container, bus, desktop or credential socket.

A rule covers a call only when it covers every exit of the call, each exit is one that
the reviewer may judge and that runs in the sandbox with narrow grants, each path
matches by its real path (efrd resolves the links before the call; a path with no such
fact is not covered), no floor, synced dir or project lies at or below a dir that the
call opens (also a floor that does not exist yet), and no `deny` or `ask` rule of yours
names a path at or below a grant. So a rule never covers a privilege, persistence,
upload, desktop, masked-read, synced-folder, bus or device exit, `outside`, a delete in
a cache or a file tool.

efrd checks each rule against the floors when it loads the file, and before it saves
one. A rule of a bad shape stops efrd at start and makes a reload fail. A rule that
crosses a floor stays in the file, disabled with its reason: efrd logs one warning,
`efr sandbox check` shows `sandbox.allow[N] is disabled: <reason>`, and
`efr sandbox allow` shows `disabled: <reason>`. A reload whose only change is in `[[sandbox.allow]]` sends
the new rules to the engine and starts no probe. `efr config check` checks only the
shape. `efr sandbox allow add` adds a rule after a question, and
`efr sandbox allow remove N` takes a rule out.

There are two allow lists. `[[sandbox.allow]]` covers shell calls in `auto`.
`[[permissions.rules]]` with `write allow` (below, "Your rules") covers `write_file`
and `edit` in every mode, also in `auto`.

## Full mode

Full mode skips permissions. The model's commands and file tool calls run as you,
with no sandbox, no question and no review. Read this section before you turn it on.
Where `auto` can run, `auto` is the safe choice: its sandbox holds every program that
a command starts, and full mode holds none.

**What full mode promises.** Full mode is a protection against the most expensive
mistake, not against a hostile model or a prompt injection. efr reads each command
line before it runs and refuses a delete of the whole tree of `/`, `~` or a dir above
`~`. Everything else runs. Full mode has no floors: a command can read a secret and
efr's stored keys, use `sudo`, start a process that outlives the turn, write
`~/.zshrc`, delete efr's snapshots and write `config.toml`. A program that the line
starts (a script, `python3 -c`, a build step, a program that the model wrote) is not
read: it can do what you can do, also use efr's socket, or send an API key from the
environment to a host. efr records and can undo only what it saw. Full mode offers no
protection against a prompt injection or a mistake in a script.
[ADR 0031](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0031-full-mode-skips-permissions.md)
records the decision.

### Turn it on

1. Set `permissions.allow_full = true` in `config.toml` yourself: `efr config edit`,
   or `efr config set permissions.allow_full true`. efrd reads the change at once. The
   settings tool of the model never changes this key.
2. Choose full mode where you want it:
   - `,mode full` for the prompts of one terminal, `,mode default` to stop;
   - `,resume` of a conversation whose mode is `full`: it runs the `,mode full` path;
   - `efr send --mode full` (or `--mode=full`) for one prompt. It sets no mode of the
     conversation;
   - `permissions.mode = "full"` next to `permissions.allow_full = true` for every
     turn that names no mode. Without the gate key, `mode = "full"` is an error: efrd
     does not start, a reload keeps the old settings, and the error says to set
     `permissions.allow_full = true` or another `permissions.mode`. With full mode as the default, efrd writes a
     warning to its log at start and at each reload that makes full the default,
     `efr status` shows `default mode full`, and `,mode cautious` or `,mode auto`
     still moves one terminal down. To turn full mode off while it is the default,
     set `permissions.mode` to another mode first, or in the same edit: the gate key
     alone cannot go while `mode = "full"` stays.

`,mode full` asks efrd first. When `config.toml` does not allow full mode, or efrd
refuses it, it fails with the reason, and the terminal keeps its old mode. Else it
says it once, in two lines on stderr, the first in the error colour:

- `full mode for this terminal: no sandbox, no questions`
- `efr undo reverts the project and the files efr saw · ,mode default goes back`

`efr status` shows `full mode allowed`, `full mode off (permissions.allow_full is
false)` or `full mode refused (<reason>)`. The zsh plugin does not take `full` from an
`EFR_MODE` of the environment when it loads; it says so on one line. The `,mode full`
path is the only way to make a terminal full; `,resume` of a full conversation runs
that path too. A script that runs `efr send` with `EFR_MODE=full` chose full mode for
that prompt.

A conversation keeps the newest mode that a terminal chose for it (docs/use/modes.md,
"The mode of a conversation"). A prompt that names no mode runs that mode, but a
`full` only as `auto`: no turn runs in full mode unless its own prompt names `full`,
or `permissions.mode = "full"` makes it the default. Such a turn records the fallback
`full mode needs ,mode full in this terminal`. So a new terminal that picks up a full
conversation, a terminal that chose no mode, and `efr send` with no mode never run in
full mode, also when the gate is on again after it was off.

**The gate is a config value, not a lock.** The settings tool never changes it, and
in `manual`, `cautious` and `auto` no command writes `config.toml` without your yes.
Once the gate is on, a command or a file tool of a full turn can write the file, and a
process that a full turn left behind can turn the gate on again after you turned it
off. The config hold (below) keeps such a change out of the running settings until
you load it yourself.

### Where full mode never runs

- A turn from the phone runs with at most `auto`, with no error. A steer from the
  phone never goes into a running full turn: it fails, or it waits as a prompt of its
  own that runs with at most `auto`.
- A prompt that names no mode in a conversation whose mode is `full` runs as `auto`
  and records the fallback `full mode needs ,mode full in this terminal`.
- A turn that a job notice starts runs with at most `auto` (as `cautious` when the
  sandbox cannot run), and records the fallback `a turn that a job notice starts runs
  with at most auto`. It runs in the newest mode of the conversation. For a job that a
  phone turn started, it never runs in a looser mode than that phone turn.
- efrd refuses full mode while it runs as root, while `snapshot.enabled` or
  `undo.enabled` is `false` (then `efr undo` cannot revert the turn), and when
  `shell.program` is no zsh (then efr cannot clear sudo's cached password before a
  call). A prompt that names full mode then fails with the reason, such as `full mode
  cannot run: efrd runs as root`. With full mode as the default, a turn that names no
  mode runs as `auto` and records why.
- When you turn the gate off, or turn undo or the snapshots off, while a full turn
  runs, the next call of that turn does not run, and the turn stops with `full mode
  was turned off while this turn ran; send the prompt again`. A full prompt that waits
  in the queue fails when it starts. efrd also stops each background job that a full
  call started, as `efr jobs stop` does, right after it loads the new settings. A job
  of another mode runs on. `efr jobs` and the row of the job say `stopped: full mode
  was turned off`. Such a stop starts no job notice turn: the notice goes to the model
  with your next prompt.

### What full mode still refuses

Full mode refuses a call with no question in these cases, and in no other. The model
reads why, and the row of the call says `refused`. A refusal is "hard" when it holds
for every process. It is "text" when it holds only for what the command line shows: a
script or a program that the line starts gets past it.

| Refusal | Kind | What happens |
|---|---|---|
| A delete of the whole tree of `/`, `~` or a dir above `~`, such as `rm -rf ~`, `rm -rf /*` or `rm -rf /home` | text | refused, in the foreground and in a background job ("The delete guard", below) |
| Your own `deny` rules, and those of the conversation | text for a shell line | refused, as in every mode. A rule reads the command behind a reserved word, a wrapper such as `sudo` and one level of `sh -c` or `eval`; see "How the engine reads a command line", below, for what still hides a command |
| Your own `ask` rules | text for a shell line | refused: full mode asks no question, so the call does not run. The model reads the rule and `full mode asks no question, so it did not run`. A rule `[[permissions.rules]]` with `action = "execute"`, `resource = { command = { program = "git", args = ["push"] } }` and `effect = "ask"` refuses `git push` in full mode, also `git -C <dir> push` |
| The job rule | text | a background job refuses a program that runs commands as another user (`sudo`, `doas`, `su`, `pkexec`, `run0`), also one level into `sh -c` or `eval`, and a program whose process or change outlives the job: `docker run`, `podman run`, `busctl call`, `set-property` and `emit`, a `systemctl` verb that changes or starts a unit, `loginctl enable-linger` and `disable-linger`, `systemd-run`, `crontab` other than `-l`, `at` and `batch`. `efr jobs stop` and the stop when you turn the gate off cannot end such a process. The same line runs in the foreground |
| An input error | hard | a relative path, or a need that efr cannot use, is refused as in every mode |

Each other call runs. Full mode has no floors:

- A secret, efr's stored keys in `secrets/`, efr's config, efr's own programs and dirs
  run like every other path, for a shell line and for a file tool. A command can read
  your keys, delete efr's snapshots and the undo trash, and write `config.toml`.
- `sudo`, `doas` and the other programs that give more rights run. `sudo` asks for
  your password itself; see "sudo", below.
- A container, a cron entry, a unit, linger and every other command that outlives the
  turn runs in the foreground.
- A write of a file that runs code later, such as `~/.zshrc`, runs. efr copies the
  file first when the line declares the write, so `efr undo` reverts it.
- A read or a write of a whole dir with a secret or efr's config below it runs, such
  as `rg TOKEN ~/.aws` or `cp -r x/. ~/.config/`.
- A change of efr's settings through the settings tool runs with no question and no
  shown diff. It never turns on full mode: the settings tool never changes
  `permissions.allow_full` and never sets `permissions.mode = "full"`. The config hold
  (below) keeps a change that loosens permissions.
- A delete that `efr undo` cannot revert runs, also a file tool's delete with no
  snapshot that holds the file.

What efr still does, with no question:

| Item | Kind | What happens |
|---|---|---|
| Undo | hard for the project and the named projects; text outside them | efr takes its snapshot before each call that can write, and copies a file outside the roots first when the line declares a write of it. A file that a script writes outside the roots has no copy. A delete in the write roots runs with no question. A command can delete efr's snapshot store, and then `efr undo` has nothing |
| The record | text | `exit_judged` rows with the judge `full` list the declared writes outside the roots and the file tool writes outside them that efr saw. A script's actions are not in them, and neither are hosts, uploads or the bus |
| The sudo forget | text | efr makes sudo forget its cached password before and after each call ("sudo", below) |
| The config hold | hard for the running settings | a change of `config.toml` that loosens permissions and that efrd saw while full work ran stays held until you run `efr config reload` ("The config hold", below) |
| The stop after 3 refusals | text | 3 refusals of the delete guard in a row stop the turn: `full mode stopped this turn: 3 actions were refused in a row. Read the answers, then send a new prompt.` |
| The environment of the hidden shell | text | the same as in `cautious`: a command can read an API key from it and send it out, with no record. efr does not clean it in full mode |
| efr's socket | text | any process that runs as you on this machine can use efr's socket, also one that a full turn left behind: it can send prompts and answer the questions of a turn in another mode |

### What full mode lets through

- Every action that the sandbox of `auto` would hold runs with no review and no
  question: a write outside the project, an upload such as `git push` or
  `cat .env | curl -T - host`, a synced folder, a masked read, the network and the
  bus. Full mode does not read a line for hosts, uploads or the bus. efr records each
  declared write outside the roots with the judge `full`, and copies the file first.
- No sandbox means no write roots, no masks, no private `/tmp`, no private caches, no
  network proxy and no bus filter. `network.*`, `[[sandbox.allow]]`, `[[dbus.allow]]`
  and `dbus.proxy` do not apply: a command uses your real network and your real bus.
  `systemctl --user start` of a unit that exists runs with no question and no record,
  and it starts a process that outlives the turn.
- A delete runs with no question, also one that `efr undo` cannot revert, such as
  `shred`, a file over the snapshot limits, `rm -rf /usr`, `rm -rf ~/p` or a delete
  of efr's own dirs. The delete guard (below) refuses only the whole tree of `/`, `~`
  or a dir above `~`.
- No reviewer and no always rule reads a full call, and no call of a full turn asks
  you a question.
- A call that waits for input at the terminal and needs no more rights, such as `ssh`
  that asks for a password, runs with no question. While a terminal that can type
  your answer follows the turn, it runs past the model's timeout up to
  `shell.interactive_timeout_minutes`, as in the other modes. Full mode is no
  approval of the line by a person: when the command still runs in the hidden shell
  after its call answered and waits for a password while nobody can answer, efr stops
  it ("A command left running").
- A background job starts with no question; see "Background jobs".

### The delete guard

Before a shell call of `auto` or of full mode runs, efr reads its line for deletes of
a tree that only you may risk. It reads `rm -r`, a pattern of a plain `rm`,
`shred -u`, `srm`, `wipe`, `find` with `-delete` or with an `-exec` of one of these
programs, the sources of `mv`, the destination of `rsync --del*`, `chmod -R`,
`chown -R`, `chgrp -R`, `setfacl -R`, and `git clean -fd`, also through an alias that
the line sets, such as `git -c alias.c=clean c -fd`. An alias that efr cannot read,
such as a shell command with `!`, counts as a `git clean` of the whole work tree. It
looks behind `sudo`, `env`, `nice`, `timeout`, `setsid`, `nohup` and `xargs`, into each
substitution, into a branch that never runs (`false && rm -rf ~`), and one level into
the literal string of `sh -c`, `bash -c`, `zsh -c` and `eval`.

A delete is critical when its target is:

- `/`, `~` or a dir above `~`;
- a system dir: a dir directly below `/`, a dir such as `/usr/lib` or `/etc/x`, or a
  disk below `/run/media` or `/media`. `/tmp/x` and `/var/tmp/x` are not critical;
- the turn's project root or a registered project root;
- a dir that holds efr's config or files, a secret, a file that runs code later, or
  more than one project, such as `rm -rf ~/.config` or `rm -rf ~/p`;
- a target that efr cannot read: a word with a variable or a substitution (`$HOME`
  and `${HOME}` at its start read as `~`; `$PWD`, `${PWD}`, `$(pwd)` and `` `pwd` ``
  at its start read as the dir of the command; `${HOME:?}`, `${HOME:-x}`,
  `${HOME:=x}`, `${HOME%/}` and the other forms that keep the value read as the
  variable, but `${HOME:+x}` does not), a pattern of a tree form whose dir is not
  known (`"$X"/*`), or the input of `xargs`, unless a `find` with plain roots gives
  it.

efr also finds three targets from the dir where the command runs, when it knows that
dir: a pattern of a tree form with no dir (`rm -rf *` in `~` is a delete of `~`),
`$PWD`, and the root of a `find` whose names go to `xargs` (`find ~ | xargs rm -rf`
is a delete of `~`). A plain `rm` behind `xargs` counts too when a `find` of `/`,
`~` or a dir above `~` gives it the names: `find ~ -type f | xargs rm` removes each
file of `~`. A `cd` is also `builtin cd`, `command cd` and `chdir`, and the dir of
`env -C`, `sudo -D` and `run0 -D` (also `--chdir`) for the command that they run. The
program of a `find -exec` is also read behind a wrapper:
`find ~ -exec sudo rm -rf {} +`.

`rm -rf build`, `rm -rf ~/x`, `rm -rf build/*`, `rm *.o` and `rm -rf ~/.cache/pip`
are not critical. A plain `rm` with a pattern is critical only in `/`, `~`, a dir
above `~` or a system dir. `git clean` in the turn's own project root is not
critical: the project snapshot covers it.

**In `auto`**, a critical delete is refused with no review and no question; see "The
auto sandbox", above, for the targets that a contained call may still delete.

**In full mode**, efr refuses only the hard refusal: a delete of the whole tree of
`/`, `~` or a dir above `~`. Every other critical delete runs, such as `rm -rf /usr`,
`rm -rf ~/p`, the delete of a project root or of efr's own dirs. A delete removes the
whole tree unless it is one of these:

- `chmod -R`, `chown -R`, `chgrp -R` and `setfacl -R` (they delete nothing);
- a pattern of a plain `rm`, such as `rm ~/*`: only the files at the top go;
- a `find` that a name test narrows: a test of `-name`, `-iname`, `-path`, `-ipath`,
  `-wholename`, `-iwholename`, `-regex` or `-iregex` stands before the action, its
  pattern is not only wildcards, it is not negated with `!` or `-not`, and the line
  has no `-o`, `-or` or `,`. A pattern of a test of the whole path (`-path`,
  `-wholename`, `-regex`) must name a dir or a file below the root: `*/*`,
  `'/home/*'`, `"$HOME/*"` and `./*` match each path, so they do not narrow. Each
  other `find` removes the whole tree: `find ~ -type f -delete` removes every file
  of `~`.

In full mode efr reads each word with a variable or a substitution a second time,
with each of them as the empty string (the empty reading). A `cd` to such a word
counts as a `cd` to `~`, as `cd` with an empty word does. When that reading is a
delete of the whole tree of `/`, `~` or a dir above `~`, efr refuses it: the variable
can be empty or not set. efr reads no value.

These forms are refused in full mode:

- `rm -rf ~`, `~/`, `~/.`, `~/*`, `~/{,.}*`, `$HOME`, `"$HOME"`, `${HOME}/`,
  `"$HOME"/*`, `${HOME:?}`, `"${HOME:?}"/*`, `${HOME:-/x}`, `"${HOME%/}"`;
- `rm -rf /`, `/*`, `/.`, `//`, `/home`, `/home/<user>/..`;
- `rm -rf --no-preserve-root /`, `rm -r -f`, `-fr`, `-Rf`, `--recursive`,
  `rm -rf -- ~`;
- the same behind `sudo`, `doas`, `run0`, `env`, `nice`, `nohup`, `setsid`,
  `timeout`, `command` or `exec`, and `/bin/rm`;
- `sh -c 'rm -rf ~'`, `bash -c "rm -rf $HOME"`, `eval 'rm -rf /'`;
- `false && rm -rf ~` and `$(rm -rf ~)`;
- `find / -delete`, `find ~ -exec rm -rf {} +`, `find ~ -exec sudo rm -rf {} +`,
  `find / -mindepth 1 -delete`, `find ~ -type f -delete`, `find ~ ! -name keep
  -delete`, `find ~ -name '*' -delete`, `find ~ -path '*/*' -delete`;
- `find ~ -maxdepth 1 -print0 | xargs -0 rm -rf`, `find / | xargs rm -rf` and
  `find ~ -type f | xargs rm`;
- `mv ~ /tmp/x`, `rsync -a --delete empty/ ~/`, and `git clean -fdx` with `~` as the
  work tree;
- `rm -rf .`, `rm -rf ./`, `rm -rf *`, `rm -rf $PWD`, `rm -rf "$PWD"/*` and
  `rm -rf $(pwd)` where the dir of the command is `~` or `/`; `cd / && rm -rf *`,
  `builtin cd ~ && rm -rf *`, `chdir ~ && rm -rf *` and `env -C ~ rm -rf .`;
- by the empty reading: `rm -rf "$X"/*`, `rm -rf $X/`, `rm -rf "$HOME/$DIR"`,
  `rm -rf ~/$X`, `rm -rf ~/../$USER` and `cd $BUILD && rm -rf *`.

These forms run in full mode, because the guard cannot see the delete:

- a value that efr does not read and whose empty reading is harmless: `rm -rf "$X"`,
  `$(echo ~)` and `~root`;
- a loop or a pipe that hands the names over: `for f in ~/*; do rm -rf "$f"; done`,
  `ls ~ | xargs rm -rf` and `echo 'rm -rf ~' | sh`;
- a script, `python3 -c`, `perl -e`, `busybox rm`, or a program that the model wrote;
- a `sh -c` string inside another `sh -c` string, and `xargs` with input that efr
  cannot read.

Some safe deletes are refused in full mode, because efr cannot know a value or the
dir after a `cd`:

- `cd build && rm -rf *` in a turn whose dir is `~`: a `cd` can fail, so the dir
  before it counts too;
- `rm -rf "$d"/*` in a loop over names, `cd "$BUILD" && rm -rf *` and
  `rm -rf ~/$NAME`, also when the variable has a value;
- a `find` on `~` or `/` with no name test, such as `find ~ -type d -empty -delete`.

The model then writes the path that it means. No rule of yours lifts a refusal of the
guard, but your `deny` rule wins.

The row of a refused delete says what it deletes, such as `refused · deletes ~ (your
home directory)`. The model reads `efr did not run this line: it deletes <tree>,
which only the user may give up. Do not try it another way. If the user wants it,
they run the command in their own shell: <line>`. For a refusal of the empty reading
the model reads `efr did not run this line: when a variable or a substitution in it
is empty, it deletes <tree>. Write the path that you mean with no variable.` The row
names the variables whose empty value makes the delete, such as `refused · deletes /
if $BUILD is empty`, and `$HOME` reads as `~`: `rm -rf "$HOME/$SUB"` gives `deletes ~
if $SUB is empty`. A substitution shows with its first words, such as `$(git
rev-parse …)`. 3 refusals of the guard in a row
stop the turn, in `auto` and in full mode. A background job refuses the same deletes
as the foreground.

The guard reads only the line. A delete inside a script or a program, such as
`./clean.sh` or `python3 -c`, is not seen, and a `sh -c` string inside another
`sh -c` string is not read.

### sudo

A `sudo` line of full mode runs with no question. sudo asks for your password itself,
and you type it in the turn view, as for an `outside` line of `auto`. A phone cannot
type it. When nobody types it, the command waits as "A command left running" tells,
and efr stops it. With a `NOPASSWD` rule, sudo runs with no prompt.

For a full call, efr
forgets sudo's cached password before and after the call, whatever `shell.sudo_cache`
says, so a password from an earlier call or from your own terminal is gone before the
line runs. This needs efr's zsh integration in the hidden shell: a hidden shell that is
no zsh refuses full mode, and a zsh whose integration did not load does not run a full
call. Limits:

- When your sudoers shares the cache across terminals (`timestamp_type=global` or
  `!tty_tickets`), a full call also clears your own terminal's cache.
- A `NOPASSWD` rule, or a polkit rule with no authentication, lets a script that a
  full call starts get root with no prompt.
- One password runs every `sudo` of the line in the time of sudo's own cache:
  `sudo a; sudo rm -rf /etc` asks for it once.
- A background job of full mode refuses `sudo` (the job rule).
- The forget covers the calls that run in the hidden shell. A background job that a
  full call starts does not run there, and it needs no forget: efr starts it with
  `no_new_privs`, so `sudo` and every other setuid program get no rights in it. A
  script in such a job cannot use sudo's cached password, also when your sudoers
  shares the cache. `no_new_privs` does not stop a polkit rule with no authentication
  (the line above): `run0` and `systemd-run --uid=0` ask a service outside the job.

### The config hold

Full mode has no floor on efr's config. A command, a file tool or the settings tool
of a full turn can write `config.toml`, and efrd reloads the file by itself. A change
of the default mode, of the allow list of hosts or of the rules would then loosen
later turns in `auto` and `cautious` with no question. So while a full turn or a job
that it started runs, efrd does not load a
change of `config.toml` that loosens permissions, such as a new `allow` rule,
`permissions.allow_full` turned on or `shell.sudo_cache` set to `keep`. efrd keeps the
old settings and writes one warning to its log. Your terminal shows one line about it,
`efr status` shows `config held` with the keys that loosen, and `efr config reload`
says why: `config.toml changed while a full turn ran, and the change loosens
permissions.rules. If you did not make this change, take it out of the file. Then run
efr config reload.`

- The hold counts every reload: the file watcher, `systemctl --user reload efrd`,
  `efr project add`, `rename` and `remove`, and also a change of the settings tool and
  the save of an always rule, because their reload reads the whole file.
- The hold stays after the full work ends. The end of the full work never loads a
  held change, also when the work ends before the file watcher's quiet time does.
  Each later automatic reload holds again while the file still loosens the running
  settings. Only your own `efr config reload` loads it. A change that does not loosen
  applies as usual and clears the hold.
- The hold stays after a restart of efrd, such as a reboot or `systemctl --user
  restart efrd`. While a change is held, efrd keeps its running settings in
  `held-config.toml` in its state dir, and it starts with them while `config.toml`
  still loosens them. A change that turns full mode off still applies at the start.
- `efr config reload` applies a held change only when no full work runs. While full
  work runs it fails with `efr does not load a change that loosens permissions while a
  full turn or its job runs; run efr config reload again after it ends`.
- The hold also holds a change that you make in your editor while a full turn runs.
  A change that turns full mode off or down still applies at once, also while the
  hold keeps the rest: `permissions.allow_full = false`, a lower `permissions.mode`,
  `undo.enabled = false` and `snapshot.enabled = false`. So you can always stop a
  full turn from the file.
- The hold makes a script's change visible and stops its silent apply. It does not
  stop a process that runs as you: such a process can run `efr config reload` after
  the turn ends.
- The watcher marks a change by the time when it reads the event of the file. It
  reads an event a moment after the write, so it also holds a change whose first
  event it reads up to 2 seconds after the last full work ended. A change that you
  make in your editor in those 2 seconds is held too: run `efr config reload`.
- The hold also covers the project registry `projects.toml`, because `auto` writes
  freely in a project. A change that adds a project, or that moves a project or gives
  it a wider root, is held as a loosening key is. `efr status` and `efr config reload`
  then say: `projects.toml changed while a full turn ran, and the change adds a
  project. If you did not make this change, take it out of the file. Then run efr
  config reload.` When both files loosen, one sentence names both.
- While a change of `projects.toml` is held, efr uses the projects that ran before
  it everywhere: the permissions, the route of a prompt, the scope of a turn, `efr
  project list` and the prompt corner. `efr config show` and the file itself show the
  change. A change that removes a project, or that gives it a new name or icon, applies
  at once.
- `efr project add` while a full turn runs writes the file, but the hold keeps the
  project back, and the command prints the same sentence. Run `efr config reload`
  after the turn.
- While a change of `projects.toml` is held, efrd keeps the projects that run in
  `held-projects.toml` in its state dir, next to `held-config.toml`, so a restart
  keeps the hold.

### What you see

- A full turn has no line of its own: `,mode full` says once what full mode does. The
  status row shows `full` in red, and so does the row of a running call.
- At its end, one dim line lists what efr saw full mode let through, such as `efr saw 2
  actions that full mode let through: write ~/notes.txt, write ~/Documents/report.md`: the
  declared writes outside the project. A turn with no such action shows no line.
- The row of a refused call says why, such as `refused · deletes ~ (your home
  directory)` or `refused · the command: an ask rule`.
- `efr history --verbose` shows `exit allowed by full mode` for each recorded exit.
- A turn that asked for full mode and runs with less starts with `this turn runs as
  auto: <reason>`.
- The prompt corner of the zsh plugin (`efr_corner`) shows `full` in the error colour
  while the terminal's prompts run in full mode, such as `app · full`. Without the
  corner, sticky mode shows `full` before the scope: `full app 🤖 `. The plugin takes
  the default mode from efrd's `prompt.tsv`, and before efrd ever ran from
  `config.toml`. `efr_prompt_info` prints `full app`.

`crates/efr-permissions/src/full.rs` holds the settle pass of a full call,
`crates/efr-permissions/src/rows.rs` the rows of a background job outside `auto`,
`crates/efr-permissions/src/exits/critical.rs` the delete guard, and
`docs/adr/0015-full-mode.md` and `docs/adr/0031-full-mode-skips-permissions.md` the
decisions.

## Background jobs

A `shell` call with `background: true` starts a background job: the command runs on
after its call and its turn. [`docs/sandbox.md`](sandbox.md) tells how a job runs and
ends. The engine decides a job as follows.

- Jobs start in every mode. In `manual` and `cautious`, each job asks you first. The
  question names the command, the time limit and the lifetime of the grants: `runs as
  a job for up to 60 minutes; these grants stay open until it ends`. No reviewer
  decides it, and no rule of the mode skips the question. An approved job runs outside
  the sandbox, with your rights.
- In full mode, a job starts with no question and runs with your rights, outside any
  sandbox. The refusals below still hold (a privileged program and a program that
  outlives the job), and so does the refusal of a delete of the whole tree of `/`,
  `~` or a dir above `~`. A write of a file that runs code later runs, as in the
  foreground. While a job of a full turn runs, the config hold of "Full mode" holds.
- In `auto`, a job declares its needs as a call does. A job with no need runs at once
  in the sandbox. The record of an exit has the facts of the job: `background`,
  `max_minutes` (always the time limit that efr uses) and `watch`. The reviewer judges
  each need as the job can use it for `max_minutes`, not for its first minute, while
  nobody watches it, and an allow opens the grants for the whole job.
- The start of a job answers after at most 2 seconds, with what the sandbox refused
  the job in that time. Each watch notice and the end notice hold the refusals that
  efr counted, and a contained job gets one notice of its own for its first refused
  network use after the start answer. efr does not stop the job (docs/sandbox.md, "The
  start answer" and "Notices and wake turns").
- A delete in a job gets no review: the sandbox holds it to the write roots, but the
  undo of the start turn needs `--force`.
- In `auto`, the engine refuses these needs as a job: `outside`, a login or an unmask
  (`unmask`, `env`, `keyring`, an agent's socket), the whole bus, the desktop, and a
  socket of a container engine or a service manager. Outside `auto`, the engine
  refuses a job when the strict split finds a program that runs commands as another
  user, when a declared write path is a file that runs code later (not in full mode),
  or when the line matches a row that outlives a job: `systemd-run`, a `systemctl`
  start, change or enable, `docker run`, `podman run`, `crontab` other than `-l`,
  `at`, `batch`, linger and `busctl call`. The model gets `this cannot run as a job;
  run that part in the foreground, and the rest as a job`. Your yes does not change
  this. The engine reads only the line: outside `auto`, a program that an approved job
  starts runs with your rights and can still do these things. A desktop program that types, a bus or a
  masked file no longer refuses a job outside `auto`: you approve each such job.
- A job's question is local only: a phone never answers it. While you are away, it
  expires, and no job starts. A `n` starts no job.
- You can move the agent's running `shell` call into a job with Ctrl+B in the turn
  view ([`docs/sandbox.md`](sandbox.md), "Moving a call to the background"), and a
  command that a call left running in the hidden shell, also with Ctrl+B in `,shell`,
  under the same rules. The
  engine decides the line again as a job, with the mode and the settings of the key
  press. A `Deny` refuses the move, so the kinds above never become a job this way
  either, and neither does a line with the hard `interactive` flag. A call in the
  sandbox moves with no question: it keeps its sandbox, so the move allows nothing
  new, and the key press is your answer, also in `cautious` and `manual`. A call
  outside the sandbox (an approved exit, a call in `cautious` or `manual`, or full
  mode) moves only after one `y/n` question that names the exits of the job decision.
  In `cautious` and `manual`, that `y` is your answer to the job question of the mode.
  The record of the job keeps the exits that your `y` covered. Only a terminal of
  yours can move a call, never a phone.
- A job in the exit child cannot gain rights through a setuid program
  (`no_new_privs`).
- The tools `jobs` and `job_stop` need no question in any mode for a turn of this
  machine. They read and stop only the jobs of their conversation.
- A job notice is never your input. It is not in the messages that the reviewer
  reads, and the naming rule never finds a name in it. In a turn that a notice
  started, the record says `wake_turn`, and the reviewer allows only what a message of
  yours from before that turn asks for.
- A process of a job reaches efr's socket with `read` only, also after its launcher is
  gone: it cannot answer a question, stop a job or change the settings. A process of an
  exit child job that left the job's session (`setsid`) is the exception: see
  "Known limits" in `docs/sandbox.md`.

## The model's question

The model can ask you a question with the tool `ask_user`: one question and 2 to 4
options. You pick an option, type an answer or skip. [ADR
0025](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0025-the-models-question.md)
records the decision. The rules:

- An answer is information for the model. It is no permission: it allows no action,
  changes no mode and saves no rule. The engine never rules on the call, and the call
  never reaches a tool.
- An answer is never a message of yours for efr's rules. A picked option and a typed
  answer do not count for the naming rule of a guarded exit, and the reviewer's record
  does not hold them, in this turn or a later one. An answer also does not start the
  counts of refusals and denials in a row again. The model wrote the question, so a
  question from a hostile file could lead you to type the words that lift a refusal.
  When efr refuses what your answer asked for, the model tells you; send it as a
  message.
- The model's question pauses the turn in every mode, `auto` and `full` too. In a
  full turn, the gate before each call runs first: a full turn whose gate went off
  stops and asks nothing.
- While a client that can answer follows the conversation (a terminal that reads keys,
  or a phone that says so), the question waits as an approval
  (`conversation.approval_timeout_secs`, no end by default). While you are away, or no
  such client follows, it waits `presence.away_wait_secs` (300). Then it ends as
  unanswered: the model does only what is safe and easy to undo, and names its choice
  in its answer. After one unanswered question, each
  later question of the same turn ends at once.
- The phone may answer (`question.respond` needs the `operate` scope). Each client
  shows `Do not type a password or a token here.` where you type an answer: a typed
  answer goes to the event log and to the provider, as a prompt does. The tool text
  tells the model never to ask for a secret.
- A bad input of the model (a blank question, a wrong number of options, a label that
  is too long or used twice) gets an error result that starts with `The question was
  not asked: `, and nobody is asked. The call still counts as a call of the turn.
- `conversation.ask_user = false` takes the tool away from the next turn.

## Attachments

A file that you attach to a prompt (an `@path`, a paste or a file of the phone) and an
image that the model reads with `read_file` are data, never your words and never a
permission. [ADR
0026](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0026-attachments.md)
records the decision. The rules:

- An upload is your own act, so no permission check runs for it. efrd checks the size,
  the count, the type and the name.
- efrd refuses an `@path` whose file is in the class Secrets. This is a guard against
  accidents, not a boundary: the client is your own `efr`.
- `read_file` on an image declares its path for a read, as each read does, and the
  engine decides it with no new rule. A file of the phone is in `$SCRATCH`, so its read
  is free.
- The naming rule of a guarded exit, the allow rule and the reviewer's record read the
  text that you typed, never a label, a file name or the content of an attachment. Text
  in a screenshot can come from anyone.
- `$SCRATCH/attachments` is read-only in every contained call (see "The auto
  sandbox").
- A model-side socket peer has the read-only scope and cannot upload a file.

## A command left running

A shell call answers the model at its timeout. When its command still runs then, the
command goes on in the conversation's hidden shell, and the shell takes no other call
until the command ends. [A busy hidden shell](use/hidden-shell.md#a-busy-hidden-shell)
shows what you see. The
engine and the shell keep these rules:

- A line that may ask for a password through ssh has a soft flag: `rsync` with a
  remote operand (`host:path`, `rsync://`, `host::module`) or a remote shell (`-e`,
  `--rsh`, `RSYNC_RSH`), `scp`, `sftp`, `sshfs`, `ssh-copy-id`, `mosh`, `autossh`,
  `ssh-add`, `ssh-keygen` without `-N`, `git` over the network (also past `-C`, `-c`
  and the other git options that take a value, and `remote update`, `archive
  --remote` and `send-email`), and `git` with `GIT_SSH_COMMAND`, `GIT_SSH` or
  `core.sshCommand`. The soft flag adds no question and no reason, and it does not
  refuse a job. It gives the long limit of a call outside the sandbox, and the words
  `you may need to type your password` in its question. The hard flag of `sudo`,
  `ssh` and the other programs that read the terminal does not change.
- efr records who approved each call: you, your rule (an always rule or a rule of
  your config), the reviewer, or full mode.
- While a terminal that can type your answer follows the conversation, a wait for a
  password of a command outside the sandbox stays: you answer it in the turn view or
  after `,shell`.
- While nobody can answer, such a wait stays only for a line with the hard or the soft
  flag that you or your rule approved. Every other such wait stops at once: a line
  that the reviewer or full mode let run, and a line with no flag. So a line of the
  model that fakes a `sudo` prompt never waits for you at a later prompt.
- A command in the sandbox never gets an answer that may be a password
  (docs/sandbox.md, "Input in the sandbox"). Its wait for one stops at once.
- A command left running that waits for input stops `interactive_timeout_minutes`
  after its start: efr sends SIGINT, and when the command is still there after a short
  grace, efr closes the hidden shell. The next call starts a new shell. A command that
  waits for no input, such as a slow build, has no limit.
- An answer reaches the command only from a terminal of yours, never from the phone,
  with the same checks as for a running call: the kind of the wait, the process group
  that waits and the terminal's modes.
- The next call of the conversation fails at once while the command waits for input,
  and the model reads which command holds the shell and that you answer or stop it with
  `,shell`. It never tells you to type at your own prompt.

## How the engine reads a command line

A command rule judges one simple command at a time. The engine splits a line on `;`,
`&&`, `||`, `|`, `|&` and newlines. It reads single quotes, double quotes and
backslashes as zsh reads them, so `rg 'a|b' src` is one command. It allows a line only
when it allows every simple command in it: `git status && git push` asks for
`git push`. The reason names the part that asks, and the approval question names
every part that asks on a line of its own, such as
`asks for: hostnamectl, systemctl --failed`. It shows each part by its program and a
few words after it, without long words, quoted text or the value of `--option=value`,
so a token on the line does not show twice.

The engine cannot see through some constructs. A line that holds one of them matches
no command rule that allows. A rule whose resource is `any` decides it, and the
built-in rule 0 asks. An `ask` or `deny` command rule of yours also reads each command
that efr finds in such a line, the commands inside a substitution too, so
`deny git push` denies `git push $(git branch --show-current)` and
`cd "$DIR" && git push`, in every mode. It reads the command after a reserved word
(`if`, `then`, `do`, `while`, `until`, `!`), behind a wrapper such as `sudo`, `doas`
or `env`, and one level into the string of `sh -c`, `bash -c`, `zsh -c` and `eval`.
In full mode it reads each line this way, also a line that efr can split, so
`sudo git push` and `if cargo test; then git push; fi` meet `deny git push`. efr does
not know where such a command runs, so a rule with `under` matches it too. Such a
rule can only make the decision stricter. These still hide a command from the rule:
a variable or a substitution that stands for the program or for a word of the rule's
`args`, as in `$GIT push`; a `sh -c` string inside another one; `python3 -c`; a
script; and an alias. The constructs are:

- a command substitution: `$(...)` or backquotes;
- a process substitution: `<(...)`, `>(...)` or `=(...)`;
- a parameter or arithmetic expansion: `$HOME`, `${x}`, `$((1+1))`, `$'...'`;
- a history expansion: `!` outside single quotes;
- a group, subshell, function or brace expansion: `(`, `)`, `{`, `}`;
- a here-document or here-string: `<<`, `<<<`;
- an output redirection to anything but `/dev/null`. `2>&1`, `>&2` and `>/dev/null`
  are fine; `< file` is fine, and the path rules judge the file;
- a background job: `&` at the end of a command;
- a variable assignment before a command, except `LC_*`, `LANG`, `LANGUAGE`, `TZ`,
  `COLUMNS`, `LINES`, `NO_COLOR`, `TERM` and `CLICOLOR`. `PATH=... ls` and
  `LD_PRELOAD=... ls` ask. An assignment without a command asks, because it changes the
  shell for every later command;
- a pattern that could expand to an option: a word that starts with `*`, `?` or `[`,
  or a word that starts with `-` and holds a pattern. `cat *.rs` asks; `cat ./*.rs`
  is judged by its parts, and its glob reads everything below `.` (see below). A
  pattern elsewhere in a word matches only a row without `min`, `max`, `check` and
  `forbid` words without a dash: zsh replaces it with the names it matches, so
  `uniq in*` may name an output file, `systemctl show x*` may name no unit and
  `ps ax?` may become `ps axe`. These ask;
- a builtin that runs a string as commands or changes how later commands run: `eval`,
  `exec`, `source`, `.`, `alias`, `export`, `set`, `trap`, `builtin` and more;
- an unclosed quote, a backslash at the end of the line, a control character, a
  non-ASCII character outside quotes, or a `#`, `^`, `=` or `~` at the start of a
  word (`~` and `~/...` are fine, `~root` is not).

`sudo`, `sudoedit`, `doas`, `su`, `pkexec` and `run0` always ask, except in full mode,
where they run with no question. No command rule matches them, also behind a
wrapper such as `env` or `nice`. If a rule for every command line allows them, the
engine still asks.

What happens to the password after an approved `sudo` is `[shell] sudo_cache`:

- `keep` (the default): sudo keeps its own credential cache for the hidden shell's
  terminal, 5 minutes unless `timestamp_timeout` in sudoers says otherwise, so a
  second `sudo` in that time runs without the password. It still asks for approval,
  except in full mode.
- `per_call`: after each shell call, before anything else runs in that hidden shell,
  efr makes it forget the credentials (`sudo -k`, and `doas -L` when doas exists), so
  the next `sudo` asks for the password again. Nothing of this shows on the screen or
  in the output. It happens after every call, not only after a line that names sudo,
  because a script or a function can run sudo too. It needs efr's zsh integration in
  the hidden shell: a `shell.program` that is not a zsh, or a zsh whose integration
  did not load, keeps sudo's cache (the daemon logs a warning). A call that runs in a
  nested shell (`nested_shell`, such as a command inside `bash` or `ssh`) forgets
  only when that nested shell exits back to the hidden zsh.

With either value, every call that runs `sudo` asks for your approval first.

## Which paths a command reads

A read-only command still reads files, and the path rules judge what it reads. The
shell tool declares the paths that a line names, resolved against the hidden shell's
directory. `manual`, `cautious` and full mode read these paths. In `auto` they serve
only your rules and efr's built-in deny of its own secret and config; they never give
a grant:

- every operand of every program is a read, and so is an option value that looks like
  a path, such as `--file=x` or `-f/x`, and the path in `HEAD:path`. `echo`, `printf`,
  `basename`, `dirname`, `which`, `type` and a few more declare nothing, because their
  arguments are not files. `$HOME` at the start of a word counts as `~`;
- the writer programs write their operands instead, in every mode: every operand of
  `rm`, `rmdir`, `mkdir`, `touch`, `mv`, `chmod`, `truncate` and `tee`, but not the
  mode of `chmod`, such as `+x` (with `--reference`, every operand counts); the last
  operand of `cp` (its other operands are read with everything below them, as a
  recursive copy reads them); the link that `ln` creates (its target is read). With
  `-t` or `--target-directory`, every operand of `cp` and `ln` counts as written, and
  so does every operand when an option follows an operand (GNU `cp` and `ln` read
  options anywhere, so in `cp a ~/.bashrc -S x` the `x` is the backup suffix and
  `~/.bashrc` is written) or when an option is not one of theirs. The value of `-S`
  or `--suffix` is never an operand. A
  hard link (`ln` without `-s`, `cp -l`) writes its sources too, because the new name
  writes the same file. The operands of `git rm`, `git mv` and `git worktree add` are
  written too;
- `ls` with no path lists the working directory, which is a read of it;
- `rg`, `grep -r`, `find`, `du`, `tree`, `ls -R` and `diff` read everything below their
  paths. With no path, they read the working directory. An option that the shell tool
  does not know makes it assume the worst: every operand is a path, and the working
  directory is read too;
- a glob reads everything below its fixed directory: `cat ~/.ss*/id*` reads all of `~`.
  A glob that a writer program writes writes its fixed directory, so `rm *.o` in the
  project's root asks and `rm target/*.o` runs in `cautious`;
- `< file` is a read, and `> file` or `>> file` is a write;
- the commands inside `$(...)`, backquotes and groups declare their paths too;
- a `cd` in the line adds its target as one more directory where the rest of the line
  may run. The commands that `&&` joins to a `cd` of one absolute or home directory
  run in that directory alone, because they run only when the `cd` succeeded: in
  `cd ~/p/app && chmod +x run.sh`, the write is `~/p/app/run.sh`, wherever the hidden
  shell was. A `|` keeps them there, and the first other operator, such as `;` or `||`,
  ends it. After `cd -`, `popd` or `cd $DIR`, a relative path may be anywhere below `/`.
  The same is true when the line may run in more than 1024 directories: each relative
  `cd` can double that number, so `cd a && cd b && ...` with eleven of them passes it;
- a path that an earlier `cp`, `ln`, `mv`, `git mv` or `git worktree add` of the same
  line writes may be a symbolic link by the time a later command uses it, so a later
  path at or below it may be anywhere below `/` too: `ln -s ~ h && cat h/.ssh/x`
  asks.

So `cat ~/.ssh/id_ed25519` is denied, although `cat` runs freely, and `rm ~/.ssh/x`
is a denied write of a secret, not a read. A read of everything below a directory asks
when a secret lies below it, unless a rule allows that secret: `rg TOKEN ~/.aws` asks,
because `~/.aws/credentials` lies below `~/.aws`. Naming a secret denies the call
without asking you, unless one of your rules opens it.

What the text cannot show, the engine cannot judge. The daemon also declares what each
path reaches through a symbolic link, so `cat notes`, where `notes` links to
`~/.ssh/id_ed25519`, is denied like `cat ~/.ssh/id_ed25519`, and a recursive search
whose root is a link is judged by its target too. It does not see a link that a glob
expands to, a link below the root of a recursive search that the program follows
(`rg -L`, `grep -R`, `find -L`), or a link that a program other than the writer
programs creates in the same line, such as `git checkout` or a build. It does not see
the files that a program writes without naming them on the line, such as what a build,
a script or `git checkout` writes.

A rule trusts that a program name means what it says. The hidden shell sources your
startup files, and then removes every global alias (`alias -g`), every suffix alias
(`alias -s`), and every alias or function named like a program that a command rule
names (the tables of every mode and your rules), again before each command it runs. So
`ls` runs `ls` there even when your `.zshrc` aliases it to `eza`, `rm` runs `rm` even
when you alias it to `rm -i`, and your other aliases stay. A program that comes first
on your `PATH` under the same name still runs instead, and configuration that a
repository already has for `git`, or includes from its work tree, still changes what
`git` runs. A script or a build reads files that the line does not name.

## Config protection

No tool may write efr's config directory (`$XDG_CONFIG_HOME/efr`, with `config.toml`
and the project registry `projects.toml`), in `manual`, `cautious` and `auto`. Full
mode has no such floor (see "Full mode"). When `config.toml`, or any
other entry of that directory, is a symbolic link, the real file behind it is
protected too, such as `~/dotfiles/efr/config.toml` in a dotfiles repository; so is
the real directory when the directory itself is a link. The config sets your
permission rules and the registry defines the write roots of `auto`, so a model that
could write them could give itself any permission.

- `write_file`, an output redirection (`> ~/.config/efr/config.toml`), a writer program
  (`cp x ~/.config/efr/config.toml`, `ln -sf x ~/.config/efr/config.toml`,
  `rm ~/.config/efr/projects.toml`) and a path that reaches the config through a link
  are denied.
- No rule opens it for writing, not even one of yours: `{ under = "~/.config" }` with
  `write` and `allow` still denies `~/.config/efr/config.toml`. The rules of a
  conversation cannot open it either.
- A write of a directory above it, such as `rm -rf ~/.config`, asks, also when a rule
  allows it.
- Reading it is free in `cautious` and `auto`; it holds no secrets.

Config protection judges what a call declares. In `auto`, a write of efr's config is
a `config` exit, which is denied. The sandbox also holds the code that a call runs:
efr's config directory and the files behind its links are read-only in the sandbox, so
a build, a test or a script that the model wrote cannot write them either. A command
that runs outside the sandbox, in any mode, runs with your rights and can write any
file you can; that is why such a command asks. In full mode every command runs so,
with no question, and a command or a file tool can write the file. The config hold
of "Full mode" keeps a change that loosens permissions until you load it with
`efr config reload`.

You change the file yourself, in your editor or with `efr config`, or you approve a
change of the settings tool. The daemon reads the links in the directory each time it
builds the engine.

## Edits with apply_patch

The model edits files with its `apply_patch` tool: one patch adds, changes, deletes
or moves one or more files. The patch changes all its files or none. When a hunk does
not match, when a write fails, or when you interrupt the turn while the patch writes,
no file stays changed.

- Every file of the patch counts as a write, both paths of a move too. The path rules
  decide them as they decide a `write_file`: a change or a new file in `$SCRATCH` or
  in the turn's registered project runs without a question in `cautious` and in
  `auto`, and a change elsewhere asks. A secret or efr's config is denied.
- A delete or a move asks in `manual` and `cautious`, from every surface, and also
  when a rule of yours allows the write. No rule can turn the question into an allow.
  The question says `delete or move files`. In `auto`, a delete or a move runs with
  no question when efr's snapshot holds each deleted or moved path and the
  destination of a move that exists (outside the roots, the home store copy), so
  `efr undo` brings it back. Else it asks, as in the other modes. In full mode it
  always runs with no question.
- The question shows the unified diff of every file of the patch. A line
  `delete <path>` or `move <from> -> <to>` comes before the diff of a delete or a move.
- `apply_patch` runs in the daemon, outside the `auto` sandbox, as `read_file` and
  `write_file` do. It refuses a path through a symbolic link and names the real path,
  and it refuses a file over 16 MiB, a binary file and anything that is not a regular
  file.

A Claude model gets the `edit` tool in place of `apply_patch`: it replaces exact text
in one file that exists, once or at every match. It never makes, deletes or moves a
file, so it never asks for that reason. Its file counts as a write and the path rules
decide it as they decide a `write_file`. The question shows the unified diff of the
file. It runs in the daemon and refuses the same paths and files as `apply_patch`. A
model never gets both tools, and a call of the tool that the model did not get does
not run.

## The settings tool

The model reads and changes efr's settings with its `settings` tool, never with
`write_file` or the shell, which config protection denies outside full mode.

- `read` lists every setting with its source, the rules of `config.toml` with their
  numbers, the models with their efforts, and the last reload's error. It needs no
  approval for a turn from your terminal.
- `set` and `unset` change one key, `add_rule` appends a rule after your rules, and
  `remove_rule` removes one by its number. efr checks the whole new file first, as a
  load would: an unknown key, a value of the wrong kind, a model that is not in the
  model list or an effort the default model does not take goes back to the model, and
  you are not asked.
- Every valid change asks, in every mode but full mode, also in `auto`, and also when
  a rule of yours would allow writing the file. No rule can turn the question into an
  allow. In full mode the change runs with no question and no diff, and the config
  hold of "Full mode" keeps a change that loosens permissions until you run
  `efr config reload`. The
  question shows a one-line summary and the unified diff of the file, which keeps your
  comments and layout; for a missing file, the diff from the example that the new file
  starts as.
- A change that loosens permissions is marked "loosens permissions": a new `allow`
  rule, a removed `deny` or `ask` rule, a mode toward `auto`, `shell.sudo_cache` from
  `per_call` to `keep`, `network.netview` from `false` to `true`, or a removed secret
  path.
- The tool refuses every rule that names secrets (the class `secrets`, or an `under`
  path at or below a secret location), to add and to remove. You write such rules by
  hand.
- The tool never changes `permissions.allow_full` and never sets `permissions.mode` to
  `full`. Nothing is asked or written, and the model reads that you set them in your
  own terminal (`efr config edit` or `efr config set`).
- A turn from the phone can read the settings, after your approval as for every call
  of a remote turn, but a change is denied.
- When the file changes between the question and your answer, nothing is written; the
  model calls the tool again, which plans against the new file and asks again.
- After the write the daemon reloads at once. The change applies from the next turn
  (a rule from the next tool call); the tool's answer says so, and names a key that
  needs a restart.

## Your rules

Put your rules in `$XDG_CONFIG_HOME/efr/config.toml`. Each rule has an `action`
(`any`, `read`, `write`, `execute` or `network`), a `resource` and an `effect`
(`allow`, `ask` or `deny`). The resource is one of:

- `"any"`: every path, command line and network access;
- `{ class = "user_config" }`: every path of one class (`scratch`, `user_config`,
  `user_data`, `system`, `secrets`);
- `{ under = "~/.config/nvim" }`: a path and everything below it, absolute or under
  `~`;
- `"project"`: every path inside the root of the turn's registered project; for a
  write, every path below the root;
- `{ command = { ... } }`: a simple command, with these keys:
  - `program`: the first word, such as `cargo`. For an `allow` rule, a path such as
    `/usr/bin/cargo` is a different program. An `ask` or `deny` rule also matches the
    base name of a path, so `/usr/bin/cargo publish` meets a rule for `cargo`, and the
    command behind a wrapper (`env`, `nice`, `nohup`, `time`, `timeout`, `command`,
    `builtin`, `exec`, `stdbuf`, `ionice`, `chrt`, `taskset`, `setsid`, `flock`,
    `xargs`, `watch`, `unbuffer`, `noglob`, `nocorrect` and zsh's `-`), so `env git push` and `timeout 60 git push` meet a rule for
    `git push`. efr does not know which words a wrapper takes as values, so such a
    rule may also ask for a line where the program is only a word after the wrapper.
    It reads at most 16 such forms of its program in one command; a command with
    more, such as `env git git git ...`, matches the rule;
  - `args`: the words that must follow the program, in order. A word may list
    alternatives, as in `"status|diff"`, and may end in `*` to match every word that
    starts with it, as `"-Q*"` matches `-Qi`. For `git`, efr first skips git's own
    options before the subcommand (see "Rules for git" below). For an `ask` or `deny`
    rule for `systemctl`, `cargo`, `docker` or `kubectl`, efr also skips the program's
    own options before the subcommand (see "Rules for systemctl, cargo, docker and
    kubectl" below);
  - `forbid`: words that must not appear after the program. `--name` also matches
    `--name=value` and every abbreviation down to `--n`. `-x`, one letter, matches
    every cluster of short options that holds the letter, such as `-uo` for `-o`.
    `-name`, several letters after one dash, matches that word only. An option that
    ends in `*` matches every word that starts with it. A word without a dash matches
    every operand that contains it;
  - `max_operands` and `min_operands`: the most and the fewest operands after `args`.
    An operand is `-`, a word that does not start with `-`, or any word after `--`;
  - `max_options`: the most options after `args`. An option is a word that starts
    with `-`, other than `-`, up to and including `--`. `max_options = 0` with
    `max_operands = 0` allows the words of `args` and nothing after them;
  - `under`: where the command must run: a directory or below it, `"project"` for the
    root of the turn's registered project or below it, or `"scratch"` for the
    conversation's `$SCRATCH` or below it. It is the hidden shell's directory when the
    line starts. After a `cd`, `pushd` or `popd` earlier in the line, an `allow` rule
    matches nothing. An `ask` or `deny` rule matches unless efr can prove that the
    command runs outside the directory (see "`under` after a `cd`" below);
  - `check`: a check of the words after `args` that words alone cannot express:
    `"sed_print_only"` (for `sed` only) or `"ref_names"`, as the tables above use them.

With the action `network`, a command rule lets that command reach the network. A
command rule with the action `any` lets the command run but never opens the network.
In `auto`, no rule lifts the sandbox: an allowed command still runs in it, and its
network need is a `host` exit that asks.

Your rules come after the built-in rules, so the last one of yours that matches wins.
A rule that matches only through a wrapper, the base name of a path or git's own
options is different: it can keep the effect of the rules before it or make it
stricter, but never less strict. So `deny` for `nice`, then `ask` for `git push`,
still denies `nice git push`.
Your rules are the only rules that can open a secret, and only a rule that names it
opens it: `{ class = "secrets" }`, or `under` a path at or below a secret location,
such as `{ under = "~/.ssh/config" }`. A rule for a wider resource, such as `"any"`,
`"project"` or `{ under = "~" }`, never opens a secret: `read` on `"any"` with `allow`
still denies `~/.ssh/id_ed25519`. After a rule that opened a secret, a wider rule can
only make the effect stricter, so `"any"` with `ask` asks for it again.

A rule that does not have the shape of a rule, or that names a relative path, a
program that is not one word, a check made for another program, or an action that its
resource never matches, stops the daemon at start. The error names the rule as
`permissions.rules[N]`, counted from 0. `efrd --print-config` shows your rules.

### Rules for git

Before efr compares the `args` of a rule for `git`, it skips git's own options that
come before the subcommand, in the form with `=` and in the form with a separate
word: `-C <dir>`, `-c <key>=<value>`, `--git-dir`, `--work-tree`, `--namespace`,
`--config-env`, `--attr-source`, `--shallow-file`, `--exec-path=`, `--no-pager`,
`-P`, `-p`, `--paginate`, `--bare`, `--no-replace-objects`, `--no-lazy-fetch`,
`--literal-pathspecs`, `--glob-pathspecs`, `--noglob-pathspecs`,
`--icase-pathspecs`, `--no-optional-locks` and `--no-advice`. So an `ask` or `deny`
rule with `args = ["push"]` also matches `git -C ~/p/app push origin HEAD`. An
option that efr does not know counts both ways, so the rule asks rather than misses.

An `allow` rule skips only the options that change nothing: `--no-pager`, `-P`,
`--no-optional-locks`, `--no-advice`, `--no-lazy-fetch` and the pathspec options.
`-C`, `-c` and the others can point git at another repository or make it run other
code, so `git -C ~/other status` still asks under an `allow` rule for
`git status`. A rule that names such an option in its own `args`, such as
`["-C", "/home/u/p/app", "push"]`, matches that exact form. The built-in read-only
rows follow the same rule, so `git -P log` runs as `git log` does.

For an `ask` or `deny` rule with `under`, the dir of `-C` and of `--work-tree`
counts too. A `-c alias.<name>=<value>` on the line counts as the command of the
alias. When efr cannot read the alias (a shell command with `!`, a quote, or a value
from `--config-env`), an `ask` or `deny` rule for `git` matches. An alias in your git
config is not on the line: write a rule for its name too, such as `args = ["p"]`. An
`ask` or `deny` rule also reads git behind a wrapper or by its path, such as
`env git -C ~/p/app push` or `/usr/bin/git push`. A rule for a program other than
`git`, `systemctl`, `cargo`, `docker` and `kubectl` still compares the words right
after the program.

### Rules for systemctl, cargo, docker and kubectl

An `ask` or `deny` rule for one of these programs skips the program's own options
before the subcommand, with their values, so it still matches when they come first:

| Program | Example | Matches the rule |
|---|---|---|
| `systemctl` | `systemctl --user restart x`, `systemctl -H host restart x` | `args = ["restart"]` |
| `cargo` | `cargo +nightly publish`, `cargo --locked -C crates/x publish` | `args = ["publish"]` |
| `docker` | `docker -H ssh://prod push app`, `docker --context prod push app` | `args = ["push"]` |
| `kubectl` | `kubectl -n prod delete pod web`, `kubectl --context prod delete pod web` | `args = ["delete"]` |

efr knows which options of each program take a value, such as `-H`, `--context`,
`-n` and `--kubeconfig`, and which do not, such as `--user` and `--locked`. A word
that starts with `+` is rustup's toolchain for `cargo`. An option that efr does not
know counts both as an option without a value and as one with a value in the next
word, so the rule asks or denies rather than misses. These options can set an alias
for a subcommand, so an `ask` or `deny` rule for the program matches every command
that has one: `cargo --config` with a file or with an `alias` key, and
`kubectl --kuberc`. For an `ask` or `deny` rule with `under`, the dir of
`cargo -C` counts too.

Only the options before the subcommand count. `systemctl` and `kubectl` also read
options after it, such as `kubectl delete -n prod pod web`: a rule with
`args = ["delete"]` matches that line, but a rule with `args = ["delete", "pod"]`
does not. An `allow` rule skips no option, because an option such as `-H`,
`--context` or `--kubeconfig` can point the command at another machine:
`allow systemctl restart nginx` does not allow `systemctl --user restart nginx`.

### `under` after a `cd`

A `cd` in the line changes where the commands after it run, but a `cd` can fail or
run in a pipeline, so they can also run in the directory before it. An `allow` rule
with `under` matches only before the first `cd`, `pushd` or `popd` of the line. An
`ask` or `deny` rule with `under` matches a later command too, unless efr can prove
that the command runs outside the rule's directory: the directory where the line
starts, and the target of each `cd`, `pushd` or `chdir` before the command, all lie
outside. efr can read a target that is an absolute path, `~` or below `~`, and `cd`
with no operand. efr cannot read, so the rule matches:

- a relative target, such as `cd sub` or `cd ..`: `CDPATH` can move it;
- `cd -`, a stack entry such as `cd +1`, `popd` and `pushd` with no operand;
- two operands (`cd old new`) and a pattern (`cd /tmp/w*`);
- a `cd` behind a wrapper, such as `time cd /tmp`;
- a `cd` to a variable or a substitution, such as `cd "$DIR"` (see the constructs
  above);
- a line whose start directory efr does not know.

So with `deny git push` and `under = "~/work"`, `cd sub && git push` is denied from
any directory, and `cd /tmp && git push` is denied from `~/work/app` but not from
`/srv`. efr compares the names of the directories; it does not follow a symbolic link.

### Example: allow `cargo test` in one project

```toml
[[permissions.rules]]
action = "execute"
resource = { command = { program = "cargo", args = ["test"], under = "~/p/app" } }
effect = "allow"
```

`cargo test` and `cargo test --workspace` run without approval when the hidden shell is
in `~/p/app` or below it, in every mode. In `~/p/other`, and after a `cd` in the same
line, they ask. `cargo test` builds and runs the project's own code, so allow it only
in projects whose code you trust. `under = "project"` allows it in whichever project a
turn runs in. In `auto`, the rule changes nothing: `cargo test` runs in the sandbox
anyway.

### Example: allow `systemctl restart nginx`

```toml
[[permissions.rules]]
action = "execute"
resource = { command = { program = "systemctl", args = ["restart", "nginx"], max_operands = 0 } }
effect = "allow"
```

`systemctl restart nginx` runs without approval. `max_operands = 0` stops
`systemctl restart nginx sshd` from restarting a second unit; it asks.
`sudo systemctl restart nginx` still asks outside full mode, because `sudo` always
asks there. When systemd
needs your password through polkit, the call waits for it on the hidden shell's
screen.
