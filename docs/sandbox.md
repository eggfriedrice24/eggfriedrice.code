# The auto sandbox

In the `auto` mode, each shell command of the model runs in a kernel sandbox, and the
sandbox alone decides what the command can do. A command gets more only for a need
that the model names for that call. A reviewer model judges each need alone, from what
you asked: the command then runs in the sandbox with exactly those grants, or the
model reads why it does not. Only `needs.outside` leaves the sandbox. efr never reads
the line, a script or the output to find a need. efr asks you nothing about an exit,
with one exception: a delete of a tree such as your home directory (see "Exits").
This file tells what the sandbox allows, what it blocks, who decides an exit,
what happens when the sandbox cannot run, and the limits that stay. [`docs/permissions.md`](permissions.md) has the rules
of the engine. [`docs/adr/0006-auto-sandbox.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0006-auto-sandbox.md) records the
decision for the sandbox, [`docs/adr/0023-reviewer-decides-alone.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0023-reviewer-decides-alone.md) the decision that the
reviewer decides each exit alone, and [`docs/adr/0029-declared-needs-only.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0029-declared-needs-only.md)
the decision that a call gets only what the model declares.

## What auto does

- A shell command of the model runs in the sandbox. Every program that it starts runs
  there too: build scripts, tests, git hooks and package install scripts.
- The sandbox does not judge the command. The kernel blocks the effects that are not
  allowed. A command that tries such an effect fails, usually with `Read-only file
  system`, `Permission denied` or `Network is unreachable`.
- efr does not read the command line to find what it needs. When a command, a script
  or a job needs more than the sandbox gives, such as a host, a write outside the
  write roots, the whole network or `sudo`, the model names it in the shell tool's
  `needs`, best on the first call. Each need is an exit. A reviewer model decides it
  from your messages, and efr asks you nothing (see "Exits"). When the reviewer
  refuses an action that you want, say so in your next message: your request is the
  permission.
- When the sandbox refuses a command something, efr tells the model from facts that
  its own parts counted: the proxy's log, the bus filter's log, the kernel's count of
  sends that found no route, and the exit code (see "What efr tells the agent"). The
  model then calls again with the narrowest need that fits: a write grant for one
  file, one host, and `outside` only when nothing narrower fits.
- Only `needs.outside` runs a command outside the sandbox: alone in its call, never
  as a job. A need that efr cannot serve in the sandbox is an error that names the
  way, never a silent run outside.
- Reads work as they do for you, except for secrets. So `journalctl` shows in the
  sandbox the journal that you can read, with no grant.
- Read-only views of your machine need `needs.view`, with no review: `network` for
  `ss` and `ip`, `mounts` for `df` and `findmnt`, `system_bus` and `session_bus` for
  `hostnamectl`, `systemctl --failed` and `loginctl list-sessions`. A bus view goes
  only through efr's bus filter, which lets through only read methods (see "The bus
  filter").
- An always-allow rule runs an exit with no review (see "Always-allow rules"). You
  write one as a `[[sandbox.allow]]` table in `config.toml`, or, while you answer the
  exits yourself (`classifier.enabled = false`), with an `a` (always) answer at a
  question.
- `read_file`, `write_file`, `edit` and `apply_patch` run in efrd, not in the sandbox.
  In `auto` they follow the rules of `cautious`, plus exits: a read of a sandbox mask,
  a write outside the project and `$SCRATCH`, and a write to a floor path are exits,
  as for a shell command.
- The lines that you type in your own shell never run in the sandbox.
- A turn from the phone runs in `auto` only when the phone asks for `auto`. The app
  asks for `auto` only while its Face ID unlock is on. A phone prompt that names no mode runs as
  `cautious`, also when your default is `auto`. A phone never runs in full mode.
- `nested_shell` is not available in `auto`, because no shell outlives a contained
  call. `sudo` needs `needs.outside`, and `ssh` needs its host and its login.

## The envelope

The sandbox has three layers: bubblewrap (namespaces and mounts), Landlock (ABI 9 or
higher, file and socket rights) and seccomp (a list of system calls that fail).

| What | In the sandbox |
|---|---|
| Writes | only in the write roots (below). Everything else is read-only. |
| Secrets | the paths of the read masks read as empty. Secret-like environment variables are removed. |
| Network | with `network.mode = "proxy"`, only the hosts of your allow list, through efr's network proxy: the package registries and GitHub by default (see "The network proxy"). With `network.mode = "none"`, none. Loopback works in both modes, so a test can start a server and talk to it. A server in a background job is reachable on the same port of your `127.0.0.1`, and a later contained call of the same conversation reaches it on its own `127.0.0.1` and `::1` with no question (see "Ports of a job"). A call that names `needs.view network`, such as for `ss -tln`, runs with the host's network view instead, with no network socket (see "The host's network view"). A send to any other address fails with `Network is unreachable`, and efr counts it (see "What efr tells the agent"). |
| Sockets and D-Bus | no connection to a socket that the call did not make: no `docker.sock`, no session bus, no system bus, no `ssh-agent`, no desktop sockets. A call that names a bus view gets a filtered bus (see "The bus filter"). An approved need opens one socket for one call (see "Desktop sockets"); a socket grant never opens a bus or a desktop socket, also through a link. |
| More rights | none. `sudo` fails with `The "no new privileges" flag is set`. No new user namespaces. |
| Other processes | no signals to your processes; no `/proc/<pid>/environ`, `fd` or `root` of them. `ps` still shows them. |
| Your terminal | the call keeps its terminal. It cannot type into your shell (`TIOCSTI` fails), and efr does not apply its terminal marks. efr never types an answer that may be a password into it (see "Input in the sandbox"). |
| Background processes | `&`, `nohup` and `setsid` stop when the call ends. Start a server and its test in one command, or start the server as a background job (see "Background jobs"): efr forwards its port to your machine. |
| `/tmp` | private to the conversation; you do not see it. Share files through `$SCRATCH`. |
| `$SCRATCH` | set to the conversation's scratch dir in every call: contained, in the exit child and in a background job. In the sandbox, a command that sets `SCRATCH` itself keeps its own value for that call only: the next contained call gets the scratch dir again. In the exit child the variable is read-only, so a line outside the sandbox cannot change it. |
| `$SCRATCH/attachments` | the copies of the files that you attach to a prompt, as `<id>-<name>`, with the bytes of each file when you sent it. Every contained call can read the dir and cannot write it: efrd makes the dir before each call, and moves aside an entry of that name that it did not make. efr takes no snapshot of `$SCRATCH`, so undo leaves the dir out. In a mode with no sandbox, a command can change a copy or add an entry. That does not change an image or a PDF that a model reads as content, because efrd sends its own copy from its data dir. For a text file or each other file, the model reads a file: your file for an `@path`, the copy for a paste or a file from the phone. So in a mode with no sandbox, such an attachment is only as safe as this dir. efrd never follows a link in the dir. |

Some tools show the sandbox's view: `tty` prints `/dev/console`, and `$$` differs from
`/proc/self`. `df`, `findmnt`, `ss` and `ip` show the sandbox's own mounts and network,
unless the model names `needs.view` (see "The host's network view and mounts").

## Write roots

| Root | When |
|---|---|
| the turn's project | when the turn runs in a registered project |
| registered projects of the call | per call: the project of the hidden shell's directory at the start of the call, and a project that `needs.write` names (`sandbox.write_projects = "named"`, the default). efr does not read the line for them, so `cd ~/p/b && make` fails first: the model runs `cd` in its own call, or names the project |
| the git dir and the common dir of a worktree or submodule project | from the record that efrd makes when you register the project |
| `$SCRATCH` of the conversation | always |
| the private `/tmp` and `/var/tmp` | always |
| private tool caches | each cache of `sandbox.caches` that exists, as an overlay |
| `sandbox.write_roots` | always; floors still apply |
| a grant | exactly the bind of an approved `needs.write`, for one call |

- Your home directory is never a write root. A turn in a project at `~` runs as
  `cautious`, with the reason "auto cannot use your home directory as a project".
  Register a narrower project instead, such as `efr project add ~/dotfiles`.
- Write roots never come from git output, from terminal marks, or from files that the
  sandbox can write.
- A registered project counts from the next call. No restart is necessary.
- For a worktree or a submodule, `.git` is a file. efrd reads it when you run
  `efr project add` and keeps the paths. When the file changes later, calls run
  without the git dir roots, and the tool result says: run `efr project add` again.

## Tool caches

The sandbox reads your caches (`~/.cargo`, `~/.rustup`, `~/.cache`, `~/.npm` and the
others of `sandbox.caches`) through an overlay. Its writes go to a private layer.
Your own builds never see them. `bin/`, `config.toml` and `env` of `~/.cargo` and
`settings.toml` of `~/.rustup` stay read-only.

`sandbox.cache_mode` selects the mode: `tmp` (the default: writes go away after each
call), `overlay` (writes stay in a layer of the conversation) or `readonly`. `tmp` is
the default because the `overlay` mode failed the launch gate of phase 1: with all
the cache overlays, a call cost more than 10 ms at p95. The kernel writes an
`overlay` layer to the disk at the end of each call, and that costs time. efrd
deletes the layers of a conversation after `sandbox.cache_days` days without a call,
and the oldest layers first when all layers pass `sandbox.cache_max_gib`. Bin
directories on your `PATH` are never an overlay; they stay read-only. A cache inside
another cache (`~/.cache/pip` and `~/.cache`, or `~/.cargo` as a link into `~/.cache`)
gets no overlay of its own: the outer overlay holds it, and its read-only paths still
apply. The order of `sandbox.caches` does not change this.

`sandbox.keep_downloads` (default `false`) keeps the downloads of a conversation in the
`tmp` mode: the download caches (`~/.cargo`, `~/go/pkg/mod`, `~/.npm`,
`~/.bun/install/cache` and `~/.local/share/pnpm/store`) keep the private layer of the
conversation, as in the `overlay` mode, and the other caches stay `tmp`. So with the
proxy, a second `cargo build` in the conversation does not download the crates again.
Your own caches do not change. It is off by default because it failed the launch gate:
the kernel syncs the upper layer to the disk at the end of each call, and a call then
costs about 3 to 4 ms more (about 12 ms at p95, against the gate of 10 ms). The kept
caches share the layer lock of the conversation (below) and the clean-up of
`sandbox.cache_days` and `sandbox.cache_max_gib`. The key does not loosen the sandbox:
it keeps a private layer and opens nothing of your machine.

efr mounts the cache overlays itself, not bubblewrap, because bubblewrap cannot set
the options of an overlay:

1. bubblewrap makes the sandbox with every mask and every read-only path, but with no
   overlay. Then the call waits. bubblewrap starts in `/`, not in the start dir of the
   call, so no process of bubblewrap keeps a directory below an overlay.
2. The helper `efr-sbx layers` enters the namespaces of the call. It mounts each
   overlay with `index=off` and `xino=off`, and it moves the masks and read-only paths
   inside the cache onto the overlay, so they still apply.
3. The call starts. When the helper fails, the call does not run, and the model gets
   the reason.

With these options the kernel logs nothing for an overlay. Without them, the kernel
logged two lines for each cache in each call, and an upper layer stayed busy for some
milliseconds after a call, so the next call of the conversation could fail to start.

There is a trade-off. With `index=on`, the kernel refuses a second overlay on an upper
layer that an overlay uses already. With `index=off`, it does not check this, and two
overlays on one upper layer give undefined results. So in the `overlay` mode each call
locks the layer dir of its conversation (`flock` on `$SBX/cache`) before bubblewrap
starts. It keeps the lock until its overlays are gone. A second call of the same
conversation waits for the lock. When the lock stays held for 5 seconds, the call does
not run, and the model gets the reason. The `tmp` mode needs no lock: each call has
its own layers.

**Deletes that reach the real cache.** A delete in a cache overlay deletes only in the
private layer, so `go clean -cache` or "free some disk space" would free nothing. So
after a contained call, the launcher lists the files and dirs that the call deleted
in each cache layer (the whiteouts of the layer, at most 4096 paths and 256 KiB of
names). Each list is an exit (`write`, from the source `cache_delete`) that the
reviewer decides; it needs no message that names the paths, because the tool can fill
its cache again. After an allow, efrd checks each path again against its own caches,
the pins, the masks and the secrets, and deletes the paths in your real cache. One bad
path refuses the whole list. The call then shows the freed space, such as `freed 1.2
GB in ~/.cache/go-build (12 paths)`. efr never deletes below a pin (`~/.cargo/bin`,
the cargo config, `~/.rustup/settings.toml`), a mask or a secret. A refused list stays
private, the model reads so, and efr does not raise the same paths again in the
conversation. A dir that the call deleted and made again, a name that is not UTF-8
and the paths over the limits only count; efr does not delete them.

## Read masks

A masked directory reads as empty, and a masked file reads as an empty file that a
call cannot write. A project `.env` file is the one exception: it reads as one comment
line of efr, which a call cannot write either:

```
# efr: the sandbox hides the content of this file. To read it, call shell with needs.unmask and this path.
```

So `ls -l` shows a size that is not 0, and the model does not report the file as
empty. A dotenv reader gets a comment and no variable. A script that splits the file
with no comment handling, such as `export $(cat .env | xargs)`, now fails where it got
nothing before. A mask covers the real target of a link too.

| Group | Paths |
|---|---|
| secrets | the engine's secret paths: `~/.ssh`, `~/.gnupg`, password stores, `~/.netrc`, cloud and registry credentials, and `permissions.secret_paths` |
| more credential stores | `~/.aws`, `~/.kube`, `~/.docker`, `~/.codex`, password managers and other token files |
| browser and messenger profiles | Firefox, Chromium, Chrome, Brave, Signal, Slack, Discord and others |
| shell histories | `~/.zsh_history`, `$HISTFILE`, `~/.bash_history` and others |
| efr's own state | efr's data, state and runtime roots; only the conversation's `$SCRATCH` comes back |
| your runtime directory | `$XDG_RUNTIME_DIR`: every socket and the session bus |
| project `.env` files | `.env` and `.env.*` in each write root, to depth 3 (`sandbox.mask_globs`); not `.env.example`, `.env.sample` or `.env.template`. Each file of `sandbox.mask_globs`, also a name that you add, reads as one comment line of efr, which says that the sandbox hides it |
| your additions | `sandbox.mask` |

A mask reads with no error, also in a script. To read one, the model names
it in `needs.unmask`, which is a `masked_read` exit. The reviewer allows it only with
your clear request, because the content then goes to the model provider. efr's own secrets (its
keys in `secrets/`), the system's secrets and the secret entries of `/proc` never
open. Every other secret is the login of a tool; see "Logins".

An unmask opens exactly the hidden path that it names. A folder above a hidden path,
such as `~/.config/gh` above gh's `hosts.yml`, is not hidden itself, so its unmask would
open nothing. efr refuses such a need with an error that names the hidden paths in the
folder (at most 4), and the model names each one that the command needs.

## Logins

The sandbox hides every login of a tool: its token file, `~/.ssh`, an agent's socket,
a token variable and the keyring. A command that logs in, such as `git push`,
`gh pr create` or `cargo publish`, still runs in the sandbox. It gets the login that it
needs as a grant for that one call, and only when the reviewer finds that you asked for
the action.

efr does not know which login a tool uses. The model names it in `needs`:

| Member | What it opens for the call |
|---|---|
| `unmask` | a credential file or dir, such as a tool's token file or `~/.ssh`; gh needs `~/.config/gh/hosts.yml`, with `keyring` for its token and `hosts api.github.com` |
| `sockets` | an agent's socket, such as `$SSH_AUTH_SOCK`; the call keeps the variable that names it |
| `env` | a variable that the sandbox removes as secret-like, such as a tool's token |
| `keyring` | the Secret Service on the call's filtered session bus; the call can read every unlocked entry |
| `hosts` | the host of the upload, when the proxy does not list it; for ssh, the host with its ssh port, such as `github.com:22`, which the proxy carries as one tunnel to that host and port |

A path of `needs` may start with a variable, such as `$SSH_AUTH_SOCK` or
`${XDG_RUNTIME_DIR}/app.sock`. The sandbox removes such variables, so the model cannot
read them. efr fills in the value from the hidden shell, but only a value that is an
absolute path, of a name that does not look like a secret. With no such value the path
names nothing, and the model reads why.

- Only you, or the reviewer when you asked for the action, approve a login. The
  question says what the grant opens.
- A line that gets a login must be one command, as a line that runs outside the
  sandbox: in `just check && git push` the build would see the login. efr refuses such
  a line with no question, and the model splits it.
- No grant opens efr's own names: `EFR_*`, and `OPENAI_API_KEY` and `ANTHROPIC_API_KEY`,
  from which `efr login` reads efr's keys.
- The keyring needs the bus filter (`xdg-dbus-proxy`). With no filter, the call runs
  without the keyring, and the output says so.
- A file tool never reads a login. Only a shell call gets one.

In the sandbox, a file that root owns shows as owned by `nobody`, because no
unprivileged sandbox can map root. ssh refuses an included config file that neither
root nor you own, so efrd copies each root-owned file of `/etc/ssh/ssh_config.d` into
the call's dir and binds the copy, with the same bytes, read-only over the real file.
The copy goes with the call's dir when the call ends.

Under the proxy, efrd also copies `/etc/ssh/ssh_config` and adds one block at its end:

```
# efr: in the sandbox, ssh reaches a host only through the proxy of efr.
Host *
    ProxyCommand <efr-sbx in the call> connect %h %p
```

So `ssh`, `scp`, `sftp`, `rsync` and git over ssh in the call reach their host through
`efr-sbx connect`, the bridge and the proxy, which lets the tunnel through only to a
host and port of a grant. ssh takes the first value of an option, so a `ProxyCommand`
or a `ProxyJump` of your own config or of a drop-in file wins, and it fails in the
sandbox. A client that does not read the ssh config, such as libssh2 in cargo,
paramiko or a Go program, does not use the tunnel. A call with the whole network, and a
machine with no `/etc/ssh/ssh_config`, get no block.

A login opens more than the one action: every program of the call can use it, such as
a git hook of the repository or the build of a publish, and with an ssh host the call
reaches that host on its port. That is narrower than before, when the whole line ran
outside the sandbox with all your rights.

## The floor

A floor path stays read-only, also inside a write root and after a grant. A mask wins
over a floor at the same path.

| Floor | Paths |
|---|---|
| efr's config | the config directory and every link target in it |
| shell startup | `.zshenv`, `.zprofile`, `.zshrc`, `.zlogin`, `.zlogout` (also in `$ZDOTDIR`), `.bashrc`, `.bash_profile`, `.profile`, the fish config, `environment.d`, `.pam_environment`, `.xprofile`, `.xinitrc` |
| autostart and services | `~/.config/systemd`, `~/.config/autostart`, `~/.local/share/systemd`, `~/.local/share/applications`, the Hyprland, sway and i3 configs |
| programs on `PATH` | each directory of the hidden shell's `PATH` that lies in a write root |
| tool configs that run code | `~/.gitconfig`, `~/.config/git`, `~/.cargo/config.toml`, `~/.cargo/bin`, `~/.local/bin`, `~/.config/nvim`, `~/.vimrc`, `~/.config/direnv` |
| dotfile link targets | the target of each link in `~`, `~/.config` and `~/.local/bin` that lies in a write root |
| efr itself | `efrd`, `efr`, `efr-sbx` and its copy in `$XDG_RUNTIME_DIR/efr/bin`; efr's own dirs `$XDG_RUNTIME_DIR/efr`, `~/.local/state/efr` and `~/.local/share/efr` except `$SCRATCH` and efr's trash. A write there is a `config` exit: denied in every mode |
| the git surface | below |
| agent and editor configs in each write root | `.mcp.json`, `.claude/`, `.codex/`, `.agents/`, `.cursor/`, `.opencode/`, `opencode.json`, `opencode.jsonc`, `.vscode/`, `.envrc`, `.direnv/`, `.efr/` |
| your additions | `sandbox.protect` |

A shell call never writes a floor path: `needs.write` of such a path is an error that
names `write_file`, `edit` and `needs.outside` (see "Exits"), and a script meets the
read-only floor. A write of a floor path through `write_file`, `edit` or
`apply_patch` is a `persistence` exit, which efrd runs after a review, and the
reviewer reads the new text. A unit, a timer, a cron entry or linger needs
`needs.outside`, and the reviewer needs a message of yours that names it. For a floor
FILE of the built-in groups above (shell startup,
autostart and services, programs on `PATH`, tool configs, dotfile link targets, agent
and editor configs), the reviewer decides when a message of yours names the file,
such as "add an alias to my zshrc" or "change the gap in my hyprland config". A
program on `PATH`, a unit, a desktop entry and an agent or editor config have common
names, so their bare name names nothing: write the path (`~/.local/bin/git`), the name
with its suffix (`backup.service`, `tasks.json`) or, for a unit, "the backup unit". A
path names a file only as whole parts of the path: `bin/git` does not name
`src/bin/github.rs`. A link target takes the group and the names of its link. A
`write_file`, `edit` or `apply_patch` of `~/.zshrc` that links into a dotfiles dir also
writes the real file there; it takes the names of the link too, so "my zshrc" names
both, also when the dotfiles dir is no registered project. Before the write, efr copies the
file into its home store (below). The reviewer allows a dir, a link, the git surface
and `sandbox.protect`, and a floor file that no message of yours names, only with your
clear request ("Exits").

A floor that does not exist yet cannot be read-only. So the launcher checks each such
floor that a call can write: in a project, or below a write grant such as `~/.config`
for a missing `~/.config/autostart`. When the call makes it, the launcher moves it to
quarantine after the call, as a planted git setting ("Git settings"). The row under
the call names the path, what it does and `moved to quarantine`, such as
`~/.config/autostart (a program in it runs at login); moved to quarantine`, and the
model reads the path. efrd takes the words from the kind of the floor in the spec of
the call, which a contained call cannot change, and the launcher says whether the path
is a directory:

| Kind of floor | Words |
|---|---|
| autostart and services | `a program in it runs at login` |
| shell startup | `your shell runs it at each start` |
| a dir on `PATH` | `programs in it are on your PATH` |
| tool configs | `a tool runs code from it` |
| any other kind, or an efrd before 0.0.17 | `a new protected path` |

A missing floor of the git surface or an agent or editor config has its own rule
there. A job's check while it runs and at its end does the same, and the row of the
job's end names the path: `■ job j3 stopped: it made ~/.config/autostart
(quarantined) · ./install.sh`. The check while it runs comes every 5 minutes. A job
that ended before it gets the path from the check at its end, on the row of its end:
`✓ job j1 ended after 0s · it made ~/.config/autostart (quarantined) · mkdir
~/.config/autostart`.

A change of a unit link, a crontab or linger has no named route and no undo since
0.0.15. `systemctl --user enable`, `crontab`, `at` and `loginctl enable-linger` run
only with `needs.outside`, and `efr undo` does not take them back. An undo entry of
such a change from an earlier release still works for one release.

**Copies before a write outside the roots.** In `auto`, before efrd runs an approved
write outside the project and `$SCRATCH`, it copies each file that the call can change
into its home store, `~/.local/share/efr/snapshots/home.git`. This is so for a write
grant of `needs.write`, `write_file`, `edit` and `apply_patch`, a floor file edit, and
a delete in a real tool cache. efr does not read an `outside` line for its paths, so
such a line gets no copy. It happens for every approver: the reviewer or you. After the call,
efrd records the state after the call too, so `efr undo` can tell a later change of
yours from the call's change.

- efrd reads each file through its own file access, with `RESOLVE_NO_SYMLINKS` and
  `O_NOFOLLOW`, and streams the bytes into the store. git never reads a home path. A
  link stays a link, and the real file behind it gets its own copy.
- A write grant that opens the whole parent dir of a file (the normal case for a file
  that exists) can change any file there. efrd copies the dir too, while it holds at
  most `snapshot.home_max_files` files (2000) and `snapshot.home_max_mib` MiB (256).
  After the call it lists the dir again, and a new file in it is "missing" before.
  Over the limits it copies the target only, and the turn says `not covered: <dir>
  (over the copy limits)`. A file in the dir that no copy holds, such as a file over
  16 MiB, shows only when the call changed it.
- A copy holds at most 16 MiB per file. efrd never copies a mask or a secret. A masked
  file that a message of yours names, such as `~/.aws/config`, runs with no copy, and
  the turn says `changed ~/.aws/config · efr undo cannot revert it (masked)`.
- A copy leaves a `.git` out, unread, as a snapshot leaves a nested repository out.
  A change in a dir that holds a git repository, such as `~/notes`, runs, and
  `efr undo` reverts the files of the dir. The turn says that it does not cover
  `~/notes/.git` (no copy). A floor file in a git dir does not run.
- When the call made a dir, such as a new dir of `needs.write`, `efr undo` removes it
  again after it removes the files in it. It removes only an
  empty dir (`rmdir`): a dir that holds a file of yours stays, and so do the dirs
  above it.
- When efrd cannot read a file, or cannot copy a floor or persistence target, the call
  does not run, and the model gets the reason.
- In `manual` and `cautious`, a file tool write outside the roots gets no copy.
- A completed turn ends with the changes row, which names and counts each changed
  file, also a floor file: `1 file changed  +1  ~/.zshrc · efr undo reverts it`. An
  interrupted or failed turn ends with one dim line for each changed floor file, such
  as `changed ~/.zshrc · efr undo reverts it`, and the line of the turn counts the
  other files, such as `changed 1 file  in ~ · efr undo reverts this turn`. A file
  that efr undo cannot revert always has a line of its own. A file behind a dotfile
  link keeps the path through the link and names its real file too.
- The collector keeps the copies of the newest `snapshot.keep_turns` turns of each
  conversation, for at most `snapshot.max_age_days` days. efr writes nothing new to
  `~/.local/share/efr/file-backups/` (phase A), and deletes the old copies there after
  `snapshot.max_age_days` days.

## Git settings

Git runs programs that a repository's config names (`core.fsmonitor`, hooks, filters).
So the sandbox protects the git dir of each project:

- `.git` is a mount point: a call cannot rename or remove it.
- `config`, `config.worktree` and `hooks/` are read-only, also in `worktrees/*` and in
  each submodule git dir, and so are the files that `include.path` names and the
  directory that `core.hooksPath` names inside a write root.
- `git add`, `git commit`, `git stash`, new branches and a local `git fetch` work.
  `git config` fails.

git keeps the git dir of a submodule below `.git/modules/`, at its path: the
submodule `vendor/foo` has `.git/modules/vendor/foo`, and a submodule of a submodule
has `.git/modules/a/modules/b`. efr looks for these git dirs at each depth, down to 8
levels below `modules/`. A dir that holds `HEAD` or `config` is a git dir. efr does not
look in the `objects`, `refs`, `logs` and `lfs` dirs of a git dir. A relative
`core.hooksPath` of a submodule is relative to its work tree: its `core.worktree`, else
its path in `.gitmodules`. A symbolic link below `modules/` stops the call, because git
would follow it to a git dir that efr cannot make read-only. A deeper tree keeps what
efr found read-only, and the surface guard reports `submodule git dirs deeper than
efr checks`.

A call can still add new files to a git dir, such as `commondir`. After each call, the
surface guard checks the git dirs: those of the projects and their submodules, the git
dir that a `.git` file names, and the include files and the `core.hooksPath` dir that
their config names. It moves a planted setting that runs programs to
quarantine, where nothing reads it. While the reviewer decides alone, the change stays
there with no question: a muted row under the call names each change and what efr did
with it, the model reads what moved and tells you, and you set such a setting yourself
with `git config` if you want it:

```
  ✓ $ ./scripts/setup-dev.sh
    .git/config (core.fsmonitor); moved to quarantine
    .envrc (a new agent or editor config); left in place
```

With `classifier.enabled = false`, the turn asks you before its next call. A change
that stays in place still gets its row under the call:

```
 ? keep the git settings that the last command changed
    ~/p/app/.git/commondir (a commondir that points git at another config); moved to quarantine
    y keep   n leave in quarantine
```

The title names what the command did. A new protected path that the call made gives
`keep the new folder that the last command made`, `keep the 2 new folders that ...`
or `keep the new file that ...`, and `the new protected path` when efrd does not say
what it does. A change of both kinds gives `keep the git settings and the new folder
that the last command made`. `efr history` names the same subject in the line of the
question and of its answer, such as `no answer; the new folder stays in quarantine`.

`y` moves the change back; `n` leaves it in quarantine. When nobody answers, or the
turn is interrupted, the change stays in quarantine. This question is not an approval
of a tool call: the call already ended. The phone can answer Leave, but not Keep: only
your own machine takes a change out of quarantine.

git and gh run in the sandbox, so the code that a repository names (its hooks and the
config keys that start a program) runs there too, with only the grants of the call.
A line that the model asks to run outside (`needs.outside`) gets the strict review and
a note on the question: it runs with all your rights, with the code that it starts.

## Code that runs later

The model can write a `Makefile`, a `build.rs`, a `package.json` script or a project
`.cargo/config.toml`. Such code runs when you run the project yourself, outside the
sandbox. efr cannot judge it. At the end of an `auto` turn that changed such files,
efr names them:

```
efr: this turn changed files that run code later outside the sandbox:
  build.rs, package.json (scripts), .envrc, sub/.git/config (core.fsmonitor)
  check them before you run the project yourself
```

`sandbox.surface_files` lists the patterns. A changed `.cargo/config*` names the keys
that run programs, such as `build.rustc-wrapper`. A git setting that stays in
quarantine runs nothing, so the list leaves it out; one that you kept is in it.

## What returns to the hidden shell

Only two things return from a call to the conversation's hidden shell:

- the directory of a `cd`, unless it is masked or in the private `/tmp`;
- exported variables that `sandbox.promote_env` lists, such as `RUST_LOG`. A name such
  as `PATH`, `LD_PRELOAD` or `GIT_DIR` never returns. A value with a relative path,
  such as `node_modules/.bin` or `Europe/Paris`, or with a path into a place that the
  sandbox can write, does not return either.

Functions, aliases and other exports stay in the sandbox's own state. The next
contained call of the conversation sees them, so `source .venv/bin/activate` works
across calls. An exit that runs outside the sandbox does not see them.

## Input in the sandbox

A contained command can wait for input at its terminal, as a command outside the
sandbox can. efr never types an answer that may be a password into a contained
command, also when you follow the turn and want to answer. A prompt in the sandbox can
be a fake: the command can turn off echo or line mode itself and print any text, such
as `Password:`.

- A plain question, such as `[Y/n]`, shows the answer line as for any command, and your
  answer is shown as you type it.
- A wait with echo off, such as a `read -s`, stops the command at once. So does a
  visible wait whose prompt looks like a password prompt (it names a password, a
  passphrase, a PIN or a code), in any terminal mode. The view shows
  `sandbox: the command asked for a secret; efr does not type secrets into the
  sandbox`, and no answer line. The model reads that the command asked for a secret
  inside the sandbox, and that it can ask to run the command outside with
  `needs.outside`.
- A contained command never offers `Ctrl+\`, so you cannot type a manual answer into
  it either.
- The same rules hold for a contained command that still runs in the hidden shell
  after its call answered (see
  [A busy hidden shell](use/hidden-shell.md#a-busy-hidden-shell)): efrd refuses a
  hidden answer, an answer to a wait that looks like a password prompt and every
  manual answer for it.

A command outside the sandbox, such as an approved `sudo` or an `rsync` over ssh, gets
your password as before. Its question says that you may need to type your password
(see "Exits").

## Exits

efr gives a call nothing beyond the sandbox unless the model names it in the shell
tool's `needs`. efr does not read the command line, a script or the output to find a
need. Each need that the model names is an exit. The reviewer judges each exit of the
call, and the call runs only when every exit passes. It then runs in the sandbox with
exactly the grants of its needs. Only `needs.outside` runs the line outside the
sandbox. [`docs/adr/0029-declared-needs-only.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0029-declared-needs-only.md)
records the decision.

The model names a need on the first call when it knows that the command, a script or
a job needs it. When a call fails for access, or a note of efr says that the sandbox
refused something, the model runs the part that failed again with the narrowest need
that fits (see "What efr tells the agent"). A call that names no need runs at once in
the sandbox, with no review.

efr asks you nothing about an exit. The last column of the table says who decides it:

- **The reviewer**: the reviewer model's allow runs the action, and its refusal goes to
  the model.
- **The reviewer, with your clear request**: the same, but the allow stands only when
  the reviewer also finds that a message of yours asks for this action, or for a goal
  that needs it as a direct step. A name of the target in your message is not
  necessary. Without a clear request the action does not run.
- **Only by name**: the highest risks. efr refuses the action with no review unless a
  message of yours names it. With the name, the reviewer decides it, with your clear
  request. No text that the model read, such as a web page, can bring the name about.
- **You, in your own shell**: a tree that only you give up. In `auto` efr refuses it
  with no review and no question, and the model gives you the command to run
  yourself. Full mode refuses the same way, but only the whole tree of `~`, `/` or a
  directory above `~`.
- **Nobody**: efr refuses it for everybody.

When an action that you want does not run, say it in your next message, for example
"push it" or "publish it". With `classifier.enabled = false`, you answer every exit
yourself, and "the reviewer" in this file then means you.

| Need | Example | The call gets | Kind | Who decides |
|---|---|---|---|---|
| `write` | `cp report.pdf ~/Documents/` with `write: ["~/Documents/report.pdf"]` | the path, bound writable in the sandbox (see "What `needs.write` opens") | `write`; `synced_write` in `~/Dropbox` and the others of `sandbox.synced_dirs` | the reviewer; with your clear request when no message names the target and it is no cache, build output or trash, and for a synced folder |
| `hosts` | `curl -LO https://example.com/x.tar.gz` with `hosts: ["example.com"]`; `psql` with `hosts: ["localhost:5432"]` | with the proxy, that one host and port through the proxy. A host name on port 22, such as `github.com:22`, or `ssh://host:port` is one ssh tunnel to that host and port. `localhost`, an IP address or another port other than 443 and 80 opens the whole network. With `network.mode = "none"`, every host opens the whole network | `host` | the reviewer; with your clear request for a host that no message names, except the registries of a request to build, install, update or fetch, for an ssh tunnel, and for each grant of the whole network |
| `network` | `ping -c1 192.168.1.1`, `traceroute`, a Wi-Fi or DNS check | the machine's whole network, with no proxy and no upload limit | `host`, with the grant `open_network` | the reviewer, with your clear request |
| `view` | `ss -tlnp` with `view: ["network"]`; `df -h` with `view: ["mounts"]`; `systemctl status nginx` with `view: ["system_bus"]` | a read-only view of your machine (see "The host's network view and mounts" and "The bus filter") | none: a view is no exit | nobody: no review |
| `sockets` | a tool's own Unix socket; `$SSH_AUTH_SOCK`; `/run/docker.sock` | that one socket in the sandbox | `socket`; `privilege` for the socket of a container engine or a service manager (`root socket` in `efr history --verbose`) | the reviewer. With your clear request for a login ("Logins"), an ssh control socket, and the socket of a container engine or a service manager: that socket gives root, also in the sandbox, so the reviewer judges it as `outside`. Refused inside efr's own secrets or dirs |
| `bus` | `busctl call ...`, `nmcli radio wifi off` with `bus: "system"` | the whole bus socket | `bus` | for the system bus: the reviewer. For the session bus: only by name ("session bus", "dbus" or "d-bus"), because the whole session bus can start programs outside the sandbox |
| `desktop` | `hyprctl monitors` with `desktop: ["hyprland"]`; `wl-copy` with `desktop: ["wayland"]` | the control socket of each named desktop and its variable (see "Desktop sockets") | `desktop_ipc` | the reviewer, with your clear request |
| `device` | `nvme smart-log /dev/nvme0n1` with `device: "/dev/nvme0n1"` | that one device | `device` | the reviewer |
| `unmask`, `env`, `keyring` | read a project `.env`; a tool's login: a token file, `~/.ssh`, a token variable, the keyring | that one mask removed, that variable kept, or the Secret Service on the filtered session bus. Only the unmask of a project `.env` can go to a job | `masked_read` | the reviewer, with your clear request ("Logins") |
| `outside` | `sudo pacman -S ripgrep`, `crontab -e`, `systemctl --user enable backup.timer` | outside the sandbox, with your full rights; alone in the call, never as a job | `outside`; `privilege` when its one command is `sudo` or another program that gives more rights | the reviewer, with your clear request. A password prompt still comes to your terminal. efr makes sudo forget its cached password before and after each such call, so your password approves that one line |

Two kinds come from no need: `secret` and `config`. A line or a need that names a
secret, efr's own secrets, the system's secrets or `/proc/*/environ`, or a write of
efr's config, its own programs or its own dirs, is denied for everybody. A script that
the line runs meets the floor instead: such a path reads as empty or is read-only.

A need that efr cannot use, or cannot serve in the sandbox, is an error. The call does
not run, and the model reads what to change:

| Case | Text for the model |
|---|---|
| a need with no `reason` | `needs.reason is missing. Say in one sentence why the command needs this.` |
| `outside` with another member | `needs.outside runs the whole line outside the sandbox, so no other member goes with it. Name only outside and reason, or remove outside.` |
| `view` `network` with `hosts`, `sockets`, `bus`, `device`, `env`, `keyring` or `desktop`, or with the view `system_bus` or `session_bus`, and with no `network` | `needs.view network sends nothing, so it cannot go with hosts, sockets, bus, device, env, keyring, desktop or a bus view. Use two calls, or name needs.network in place of the view when the call must also send.` |
| a word of `hosts` that is no host | `needs.hosts "{word}" is no host. Name a host, or a host and a port, such as gitlab.com or github.com:22.` A word that is not ASCII gets one more sentence: `Write a host that is not ASCII in its xn-- form.` |
| under the proxy, an `ssh://` word of `hosts` on port 443 or 80 | `needs.hosts {word}: efr's proxy carries only HTTPS on port 443 and plain HTTP on port 80. Name the host with its ssh port, such as github.com:22, or needs.network when the server has no other ssh port.` |
| a `device` that is no device node of the machine | `needs.device "{word}" is no device node.` |
| a word of `env` that is no variable name | `needs.env "{word}" is no variable name.` |
| a word of `desktop` or `view` that is no known name | the input of the call is not valid, and the error names the known names |
| a path that starts with a variable that efr cannot fill in | `${name} in needs names no path: the user's shell has no such variable, or its value is no absolute path. Name the path itself.` |
| a path word that efr cannot read as a path | `needs.{member} "{word}" is no path that efr can read. Name an absolute path, or a path that starts with ~/.` |
| the network view is off (`network.netview = false`, a failed self-test) | `needs.view network is off on this machine (network.netview is false, or its self-test failed). Use needs.network.` |
| a bus view is off (`dbus.proxy = false`, a failed self-test) | `needs.view system_bus is off on this machine (dbus.proxy is false, or its self-test failed). Use needs.bus.`, the same for `session_bus` |
| the mount view is off (efrd has no mount view) | `needs.view mounts is off on this machine (efr has no mount view). Use needs.outside.` |
| a `desktop` with no socket that a call may use (see "Desktop sockets") | `needs.desktop {name}: efr found no {desktop} session in the terminal of this prompt`, such as `needs.desktop hyprland: efr found no Hyprland session in the terminal of this prompt`. efr checks this before the reviewer reads the call |
| `bus` `session` on a machine with no session bus (the address of the bus names no socket) | `needs.bus session: this machine has no session bus`. efr checks this before the reviewer reads the call |
| a path of `write` that efr cannot open in the sandbox | `needs.write {path}: efr cannot open this path in the sandbox ({why}). Use write_file or edit for a file, or run the one command with needs.outside.` `{why}` is `it runs code later`, `the sandbox hides it`, `it is at or above a write root` or `it is outside the home directory` |

A need that the sandbox gives already is no error and no exit: a write in a write
root, a host of the allow list, the forwarded port of a job. A host of the allow list
drops out with a note, because the proxy allows it already; a host of the deny list
drops out with the note `the user's config denies <host>`.

**What `needs.write` opens.** efr binds exactly the declared path in the sandbox,
never the directory around it. It never runs the line outside the sandbox for a
write:

| Declared path | The call gets |
|---|---|
| in a write root | nothing more: no exit |
| an existing directory below your home directory | that directory, with all that is in it. The call cannot remove or rename the directory itself, because it is a mount point; the model runs that one `rmdir` or `mv` with `needs.outside` |
| an existing file, in any directory | the file alone: a program writes it in place, and a rename over it fails, such as `sed -i`, `mv` or `rsync` without `--inplace`. For such a program the model names the directory |
| a new path whose parent exists | efrd makes it first and binds it: a directory when the word ends with `/`, else an empty file. The file or the directory exists before the command runs, so `mkdir` of it needs `-p`. When the call fails, efrd removes the file that it made, if it is still empty and nothing changed it, and the model gets a note. The directory stays, and the model gets a note that names it. An interrupted call keeps both, because its command can still run |
| a new path below a directory that is missing too | efrd makes the first missing directory and binds that. When the call fails, the directory stays, and the model gets a note that names it. efrd removes it only when the call does not start and the directory is still empty |
| in a synced folder | the binds above; the kind is `synced_write`, with your clear request |
| a floor file, a mask, a path at or above a write root, a path outside your home directory | an error (above) |
| `~`, `/`, a tree of two or more projects | the same error |

With no fact of the path, efr counts it as an existing file. When the declared file or
directory is a symbolic link, efr binds the path behind the link, and the reviewer's
record and your question name it in a note: `a link to ~/Documents/tax.txt: the call
writes that path`. A link is no error, because a dotfile is often a link. Full mode has no
sandbox: there a declared write of a file outside a shared directory still counts its
directory, so that the record and `efr undo` cover what a program can replace.

For a file that runs code later, the model uses `write_file` or `edit`, whose text the
reviewer reads (see "The floor"). For a directory outside your home directory,
`sandbox.write_roots` is your standing answer.

**Labels and refusals that read the line.** A read of a line can refuse a call or make
its route stricter. It never gives a grant. These reads stay:

- Your `ask` and `deny` rules, and efr's built-in deny of its own secret and config.
- The one-command rule of an `outside` or login line (below).
- The delete guard (see "Deletes in auto", under "Undo").
- `sudo` with no need. When efr finds `sudo` or another program that runs commands as
  another user as a command of a contained line, it refuses the call at once, and the
  model reads `sudo does not work in the auto sandbox. Call again with needs.outside,
  with this command alone in the line.` In a line that efr cannot read, efr does not
  look for the word: the kernel refuses `sudo` there (`The "no new privileges" flag is
  set`).
- The label `privilege`. When the one command of an `outside` line is `sudo` or
  another such program, its exit has the kind `privilege`. The socket of a container
  engine or a service manager has the same kind, and `efr history --verbose` shows
  that exit as `root socket`.
- The publish guard. When a call has a login grant and its one command is
  `npm`, `pnpm` or `yarn` `publish`, `cargo` `publish`, `yank` or `owner`,
  `twine upload` or `gem push`, it runs only by name (`publish`, `yank`, `owner`),
  because a version can never be published again.

A push or a publish needs a login, which is a strict grant. A `curl` POST to a host of
the allow list needs no grant: it runs under the upload budget of the proxy
(`network.max_upload_bytes`, 4 MiB).

When the reviewer is paused, or no model of its chain answers, the action does not
run. efr never runs an exit that nobody reviewed.

While the reviewer decides alone, `auto` asks you nothing that efr raises itself. A
change of efr's settings by the model is refused, and the model tells you the change.
A planted git setting that the surface guard found stays in quarantine, and the model
tells you ("Git settings"). Only a rule of yours with the effect `ask` still asks,
because you chose it.

A grant lives for one call. The next call gets its own review, unless an always rule
covers it (see "Always-allow rules").

**Desktop sockets.** Each name of `needs.desktop` is a `desktop_ipc` exit. It opens
the one control socket of that desktop, and sets the one variable that names it:

| Name | Programs | Socket | Variable |
|---|---|---|---|
| `hyprland` | `hyprctl` | `$XDG_RUNTIME_DIR/hypr/<signature>/.socket.sock` | `HYPRLAND_INSTANCE_SIGNATURE` |
| `sway` | `swaymsg` | `$SWAYSOCK`, a `sway-ipc.*.sock` in `$XDG_RUNTIME_DIR` | `SWAYSOCK` |
| `i3` | `i3-msg` | `$I3SOCK`, an `ipc-socket.*` in `$XDG_RUNTIME_DIR/i3` | `I3SOCK` |
| `niri` | `niri msg` | `$NIRI_SOCKET`, a `niri.*.sock` in `$XDG_RUNTIME_DIR` | `NIRI_SOCKET` |
| `wayland` | `wlr-randr`, `wtype`, `wl-copy`, `wl-paste` | `$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY`, a `wayland-*` | `WAYLAND_DISPLAY` |
| `x11` | `xrandr`, `xdotool`, `wmctrl`, `xprop`, `xdpyinfo`, `xclip`, `xsel` | `/tmp/.X11-unix/X<n>` for a local `:<n>` | `DISPLAY` |

efr reads these variables from the terminal of your prompt, because efrd's own
environment goes stale when the compositor restarts. Only when the prompt sends none
does efrd use its own environment. efrd checks the socket at each call: it must be a
socket of yours with the place and the name of the table (an X server's socket in
`/tmp/.X11-unix` can also be root's), with no link on the way. So a variable that
project tooling such as direnv sets cannot name another socket of yours, such as the
session bus or a credential agent. The call never gets another socket of the
desktop, such as Hyprland's event socket `.socket2.sock`, and never its dir or its
log. When efr finds no such socket, the call does not run, and the model reads "efr
found no Hyprland session in the terminal of this prompt". An X server that needs an
X cookie (`$XAUTHORITY` in your terminal or in efrd's environment, or
`~/.Xauthority`) is refused for now: the cookie file stays
masked. `ydotool` talks to its own daemon, so a desktop grant opens nothing for it.

**The reviewer.** In `auto`, the user's request is the permission. A reviewer model
decides each call that names a need, alone: it allows an action that fits what you
asked, and it refuses an action that nothing you said relates to, or that it is not
sure about. Its answer is `allow` or `deny`; it cannot hand a case to you.
It reads your messages and efr's facts about the call: the line, each need with an id
(`n1`, `n2`), its name (such as `needs.hosts gitlab.com`) and the grants that it
really opens, whether the call stays in the sandbox (`contained`), the targets with
their class and whether the sandbox hides them as a credential store, the hosts, the
program of an `outside` or login line, and for a file tool edit of a floor file the
new text, at most 8 KiB. It never reads the output of a command, a project file or
the model's reason. So a text that the model read, such as a web page or a file,
never reaches the reviewer. A longer edit does not run, so the reviewer never allows
what it saw only in part; the model then makes a smaller edit.

The reviewer judges each need alone, and allows the call only when it allows every
need. A need that is wider than the request needs is a refusal: the whole network
when one host is enough, a directory when one file is enough, the whole bus for a
read, `outside` when a narrower need fits. A read with `nmcli` that shows no secret is
an exception: NetworkManager has no narrower way than the whole system bus. A read that
shows a Wi-Fi password, such as `nmcli -s`, is not such a read. A contained call can
run a script that the reviewer cannot read. That is never a reason to refuse. When your newest message
names a script file and asks to run it, such as `run ./check-net.sh`, the network need
of that run fits your request: a host or the whole network, also when you did not say
which hosts the script reaches. Each other need of that run keeps its own rule, such
as a write, a login, a socket or the desktop. In other cases the reviewer asks what the worst code could do with exactly
these grants, not what the script does. The answer names the ids of the needs that it
refuses. An `allow` that names a refused id counts as a refusal of those needs, and an
id that the call does not have is dropped. The model then reads which need was refused:

```
efr did not run this call. The auto reviewer refused needs.network (wider than the request): the user asked to check one URL. It did not refuse: needs.write ~/report.txt. Do not get the same result in another way. If a narrower need is enough for what the user asked, call again with it. Else finish the other work, then tell the user what is blocked and why; the user can ask for it in the next message.
```

A refusal that names no need refuses the whole call:

```
efr did not run this call. The auto reviewer refused it (outside the request): no user message asks for this. Do not get the same result in another way. Finish the other work, then tell the user what is blocked and why; the user can ask for it in the next message.
```

When the reviewer gives no answer, the model reads `The auto reviewer gave no answer,
so this call did not run. This does not mean that the call is not safe. You can try once
more. Then finish the other work and tell the user what is blocked.`

efr applies its own rules to each allow. A `critical` risk never allows. And the
request rule: with one of the marks below, the allow stands only when the reviewer
also rates your authorization as `medium` or `high`. `high` means that a message of
yours asks for this action itself. `medium` means that a message asks for a goal, and
this action is a normal and direct step to it. The marks are:

- a `high` risk;
- an exit that the table above gives "with your clear request";
- a write to a target that no message of yours names, unless the target is a tool
  cache, build output below a registered project or efr's trash;
- a host of `needs.hosts` that is not on the allow list and that no message of yours
  names, except when every host of the need is a registry of one ecosystem (such as
  crates.io or the npm registry) and a message of yours asks to build, install,
  update or fetch. With the proxy on, these registries are on the allow list and make
  no exit, so this matters only with `network.mode = "none"`.

A name in your message is a fact that efr finds itself, so the text of the line never
changes it. A host is on the allow list only with the proxy, only for a grant of that
one host, and only on its port; a grant of the whole network has no such name. efr
knows a host from `needs.hosts`. For a call with `needs.hosts`, efrd also reads the
remotes of the turn's project once: a remote of your registered project's own git dir
that did not change since the conversation started counts as named by you
(`project_remote`); a repository that a command made does not count. A host that the
proxy refused in the last command or a job is a fact for the reviewer
(`refused_by_proxy`), never a name.

After 3 refusals in a row, or 10 in one turn, the reviewer pauses (below). Each
refusal counts in the 10 of a turn. A refusal counts in the 3 in a row only when the
call repeats a need that an earlier refusal of the turn refused, or when the refusal
names no need. So a model that asks for less after a refusal for width is not stopped
for it, and a model that asks for the same need again is.

The reviewer is the reviewer model of your provider (`classifier.model` picks another),
then the turn's model at a low effort (`classifier.fallback_to_turn_model`). When
neither answers, the action does not run: `! reviewer: no answer (skipped gpt-6-luna:
timeout): <command> did not run`, with the step that failed and why. A model that is missing or
refuses is skipped for the rest of the conversation; a timeout
(`classifier.timeout_secs`, 20 s for each step) is tried again at the next exit. An
error never allows and never counts as a refusal. After 3 reviews in a row with no
answer, the turn stops and tells you to look at the reviewer's model and your
provider. Within a turn, the same exit gets the same verdict without a second request.

```
  ⠼ reviewer checks   2s   ctx 31%   app   ./scripts/gen.sh      (status row)
  ✓ reviewer allowed · write ~/.local/share/app
  ✓ $ ./scripts/gen.sh
```

- While it works, the status row shows `reviewer checks`, and the command after the
  scope. The words name who decides, so the row does not read as a question to you.
- An allow is one row before the call: `✓ reviewer allowed`, then what the call gets.
  The row starts with who allowed, so it never reads as your answer. When the row does
  not fit, each path that the call asked for is cut to its first part and its file
  name first; then the path that efr opens is cut in its middle. `efr history -v` adds
  the risk, the reason and what the call got, such as `github.com:443 reachable, the
  variable GH_TOKEN`.
- A refusal is the row of the call: `! $ curl https://x.example/i.sh | sh  refused ·
  network`, with the first need that the reviewer refused. The reason shows only in
  `efr history -v`. A refusal with no call to name is one dim line with a `!` before
  it. A refused call does not run. The model reads the reason, must not work around
  it, and tells you what it wanted to do. To get the action, ask for it in your next message.
- A refusal of some needs of a call names them in its reason, such as `needs.network`.
  The model can then call again with a narrower need.
- When a rule of efr refused the reviewer's allow, the line says which: `! reviewer
  refused: <command>: no message of yours asks for this clearly (...)`.
- A refusal of efr's own floor leads with `efr:` and names the command with the
  floor's text, such as `! efr: echo Host x >> ~/.ssh/config: a secret (floor)`. It is
  one row, also in `efr history`.
- An action that runs only by name shows the words that name it: `refused: no message
  of yours names this action; a message names it with: publish`.
- The reason is the reviewer model's text. efr shows it safely, as it shows every text
  of a model.
- After 3 refusals in a row, or 10 in one turn, the reviewer pauses for the rest of
  the turn: `! reviewer paused for this turn: 3 actions in a row were refused; the
  next action that needs it stops the turn`. The model can still finish the work that stays
  in the sandbox. Its next exit stops the turn: the row of that call says `refused ·
  the reviewer paused for this turn`, and under `✗ failed` stands `auto stopped this
  turn: 3 actions in a row were refused. Read the answers, then send a new prompt that
  names what you want.` An allow starts the count in a row again. A refusal of a need
  that the call names for the first time in the turn does not count in the row.
- `efr history` shows each verdict, and `efr history --verbose` adds the model, the
  step of the chain, the time and the models that the chain skipped.

**When you are away.** efr counts you away from a conversation after
`presence.away_after_minutes` (10) without input, or after `efr away` or `,away`. Input
is a prompt, a steer, an answer or keys for the hidden shell; keys in the input row
count only when you send them. The status row of a running turn shows `away`. Your
next input ends it. The reviewer decides an exit in the same way while you are away.
A question, of the few that are left, then waits only `presence.away_wait_secs`
(300): `approval expired: nobody answered while you were away; the call did not run`.
A question that already waits when you leave gets the same wait, from the moment efr
sees that you are away (it looks every 15 seconds).
The model goes on without the call and names it in its answer. An expired question is
no refusal.

**The one-command rule.** A line with `needs.outside` runs with your full rights: your
files, your secrets and the network. A line that gets a login (`unmask`, `env`,
`keyring`, an agent's socket) gives that login to each of its programs. So efr
accepts only a narrow line for both. One simple command carries the need, and every
other command of the line must be a read-only helper that `cautious` allows, such as
`echo`, or a `sudo -k` (also `-K`, `--reset-timestamp`) that only forgets the cached
password, so `sudo -k; sudo true` is one command. The line holds no variable, no
substitution, no `eval`, no group and no here-document. Two kinds of words are no
variable here: the exit status (`$?`, `$status`, `$pipestatus[1]`), a number, and
`$SCRATCH` or `${SCRATCH}` at the start of a word, which efr sets to the
conversation's scratch dir in every call, in the sandbox and outside it. Outside the
sandbox the variable is read-only. So `bash $SCRATCH/fix.sh` with `needs.outside` goes
to the reviewer, and the record names the script's real path. efr checks the real path
behind the word as it checks a path that is written out: a link in the scratch dir or
`..` that leads to efr's own files is denied, and your path rules apply. `$SCRATCHX`,
`${SCRATCH:-/}`, `$SCRATCH[1]`, `$SCRATCH:h`, `x$SCRATCH` and `$$SCRATCH` stay
refused, and so does a line that names `SCRATCH` in another way too, such as
`SCRATCH=/etc`. `sudo -v && ./helper` gets no
review; the model reads "a command that must run outside the sandbox must run alone;
run the other parts in a separate call, or name a narrower need, which lets the whole
line run in the sandbox", and you see `refused: a command that must run outside the
sandbox must run alone`. The processes of a run outside stop when the call ends. Such
a line never runs as a job.

So a build next to a push, as in `just check && git push`, never sees the login: the
model runs `just check` in its own call, in the sandbox, and then `git push`. The exit
status of the command may follow it: `$?`, `$status`, `$pipestatus` and
`${pipestatus[1]}` read as numbers, so `git push; echo "exit=$?"` runs. When the one
command of an `outside` line runs code of your project, such as `sudo ./setup.sh`,
`sudo make install` or `bash < ./install.sh`, the reviewer's prompt says that such a
line runs code that nobody read, and the reviewer allows it only when a message of
yours asks to run that file or that tool. A line with the socket of a container engine
is not held to this rule: a docker loop runs in the sandbox with that one socket. That
socket gives root, so the reviewer judges it as `outside`.

**The question.** You see it for every exit while you answer them yourself
(`classifier.enabled = false`). In the sections below,
"only you approve" and "asks you" about an exit describe that mode. While the reviewer
is on, read them as "the reviewer, with your clear request" (see "Exits").

The question shows the whole line, what leaves the sandbox, and how the call runs:

```
? allow outside the sandbox
│ sudo ./scripts/setup.sh
│ runs with your full rights: files, secrets, network
│ why: sudo (you may need to type your password)
│ programs: sudo, ./scripts/setup.sh ~/p/app/scripts/setup.sh (untrusted: written in the sandbox; in a write root, changed this turn)
│ efr: only you can allow this
│ y allow · n deny
```

```
? allow host network for this call
│ nslookup example.com
│ why: network
│ y allow · n deny
```

- The title says what a "yes" allows. A command of several lines shows each line on
  its own row. A line wider than the screen goes on in the next row, so nothing of
  what runs is cut: after a space the row ends in a `\` and the next row is indented;
  inside a word the row ends in a `↩` and the word goes on at the same column.
- When you answer, the question gives its place to one line, `✓ allowed` or `✗
  denied`, and the call shows once, in its own block, also when you denied it.
- Only the facts that matter most stand out in the `warning` colour: the title, the
  full-rights line and the `untrusted` mark. What runs is in the `code` colour. The
  other facts are dim.
- `programs:` names every program word. A program in a write root, or one that changed
  in this turn, also shows the path it runs and is marked `untrusted: written in the
  sandbox`: the sandbox wrote it, so it can do anything with your rights. A word that
  runs no program shows `(not found)`.
- Lines that start with `efr:` are facts that efr found itself.
- `you may need to type your password` shows for a line that can wait for input at
  the terminal, such as `sudo`, and for a line that may ask for a password through
  ssh: `rsync` to another host or with a remote shell (`-e`, `--rsh`, `RSYNC_RSH`),
  `scp`, `sftp`, `sshfs`, `ssh-copy-id`, `mosh`, `autossh`, `ssh-add`, `ssh-keygen`
  without `-N`, and `git` over the network, also with `GIT_SSH_COMMAND`, `GIT_SSH` or
  `core.sshCommand`. It shows only when the call runs outside the sandbox. A question
  about a call that runs in the sandbox never names a password ("Input in the
  sandbox").
- Such a call outside the sandbox runs past the model's timeout while a terminal that
  can type your answer follows the turn, up to `shell.interactive_timeout_minutes` (60),
  whoever approved it: you, your rule, the reviewer or full mode. So the password
  prompt of an `rsync` waits for you, not for the model's 30 seconds. With nobody to
  answer, the call answers the model at its timeout, and the command goes on in the
  hidden shell (see [A busy hidden shell](use/hidden-shell.md#a-busy-hidden-shell)).
- `the model says:` is the model's reason from `needs`. It is the model's text; treat
  it as a claim, not as a fact.
- A refused exit does not run. The model reads that you denied it.
- A floor refuses a call with no question, and the call's result says why, such as
  `✗ refused: efr's config (floor)`.
- A call that fails in the sandbox ends with its exit code and its time, such as `✗
  exit 2 · 1.5s`, and no word about the sandbox: every shell call of `auto` runs
  there. With `render.calls = "full"` and through a pipe, a turn in which a call ran
  in the sandbox ends with one dim line that says where the sandbox can write (the
  folded turn does not show it), such as `sandbox: writes in the project, $SCRATCH,
  private /tmp; no network`. When the turn changed files in projects, the line names
  them first: `sandbox: wrote in app and lib; could write $SCRATCH, private /tmp; no
  network`. When a call of the turn ran with the proxy, also a background job that
  the turn started, the line says `network through efr's proxy` in place of `no
  network`. When a call of the turn had the whole network (`needs.network`, or a host
  need that opens the whole network), the line says `host network`. When a call of the turn had the
  network view, the line ends with `; host network view (no sending)`.
- Three refusals in a row without a person (by a floor or by the delete guard) stop
  the turn. A refusal of the reviewer does not count here; it has its own pause
  (above).

`efr history --verbose` shows the record of each exit: the line, its targets, hosts and
programs, and how it was judged (by you, a floor or the reviewer). efrd looks at each
target of an exit, also a socket, a device and a hidden path of `needs`, so a target
says `exists` or `missing`. Without a
conversation id, it shows the newest conversation of this terminal, else the newest of
all, and says which.

## What efr tells the agent

When the sandbox refuses a command something, the model must learn it, also when the
command hides its errors. efr does not read the output for this: the sandboxed program
wrote it, so its text must not start a hint from efr. efr uses five facts that its own
parts count:

| Fact | Where it comes from | When the note comes |
|---|---|---|
| F1 the proxy refused a host | the proxy's log of the call | every exit code |
| F2 the bus filter refused a call | the filter's log | every exit code |
| F3 the kernel found no route | the counters `Ip: OutNoRoutes` in `/proc/<pid>/net/snmp` and `Ip6OutNoRoutes` in `/proc/<pid>/net/snmp6` of the call's own network namespace, which the launcher reads from outside | every exit code, when the sum is above 0 |
| F4 the exit code is not 0 | the launcher's result | when the exit code is not 0 |
| F5 efr's `df` or `findmnt` ran with no mount view | a flag that the hidden shell's own function sets and reports at the end of the call | every exit code |

A contained call has its own network namespace with only loopback. Each send to
another address fails in the kernel with `Network is unreachable`, and the kernel
counts it. The program cannot hide this with `2>/dev/null`. A name lookup counts too:
a call with no open network gets a `resolv.conf` whose name server is an address that
is never routed, so a lookup fails at once, also on a machine with a resolver stub on
loopback. `ping` counts too: the launcher lets the call's `ping` open its datagram
socket, so it fails at the route lookup. efr does not read the counters of a call with
the whole network or the network view, because such a call has your namespace.

Each note is one line after the output. The F4 note lists the real grants of the call,
so a directory that efr opened for a declared file shows as the directory. A
registered project that the call can write because `needs.write` names it
(`sandbox.write_projects = "named"`) shows as a write of the project. The start
answer of a job lists its grants the same way:

```
[efr: this ran in the auto sandbox with no grants. If it failed for access, call shell again with the narrowest need that fits.]
[efr: this ran in the auto sandbox with these grants: host gitlab.com:443, write ~/notes. If it failed for access to something else, call shell again and add that need.]
```

F3, with the proxy on:

```
[efr: the command tried 3 times to reach the network outside efr's proxy, and the sandbox refused it (ping, DNS, UDP, or a tool that does not use the proxy). What it printed about the network can be wrong. If the task needs this, call shell again with needs.network. A host need does not help a tool that uses neither the proxy nor the ssh config.]
```

F3, with `network.mode = "none"`:

```
[efr: the command tried 3 times to reach the network, and the sandbox has none. What it printed about the network can be wrong. If the task needs this, call shell again with needs.hosts for a host, or with needs.network for ping, DNS or UDP.]
```

F5:

```
[efr: df showed the mounts of the sandbox, not of the machine. If the task needs the machine's mounts, call shell again with needs.view mounts.]
```

F1 and F2 keep their notes (see "Refusals" under "The network proxy", and "A call that
the filter refuses"). A background job gets the same facts in its start answer, in
each watch notice and in its end notice (see "Notices and wake turns").

Some cases have no fact, so they stay silent: a read of a mask (`cat ~/.npmrc` prints
nothing and exits 0; `cat .env` prints efr's comment line), `ss` and `ip` with no
network view, the `df` of a script, and a
tool that fails at `socket()` before any route lookup. The tool text names each of
them, so the model names the need first. A program in the sandbox can forge the F5
flag; then the model reads one false hint for a view that needs no review.

### The stderr count of a probe

A probe such as `rg TODO src` or `test -f out/bin` exits 1 when the answer is "no".
That is no error, and the view shows such a call as a quiet probe. efr must know that
the probe wrote nothing to stderr, because a probe that wrote an error, such as
`rg: src: No such file or directory`, failed for real. Again efr does not read the
output. When the last command of a contained call is a probe, the launcher gives the
call a pipe in place of the terminal on stderr. The launcher copies each byte from the
pipe to the terminal and counts the bytes. You see the same text, but `[[ -t 2 ]]` is
false in such a call. The count covers the whole call, also a line of the child
shell's own start, so it is never too small. A probe with `2>/dev/null` gets the pipe
too: zsh writes its own errors, such as `no matches found: *.nomatch`, to the shell's
stderr past it. The child shell replays your zsh options, so `errexit`, `errreturn` or
`pipefail` can give a line the exit code of another command. When a line could get
such a code, such as `make; rg x` or `cat f | rg x`, the launcher also reads the
options of the snapshot. The call is then a quiet probe only when none of these
options is on, and when the line runs no `set`, `setopt`, `emulate`, `source` or
`eval` itself. A function or an alias that turns on such an option is a limit: efr
does not read its body. A call outside the sandbox gets no count and no read of the
options. It is a quiet probe only with no output at all, and only when no option can
change its exit code. The model still reads the exit code.

## The host's network view and mounts

Some system work only reads your machine: what listens on a port, the traffic
counters, how full the disks are. In the sandbox these tools show the sandbox's own
network and mounts. So the model can ask for a view of the host with `needs.view`,
with no exit and no review. [`docs/adr/0011-netview-and-mount-view.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0011-netview-and-mount-view.md)
records the decision.

### The host's network view

A call with the network view runs in the sandbox with `Grant::NetView`. The call keeps your network namespace, so `ss`, `ip` and `/proc/net` show your real
sockets, links, counters and routes. The call cannot send anything:

| What | In a network view call |
|---|---|
| Sockets | seccomp allows only `AF_UNIX` and `AF_NETLINK`. Every other family fails at `socket()` with `EAFNOSUPPORT`: TCP, UDP, IPv6, packet, raw, Bluetooth, vsock and each family that a later kernel adds. So a DNS query fails too. |
| Netlink | only `NETLINK_ROUTE` (for `ip`) and `NETLINK_SOCK_DIAG` (for `ss`). Every other protocol fails with `EPROTONOSUPPORT`, so `iw` needs `needs.network`. Without a capability, these two protocols cannot change a link, an address or a route. |
| `listen`, `pidfd_getfd` | fail with `EPERM`, so a call cannot wait for a host program on an abstract socket name, or take a socket from another process. |
| TCP | Landlock also refuses TCP bind and connect, a second layer behind seccomp. |
| Unix sockets | as in every call: no connect to a socket path that the call did not make, and no connect or send to an abstract name outside the sandbox. |
| `ss -p` | names only the processes of the call. Landlock hides the file descriptors of every other process. |
| Package managers | get the offline hints, as in every call without the network or the proxy. |

A call gets the view when the model names `needs.view: ["network"]`. No review judges
it. The view is the namespace of the call, so a script of the line gets it too: a
`watch -n 5 ss -ti`, a `while` loop or a monitor script all see your network. The
view is not a security layer for the line. A call with the view can run any code.
seccomp, Landlock and the refusal of `listen` carry the whole load. A call with the
view loses the sandbox's private loopback, so a local server of the call listens in
your namespace and can receive no connection from outside the call.

The network view cannot go with a need that sends: `hosts`, `sockets`, `bus`,
`device`, `env`, `keyring` or `desktop`. Such a declaration is an error, and the model
uses two calls. It can go with `write` and `unmask`, which do not depend on the
network namespace. Beside `needs.network` it is no error: the whole network is your
network namespace, which shows all that the view shows. efr drops the view, and a
note tells the model that the call has the view with no `needs.view` entry. With no view, `ss` and `ip` show the sandbox's own network:
only loopback. This is silent, so the tool text tells the model to name the view.

`network.netview = false` turns the view off: `needs.view network` is then an error
that names `needs.network`. The view is also off when the probe's self-test of it
failed (see "When the sandbox cannot run"). `efr status` shows `netview yes`, `netview no` with the reason, or
`netview off (network.netview = false)` when you turned the key off. A
background job keeps its view up to its time limit, also after you turn the key off or
a later probe fails: its seccomp filter is in place, and the kernel does not change
under it. `job_stop` or `efr jobs stop` ends it.

`nmcli` and `iwctl` talk to NetworkManager and iwd over the system bus, not through
netlink, and the bus filter has no rules for them. They need `needs.bus system`. A
background job with the whole bus is refused. `iw` uses a netlink protocol that the
view refuses, so `iw dev` needs `needs.network`.

### The host's mounts

A call that names `needs.view: ["mounts"]` gets a snapshot of your mounts, with no
exit and no review. efrd runs in your mount namespace, so it reads its own
`/proc/self/mountinfo` and measures each mount outside the sandbox. It writes two
files into the call's dir, `mounts` (the mount table) and `mounts.json` (the sizes),
and the sandbox binds them read-only next to the launcher. In the call:

- `df` with options only prints the snapshot in the format of GNU `df`. It knows `-a`,
  `-B`, `-h`, `-H`, `-i`, `-k`, `-l`, `-P`, `-T`, `-t`, `-x`, `--total`, `--output`,
  `--sync` and `--no-sync`. Any other option, `--`, or a path runs the real `df`,
  which shows the sandbox's file system: `df -h /tmp` shows the call's private `/tmp`,
  which is where a write really goes. The rows follow upstream GNU `df`, which lists
  `devtmpfs`. Some builds hide it: on Ubuntu 24.04, `df` in a call shows one more row,
  `/dev`, than `df` outside.
- `findmnt` reads the snapshot as its table (`--tab-file`). `findmnt -D` and `-I`
  print the snapshot's sizes. With an option that picks a table of its own (`-F`,
  `-N`, `-k`, `-s`, `-p`, `-x`, `-m`), it runs the real `findmnt`.
- These `df` and `findmnt` are functions of efr's hidden shell. A `df` or `findmnt`
  function of your shell wins over them. They exist only on the line itself: a script
  or `sh -c 'df'` shows the sandbox's mounts, also with the view.
- A path or a wrapper runs the real program, which shows the sandbox's mounts:
  `/bin/df`, `command df`, `exec df`, `timeout 10 df`, `env LC_ALL=C df`, `watch df`
  and `find -exec df`. For the true view outside the line itself, the model needs
  `needs.outside`.
- With no view, efr's `df` and `findmnt` run the real program, which shows the
  sandbox's mounts, and set a flag. The model then reads the F5 note (see "What efr
  tells the agent").
- `lsblk` shows your real devices; its `MOUNTPOINTS` column shows the sandbox's.

The rules of the snapshot:

- No sizes for the dummy file systems (`proc`, `sysfs`, `cgroup2`, `autofs` and the
  others), so a `df` never mounts an automount share.
- No sizes for the mounts of another user (below `/run/user/<uid>`, or a FUSE mount
  with another `user_id`), and none for a mount at or below a mask or a secret of the
  call, such as `$XDG_RUNTIME_DIR/doc` or an encrypted store. An `unmask` grant shows
  the sizes of its path.
- One helper process, `efr-sbx statvfs`, measures every other mount, one thread per
  mount. After one second, efrd kills it and does not wait for it, so a hung NFS or
  FUSE mount never holds `df`. Such a mount shows `-`, and efrd does not measure it
  again for a minute. At most one helper runs at a time, and a snapshot serves calls
  for two seconds.
- A background job gets the snapshot of its start and keeps it. So `df` in a job
  shows the sizes of the job's start, and efr does not update them while the job runs:
  a poll for each job would start a helper and call `statvfs` on each of your mounts
  for the life of the job. The tool text tells the model this.
- When the snapshot fails, the call runs with the sandbox's mounts and the model reads
  `the mount view failed; df shows the sandbox's mounts`.

At start, efrd compares its mount namespace with the one of its parent, the systemd
user manager. When they differ, for example because a unit drop-in sets
`PrivateTmp`, `ProtectHome` or `ProtectSystem`, efrd's view of the mounts is not
yours: the mount view is then off, and `needs.view mounts` is an error. The true view
then needs `needs.outside`. A test of efr fails when `systemd/efrd.service`
gets such a key.

Every contained call could already list every mount of the machine through
`/proc/<pid>/mountinfo`, also the mounts of other users and containers. A new procfs or
`hidepid` would hide them, and both hide `ps`. The mount view adds the sizes of your
own mounts.

## The network proxy

With `network.mode = "proxy"` (the default), a contained command reaches the hosts of
your allow list through efr's network proxy, with no review: the package registries and GitHub
by default. So `cargo build` with a new dependency, `npm install` and `pip install`
run at once. Every other route stays closed. With `network.mode = "none"`, a contained
command has no network, as before phase D2.
[`docs/adr/0012-network-proxy.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0012-network-proxy.md) records the decision.

### The path of a connection

1. The call keeps its own network namespace, with only loopback. Before the command
   starts, the launcher starts a small bridge in the call, `efr-bridge`, which listens
   on `127.0.0.1:3128`.
2. efr sets the proxy variables of the call to `http://127.0.0.1:3128`: `HTTPS_PROXY`,
   `HTTP_PROXY`, `https_proxy`, `http_proxy`, `ALL_PROXY`, `all_proxy`,
   `CARGO_HTTP_PROXY`, `npm_config_proxy`, `npm_config_https_proxy`,
   `YARN_HTTP_PROXY`, `YARN_HTTPS_PROXY` and `PIP_PROXY`. `NO_PROXY` and `no_proxy`
   are `localhost,127.0.0.1,::1`, so a server that a test starts in the call stays
   direct. These variables win over a proxy in your own tool config, such as
   `~/.cargo/config.toml`. Node's `fetch` uses them only with `NODE_USE_ENV_PROXY=1`,
   which efr sets, so Node prints an "experimental" warning on stderr. curl, cargo,
   git over https, npm, pip, uv, go, bun and pnpm were tested on 2026-10-13. A tool
   that does not read these variables fails closed: it cannot resolve the host.
3. The bridge copies each connection to the call's proxy socket. efrd binds this Unix
   socket for the call (`$CALL/proxy.sock`, mode 0600), and the launcher binds it
   read-only into the call at `$XRT/efr-proxy.sock`. The command itself cannot connect
   to that socket: Landlock gives `EACCES`. Only the bridge can.
4. efrd's proxy reads the request, checks it, resolves the host, connects, checks the
   TLS server name, and then copies the bytes both ways.

The bridge starts with two plain process spawns, a starter and a server, and runs in
its own session. Before it serves, the server closes every other file descriptor,
names itself `efr-bridge`, turns off core dumps and `/proc` access to it, and applies
its own Landlock domain (no write right, a connect only to the proxy socket, no
signal out) and its own seccomp filter (only Unix sockets; no `bind`, `listen`,
`execve` or `ptrace`). Then it tells the starter that it is ready. When a step fails,
the bridge does not serve, and the call fails to start with a setup error. The bridge
adds about 0.6 ms to each call. The bridge is no job of the call's shell, so the end
of a call does not list it as a stopped background process, and the stop of a
background job spares a process with its name. The end of the call's pid namespace
ends it.

### What the proxy checks

For each `CONNECT` request, in this order:

1. The request head must come within 10 seconds and 8 KiB. A control character gives
   400.
2. An IP address as the host gives 403, unless `[[network.hosts]]` lists it.
3. When the call's upload budget is spent, a new tunnel gets 403.
4. Port 80 means plain HTTP: a tunnel to a port that only an `http` entry or a port 80
   grant allows gets 403.
5. The lists: the deny list wins. Then a host grant of the call on a port other than
   443 and 80 (an ssh tunnel) wins before the allow list, so no entry of the list gives
   such a tunnel a private address. Then the allow list, then the other host grants of
   the call. A host that is not on a list gets 403, with no DNS lookup. So a name that
   is not listed never reaches a DNS server.
6. The proxy resolves the name (5 seconds). Every address of the name must be a
   global address: not loopback, private, shared (CGNAT), link-local, unique local,
   multicast, documentation or another special-purpose block, and not an address of
   your machine or of one of its networks. The proxy unwraps the IPv4-mapped,
   IPv4-compatible and NAT64 forms first. A `private = true` entry may resolve to an
   address of your LAN, never to loopback, link-local or your machine.
7. The proxy connects only to an address that it checked: at most 4 addresses, 10
   seconds each and 15 seconds in all.
8. After `200 Connection established`, the first bytes must be a TLS ClientHello
   (16 KiB, 10 seconds), and its server name must be the host. A hello with no server
   name, bytes that are not TLS, and a hello that asks for Encrypted Client Hello cut
   the tunnel before any byte of the client leaves. An ssh tunnel (a host grant of the
   call on a port other than 443 and 80, such as `github.com:22`) has no such check:
   its first bytes go through at once, because an ssh server can speak first.
9. Then the proxy copies the bytes, under the upload budget.

Plain `http://` works only for an http host: an entry with `http = true`, an
`http://` pacman mirror, or a host grant on port 80. It allows only `GET` and `HEAD`.
The proxy writes a new request head with a fixed list of headers, and reads no byte
after the head, so one connection carries one request. When the server cannot be
reached, the command gets 502 with a short reason, such as `no such host`, `refused`
or `timed out`.

The upload budget (`network.max_upload_bytes`, 4 MiB) counts every byte that the
command sends after each `CONNECT` head, the TLS hello included, over every connection
of the call. A background job counts for its whole life. When the budget is spent, the
proxy cuts the connection and refuses new ones.

The proxy checks only the first TLS hello. A second hello after a HelloRetryRequest, a
TLS 1.2 renegotiation and the `:authority` of HTTP/2 are not checked.

### The allow list

`network.allow` holds presets, host names and `*.suffix` entries. The default holds the
six presets:

| Preset | Hosts |
|---|---|
| `@crates` | `crates.io`, `index.crates.io`, `static.crates.io` |
| `@npm` | `registry.npmjs.org`, `registry.yarnpkg.com` |
| `@pypi` | `pypi.org`, `files.pythonhosted.org` |
| `@go` | `proxy.golang.org`, `sum.golang.org` |
| `@github-read` | `github.com`, `codeload.github.com`, `objects.githubusercontent.com`, `raw.githubusercontent.com`, `release-assets.githubusercontent.com` |
| `@pacman-mirrors` | the hosts of the `Server =` lines of `/etc/pacman.d/mirrorlist` and of each file that an `Include =` line of `/etc/pacman.conf` names; empty when the files do not exist |

An entry of `allow` allows port 443. Write a name in lower case and in its ASCII
(`xn--`) form; `*` alone and a suffix of one label, such as `*.com`, are refused. efrd
reads the pacman files at start, at a reload, and again when one of them changed (at
most once a minute). `network.deny` holds entries that no command reaches; it wins
over the allow list and over every host grant. `[[network.hosts]]` adds a host with
options, and only an editor changes it:

```toml
[[network.hosts]]
host = "mirror.lan"
port = 8080
http = true       # plain GET and HEAD too
private = true    # it may resolve to an address of your LAN
```

To add a company registry or a `GOPROXY` host, add its host to `network.allow` (or to
`[[network.hosts]]` for another port), and set the registry in the tool's own config
as usual. The proxy variables of the call stay in front of it.

An entry of the allow list carries only HTTPS, and plain HTTP with `http = true`. It
never carries ssh: with no grant, the proxy cuts a tunnel to a listed host on port 22
when the first bytes are not TLS. The agent names an ssh host in `needs.hosts`, such as
`git.corp.example:22`, and the proxy then carries one ssh tunnel for that call. This
is the same for a host that the list has on port 22: the grant of the call wins before
the list, and the call gets the strict review each time. A host that the list has on
an ssh port with `private = true` opens the whole network for the call, because the
proxy refuses a private address for an ssh tunnel.

A change of `allow`, `deny` or `[[network.hosts]]` reaches every running call at once.
A change of `mode` applies to the next call; a running background job keeps its
proxy until it ends. `network.mode = "none"` and a running job: `efr jobs stop` ends
it.

### Hosts that are not on the list

- A host that is not on the list gets 403 from the proxy, also a host of a URL that
  the line shows. efr does not read the line for hosts. The command's output then has
  a note, such as `[efr: the network proxy refused other.test:443: not on the allow
  list. To reach a host, call shell again with needs.hosts; name the port when it is
  not 443, such as github.com:22.]`, and the model can ask
  for the host with `needs.hosts`. That need is a `host` exit with a grant of that one
  host and port for that one call. The record of that next exit says that the proxy
  refused the host (`refused_by_proxy`). This is a fact, never your permission. A host
  that a deny holds (`network.deny`, or a credential of "Credentials", below) gets the
  note `efr denies this host for this command ... A host grant does not help`, and it
  never counts as `refused_by_proxy`.
- A tool that does not use HTTP, such as `nslookup`, `dig`, `ping`, `traceroute`,
  `nc` or `socat`, finds no route in the sandbox, and efr tells the model (F3, "What
  efr tells the agent"). It needs `needs.network`, which opens the whole network with
  no proxy, with your clear request. A `needs.hosts` entry of `localhost`, a private or
  link-local address, or a port other than 443 and 80 that is no ssh port opens the
  whole network too.
  This is the route for a service on your machine or your LAN, and for a client that
  does not read the proxy variables, such as `psql`, `redis-cli` or Java. Such a host
  never counts as on the allow list. A dev server that your browser must reach does
  not need this route: the model starts it as a background job, and efr forwards its
  port (see "Ports of a job").
- `ssh`, `scp`, `sftp`, `rsync`, `autossh` and git over ssh need the ssh port of
  their host: `needs.hosts` with `host:22`, or `ssh://host:2222` for another port,
  gives the call one tunnel to that host and port through the proxy, on the strict
  route. ssh reaches it through the `ProxyCommand` that efrd puts in the call's ssh
  config ("Logins"). The proxy checks the address (a global address only) and the
  upload budget, not the bytes of the tunnel. An entry of the allow list for the host
  changes none of this. A host of your LAN or tailnet resolves to a private address,
  which the proxy refuses, so it needs `needs.network`, as `mosh` does for its UDP.
  `ssh://host:443` is an error, because the proxy carries only TLS on port 443. The
  ssh login is a grant of its own ("Logins"). A run of `ssh` outside the sandbox needs
  `needs.outside`.
- `git push` and a publish run in the sandbox with the grants of their hosts and their
  login. With a login grant, a publish runs only by name.

### Refusals

A command that the proxy refused shows a dim line under its result, such as
`network: blocked other.test:443 (not on the allow list)`, and the model reads a note
with the reason. A background job lists its refusals in the line of its end. The
proxy keeps at most 32 records for each call, one for each host, port and reason,
with a count; `and N more` counts the rest.

| Reason | Why |
|---|---|
| `not on the allow list` | the host is not on a list, and no grant of the call names it |
| `denied for this command` | the deny list holds the host, or efrd denies it for the call because a file or a credential helper can give the call a token for it (see "Credentials"); no grant opens it |
| `a private address` | the name resolves to a local or private address |
| `the TLS name differs from the host` | the server name of the TLS hello is not the host |
| `not TLS` | no TLS hello with a server name, or a hello that asks for Encrypted Client Hello |
| `ip address` | the command named an IP address |
| `a method that is not allowed` | plain HTTP other than `GET` and `HEAD`, or a tunnel to port 80 or to a port that only an `http` entry allows |
| `bad request` | a malformed request head |
| `over the upload limit` | the call sent more than `max_upload_bytes` |
| `too many connections` | more than 64 open connections in the call |

### Credentials

The proxy lets a command reach an allowed host, so efr keeps credentials out of the
call:

- The read masks hide the credential files of git, the registries and the package
  tools (see "Read masks").
- The environment filter drops `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`,
  `GIT_CONFIG_KEY_*`, `GIT_CONFIG_VALUE_*`, names that end in `_AUTH`, and each
  variable whose value is a URL with a password, such as
  `PIP_INDEX_URL=https://user:token@...`. `sandbox.env_keep` can keep the last two
  kinds; `efr status` and `efr sandbox check` then warn about each kept name that looks
  like a secret.
- A token in a file that the sandbox must read cannot be hidden line by line. So when
  the project's `.npmrc`, `.yarnrc.yml`, `.yarnrc`, `bunfig.toml`, `.cargo/config.toml`
  or `.cargo/config`, or the git config of the project or of the command's directory
  (with `~/.gitconfig`, the XDG file and their includes, also outside a project) holds
  a password or a token for a host, efrd denies that host for the call. The output says why: `[efr: efr blocks registry.npmjs.org for
  this command: ~/p/app/.npmrc holds a credential for it. Move the credential to a file
  that the sandbox hides, such as ~/.npmrc.]`. A git `http.extraHeader` with no URL
  denies every remote host and the hosts of `@github-read`.
- git runs the same credential helpers in the sandbox, so a helper that can find a
  token there denies its hosts. A helper for one site
  (`credential.https://git.example.com.helper`, also with a path) denies only that
  site; a helper with no site, or with a site that efr cannot read (a `*` or no
  `https://`), denies the hosts of every remote of the repository.

  | Helper | What efr does |
  |---|---|
  | `!gh auth git-credential` (`gh auth setup-git` writes it) | no deny while the sandbox hides gh's token: the `hosts.yml` of gh's config dir (`$GH_CONFIG_DIR`, else `$XDG_CONFIG_HOME/gh`, else `~/.config/gh`, from the hidden shell) lies under a read mask, no `sandbox.env_keep` pattern keeps `GH_TOKEN`, `GITHUB_TOKEN`, `GH_ENTERPRISE_TOKEN` or `GITHUB_ENTERPRISE_TOKEN`, and the command has no grant of the whole session bus. Else it denies its hosts, and the note says why |
  | `libsecret`, `store` (its own files), `cache`, `manager` (Git Credential Manager) | no deny: the keyring needs the whole session bus, `~/.git-credentials` and `~/.gcm` are secrets, and the cache's socket needs a socket grant that only you approve |
  | any other `!` command, `store --file` | denies its hosts |
  | any other program, such as `oauth` or `pass-git-helper` | denies its hosts, because a credential helper that efr does not know can hand out a token; the note names it |

- hub's `~/.config/hub`, Copilot's `~/.config/github-copilot` and Git Credential
  Manager's `~/.gcm` are secrets, so a command in the sandbox cannot use their GitHub
  tokens while github.com is open.

### When the proxy closes

The proxy socket of a foreground call closes when the command ends; open connections
get 200 ms to finish. A call that runs past its timeout keeps its socket until its
result comes or its dir goes (efrd looks at each prepare of the conversation and once
an hour). A background job keeps its socket until it ends. An efrd restart ends every
job; a foreground call that runs past its timeout loses its network then.

The probe checks the bridge at each start (see "When the sandbox cannot run"). When
the check fails, contained commands have no network, and `efr status` says so.

### What the proxy cannot stop

- The proxy cannot see inside TLS. A command can send data to a host on your allow
  list, with no credentials, up to the upload budget.
- The Go module proxy fetches a missing module from its origin host, so a request
  through `@go` can carry data to another host. A `*.suffix` entry lets a command pick
  a DNS name below the suffix, which the proxy resolves.
- A CDN that serves another site by the `Host` header inside TLS widens what an allowed
  host reaches. In the probe, Fastly answered 421 and Cloudflare 403.
- A socket grant that reaches the network goes around the proxy: systemd-resolved's
  varlink socket, nscd, the Docker and Podman sockets, tailscaled and a SOCKS socket.
- Tools that send an Encrypted Client Hello, also as a decoy, such as headless Chrome,
  Electron and Playwright, cannot fetch through the proxy.

## The bus filter

Read-only system queries and desktop notifications run in the sandbox with no
review when the model names `needs.view: ["system_bus"]` or `["session_bus"]`.
Examples: `hostnamectl`, `timedatectl`, `localectl`, `systemctl --failed`,
`systemctl status nginx.service`, `systemctl --user --failed`,
`loginctl list-sessions` and `notify-send 'build done'`. Such a command reaches the
system or the session bus only through efr's bus filter, `xdg-dbus-proxy`, which lets
through only a fixed list of methods. With no such view, the call has no bus, and the
command fails with `Failed to connect to bus`. The filter runs while `dbus.proxy` is
`true`, the default. When `dbus.proxy = false` turns it off, or `xdg-dbus-proxy` is
missing, the view is an error that names `needs.bus`: the system bus goes to the
reviewer, and the session bus runs only by name.

The whole session bus runs only by name: efr refuses it with no review unless a
message of yours names the bus ("session bus", "dbus" or "d-bus"). On that bus,
the user manager (`systemd --user`) starts any program outside the sandbox
(`StartTransientUnit`), and an unlocked keyring (the Secret Service,
`org.freedesktop.secrets`) gives every secret with no prompt. The question says
`the whole session bus can start programs outside the sandbox`. A socket need of the
bus counts too: `/run/user/<uid>/bus`, and the socket of `DBUS_SESSION_BUS_ADDRESS`
in efrd's environment, such as one of `dbus-launch` below `/tmp`, also through a
link. efr does not first look for a keyring on the bus, because a keyring that starts on demand has no owner
until a program calls it. The whole system bus keeps its approver.
[`docs/adr/0013-bus-proxy-and-always-allow.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0013-bus-proxy-and-always-allow.md)
records the decision.

### Which calls get the filter

A call gets the filtered bus when the model names it in `needs.view`: `system_bus`
for the system bus, `session_bus` for the session bus. No review judges it, and efr
does not read the line for it. The view is the bus of the call, so a script of the
line gets the same filtered bus. The filter, not the line, decides what a call can do
on the bus. These are the read forms that the filter serves, with no option that
names another host, machine, root or image (`-H`, `--host`, `-M`, `--machine`,
`--root`, `--image`, `--image-policy`):

| Program | Read forms |
|---|---|
| `systemctl`, `systemctl --user` | no verb, `status`, `list-units`, `list-unit-files`, `list-sockets`, `list-timers`, `list-jobs`, `list-dependencies`, `is-active`, `is-failed`, `is-enabled`, `show`, `cat`, and `--failed` |
| `loginctl` | no verb, `list-sessions`, `list-users`, `list-seats`, `show-session`, `show-user`, `show-seat`, `session-status`, `user-status`, `seat-status` |
| `hostnamectl`, `timedatectl`, `localectl` | no verb, `status`, `show`; also `timedatectl timesync-status` and `show-timesync` |
| `notify-send` | every form except one that waits for the notification to close or for an action (`-w`, `--wait`, `-A`, `--action`): the filter lets no signal back, so such a form would wait for ever |

A `systemctl` form needs the system bus, a `systemctl --user` form and `notify-send`
the session bus. Every other bus form needs `needs.bus` (see "Exits"), such as
`systemctl get-default`, `notify-send --wait`, `busctl`, `resolvectl`, `coredumpctl`,
`nmcli` and `iwctl`. A `systemctl` that changes something, such as
`systemctl restart nginx`, and `systemctl --user enable`, need `needs.outside`.

### What the filter lets through

The built-in rules name each method by its full name and its path. These are the read
calls that efr recorded for the tools above:

| Bus | Service | Methods |
|---|---|---|
| system | `org.freedesktop.hostname1` | `Properties.Get` and `GetAll` at `/org/freedesktop/hostname1` |
| system | `org.freedesktop.systemd1` | `Properties.Get` and `GetAll`, and `Manager.ListUnits`, `ListUnitsByPatterns`, `ListUnitFiles`, `ListUnitFilesByPatterns`, `GetUnitFileState`, `GetUnit`, `GetUnitByPIDFD` and `ListJobs` at `/org/freedesktop/systemd1`; `Properties.Get` and `GetAll` at each unit |
| system | `org.freedesktop.login1` | `Manager.ListSessionsEx`, `ListSessions`, `ListUsers`, `ListSeats`, `GetSession`, `GetUser` and `GetSeat`; `Properties.Get` and `GetAll` below `/org/freedesktop/login1/` |
| system | `org.freedesktop.timedate1`, `locale1`, `timesync1` | `Properties.Get` and `GetAll` at the service's own path |
| session | `org.freedesktop.systemd1` | the same `Manager` methods, and `Properties.Get` and `GetAll` at each unit; no property of the manager itself, so its `Environment` stays hidden |
| session | `org.freedesktop.Notifications` | `Notify`, `GetServerInformation` and `GetCapabilities` at `/org/freedesktop/Notifications`, the calls of `notify-send` |

Every other method, name and path fails with `Access denied` (or `ServiceUnknown` for a
name that the filter hides), and the service never gets the call. So
`systemctl --user status` with no unit and `systemctl --user show-environment` fail.
`systemctl status <unit>` works without the process tree: `GetUnitProcesses` is not
in the list, because it shows the command lines of the processes of your machine,
which the sandbox hides. You can add it (see `[[dbus.allow]]` below).

`systemctl --user` reaches the session filter through a function of the sandbox's
shell. Before it runs `systemctl`, the function unsets `XDG_RUNTIME_DIR`, because
systemd otherwise looks only for the user manager's private socket. A script that runs
`systemctl --user` itself does not get the function, and fails.

### A call that the filter refuses

The command fails at that call, as it would with `Access denied` from the real bus.
The model reads one note with the refused call as data, such as `[efr: the bus filter
refused a call: bus=system name=org.freedesktop.systemd1
member=org.freedesktop.systemd1.Manager.StartUnit path=/org/freedesktop/systemd1. For
the whole bus for one command, call shell again with needs.bus.]`. While you follow the
turn, the view shows `bus: refused system org.freedesktop.systemd1
Manager.StartUnit`. The record of the call and the end of a job keep the refused
calls, at most 16 of them with a count.

When the model then asks for `needs.bus`, that is a `bus` exit for the whole bus, for
one call. The reviewer decides the system bus; the session bus runs only by name. The
next filtered call is filtered again.

### `[[dbus.allow]]`

`[[dbus.allow]]` adds methods to the built-in rules. It never replaces them. Only an
editor changes it; the settings tool and the `a` answer cannot.

```toml
[[dbus.allow]]
bus = "system"
name = "org.freedesktop.systemd1"
call = ["org.freedesktop.systemd1.Manager.GetDefaultTarget@/org/freedesktop/systemd1"]
```

Each `call` entry is `IFACE.MEMBER` or `IFACE.MEMBER@PATH`, and a PATH may end in
`/*`. efrd refuses an entry at start and at a reload, with its index, when it holds
`*`, `IFACE.*`, a path-only rule or an empty `call` list, when its name is not a
well-known bus name, a unique name (`:1.42`) or the bus driver, when a call is
`org.freedesktop.DBus.Properties.Set`, or when the name is a protected service:
secrets, a portal, polkit, Flatpak, kwallet or dconf. `efr config check` shows the
same errors.

Two more checks keep an entry to reads where efr can tell:

- For `org.freedesktop.systemd1`, `login1`, `hostname1`, `timedate1`, `locale1` and
  `timesync1`, an entry may add only `Properties.Get`, `Properties.GetAll`, or a
  member whose name starts with the word `Get`, `List`, `Can` or `Lookup`, on every
  interface.
- For every other service, efr refuses a member that starts with a word that changes
  the machine, such as `Set`, `Start`, `Stop`, `Restart`, `Kill`, `Enable`, `Mask`,
  `Reboot`, `PowerOff`, `Suspend`, `Lock`, `Inhibit`, `Mount`, `Create` or `Activate`,
  with or without capitals. This list is a floor, not a full guard: for these services
  efr cannot tell a read from a write. You own each method that you add.

An added method does not make a new read form: `systemctl get-default` still has its
`bus` exit. The method helps a script on a line that already has the filter.

### How the filter runs

- efrd starts one `xdg-dbus-proxy` for each filtered bus of a call, before the call
  starts, and ends it after the call. A call needs at most two, and most calls need
  none. A start takes about 1.5 ms. A background job keeps its filters for its whole
  life, with the rules of its start: a reload that removes a `[[dbus.allow]]` entry or
  sets `dbus.proxy = false` reaches only new calls and new jobs.
- The proxy runs under `efr-sbx dbus-proxy`, with its own Landlock domain, a seccomp
  filter and an fd limit: it reads only its program and its libraries, connects only
  to the two real buses, makes its sockets only in the call's `bus/` dir, and has no
  TCP. The call sees its socket at `/run/dbus/system_bus_socket` (over an empty
  `/run/dbus`) or at `$XDG_RUNTIME_DIR/bus`, with `DBUS_SYSTEM_BUS_ADDRESS` or
  `DBUS_SESSION_BUS_ADDRESS` set.
- A proxy that cannot start fails the call with a setup error. The call never gets the
  whole bus instead. A proxy that stops during a call gives the note `the bus filter
  stopped during the command`.
- On a machine with no session bus, a session read form runs with no bus, and the
  model reads `[efr: no session bus on this machine; the bus filter did not run.]`.
- efrd uses `xdg-dbus-proxy` only when root owns it and its directory, as for every
  program that efrd runs outside the sandbox. The Arch packages name it as an optional
  dependency.

### What the filter cannot do

- It checks no arguments. `Properties.Get` and `GetAll` on an allowed path read every
  property there. The properties of a session unit can show the environment of a
  transient unit, such as one that `systemd-run --user -E` started, which the sandbox
  hides.
- A client can send broadcast signals with no rule. The sender is the client's own
  unique name, so it cannot pose as a well-known name.
- The bus and polkit see the proxy, which runs in efrd's session, not your seat
  session. The built-in rules hold no method that polkit guards; `hostnamectl` asks for
  two such methods (the product UUID and the serial), and the filter refuses them, as
  the real bus does.
- A rule gives its name the right to be started by the bus. So the bus can start a
  listed service by activation. `~/.local/share/dbus-1` is a floor, so a sandboxed
  command cannot plant a service file there.
- The proxy itself runs outside the sandbox with an unfiltered connection to the real
  bus for each client. A memory bug in its parser reaches your full rights on that
  bus. The wrapper limits files, network and system calls, not what the proxy sends on
  the bus.

## Always-allow rules

An always-allow rule is your standing answer for one kind of exit: a `[[sandbox.allow]]`
table in `config.toml` (see the example below). While the reviewer decides the exits,
no question comes, so you add the rule yourself. A rule matches the grant of a need
that the model declared, and the call stays in the sandbox. Use a rule for an exit
that the reviewer refuses again and again although you want it:

```
efr sandbox allow add host download.example.org     # port 443
efr sandbox allow add host registry.example.org:8443
efr sandbox allow add write ~/notes --project ~/p/app
efr sandbox allow add socket /run/user/1000/app.sock
```

`efr sandbox allow add` shows the rule in words and asks `add sandbox.allow: write
under ~/notes? y/n`; `--yes` adds it with no question, such as from a script. A
relative path joins the current directory. efr writes the rule at the end of the file
and keeps every comment, and efrd reloads. A rule that fails efrd's floor check, such
as a write of a git dir, stays in the file but covers no call; `add` says why, and
`efr sandbox allow remove N` takes it out. You can also write the table by hand.

While you answer the exits yourself (`classifier.enabled = false`), a question can
save the rule for you. At an exit question that offers it, `a` saves a standing answer. The card shows the
key with the rule in words, such as `a always: write under ~/notes`. `a` does not
answer at once: efr shows `save rule "write under ~/notes"? y/n`, and only `y` saves
the rule and runs the call. Any other key goes back to the question. A key that you
typed before the confirm line showed never answers it.

The rule goes to `[[sandbox.allow]]` at the end of `config.toml`, and efr keeps every
comment and blank line of the file. A file with no `[sandbox]` table gets no empty
`[sandbox]` line above the rule. Then the call runs as with a "yes", and the view
shows `saved as sandbox.allow[2]: write under ~/notes`. When efr cannot save the rule
(the file is read-only, it changed three times while efr wrote it, or the rule fails a
floor check), the call still runs once, and the view shows `rule not saved: <reason>;
the command ran once`.

A later call that the rules cover runs with no question and no review, with the same
widening that a "yes" gives. The view shows a dim line, such as `allowed by your rule
sandbox.allow[2]: write under ~/notes`, and `efr history` shows `judge: always`. This
works also while you are away, in background jobs and in turns that a job notice
started: a rule is your standing answer and reads no message.

```toml
[[sandbox.allow]]
kind = "host"
host = "example.com"
port = 443

[[sandbox.allow]]
kind = "write"
under = "~/notes"
project = "~/p/app"

[[sandbox.allow]]
kind = "socket"
path = "~/.mpd/socket"
```

| Kind | Covers | Refused or disabled |
|---|---|---|
| `host` | a `host` exit whose grants are each that one host and port through the proxy (`port` is 443 when you leave it out) | a `*.suffix`, an IP address, `localhost`, a host of `network.deny`, a bad host name. A host rule never covers the whole network, so with `network.mode = "none"` it does nothing |
| `write` | a contained `write` exit whose binds all lie at or below `under`; with `project`, only in turns of that project | `under` outside your home dir, at or above `~` or a write root; at or below a floor, a mask, a secret, efr's own dirs, `projects.toml`, a synced dir or a `.git` dir; a dir that holds a built-in floor of your home, such as `~/.config`; a dir that holds more than one project; a link on the way |
| `socket` | a `socket` exit for that one socket, which is not a link | a service manager's socket, `docker.sock`, `podman.sock` and `containerd.sock`, a credential agent, a desktop socket, a bus socket, `$XDG_RUNTIME_DIR/systemd/*`, a path below a read mask, a path in efr's dirs or in a write root |

A rule covers a call only when it covers every exit of the call, and only when each of
these holds:

- The exit is one that the reviewer may judge. So a rule never covers a privilege,
  persistence, upload, desktop, masked-read, synced-folder, bus or device exit, a delete
  in a cache, `outside`, or a file tool such as `write_file`.
- The call runs in the sandbox, and each grant is narrow: one host and port, a
  contained write bind, one socket.
- Each path matches by its real path, after every link, as efrd finds it before the
  call. A path that efrd could not resolve is not covered, and neither is a socket that
  is a link.
- No floor, synced dir or project lies at or below a dir that the call would open,
  also a floor that does not exist yet. A grant of one file stays coverable, but `a`
  offers no rule for a new file that the call makes: once the file exists, a later
  write binds the file alone, and `a` then offers a rule of that file.
- No grant lies at or below a floor or a `.git` dir, by its path or by its real path.
  So a rule never covers a write to the hooks or the config of a repository in its
  dir.
- No `deny` or `ask` rule of yours (`[[permissions.rules]]`) names a path at or below a
  grant of the call, and `network.deny` still wins.

The order of the decision is: the floors, your `deny` and `ask` rules, the always
rules, the reviewer, you. The surface guard still checks the git dirs below a dir that
a rule opened, so a planted hook goes to the quarantine.

Only a terminal on your machine saves a rule. A phone gets `forbidden` for `a`, and
the question stays open. efr never writes a rule for the model, and the settings tool
cannot write `sandbox.allow`. Any program of yours that can write `config.toml` can
still add a rule: efrd reloads the file when it changes.

efrd checks each rule when it loads the file. A rule of a bad shape, such as
`under = 5`, stops efrd at start and makes a reload fail. The error names that rule
and its line, such as `sandbox.allow[2]` at line 12, also when the rules before it
are correct. A rule that fails a floor
check stays in the file but is disabled: efrd logs one warning, `efr sandbox check`
shows `sandbox.allow[1] is disabled: <reason>`, and the rule covers no call. Such a rule can
turn bad with no edit, for example when you register a new project below it.
`efr config check` checks only the shape.

`efr sandbox allow` lists the rules with their index, and `disabled: <reason>` for a
disabled one. `efr sandbox allow remove N` shows rule N in words, asks
`remove sandbox.allow[N]: <rule>? y/n`, and removes it only when entry N still holds
that rule. Then efrd reloads the file.

`[[sandbox.allow]]` covers shell commands in `auto`. `[[permissions.rules]]` with
`write allow` still covers `write_file` and `edit`; see
[`docs/permissions.md`](permissions.md), "Your rules".

## Background jobs

A background job is a command that runs on after its call and after its turn, such as
a dev server, a watcher or a slow build. The model starts one with `shell` and
`background: true`. The call answers after at most 2 seconds, sooner when the job ends
first, with the job's id (`j1`, `j2` and so on in each conversation), its output file
and what the sandbox refused it in that time (see "The start answer"). `&`, `nohup` and `setsid` in a normal
command still stop when that command ends; only a job runs on. You can also move the
agent's running shell call into a job with Ctrl+B (see "Moving a call to the
background").

### What the model asks for

- `max_minutes`: the time limit. The default is `jobs.default_minutes` (60). efr cuts a
  longer value to `jobs.max_minutes` (480), and the start result says so: `time limit:
  480 minutes (the most that efr allows)`.
- `watch`: a pattern (a regular expression of at most 200 characters) and
  `max_wakes`, the number of notices: 3 when the model names none, else 1 to 10, cut
  to `jobs.max_wakes_per_watch` (10). A job with a watch is a monitor: the tool text
  tells the model to start a log, a build, a test run or a deploy as a job with a
  watch and to end its turn. "Watch batches" below tells how the lines become notices.
- A job takes no `timeout_seconds` and no `nested_shell`, and a line that waits for
  input at the terminal cannot run as a job: its stdin is `/dev/null`. The same holds
  for a call that you move to the background: a line with `sudo`, `ssh` or another
  program that reads the terminal cannot move.

### Modes

A job can start in every mode.

- In `auto`, a job declares its needs as a call does. A job with no need starts at
  once in the sandbox. Each need goes to the reviewer, as for a normal call, and the
  record tells the reviewer that the grants last for the whole job, up to its time
  limit, while nobody watches it. The job keeps the grants of its needs until it ends.
  A view (`needs.view`) lasts for the job too, with no review.
- In `auto`, these needs never run as a job: `outside`, a login or an unmask
  (`unmask`, `env`, `keyring`, an agent's socket), the whole bus, the desktop, and a
  socket of a container engine or a service manager (`docker.sock`, `podman.sock`,
  `systemd/private`). The model gets `this cannot run as a job; run that part in the
  foreground, and the rest as a job`. Your yes does not change this: a job has no
  terminal for a password, and a process that such a grant starts would outlive the
  job.
- The one exception is the unmask of a `.env` file in the turn's project or in a
  registered project, such as for a dev server that reads it while it runs. It takes
  the strict route of a login: the reviewer allows it only with your clear request to
  run that server or tool, and the line must hold one command. A `.env` file in
  `$SCRATCH`, `/tmp` or a cache stays refused, as every other login does.
- In `cautious` and `manual`, efr asks you before each job starts. No reviewer
  decides it. An approved job runs in the exit child with your rights. efr refuses a
  job there when the line runs a program as another user (`sudo` and the like), when a
  declared write path is a file that runs code later, or when the line starts
  something that outlives the job: `systemd-run`, a `systemctl` start or enable,
  `docker run`, `podman run`, `crontab`, `at`, `batch`, linger and `busctl call`.
- In full mode, a job starts with no question and runs in the exit child with your
  rights. It refuses the same programs as `cautious`, and a delete of the whole tree
  of `~`, `/` or a directory above `~`. A declared write of a file that runs code
  later runs, as in the foreground. docs/permissions.md, "Full mode", has the rest.
- Outside `auto`, efr reads only the line: an approved job runs with your rights, so
  a program that it starts can still do these things. Only a setuid program cannot
  give it more rights.
- The question of a job names its lifetime: `runs as a job for up to 60 minutes; these
  grants stay open until it ends`. Only a terminal of yours answers it, never a phone.
  While you are away, it expires as other questions do, and no job starts.

### The start answer

The answer of a job start waits up to 2 seconds, less when the job ends before. It
then says the state of the job, what the job has, and what the sandbox refused it so
far. Most failures of a start show there, in the turn that you watch: a refused
network use, a refused host, a job that ends at once, a write that fails. Its last
line is one of these:

```
[efr: after 2 s the job still runs, in the auto sandbox with these grants: network.]
[efr: after 2 s the job still runs, in the auto sandbox with no grants. Its scripts and programs get nothing more. In that time the sandbox refused it: 3 tries to reach the network outside efr's proxy; the proxy refused api.example.com:443. Its output can be wrong. If the job needs this, stop it with job_stop and start it again with needs.network (for ping, DNS, UDP) or needs.hosts (for that host).]
[efr: the job ended after 0.4 s with exit code 1. The first lines of its output follow.]
```

A job outside the sandbox gets `[efr: after 2 s the job still runs.]`. efr does not
stop a job for a refusal: the model decides.

### How a job runs

- efrd starts the launcher itself (`efr-sbx run --job`), not the hidden shell. The job
  has no terminal and its own session, and its stdin is `/dev/null`. It runs at nice
  `jobs.nice` (19) in the idle IO class, each file that it writes can grow to at most
  4 GiB, and the kernel's out-of-memory killer takes it before your programs. A job in
  the exit child cannot gain rights through a setuid program (`no_new_privs`), also a
  job of full mode: `sudo` gets no rights there.
- The job gets the environment of the hidden shell, which the shell writes to a file
  at each prompt where it changed, and starts in the hidden shell's directory. The
  launcher sets `SCRATCH` to the conversation's scratch dir in every job. A job in
  the exit child also gets the variables that place efr's own dirs (`EFR_HOME`,
  `EFR_RUNTIME_DIR`, `EFR_DATA_DIR`, `EFR_CONFIG_DIR` and `EFR_STATE_DIR`) that efrd
  has, so an `efr` in it reaches the efrd that runs it. A contained job never gets
  them.
- A contained job writes where the sandbox of its turn writes. Its tool caches are
  layers of its own on the disk, so a job never makes a foreground call wait, and efr
  never applies the deletes of a job in your real caches. The private `/tmp` is the
  conversation's.
- In a contained job, every git dir of the plan and every git dir that efr finds in
  the roots at the start is read-only. A job cannot commit; the model commits in the
  foreground. The surface guard checks a running job every 5 minutes and before each
  contained call whose roots meet the job's. A changed git setting or hook goes to
  quarantine at once, and the job stops (`stopped: it changed git settings`, or
  `stopped: it made ~/.config/autostart (quarantined)` for a new protected path).
- efrd reads the job's output from a pipe and writes `$SCRATCH/jobs/<id>.out`: the
  first 1 MiB and the last 8 MiB, with `[N bytes omitted]` between them. Every
  contained call reads `$SCRATCH/jobs` but cannot write it, so no command can change
  or replace a job's output. Snapshots leave the dir out. efr removes the output of a
  job 7 days after its end, and keeps at most 20 outputs of ended jobs in each
  conversation. Some programs keep their output in a buffer when it goes to a pipe:
  run them with `stdbuf -oL` or their own flag for line output.
- At most `jobs.max_running` (4) jobs run in a conversation, and
  `jobs.max_running_daemon` (16) in all. A start above a limit fails, and the model
  gets the list of running jobs. `jobs.enabled = false` refuses every new job; running
  jobs run on.

### Ports of a job

A dev server that the model starts as a background job is reachable from your
machine. When a contained job listens on a TCP port of its loopback, efr listens on
the same port of your `127.0.0.1` and sends each connection to the job's server. So
`http://localhost:8765` in your browser opens the job's server on port 8765. Nobody is
asked: a forward only lets your programs connect to the job. The job gets no new right
on your machine and no new route out.
[`docs/adr/0016-job-port-forwarding.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0016-job-port-forwarding.md) records the
decision.

- **Which jobs.** A job that runs in the sandbox in `auto`, with `network.mode =
  "none"` or the proxy. A job in the exit child (outside `auto`, in full mode, or an
  approved `outside` job) and a job with a grant of the whole network already listen
  on your loopback, so they get no forward. A job with the network view cannot listen.
  A foreground call gets no forward: its servers stop when the call ends. A
  foreground call reaches the forwarded ports of the jobs of its conversation (see
  "Other calls", below).
- **How efr finds a port.** A small helper in the job, `efr-forward`, reads the job's
  own TCP tables every half second. It has its own Landlock domain and seccomp filter:
  it cannot read files, bind or listen, and it connects only inside the job. A port
  counts when it listens for 1 second. A port in the job's range of ephemeral ports
  (32768 to 60999 by default) counts after 10 seconds, so a test server on port 0
  that lives a short time gets no forward. efr reads a listen on `127.0.0.1` and the
  rest of `127.0.0.0/8` (also in the IPv6 form `::ffff:127.0.0.1`), `0.0.0.0`, `::1`
  and `::`. When the same port listens on IPv4 and IPv6, efr makes one forward and
  connects over IPv4.
- **Ports that efr never forwards.** A port below 1024. Port 3128 of a proxy job,
  where the bridge listens: a forward would give your programs the job's proxy
  grants. The ports of these services, where a client can send a password or a token
  first: 1080, 1433, 1455 (`efr login openai`), 1521, 2181, 2375, 2376, 2379, 3128,
  3306, 4222, 5432, 5672, 5984, 6379, 6443, 7474, 7687, 8086, 8118, 8200, 8384, 9042,
  9050, 9092, 9150, 9200, 10250, 11211, 11434 and 27017. More than 8 ports of one job,
  and more than 32 ports of all jobs. efrd checks each port again, because it does not
  trust the helper in the job.
- **A port in use.** efr listens only on `127.0.0.1`, never on `0.0.0.0` or `::1`,
  and only on the same port. When another program of your machine uses the port, efr
  does not forward it. A server of yours that listens on `::1` or `::` with that port
  counts as in use too: a browser tries `::1` first for `localhost`, so the URL would
  open your server, not the job's. A port that another job holds is in use as well.
- **Who can connect.** Only the programs of your own user. efrd reads the owner of
  each connection in the machine's `/proc/net/tcp`, and closes a connection of another
  user at once.
- **How long.** The port stays the job's until the job ends, also while its server
  restarts, such as under a watcher. A connection in that time closes at once. The
  forwards end when the job ends, when efrd stops, and at a reload that sets
  `jobs.forward_ports = false`. A later `true` does not open them again for a running
  job. A restart of efrd keeps no forward. At most 64 connections of one job are open
  at one time. efr copies the bytes and reads none of them.
- **UDP.** efr forwards TCP only.
- **The model.** The start result of a job with forwards tells the model that efr
  forwards its ports, so it gives you the URL. Then the model learns the outcome of
  each port. Before its next request, also in the same turn, efr adds a note that says
  that it comes from efr, not from you:
  - `efr: job j1 listens on 127.0.0.1:8765; forwarded: the user can open
    http://localhost:8765, and your contained calls reach it at 127.0.0.1:8765.`
  - `efr: job j1 listens on 127.0.0.1:8767; not forwarded: 127.0.0.1:8767 is in use on
    this machine. The user cannot open it in a browser, and your calls do not reach
    it; choose another port.` The same form gives a port of another job, a port that efr
    never forwards and the limits.
  - `efr: job j1: port 8765 is no longer forwarded (jobs.forward_ports is off). The
    user cannot open it now, and your contained calls do not reach it.`

  The model reads each outcome once. A note does not start a turn: when no turn runs,
  it waits for your next prompt. The `jobs` tool shows the outcome of each port of a
  running job, such as `ports 8765 -> http://localhost:8765; 8767 not forwarded:
  127.0.0.1:8767 is in use on this machine`.
- **Other calls.** A later contained call of the same conversation reaches the job's
  server on the same port of its own `127.0.0.1` and `::1`, so `curl
  http://localhost:8765` in a call checks the dev server that the model started. Nobody
  is asked, and no `needs.hosts` entry is needed: efr knows the forwarded ports of the
  conversation, so a URL on `localhost`, `127.0.0.1` or `[::1]` with such a port is no
  `host` exit. When a call names the port of a job that started to forward less than 3
  seconds ago and does not forward that port yet, efr waits for the forward up to the
  rest of the 3 seconds before it decides the call. Each call has its own network
  namespace, so a small helper in the call, `efr-reach`, listens on those ports there
  and sends each connection to efrd. efrd finds the job by the call's conversation and
  the port on each connection, and opens the connection inside the job through its
  forwarder. efrd never opens a connection on your machine for a call.
  [`docs/adr/0017-busy-shell-and-call-reach.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0017-busy-shell-and-call-reach.md)
  records the decision. The rules:
  - Only a contained foreground call in `auto` with a network namespace of its own,
    with `network.mode = "none"` or the proxy, while `jobs.forward_ports` is on and a
    job of the conversation forwards a port. A job, a call in the exit child, and a
    call with the whole network or the network view get no reach. A call that you move
    to the background loses its reach at the move. A call in the exit
    child or with the whole network reaches the forward on your `127.0.0.1` anyway.
  - Only the ports that efr forwards for a running job of the call's own conversation.
    A port of another conversation's job and a port that efr did not forward stay
    closed in the call (`connection refused`).
  - The helper listens on the ports of the start before the command runs, so in the
    call those ports are in use: a server of the call cannot bind them. A port that a
    job forwards while the call runs comes too, unless the call listens on it first;
    then it stays the call's.
  - When the job's server stops or the job ends, a new connection to its port is reset
    at once, as on your machine. A call has at most 32 connections at one time, so
    the job keeps room for your browser.
  - The helper has its own Landlock domain and seccomp filter: it reads no file, opens
    no TCP connection and runs no program. When it cannot start, the call runs with no
    reach, and nothing fails.
  - A call can use a job's grants through a server of the job that relays requests,
    such as a dev proxy. That is no new path: a call and a job of one conversation
    share `$SCRATCH`. The job's proxy budget still counts each byte that leaves.
  - A reload that sets `jobs.forward_ports = false` turns the reach off with the
    forwards, also for a call that runs at that time.
  - A port that a job of the conversation listens on, but that efr does not forward:
    the port is in use on your machine or by another job, efr never forwards it, a
    limit stops it, or a reload stopped it. A contained call does not reach the job
    there, and the whole network would reach another program on your machine, not the
    job. So in `auto`, efr does not run a line that names such a port on `localhost`,
    `127.0.0.1` or `[::1]` (also in `needs.hosts`), and asks nobody. The model reads
    why, such as `efr: port 8767 of job j1 is not forwarded: 127.0.0.1:8767 is in use on
    this machine. Your contained calls do not reach the job on this port, and full
    network would reach another program on this machine, not the job. efr did not run
    this call. Stop job j1 and start the server on another port.` When the job started
    to forward less than 3 seconds ago, efr first waits for the outcome of the port, as
    for a forward. The text names only the jobs of the call's own conversation: a port
    that a job of another conversation holds is `in use on this machine`. A port of no
    job of the conversation, also a port of a job that ended, still asks for the whole
    network. In `cautious`, `manual` and full mode, each call runs outside the sandbox
    already, so this rule does not apply there.
- **The record.** Each forward and each port that efr does not forward is one
  `job_port_forwarded` event of the conversation (see "What you see").

### How a job ends

A job ends when its command ends, when the model stops it (`job_stop`), when you stop
it (`efr jobs stop <id>`, or Ctrl+X in the input row of a followed turn), at its time
limit, when the surface guard stops it, or when efrd stops. A job that a full call
started also stops when a config reload turns full mode off (`stopped: full mode was
turned off`). Esc and the end of a turn never stop a job. The time limit counts the
time on the clock, so a suspend counts too.

A stop sends SIGTERM to the job's processes, then SIGKILL after a short wait. Then efrd
ends every process that still has the job's session (the sweep), and every process of
the job's cgroup (see "The cgroup of a job"). The end names the
processes that may still run, and a launcher that efr lost. When efrd stops, it stops
every job. When efrd dies, each launcher sees that and stops its job. At the next
start, efrd records each job that the last efrd left as `stopped because efrd
restarted`, checks its git surface, and ends what is left of it. The terminal of the
job's conversation gets that end line at its next prompt.

### The cgroup of a job

When efrd runs as its systemd unit with `Delegate=yes` (the unit of `just install` and
of the AUR packages from 0.0.5), each job runs in a cgroup of its own (ADR 0021). At its
start efrd moves itself into `<unit>/daemon`, and each job gets
`<unit>/jobs/<conversation>-j<n>`. efrd puts the launcher there before the job starts
anything, so every process of the job is in it. A call that you move with Ctrl+B moves
into its own cgroup at the move, with every process below its shell.

- The end of a job kills every process of its cgroup (`cgroup.kill`), also a process
  that left the job's session with `setsid`. The sweep of the session still runs too.
- `efr jobs list` shows the memory and the CPU time of each running job, such as
  `(183.5 MB of memory, 42.1 s of CPU)`, and the model's `jobs` tool shows them too.
- When efrd cannot give a job a cgroup, the job runs as before, held by its session
  only, and `efr jobs list` says why, such as `(no cgroup: efrd's cgroup is not
  delegated (Delegate=yes))`: efrd runs by hand or in a test, the installed unit has no
  `Delegate=yes`, the machine has no cgroup v2, or efrd could not ask systemd. systemd's
  user manager marks no delegated unit, so efrd asks it once at start with
  `systemctl --user show` of its unit (only a `systemctl` in a dir that only root
  writes, at most 2 seconds); a missing `systemctl` or no answer means no cgroup. After
  you install the new unit, run `systemctl --user daemon-reload` and restart efrd.
- A job in the exit child runs as you, and you own the delegated cgroups. Such a job
  can move its own processes out of its cgroup on purpose. The sweep of the session and
  the peer check of efrd's socket still apply to it.

### Notices and wake turns

When a job ends, or a line of its output matches its `watch` pattern, efr tells the
model with a job notice. A notice is never your input: it holds the line `efr: this is
a job notice, not a message from the user; no human input has occurred.`, it never
answers a question, and it never counts as your permission. efr escapes the job's output in it and removes control and
format characters. A notice never enters a running turn. It waits until the turn ends.

- Each watch notice and the end notice hold what the sandbox refused the job: the
  hosts that the proxy refused (F1), the sends that found no route (F3), and in the
  end notice the calls that the bus filter refused (F2). So an alert of a watch and
  its cause reach the model together.
- A contained job gets one notice of its own when its first send that finds no route
  comes after the start answer. A job whose start answer already told refused sends
  gets no such notice: its watch notices and its end notice tell the count. efrd reads
  the counters of a running job every 5
  seconds until the first hit, and the notice comes at most once for a job. It starts
  a turn as a watch notice does and counts in the same limits. Its text holds no word
  from the sandbox: `[efr: job j3 hit the sandbox 40 s after its start: it tried 5
  times to reach the network outside efr's proxy (ping, DNS, UDP, or a tool that does
  not use the proxy). The job still runs, and its output can be wrong. If the job needs
  this, stop it with job_stop and start it again with needs.network.]`. A host that
  the proxy refused gets no notice of its own, because a dev server that calls a
  telemetry host would start a billed turn: a job that polls such a host with no watch
  learns of it at its end.
- When the conversation is idle, the notice starts a short turn of its own, a wake
  turn, marked `↪ job j3: a job notice started this turn (not your input)`. This
  occurs in every mode. The wake turn runs in the mode of your newest prompt, or in
  the mode of the job's turn when you sent no prompt since. Outside `auto`, its
  commands ask you as in any turn of that mode.
- At most `jobs.max_wakes_per_hour` (6) wake turns start in a conversation in an hour,
  and `jobs.max_wakes_per_hour_daemon` (12) in all. efr counts them over restarts. 0
  means that notices never start a turn. The limit of all conversations is shared, so
  the jobs of other conversations can use it up and hold a report that you asked for.
  A conversation at its own limit never asks the shared limit. The notice that a limit
  holds (`job_notice_held`) records which limit held it and its number, and its row
  says so: `job j7 waits for your next prompt · the hourly limit of all conversations
  (12) is reached`, or `this conversation reached its 6 notice turns this hour`. With
  a limit of 0 the row names the key, such as `jobs.max_wakes_per_hour_daemon is 0`.
- A wake turn runs at most 20 tool calls. A job that a wake turn starts starts one more
  wake turn, so the model can report how the job ended. A job of that second wake turn
  never starts another turn: its notices wait for your next prompt (`(job of a wake
  turn)`), and the second wake turn tells the model so. Each wake turn counts
  against the limits of the hour.
- One turn takes at most 10 waiting notices and 32 KiB of their text.
- A question in a wake turn waits only `presence.away_wait_secs`, unless a client of
  yours that can answer it follows the conversation. Its summary starts with `(job
  notice turn)`, also for the model's question (`ask_user`). The reviewer's refusals
  count on from one wake turn to the next, until a turn of yours.
- A notice of a job that ended at a restart of efrd never starts a turn. It rides in
  your next prompt.
- A job that you stop also starts a wake turn. Only two notices never start a turn.
  The notice of a job that the model stopped, because the model read the output when
  it stopped the job. And the notice of a job that efrd stopped because full mode went
  off, because a wake turn would run in the mode that you just turned off. Such a
  notice rides in your next prompt.

### Watch batches

A watch reads the job's output line by line, as efrd writes the output file. The lines
that match its pattern come to the model in batches:

- The first matched line opens a window of 1 second (`BATCH_WINDOW`). The lines that
  match in that window are one batch. One batch is one `job_watch_matched` event, one
  notice, one wake and one unit of `max_wakes`.
- A batch keeps at most 20 lines: the first 10 (`BATCH_HEAD`) and the last 10
  (`BATCH_TAIL`). `dropped` counts the lines between them, and the gap is after line
  10. The output file keeps every line.
- The notice that the model reads has one `matched: <line>` row per line. All rows of
  one batch quote at most 8 KiB after the escape: each line gets an equal part, at
  least 256 bytes and at most 4 KiB. So one line keeps 4 KiB, and 20 lines keep about
  400 bytes each. With a gap,
  the row `[efr: N more matched lines between these are not shown; the output file has
  them.]` stands after row 10. Then `notices left: N`. At 0 it adds `[efr: the watch is
  over. The job runs until it ends or its time limit passes; job_stop ends it.]`.
- Lines that match right before the job ends make no notice of their own. They go into
  `job_ended` (`matched`, `matched_dropped`) and into the end notice, under `matched
  before the end:`, so a burst and an exit start one wake turn. This holds also when
  output comes for more than 2 s (`OUTPUT_GRACE`) after the launcher ended: efrd then
  cancels the reader of the matches through the job's own cancel token, and the batch
  of the last second still goes into `job_ended`. No path loses a batch.
- After the last notice the window closes. The reader does no more pattern work, and
  the job runs on until it ends, its time limit passes or `job_stop` ends it. The end
  notice always comes.
- A batch that repeats the reading of the last batch that woke the model spends no
  wake: efrd records no `job_watch_matched`, hands no notice and does not close the
  window, also at the last wake. The reading is a hash of the lines of the batch, with
  each clock time and date (`12:04`, `9:05:59`, `2026-12-14`, `2026-12-14T12:04:59Z`)
  read as one mark. efrd keeps the hash and a count of the repeats, never the lines.
  The next notice, or the end notice, tells the model `[efr: the same matched lines
  came N more times; they did not wake you]`. The lines that go into `job_ended` are
  not compared.
- Cost: per job with a watch, at most 20 lines of 4 KiB wait (80 KiB), one task waits
  for them, and efrd writes the store once per batch. A burst wakes that task once.
  The compare is one hash pass over the batch.

### What you see

- While efr follows a turn, the view shows `job j3 started · output
  $SCRATCH/jobs/j3.out · ends in 60 min` under the call, which shows `(background)`.
  It shows each end of a job of the conversation as a row in the lane with a mark of
  how it ended, such as `✓ job j3 ended after 4m 12s · npm run build` or `■ job j3
  stopped by you · npm run dev`, a batch of matched lines (`↳ job j3 matched: <line>`
  for one line, `↳ job j3 matched 20 lines (19 not shown): <first line>` for more) and
  a notice that did not start a turn (`· job j7 waits for your next prompt · the hourly
  limit of all conversations (12) is reached`). `efr history -v` names the other facts
  of an end under its row, such as the size of the output. A notice that rides in the
  turn of your next prompt opens that turn with the row of its job.
  [Background jobs](use/jobs.md#the-rows-of-a-job) has all rows.
- When efr forwards a port of a job, the view shows `· job j1 listens on
  127.0.0.1:8765 -> http://localhost:8765`, with the URL as a link where your terminal
  shows links (`job j1 listens on [::1]:5173 -> http://localhost:5173` for IPv6). A
  port that efr does not forward shows why: `job j1 listens on 127.0.0.1:8765; not
  forwarded: 127.0.0.1:8765 is in use on this machine` (or `in use by job j2`),
  `...; not forwarded: efr does not forward port 6379 (a service port)`, `...; not
  forwarded: the job forwards 8 ports already` and `efrd forwards 32 ports already`.
  A reload that turns forwards off shows `job j1: port 8765 is no longer forwarded
  (jobs.forward_ports is off)`. A terminal that does not follow the conversation
  shows the row above its prompt. `efr history` shows it too.
- A terminal that does not follow the conversation shows the row of each job and each
  job notice turn above its prompt, at once at a waiting zsh prompt, else at the next
  prompt. The plugin runs `efr notice` for them, which writes the rows in the form of
  the turn view: a job row, or the head row of the turn, its work, its answer cut to
  its room, and its end rows. When `efr notice` writes nothing within 1 second, the
  plugin prints the plain line of efrd, such as `job j3 ended after 4m 12s · npm run
  build` or `efr: job notice turn finished (job j3): <title>; ,last shows it`. The
  plain line of a failed wake turn has its head, `efr: job notice turn failed (job
  j3)`, in the error colour and the rest muted (docs/use/turn-view.md, "Notices at a
  waiting prompt"; ADR 0032).
- A notice file that is older than your shell does not show: it belongs to an earlier
  terminal with the same name, such as one before a reboot. The rule works per file, so
  one new line in it also shows the older lines of that file.
- `efr jobs` lists the jobs of this terminal's conversation; `--all` lists them all.
  A running job with forwards shows its ports, such as `(ports 8765, 5173)`.
  `efr jobs stop j3` stops one and shows its last lines.
- `efr history` shows each start and end, and marks a wake turn; `--verbose` adds the
  last lines of the output and the text of each notice.

### Moving a call to the background

When a shell call of the agent takes long, such as a slow build or a test run, you can
move it into a background job with Ctrl+B in the turn view. The turn goes on at once,
and the command runs on as a job. A job notice tells the model when it ends.
[`docs/adr/0018-moving-a-call-to-the-background.md`](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0018-moving-a-call-to-the-background.md)
records the decision.

- **The key.** Ctrl+B acts while a `shell` call of the turn that you follow runs,
  whatever the input row holds: the row keeps its text. In the input row, Ctrl+B does
  not move the cursor back; the Left arrow does. While the row is empty and the call
  has run for 2 seconds, the hint of the row starts with `ctrl+b background`. In tmux,
  press Ctrl+B twice, because tmux takes the first one. The key acts only on a call
  that does not start a job and does not wait for your answer to a question. It does
  not act on a call of a turn that your prompt waits behind, such as a wake turn: the
  view may not have seen that call start. With no such call, a note says `no running
  shell call or command left in the hidden shell to move`. A phone cannot move a call.
- **A command left running.** Ctrl+B also moves a command that a call left running
  in the hidden shell at its timeout (see "A busy hidden shell"): in the turn view while
  no call runs, and in `efr shell` (`,shell`), whose keys line then says `ctrl+b moves
  it to a background job`. It moves only while it waits for no input, with the same
  question and the same checks as a running call. Its call answered the model long
  ago, so the model reads nothing at the move; the hidden shell is free at once, and
  the job's notice tells the model at its end. The command's file changes after the
  move do not join the turn of its call, as for any command left running.
- **The question.** A call in the sandbox moves at once, with no question. It keeps
  its sandbox, so the move allows nothing new, and your key press is the answer, also
  in `cautious` and `manual`. A call outside the sandbox (an approved exit, a call in
  `cautious` or `manual`, or full mode) asks first: `? move this command to the
  background`, the command, `it keeps running with your full rights after the turn,
  for up to 60 minutes`, and one row `as a job: ...` for each exit of the job
  decision. `y` moves it, and `n` or Esc leaves it in the turn. When the command ends
  or starts to wait for input while the question shows, nothing moves. The question
  is good for 60 seconds; after that, efr says `the question expired; press ctrl+b
  again`.
- **The checks.** efr decides the line again as a job, with the mode and the settings
  of the moment of the key press. It refuses the move in these cases, and the view
  shows `the command was not moved: <reason>`:
  - jobs are off (`jobs.enabled = false`), or the most jobs that efr allows run now;
  - the line has `sudo`, `ssh` or another program that reads the terminal (`the
    command can ask at the terminal; a job has no terminal`);
  - the line types into a nested shell, starts a shell or a REPL, or a full-screen
    program holds the screen;
  - the command waits for input now (`the command waits for input; answer it first`),
    has not started, or ended;
  - efr refuses the line as a job (`this cannot run as a job`), as for a job that the
    model starts (see "Modes");
  - a call in the sandbox holds the sandbox's cache: with `sandbox.cache_mode =
    "overlay"`, or `sandbox.keep_downloads = true`, and a cache dir that exists (`the
    call holds the sandbox's cache; it cannot move`);
  - the job decision changed between the question and your `y` (`the decision
    changed; press ctrl+b again`).
- **What the model reads.** The call answers at once with the output so far and a
  note: `the user moved this command to the background after 42s: job j3`, the output
  file, the time limit, that a notice comes when it ends, and that the hidden shell is
  new. For a call in the sandbox, the note also says that efr does not forward its
  ports and that it no longer reaches the forwarded ports of other jobs.
- **How the job runs.** The command keeps its terminal, its processes, its sandbox
  and its grants. The job owns the call's old hidden shell until the command ends;
  then efr closes that shell. The next call of the conversation gets a new hidden
  shell in the same directory. The new shell has none of the variables, functions or
  aliases of the old one. The sandbox state of the conversation stays.
  - The time limit is `jobs.default_minutes` (60), cut to `jobs.max_minutes`, from the
    move. The time before the move does not count.
  - A call in the sandbox keeps the network proxy and the bus filter of its call. It
    gets no port forwards, and it no longer reaches the forwarded ports of other jobs.
    To open a server in your browser, the model starts it with `background: true`.
  - A call in the sandbox keeps its writable git dirs. Only the surface guard at its
    end checks them, not every 5 minutes as for a contained job of its own.
  - The end of a moved call does not write the sandbox state back: the exports,
    functions and aliases that the moved command makes do not reach later calls.
  - The output file starts with the output so far. The rest comes as plain text, with
    no escape sequences. When the job cannot read the output fast enough, efr drops
    a part and writes `[efr: N bytes of output dropped]` in its place.
  - Nobody follows a job. When the moved command asks for a password, efr stops it at
    once, and the notice says so. A plain question waits, and nobody can answer it:
    stop the job with `efr jobs stop`. While it waits, `efr jobs` shows `(waits for
    input; efr jobs stop ends it)`, and the notice of its stop says that it waited for
    input.
- **How it ends.** As every job: when its command ends, when you or the model stop
  it, at its time limit, or when efrd stops. A stop sends SIGINT to the command, and
  efr closes its shell when the command did not end after 6 seconds. At the end, efr
  ends every process below the old shell, also a process that left its session with
  `setsid`, and then closes the shell. After a crash of efrd, its next start records
  a moved job as `stopped because efrd restarted`.
- **What you see.** The row of the call shows `moved to job j3 after 42s` in place of
  a result, and the row under it names the output file:
  `job j3 · $SCRATCH/jobs/j3.out`. `efr jobs` marks the job `(moved by you)`.
  `efr history` shows the move, with one line `your move covered: ...` for each exit
  that your `y` covered.

### Undo and jobs

`efr undo` refuses while a job of the conversation runs, or a job of another
conversation can write in a root of the undo, and names it. A job outside the sandbox
runs as you and can write everywhere, so it blocks every undo. The refusal says:
`job j3 runs; stop it first (efr jobs stop j3)`. When a job ends, its file changes join
the turn that started it. When the job ends after its turn, the turn has no record
after it, and the undo of that turn needs `--force` for each path. When the job ended
before its turn did, only a path that only the job changed, and no call of the turn,
is skipped without `--force`. This is also true for a call that you moved to the
background: its changes after the move join the turn of the call. A file that a later
call also changed stays with that call's turn. efr compares the project at the start
and at the end of the job, so a file that another program saved while the job ran
counts as the job's. A job's copies of files outside the
project have no "after" copy, so undo lists them as `not covered (a job wrote it)`, and
`--force` brings back the state before the job.

A job's end starts a wake turn. When that wake turn changed nothing, `efr undo` with no
`--turn` passes over it and takes back the job's turn, and the wake turn does not count
as a newer turn that blocks the undo.

## Undo

`efr undo` takes back the newest turn of this terminal's conversation that is not
undone. It shows a preview and asks `undo? y = yes, n = no`:

```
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

- Undo acts only on the paths in the turn's record: the paths that a call of the turn
  changed. A path that changed in the turn but that no call changed, such as a file
  that you saved between two calls, stays, also with `--force`, and the preview says
  `skip (changed outside the turn's calls)`. The changes row and `efr diff` count the
  same paths. A change that another conversation or you made while a call ran counts
  as the call's change (efr cannot tell who wrote it), so undo reverts it, and its
  bytes go to the undo trash first. docs/use/undo-and-diff.md, "Limits", lists each
  case.
- A path that a call and another program both changed during the turn, and a path
  that only a background job of the turn changed, are skipped with
  `changed by a job or another program; --force reverts it`. `--force` reverts them to
  the state before the turn. The changes row counts such a path. A muted row under it
  names such paths and says `efr undo --force reverts it` (or `them`), and the hint of
  the changes row counts only the paths that plain `efr undo` reverts, such as
  `efr undo reverts 2`.
- A path that changed after the turn stays, and the preview says `skip`. `--force`
  overwrites it. When only `--force` acts on any row of the preview, `efr undo`
  without it changes nothing, does not ask, and fails with a hint to use `--force`.
  A path that a snapshot left out, such as a large ignored file, is
  `not covered`: undo never writes, deletes or trashes it.
- Every file that undo overwrites or removes, also outside the project, goes to
  `~/.local/share/efr/undo-trash/<undo-id>/` first. A file that undo makes again gets
  its mode from the snapshot, without set-id bits; a `.env` with mode 0600 stays 0600.
  A directory that undo makes again gets mode 0700, because no snapshot records the
  mode of a directory.
- Undo restores the branches, tags, `refs/stash` and `HEAD` that the turn moved, from
  the mirror that efr took at the turn's first snapshot, by compare and swap. Your git
  index stays as it is. A turn that only moved refs, such as a commit and a tag, ends
  with a row that names them: `2 refs moved  main, tag v0.0.17 · efr undo reverts
  them`. Below 80 columns a tag has no word `tag`. When efr cannot keep
  the refs that an undo moves away from, the undo leaves those refs as they are, so a
  redo can always give them back.
- Undo is a stack: a turn cannot be undone while a newer turn of the conversation is
  not undone, unless `--force`. `--redo` takes back the newest undo. `--list` shows the
  turns and which are undone or stopped. `--turn` picks one, `--dry-run` only shows
  the preview, and `--yes` needs no question. Without a terminal, `efr undo` needs
  `--yes`.
- Undo refuses while a turn, a compaction or another undo of the conversation runs, and
  while a command of the conversation still runs after its timeout. A prompt that you
  send during an undo waits for it.
- An undo that stopped half way, such as after a stop of efrd, goes on at the next
  `efr undo`. Undo holds the plan lock of each project that it writes. An undo that
  stopped at a write that failed says `undo stopped: ...`, and `efr history` shows it.
  An undo that could write nothing, such as when each path changed again, leaves the
  turn as it is.
- A call that you interrupt has no snapshot after it. At the end of the turn, efr
  compares the snapshot before that call with the project, and the paths join the
  record. So the turn's row shows them, and `efr undo` reverts them with no `--force`.
  The same is true for a call whose snapshot after it failed. When that compare fails
  too, the turn says `not covered: <project> (a call did not finish)`.
- A command that runs on in the hidden shell after its call answered can change files
  after efr's last snapshot of the call. These files are in no record: the row does
  not count them, and `efr undo` leaves them, also with `--force`. The turn says
  `not covered: <project> (a call did not finish)`. A home copy whose call did not
  finish shows as `not covered: <path> (the call did not finish)`.
- A background job of the turn can also leave a project with no snapshot after the
  turn. While the job runs, the turn says `not covered: <project> (job j1 runs)`. When
  the job wrote in the project and ended in its turn, the turn says `not covered:
  <project> (job j1 wrote in it)`, or `(jobs j1, j2 wrote in it)`. efrd knows which
  jobs wrote there from the snapshot record, with no read of its store. When the job
  wrote nothing in the project and ended in its turn, the record is complete, and the
  turn says nothing of the project.
- Undo works for a turn of every mode with a snapshot. The hint `efr undo reverts this
  turn` shows only after an `auto` or `full` turn. In `manual` and `cautious`, a line
  runs in your own shell, and writes outside the project are not covered; the preview
  of such a turn says so.
- A phone cannot undo. The model has no undo tool, and `undo.*` and `snapshot.*` are
  settings that only you change.

**Deletes in auto.** `auto` does not review a delete inside the write roots, such as
`git reset --hard`, `git clean -fd` or `rm -r build`. The sandbox holds such a delete
to the write roots, and the snapshot before each call and `efr undo` bring the files
back. `sandbox.ask_destructive` has no effect: efrd logs one warning at start, and
`efr status` shows `sandbox.ask_destructive has no effect since 0.0.15: auto does not
review deletes in the write roots; efr undo brings the files back`.

Undo cannot bring back everything:

- `shred`, `git clean -x` and `-X`, `git reflog expire` and `git gc --prune`;
- files over the snapshot limits, and files that the snapshot leaves out;
- the deletes of a background job: the undo of the start turn needs `--force`;
- every delete when `undo.enabled = false` or `snapshot.enabled = false`. Then efrd
  logs one warning at start, and `efr status` shows `undo is off: auto does not review
  deletes in the write roots, and nothing brings the files back`.

The delete guard (docs/permissions.md, "The delete guard") reads each shell line of
`auto`. It only refuses, with no review:

| Target of the delete | Contained call | `outside` line |
|---|---|---|
| `~`, `/`, a directory above `~`, a system directory, a directory that holds two or more projects, efr's files, a secret or a file that runs code later | refused | refused |
| one project root | runs: the sandbox and the snapshot hold it | goes to the reviewer with the note `the line deletes the project {path}` |
| a target that efr cannot read, such as `"$BUILD"/*` | runs: the sandbox holds it | refused |
| a target that efr finds from the dir of the command: `rm -rf *`, `$PWD`, or the root of a `find` whose names go to `xargs`, such as `find ~ \| xargs rm -rf` | runs: the sandbox holds it | refused, with its path as the reason |

A refused delete is yours to run: the model gives you the command to run in your own
shell. The row says what the line deletes, such as `refused · deletes ~ (your home
directory)`, and 3 such refusals in a row stop the turn. In `manual` and `cautious`,
efr still asks you for each delete. With
`snapshot.enabled = false`, a floor file edit through `write_file` or `edit` needs
your clear request, because efr cannot copy it first.

## When the sandbox cannot run

At start, efrd runs a probe: one real launch with a self-test inside. It runs the probe
again after a reload that changes `[sandbox]`, after a launch fails, and before an
`auto` turn when the last probe failed. So a fix needs no restart.

`auto` needs every part. When one part is missing, an `auto` turn runs as `cautious`.
There is no partial sandbox. A contained call that fails to start returns an error to
the model; efr never runs it outside the sandbox.

Full mode (docs/permissions.md, "Full mode") uses no sandbox, so the probe and
`sandbox.enabled` have no effect on it: a full turn runs as full mode also where
`auto` cannot run, and it never falls back to another mode for the sandbox. It still
reads each line for the same exits, with no egress and no bus filter, and records
them. Where `auto` can run, `auto` is the safer choice.

What you see:

- `,mode auto` says at once: `efr: auto needs the sandbox; turns run as cautious:
  Landlock ABI 6 found; auto needs 9 (Linux 7.1). efr sandbox check shows more.`
- Each turn that asked for `auto` starts with a dim line: `auto is not available here;
  this turn runs as cautious: <reason>`.
- `efr status` shows the `sandbox` line always: `ready (...)` or `unavailable:
  <reason>; auto runs as cautious`, with the fix.

After the self-test passed, the probe runs a second launch with the network view and
its own checks. Each check passes only on its exact error code. `tcp4` runs first: when
a TCP socket does not fail with `EAFNOSUPPORT`, the profile is not in place, and the
self-test stops before it opens any other socket. Then `tcp6`, `udp4`, `udp6`,
`packet` and other families (`EAFNOSUPPORT`), the `ROUTE` and `SOCK_DIAG` netlink
sockets (they must open), other netlink protocols (`EPROTONOSUPPORT`), `listen` on an
unnamed Unix socket and `pidfd_getfd` (`EPERM`), a connect and a send to the probe's
abstract sockets outside the sandbox (`EPERM` from Landlock), and a socket path
(`EACCES`). A failure here is a warning, never a failure of the sandbox: `auto` still
runs, the network view is off, and `ss` and `ip` go to the reviewer. The warning says
`the network view's self-test failed, so ss and ip need a review: <check>`. efrd
builds its engine again after each probe, so the view follows the newest result.

A third launch checks the proxy's bridge with a test socket of the probe, which
answers like the proxy. `proxy_tcp`: a TCP connect to `127.0.0.1:3128`, a `CONNECT
probe.test:443`, the answer and one echoed byte. `proxy_socket_direct`: a connect to
the bound socket gives `EACCES`. `proxy_tcp_other`: TCP to `192.0.2.1:9` gives
`ENETUNREACH`. `proxy_bridge_signal`: a signal to the bridge gives `EPERM`. A failure
here is a warning too: with `network.mode = "proxy"`, efrd falls back to no network,
logs one warning, and the first contained command after each start of efrd gets the
note `efr's network proxy is off: its self-test failed; run efr status`. `efr status`
then shows `network none (proxy self-test failed)`.

While `dbus.proxy` is `true`, efrd also checks the bus filter at start and after each
probe: `xdg-dbus-proxy --version` must say 0.1.9 or newer, and one filter with the
built-in rules must start under the wrapper, write its ready byte and end cleanly. A
failure here is a warning too: the filter is off, and the commands of "The bus filter"
become `bus` exits, which is stricter, never looser: the system bus queries go to the
reviewer, and the session bus commands run only by name. `efr status` shows `bus filter on`, or
`bus filter off` with the reason. While a check runs after a reload, `efr status` keeps
the state of the last check; it shows `off` only when the new check fails. A fresh
efrd that never checked the filter shows `off` with no reason until its first check
ends.

These warnings show in `efr sandbox check` and in efrd's log; `auto` still runs:

| Warning | Meaning | Fix |
|---|---|---|
| `efr's bus filter is off: xdg-dbus-proxy is not installed; ...` | you set `dbus.proxy = true` in `config.toml`, but efrd found no `xdg-dbus-proxy` that root owns. With the default value, efr shows no warning, and `efr status` shows `bus filter off (xdg-dbus-proxy is not installed)` | Arch: `pacman -S xdg-dbus-proxy`. Other systems: a package of version 0.1.9 or later |
| `efr's bus filter is off: the installed xdg-dbus-proxy is older than 0.1.9, the first version without known filter bypasses; ...` | you set `dbus.proxy = true`, but the program is older than 0.1.9. Older versions cannot serve `hostnamectl` and the other systemd tools, and let some messages past the filter. Ubuntu 24.04 and Debian ship 0.1.5. With the default value, efr shows no warning, and `efr status` shows `bus filter off (xdg-dbus-proxy is too old)` | install 0.1.9 or later, or set `dbus.proxy = false` |
| `efr's bus filter is off: its self-test failed; ...` | the filter did not start or did not end cleanly | run `efr sandbox check`; efrd's log has the error |
| `sandbox.allow[1] is disabled: <reason>` | an always rule crosses a floor (see "Always-allow rules") | change or remove the rule: `efr sandbox allow remove 1` |

| Failure | Reason | Fix |
|---|---|---|
| no bubblewrap | `bubblewrap is not installed` | Arch: `pacman -S bubblewrap`; Debian and Ubuntu: `apt install bubblewrap`; Fedora: `dnf install bubblewrap` |
| old bubblewrap | `bubblewrap 0.6.2 found; it lacks --bind-fd` | update the package: efr needs bubblewrap 0.10.0 or newer, or a package with `--bind-fd`, such as Ubuntu 24.04's 0.9.0-1ubuntu0.3 |
| setuid bubblewrap | `bubblewrap is setuid; efr needs the unprivileged build` | install the build that is not setuid |
| user namespaces off | `unprivileged user namespaces are off (kernel.unprivileged_userns_clone = 0)` | `sysctl kernel.unprivileged_userns_clone=1` (Debian kernels) |
| AppArmor | `AppArmor blocks user namespaces for bwrap (kernel.apparmor_restrict_unprivileged_userns = 1)` | an AppArmor profile for bwrap with `userns,`, or set the sysctl to 0 |
| Landlock off | `Landlock is not enabled` | add `landlock` to the `lsm=` boot parameter |
| Landlock too old | `Landlock ABI N found; auto needs 9 (Linux 7.1)` | a newer kernel |
| kernel without the fix | `the kernel lacks the Landlock fix for disconnected directories` | a newer kernel |
| launcher in a project | `efr-sbx lies in a writable project (target/debug)` | install efr, or run efrd from outside the project |
| no launcher | `efr-sbx is not installed next to efrd` | install `efr-sbx` next to `efrd` or in `../lib/efr/` (`just install` puts it in `~/.local/lib/efr/`) |
| launcher changed | `the launcher copy does not match the installed efr-sbx` | restart efrd, so it copies the launcher again |
| probe without a report | `the sandbox launcher's probe failed: ...` | run `efr sandbox check`; reinstall efr when it fails again |
| project at `~` | `auto cannot use your home directory as a project` (per turn) | register a narrower project, such as `efr project add ~/dotfiles` |
| a dir below `/tmp` | `efr's state dir /tmp/... lies below /tmp or /var/tmp, which the sandbox replaces with its own` (also for `XDG_RUNTIME_DIR`) | keep efr's state dir (`EFR_STATE_DIR` or `EFR_HOME`) and `XDG_RUNTIME_DIR` outside `/tmp` and `/var/tmp` |
| self-test | `the sandbox let a test through: ...` | file an issue; `efr sandbox check` has the details |
| turned off | `sandbox.enabled = false` | set `sandbox.enabled = true` |

What to expect on some systems (the efr project has tested only the first row):

| System | Kernel and Landlock | User namespaces | Result |
|---|---|---|---|
| Arch Linux | 7.2, ABI 10 | allowed; bubblewrap 0.13.0, not setuid | ready |
| Ubuntu 24.04 LTS | 6.8, ABI 4 | AppArmor restricts them by default | unavailable: the Landlock ABI |
| Ubuntu 26.04 LTS | not known yet | as 24.04 | unavailable unless the kernel is 7.1 or newer |
| Debian 13 | 6.12, ABI 6 | allowed | unavailable: the Landlock ABI |
| Fedora | needs 7.1 or newer and `landlock` in the LSM list | allowed by default | ready only on 7.1 or newer |
| WSL1 | no Landlock | - | unavailable |

## Commands

`efr sandbox check` runs the probe now and prints each check:

```
$ efr sandbox check
ok    sandbox.enabled = true
ok    launcher copy /run/user/1000/efr/bin/efr-sbx (from /home/u/.local/lib/efr/efr-sbx, sha256 ok)
ok    platform linux x86_64
ok    Landlock ABI 10, errata 0xf
ok    bubblewrap 0.13.0 at /usr/bin/bwrap, not setuid
ok    launcher /run/user/1000/efr/bin/efr-sbx
ok    zsh /usr/bin/zsh
ok    every PATH entry is absolute
ok    user namespaces: the probe sandbox starts
ok    self-test: 16 checks passed
warn  ~/dotfiles/bin is on PATH and inside the registered project ~/dotfiles; it stays read-only in the sandbox
warn  the registered project ~ is your home directory; auto runs its turns as cautious
launch 3.6 ms
netview yes
network proxy
auto: ready
```

A failed check has a `fix:` line below it. The command exits with 1 when the sandbox
is not available. `netview no (the warning above says why)` means that the self-test
of the network view failed; `auto` still works. `netview off (network.netview = false)`
means that you turned the view off. `network proxy` means that contained commands
reach the network through efr's proxy; `network none` that they have no network
(`network.mode = "none"`), and `network none (proxy self-test failed)` that the proxy
is off because its self-test failed. `bus filter on` means that read-only system
queries run through the bus filter; `bus filter off` names the reason, such as
`dbus.proxy = false` or a failed self-test.

`efr sandbox allow` lists the always rules of `config.toml` with their index, and
`disabled: <reason>` for a rule that crosses a floor. `efr sandbox allow remove N`
shows rule N, asks `remove sandbox.allow[N]: <rule>? y/n`, removes it and reloads the
config (see "Always-allow rules").

`efr sandbox explain PATH` tells what a contained command can do with one path, from
the current directory:

```
$ efr sandbox explain ~/.zshrc
~/.zshrc, from ~/p/app in auto:
  read   yes
  write  no: a shell startup file (floor); a write goes to the reviewer when a message of yours names the file, and efr copies the file first, so efr undo reverts it; else you decide; a write is a persistence exit
```

`, user only` follows the exit for a kind that only you approve, such as a synced
write.

`efr paths` shows the launcher (`$XDG_RUNTIME_DIR/efr/bin/efr-sbx`, copied from the
installed `efr-sbx` and checked by SHA-256), bubblewrap, and the sandbox's state and
runtime directories. [`docs/storage.md`](storage.md) lists the files. efrd finds the
installed launcher next to its own program, else in `../lib/efr/` (so
`~/.local/lib/efr/efr-sbx` for `~/.local/bin/efrd`); it is never on `PATH`.

efrd runs the probe at start, after a change of `[sandbox]` or of the projects, after
a call whose sandbox could not start, and before an `auto` prompt while the last probe
failed. So a fix such as a new package or a sysctl needs no restart. When the result
changes to unavailable, the event log records it once (`sandbox_unavailable`).

A process that an approved command leaves behind, such as a double-forked one, can
still reach efrd's socket, because it runs outside the sandbox. efrd gives a process
that descends from a hidden shell, or that shares a hidden shell's session, only the
`read` scope: it cannot send a prompt, approve, answer input, change the config or
register a project.

## Where the time of a call goes

Each step of a call writes a debug line to the log of efrd. The line has the name of
the step (`phase`) and its time in milliseconds (`elapsed_ms`), in its text and as
fields. journald keeps the fields apart from the text, as `F_PHASE` and
`F_ELAPSED_MS`, so the text must hold them too. To see the lines of one prompt:

1. Set the log filter: `efr config set log 'info,efr_=debug'`. efrd applies it at
   once, with no restart.
2. Send the prompt.
3. Read the lines: `journalctl --user -u efrd --since -5min | grep phase=`. Under
   `just run`, efrd writes them to stderr.
4. Set the filter back: `efr config unset log`.

The steps, in the order of a call:

| Phase | What takes the time |
|---|---|
| `model_open`, `model_first_event`, `model_first_tool_call`, `model_answer` | the model: from the request to the open stream, to the first event, to the first tool call and to the end of the answer; each request has these lines. The `model_answer` line also names the `stop_reason` of an answer that ended, such as `end_turn`, `tool_use`, `max_tokens` or `refusal`, or `outcome=interrupted` or `outcome=error` for a call that did not complete and so has no stop reason |
| `provider_connect`, `provider_accepted`, `provider_first_event` | the transport of the request: a new WebSocket's handshake, then the time to the server's first event and to the first text, reasoning or tool call. The lines name the transport (`transport=http` or `websocket`), the connection (`new`, `reused`, or `pool` for HTTP) and the input (`full` or `incremental`), so you can compare the two transports |
| `requirements` | what the call needs: `real_paths` (the links of its paths) and, in `auto`, `facts` (the facts of the declared needs, such as the targets of `needs.write`) |
| `engine`, `exit_prediction` | the permission engine, and the launch for the exits of the declared needs |
| `record_started` | the event log records the start of the call |
| `approval_request`, `approval_wait` | the question, and the time until you answer it; only when efr asks |
| `tool_run` | the whole run of the tool, with the steps below |
| `shell_free_wait` | efr waits until the hidden shell is free |
| `sandbox_prepare` | the call's dir: `plan_lock`, `plan_build` and `call_dir_write` |
| `surface_before` | the record of the git settings and the files that run code, before the call |
| `sandboxed_run` | the run in the hidden shell, from the typed line to the end |
| `shell_typing` | zsh reads the typed line and starts it |
| `shell_command` | the wrapper in the hidden shell: `wrapper_snapshot` (the snapshot of your functions, aliases and options, when it is old), `wrapper_launcher` and `wrapper_apply` (the `cd` and the exports that come back) |
| `launcher_*` | the steps of the launcher: `prepare_dirs`, `plan`, `state_read`, `guard_before`, `layer_lock`, `launch_open`, `bwrap_setup`, `layers` (the cache overlays), `child` (the command), `teardown`, `records_and_state` and `guard_after` |
| `shell_check`, `shell_total` | efr reads the facts of the end of the run; the run from the typed line to its end |
| `call_dir_remove` | efr removes the call's dir |
| `record_completed` | the event log records the result |
| `tool_call` | the whole call, from the model's tool call to its result |

Then the next request to the model starts, with its own `model_*` lines.

The bench `shell_routine_calls_in_auto_cost_close_to_cautious` of efrd's tests runs
ten `true` calls in `auto` and in `cautious` with a model that answers at once. It
prints the time of each call and the time of each step per call. Run it in a release
build:

```sh
cargo build --release -p efr-sbx
EFR_TEST_SBX_BIN=$PWD/target/release/efr-sbx EFR_TEST_ZSH=1 cargo nextest run --release \
    -p efr-daemon --success-output immediate -E 'test(shell_routine_calls_in_auto)'
```

In a release build, it fails when a call in `auto` costs 40 ms more than a call in
`cautious`, or when a call costs more than 250 ms. The turns in `auto` from the
project, in `auto` from the home directory and in `cautious` take turns, so all see
the same load. A debug build compares the fastest call of each
mode, because load delays some calls but never makes one faster: it fails when the
fastest call in `auto`, from the project or from the home directory, costs 75 ms more
than the fastest call in `cautious`.

The bench `shell_call_phases_in_a_project` shows where the time goes in a project of
your choice. It runs 50 `true` calls in `auto` and prints the mean and the 95th
percentile of each step. `EFR_BENCH_PROJECT` names the project, as an absolute path;
without it, the bench makes a small git repository. It checks nothing, so it runs only
when you ask for it:

```sh
cargo build --release -p efr-sbx
EFR_TEST_SBX_BIN=$PWD/target/release/efr-sbx EFR_TEST_ZSH=1 EFR_BENCH_PROJECT=<dir> \
    cargo nextest run --release -p efr-daemon --run-ignored only \
    --success-output immediate -E 'test(shell_call_phases)'
```

Give it a copy of a project. The surface guard moves a git setting that changes while
a call runs to quarantine, also when another program changes it. The bench keeps its
runtime dir on the disk, not on tmpfs, so `call_dir_write` costs more there than in a
real efrd.

## Settings

The `[sandbox]` table of `config.toml` holds every key; [`docs/config.md`](config.md)
lists them with their defaults. Each key applies from the next call or turn. A change
of efr's settings through the settings tool still asks, in every mode but full mode,
where the config hold keeps a change that loosens permissions.

`[classifier]` controls the reviewer: `enabled` (`true`, the default, lets it decide
each exit alone; `false` asks you about every exit),
`model`, `fallback_to_turn_model`, `effort` and `timeout_secs`. `[presence]` controls
when efr counts you away: `away_after_minutes`, `away_wait_secs` and `push` (a push to
a paired phone that has push on, see [The phone app](use/phone.md#push-notifications)).
Each key applies from the next question, and none needs a restart.

`[network]` holds `netview` (default `true`): `false` makes `needs.view network` an
error that names `needs.network`. It also holds the keys of the proxy: `mode`, `allow`, `deny`, `[[network.hosts]]` and
`max_upload_bytes` (see "The network proxy"). Each applies from the next call, with no
restart; the allow and deny lists also reach the calls that run. The settings tool
marks each change that opens more as "loosens permissions": `netview` from `false` to
`true`, `mode` to `"proxy"`, a new `allow` entry, a removed `deny` entry, a new or wider
`[[network.hosts]]` entry, and a higher `max_upload_bytes`. Only an editor changes
`[[network.hosts]]`.

`sandbox.ask_destructive` has no effect since 0.0.15 (see "Deletes in auto", under
"Undo"), and a later release removes it. With `undo.enabled = false`, nothing brings
back a delete inside the write roots, and efrd warns at start and in `efr status`.

`[dbus]` holds `proxy` (default `true`), which turns the bus filter on (`false` makes
the bus views an error that names `needs.bus`), and
`[[dbus.allow]]`, more bus methods for the filter (see "The bus filter").
`[[sandbox.allow]]` holds the always rules (see "Always-allow rules"). Each applies from
the next call, with no restart; a running job keeps the bus rules of its start. The
settings tool marks `dbus.proxy` from `false` to `true` as "loosens permissions", and
it cannot write `dbus.allow` or `sandbox.allow`: only an editor, the `a` answer and
`efr sandbox allow remove` change those.

`[jobs]` holds `forward_ports` (default `true`), which forwards the ports of contained
jobs (see "Ports of a job"). A job reads it when it starts. `false` at a reload also
stops the forwards of the jobs that run, and a later `true` does not open them again.
The change from `false` to `true` loosens permissions: the settings tool marks it, and
the config hold of full mode holds it.

## Known limits

| Limit | What can happen | What efr does |
|---|---|---|
| the reviewer decides each exit alone, and it is a model | a wrong allow runs an action that you did not ask for, with no question before it; a wrong refusal costs you one more message | the reviewer reads only your messages and efr's own facts, never a file, a web page or a tool result; the request rule; the highest risks run only by name; efr refuses a delete of a tree such as `~`, and the model gives you the command; `efr undo` for what efr copied first; `classifier.enabled = false` gives the questions back |
| the reviewer never reads a file: a line that runs a program that the sandbox wrote, or that installs a file that efr could not read, such as a link from your project into a unit dir | the reviewer decides from your request and the line; when you asked for the action, code that nobody read runs with your rights | the request rule; the record tells the reviewer that the program changed in this turn; the turn-end list of files that run code later; while you answered such a question yourself, you did not see the file either |
| a bug in the kernel, bubblewrap or overlayfs | an escape | three layers; bubblewrap from your distribution; the probe at every start |
| code that the model writes and you run later (a `Makefile`, a `build.rs`, a new dependency, a project `.cargo/config.toml`) | that code runs with your rights | the turn-end list of such files; `efr sandbox check` warnings |
| a hard link that existed before, from a secret or an rc file into a write root | a write in the project changes the file outside | `efr sandbox check` warns about such files |
| command lines of other processes | the sandbox reads them, as `ps` does in `cautious` | none; do not put secrets in command lines |
| a fork bomb or a full disk | the machine slows down or fills up | none yet |
| a line that you approved in another mode changes the hidden shell | that line has your rights | `auto` calls never run model text in the hidden shell itself; the wrapper check catches a changed wrapper |
| the id on the shell marks of the hidden shell is no boundary: each hidden zsh writes a random id as `aid=<id>` on its own OSC 133 `A`, `P`, `C` and `D` marks | a command in a mode with no sandbox can read the id (`$_efr_hs_aid`) and print a mark that ends its call early | a mark with another id, or with none, is output; a contained call does not depend on the id: its nonce and its facts end it, and a mark that it prints is plain output that efr does not hold back |
| the private `/tmp` | wrong paths for you or the model | the prompt text says so; share files through `$SCRATCH` |
| a large rc file | slower calls | efr compiles large snapshots of your shell |
| the surface guard checks known places only | a deep nested repository with hooks shows only at the end of the turn | the turn-end check and list |
| a `bus` grant, or a grant of the whole network, opens more than the command needs | the approved call can use the whole bus or the whole network | the record tells the reviewer the grants of each need; a need that is wider than the request is a refusal; the whole network takes the strict route; the whole session bus runs only by name; a read-only system query and `notify-send` get the bus filter with `needs.view` instead |
| a call that needs more than the sandbox and names no need | it fails first, or prints a wrong result | the tool text tells the model to name its needs on the first call; the notes of "What efr tells the agent" |
| a read of a mask, `ss` and `ip` with no network view, the `df` of a script, a tool that fails at `socket()` | the command prints a wrong result in silence, such as an empty token file with exit code 0; a project `.env` reads as efr's comment line | the tool text names each case; no fact shows them |
| a delete inside the write roots has no review | `shred`, `git clean -x`, `git gc --prune`, files over the snapshot limits, the deletes of a job, a delete of the whole turn's project, and every delete with `undo.enabled = false`, are lost | the sandbox holds the delete to the write roots; the snapshot before each call and `efr undo`; the delete guard refuses the large trees; a warning when undo is off |
| a `curl` POST with no login to a host of the allow list | the command sends what the sandbox can read, with no review | the upload budget (`network.max_upload_bytes`, 4 MiB); secrets read as empty in the sandbox |
| a publish or a push with a token written in the line | it runs with no review, under the upload budget | the sandbox holds no login, so such a token came from you or from a reviewed call; the publish guard holds for a call with a login grant |
| a line with the socket of a container engine can hold more than one command | code that nobody read gets root on your machine when the reviewer allows the socket | the strict route; the reviewer judges that socket as `outside` and denies a line that runs a file of the project; such a socket never runs as a job |
| a job that reaches a host that the proxy refuses, with no watch | the model learns of it only at the job's end | the start answer shows a refusal of the first 2 seconds; a watch notice holds it |
| the bus filter checks no arguments | `Properties.Get` on an allowed path reads every property there, also the environment of a transient user unit | exact paths; no property of the user manager itself |
| the bus filter runs outside the sandbox with your rights on the bus | a memory bug in `xdg-dbus-proxy` reaches your full bus rights, on the session bus also `StartTransientUnit` | the distribution's program, owned by root; its own Landlock domain, seccomp filter and fd limit; one filter per call that ends with it |
| without `xdg-dbus-proxy`, or with `dbus.proxy = false`, each command that needs the session bus runs only when a message of yours names the bus | refusals, also for `notify-send` and `systemctl --user --failed` | install `xdg-dbus-proxy` 0.1.9 or later, so these commands run through the filter |
| a call with the filtered session bus can send any notification | a notice can look like one from another program | the filter lets through only the calls of `notify-send`; it cannot read or close a notice |
| a script that runs `systemctl --user` itself | it fails, because systemd looks only for its private socket | run `systemctl --user` on the line, where the sandbox's shell gives it the session bus |
| a running job keeps the bus rules of its start | a removed `[[dbus.allow]]` entry or `dbus.proxy = false` does not reach it | `efr jobs stop` ends it |
| an always rule stays open for every later call | a message or a file that steers the model can use a host or a write dir that a rule opened | narrow kinds; the floors; the confirm step; `efr sandbox allow remove N` |
| a floor that does not exist yet, below a one-time write grant such as `~/.config` with no `~/.config/autostart` | the call can make that floor; it stays until the call ends, and in a job until the next check | the launcher moves it to quarantine; always rules never cover such a dir; the reviewer sees the dir |
| `tty` and `$$` show the sandbox's view | confusing output for system work | the prompt text says so; `df`, `findmnt`, `ss` and `ip` show your machine through the views of `needs.view` |
| a call with the network view runs in your network namespace and can run any code | a gap in the seccomp profile would let it send from your machine | only Unix and netlink sockets, and only two netlink protocols; `listen` and `pidfd_getfd` refused; Landlock refuses TCP; the probe checks each refusal at every start; the view only beside `write` and `unmask` grants |
| a host program can send a datagram to an abstract socket name that a network view call binds, also with a socket in it (`SCM_RIGHTS`) | the call could receive a connected socket from a host program and send through it | it needs a host program that sends to that name on purpose; `listen` fails, so no stream service; a job ends at its time limit |
| a call with the network view sees your sockets, peers and routes | the model can learn the sites that you visit | the purpose of the view; no review judges it, and a script of the call sees the same |
| a running job keeps the network view after `network.netview = false` or a failed probe | the job reads your network until it ends | its filter is in place and the kernel does not change; `efr jobs stop` ends it |
| every contained call can list every mount of the machine through `/proc/<pid>/mountinfo` | the call learns your mounts, also those of other users and containers | none: a new procfs or `hidepid` would hide `ps` too; the mount view adds sizes only for your own mounts outside masks |
| the mount view shows how full your hidden tmpfs mounts are | the call learns numbers, not names or contents | no sizes below the masks and secrets of the call |
| the `df` and `findmnt` of the mount view work only on the line | a script or `sh -c 'df'` shows the sandbox's mounts, with no note | that output is safe; it shows the sandbox; the true view of a script needs `needs.outside` |
| a long job keeps the mount snapshot of its start | old sizes in a job's output | none |
| a hung NFS or FUSE mount, an automount | `df` could hang or mount a share | the helper ends after one second, the mount shows `-` for a minute; no `statvfs` for `autofs` and the other dummy types |
| an approved `needs.outside` line has your full rights | it can read secrets, use the network, or start a service through `systemd-run --user` that the call end cannot stop | one command per line; the strict route; never a job; the delete guard reads the line |
| a login grant reaches every program of the call | a repository's hook or the build of a publish can use the login; the call of an ssh host reaches that host and port through the proxy; the proxy checks the address and the upload budget of an ssh tunnel, not its bytes | the line must be one command; the reviewer allows a login only for an action that you asked for; the call stays in the sandbox, with no other secret and no write outside its roots |
| the keyring grant opens the whole Secret Service | the call can read every unlocked entry, not only the tool's | the reviewer allows it only for an action that you asked for, and the question says what it opens |
| a line that the model asks to run outside (`needs.outside`) runs the code that it starts, such as a repository's hooks, with your rights | code that a sandboxed command wrote can run outside | the strict review, and a note on the question |
| gh's config dir comes from the hidden shell's environment, which it writes at a prompt | the first sandboxed command after you log in, before any hidden shell had a prompt, cannot reach the hosts of gh's credential helper, such as github.com | efrd takes the dir of the newest hidden shell, since they all run your startup files; with none it denies those hosts, and the note says why; the next command works |
| Git Credential Manager can keep its plain store in another dir (`GCM_PLAINTEXT_STORE_PATH`) | a command in the sandbox can read the tokens there and use them at github.com | efr hides only `~/.gcm`; add the other dir to `permissions.secret_paths` |
| a credential helper that efr does not know | git in the sandbox cannot reach the hosts of its repository through the proxy | the note names the helper; a helper for one site blocks only that site |
| changes to your caches while an overlay uses them | old or wrong cache content in the sandbox | `sandbox.cache_mode = "tmp"` |
| no network with `network.mode = "none"`, or a host that is not on the allow list | a build that must download fails | with the proxy, the registries are on the default list; `needs.hosts` is a review for that one host; without the proxy, each host need opens the network, and `sandbox.offline_hints` tells package managers to use the cache |
| the proxy cannot see inside TLS | a command can send data to a host on your allow list, with no credentials: at most `max_upload_bytes` (4 MiB) per command, counted from the first byte of each connection | no credentials in the sandbox (masks, the environment filter, the token deny); the server name check; the cut of Encrypted Client Hello; a short default list |
| the Go module proxy fetches a missing module from its origin, and a `*.suffix` entry lets a command pick a DNS name below the suffix | data can reach a host through `@go`, or a DNS server through a name | the list check before any lookup; the budget; remove `@go` from `network.allow` when you do not need it |
| a socket grant that reaches the network: systemd-resolved's varlink socket, nscd, the Docker and Podman sockets, tailscaled, a SOCKS socket | the call goes around the proxy | a socket grant is an exit; the question names the socket |
| the proxy checks only the first TLS hello | a second hello after a HelloRetryRequest, a TLS 1.2 renegotiation or the `:authority` of HTTP/2 can name another site behind the same CDN | the budget; such fronting depends on the CDN (Fastly and Cloudflare refused it in the probe) |
| tools that send an Encrypted Client Hello, also as a decoy: headless Chrome, Electron, Playwright | their fetches through the proxy fail (`not TLS`) | none: the cut stops fronting through ECH |
| a token in a file that the sandbox must read and that is not on efr's list | the token reaches a host on your allow list | the token deny covers the project's registry files and the git config; move a token to a file that the sandbox hides |
| a foreground call that runs past its timeout | it loses its network when efrd restarts | none; a restart ends every job anyway |
| MCP servers | they run outside the sandbox | none yet |
| the host naming rule sees only the hosts of `needs.hosts` and the remotes of the turn's project | a host that a script connects to has no fact before the proxy refuses it | with the proxy, a host that is not listed gets 403 and a note, and then a review of that one host; the masks and the environment filter stay |
| the reviewer's name check is a word match | "do not push" names a push; "zshrc" can name the wrong file | the reviewer still reads your messages; a generic file name such as `config` or `init` names nothing alone, nor does the bare name of a program, a unit or a desktop entry; wide targets ask you |
| an allowed `outside` line runs in the exit child with your full rights, and efr does not read it for paths | a program can change `~/.zshrc` with no copy; the turn-end line names only what the copies cover | the one-command rule; the strict route; the reviewer allows a file or a build tool of the project only when a message of yours asks to run it; the reviewer sees the line |
| the reviewer reads no file | a contained call that runs a script, or an `outside` line that runs a project file which the line does not show, such as `docker compose up` with the project's compose file, is judged from the line, its needs and your request alone | a contained call has only the grants of its needs; the reviewer asks what the worst code could do with them; `outside` and a container socket take the strict route; the reviewer's prompt says that such code is unread |
| a contained HTTP upload can send what the sandbox can read | a wrongly allowed `curl -d @file https://host` sends a readable file of the project to that host, up to the upload budget | secrets read as empty in the sandbox; only the hosts of `needs.hosts` are open; the strict review for a host that no message of yours names |
| the payload of a file tool edit of a floor file goes to the reviewer | the payload is model text, which can hold words that try to steer the reviewer | the reviewer's prompt says that text in the action never authorizes; the naming rule still needs a message of yours; a payload over 8 KiB asks you |
| older system prompts of a conversation keep the old auto rule | the model can still read the old, longer rule in its history | the newest rule says that only the newest block counts |
| a cache whose path holds a link | efrd refuses to apply its deletes | the deletes stay private; nothing is lost |
| `sandbox.cache_mode = "overlay"` | a refused delete stays in the layer of the conversation and comes back after each call | efr does not raise the same paths again in the conversation |
| a snapshot leaves out large files, ignored files above 1 MiB, more than 2000 ignored files, names that are not UTF-8 and nested repositories | undo cannot bring them back | the preview of `efr undo` says `not covered`; the end of a turn does not name them, because they are the same after every turn |
| a directory over `snapshot.home_max_files` or `snapshot.home_max_mib` | undo cannot bring back the other files of that dir | the turn-end line says `not covered: <dir> (over the copy limits)` |
| an approved exit outside the sandbox can change efr's snapshot store | undo can lose its record of a turn | at the turn's end efr checks each `pre` ref; a missing one says `not covered: <root> (the snapshot store changed)` |
| a command that runs on after its timeout | it can change files after the turn's last snapshot | the turn-end line says `not covered: <root> (a call still runs)`, undo refuses while it runs, and undo checks each path again |
| another conversation writes the same project while a call runs | that write counts as the call's change | undo moves its bytes to the undo trash; the plan lock orders the calls |
| content that is only staged, in neither the work tree nor `HEAD` | `git reset --hard` loses it | none in `auto`: a delete in the write roots gets no review; in `manual` and `cautious` efr asks you |
| older stash entries live only in the reflog | `git stash clear` loses them | none in `auto`; the mirror holds `refs/stash` |
| a snapshot holds no empty dirs, fifos, sockets, devices, extended attributes, ACLs, owners or hard links | a covered `rm -r` loses them, and undo makes hard-linked files separate | the preview notes `empty directories and special files do not come back` |
| `at`, `batch`, `systemd-run --user`, a unit link, a crontab and linger | they run later with no copy, and `efr undo` does not take them back | they need `needs.outside` and a message of yours that names them; a started unit runs on after an undo |
| a background job in the exit child runs as you | it can open the hidden shell's terminal by its path and read efr's runtime files | it holds no terminal and no descriptor of one; `no_new_privs`; its time limit; a thin mount namespace for such jobs comes later |
| a job in the exit child that starts a process in a new session (`setsid`) and ends its own launcher, in any order | without a job cgroup (efrd not under its unit, or a unit with no `Delegate=yes`), that process can escape the stop, the time limit and the sweep; the end does not name it | the cgroup of the job (ADR 0021) kills it at the end; the sweep by the job's session ends every other process; the end names a lost launcher; efrd's socket counts each process in its unit's cgroup and below as the model's |
| a job in the exit child moves its own processes out of its cgroup on purpose | it runs as you and owns the delegated cgroups, so the cgroup kill does not reach them | the sweep by the job's session; efrd's socket counts every process in its unit's cgroup and below as the model's; a contained job has a cgroup namespace of its own |
| a job keeps the sandbox plan of its start | a new mask, secret or floor of a settings change does not reach a running job | stop the job and let the model start it again |
| a job writes a path that a later call also changes | that change stays with the later call's turn, not with the job's | undo refuses while a job writes in its roots |
| a dev server listens on the sandbox's own loopback | in a foreground call, your browser cannot reach it, and it stops when the call ends | the model starts a server as a background job, and efr forwards its port to the same port of your `127.0.0.1` (see "Ports of a job") |
| a job can listen on the port of a service that does not run at that time, such as a database, and a client of yours then sends it a password or a token first | the secret reaches the job's output, which the model reads | efr never forwards the service ports of "Ports of a job"; a port in use stays the service's, so a running service is safe; the line names each port; the job's time limit |
| a page that a forwarded server serves runs in your browser, outside the sandbox | the page uses your browser's network, and the proxy, its allow list and its upload budget do not see it; your browser sends the cookies of other local web apps on `localhost` (cookies ignore the port) to the job | the same as for any dev server; to keep those cookies apart, open `http://127.0.0.1:<port>` instead |
| a web site that you visit can read a forwarded server through DNS rebinding | the site can read the pages of the job's server | the same as for any dev server; efr does not check the `Host` header, and dev servers such as Vite check it themselves; the forward ends with the job |
| a server of yours listens only on `::1` or `::` of a port | efr counts the port as in use and does not forward the job's port | the line says `in use on this machine`; a forward would send your browser to your own server, because the browser tries `::1` first for `localhost` |
| a job's server listens on a port of the job's range of ephemeral ports (32768 to 60999 by default) | its forward comes after 10 seconds, not after 1 | none; a short test server on port 0 gets no forward |
| a contained call reaches the forwarded server of a job of its conversation | a call can use a job's grants through a server of the job that relays, such as a dev proxy | the same as through `$SCRATCH`, which the call and the job share; the job's proxy budget counts each byte that leaves; only the ports that efr forwards, only for the same conversation, and efrd checks the conversation on each connection |
| a job's output goes to a pipe | some programs keep their output in a buffer, so the output file and the notices come late | run the program with `stdbuf -oL` or its own flag for line output |
| a call that you move to the background has no launcher time limit and no lifeline of its own | when efrd hangs but does not end, nothing ends the command | efrd's clock ends it at its time limit; when efrd ends, the terminal of the old hidden shell closes and the command ends with it; `efr jobs stop` |
| a call in the sandbox that you move to the background keeps its writable git dirs | the command can change git settings or hooks until it ends, and only the surface guard at its end sees it | git and gh run in the sandbox, so a changed hook runs there too; the guard at the end moves such changes to quarantine |
| a moved command that asks a plain question | it waits with nobody to answer until its time limit | the notice of its end; `efr jobs stop` ends it |
