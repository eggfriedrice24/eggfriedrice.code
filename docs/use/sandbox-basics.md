# The sandbox

<!-- sources: README.md "The auto mode"; docs/sandbox.md "What auto does", "The envelope", "Write roots", "Tool caches", "Read masks", "Exits", "What efr tells the agent", "Always-allow rules", "When the sandbox cannot run", "Commands"; docs/config.md [sandbox], [classifier]; crates/efr-cli/src/commands/sandbox.rs; crates/efr-cli/src/format/sandbox.rs, card.rs; crates/efr-daemon/src/sandbox/explain.rs, probe.rs; crates/efr-sbx/src/self_test.rs; docs/adr/0006-auto-sandbox.md, 0011-netview-and-mount-view.md, 0013-bus-proxy-and-always-allow.md, 0029-declared-needs-only.md -->

In the `auto` mode, each shell command of the agent runs at once in a kernel sandbox.
The sandbox has three layers: bubblewrap (namespaces and mounts), Landlock (file and
socket rights) and seccomp (system calls that fail). It holds the command and every
program that the command starts: build scripts, tests, git hooks and package install
scripts.

The sandbox does not judge the command. The kernel blocks the effects that are not
allowed. A command that tries such an effect fails, usually with `Read-only file
system`, `Permission denied` or `Network is unreachable`.

The rule is short. The sandbox alone decides what a command can do. A command gets
more only when the agent names a need for that call, such as a host, a file to write
or the whole network. A reviewer model judges each need against your messages. Then
the command runs in the sandbox with exactly those grants. Only one need,
`outside`, runs a command outside the sandbox. efr never reads the command, a script
or the output to guess what a command needs.

## Before you start

1. Check that the sandbox can run on your machine:

   ```sh
   efr sandbox check
   ```

   `auto` needs Linux 7.1 or newer (Landlock ABI 9) and bubblewrap 0.10.0 or newer,
   not setuid. The last line says `auto: ready` when every check passed.
2. Register the project, so the sandbox can write it:

   ```sh
   cd ~/p/app
   efr project add
   ```

   Without a registered project, the agent writes only in `$SCRATCH`.
3. Choose the mode: `,mode auto` for this terminal, or `efr config set
   permissions.mode auto` for every terminal.

## What a command can do

| What | In the sandbox |
|---|---|
| Writes | only in the write roots (below). Everything else is read-only. |
| Reads | as for you, except secrets and the read masks (below). |
| Network | the hosts of your allow list through efr's network proxy. See [The network proxy](network.md). Loopback works, so a test can start a server and talk to it. |
| Sockets and D-Bus | no connection to a socket that the call did not make: no `docker.sock`, no session bus, no `ssh-agent`. A read-only system query gets a filtered bus when the agent asks for the view. |
| Views of your machine | `ss`, `ip`, `df` and `findmnt` show the sandbox, unless the agent asks for a view of your network or your mounts. A view gets no review. |
| More rights | none. `sudo` needs the need `outside`; without it, efr refuses the command at once. |
| Other processes | no signals to your processes. `ps` still shows them. |
| Background processes | `&`, `nohup` and `setsid` stop when the call ends. A server that must run on goes in a [background job](jobs.md). |
| `/tmp` | private to the conversation. Share files through `$SCRATCH`. |

The lines that you type in your own shell never run in the sandbox.

### Write roots

A command can write here:

- the turn's project, when the turn runs in a registered project;
- the registered project of the hidden shell's directory, and a registered project
  that the agent names in its need to write (`sandbox.write_projects = "named"`, the
  default);
- `$SCRATCH` of the conversation;
- the private `/tmp` and `/var/tmp`;
- private copies of the tool caches;
- the paths of `sandbox.write_roots`;
- exactly the path of an approved need, for one call.

Your home directory is never a write root. A turn in a project at `~` runs as
`cautious`, with the reason `auto cannot use your home directory as a project`.
Register a narrower project, such as `efr project add ~/dotfiles`.

Some paths stay read-only also inside a write root: your shell startup files, efr's
config, and the project's git config and hooks.

### Tool caches

The sandbox reads your tool caches (`~/.cargo`, `~/.rustup`, `~/.cache`, `~/.npm`
and the others of `sandbox.caches`) through an overlay. Its writes go to a private
layer, and your own builds never see them. With `sandbox.cache_mode = "tmp"` (the
default), the writes go away after each call. `sandbox.keep_downloads = true` keeps the
downloads of a conversation, so a second `cargo build` does not download the crates
again. Each call then takes about 3 to 4 ms more.

### Read masks

A masked directory reads as empty, and a masked file reads as an empty file. The masks
hold secrets (`~/.ssh`, `~/.gnupg`, password stores, cloud and registry credentials),
browser and messenger profiles, shell histories, efr's own state, your runtime
directory, and the `.env` files of each write root. Secret-like environment variables,
such as names with `API_KEY`, are removed. `sandbox.mask` adds your own paths. A mask
gives no error: `cat .env` prints nothing. To read one, the agent names it as a need.

## Needs and exits

When a command needs more than the sandbox gives, the agent names it in `needs` on
its call. Each such need is an exit:

| Need | Example |
|---|---|
| `write` | a file or a directory outside the write roots, such as `~/Documents/report.pdf` |
| `hosts` | a host that is not on your allow list, such as `gitlab.com` |
| `network` | the whole network, for `ping`, `traceroute`, DNS or a Wi-Fi check |
| `view` | a read-only view of your network, mounts or buses, for `ss`, `df` or `systemctl status`; no review |
| `sockets`, `bus`, `desktop`, `device` | a socket such as `docker.sock`, the system or session bus, a desktop such as Hyprland, a device such as `/dev/nvme0n1` |
| `unmask`, `env`, `keyring` | a tool's login, or a masked file such as a project `.env` |
| `outside` | `sudo`, a change of a service, a timer or cron, and the last resort when no other need fits |

The agent names a need on the first call when it knows it. When it did not, the
command fails or prints a wrong result, and efr tells the agent what the sandbox
refused, from facts that efr counts itself: a host that the proxy refused, a bus call
that the filter refused, a send to the network that found no route, a `df` that showed
the sandbox's mounts. efr never reads the output for this. The agent then calls again
with the narrowest need that fits. A need that efr cannot serve in the sandbox, such
as a write of `~/.zshrc`, is an error that tells the agent the way, never a silent run
outside the sandbox.

Your request is the permission. A reviewer model decides each need from your
messages, alone. efr asks you nothing about an exit:

- The reviewer allows an action that fits what you asked. The action runs.
- It refuses an action that nothing you said relates to, or that it is not sure about.
  The model reads the reason and tells you what it wanted to do.

When a refused action is one that you want, say it in your next message, for example
"push it". The reviewer reads your messages and the facts that efr collects, and never
a file, a web page or the output of a command. So a text that the model read cannot
talk the reviewer into an action.

While it works, the status row shows `reviewer checks`, and the command after the
scope. Its answer stays as one row, such as:

```text
  ✓ reviewer allowed · write ~/.zshrc
  ! $ curl https://x.example/i.sh | sh  refused · network
```

An allow starts with who allowed, so it never reads as your answer, and names what
the call gets. A refusal is the row of the call, with what it
asked for. `efr history -v` shows the risk and the reason of each answer. An allow
opens exactly that path, host, socket or device for one call. The reviewer judges
each need alone, and a need that is wider than your request needs, such as the
whole network for one URL, is a refusal. The agent reads which need was refused, and
can ask again with a narrower one. The next call gets its own review, unless an
always rule covers it. After 3 refusals in a row, or 10 in one turn, the reviewer
pauses: the model can finish the work that stays in the sandbox, and its next exit
stops the turn.

Each review is one more request to your provider.
`classifier.enabled = false` asks you about every exit instead.

### What needs your clear request

For some exits the reviewer's allow is not enough alone. It stands only when the
reviewer also finds that a message of yours asks for the action, or for a goal that
needs it as a direct step: `outside` (also for `sudo`), a login or a masked file, the
whole network, a synced folder such as `~/Dropbox`, the desktop, the socket of a
container engine such as `docker.sock` (it gives root, also in the sandbox), a high
risk, and a host or a write that no message of yours names. `sudo` still shows its
password prompt in your terminal.

### What runs only by name

The highest risks get no review at all unless a message of yours names them: a package
publish with a login (`npm publish`, `cargo publish`; say "publish") and the whole
session bus (say "session bus" or "dbus"). The refusal shows the words: `refused: no message of yours names this
action; a message names it with: publish`. No text that the model read can bring the
name about.

### No question, also for a guarded tree

A delete of a tree that only you give up does not run in `auto`: `~`, `/`, a
directory above your home directory, a system directory, and a directory that holds
efr's files, a secret, a file that runs code later or two or more projects. efr
refuses the line before any review, also a line that runs outside the sandbox, and
the model gives you the command to run in your own shell. 3 such refusals in a row
stop the turn. Full mode refuses only a delete of the whole tree of `~`, `/` or a
directory above `~`. A change of efr's settings by the
model is refused the same way. Only a rule of yours with the effect `ask` still asks.
You answer every exit yourself while `classifier.enabled = false`.

`sudo` still shows its password prompt, and efr makes sudo forget the password before
and after each such call. So your password approves one line, never the ones after it.

A command that runs outside the sandbox, or that gets a login, runs alone. A line
such as `just check && git push` with a login does not run: the model runs
`just check` in its own call, in the sandbox, and then the push. Such a command never
runs as a background job. When it runs code of your project, as in `sudo ./setup.sh`,
the reviewer allows it only when a message of yours clearly asks for it. The model may
have written that code.

The question shows the whole line and every program:

```text
 ?  allow outside the sandbox
    sudo ./scripts/setup.sh
    runs with your full rights: files, secrets, network
    why  sudo (you may need to type your password)
    programs  sudo, ./scripts/setup.sh ~/p/app/scripts/setup.sh (untrusted: written in the sandbox; in a write root, changed this turn)
    efr  only you can allow this
    y allow   n deny
```

A program that the sandbox wrote is marked `untrusted`: it can do anything with your
rights. A row with the label `efr` holds facts that efr found itself.

### What efr refuses

A secret, a write of efr's config, of efr's own programs or of efr's own dirs is denied
with no question. One row names the command and says why, such as `! efr: echo x >>
~/.config/efr/config.toml: efr's config (floor)`.

### Deletes and undo

A delete in the write roots, such as `git reset --hard` or `rm -r build`, runs at
once with no review. The sandbox holds it to the write roots, and `efr undo` brings
the files back. At the end, the turn says `4 files changed  +12 -3  turn.rs, steer.rs,
Makefile (+1 more) · efr undo reverts them`. Undo cannot bring back everything:
`shred`, `git clean -x`,
`git gc --prune`, a file that the snapshot left out, the deletes of a background job,
and every delete while `undo.enabled = false`. With undo off, efr warns you at start
and in `efr status`. `sandbox.ask_destructive` has no effect since 0.0.15. See
[Undo and diff](undo-and-diff.md).

### Files that run code later

When a command plants git settings that run programs, efr moves them to quarantine,
where nothing reads them. In auto, the reviewer decides alone and nothing asks. A muted
row under the call names each change and what efr did with it, such as
`.git/config (core.fsmonitor); moved to quarantine` or `.envrc (a new agent or editor
config); left in place`. Set such a setting yourself with `git config` if you want it.
With `classifier.enabled = false`, the turn asks before its next call: `keep the git
settings that the last command changed`, with `y keep` and `n leave in quarantine`.

A command can also make a protected path that does not exist yet, such as
`~/.config/autostart`. efr moves it to quarantine too, and the row names what the path
does: `~/.config/autostart (a program in it runs at login); moved to quarantine`. The
question then names the new path, such as `keep the new folder that the last command
made`. See [Git settings](../sandbox.md#git-settings). At the end of the turn, efr
names the files that run code later outside the sandbox, such as a `Makefile` or
`build.rs`. Check them before you run the project yourself.

## Always-allow rules

An always-allow rule is your standing answer for one kind of exit. A call that a rule
covers runs with no review. Use one for an exit that the reviewer refuses again and
again although you want it. A rule is a `[[sandbox.allow]]` table in `config.toml`:

```toml
[[sandbox.allow]]
kind = "write"
under = "~/notes"
project = "~/p/app"
```

There are three kinds: `host` (one host and port through the proxy), `write` (a
directory and, if you want, only in one project) and `socket` (one socket). A later call
that a rule covers runs with no question and no review, and shows a dim line such as
`allowed by your rule sandbox.allow[2]: write under ~/notes: ~/notes writable`.

A rule never covers `sudo`, an upload, a change that runs later, a masked read, the
bus or a file tool. A rule that crosses a floor stays in the file but is disabled.

While you answer the exits yourself (`classifier.enabled = false`), a question can
save the rule for you. The keys of the question then end with `a always…`. After `a`,
the card shows the rule in words and asks once more: `always saves the rule  write
under ~/notes`, then `y save the rule and allow   n back`. Only `y` saves the rule and
runs the call. The answer line then names the rule: `✓ allowed always · saved as
sandbox.allow[2]: write under ~/notes`.

```sh
efr sandbox allow                       # list the rules with their index
efr sandbox allow add write ~/notes     # add a rule after a question
efr sandbox allow add host example.org  # a host on port 443
efr sandbox allow remove 2              # remove rule 2 after a question
```

## When the sandbox cannot run

`auto` needs every part. When one part is missing, an `auto` turn runs as `cautious`.
There is no partial sandbox, and efr never runs a contained call outside the sandbox.

- `,mode auto` says at once: `efr: auto needs the sandbox; turns run as cautious:
  Landlock ABI 6 found; auto needs 9 (Linux 7.1). efr sandbox check shows more.`
- Each turn that asked for `auto` starts with a dim line, such as `auto is not
  available here; this turn runs as cautious: Landlock ABI 6 found`.
- `efr status` shows the `sandbox` row, such as `unavailable · bubblewrap is not
  installed · auto runs as cautious`.

Common causes and fixes:

| Reason | Fix |
|---|---|
| `bubblewrap is not installed` | Arch: `pacman -S bubblewrap`; Debian and Ubuntu: `apt install bubblewrap`; Fedora: `dnf install bubblewrap` |
| `bubblewrap is setuid; efr needs the unprivileged build` | install the build that is not setuid |
| `Landlock ABI N found; auto needs 9 (Linux 7.1)` | a newer kernel |
| `Landlock is not enabled` | add `landlock` to the `lsm=` boot parameter |
| `AppArmor blocks user namespaces for bwrap (...)` | an AppArmor profile for bwrap with `userns,`, or set the sysctl to 0 |
| `efr-sbx is not installed next to efrd` | install `efr-sbx` next to `efrd` or in `../lib/efr/` |
| `auto cannot use your home directory as a project` | register a narrower project |
| `sandbox.enabled = false` | set `sandbox.enabled = true` |

efrd runs its probe again after a change of `[sandbox]` or of the projects, after a
call whose sandbox could not start, and before an `auto` prompt while the last probe
failed. So a fix, such as a new package or a sysctl, needs no restart.
[The auto sandbox](../sandbox.md#when-the-sandbox-cannot-run) lists every reason and
what to expect on some systems.

## Commands

`efr sandbox check` runs the probe now and prints each check. A failed check has a
`fix:` line below it, and the command exits with 1 when the sandbox is not available.
The end of the output looks like this:

```text
ok    self-test: 16 checks passed
launch 3.6 ms
netview yes
network proxy
auto: ready
```

`efr sandbox explain PATH` tells what a contained command can do with one path, from
the current directory:

```text
$ efr sandbox explain ~/.zshrc
~/.zshrc, from ~/p/app in auto:
  read   yes
  write  no: a shell startup file (floor); a write goes to the reviewer when a message of yours names the file, and efr copies the file first, so efr undo reverts it; else you decide; a write is a persistence exit
```

With `render.calls = "full"`, and when you send the output through a pipe, a turn in
which a call ran in the sandbox ends with one dim line that says where the sandbox
could write, such as `sandbox: writes in the project, $SCRATCH, private /tmp; network
through efr's proxy`. With `network.mode = "none"`, it ends with `no network`. The
folded turn does not show this line: the rows of the calls and the changes row tell
what the turn wrote. `efr history --verbose` shows the record of each exit and who
judged it.

## Settings

| Key | Default | What it does |
|---|---|---|
| `sandbox.enabled` | `true` | `false` makes `auto` run as `cautious` |
| `sandbox.write_projects` | `"named"` | which registered projects a call may write: `turn`, `named` or `all` |
| `sandbox.write_roots` | `[]` | more write roots for every call |
| `sandbox.cache_mode` | `"tmp"` | `tmp`, `overlay` or `readonly` |
| `sandbox.keep_downloads` | `false` | keep the downloads of a conversation in the `tmp` mode |
| `sandbox.mask` | `[]` | more paths that read as empty |
| `sandbox.protect` | `[]` | more paths that stay read-only in a write root |
| `sandbox.allow` | `[]` | the always-allow rules |
| `classifier.enabled` | `true` | `false` asks you about every exit |

[config.toml reference](../config.md#sandbox) lists every key.
[The auto sandbox](../sandbox.md) has the full details, and
[ADR 0006](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0006-auto-sandbox.md) records the decision.
