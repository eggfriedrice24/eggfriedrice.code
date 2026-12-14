# Background jobs

<!-- sources: README.md "Use" (the jobs bullet, the Ctrl+B bullet, the notice line); docs/sandbox.md "Background jobs" (all subsections, with "Ports of a job", "Moving a call to the background", "Undo and jobs", "Watch batches"); docs/permissions.md "Background jobs"; docs/config.md [jobs]; crates/efr-tools/src/shell_tool.rs (the monitor text); crates/efr-cli/src/format/jobs.rs (the batch row); crates/efr-cli/src/cli.rs (jobs); crates/efr-cli/README.md (the efr jobs row, "The input row": Ctrl+X, Ctrl+B); crates/efr-cli/src/commands/jobs.rs and its tests; docs/adr/0010-background-jobs.md, 0016-job-port-forwarding.md, 0018-moving-a-call-to-the-background.md -->

A background job is a command that runs on after its call and after its turn, such as
a dev server, a watcher or a slow build. The agent starts a job when a command takes
long or must keep running. You can also move a running command of the agent into a
job with Ctrl+B.

## How a job starts

The agent starts a job with a shell call and `background: true`. The call answers at
once with the job's id (`j1`, `j2` and so on in each conversation) and its output
file. While you follow the turn, the view shows:

```text
job j3 started · output $SCRATCH/jobs/j3.out · ends in 60 min
```

`&`, `nohup` and `setsid` in a normal command do not make a job. Their processes stop
when that command ends.

### Jobs and the permission modes

A job can start in every mode:

- In `auto`, a job names its needs as any call does. A job with no need starts at
  once in the sandbox. A need goes to the reviewer, which decides it alone, and a
  grant lasts for the whole job. `outside`, a login, the whole bus, the desktop and the
  socket of a container engine never run as a job.
- The start of a job answers the agent after at most 2 seconds, with what the sandbox
  refused the job in that time, such as a host that the proxy refused or a send that
  found no route. When a contained job first tries to reach the network outside the
  proxy later, the agent gets one notice. efr does not stop the job; the agent decides.
- In `cautious` and `manual`, efr asks you before each job starts. An approved job
  runs outside the sandbox, with your rights.
- In `full`, a job starts with no question and runs with your rights. It still
  refuses `sudo`, the other programs that run as another user, and a program whose
  process or change outlives the job, such as `docker run` or `crontab`: `efr jobs
  stop` cannot end such a process. The same line runs in the foreground.

The question of a job names its lifetime:

```text
runs as a job for up to 60 minutes; these grants stay open until it ends
```

Only a terminal of yours can answer this question, never a phone. While you are away,
the question expires, and no job starts.

### What cannot run as a job

efr refuses a job whose line needs one of these. A job has no terminal for a password
(its stdin is `/dev/null`), and a process that such a grant starts can outlive the
job.

In every mode, also in full mode:

- `sudo` or another program that runs commands as another user,
- a program that outlives the job, such as `docker run`, `systemd-run` or `crontab`.

In `auto`, also:

- a line that must run outside the sandbox,
- a read of a masked file, such as a project `.env`,
- a desktop command that types or starts programs,
- the whole D-Bus bus, or the socket of a container engine or a service manager.

In `manual` and `cautious`, also:

- a change of a file that runs code later, such as `~/.zshrc`. Full mode runs it.

The agent then reads `this cannot run as a job; run that part in the foreground, and
the rest as a job`. Your yes does not change this.
[Permissions and rules](../permissions.md#background-jobs) has the full rules.

## How a job runs

- A job runs at the lowest CPU priority (`jobs.nice`, 19) and the idle disk priority.
- It starts in the directory of the hidden shell, with the environment of the hidden
  shell.
- In `auto`, a job writes where the sandbox of its turn writes. A job in the sandbox
  cannot commit: the agent commits in the foreground.
- efr writes the job's output to `$SCRATCH/jobs/<id>.out`. The file keeps the first
  1 MiB and the last 8 MiB of the output. A command in the sandbox can read this file,
  but it cannot change it.
- efr removes the output of a job 7 days after the job ends.

Some programs keep their output in a buffer when it goes to a file. Run them with
`stdbuf -oL`, or with their own flag for line output.

### Limits

| Setting | Default | What it sets |
|---|---|---|
| `jobs.enabled` | `true` | `false` refuses every new job. Jobs that run go on. |
| `jobs.default_minutes` | `60` | The time limit when the agent names none. |
| `jobs.max_minutes` | `480` | The longest time limit that the agent can ask for. |
| `jobs.max_running` | `4` | The most jobs that run at one time in a conversation. |
| `jobs.max_running_daemon` | `16` | The most jobs that run at one time in all conversations. |
| `jobs.nice` | `19` | The CPU priority of a job, from 0 to 19. |
| `jobs.forward_ports` | `true` | Forward the ports of a job in the sandbox. |
| `jobs.max_wakes_per_watch` | `10` | The most notices that one `watch` pattern gives. |

[config.toml reference](../config.md#jobs) lists every key.
[ADR 0010](https://github.com/eggfriedrice24/eggfriedrice.code/blob/main/docs/adr/0010-background-jobs.md) records the decision for jobs.

## Open a dev server in your browser

In `auto`, a job runs in the sandbox with its own network. When such a job listens on
a TCP port, efr listens on the same port of your `127.0.0.1` and sends each
connection to the job. So your browser opens the job's server at
`http://localhost:8765`. The view shows:

```text
job j1 listens on 127.0.0.1:8765 -> http://localhost:8765
```

Nobody is asked: a forward only lets your programs connect to the job. The job gets
no new right on your machine.

- Only the programs of your own user can connect.
- A port counts when it listens for 1 second.
- efr forwards TCP only, not UDP.
- The forwards end when the job ends.

efr does not forward some ports, and the view says why:

- a port below 1024;
- a port of a service where a client can send a password or a token first, such as
  5432 or 6379;
- a port that another program of your machine, or another job, uses;
- more than 8 ports of one job, or more than 32 ports of all jobs.

```text
job j1 listens on 127.0.0.1:8765; not forwarded: 127.0.0.1:8765 is in use on this machine
```

The agent reads each of these results too, in its next step, as a short note from
efr. So it gives you the right address, or it starts the server on another port.

A later call of the same conversation in the sandbox reaches the job's server on the
same port. So `curl http://localhost:8765` in a call checks the dev server that the
agent started. A call in the sandbox that names a port of its job that efr does not
forward does not run, and nobody is asked: host network would reach the other program
on that port, not the job. The agent reads why. A job outside the sandbox already listens on your loopback, so it gets
no forward. [Ports of a job](../sandbox.md#ports-of-a-job) has the full list of ports
and rules.

## How a job ends

A job ends when one of these occurs:

- its command ends;
- you stop it, or the agent stops it;
- its time limit passes (60 minutes unless the agent asks for more);
- efrd stops.

Esc and the end of a turn never stop a job. The time limit counts the time on the
clock, so a suspend of the computer counts too.

### Stop a job

- In the input row of a turn that you follow, Ctrl+X stops the newest running job of
  the conversation. efr asks first: `? stop job j3 (npm run dev)`, then `y` or `n`.
- `efr jobs stop j3` stops a job and shows its last 10 lines of output.

### Notices and wake turns

When a job ends, efr tells the agent with a job notice. A job notice is never your
input, and it never counts as your permission.

When the conversation is idle, a notice starts a short turn of its own, a wake turn.
The turn is marked `↪ a job notice started this turn (not your input)`. A wake turn runs at most 20 tool
calls. Outside `auto`, its commands ask you, as in any turn of that mode. At most 6
wake turns start in a conversation in an hour (`jobs.max_wakes_per_hour`), and at most
12 in all conversations (`jobs.max_wakes_per_hour_daemon`). `0` means that a notice
never starts a turn; it waits for your next prompt.

A job that a wake turn starts also starts a wake turn, so the agent can tell you how
the job ended. A job of that second wake turn starts no turn: its notices wait for
your next prompt, and the agent knows this. Thus wake turns cannot go on in a chain
while you are away.

Between turns, your next prompt shows one muted line for each job that ended, with
how long it ran, its exit code and its command:

```text
efr: job j3 ended after 4m 12s (exit 0) · npm run build
efr: job j4 ended after 42s (exit 101) · cargo test --workspace · efr jobs
```

A failed exit code is in the error colour, and `efr jobs` shows the output. A job that
something stopped says who, such as `efr: job j3 stopped by you: <title>`.

When a job notice turn ends, your next prompt shows its jobs and the first line of the
answer. When it failed, the head `efr: job notice turn failed (job j3)` is in the
error colour and the rest is muted. With a waiting zsh prompt, these rows show at once,
above the prompt; see [The turn view](turn-view.md#notices-at-a-waiting-prompt).

## Monitor a log, a build or a deploy

The agent can watch the output of a job. It starts the job with a `watch` pattern and
ends its turn. When lines of the output match the pattern, the agent hears about them
in a wake turn. This is how the agent monitors a log, a build, a test run or a deploy.
There is no tool of its own for it: a monitor is a background `shell` call with
`watch`.

- Lines that match within 1 second make one notice. One notice is one wake of the
  agent.
- A notice holds at most 20 lines: the first 10 and the last 10 of that second. The
  agent reads how many lines between them it does not see. A notice quotes at most
  8 KiB of these lines, so efr cuts long lines. The output file still has every line.
- A watch gives 3 notices when the agent names no number, and at most 10.
  `jobs.max_wakes_per_watch` (10) cuts a higher number. The hourly limits above stay:
  6 wake turns in a conversation and 12 in all.
- Lines that match just before the job ends do not make a notice of their own. They go
  into the notice of the job's end, so a burst of lines and the exit start one wake
  turn.
- After the last notice, efr no longer checks the lines against the pattern. The job
  runs on until it ends, its time limit passes, or you or the agent stop it. The notice
  of its end always comes.

While you follow the turn, a notice shows as one muted row:

```text
job j3 matched: error: worker 2 exited
job j3 matched 20 lines (19 not shown): FAIL src/app.test.ts
```

The count is all the lines of the notice, and the lines that efr left out. On a
terminal the row is one row: a long line ends with `…`. The lines that went into the
notice of the job's end show in the same row, right above the row of the end. `efr
history` shows the same rows.

The tool text tells the agent how: make the command print one line for each event,
give a pattern that matches each end state (the failure and the success), and name a
time limit as short as the wait needs. A command that needs a login cannot run as a job
in `auto`, so such a check runs in the foreground with a timeout.

## List your jobs

`efr jobs` lists the jobs of this terminal's conversation, newest first:

```text
job  state           when              output  command
j4   exit 101        ended 2m ago      14 KB   cargo test --workspace  (moved by you)
j3   running         ends in 52m 3s    1.2 MB  npm run dev  (port 5173)
j2   stopped by you  ended 1h ago      2.0 KB  cargo build --release

efr jobs stop j3 · efr jobs --all lists every conversation
```

A failed exit shows in red and a running job in green; the other states are dim. A
running job with forwards shows its ports, such as `(ports 8765, 5173)`. `--all`
lists the jobs of every conversation. `efr history` shows each start and end of a job,
and `--verbose` adds the last lines of each output.

## Move a running command to the background

When a shell call of the agent takes long, such as a slow build or a test run, press
Ctrl+B in the input row. The command runs on as a job, and the turn goes on at once.

- Ctrl+B acts also when the input row holds text. The row keeps its text.
- In tmux, press Ctrl+B twice, because tmux takes the first one.
- While the row is empty and the call ran for 2 seconds, the hint of the row starts
  with `ctrl+b background`.

A call in the sandbox moves at once, with no question. It keeps its sandbox, so the
move allows nothing new. A call outside the sandbox asks first, because the command
keeps running with your rights after the turn:

```text
 ?  move this command to the background
    ...
    it keeps running with your full rights after the turn, for up to 60 minutes
    y move   n no
```

The row of the call then says so, such as `→ $ npm run build  moved to job j3 after
42s`. The agent reads the
output so far, the job's id and the output file. A job notice tells the agent when the
command ends.

Ctrl+B also moves a command that a call left running in the hidden shell at its
timeout, such as a slow build: in the turn view while no call runs, and in `,shell`.
It moves only while it waits for no input, with the same question. Its call answered
the agent already, so the agent reads nothing at the move; the hidden shell is free at
once, and the job's notice tells the agent when the command ends.

A moved command is different from a job that the agent starts:

- Its time limit (60 minutes) counts from the move.
- It gets no port forwards. To open a server in your browser, the agent must start the
  server as a job.
- The next call of the agent gets a new hidden shell in the same directory. The
  variables, functions and aliases of the old shell do not move to the new one.
- Nobody follows a moved command. When it asks for a password, efr stops it.

Some commands cannot move. The view then says `the command was not moved: <reason>`:

- a line with `sudo`, `ssh` or another program that reads the terminal;
- a command that waits for input now: answer it first;
- a line that efr does not allow as a job;
- a call in the sandbox that holds the sandbox's tool cache;
- the most jobs that efr allows run now.

[Moving a call to the background](../sandbox.md#moving-a-call-to-the-background) has
the details.

## Jobs and undo

`efr undo` refuses while a job of the conversation runs:

```text
job j3 runs; stop it first (efr jobs stop j3)
```

When a job ends, its file changes join the turn that started it. When the job ends
after its turn, the turn has no record after it. The undo of that turn then needs
`--force` for each file, and the preview says `efr has no record after the turn;
--force uses its last snapshot`. When the job ended before its turn did, undo skips
only a file that only the job changed, with `changed by a job or another program;
--force reverts it`. `efr undo --force` reverts it.

efr compares the project at the start and at the end of the job. It has no data on who
wrote a file in between. So a file that you or another program saved in the project
while the job ran counts as the job's: `efr undo --force` reverts or removes it too.
The preview lists each such file, and the undo trash keeps its bytes. A new file in a
dir that git ignores is not counted. While a job of the turn runs, the end of the turn
shows no row of files that another program changed, because the job's files are not
in the record yet. [Undo and diff](undo-and-diff.md#limits) tells how undo works and
lists its limits.
