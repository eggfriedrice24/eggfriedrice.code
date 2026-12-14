# efr-shell

## Purpose

One long-lived hidden zsh per conversation, and running commands in it. The model's
commands run in a real interactive shell with the user's own startup files, so they
show on a screen that the user (and later the phone) can watch, and interactive
prompts such as `sudo` stay visible.

`ShellSessions` is the manager:

- It spawns a conversation's shell on first use through `Arc<dyn PtyHolder>`, in the
  directory the caller names, and gives it a screen from the injected
  `ScreenFactory`, so the daemon chooses vt100 or ghostty. The screen thread is
  named `screen-<last four hex digits of the conversation id><last four of the PTY
  id>`, so the two shells of a conversation whose call moved to the background have
  two names.
- It reads and writes the PTY master through tokio's `AsyncFd`. The holder hands the
  master over in blocking mode; the session sets `O_NONBLOCK` itself. The reader waits
  for the first bytes, then reads on until the master has no more or it has 64 KiB,
  and hands on that chunk. It never waits for more output, so a prompt goes on as soon
  as it is read. Every chunk goes to the `RecordingSink` first (the daemon appends it
  to the PTY recording), then to the session's actor, then to the screen. Writes (typed lines, `pty.write` input,
  the screen's answers to terminal queries) go through one writer task that never
  makes a sender wait on the shell.
- The actor scans the stream for OSC 133 and OSC 7 marks with efr-screen's
  `ShellMarkScanner` and keeps a `ShellState`: the `Phase` (starting, prompting,
  ready, continuation, running, finished, unmarked), the working directory, the last
  exit status. It reports `ShellNotice::{Started, CwdChanged, Exited}` to the
  `ShellObserver`, and learns that the shell ended from `PtyHolder::wait`; it then
  releases the PTY, and the conversation's next run spawns a new shell.
- The daemon changes how shells start while they run, when its config reloads:
  `set_start(program, login)` applies to shells spawned from then on, and
  `set_trusted_programs(programs)` to the trusted programs. A zsh reads that set once,
  when it starts, so a running one with another set would still run an alias of a
  newly trusted name. Its next `run_command` therefore restarts it first, in its
  current directory; while a command still runs in it, the run fails with
  `ShellError::Busy` instead, so no command ever runs with the old set.

`move_to(conversation, dir)` moves the shell with `builtin cd -q -- <dir>` (no `chpwd`
hook runs), because the user went there between two prompts; the shell keeps its
variables and functions. It does nothing when the conversation has no shell or the
shell is already there. It fails with `ShellError::Busy` while a command runs, and a
`cd` that the shell refuses (a directory that is gone) leaves the shell where it was.
The `cd` waits at most `MOVE_TIMEOUT` (5 s).

`run_command(conversation, RunRequest, progress)` (also the `CommandRunner` trait that
`efr-tools` drives):

- With the integration, the command is typed as a key that empties the line editor
  (text typed at the attached screen and never sent must not join it), one bracketed
  paste and Enter, so a multi-line command is one command line. The output is the recording between the
  end of `C` (`OutputStart`) and the start of `D` (`CommandEnd`); the result has the
  exit status, the output as plain text (see "The output as text" below), a truncation
  flag (head and tail of `output_limit`, 1 MiB by default), the output's range in the
  recording and the directory after. `RunProgress` hears the output's size and tail as
  it grows (see "The live tail" below).
- A run waits for the prompt: while the shell starts, while an earlier command still
  runs, and until the user answers what it asks; it fails with `NotReady` when the
  prompt does not come before its timeout. The wait for a new shell's first prompt is
  not part of the timeout: its limit is `startup_timeout` (10 s), after which the
  shell falls back to sentinels. `NotReady::fresh` says that no command was typed into
  the shell yet, so no earlier command can hold it. A run that overlaps another run of the same
  conversation, or a shell at a continuation prompt, is `Busy`. A caller that drops
  the run's future (a turn the user interrupted) lets go of it: a run still waiting is
  never typed, and a typed one goes on without a caller until its `D`.
- An unfinished line (an unclosed quote) shows a continuation prompt; the session
  cancels it with a key the integration binds to `send-break` and returns
  `Completion::NotStarted`. A line that does not parse is `NotStarted` too, with the
  shell's complaint as its output.
- When no `D` arrives before the timeout, the command keeps running and the result,
  with the screen's last lines, is `Completion::FullScreen` when a full-screen program
  is on the alternate screen (quiet or not: nobody can reach it until an attach
  exists), `Completion::Interactive` when it waits for input (it has been quiet for
  `quiet_period` and the cursor sits after some text), and `Completion::StillRunning`
  otherwise. The screen's last lines (`screen_tail`, at most 20 rows up to the cursor)
  leave out the shell's own lines: the fixed line typed for a sandboxed call
  (`WRAPPER_CHECK` and the call id), with all the rows that a soft wrap gave it. Output
  that only names the sandbox wrapper `_efr_hs_sbx` stays. The model reads these lines.
- Such a command is left running. The session keeps what it knows of its run: the
  call, the first 200 characters of the line, the start, whether it runs in the
  sandbox, who approved the call (`RunRequest::with_approval`) and the wait that the
  run reported last. `ShellSessions::busy(conversation)` tells it as a `LeftRunning`
  until the command ends or the shell exits. A run whose caller went away (a turn that
  the user interrupted) and a run that is stopped because nobody can answer its hidden
  wait also go on until their end, but they are not left running in this sense.
- `ShellSessions::running(conversation)` tells the `shell` call whose run is active, as
  an `efr_protocol::ShellCall` (the call, the first 200 characters of the line and the
  start). The actor publishes it next to the command left running, after each message.
  It is `None` for a run that names no call, and while a command left running holds the
  shell, so it is never set together with `busy`.
- A run with `RunRequest::interactive_limit` (the daemon sets it for a call that the
  user approved because it may wait for input) whose command runs keeps waiting past
  its timeout while `RunProgress::can_answer` says that a person who can type answers
  follows it, asked at the timeout and then once per `quiet_period`, up to the limit
  counted from the run's start. Once nobody follows, or the limit passes, the result
  is the one above. A run still waiting for its prompt is never kept past its timeout,
  and the stop of an unanswered hidden wait is the same with or without a limit.
- A run with `RunRequest::input_limit` (the daemon sets it for every shell call) does
  the same while its command waits for input, as the last look reported it: past its
  timeout it goes on while `RunProgress::can_answer` says yes, asked once per
  `quiet_period`, up to the limit counted from the run's start. This covers what no list
  of programs sees, such as a script that asks or a `[Y/n]`. A run whose wait ends goes
  on until the next quiet period and then ends as at its timeout. A command in the
  sandbox never waits for an answer that may be a secret (below), so only its plain
  visible waits are kept.
- Without the integration (a shell that is not a zsh, or a zsh whose first marked
  prompt did not come within `startup_timeout`), and for `RunMode::Sentinel` (a shell
  started inside the hidden one: `sudo -i`, `bash`, `ssh`), the command is delimited
  with a random-token sentinel: `printf '__efr_%s_b\n' TOKEN; eval 'COMMAND'; printf
  '\n__efr_%s_e:%s:%s\n' TOKEN "$?" "$PWD"`. The echo of the typed line never contains
  a marker, because the token is never next to `__efr_` there.

Waiting for input (`input.rs`, `modes.rs`), while a run's command runs (between `C`
and `D`, or the two sentinels):

- The run looks once per `quiet_period` (1 s), on the injected clock, and tells
  `RunProgress::input_changed` of each change of `efr_protocol::InputWait`, once:
  `Hidden` when the terminal has echo off and canonical input on (a getpass-style
  read: `sudo`, `ssh`, `su`, `passwd`, polkit's agent) and the output has been quiet
  for `quiet_period`; `Visible` in any other modes (raw or cooked, echo on or off)
  when the output has been quiet for `visible_input_quiet` (3 s) and the main screen
  has the cursor after some text; `None` otherwise. A row that reads like a question
  needs only `question_input_quiet` (0.5 s): a `[y/n]`, `(y/n)`, `[yes/no]` or
  `(yes/no)` marker in any case, or text with a letter that ends in `? ` or `: ` with
  the cursor after it and nothing behind it (a row of numbers and marks, such as the
  hop ` 2:  ` of `tracepath`, asks nothing). Such a question is reported at the first look after
  it, about one second after it appears instead of three. The screen is read only
  when the output is that quiet.
- In line mode with echo on, a prompt that asks no question is `Visible` only while a
  process of the job reads the terminal (`reads.rs`, D18): a command that prints part
  of a line and then works or sleeps waits for nothing. `ShellDeps::reads`, a
  `ForegroundReads` (`ProcReads` by default), tells it once for each quiet row and job:
  it scans `/proc/*/stat` for the members of the job's process group on its terminal
  and reads `task/*/syscall` of each. A thread blocked in a read of a descriptor that
  is the controlling terminal gives `ReadsTerminal::Yes`, a wait for several
  descriptors (`poll`, `select`, `epoll`) gives `NotKnown`, anything else `No`. Then
  `NotKnown` waits `unknown_input_quiet` (10 s). The read of `syscall` needs ptrace
  access, which the Yama setting 1 gives efrd as the ancestor of the job; when the
  kernel refuses it, or on an arch with no table here, the session asks no more and
  every such prompt waits the 10 s. A refusal for a process of another user than
  efrd's, such as a command that runs as root through `sudo`, is `NotKnown` for that
  read only, and the next quiet row reads again. A raw terminal (a relay such as `sudo`'s
  `use_pty`) keeps the 3 s rule, as the relay's reads tell nothing of the program
  behind it. A full-screen program on the alternate screen is
  judged only at the timeout, as above. A run that ends, is left at its timeout or is
  stopped while it waits reports `None` last.
- The modes cannot narrow a visible wait. A relay that runs a program on a terminal of
  its own, such as `sudo` with `use_pty` (which current releases turn on by default) or
  util-linux `script`, puts the hidden shell's terminal in raw mode with echo off and
  passes keys and output through: `pacman`'s `[Y/n]` question under `sudo` is asked
  there. The program on the inner terminal decides whether an answer is shown. So a
  password prompt that a program behind such a relay reads on its own terminal is
  `Visible` too, and its answer is shown only if that program echoes it; `sudo`'s own
  password prompt comes before the relay and is `Hidden`. A visible wait looks secret
  (`RunProgress::input_changed`'s `looks_secret`) when the terminal is not in line mode
  and the cursor's row names a password, a passphrase, a passcode, a PIN (as a word of
  its own), a verification code or a one-time code, in any case (`efr_protocol::looks_secret`),
  so a client hides what the user types; the answer still goes as a visible one, so the
  kind check below holds. A change of the flag alone is a change too. A command in the
  sandbox can print such a prompt in any modes, so for a contained run or orphan the
  prompt alone makes a visible wait look secret, also in line mode, and such a wait
  counts as a hidden one: it stops the command at once (below).
- A prompt that reads command lines (a shell's `$ `, a REPL's `>>> `) looks like a
  visible question, and an answer there would run as a command line. So two kinds of
  run report hidden waits only (`input::Offer`):
  - a sentinel run (`RunMode::Sentinel`), which types into a shell started inside the
    hidden one, whose prompt comes back after each command;
  - a run whose command line starts an interactive shell or a REPL, as its words show
    (`nested_shell.rs`): `zsh`, `bash`, `sh`, `dash`, `fish` or `ksh` with no command
    or script and input from the terminal, `su` without `-c`, `ssh` without a remote
    command, `sudo -i` or `-s`, `script` without `-c`, `python`, `node`, `irb`,
    `ghci`, `lua`, `psql` and `mysql` without code to run, `sqlite3` without SQL, and
    `docker`, `podman` or `kubectl exec -it` with a shell, a REPL or no command, also
    behind `sudo`, `env`, `exec`, `timeout` and the like.

  A shell's or a REPL's prompt is never a getpass-style read, so the password prompts
  of `sudo -i`, `su`, `ssh` and of a command in a nested shell are still reported. The
  rule holds for the whole run: `pacman -Syu && bash` reports no `[Y/n]` question
  either. What the words do not show (an alias, a function, a script, `docker run -it`)
  is not seen, and its prompt counts as a visible question.
- A wait belongs to a job: the look records the process group in the terminal's
  foreground with it, and tells the session's actor before it tells
  `RunProgress::input_changed`, so an answer that a client sends for the wait is
  checked against that job. A look that finds another job in the foreground reports
  `None`, and a wait of that job is a new change at the look after.
- The modes come from `tcgetattr` on the master (Linux returns the slave's termios
  there) through `ShellDeps::modes`, a `TerminalModes` (`Termios` by default; a test
  injects a fake, because its PTY is a socketpair). The same trait reads the
  terminal's foreground process group (`tcgetpgrp` on the master). Only a job's modes
  count: while the shell's own group holds the terminal (its prompt, its hooks, or a
  builtin such as `read` or a function that it runs itself), nothing waits, because
  input typed then reaches the shell. Modes that cannot be read never count as
  waiting.
- While the command waits for hidden input, the run asks
  `RunProgress::can_answer_hidden` at the change, at every look and at a deadline that
  would leave the command running. At such a deadline it takes a fresh look first, so a
  wait that ended since the last look is left as at any timeout. `false` (the daemon
  says it when no client that can type answers follows the conversation) detaches the
  run, sends `SIGINT` to the foreground process group, as `interrupt` does, and returns
  `Completion::Unanswered` with the output so far at once; the next run waits for the
  prompt. Right before the signal it reads the foreground group again, and it sends the
  signal only while the job whose wait was reported holds the terminal. The command may
  have ended meanwhile: the shell's own group then holds the terminal (zsh in its
  precmd hooks, before `D`), where the signal could cut short the hook that prints `D`,
  or a command that a later precmd hook started does, which never waited. What is left
  is the moment between that read and the holder's own read of the group as it
  signals. A visible wait never stops a command: it is a guess, and a slow command whose
  last line is unfinished looks the same.
- `ShellSessions::answer_manual(conversation, call, text, hidden)` types an answer the
  user chose to type for a command that reported no wait (after `Ctrl+\` at a command
  that printed nothing for a while). It skips the check against the reported wait and
  its kind, and keeps the rest of the checks below: the text rules, this call's command
  runs, a job and not the shell itself holds the terminal, and for a hidden answer a
  line read with echo off. In place of the wait's checks, the run must report visible
  waits (`NotWaiting` for a sentinel run and for a run whose command starts a shell or a
  REPL: the answer would be that shell's next command line once the command ends, and
  nothing drains it there), and the job in the foreground must be the one that the last
  look saw while the command ran (`NotWaiting` before the first look and for a group
  that appeared after it, such as a later precmd hook's command once the command
  ended).
- `takes_manual_answers(mode, command)` says whether a run takes a manual answer at
  all: false for a sentinel run and a run whose command starts a shell or a REPL. The
  shell tool asks it, so a client offers a manual answer only where one can go.
- `ShellSessions::answer(conversation, call, text, hidden)` types an answer for the
  tool call that `RunRequest::call` named. The text is one line of at most
  `efr_protocol::InputRespond::MAX_TEXT_BYTES` bytes without control characters
  (U+0000 to U+001F, U+007F), else `InvalidAnswer`; the session's actor checks that
  this call's command runs now, also when its run was left at its timeout (`NoCall`
  when no call's command runs: nothing was typed, or the run's caller went away;
  `NotWaiting` when another call's command runs or this call's command has not started
  yet), reads the foreground group and the modes, refuses (`NotWaiting`) while the
  shell's own group holds the terminal, while the run reports no wait, while the group
  in the foreground is not the one recorded with the wait, when the answer is not of
  the wait's kind (a visible answer for a `Hidden` wait, a hidden one for a `Visible`
  wait), and for a hidden answer unless the terminal reads a line (canonical input on)
  with echo off, then writes the text and `\r` in one `writev` on the master. A
  visible answer takes any modes. Nothing awaits between the check and the write. The
  kind check matters because a visible answer passes the modes anywhere: once `sudo
  -i` took its password, its relay would run a visible answer sent for the password
  prompt as a command line, until the next look ends the hidden wait. The group checks
  matter because zsh takes the terminal back when the job ends and runs its precmd
  hooks in cooked mode and its line editor in raw mode, before `D` reaches the
  session: no check of the modes could keep an answer from the line editor there. An
  answer written before zsh takes the terminal back is thrown away by the
  integration's drain (below), which runs first among the precmd hooks. A precmd hook
  that runs after the integration's and starts an external command puts it in the
  foreground, in a process group of its own and in cooked mode, after the drain; an
  answer tried then, before the session has read `D`, would wait there for the line
  editor, which would run it as the next command line once the hook ends, so the group
  recorded with the wait is what refuses it. What is left is a new wait: while such a
  command holds the terminal and `D` still has not reached the session, a look reports
  `None`, the look after reports a wait of that command when it looks like one (the
  cursor after text, or a getpass-style read), and an answer to that wait is typed for
  that command. That takes the reader held up on the chunk with `D` for two looks, as
  a slow `RecordingSink` can hold it, while the hook's command holds the terminal. An
  answer counts as activity: the next look reports `None`, so a prompt that is asked
  again (`Sorry, try again.`) is a new change. The text is a `SecretText` throughout:
  no error, `Debug` output or log carries it, and the terminal does not echo a hidden
  answer into the output or the recording (the program that reads it can still print
  it), with the one exception below.
- Two limits of an answer are known and left as they are. The modes are read and the
  answer written in one step, with no await in between, but nothing locks the terminal:
  in the microseconds between `tcgetattr` and `writev` the program can change its
  modes, and when `sudo`'s own password timeout (five minutes by default) turns echo
  back on right then, the terminal echoes the hidden answer into the output, the
  recording and what the model reads. And an answer is tied to its call and to the job
  whose wait was reported, not to the prompt that the user saw: when one hidden prompt
  of that job ends and another of the same job starts, a client learns of it only at
  the next look, up to `quiet_period` later (never, when the new prompt prints nothing,
  because the wait stays `Hidden`), so an answer typed for the first prompt in that
  time goes to the second.
- `sudo` keeps its usual credential cache on the hidden shell's terminal (about five
  minutes), so a `sudo` soon after an answered one may not ask again, unless the run
  asks to forget it (`RunRequest::forget_credentials`, the daemon's
  `shell.sudo_cache = "per_call"`). Then, once the run's `D` mark came, the session
  types the key `\e[efr-forget~` at the next prompt's `B`, ahead of any line; the
  integration binds it to a widget that runs `sudo -k` and `doas -L` (each when it is
  on the `PATH`) with every stream redirected, so nothing reaches the screen, the
  recording or a tool result. The key waits for `B` because before the line editor
  reads, the terminal is in cooked mode and would echo it. A run that was left at its
  timeout (sudo at its password prompt) still forgets when it ends. A run delimited
  by sentinels (a nested shell) forgets at the outer zsh's next `B` too: right after
  its end marker when it was typed at that prompt, and only when the nested shell
  exits when it was typed into one. A sentinel run that comes after the end and
  before that `B` waits for the `B` as well, so its line follows the key: the key
  behind the line would reach the line's command, which could read it as part of an
  answer, or the drain before the next `D` would throw it away and sudo would keep
  its credentials. A shell without the integration (not a zsh, or
  the integration did not load) has no binding and no marks, so it keeps the cache;
  the session logs a warning once when such a shell gets a run that should forget.
- A run can also ask to forget before its line (`RunRequest::forget_before`, every
  call of full mode). At a ready prompt the session types the key and then the line
  in one write: the line editor runs the key's widget before it reads the line, so
  `sudo -k` runs before the command, and a cache from an earlier call or from the
  user's own terminal is gone. Only when the key went out at that prompt in the same
  step that starts the queued run (the end of a run that forgets) does no second key
  go; a run that comes later types its own key, because the user's own `sudo` may
  have filled a shared cache since. Such a run waits for the next `B` like
  a run after a forget, and for a new shell's first prompt, because only a mark says
  whether the shell has the integration. In a shell without it (no mark before the
  startup timeout, or a program that is no zsh), the run fails with
  `ShellError::NoIntegration` and nothing is typed. A sentinel run into a program that
  holds the terminal (a nested shell) cannot reach the outer zsh's line editor: its
  line goes in, and the outer zsh forgets at its next `B`.

A command left running (`orphan.rs`), a command whose run reached its timeout while it
went on:

- The session tells of it: `ShellNotice::CommandDetached` as the run is left, with the
  call, the first 200 characters of the line, the start, whether it runs in the
  sandbox, the wait that the run reported last, the cursor's row of the screen then and
  who approved the call; `CommandInputChanged` at each change of its wait; and
  `CommandEnded` at its end, with its exit status and how it ended (`ended`, `limit`,
  `stopped`, `closed`, or `shell_exited` when the shell ended for another reason). The
  daemon turns them into events of the conversation.
- A task watches it (one per command left running), since the run's `RunProgress` does
  not live past the call. Once per `quiet_period` on the injected clock it looks for
  input as the run did, with the wait that the run reported last, so that wait is not
  lost. At each change of the wait it reads the cursor's row of the screen once (at most
  200 characters): the line that asks, such as `u@h's password:`, so the user sees which
  host asks before an answer. A look while another run is active, such as a sentinel
  run typed into a shell that the command started, sees no wait: the terminal is that
  run's.
- The watch stops a wait that may not stay, with `SIGINT` to the job whose wait was
  reported, only while it holds the terminal, as read right before the signal:
  - in the sandbox, a hidden wait and a visible wait that looks secret, at once;
  - outside it, such a wait when no client that can answer follows the conversation
    (`ShellDeps::with_followers`, a `Followers`; nobody by default), unless the line
    may ask at the terminal (the shell tool's hard or soft flag) and a person approved
    it: the user, or the user's own rule (`RunRequest::with_approval`). A line that the
    reviewer or full mode let through never waits for the user at a later prompt;
  - any wait once the run's input limit (`RunRequest::input_limit`, else its
    interactive limit) passed since its start. A command that does not wait has no
    limit.
  Such an end is `limit`. When the command is still there after `close_grace`, the
  watch closes the shell (`SIGHUP`, then `SIGKILL`); the next run starts a new shell. A
  process that the command moved to a session of its own with `setsid` survives that
  close, as it survives any close of a hidden shell.
- `ShellSessions::answer` reaches the command left running of the call that its run
  named, with every check of an answer to a running call; a manual answer
  (`answer_manual`) reaches only a call that runs. While another run is active, such as
  a sentinel run typed into a shell that the command started, the command takes no
  answer.
- `ShellSessions::interrupt_left(conversation, call, close)` stops it as the user asks:
  `SIGINT` to the job whose wait was reported, or that the last look saw, only while
  that job holds the terminal; with no such job known, to the job in the foreground,
  only when that is not the shell itself (else `NotWaiting`, and nothing is signalled).
  With `close` it closes the shell, for a command that ignores `SIGINT`. The end is then
  `stopped` or `closed`. `NoCall` when the call's command no longer runs.
- While it waits for input, the shell takes no run: a run fails at once with
  `ShellError::HeldBy` (the first 200 characters of its line and what it waits for),
  also one that waited for the shell when the wait began, and `until_free` fails at
  once the same way. Only the user frees the shell then, and a line typed into the
  terminal could answer the prompt. A command left running that does not wait holds
  the next run until its end, as before.

A running call that moves to the background (`adopt.rs`), when the user presses
Ctrl+B in the turn view:

- `ShellSessions::request_move(conversation, call, to)` hands the call's running
  command to a background job. The command keeps its PTY, its process tree and its
  sandbox. The job gets them as an `AdoptedRun` on `to`. The call's run answers its
  caller with `Completion::Moved` and the output so far. The job then owns the old
  shell until the command ends, and it closes that shell.
- A run that a tool call names takes move requests from its start until it stops to
  wait for its command. A request fails with `ShellError::NotMovable`, `to` is dropped
  and nothing moves when the run did not type its line or the command did not start,
  the run answered already (it ended, or it was left at its timeout), the shell gives
  no marks for the command (a sentinel run), the line starts a shell or a REPL, the
  command waits for input, or a full-screen program holds the screen. The reason is a
  short text for the user.
- `ShellSessions::request_left_move(conversation, call, to)` (v0.0.5, OQS16) hands
  over a command that `call` left running at its timeout, with the same rules: the
  actor's `SessionCore::adopt_left` takes the orphan as its adopted run when the shell
  still runs that command, it is a marked command that runs, it is no shell or REPL,
  it waits for no input and nobody is stopping it, and no full-screen program holds
  the screen; else `ShellError::NotMovable` with the reason. The observer gets
  `ShellNotice::CommandEnded` with `how: moved`, so the command's identity as a command
  left running ends, then `ShellNotice::Adopted`. No call gets `Completion::Moved`: it
  answered at its timeout. The watch of the command left running ends at the move
  (`SessionHandle::adopted`), so its limit never stops the job's command.
- At the hand-over, before the slot lets go of the old shell, the observer gets
  `ShellNotice::Adopted` with the old PTY: the daemon must never route it to the
  conversation's next shell.
- The conversation's slot lets go of the old shell at the move. `state`, `write`,
  `answer`, `interrupt`, `close`, `close_all`, `busy`, `running` and `screen` of the
  conversation no longer reach it. The next run of the conversation starts a new shell
  in the old shell's directory, while that is still a directory; else in the run's
  start directory. The new shell has none of the old shell's variables, functions or
  aliases.
- The old shell's actor keeps the command as its adopted run. Its end answers
  `AdoptedRun::ended` with the exit status of its `D` mark, or with the launcher's
  `result.json` for a sandboxed call, as a run's end does. When the shell ends first,
  `ended` fails with `ShellError::Exited`.
- The actor sends each chunk of the command's output to a bounded queue (256 chunks)
  with `try_send`, so a slow job never holds up the shell. A full queue drops the
  chunk. `AdoptedRun::take_output` gives the job a `TeeReader`, a blocking
  `io::Read` that cleans the text with the streaming cleaner (below) and writes
  `[efr: N bytes of output dropped]` where the queue dropped bytes. It ends when the
  command ends.
- A task looks for input of the command once per `quiet_period`, as the watch of a
  command left running does, and tells each change on `AdoptedRun::looks`. Nobody
  follows a job, so a hidden wait and a visible wait that looks secret stop the
  command at once: `SIGINT` to the job that waits, only while it holds the terminal.
  The shell stays. The job reads the wait on `looks` and closes the shell when the
  command does not end, after it kills every process below the shell. A plain visible
  wait stays.
- `AdoptedRun::interrupt` sends `SIGINT` to the job in the terminal's foreground, and
  nothing while the shell itself holds it. `AdoptedRun::close` closes the old shell
  (`SIGHUP`, then `SIGKILL` after `close_grace`).
- The old shell's end is `ShellNotice::AdoptedExited`, never `Exited`: it is no
  longer the conversation's shell, so no client reads that the hidden shell exited.

The output as text (`capture.rs`, `replay.rs`), for a finished run and for the output
so far of a run left running at its timeout:

- The run keeps at most `output_limit` bytes: the first half from the start of the
  output, the second half from its end. When bytes were dropped, the head and the
  tail are read apart and a line `[... N bytes omitted ...]`
  (`efr_stdx::text::omitted_marker`) joins them, so no reader holds more than the kept
  bytes. The kept tail starts outside any escape sequence: the capture keeps the start
  of a sequence that is still open over the bytes that leave the window
  (`OpenSequence` in `capture/stream.rs`), skips the tail to its end, and counts the
  bytes of the skipped sequence as dropped. So the body of a long APC, OSC or DCS
  never reads as text. `CommandResult::gap` (`OutputGap { at, dropped }`, set with
  `with_gap`) tells a reader where the marker is and how many bytes it stands for, so
  the shell tool can cut around it and write one marker with the sum; it is the one
  fact behind `CommandResult::truncated()`.
- Output that only prints text, colours, carriage-return progress bars and
  backspaces goes through the byte cleaner: escape sequences dropped, `\r\n` as `\n`,
  the text after a bare `\r` replacing the line, a backspace removing the character
  before it, tabs kept. This is most output, and it costs no screen. A screen would
  give the same lines, except that it turns tabs into spaces.
- Output that moves the cursor (cursor movement and positioning, erasing more than
  the rest of a line, scrolling, inserting or deleting, saving and restoring the
  cursor, the alternate screen) is replayed on a capture screen: one from the
  session's own `ScreenFactory`, named `replay-<last eight hex digits>`, at the
  shell's current width (it follows `resize`), with as many rows as the output can
  fill, at least the shell's height and at most 200, and read back as text
  (`ScreenHandle::text`) with its scrollback. The screen counts its scrollback rows
  first and reads no row when it holds 1000 or more. The text is the rows that the screen shows at the end: a soft-wrapped
  row joined to the next, colours dropped, wide characters kept, trailing blanks and
  blank rows at the end removed. So a multi-line progress display that redraws itself
  with cursor-up leaves only its last frame.
- A program that switched to the alternate screen leaves what is on the main screen
  and one line `[a full-screen program ran here; only what it left on the main screen
  is shown]`. Output that ends on the alternate screen is switched back first.
- A row that scrolled off the top is final, because no cursor movement reaches it.
  Every backend keeps at least 1000 rows of scrollback; a replay whose scrollback
  reaches that many may have lost its oldest rows, so it is replayed again in two
  halves split at the line end nearest the middle, as often as needed. A display that
  redraws itself across such a split shows one extra frame there.
- Output that sets a scroll region (`apt`'s progress bar) stays on the cleaner,
  because a screen drops the lines that scroll out of a region.
- The capture screen is shut down when its replay ends, and also when the caller
  drops the run, so a finished run keeps no thread. The replay runs in the caller's
  task, never in the session's actor. When the screen cannot start or stops early,
  the cleaner reads the bytes and the failure is logged at `debug`.
- A line that ran no command (`NotStarted`) is read by the cleaner: its text is the
  shell's complaint around the echo of the line, which the line editor drew relative
  to a prompt that a capture screen does not have.

The streaming cleaner (`capture/stream.rs`) reads output that comes in chunks, such as
the output of a moved command after the move. It gives the text of the byte cleaner
over the whole output. An escape sequence or a UTF-8 character that a chunk cuts is
read whole. It gives out a line only at its end, so a bare `\r` can still rewrite the
line. A line longer than 64 KiB with no end goes out as it is. A shell mark that the
session takes out of the stream drops the start of an escape sequence before it.

The live tail (`live_tail.rs`), the `tail` of each `OutputUpdate` while a command runs
(a client shows its last line, and the daemon records it as
`ToolCallOutputUpdated.tail`):

- It reads the last 4 KiB of the output (`PREVIEW_BYTES`) by the rule of the finished
  output. Bytes that the cleaner reads right are cleaned at every change, which costs
  no screen: a carriage-return bar shows its current line.
- Bytes that move the cursor are replayed on a screen from the session's own
  `ScreenFactory`, named `tail-<last eight hex digits>`, of the shell's current size,
  and read without its scrollback: the tail is the rows that the screen shows, as
  `ScreenText::of` reads them. So a multi-line progress display redrawn with cursor-up
  shows its current frame, where the cleaner would show every old frame after it. When
  the 4 KiB start inside the output, the screen reads them from after their first
  line feed, so it never starts inside an escape sequence. A full-screen program
  still running ends on the copy, so the tail shows the main screen and the note line.
- A screen is read at most once per `ShellConfig::tail_interval` (200 ms, the
  conversation's default update interval) on the injected clock: the first change that
  needs one is read at once, a change within the interval is held, and the newest held
  change is read when the interval has passed. A change that needs no screen replaces
  a held one. The screen lives for one read, in the caller's task, and is shut down
  when the read ends or the caller drops the run.
- When the screen cannot start or stops early, the cleaner reads the bytes, as for
  the finished output.

Environment hygiene: the shell inherits `ShellConfig::base_env` (the user's
environment, passed in by the daemon; this crate reads no environment) without
`efr_stdx::process::SCRUBBED_ENV` (the daemon's systemd unit), the `EFR_*` and
`_EFR_*` variables but the five that place efr's roots (`EFR_HOME`, `EFR_RUNTIME_DIR`,
`EFR_DATA_DIR`, `EFR_CONFIG_DIR`, `EFR_STATE_DIR`: with them, an `efr` that a command
outside the sandbox runs reaches the daemon of the shell, never the one of the default
runtime root; the sandbox drops every `EFR_` name), the session variables of terminals and multiplexers
(`TERM_PROGRAM`, `TERMINFO`, `TMUX`, `GHOSTTY_*`, `KITTY_*` and the like), `COLUMNS`,
`LINES`, `SHLVL`, `OLDPWD` and `_`. It sets `TERM` and `COLORTERM` (default
`xterm-256color` and `truecolor`), `PWD`, and `EFR_HIDDEN_SHELL=1`, which nothing in
efr reads but the user's startup files can test (to skip `exec tmux` or an instant
prompt). A zsh with the integration also gets `_EFR_HS_TRUSTED_PROGRAMS`, the
trusted programs separated by spaces, which the integration reads and unsets right
after the user's `.zshenv`, before `.zprofile` and `.zshrc` run. It sets `PAGER`,
`GIT_PAGER`, `SYSTEMD_PAGER`, `MANPAGER`, `GH_PAGER` and `BAT_PAGER` to `cat` and
`AWS_PAGER` to the empty value: nobody reads a pager on the hidden screen, so `git log`
or `systemctl status` would otherwise open `less` there and the run would wait until
someone quit it. A zsh starts as an interactive login shell (`-l -i`, `login` in the
config).

`$SCRATCH`: the hidden shell exports `SCRATCH`, the conversation's scratch dir, which
the model's preamble names. `RunRequest::scratch` carries it (the shell tool sets it
from the call's context), and `ShellSessions` keeps the last value of each
conversation. A new shell of the conversation gets `SCRATCH` in its environment: the
first one, one after a restart, after a move to a background job or after an exit, and
one that `open` starts for a resume or a job's environment once a run named the dir.
It replaces a `SCRATCH` of the user's environment (some clusters set one). A zsh with
the integration also gets `_EFR_HS_SCRATCH`, which the integration reads and unsets
like the trusted programs, and exports as `SCRATCH` again after the user's startup
files. A shell without the integration (not a zsh) has no such step, so its startup
files could set another value: efr counts it as a shell without the value. A running
shell that holds another value or none (one that `open` started before efr knew the dir,
as for a resumed conversation, or a shell without the integration) gets one line typed
at its prompt before the run's command: `builtin export SCRATCH=<path>` (`export` in a
shell without the integration). The line shows on the screen and in the recording, as
the `cd` of `move_to` does. A busy shell and a sentinel run get no such line; the next
run tries again. A command that sets `SCRATCH` itself keeps its own value; efr does not
look at the variable after the shell has it. The launcher sets `SCRATCH` again for a
contained call and the exit child (efr-sandbox's `EnvFilter`, efr-sbx), so a sandboxed
call has it also when the shell does not. An export or an unset of `SCRATCH` in a
contained call holds for that call only (efr-sandbox's `OVERLAY_DENY`).

Nobody can use an editor on the hidden screen either, so the shell sets `EDITOR`,
`VISUAL`, `GIT_EDITOR`, `GIT_SEQUENCE_EDITOR`, `SUDO_EDITOR` and `SYSTEMD_EDITOR` to
the path of `efr-editor` in `ShellConfig::integration_dir` (`assets/efr-editor`, a
`/bin/sh` script written there with mode 0700 before the first shell starts, a zsh or
not). It prints `efr: there is no editor in the hidden shell; pass the text another
way, such as git commit -m, a file, or ask the user to edit it` on stderr and exits 1,
so `git commit` without `-m`, `git merge` without `--no-edit`, `git rebase -i`,
`crontab -e`, `systemctl edit` and `sudoedit` fail at once instead of waiting for the
run's timeout. `GIT_EDITOR` and `GIT_SEQUENCE_EDITOR` win over the user's
`core.editor` and `sequence.editor`. A program that `sudo` starts sees the variables
only when `sudo` keeps them (`visudo` under `sudo`'s default `env_reset` does not),
and a path with spaces in the integration directory would split the variables.

The zsh integration (`assets/zsh/`, embedded with `include_str!`, written to
`ShellConfig::integration_dir` on the first spawn):

- `.zshenv` is a ZDOTDIR shim. zsh reads it because the session points `ZDOTDIR` at
  that directory. It puts the user's `ZDOTDIR` back (saved in `_EFR_USER_ZDOTDIR`) or
  unsets it, so zsh reads the user's `.zprofile`, `.zshrc` and `.zlogin` next and child
  shells never see the shim; it sources the user's `.zshenv`, then the integration.
  Before the user's `.zshenv` runs, it moves `_EFR_HS_AID`, the random id that the
  session gives each hidden shell, into the readonly parameter `_efr_hs_aid`, which is
  not exported.
- `efr-integration.zsh` emits exactly the sequence set of ghostty's zsh integration:
  `OSC 133;A;cl=line` before each primary prompt (precmd), `OSC 133;P;k=s` before a
  continuation prompt and `OSC 133;B` where the input starts (zle-line-init),
  `OSC 133;C` from preexec, `OSC 133;D;<status>` from precmd, a bare `OSC 133;D` after
  a prompt whose line ran nothing, and `OSC 7;kitty-shell-cwd://<host><path>` on every
  change of directory. The directory report goes out before `D`. It is an original
  script: ghostty's is GPLv3 and is never copied. `A`, `P`, `C` and `D` also carry
  `;aid=<id>` (`_efr_hs_aid_opt`), and `B` carries none. `SessionCore` reads a mark
  with another id, or with none, as output once a mark with its own id has come, so a
  mark that a command prints (a nested shell, a recorded session that it `cat`s) moves
  no state and ends no run. A `B` is its own only after an own `A` or `P`. Bash and the
  other shells get no id and keep the rule of before. The id is no security boundary: a
  command in a mode with no sandbox can read it (`docs/sandbox.md`).
- The hidden shell runs no hook and no prompt code of the user, in every mode (efr's
  auto spec, 5.7). It cd's into directories that a model chose and draws a prompt after
  every call, so a prompt theme or a `chpwd` hook (direnv, nvm, a venv switcher) would
  run git or source files that a sandboxed call wrote, outside the sandbox. After the
  startup files, the integration removes the functions `precmd`, `preexec`, `chpwd`,
  `periodic` and `zshaddhistory` and the line editor's hook widgets, and every prompt
  sets `precmd_functions`, `preexec_functions`, `chpwd_functions`,
  `periodic_functions` and `zshaddhistory_functions` back to efr's own hooks or none,
  with the prompt `%# `, no right prompt and no `PROMPT_SUBST`. The terminal settings
  are frozen (`ttyctl -f`), so a program that leaves the terminal raw cannot change how
  the shell reads the next line. The user's functions, aliases and exported variables
  stay. One gap is left: zsh runs the user's own `precmd` function, and the hooks after
  efr's in `precmd_functions`, at the very first prompt, before the integration can act.
- The integration changes a few options in the hidden shell only: no `!` history
  expansion, no spelling correction prompts, no history file (`HISTFILE` is unset;
  efr keeps its own recording), no pager and no editor (the pager and editor
  variables are set again, because a `.zshrc` often exports `PAGER=less` or
  `EDITOR=vim`; the script finds `efr-editor` next to itself), no `NULL_GLOB` or
  `CSH_NULL_GLOB` (the permission engine counts a pattern that matches nothing as one
  word, so it must not vanish), no global or suffix aliases and no alias or function
  named like one of `ShellConfig::trusted_programs` (removed after the startup files
  and again by the key efr types before each command, because they change what a line
  that the permission engine allowed runs), and zsh's
  `PROMPT_SP` mark is printed after `D` instead of before the precmd hooks, so it
  never counts as output.
- `compinit` runs as `compinit -i` in the hidden shell, whoever calls it: a startup
  file, or a plugin that loads after the first prompt. Without `-i` it asks before it
  loads completions from a directory of `fpath` that other users can write to, and
  waits for a key that nobody types, so the first prompt never comes. Ubuntu's
  `/etc/zsh/zshrc` calls it in every interactive shell, and GitHub's Ubuntu runner
  image makes all of `/usr/share` writable by everyone. `-i` leaves those directories
  out of `fpath`, as the answer `y` does; a caller's `-u` or `-C` still wins.
- When a command ends, the precmd hook throws away input that reached the terminal and
  that the command never read (`builtin read -s -t 0 -k 1` until nothing is left),
  before it prints `D`. Without it, an answer written just as `sudo` gave up, or keys
  typed at the attached screen, would be read by the line editor as the next command
  line: `hunter2` and Enter would run, show on the screen, land in the recording and
  reach the model. The drain cannot eat a marked command efr types: an `Auto` run is
  typed only at a ready prompt (after `B`, which comes after `D`), and a run left at its
  timeout holds the next one until its `D`. A sentinel run is typed at once, without
  waiting for `D`, so a sentinel line that arrives as a command ends is drained: one
  typed into a nested shell that just ended was meant for that shell and is rightly
  dropped, and its run waits for its timeout without an end marker.

The auto mode's sandbox (efr's auto spec, sections 3.8 to 3.16 and 6.4). The daemon
puts a `SandboxRun` (the call's dir `$R/sbx/<conversation>/<call>`, the call id, the
nonce and whether the call is contained or the exit child of an approved exit; for a
contained call also its grants with the registered projects that it named and may
write, and whether it goes through efr's proxy, which only the shell tool's notes read)
on the `RunRequest`, and the run changes like this:

- The model's line goes to `$CALL/line` (mode 0600, a new file only). The shell gets one
  fixed line as a bracketed paste: a check that the three wrapper functions are the
  integration's own (compared with the read-only `_efr_hs_sbx_src`) and that no
  function is named `builtin` or `command`, then `\_efr_hs_sbx <call id>`. A redefined
  wrapper or a missing integration runs nothing. A sandboxed run needs a shell with the
  integration's marks: a shell without them, or a sentinel run, ends at once as
  `Completion::SandboxFailed` and nothing is typed.
- `_efr_hs_sbx` checks the call id and the dir, writes `snapshot.zsh` when it is stale
  (the shell's functions except efr's and the `_*` completion functions that zsh has
  not loaded yet, its aliases and its options, after a line that drops zsh's own
  aliases such as `run-help`, so a function of that name parses; `zcompile` above
  4 KiB; stale after any line that efr did not type for a sandboxed call; the precmd
  hook writes it too, see below), runs the
  launcher (`ShellConfig::sandbox_launcher`) as a foreground job, applies `$CALL/apply`
  (`cd` with `builtin cd -q`, so no `chpwd` hook runs, and allowed exports and unsets;
  it checks names and directories again and never evaluates text), clears the
  directory report so the precmd hook reports `$PWD` again, writes the times of the
  snapshot, the launcher and the apply to `$CALL/times`, and prints
  `OSC 133;efr-sbx;<nonce>`.
- With the debug log on, the session writes the `phase` lines of a run
  (docs/sandbox.md): `shell_typing`, `shell_command`, `shell_check`, `shell_total`,
  the `wrapper_*` steps of `$CALL/times` and the `launcher_*` steps of `result.json`.
- `ShellSessions` makes the conversation's sandbox dir `$R/sbx/<conversation>` (0700)
  before it starts a zsh with the integration, when the config names a sandbox. The
  integration writes its files only into a dir that exists.
- The precmd hook writes the shell's `PATH` to `$R/sbx/<conversation>/path` when it
  changed. The user's startup files set it, and efrd resolves the program words of an
  exit question with it, so the question names the program that this shell runs.
- For background jobs (efr's auto spec, section 3.18), which efrd starts outside this
  shell at any time, the precmd hook also writes, after the `D` mark: the shell's
  exported variables to `$R/sbx/<conversation>/env` (0600, NUL-separated `NAME=value`
  entries) when they changed, and `snapshot.zsh` when it is stale, after the words
  that efr's clear key removes. Both go through a temporary file and a rename, so a
  reader never gets half a file.
- `efr-child.zsh` is the launcher's child shell: `zsh -f efr-child.zsh DIR` replays
  `DIR/snapshot.zsh` and the sandbox state `DIR/state.zsh` (the exit child's dir has
  none), evaluates `DIR/line` at the top level, and its `EXIT` trap writes the records of
  `efr_sandbox::parse_records` on descriptor 3: the cwd, changed and removed exports,
  functions and aliases, and the status.
- The mount view: when `DIR/mounts` exists (efrd wrote the snapshot of the host's
  mounts for a call with `needs.view` `mounts`), the child defines `df` and `findmnt`
  after the snapshot and the state, unless one of them defined a function of that
  name. `df` with options only runs `DIR/efr-sbx mounts df`, which prints the host's
  mounts and sizes; with an operand, `--`, or exit status 2 from the launcher (an
  option that its table does not follow), it runs the real `df`, which shows the
  sandbox's own file system. `findmnt` runs with `--tab-file DIR/mounts`, and with
  only `-D`, `--df`, `-I` or `--dfi` it prints the snapshot's sizes through
  `DIR/efr-sbx mounts findmnt-df`; arguments that pick a table of their own (`-F`,
  `-N`, `-k`, `-s`, `-p`, `-x`, `-m` and their long forms) run the real `findmnt`.
  The records report one of these two functions only when the line defines it again,
  and never its removal.
- With no snapshot, a contained call (`EFR_SANDBOX=1`) also gets `df` and `findmnt`
  functions (under the same rule of a function of that name): they run the real
  program and, for `df` and for `findmnt` with no table of its own, add the record
  `mounts-hidden` before `end`. The launcher reports it as `summary.mounts_hidden`, so
  efr can tell the model that `df` showed the sandbox's mounts (the fact F5 of r015).
  A script that runs `df` itself does not get the function, and the exit child never
  does.
- `systemctl --user` on the session bus: in a contained call (`EFR_SANDBOX=1`) whose
  runtime dir holds a session bus socket (`$XDG_RUNTIME_DIR/bus`: the filtered bus of
  phase E, or an approved grant of the whole bus), the child defines `systemctl`, unless
  the snapshot or the state defined a function of that name. With `--user` among its
  words before `--`, it runs `command systemctl` in a subshell with `XDG_RUNTIME_DIR`
  unset, because systemd 262 then uses `DBUS_SESSION_BUS_ADDRESS` and not the user
  manager's private socket, which a call never has; else it runs `command systemctl`
  as it is. A script that runs `systemctl --user` itself fails as before. The records
  treat it as `df` and `findmnt`.
- Ctrl+C (SIGINT) and Ctrl+\ (SIGQUIT) stop the child's line, also before it starts.
  Until the line starts, a trap of `efr-child.zsh` notes the signal: a zsh that is not
  interactive ignores SIGQUIT, and a `TRAPINT` or `TRAPQUIT` function can catch a
  signal and let the shell go on. After the snapshot and the state, the script sets
  its traps again, which removes such a function. The gate before the line gives both
  signals their default action, and the child ends with 128 plus the signal when one
  came; the line does not run. The snapshot leaves out `TRAPINT` and `TRAPQUIT`, and the
  sandbox state never keeps them.
- The run ends only on facts that sandboxed code cannot make: the end mark with the
  call's nonce, a `D` after it, the shell's own process group in the terminal's
  foreground (`PtyHolder::foreground`), and the launcher's `started` and `result.json`.
  With all of them the run is `Finished` (or `SandboxFailed` when `result.json` names a
  setup error) and `CommandResult::sandbox` holds `result.json`; without `result.json`
  it is `SandboxFailed`. A `D` with no end mark while the shell holds the terminal and
  no `started` file exists ends the run at once as `SandboxFailed`: the wrapper never
  ran the launcher. Anything else waits for the timeout. The facts are read after the
  chunk that carried the `D`, by the session's actor, with no other message between.
- One exception: when the `D` has status 130 or 131 and no `started` file and no
  `result.json` exist, SIGINT or SIGQUIT ended the launcher (or the wrapper) before
  the launcher caught the signal. The user stopped the call, and the sandbox did not
  fail: the run is `Finished`, and `CommandResult::sandbox` holds a result with the
  signal and no setup error. Nothing of the call ran, so no sandboxed code can make
  this status.
- The marks between the run's `C` and its end mark are not applied to the shell's
  state: a fake `D`, `A` and `B` cannot make the shell look ready, and a fake OSC 7
  cannot move its directory. The state takes the held marks after all only when the
  run ends because the launcher never started. `cwd_after` is the cwd of
  `result.json`; when that lies in the sandbox's private tmp, `ShellState::sandbox_cwd`
  keeps it until the shell's own directory changes.
- A contained call never takes an answer that may be a secret: a hidden wait, and a
  visible wait that looks secret, stop it at once as `Completion::Unanswered`, and a
  hidden answer, an answer to a wait that looks secret and a manual answer are refused
  with `efr types no secret into a sandboxed command`. A plain visible wait (`[Y/n]`)
  of a contained call takes a visible answer. The exit child takes every answer as any
  command does.
- Every hidden shell is a child subreaper (`SpawnSpec::child_subreaper`), so a process
  that a command leaves behind stays in the shell's process tree.
- `_EFR_HS_SBX_DIR` (`<ShellConfig::sandbox_dir>/<conversation>`) and `_EFR_HS_SBX_BIN`
  reach a zsh with the integration when the config names both; the integration reads
  them once and removes them from the environment. The `env` file holds `SCRATCH` when
  the shell exports it, so a background job gets it too.

## Tier

Tier 2.

## Allowed dependencies

`efr-holder` (the `PtyHolder` trait, spawn specs, child status, the foreground query),
`efr-screen` (the screen handle, the mark scanner, `row_text`), `efr-protocol` (ids,
`Seq`, the screen snapshot types), `efr-sandbox` (the call dir's file names,
`SpecLaunch`, `SandboxResult` from `result.json`) and `efr-stdx` (`Clock`, `Rng`,
UUIDv7 ids, atomic writes, the scrubbed variable list). `xtask/src/deps.rs` holds the
allowlist.

Third-party crates: `tokio` (tasks, channels, `AsyncFd`), `bytes`, `rustix` (`fcntl` for
`O_NONBLOCK`, `tcgetattr` and `tcgetpgrp` for the input modes and the foreground group,
`writev` for an answer), `which` (finding zsh on the given `PATH`), `jiff` (the clock's
timestamps), `async-trait`, `thiserror` and `tracing`.

Dev-dependencies: `efr-pty` for the e2e tests, which watch zsh through `efr-screen`'s
vt100 backend (vt100 also backs the capture screens of the replay tests), `efr-test-support` for the manual
clock and the seeded generator.

## Invariant

- The shell is reached only through `Arc<dyn PtyHolder>` and a `PtyHandle`, so the
  holder milestone (efr-ptyd) changes no code here.
- Marks come from the stream itself, scanned in order with the bytes around them, so a
  command's output is exactly `recording[C.end .. D.start]` whatever the screen
  backend.
- A capture screen lives for one replay and no longer, so a finished run keeps no
  thread; only output that moves the cursor starts one. The same holds for the screen
  of a live tail, which a run reads at most once per `tail_interval`.
- Time and randomness are injected: every timeout runs on the `Clock`, and PTY ids
  and sentinel tokens come from the `Rng`.
- No log and no error message carries a command line or an environment value, or the
  text of an answer. No notice or `Debug` output carries an environment value or the
  text of an answer. The one place for a command line is a command left running: its
  notices, `LeftRunning` and `ShellError::HeldBy` carry the first 200 characters of
  its line and the row that asks, which the user and the model read; efr-shell never
  logs them.
- An answer reaches a terminal only while the same call's command runs, as far as the
  session has read the stream (`D` not yet read), the run reports a wait of the
  answer's kind, the job in the foreground is the one that was there at the look that
  reported it (by its process group), and, for a hidden answer, the terminal reads a
  line with echo off, all as read right before the write. A manual answer needs no
  reported wait and no kind, but a run that reports visible waits and, in the
  foreground, the job that the last look saw while the command ran. A sentinel run and
  a run whose command line starts a shell or a REPL report no visible wait and take no
  manual answer. A command in the sandbox takes no hidden answer, no answer to a wait
  that looks secret and no manual answer. The stop of an
  unanswered hidden wait signals only while that job holds the terminal, as read right
  before the signal.
- A shell that a background job adopted is out of its conversation's slot: only the
  job's `AdoptedRun` reaches it, and no answer reaches its command.
- A sandboxed run never types the model's line into the shell, never ends on a mark
  that sandboxed code can print, and never lets such a mark change the shell's state.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-shell
EFR_TEST_ZSH=1 cargo nextest run -p efr-shell   # also the e2e_ tests over a real zsh
just test-shell                                  # the same, with zsh installed
just test-shell-ubuntu                           # CI's shell job in an Ubuntu container
```

The startup files of the system still run in the `e2e_` tests, and they differ between
distributions: Ubuntu's `/etc/zsh/zshrc` binds keys, defines `zle-line-init` and calls
`compinit`. `just test-shell-ubuntu` runs CI's shell job in an Ubuntu 24.04 container
(`.github/ubuntu-shell.Dockerfile`) set up like GitHub's runner, with zsh from apt and
`/usr/share` writable by everyone, so these tests can be checked there before a push.
It needs Docker and keeps its cargo registry and target directory in `efr-ci/` under
`$XDG_CACHE_HOME` (`~/.cache` when unset).

The unit tests drive the manager over a fake holder whose PTY is a socketpair: the
test plays the shell with scripted bytes, sets the terminal modes through a fake
`TerminalModes` and moves a manual clock, so nothing waits on real time. `modes.rs`
reads the modes of real PTY pairs it opens. `nested_shell.rs` is tested with tables of
command lines that do and do not leave a shell or a REPL at its prompt. The test
recording sink can hold back the chunk that holds a given mark, as a slow store holds
the reader, which is how an `e2e_` test answers while a later precmd hook's command
holds the terminal and `D` has not reached the session. The `e2e_` tests (module
`e2e_zsh`) spawn a real zsh through `efr_pty::LocalPtyHolder`, watched through a vt100
screen, in a throwaway home with empty startup files; they skip with a message unless
`EFR_TEST_ZSH=1`, and nextest runs them one at a time in the `shell` test group. No
test uses the network, the user's home or the user's zsh configuration.

The sandbox's run end is tested over the fake holder (`sandbox/tests.rs`): the test
plays the trusted shell and the sandboxed command, scripts the holder's foreground
answer and writes the launcher's files. `e2e_zsh::sandbox` runs the wrapper, its check,
the apply file, the snapshot, the hooks, `ttyctl` and `efr-child.zsh` in a real zsh
with a fake launcher that records its arguments and runs the child script directly, as
the fake bwrap of the spec's section 16.1 does; these run wherever zsh does,
`just test-shell-ubuntu` included. Their trees lie below `target/tmp/efr-shell`, because
the wrapper keeps the shell out of `/tmp`. `e2e_zsh::launcher` drives the real
`efr-sbx` that `EFR_TEST_SBX_BIN` names (`just test-sandbox` sets it); its tests print
`skipped: <reason>` and pass when the variable is unset or the launcher's probe says
the machine cannot run the sandbox.

## Benches

The benches are ignored tests. `just bench-perf` runs them in release. They need no
`EFR_TEST_ZSH`, and skip with a report line when the machine has no zsh.

- `bench_perf_pty_read` (`src/e2e_zsh/perf/tests.rs`): a real zsh prints 50 MiB and
  500 MiB of text lines and 10 MiB of progress output that moves the cursor up. The
  bench reports the wall time, the CPU time of the test process, the count of chunks
  that the PTY reader hands on and the bytes per chunk. Its tree is below the target
  dir, not below `/tmp`. Budget: the largest chunk is more than one read of 16 KiB and
  at most 64 KiB, and the progress output comes in chunks of 16 KiB or more.
- `bench_perf_replay` (`src/replay/tests.rs`): `Replayer::render` on vt100 for
  512 KiB and 5 MiB of output that moves the cursor, and for 5 MiB kept as a run keeps
  it (1 MiB), and for 5 MiB on a vt100 that keeps 5,000 rows of scrollback, as ghostty
  does. It counts the capture screens and the history rows that their snapshots build;
  a screen whose scrollback is full builds none, because vt100 counts its rows first.
  Budget: no snapshot builds more than 1,000 history rows, the rows that the replay
  trusts. efr-shell names no backend, so the ghostty numbers come from
  `bench_perf_replay_screen` of efr-screen-ghostty.
