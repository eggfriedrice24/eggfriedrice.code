# efr-sbx

## Purpose

The launcher of the `auto` sandbox. The hidden zsh's wrapper runs
`efr-sbx run --call-dir $CALL` as a foreground job for every model call in `auto`. The
launcher checks the call dir, builds the mount plan of `efr-sandbox` from the spec that
efrd wrote, and starts bwrap. bwrap mounts no cache overlay: when bwrap's setup is
done, the inner stage waits, and `efr-sbx layers` mounts the overlays with `index=off`
and `xino=off` in the call's namespaces. A call with a network namespace of its own
waits for the helper too: the launcher opens the kernel's counters of that namespace
(`/proc/<inner>/net/snmp` and `snmp6`), and the helper sets its
`net.ipv4.ping_group_range` to the user's own group, so `ping` fails at the route and
counts. Then `efr-sbx inner` applies Landlock (ABI 9,
hard requirement) and the seccomp deny list, and runs the child shell. After the call
the launcher reads the counters once more and reports their sum as
`summary.no_route` (the no-route fact: sends that found no route, which a command
cannot hide), lists the cache deletes (the whiteouts in each upper layer, which efrd
offers to apply to the real cache), filters the records, runs the surface guard, and
writes `$CALL/apply`, the sandbox state and `$CALL/result.json`, in that order. An approved exit runs in the exit
child instead: no sandbox, the launcher is a child subreaper, and the exit child's
process tree ends with the call: SIGTERM, then SIGKILL after 2 s. A process that is
still there 2 s later (one that runs as another user, such as a root process that
`sudo` left) is named in the summary's `survivors`, the call still ends, and efrd
starts a new hidden shell. efrd runs `efr-sbx probe --json` to learn whether
`auto` can run here.

A contained call whose spec asks for the facts of a probe (spec version 5, efr's r016
plan, W4) gets them in `result.json`. With `count_stderr` the inner stage gets a pipe
as stderr in place of the launcher's stderr: a thread (`efr-sbx-stderr-copy`) copies
each byte to the launcher's stderr and counts it, and the count of the whole call, the
child shell's own lines too, is `stderr_bytes`. The launcher joins the thread after
the call's processes ended: they all die with the namespace's init, so the pipe ends.
A failed copy keeps the count; a failed join gives no count. With `check_options` the
launcher reads the trusted shell's `snapshot.zsh` (at most 16 MiB) before the call and
sets `strict_options`: true when its `builtin setopt` line turns on `errexit`,
`errreturn` or `pipefail`, false when it turns on none or there is no snapshot, absent
when the read failed. A job and the exit child ignore both.

A background job (efr's auto spec, section 3.18) is not a call of the hidden shell:
efrd starts `efr-sbx run --job` itself, with its own small environment, the job's
start dir as the working directory, a pipe as stdin (the lifeline) and the output pipe
as stdout. The launcher calls `setsid`, catches SIGTERM and SIGHUP, and reads one start
byte from the lifeline before it starts anything. On its main thread it then sets
nice to the higher of its own value and the spec's, the idle IO class, a hard file
size limit (soft and hard), SIGXFSZ ignored and an `oom_score_adj` of 1000, which
every child inherits. The job runs contained or in the exit child (with
`no_new_privs`), with the environment of `$CALL/env`, `/dev/null` as stdin and the
output pipe as stdout and stderr. A contained call, the exit child and a job of either
kind get `SCRATCH` set to the spec's `runtime.scratch`, also when the trusted shell or
the `env` file holds another value or none. A stop thread ends the job on SIGTERM or
SIGHUP, at the end of the lifeline, or at efrd's limit plus the backstop: SIGTERM to
every process of the job but bwrap's own, SIGKILL from 2 s, and it gives up at 4 s. The
bridge of a proxy job and the forwarder of a job with port forwards (named `efr-bridge`
and `efr-forward`, with the namespace's init as their parent) are spared like bwrap's
own and are not named in `background_stopped`; they end with the namespace. This is a
rule of the list only: a process that renames itself so still ends with the job.
`result.json` names the stop and the nice value. A job writes no apply and no state,
lists no cache deletes, and keeps the guard's record of its start in `$SBX/jobs/<call>`,
where `efr-sbx guard-check` reads it while the job runs.

| Subcommand | What it does |
|---|---|
| `run --call-dir DIR` | one call, contained or in the exit child |
| `run --call-dir DIR --job` | one background job that efrd started; the spec must have a job plan, and without `--job` it must not |
| `guard-check --call-dir DIR --state-dir SBXJOB` | compares a contained job's git surface with the record of its start, and checks the floors that were missing at its start, moves what breaks a rule to its quarantine, writes `guard.json`; exit status 0 with no change, 3 with a change, 1 on an error |
| `inner --policy-fd N` (hidden) | inside bwrap: starts the bridge of a proxy call, the forwarder of a job with port forwards and the reach helper of a call with a reach, waits for the cache overlays while they start, then Landlock, seccomp and the child shell; a forwarder or a reach helper that does not start leaves the job with no forwards or the call with no reach and is no setup error |
| `layers --pid N [--ping]` (hidden) | enters the namespaces of the inner stage `N`; with `--ping` it first sets `net.ipv4.ping_group_range` of the call's network namespace to its own group (a failure changes nothing else); then it mounts the cache overlays of the plan on stdin (none for an empty stdin), and sends the descriptors of their upper dirs back over its stdout, a Unix socket |
| `probe --json --dir DIR` | the checks of the spec's section 12.1 and one real launch with the self-test; when it passes, a second launch with `Grant::NetView` runs the network view's self-test, whose result is the report's `netview` (a failure there is a warning, never a failed probe); a third launch with a proxy plan runs the proxy's self-test against a socket of the probe that answers `CONNECT` with `200` and echoes, whose result is the report's `proxy` (a warning too) |
| `self-test` (hidden) | the probe's checks from inside a sandbox; the escape suite uses it for system calls a shell cannot make. With `--net-view` it runs the network view's checks: `tcp4` first, and when it does not get `EAFNOSUPPORT` no other check runs; then the other families, the netlink protocols, `listen`, `pidfd_getfd`, the host's live abstract names and a Unix socket, each with its exact errno. With `--bus-proxy --ready-fd 3` it stands for `xdg-dbus-proxy` behind `dbus-proxy`: it writes the ready byte `x` and then the checks of the bus proxy's domain on fd 3 (fd 1 is stderr, a socket in its dir, the upstream bus, `EACCES` for other sockets, writes and reads, no TCP, the descriptors 4 to 63 only). With `--proxy` it runs the checks of a proxy call: a tunnel through the bridge (`proxy_tcp`), the proxy socket (`EACCES`), another address (`ENETUNREACH`), a signal to the bridge (`EPERM`), the bridge's `/proc` files (root's, `EACCES`), its port (`EADDRINUSE`) and UDP (`ENETUNREACH`); the probe runs the first four. With `--forward` it runs the checks of a job with port forwards: a signal to the forwarder (`EPERM`) and its `/proc` files (root's, `EACCES`); `--reach` runs the same checks against the reach helper of a call. With `--echo ADDR` it runs no check: it listens on `ADDR` (port 0 for any), prints `echo <address>` and sends back the bytes of each connection, for the forwarder's tests. With `--dial ADDR` it runs no check either: it connects to `ADDR`, sends `--dial-bytes` bytes, ends the way there, reads the answer to its end and prints one `dial` line that names each error (such as `ConnectionReset`), for the reach helper's tests |
| `bridge --listen-fd 0 --socket P` (hidden) | the bridge of a proxy call: the starter runs the server (`--serve --ready-fd 1`) and exits 0 on its ready byte, else 1; the server copies TCP from `127.0.0.1:3128` inside to the call's proxy socket. `--check-dumpable` runs the server's setup and checks it |
| `connect HOST PORT` (hidden) | the `ProxyCommand` of ssh in a proxy call, which efrd puts at the end of the call's copy of `/etc/ssh/ssh_config`: sends `CONNECT HOST:PORT` to the bridge on `127.0.0.1:3128` and reads the answer head (at most 8 KiB within 30 s). On `200` it copies stdin to the tunnel and the tunnel to stdout, and exits 0 as soon as the tunnel ends, also while stdin stays open (OpenBSD `nc` waits for its stdin there, and with ssh both waited for ever). At the end of stdin it ends the write side and reads on. Another answer gives one line on stderr, `efr: the proxy of the sandbox refused HOST:PORT (REASON)` with the reason code of the proxy (`not_allowed`, `private_address`, ...; `refused` for one it does not know), `could not reach HOST:PORT (REASON)` for a 502, or `gave no answer for HOST:PORT`, and exit status 1 |
| `forward --socket P` (hidden) | the forwarder of a contained job with port forwards (`JobPlan::forward`): the starter runs the server (`--serve --ready-fd 1`) and exits 0 on its ready byte, else 1. The server reads the job's `/proc/self/net/tcp` and `tcp6` every `--poll-ms`, reports each stable loopback listen (`efr_sandbox::Debounce`) to efrd as `Listen` and `Gone` frames on the job's forward socket, and for efrd's `Open` connects inside the job and copies the bytes on a new connection to the socket; it refuses a port below 1024 and the bridge's 3128 in a proxy job (`--proxy`). `--check` runs the server's setup and checks its domain |
| `reach --socket P [--port N]...` (hidden) | the reach helper of a contained call with a reach (`SandboxSpec::reach`): the starter runs the server (`--serve --ready-fd 1`) and exits 0 on its ready byte, else 1. The server listens on `127.0.0.1` and `::1` of the call's namespace for each port of the start before its ready byte, so the call's child finds the ports taken. On the call's reach socket it sends `Hello` and a `Bound` for each listen, and takes efrd's `Reach` and `Unreach` of one address and one port during the call; it answers each `Reach` with a `Bound` (0, or the errno: `EADDRINUSE` when the call holds the port already, which then stays the call's). For each connection of the call to a listen, it opens a new connection to the socket, sends `Connect` and copies the bytes; when efrd closes that connection with no byte, the client gets a reset. It refuses a port below 1024, 3128, an address other than `127.0.0.1` and `::1`, more than 32 ports and more than 32 open connections. `--check` runs the server's setup and checks its domain |
| `dbus-proxy --dir D [--upstream B]... -- PROGRAM ARGS` (hidden) | efrd's filtered bus of a call (phase E): closes every descriptor from 3 up, moves its stdout (efrd's sync pipe) to fd 3 and points fd 1 at its stderr (`xdg-dbus-proxy` 0.1.9 prints its `--log` on stdout), changes to `D` (the call's `$CALL/bus`), sets `RLIMIT_NOFILE` to 64, `no_new_privs`, the Landlock domain `LandlockPolicy::bus_proxy` and the seccomp profile `SeccompProfile::bus_proxy`, then runs `PROGRAM`, an absolute path; a failed step exits 125 with one line on stderr, before the program runs |
| `landlock-abi` (hidden) | prints the kernel's Landlock ABI from a rule set that restricts nothing |
| `statvfs` (hidden) | efrd's helper of the mount view, outside the sandbox: the paths on stdin (NUL-separated, at most 4096), one thread each, one JSON line per path as each answers (`{"path", "ok"}` or `{"path", "errno"}`, with the device of `stat`); efrd kills it at its deadline |
| `mounts df ARGS`, `mounts findmnt-df ARGS` (hidden) | inside a call: the `df` or `findmnt --df` table of the snapshot next to the launcher (`mounts`, `mounts.json`), for the child shell's `df` and `findmnt`; the arguments are raw, so `-h` is `df`'s; exit status 2 with no output means "run the real command" |

| File | Holds |
|---|---|
| `src/call.rs` | `run`: the call dir, the contained launch, apply, state and result |
| `src/job.rs` | a job: the session, the start byte, the priority and limits, the `env` file, the lifeline thread and the stop thread |
| `src/guard_check.rs` | `guard-check`: a contained job's surface guard while it runs and after a restart |
| `src/call_dir.rs` | the call dir and shell dir checks; atomic writes |
| `src/launch.rs`, `src/launch/status.rs` | one bwrap launch: argument and policy memfds, the pipes, the status stream, the handshake with the layer helper |
| `src/layers.rs` | the layer helper: the ping range of a call with a network namespace of its own, the cache overlays, the plan's mounts inside each cache moved onto it, and the upper dirs sent back with `SCM_RIGHTS` |
| `src/no_route.rs` | the no-route counter of a call: the two counter files of the call's network namespace, opened through the inner stage and read after the call ended (`efr_sandbox::no_route_count`) |
| `src/deletes.rs` | the cache deletes: `efr_sandbox::CacheDeletes` over the upper dirs that the helper sent, read with `RESOLVE_BENEATH` and `RESOLVE_NO_SYMLINKS`; a whiteout is a character device 0/0, an opaque dir has `user.overlay.opaque` |
| `src/timings.rs` | the time of each step of a contained launch, for `result.json` and efrd's `phase` debug lines |
| `src/layer_lock.rs` | the exclusive `flock` on the conversation's layer dir that each launch holds until its overlays are gone: in the `overlay` mode, and in the `tmp` mode for the kept caches of `sandbox.keep_downloads` (`CacheOverlay::keep`) |
| `src/inner.rs` | the inner stage |
| `src/landlock.rs`, `src/seccomp.rs` | the policy of `efr-sandbox` applied with the `landlock` and `seccompiler` crates |
| `src/exit_child.rs` | the exit child as a subreaper |
| `src/finish.rs` | the records filtered for the trusted shell and the sandbox state |
| `src/guard.rs` | the surface guard: manifests, git as the config lister, the floors of the plan that were missing at the start and that a call made (`floor_created`, r017 A10; the change says whether the floor is a directory, and efrd adds what it does), quarantine. The job's record (`Saved`) keeps only the paths of the floors, so a record of an older launcher still loads |
| `src/probe.rs`, `src/probe/fixture.rs`, `src/self_test.rs` | the probe and its self-test |
| `src/fds.rs` | the only `unsafe` code: descriptor numbers the process does not own yet (ADR 0007) |
| `src/real_fs.rs` | `FsView` over `openat2(RESOLVE_NO_SYMLINKS)` |
| `src/os.rs` | the process, environment and time calls that `efr-stdx` routes elsewhere |
| `src/signals.rs` | SIGINT, SIGQUIT and SIGTSTP caught with a flag, never ignored, and blocked while the handlers are installed; whether SIGINT or SIGQUIT stopped the call; for a job, SIGTERM and SIGHUP caught through a pipe for the stop thread |
| `src/dbus_proxy.rs` | `dbus-proxy`: the wrapper of `xdg-dbus-proxy`, with no code outside safe Rust but `fds.rs` |
| `src/self_test/bus_proxy.rs` | `self-test --bus-proxy`: the checks of the bus proxy's domain, for the tests |
| `src/bridge.rs` | the bridge of a proxy call: the starter, the server with its own session, name (`efr-bridge`), no dump, Landlock domain (`LandlockPolicy::bridge`) and seccomp profile (`SeccompProfile::bridge`), and the copies, two threads per connection, at most 64 connections |
| `src/connect.rs` | `connect`: the `ProxyCommand` of ssh in a proxy call; the proxy address is a parameter, so its tests use a fake proxy on `127.0.0.1:0` |
| `src/forward.rs` | the forwarder of a job: the tables and the ephemeral range opened before its domain, its own session, name (`efr-forward`), no dump, Landlock domain (`LandlockPolicy::forward`, the TCP bind right handled with no rule) and seccomp profile (`SeccompProfile::forward`), the control connection, the poll thread, and one thread for each `Open`, at most 64 connections |
| `src/self_test/echo.rs` | `self-test --echo ADDR`: a small TCP server (and a UDP socket) in a job, for the forwarder's tests |
| `src/reach.rs` | the reach helper of a call: its own session, name (`efr-reach`), no dump, Landlock domain (`LandlockPolicy::reach`, the TCP connect right handled with no rule) and seccomp profile (`SeccompProfile::reach`), the listens of the start before the ready byte, the control connection, one accept thread for each listen, and the route of each connection, two threads per connection, at most 32 connections |
| `src/self_test/dial.rs` | `self-test --dial ADDR`: a small TCP client in a call, for the reach helper's tests |
| `src/helper.rs` | what the confined helpers share: the starter and its ready byte, the setup steps in order (close, session, name, open, not dumpable, Landlock, seccomp) with `--fail-setup`, the place limit of the connections and the copy, two threads per connection |
| `src/statvfs.rs` | `statvfs`: the sizes of the host's mounts for efrd |
| `src/mounts.rs` | `mounts`: the tables of the mount view; a variable that changes `df`'s units (`DF_BLOCK_SIZE` and the like) leaves them to the real `df` |

What the launcher writes, in order:

| File | When |
|---|---|
| `$CALL/started` | once every bind source is open and the git surface is recorded, before bwrap or the exit child starts; efrd releases the plan lock then |
| `$CALL/exit-child/` | the exit child only: copies of `snapshot.zsh` (and `.zwc`) and `line` |
| `$SBX/quarantine/<call>/<n>-<name>` and `entries.json` | each entry the surface guard moved away; `entries.json` lists `{ "from", "to" }` so efrd can move an entry back when the user keeps it. Across file systems the launcher copies at most 64 MiB per call and removes the original all the same; a file cut short is listed in the entry's `truncated`, and efrd does not move that entry back |
| `$CALL/apply` | the filtered `cd`, exports and unsets for `_efr_hs_sbx_apply` |
| `$R/sbx/<conversation>/state.json`, `state.zsh` | contained calls only, when the records were valid |
| `$R/sbx/<conversation>/config-listings.json` | contained calls only, after the surface guard, when its listings changed: git's listing of each config content that the call read. git reads the content on stdin, so a listing depends on the content alone, and the next call runs git only for a new content. A listing of another git (path, inode, size or times) is never used |
| `$CALL/result.json` | last, by a rename, after every process of the call is gone; a contained call lists its cache deletes in `summary.cache_deletes` (at most 4096 paths and 256 KiB) and counts the rest in `cache_deletes_more` |
| `$SBX/jobs/<call>/config-listings.json` | a contained job only, before its child starts: the config listings of the job's start, in the format of the shell dir's file. `guard-check` reads them and writes them back, under the job's guard lock, when its listings changed, so a check runs git only for a config content that is new since the last check. A file that is missing, too large or bad is no listing, and the check runs git for each config |
| `$SBX/jobs/<call>/surface-before.json` | a contained job only, before its child starts: the guard's record of the job's start, on disk, for `guard-check`, with the floors that were missing at the start (`floors`, left out when empty) |
| `$SBX/jobs/<call>/guard.json` | `guard-check` only: `{ "changes", "quarantined" }` |

A call that efrd moved into a job (Ctrl+B in `efr`) ends as a job does. efrd makes
the empty file `$CALL/moved` (`efr_sandbox::MOVED_FILE`) while the call runs, after
the hidden shell handed the call over, so the launcher looks for it only after the
command ended, before the first of these writes.
With the file, a contained call and an exit child write no `apply`, no `state.json`,
no `state.zsh` and no `config-listings.json`, and `state_kept` is false; `result.json`
comes as for any call. Else a call that ends an hour after its start would write the
shell state of its start over the state of every call since. The launcher reads only
that the file is there; a file that it cannot check (a link, another owner, an open
mode, a byte in it) counts as there.

A job writes `started`, its quarantine and `result.json` as above, and never `apply`,
`state.json`, `state.zsh` or the shell dir's `config-listings.json`. It writes no `launcher.pid`:
efrd keeps the launcher's pid and start time itself. Its call dir is
`$R/sbx/<conversation>/jobs/<call>`, so nothing that reads the direct entries of the
shell dir takes it for a call that still runs. The job's end guard and `guard-check`
hold a `flock` on `$SBX/jobs/<call>` while they compare and move entries; each one adds
its entries to the quarantine's `entries.json` and keeps those already there.

The child shell's contract (efr-shell's `assets/zsh/efr-child.zsh` keeps it):
`zsh -f efr-child.zsh DIR`, where `DIR` holds `snapshot.zsh`, `state.zsh` (contained
calls only) and `line`; the records go to fd 3 in the format of the spec's section 6.2.
SIGINT or SIGQUIT at any time before the line ends the child with 128 plus the signal,
and the line does not run; during the line, either signal ends the child.
Contained calls get `DIR = $XDG_RUNTIME_DIR/efr-sbx` inside the sandbox; the exit child
gets `$CALL/exit-child` with copies of the snapshot and the line. For a line with `df` or
`findmnt`, a contained call's `DIR` also holds `mounts` and `mounts.json`, the snapshot
of the host's mounts, next to the launcher itself (`DIR/efr-sbx`).

## Tier

Tier 2. A binary; nothing depends on it.

## Allowed dependencies

`efr-sandbox` (every rule of the launch) and `efr-protocol` (the wire types in the spec
and the result). Third-party crates: `landlock` 0.4.7, `seccompiler` 0.5.0 (with its
json frontend, which maps system call names to numbers), `rustix` (with `mount` for the
layer helper, and `net` for the socket pair that brings its upper dirs back),
`signal-hook`,
`clap`, `libc` (only in `src/fds.rs`), `nix` (with `signal`, for the signal mask in
`src/signals.rs`), `serde`, `serde_json` and `thiserror`.

No `efr-stdx`: it reaches tokio, and `xtask/src/deps.rs` forbids `efr-sbx -> tokio`.
The launcher is a small process in the hidden shell's foreground job, so it has no
async runtime; it reads its own environment, which is the trusted shell's.

## Invariant

- Nothing runs unsandboxed that efrd did not mark `unsandboxed` in the spec. A failure
  of any step before the child starts is a setup failure (exit status 125 and
  `setup_error`); the line never runs elsewhere.
- Ctrl+C (SIGINT or SIGQUIT) during the setup is not a failure. The launcher catches
  the signal first. A signal that comes while the launcher installs its handlers
  waits until the install is done, so it is never lost. When the signal comes before
  bwrap or the exit child starts, the launcher does not start it. When the signal
  breaks the setup, the result has the signal and no `setup_error`, and the status is
  128 plus the signal (130 for SIGINT). A signal that comes while bwrap or the exit
  child starts goes to the call's process group again.
- During a contained launch the launcher is a child subreaper. When a signal ends
  bwrap before bwrap set the parent-death signal of the namespace's init, the init
  becomes the launcher's child, and the launcher ends it with SIGKILL. Without this,
  the init holds the pipes of the launch open, and the launcher waits forever.
- Every bind source is opened with `openat2(RESOLVE_NO_SYMLINKS)`, one descriptor per
  bind, and the launcher clears `FD_CLOEXEC` on exactly the descriptors bwrap and the
  inner stage take; every other descriptor it inherited is close-on-exec.
- bwrap's stderr is a pipe to the launcher, so bwrap's messages never reach the tool
  output; the inner stage writes its own failures there before the child exists.
- `result.json` is written last, by a rename, after bwrap or the exit child and every
  process of the call are gone.
- A cache overlay is mounted only by `efr-sbx layers`, before any code of the call
  runs, with every mask, pin and floor inside the cache moved onto it. When the helper
  fails, the inner stage stops, and the call does not run. The launcher holds the
  call's mount namespace until bwrap ends, so the kernel tears the overlays down before
  the next call mounts them.
- The launcher reads an upper layer only after the call, through the descriptor that
  the helper opened, under the conversation's layer lock. It lists a whiteout only when
  the lower entry exists, never at or below a pin, a mask or a moved mount, and it never
  deletes anything itself: efrd decides and deletes.
- The launcher never runs a program from a place a call can write: git for the surface
  guard comes from a `PATH` dir outside every write root.
- A job never runs on a terminal: it has no controlling terminal, its stdin is
  `/dev/null`, and no descriptor of the launcher above 2 reaches it. It starts only
  after efrd's start byte, and it ends with efrd: the end of the lifeline stops it.
- `unsafe` code exists only in `src/fds.rs` (`xtask/src/tidy.rs` holds the allowlist).
- The bus proxy runs only confined: `dbus-proxy` runs the program only after its
  descriptor limit, Landlock domain and seccomp profile are in place, and any failed
  step ends it before the program starts. The domain limits files and network; the
  proxy still holds the user's rights on each bus that it reaches.
- The bridge of a proxy call serves only in its own sandbox. Two `Command` spawns start
  it (no `fork`): the starter waits at most 1 s for the server's ready byte, which the
  server writes only after its own Landlock domain and seccomp profile are in place, and
  the inner stage waits at most 2 s for the starter. Any other end is a setup failure,
  and the call does not run. The child's domain has no rule for the proxy socket, and
  its signal scope keeps it from the bridge.
- The forwarder of a job serves only in its own sandbox, started the same way. The
  child of the job starts only after the forwarder's starter ended, so it never runs
  beside a forwarder that is not confined yet; a starter that gets no ready byte kills
  its server. Unlike the bridge, a forwarder that does not start fails nothing: the job
  runs with no forwards, and the inner stage writes nothing about it. The forwarder
  never binds or listens (seccomp and Landlock), connects only inside the job's network
  namespace, and the child's domain has no rule for the forward socket.
- The reach helper of a call serves only in its own sandbox, started the same way. It
  listens on the ports of the start before its ready byte, and the child starts only
  after its starter ended, so the child never runs beside a helper that is not confined
  yet, and the call never holds a port of the start first. Like the forwarder, a reach
  helper that does not start fails nothing: the call runs with no reach. It runs only in
  a contained call with a network namespace of its own (`efr_sandbox::check_reach`),
  never in a job or the exit child, so a job's stop never meets it. It never opens a TCP
  connection (Landlock) or runs a program (seccomp), listens only on `127.0.0.1` and
  `::1` of the call's own namespace, and the child's domain has no rule for the reach
  socket.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-sbx
```

The unit tests need no sandbox; the seccomp tests run the compiled filters on a small
BPF interpreter for both architectures, and the Landlock TCP test restricts one thread
of its own. The integration tests (`tests/it/`: the escape suite, the network view's
escape tests in `netview.rs`, the proxy plan's tests in `proxy.rs`, the bus tests in
`dbus.rs` (socket grants that reach a bus, and the filtered bus sockets of a call, each
served by a listener of the test that stands for efrd's bus proxy, `TestBuses`), the
forwarder of a job in `forward.rs` (each job's `$CALL/forward.sock` served by a listener
of the test that stands for efrd, `TestForward`, with polls of 20 ms; the job's servers
are `self-test --echo` on port 0 of the job's own loopback), the reach helper of a call
in `reach.rs` (each call's `$CALL/reach.sock` served by a listener of the test that
stands for efrd, `TestReach`, which answers each `Connect` with an echo or a close;
the call's clients are `self-test --dial` and its servers `self-test --echo`, on fixed
ports of the call's own namespace), the end of a call that efrd moved into a job in
`moved.rs` (the test makes `$CALL/moved` before the start, or while the call waits for
a marker file of the test), the facts of a probe in `stderr_count.rs` (the count,
the same text on the launcher's stderr, a pty as the launcher's stderr that the line
sees only without the count, a snapshot line that counts, the strict options of the
snapshot, and the refusal of a spec of version 4), the behaviour
tests, the jobs, the probe, the launch cost with the cost of a job's start (also with
the forwarder), of a network view call, of a proxy call and of a call with a reach
helper, and the corpus run) drive the real launcher
with real bwrap, Landlock and seccomp. A network view test passes a refusal only on its
exact errno, and targets only the test's own listeners and abstract names; its write
checks change nothing even if they work. A proxy test gives each call a socket at
`$CALL/proxy.sock` with a test listener that stands for efrd's proxy (`TestProxy`): it
records the bytes of each connection and answers `200` and an echo, or `403`; no test
reaches a real host, and the only fixed port is 3128 inside the call. They read the launcher from
`EFR_TEST_SBX_BIN` and run `efr-sbx probe` first; without the variable, or when the
probe says the sandbox cannot run here, each prints `skipped: <reason>` and passes.
`just test-sandbox` builds the launcher, copies it to a private dir in the target dir,
probes, sets `EFR_TEST_SBX_BIN` to the copy and `EFR_TEST_SBX_REQUIRE=1`, and then a
skip fails. A test that needs a tool skips without it (`need!`), except a tool that
the gates and CI install: `require!` fails a test with `EFR_TEST_SBX_REQUIRE=1` when
that tool is missing. `ss` and `ip` (iproute2), for the network view, are such tools.
The tests run the copy, because another cargo command in the same target
dir can link a new `target/debug/efr-sbx` while a test runs it. The probe tests take
`EFR_TEST_SBX_BIN` too; without it they run the launcher that cargo built with them
(`CARGO_BIN_EXE_efr-sbx`), and then no other cargo command may build in that target
dir during the run. It also runs efr-shell's behaviour
tests on this launcher (`e2e_zsh::launcher`) and fails when they skip on a ready
machine. Every test call runs efr-shell's own `assets/zsh/efr-child.zsh` and
`assets/efr-editor`, the files that efrd installs. Every fixture lives in the target
dir's temp dir with a fake home; no test reads or writes the user's real efr dirs, and
no test uses the network.

CI's `sandbox` job runs the same tests in a VM, because the kernel of GitHub's runner is
older than 7.1. `.github/sandbox-vm.sh` boots a pinned 7.1 kernel with virtme-ng and
runs the tests of the build job's archive inside; `just test-sandbox-vm` does the same
in a container that is set up like the runner. Most of the suite's time is tests that
run one at a time, so CI splits it: six runners each boot the VM and run one sixth of
each test phase (`SBX_SHARD=K/6`, nextest's `slice` partition), and the job `sandbox`
passes when all six passed. `just test-sandbox-vm` runs everything in one VM, and
`SBX_SHARD=2/6 just test-sandbox-vm` runs one shard as CI does. The shards run only
when a changed file can change what they test (`.github/sandbox-paths.sh`). On a push
or a pull request, the
launch cost tests run with 100 calls each and no gate (`SBX_GATE=0`). The weekly run
on Monday and `just test-sandbox-vm` run them with `EFR_TEST_SBX_GATE=1`.

## Benches

The benches are ignored tests. `just bench-perf` runs them in release. They report
through `efr_test_support::bench`, a dev-dependency. The benches on the real bwrap take
the launcher from `EFR_TEST_SBX_BIN`, or else a private copy of the launcher that cargo
built with the test binary. They skip with a report line when the probe says that the
sandbox cannot run here.

- `bench_perf_launch` (`tests/it/perf.rs`): 60 calls of `true` each, plain, with the
  proxy bridge and with the reach helper, and the time of each step of the launcher
  from `result.json`.
- `bench_perf_guard_check` (`tests/it/perf.rs`): `efr-sbx guard-check` of a finished
  job with 1, 5 and 10 git configs in the project. A counting `git` on the job's `PATH`
  gives the git runs per check. Budget: no run for a check when no config changed, and
  at most one run for a check after one config changed; the slope of the check's time
  over its configs stays below 0.5.
- `bench_perf_seccomp_compile` (`src/seccomp/tests.rs`): the JSON of a profile and its
  compile to BPF, for the profiles of the call, the network view, the bridge and the
  reach helper.
