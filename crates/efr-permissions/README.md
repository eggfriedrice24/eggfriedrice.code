# efr-permissions

## Purpose

Pure permission policy. Before any tool call runs, `efr-conversation/src/turn.rs` asks
`Engine::decide(&DecisionInput { requirements, scope, origin, mode, conversation_policy })`
and gets `Allow` (run it), `Contain` (run it at once in the `auto` sandbox), `Ask`
(park the turn on an approval) or `Deny` (return an error to the model), with one
reason per requirement. `docs/permissions.md` describes
the rules for users: the permission modes, the built-in tables, how a command line is
read, config protection, and the `[[permissions.rules]]` of `config.toml` with
examples.

The permission mode (`efr_protocol::Mode`: `manual`, `cautious`, `auto`, `full`) picks
the built-in policy of a turn, `Policy::base(mode)`, and the user's rules follow it.
`Engine::with_rules(locations, rules)` builds the three machine policies once (full
mode uses the one of `auto`); a turn from a remote origin runs with at most `auto`
(`effective_mode`), and `is_local` names the origins on this machine. A mode newer than this crate gets the `manual` policy and fails
closed.

In `auto` (ADR 0029) every shell call runs in the sandbox, and the engine gives it more
only for a need that the model declared for that call in `needs`. The exits come from
the needs alone (`exits::exits`); no read of a line, a script or an output gives or
removes a grant. A read of a line can only refuse a call or make its route stricter.
Only `needs.outside` gives `Launch::Unsandboxed`.

Full mode (`Mode::Full`) skips permissions (efr's r017 plan, section 3): it runs the
model's commands as the user, with no sandbox, no question and no review.
`Engine::decide` judges a full call by the rules of `auto` on a machine with no sandbox
(`AutoSupport::for_full`). A full shell call gets no prediction from its line (efr's
r014 plan, 4.3, option F1). Its exits are a write exit for each path that the tool
declares as a write outside the write roots (`exits::declared_writes`: the record and
the home copy before the write). Then `settle` (`full.rs`) changes the reasons with one
`match` on each cause, with no wildcard arm: a built-in rule, a floor, a privileged
program, a settings change, a delete that undo does not cover and every exit run (an
exit keeps its reason, so `Decision::exits` lists it for the record); a user's or a
conversation's `deny` rule stays; their `ask` rule becomes a refusal
(`Cause::AskRuleInFull`), because full mode asks no question; an input error, the job
rule, a remote origin and the hard refusal stay. The hard refusal: for a full shell
call the engine adds one reason per delete that `exits::hard_refusals` finds
(`exits/critical.rs`, below), a delete of the whole tree of `/`, `~` or a dir above `~`
(`CriticalDelete::is_hard_refusal`), with `Subject::CriticalDelete` and
`Cause::GuardedDelete`; it is a refusal, whatever the rules say, also in a background
job. `Decision::critical` lists them, and `CriticalDelete::describe` gives the line for
the user. A full background job has no question either; it still refuses the rows of
`rows.rs` and a privileged program (the job rule), because nobody can stop a process
that outlives the job. Full mode guards against mistakes, not against a hostile model:
it reads only the line, so a script or a program that the line starts can do what the
user can.

Modules:

- `path_class`: `PathClass` and `Locations`. Every path a call touches is in one class,
  decided by the target path and never by the shell's working directory:

  | Class | Examples | Read | Write |
  |---|---|---|---|
  | Scratch | the conversation's `$SCRATCH` | free | free |
  | UserConfig | `~/.config`, `~/.zshrc`, other dot entries in `~`, extra config roots, a repository's `.git` in `~` or `$SCRATCH` | free | approval |
  | UserData | `~/Documents`, `~/p`, `~/.local/share`, `~/.cache` | free | approval, free inside the turn's registered project |
  | System | everything outside `~` | free | approval |
  | Secrets | `~/.ssh`, `~/.gnupg`, `~/.password-store`, `~/.local/share/keyrings`, `~/.netrc`, the credential files of common tools (`~/.aws/credentials`, `~/.codex/auth.json`, `~/.git-credentials`, `~/.config/git/credentials`, `~/.config/gh/hosts.yml`, `~/.config/hub`, `~/.config/github-copilot`, `~/.gcm`, `~/.docker/config.json`, `~/.kube/config`, `~/.npmrc`, `~/.pypirc`, `~/.config/gcloud` and more, listed in `path_class.rs`), `/etc/shadow`, `/etc/gshadow`, a process's `environ`, `root`, `cwd`, `fd`, `map_files` and `mem` under `/proc` (its tokens, and back doors to every other path), the daemon's `secrets/`, and the roots the config adds | denied | denied |

  `with_sealed_root` adds a secret root that no rule opens, which the daemon uses for
  its own `secrets/`. `with_write_sealed_root` adds a root that no tool may write and
  no rule opens for writing, while reading follows its class: the daemon passes efr's
  config directory and the real files behind the symbolic links in it.
  `with_efr_root` and `with_efr_binary` add efr's own runtime, data and state roots
  (each with the places below it that stay open: `$SCRATCH` and efr's trash) and efr's
  programs, which no tool writes in any mode. The `auto` sandbox adds more:
  `with_envelope_root` (a write root of every contained call), `with_private_root` and
  `with_cache_root` (write roots whose writes stay private: the private tmp and the
  cache overlays), `with_rebuildable_names` and `with_trash_root` (what a build or efr
  can make again), `with_floor_root`, `with_floor_group_root` and
  `with_link_floor_root` (floors with no group, with a `FloorGroup`, or with the group
  and the names of a dotfile link), `with_synced_root`, `with_sandbox_mask` and
  `with_credential_socket` (the socket of a credential agent, such as
  `$SSH_AUTH_SOCK`; the engine also knows such sockets by a word of their path, also
  `credential` for git's credential cache from v0.0.4), and `with_ssh_control_path`
  (a `ControlPath` of the user's ssh config, v0.0.5: a socket that it matches counts
  as a credential agent's socket).
  Classification
  is lexical: `.` and `..` are resolved by name,
  nothing is read from the disk, and a relative path has no class. Symbolic links may
  be resolved before a path is declared, so when `/home` links to `/var/home` a call
  may declare `/var/home/u/.ssh/id_ed25519`. The daemon therefore builds `Locations` from
  `efr_scope::Home::path()` and adds `Home::canonical()` with `with_home_alias`; a
  path, a scratch directory or a root under any form of `~` is classified as the same
  path under `~`. A root outside `~` whose resolved form differs is added in both
  forms.
- `request`: `DecisionInput`, `Requirements` (paths with `Access`: `Read`, `ReadTree`
  for a path read with everything below it, or `Write`; a command line and the
  directory it starts in; network; interactive; `may_prompt`, the soft flag of a line
  that may ask for a password through ssh, which gives no reason and which the check
  point reads for the call's time limit and the question's text; a
  `SettingsChange`, which only the
  daemon's settings tool declares; `destructive`, for a call that deletes or moves a
  file (a delete or a move of `apply_patch`); the shell tool's `needs` and
  `nested_shell`; and
  `CallFacts`, the facts about the declared paths and the program of a one-command
  line that the daemon collects for the `auto` mode, with each declared link and the real path it reaches, whose
  write takes the names of the link, and from phase B the answer to each `CoverAsk`
  of `FactRequest::covers` in `covered`: a `Coverage`, which `CallFacts::coverage`
  reads as `Unknown`, never covered, when no fact says) and `ConversationPolicy` (the
  conversation's `$SCRATCH` and its own rules). `efr-tools` has its own `ToolRequirements`; the forbidden edge keeps the
  crates apart, so the daemon's toolbox copies one into the other.
- `command`: `analyze` splits a command line into simple commands on `;`, `&&`, `||`,
  `|` and newlines, reading quotes and backslashes as zsh does, and fails closed with a
  `Construct` for anything a command rule cannot judge: a command, process or history
  substitution, a parameter expansion, a group or brace expansion, a here-document, an
  output redirection to anything but `/dev/null` (`2>&1` and `>/dev/null` are fine),
  a background job, an assignment other than `LC_*`, `LANG`, `TZ` and a few more, a
  pattern that could expand to an option (`*.rs`, but not `src/*.rs`), and builtins
  such as `eval`, `exec`, `source`, `.`, `alias` and `export`. The lexer is an
  allowlist: a character it does not know makes the line a construct. A simple command
  with any other pattern outside quotes is marked, and matches only a command pattern
  that counts no operands and forbids no word without a dash, because zsh may turn the
  pattern into several words, none, or a forbidden one.
- `command/git.rs` (v0.0.4, DL21 to DL26): the one table of git's global options
  (`OPTIONS`, as of git 2.56.0), each with its form (a value in the next word, a value
  after `=`, or none) and its class (`plain`, `place`, `steer`, `print`). `exact` finds
  the subcommand by the table and reads an option that it does not know as a flag.
  `views` gives the readings of a git command for a rule that asks or denies: every
  global option and its value removed; an unknown option read both as a flag and with
  a value in the next word, and after four of them every later word that does not
  start with `-` as a possible subcommand; a `-c alias.<name>=<value>` of the line read
  as its command, or `unreadable` when efr cannot read it (`!`, a quote,
  `--config-env`); and the dirs of `-C` (each relative to the one before) and
  `--work-tree`. `plain_view` removes only the `plain` options (`--no-pager`, `-P`,
  `--no-optional-locks`, `--no-advice`, `--no-lazy-fetch` and the pathspec options),
  for a rule that allows. The delete guard of `exits/critical.rs` takes the positions
  of git's options from `exact` too (DL28).
- `command/globals.rs` (v0.0.5, OQL4): a table of the global options of `systemctl`,
  `cargo`, `docker` and `kubectl` (`TABLES`), each option a flag, an option with a
  value (in the same word or the next) or an option that can set an alias of a
  subcommand (`cargo --config` with a file or an `alias` key, `kubectl --kuberc`).
  `readings` gives the places where the subcommand may stand for a rule that asks or
  denies: each option of the table skipped with its value, `+toolchain` skipped for
  `cargo`, an unknown option read both as a flag and with a value in the next word,
  after four of them every later word that does not start with `-`, and `unreadable`
  for an alias or past 64 places, so the rule matches. The tables hold only the
  options whose form is sure; a missing option is read both ways. `cargo -C` gives a
  dir for `under`. A rule that allows reads no reading.
- `command::directory_change` (v0.0.5, OQL9): where a `cd`, `chdir`, `pushd` or
  `popd` goes: home, one directory that the word names (absolute, `~` or below `~`),
  or unknown (a relative target, `cd -`, a stack entry, `popd`, `pushd` alone, two
  operands, a pattern, or a `cd` behind a wrapper such as `time`).
  `policy/place.rs` walks the line: before the first change each command runs in the
  start dir (`Place::Start`), after one in the start dir or any target so far
  (`Place::Among`, at most 32 dirs), after an unknown one anywhere (`Place::Unknown`).
- `policy`: `Policy`, an ordered list of `Rule { action, resource, effect }` in which
  the last match wins. A `command` resource is a `CommandPattern`: the program, the
  words that must follow it (`args`, with `a|b` alternatives and a trailing `*`), the
  words that must not appear (`forbid`: `--long` with its abbreviations, `-x` inside a
  cluster, `-word` as `find` reads it, or a substring of an operand), `min_operands`
  and `max_operands`, `max_options` (with `max_operands`, 0 allows the `args` alone),
  `under` (`Under`: a directory, `"project"` or `"scratch"`) where the command must
  run, and `check` (`Check`, in `policy/check.rs`): a check of the
  words that a list of words cannot express, `sed_print_only` for a `sed` that only
  prints and `ref_names` for git operands that can only be refs. A command rule with
  the action `network` matches the network access of that command. For the program
  `git`, `Rule::runs` reads the rule's effect (DL20): a rule that asks or denies
  matches the raw words or any view of `command/git.rs`'s `views`, so `ask git push`
  asks for `git -C ~/p/app push`, and its `under` also counts the dirs of `-C` and
  `--work-tree`; a rule that allows, the built-in read-only rows included, matches the
  raw words or the plain view only, so `allow git log` matches `git --no-pager log`
  but not `git -C ~/other log`. Every check of the pattern reads the view's words, so a
  global option never counts as an operand or a forbidden word. The last match still
  wins, and a conversation's rules read the same views. A rule that asks or denies, for
  any program, also reads the forms of `command::run_forms` (OQL3): the program by its
  base name (`/usr/bin/git push`) and, behind a wrapper of `WRAPPERS` (`env`, `nice`,
  `timeout`, `xargs` and the rest), each later word that does not start with `-` as the
  program, so `env git -C ~/p/app push` meets `deny git push`. efr does not know which
  words a wrapper takes as values, so the rule may match more than runs, which only
  asks or denies more. A rule that allows reads neither form. A rule reads at most
  `MAX_FORMS` (16) forms of its program in one command, because each form reads the
  rest of the command and a git form reads it again for each view; past the cap the
  rule matches in any place, so `env git git git ...` asks or is denied. For
  `systemctl`, `cargo`, `docker` and `kubectl`, a rule that asks or denies also reads
  each place of `command/globals.rs`'s `readings` (OQL4), as a read form. `under` of a
  rule that allows matches only in `Place::Start`, before any change of directory; of
  a rule that asks or denies, in any dir of the place and of git's or cargo's `-C`, and
  in every dir for `Place::Unknown` (OQL9), as a read form, so such a match only
  makes the effect stricter. For a line that `analyze` cannot split, and for every
  line in full mode, the engine also reads each command that the lenient split of
  `exits/scan.rs` finds in it (`exits::rule_commands`: past the reserved words and
  the wrappers such as `sudo`, and one level into `eval` and a shell's `-c` string)
  against the command rules that ask or deny, with an unknown place (`Engine`
  `tightened`): the strictest one that matches decides when it is at least as strict
  as the rules for every command line, so `cd "$DIR" && git push`, `sudo git push`
  and `if x; then git push; fi` meet `deny git push` in full mode.
  `Policy::base(mode)` is the built-in policy of a mode: `manual` is `any any ask`
  and the secrets rule; `cautious` is `Policy::defaults()`, the table above as eight
  rules followed by the read-only commands of `policy/defaults.rs` (`ls`, `cat`, `rg`,
  `git status`, `systemctl status`, `journalctl` without `--vacuum*`, `pacman -Q*`,
  `find` without `-exec` or `-delete`, `cd`, `pushd`, `popd`, `sed` that only prints
  and more; `env` and `printenv` are left out because they print tokens, and
  `systemctl show` must name a unit, `ps` may hold no `e` outside a long option and no
  `--format`, and `jq` may use no `env`, `$ENV`, program file or module, for the same
  reason); `auto` is a table of its own: reading allowed, writing allowed
  in the project, `$SCRATCH` and, for a shell call, the envelope roots
  (`Locations::with_envelope_root`), secrets denied, and every command line
  `contain`; `full` has the rows of `auto`. `policy/defaults.md` is the read-only table for the docs, and tests keep
  it, the table in `docs/permissions.md` and the data equal. `Policy::new` and
  `Policy::push` refuse a rule with the effect `contain` and the `envelope`
  resource, which only the `auto` policy uses. Rules deserialize from TOML with
  unknown keys refused, and every rule is checked when a policy is built.
- `decision`: `Effect` (`Allow < Contain < Ask < Deny`), `Decision` and `Reason`, whose
  `Display` is the one line that goes into a log, an approval summary or a denied tool
  result. `Decision::exits` lists the exits of an `auto` call, and
  `Decision::view_grants` the grants of its views (`Subject::View`), which need no
  exit.
  The `Subject::Command` of a line of several simple commands that asks or is denied
  lists in `deciding` the words of each simple command that got the line's effect, in
  the order of the line, so an approval can name them.
- `engine`: `Engine::decide` and `effective_mode`; `Engine::with_support` sets what the
  machine's sandbox supports (`AutoSupport`: the egress, the bus proxy, undo, the
  home store that copies each home write, the mount view, the network view).
  `sandbox.ask_destructive` no longer changes it (r015). A full call decides with
  `AutoSupport::for_full`: the host's mounts and network, and `undo` and the home store
  as efrd set them; it needs no probe. A delete or a move of a file tool in `auto`
  asks no question when each path that it writes lies below `$SCRATCH`, the model's
  own dir, which no snapshot takes, or, with `undo`, is covered: by the turn's
  snapshot in the turn's project, by the home store elsewhere.
  `Engine::path_facts` tells where a path stands for a call in `auto` (`PathFacts`: its
  class, whether it lies in a write root, on a floor or in a synced folder, and what
  can make it again, `Rebuild`: a cache, the build output of a registered project or
  efr's trash), so the conversation builds the facts of an exit record from the roots
  that the engine uses. `Engine::decide_cache_delete` decides the deletes that a
  contained call made in a cache overlay: one `write` exit per real cache file, with
  the source `cache_delete`, for the classifier.
- `exits` (ADR 0029): `exits`, which gives the exits of a shell call in `auto` from
  the model's `needs` alone (`needs::exits`, the dedup, `whole_session_bus`,
  `named_targets`) and the daemon's `CallFacts` about them. It never reads the line, a
  script or the output to find a need, and nothing that reads a line gives a grant.
  Each `ExitNeed` has a kind, the grants that an allow opens, the bind of a write
  (`WriteBind`), its `Approver` (the classifier, the classifier when a user message
  names the exit, only the user, or `Guarded`: an exit of the highest risk, which the
  classifier may judge only when a user message names it: a package publish and the
  whole session bus. A rule that gives an exit to the user only raises the approver,
  so a guarded exit stays guarded), the `names` that name it, and what efrd copies
  into its home store first (`copies`: a `Home` file, or a `HomeDir` with what it holds
  for a dir target and the parent that a `Parent` bind opens; `backup_before_write`
  when it copies anything). `ExitNeed::runs_unsandboxed` is true only for the kind
  `outside`. The engine never reads user text: `names_match` is the one check of the
  user's messages, for the turn's route and the exit record alike. Path forms match as
  text, only as whole path components; word forms and the phrases of `NAME_PHRASES`
  match whole words, a stem of `GENERIC_STEMS` names nothing alone, and the bare stem
  of a program, a unit, a desktop entry or an agent config names nothing (only its
  name with the suffix). A form that starts with `.`, such as the bare name `.env`
  that a `masked_read` of a project `.env` also has, matches as a path form, so "my
  .env" names it and `.env.local` does not. A name of `needs.desktop` is a `desktop_ipc` exit with
  `Grant::Desktop` of that kind; efrd finds the socket. A desktop socket that the model
  names in `needs.sockets` gets the grant of its desktop, never its path. The reads of
  a line that stay can only refuse a call or make its route stricter: the user's rules
  and efr's built-in deny of its own secret and config, `unsandboxed_line_problem`
  (the one-command rule of an `outside` or login line), the delete guard
  (`exits/critical.rs`, below), the refusal of a program of `PRIVILEGED` that the
  strict split finds in a contained line, and two labels from the one command of an
  `outside` or login line: `privilege` (`command::privileged`) and the publish guard
  (`npm`, `pnpm` or `yarn` `publish`, `cargo` `publish`, `yank` or `owner`,
  `twine upload`, `gem push`, with a login grant). The registry exception of the
  request rule is keyed on `needs.hosts`: every host in one ecosystem of
  `REGISTRY_HOSTS`. `tool_fact_requests` tells the daemon which facts a file tool
  needs, from its declared paths, and `FactRequest::with_needs` does the same for the
  needs of a shell call: it asks the kind of every target of an exit (the paths of
  `needs.write`, `needs.sockets` and `needs.unmask`, and a host device of
  `needs.device`), so the exit record says `exists: false` for a missing socket too
  (H08, 0.0.17); `FactRequest::with_programs` asks for the program of the one
  command of an `outside` or login line, from the strict split. `lenient_commands`
  reads a line through a lenient split that never fails, for the delete guard and the
  rows of a job; it reads substitutions 64 levels deep. `exits/placed.rs` holds
  the wrappers, `base_name`, `placed_commands`, `is_shell_word` and the zsh builtins
  and reserved words, for the delete guard and `with_programs`; `exits/devices.rs` the
  device nodes of the sandbox (`is_host_device`); `exits/needs.rs` also `reaches_job`
  and `ProxyRoute`. The engine checks each path of a declared need (the target and the
  path that a bind opens, also the directory of a `Parent` bind) against the `deny`
  and `ask` rules of the user and of the conversation: a write and a socket as a
  write, an unmask as a read. Such a rule only refuses or asks; built-in rules and
  floors stay with the exits (r015 review, B2).
- `full`: `settle`, the settle pass of a full call (DF3; efr's r017 plan, 3.2), a pure
  function of the reasons and of which causes are built-in rules of the deciding
  machine. A table test (`src/full/tests.rs`) has a row for each `Cause`.
- `rows` (efr's r014 plan, 4.3; efr's r017 plan, 3.1 point 6): the built-in rows of a
  background job outside `auto`. Each row names a command by its program and verb
  with a `CommandPattern` and gives its kind (`privilege` or `persistence`). No job
  outside `auto` may hold such a command, because its process or change outlives the
  job: `docker run`, `podman run`, `systemd-run`, a `systemctl` change,
  `systemctl --user start` and the other start verbs, `busctl call`, `crontab` other
  than `-l`, `at`, `batch`, linger. `rows::hits` reads the lenient split of the line,
  so a substitution or a group hides no command; the program counts as written, by its
  base name and behind a wrapper, and the verb counts after the program's own options
  (the option tables of `command/globals.rs` for `systemctl` and `docker`). The first
  row that a command matches decides it. A row only refuses a job; `auto` never reads
  it.
- `exits/critical.rs` (the delete guard, DF4): `exits::critical_deletes` finds the
  deletes of a line that the delete guard holds, each a `CriticalDelete` with its
  simple command and its target. `exits::hard_refusals` gives the ones that full mode
  refuses: those that `CriticalDelete::is_hard_refusal` keeps, found with the empty
  reading too (efr's r017 plan, 3.3 read 4, full mode only): a word with an expansion
  that efr cannot read is read again with the expansion empty, so `rm -rf "$X"/*`
  reads as `rm -rf /*`, and a `cd` to a word that efr cannot read goes to `~`. A
  delete that only the empty reading finds (`CriticalDelete::empty`) names the
  expansions whose empty value makes it, as groups in `CriticalDelete::if_empty`, one
  group for each word that gives the target (efr's r017 slice 2 plan, D23):
  `rm -rf "$A/$B"/* "$C"/*` is `[[$A, $B], [$C]]`. A variable is `$BUILD`, a
  substitution its opening with its first two words, such as `$(git rev-parse …)`
  (`scan::expansion_names`), and `$HOME` reads as `~` there too, so `"$HOME/$SUB"`
  names `$SUB`. The names of a `cd` that efr cannot read, and of the dir option of a
  wrapper (`env -C`, `sudo -D`, `run0 -D`), go with the dir where the empty reading
  takes it (`DirNames`, from the first `cd` that reaches each dir; the start of the
  line has none), and a target below that dir takes them into its group: `cd $BUILD
  && rm -rf *` deletes `~` if `$BUILD` is empty. The names change the words, never the
  targets. The map costs one entry for each dir of the walk, in full mode only.
  `CriticalDelete::refusal_kind` gives the parts of the refusal for
  `tool_call_completed.refusal_kind`, and its whole words are the text that the user
  reads. It is pure and reads only the line, the locations and the turn's roots. It reads the line
  through the lenient split of `exits`, behind the wrappers (`sudo`, `env`, `nice`,
  `timeout`, `setsid`, `nohup`, `xargs`), in each substitution and in each branch
  that may not run (`false && rm -rf ~`; a substitution below the 64 levels that the
  split reads is an unreadable target), and one level into the literal string of
  `sh -c`, `bash -c`, `zsh -c` and `eval`. The delete forms are: `rm -r`, a pattern
  operand of a plain `rm`, `find` with `-delete` or an `-exec` of `rm`, `shred`, `srm`
  or `wipe` (its roots; the program of the `-exec` is also read behind a wrapper, as
  in `find ~ -exec sudo rm -rf {} +`), the sources of `mv`, the destination of
  `rsync --del*`, `chmod -R`, `chown -R`, `chgrp -R`, `setfacl -R`, `shred -u`,
  `srm`, `wipe`, and `git clean -fd` (the work tree of its dir, `-C` and
  `--work-tree`, or its paths). A target is critical when it is `/`, `~` or a dir above
  `~`; a system dir outside `~` (a dir directly below `/`, a dir of `SYSTEM_DIRS` or
  one directly in it, and the disks below `/run/media` and `/media`, `tables.rs`); the
  turn's project root or a registered project root; or a dir that holds what
  `Envelope::holds` counts (efr's config or own paths, a secret, a floor, two or more
  projects or real write roots). `Envelope::above_root_approver` reads the same
  `holds`, so the two cannot drift. A target that efr cannot read is critical too: a
  word with an expansion (`$HOME` and `${HOME}` at its start read as `~`, and `$PWD`,
  `${PWD}`, `$(pwd)` and `` `pwd` `` as `.`; `known_read` reads `${HOME:?}`,
  `${HOME:-x}`, `${HOME:=x}`, `${HOME%/}` and the other forms that keep the value as
  the variable, but not `${HOME:+x}`), a pattern of a tree form whose literal dir is
  critical or unreadable (`~/*`, `"$X"/*`), a relative word where the dir is not
  known, and the input of `xargs` unless a `find` gives it. Three reads give a target
  that the line does not show, from the dir where the command runs, and mark it
  `CriticalDelete::resolved` (efr's r017 plan, 3.3): a pattern with no literal dir in
  a tree form (`rm -rf *` is the dir itself; only an unknown dir makes it unreadable),
  `$PWD`, and the input of `xargs` from a `find` whose root is `/`, `~` or a dir above
  `~` (any other critical root keeps the input unreadable, and plain roots give no
  target). A plain `rm` behind `xargs` counts too when such a `find` gives it the
  names: `find ~ -type f | xargs rm` removes each file of `~`. Each delete also says
  whether it removes the whole tree (`CriticalDelete::whole`): not for `chmod -R` and
  the other changes of modes or owners, a pattern of a plain `rm`, or a `find` that a
  name test narrows (`find_narrows`: `-name`, `-iname`, `-path`, `-ipath`,
  `-wholename`, `-iwholename`, `-regex` or `-iregex` before the action, outside
  parentheses, not negated, with a pattern that is not only wildcards, and no `-o`,
  `-or` or `,` in the line). A pattern of a test of the whole path (`-path`,
  `-wholename`, `-regex` and their `-i` forms) must name a dir or a file below the
  root: `*/*`, `'/home/*'`, `"$HOME/*"` and `./*` match each path, so they do not
  narrow. Two forms are narrower: a pattern of a plain `rm` is critical only in `/`,
  `~`, a dir above `~` or a system dir (`rm *.o` runs), and `git clean` in the turn's
  own project root is not critical, because the project snapshot covers it. A literal
  `cd` before a command moves its dir (`Segment::cds`, a part of one list that all the
  segments of a line share); a `cd` is also `builtin cd`, `command cd` and `chdir`,
  and the dir of `env -C`, `sudo -D` and `run0 -D` (also `--chdir`) for the command
  that they run. Because a `cd` can fail or run in a subshell, the dir before each
  `cd` counts too. From one start the guard reads each `cd` of the line once
  (`DirWalk`). A brace word such as `~/{p,x}` is expanded. A delete inside a script or
  a program is not seen. `auto` reads the guard too (ADR
  0029): a hit is refused with no review, in a contained call and in an `outside`
  line, except one project root (it runs in a contained call, and an `outside` line
  goes to the reviewer with the note `the line deletes the project {path}`), and a
  target that efr cannot read or knows only from the dir (it runs in a contained call,
  and an `outside` line is refused, with the path when efr knows it).
- `needs.view` (ADR 0029): `network` gives `Grant::NetView`, `mounts` the mount view,
  and `system_bus` and `session_bus` give `Grant::BusFilter { bus }`. A view is no
  exit: the engine adds one `Subject::View` reason per grant, which is `Contain`, with
  no review. A view that is off on the machine (`AutoSupport::netview`,
  `AutoSupport::bus_proxy`) is an error that names `needs.network` or `needs.bus`.
  `view` `network` with a member that needs a socket, or with a bus view, is an error
  (`Needs::check`), so the launch never drops a declared view in silence. Beside
  `needs.network`, which holds it, the network view is no error: it gives no grant,
  and `exits::notes` tells the model why.
  No line rule gives a view. The view is the call's namespace or bus, so a script of
  the call gets it too; seccomp, Landlock, the refusal of `listen` and the filter's
  rules carry the whole load.
- The whole session bus: a `bus` exit of `Grant::Bus { bus: Session }`, from
  `needs.bus` or a socket need of the bus (`/run/user/*/bus` or a socket that
  `Locations::with_session_bus` added, which efrd does for the `unix:path=` of
  `DBUS_SESSION_BUS_ADDRESS` and its real path), is `Approver::Guarded` in every case,
  named by `SESSION_BUS_NAMES` ("session bus", "dbus", "d-bus"), with the note
  `WHOLE_SESSION_BUS_NOTE` (`the whole session bus can start programs outside the
  sandbox`). The whole system bus keeps its approver.
- `jobs` (phase C): `job_refusal` names the exits that no background job may hold,
  whatever the user answers: `outside`, `privilege`, `masked_read`, `persistence`,
  `desktop_ipc`, the whole message bus, and the socket of a service manager or a
  container engine (`SERVICE_SOCKETS`). The one `masked_read` that a job may hold is
  the unmask of a `.env` file in the turn's project or a registered project
  (`ExitNeed::project_env`, set by `Envelope::masked_read`; the user's decision of
  2026-11-20), on the strict route. The engine
  denies such a part of a job's line with `Cause::NotAsJob` (`JOB_REFUSAL`: run that
  part in the foreground, and the rest as a job). Outside `auto` no exit is found for
  a job, so `jobs::outliving_parts` refuses what stays from code that stays (efr's r014
  plan, 3.4 item 7): a program that runs as another user on the strict split (on a
  line that it cannot split, such a program anywhere), a command of a row that no job
  may hold (`rows.rs`), and a declared write of a floor file. In every mode a socket of
  `SERVICE_SOCKETS` that the model names in `needs.sockets`, such as
  `$XDG_RUNTIME_DIR/systemd/private`, is a `privilege` exit that only the user approves
  (phase E), as a container engine's socket is: through it a call starts any unit
  outside the sandbox.
- `network` (phase D2): the host list of efr's network proxy, which the config check,
  the engine and the proxy share. `Preset` holds the six presets of spec 8.3 and their
  hosts (`@github-read` also has `release-assets.githubusercontent.com`; no preset has
  `api.github.com`, which takes writes with a token); `REGISTRY_HOSTS` is a view of
  them. `HostList::compile` reads `network.allow`, `network.deny`, the
  `[[network.hosts]]` tables (`HostTable`) and the pacman mirror hosts, and refuses an
  entry with a `HostError`: `*` alone, a `*.suffix` with fewer than two labels, a name
  outside ASCII (write the `xn--` form), a bad label, an unknown `@preset`, an IP
  address outside `[[network.hosts]]`, port 0. `HostList::decide` gives `Allowed` (with
  `http` and `private`), `Denied` or `NotListed` for a host and a port: deny wins over
  every allow; a plain entry allows 443, an `http` entry also 80, an entry with a port
  only that port; `*.example.com` matches the names below `example.com`, not
  `example.com` itself. `host_and_port` reads a host word of the model or of a URL
  (port 80 for `http://`; `None` outside ASCII), and `is_ip_literal` finds every form
  of an IP address that getaddrinfo reads. `parse_pacman` reads the `Server =` and
  `Include =` lines of the pacman files that efrd reads. `network/tokens.rs` holds the
  line scans of DP25: `token_hosts` finds a token key or a URL with a password in a
  project's `.npmrc`, `.yarnrc.yml`, `.yarnrc`, `bunfig.toml` or cargo config and
  gives every host that the file names plus the ecosystem's registry hosts;
  `git_tokens` finds the remotes, `insteadOf` bases and `extraHeader`s of the git
  config that carry a credential, and the credential helpers that can hand a call a
  token: `helper_kind` sorts a helper value into a `HelperKind` (gh's
  `gh auth git-credential`, libsecret, `store` with or without `--file`, `cache`, Git
  Credential Manager, another shell form, or a program that efr does not know), and
  `HelperScope` holds the host of a scoped helper, or every remote for an unscoped one
  and for a scope whose host efr cannot read (v0.0.4). `HelperKind::denies` says
  whether a helper denies its hosts: gh's only when efrd finds that the call can reach
  gh's token. `Engine::with_hosts` gives the
  engine the list (`Engine::hosts`; empty by default). For a call with `needs.hosts`,
  `CallFacts` gets the remotes of the turn's project (`RemoteFact`, each URL a
  `RemoteUrl`; `project_remote`) and `refused_hosts`, the hosts that the proxy
  refused. `CallFacts::reach_ports` holds the forwarded ports of the conversation's
  running jobs (v0.0.4 shell items, DS43): a contained call reaches them on
  `127.0.0.1` and `[::1]` through its reach helper, so a `needs.hosts` entry of one
  makes no exit and gets a note. A missing fact is an empty set.
  Under `Egress::Proxy`, `needs.hosts` reads the list: a host that the list allows
  drops out with a note, because the proxy serves it; a host that the list does not
  allow and does not deny is a `host` exit with `Grant::Host` of that one host and port
  (port 80, from `http://`, means plain `GET` and `HEAD`); a denied host drops out
  with a note. A host name on port 22, or an `ssh://` word (`network::ssh_scheme`,
  port 22 when it names none) on a port other than 443 and 80, is a `host` exit with
  `Grant::Host` of that one host and port and `Approver::User` (`ProxyRoute::Tunnel`):
  the proxy carries a raw tunnel there for ssh, and its part names the port
  (`needs.hosts github.com:22`). This ssh route comes after a deny and before the
  allow list, so a host that the list has on its ssh port gets the same grant and no
  note; when the list has it there with `private = true`, it gets `Grant::OpenNetwork`
  instead, because the proxy refuses a private address for a raw tunnel. An `ssh://`
  word on port 443 or 80 is an error. `network::is_web_port` is the one test of 443
  and 80 that the engine, the proxy and the review facts share.
  `localhost`, an IP address and another port other than 443 and 80 give
  `Grant::OpenNetwork` (`ProxyRoute::Open`) with `Approver::User`, as `needs.network`
  does: the proxy cannot serve a dev server, a service on the host or the LAN, or a
  client that does not use `HTTPS_PROXY`. A word that is no host is an error. With
  `Egress::None` every host need is a `host` exit with `OpenNetwork`. No line read
  gives a host exit: a host that a command reaches without a need gets 403 from the
  proxy, and a send outside the proxy finds no route.
- Logins as grants (ADR 0024): `Locations::credential_root` gives the credential root
  of a secret path that is a tool's login (`HOME_SECRETS` and the roots of
  `permissions.secret_paths`); efr's own secrets (the sealed roots), `SYSTEM_SECRETS`
  and the `/proc` secrets stay floors (`Envelope::is_floor_secret`). A read of a
  credential (`Envelope::credential_read`, also from `needs.unmask`), a variable of
  `needs.env` (`Grant::Env`; `EFR_*` and `efr_protocol::EFR_KEY_NAMES` are `config`
  floors) and `needs.keyring` (`Grant::Keyring`) are `masked_read` exits with
  `Approver::User` and a note. An agent's socket and a socket under a mask are
  `Approver::User` too, and a socket in a credential dir also lifts its mask.
  `ExitNeed::carries_login` marks such an exit, and `exits::login_line_problem` is the
  one-command rule of a line that gets one. `needs.outside` is `Approver::User` with a
  note, and it is the only exit that runs outside the sandbox. An unmask opens exactly
  the hidden path that it names: `needs.unmask` of a path that no mask hides, but with
  secrets below it (`Locations::secrets_below`, such as `~/.config/gh` above
  `hosts.yml`), is an error that names at most 4 of them.
- `needs.write` (ADR 0029): a declared path is a bind in the sandbox or an error, never
  a run outside. It opens exactly the declared path, never the directory around it
  (`Envelope::declared_bind`, efr's r015 fix plan, B2): an existing directory below
  home is bound (`Target`); an existing file alone, in any directory (`TargetOnly`); a
  new path is made by efrd first (`MakeDir` for a word that ends with `/`, else
  `MakeFile`; the first missing directory when one on the way is missing,
  `MakeFirstDir`) and bound. With no fact, a path counts as an existing file. Only full
  mode binds the parent of a file (`Parent`, `Envelope::bind`).
  A path in a synced folder gets the same binds, kind `synced_write`, `Approver::User`.
  A floor file, a mask, a path at or above a write root and a path outside home are
  errors with the reason (`it runs code later`, `the sandbox hides it`, `it is at or
  above a write root`, `it is outside the home directory`). A write that no contained
  bind serves has no bind (`WriteExit::bind` is `None`); only full mode records one. A
  container or service socket of `needs.sockets` is `Grant::Socket` in the sandbox,
  kind `privilege`, `Approver::User`, and never a job; the sandbox plan binds it only
  when the grant names a socket of `SERVICE_SOCKETS` and the path after every link is
  one too, and never in a job (`efr-sandbox`).
- `unsandboxed_line_problem` reads the exact exit status words (`$?`, `$status`,
  `$pipestatus`, `$PIPESTATUS`, and these names with a subscript of literal digits) as
  the number that they are, and `$SCRATCH` and `${SCRATCH}` with no name character or
  `[` after them as a path (`known_words_as_literals`): efr sets `SCRATCH` in every
  child. Every other expansion stays refused. `FactRequest::with_programs` takes the
  conversation's scratch dir and fills it in, so a program such as `$SCRATCH/run.sh`
  gets its facts.
- `exits/control.rs` (v0.0.5, OQS17): an ssh control socket is a logged-in session,
  and it, not the host of the line, decides where a command runs. A `needs.sockets`
  socket that efrd says an ssh process listens on (`CallFacts::ssh_sockets`, from `FactRequest::sockets`), or that a
  `ControlPath` pattern of `Locations` matches (`matches_pattern`: each `%` token and
  `${NAME}` matches any text), is `Approver::User` with the same note, and the
  always-allow check refuses a rule of it as a credential agent's socket.
- `tables`: `SANDBOX_MASKS`, `PROTECTED_NAMES` and `PERSISTENCE_FLOOR_GROUPS`, which
  the engine and the daemon's sandbox planner share, as they share the secrets
  (`secret_paths`, `Locations::secret_paths`). `PERSISTENCE_FLOOR_GROUPS` gives each
  floor its `FloorGroup`, which decides the phrases that name its files. From phase E
  `~/.local/share/dbus-1` is a floor (group `Autostart`): the bus starts the program of
  a service file there outside the sandbox when a client calls its name, and the
  filtered bus proxy lets a call reach a listed name.
- `bus` (phase E): the rules of the filtered bus proxy. `DEFAULT_RULES` holds the read
  methods that the probe recorded for the read forms of `systemctl`, `loginctl`,
  `hostnamectl`, `timedatectl` and `localectl`, and the calls of `notify-send`
  (`Notify`, `GetServerInformation`, `GetCapabilities` of
  `org.freedesktop.Notifications`), each an exact member at a path (no
  member glob, no `IFACE.*`, no rule with a path alone). `GetUnitProcesses` and
  `GetUnitByPID` are not in it, and the session bus has no `Properties` rule at
  `/org/freedesktop/systemd1`, so the user manager's `Environment` stays out.
  `tests/fixtures/bus-recording.toml` holds the recorded calls, and a test keeps it and
  the table equal. `BusRule` is one `[[dbus.allow]]` entry; `check_rules` refuses an
  entry with `*`, `IFACE.*`, a path alone, no call, a name that is not a well-known bus
  name, the bus driver, `Properties.Set`, a protected service (`FLOOR_NAMES`: secrets,
  portals, polkit, Flatpak, kwallet, dconf), a member of a service of the defaults that
  does not start with the word `Get`, `List`, `Can` or `Lookup`, or a member of any
  other service that starts with a word of `WRITE_MEMBER_PREFIXES`, without case
  (`PermissionsError::BusRule` with a `BusRuleProblem`). `BusFilter::compile` lays the
  entries of one bus over the defaults, and `BusFilter::proxy_args` gives `--filter`,
  `--log` and one `--call` per rule, never `--talk`, `--own`, `--see` or
  `--broadcast`.
- `always` (phase E): `AllowRule`, one `[[sandbox.allow]]` always-allow rule: `host`
  (one host and port), `write` (a directory, with an optional `project`) or `socket`
  (one socket path). `AllowRule::describe` gives the rule in words, and
  `AllowRule::check_shape` checks what needs no fact about the machine
  (`PermissionsError::AllowRule` with an `AllowRuleProblem`): one ASCII host name that
  is no pattern, IP address or `localhost`, a port above 0, and paths that are absolute
  or below `~/` with no `.` or `..` part. `CallFacts::real_paths` gives the real path of
  each write grant path and named socket of a call (`FactRequest::real_paths`: each
  path that the line, `needs.write` or a declared write writes below `~`, with its
  parents below `~`, and each socket of `needs.sockets`).

  `Engine::with_allow` checks each rule against the engine's locations and host list
  (`Engine::check_allow`, `always/check.rs`), so the daemon sets the rules last. A rule
  that fails is kept, disabled with its `AllowFloor`, and never covers a call: it never
  fails the engine, because a rule can turn bad with no edit (a new project, a new
  dotfile link). `Engine::allow_rules` lists the rules with their marks. A `host` rule
  may not name a host of `network.deny`. A `write` rule may not name `~`, a dir above or
  outside it, a secret, efr's config or own dirs, a mask, a synced folder, a git dir, a
  floor or a dir below one, a dir above a built-in floor of the home directory (such
  as `~/.config`), a write root or a dir above one, or a dir of more than one project. A
  `socket` rule may not name the socket of a service manager or a container engine, a
  path below `$XDG_RUNTIME_DIR/systemd/`, a bus, a credential agent, a desktop socket, a
  socket in a real write root, a mask, a secret or efr's own dirs.

  `Engine::always(decision, project)` gives the `AlwaysVerdict` of one call
  (`always/cover.rs`): `Covered { index }` when one enabled rule covers every exit of
  the call, else `Offer(rule)` with the rule that an `a` answer would save (it passes
  `check_allow` and covers the call), else `None`. Only an `auto` shell call whose only
  deciding reasons are its exits may be covered, and only when each exit is a `host`,
  `write` or `socket` exit that the classifier judges on its own, runs in the sandbox,
  holds only narrow grants (one `Grant::Host`, a contained `Grant::Write` bind, one
  `Grant::Socket`) and comes from no cache delete. So privilege,
  persistence, upload, desktop, masked-read, synced, above-root and outside exits, the
  bus and `OpenNetwork` are never covered. The apply checks: every write and socket
  grant needs its real path from the facts; a `write` rule covers a bind whose real path
  lies at or below its dir (and only in turns of its `project`, when it names one); a
  dir bind (`Target`, `Parent`, `MakeDir`) with a floor, a synced folder or a registered
  project at or below it, also one that does not exist yet, is never covered, while a
  file bind (`TargetOnly`, `MakeFile`) stays eligible; a socket that is a link or lies in
  a write root is never covered; and a user `deny` or `ask` rule for writes that names a
  grant path, a path below it or a dir above it (or `network` of every call, for a
  host) leaves the call to the classifier. A phone turn in `auto` has the exits of a
  local one, so the same rules cover it; only the phone cannot save a new rule.

## Tier

Tier 1.

## Allowed dependencies

`efr-protocol` only, for `Scope`, `Origin`, `Mode` and `ProjectId`. `xtask/src/deps.rs`
holds the allowlist, and forbids `efr-tools -> efr-permissions` so a tool can never
grant itself anything.

Third-party crates: `serde` (rules in the configuration), `schemars` (the JSON schema of
those rules, which `efr-config` publishes) and `thiserror`.

## Invariant

The engine is a pure function: no file system, no git, no clock, no environment. Its
decisions follow these rules, each covered by a decision table in
`src/engine/tests.rs`, `src/engine/tests/commands.rs`, `src/engine/tests/modes.rs` or
`src/engine/tests/protection.rs`, `src/engine/tests/settings.rs` and, where marked, a
proptest property:

- The floors hold in every mode but full mode (efr's r017 plan, 3.4): a privileged
  program asks, an interactive call asks (but in `auto`, where it runs contained), a
  remote origin never runs in full mode, asks outside `$SCRATCH` in `cautious` and
  `manual`, and asks for a call that declares nothing in every mode, secrets stay
  denied unless a user rule names them, a conversation's rules only tighten, and no
  tool writes a write-sealed root.
  `runs_as_another_user` reads a line for a privileged program as the engine does, so
  the check point makes the question of such a line local only in every mode.
- A delete or a move of a file (`Requirements::destructive`) asks in every mode but
  full mode, from every origin and also when every rule allows everything, on its own
  reason (`Subject::Destructive`, `Cause::Destructive`). The one exception is a turn in
  `auto` on a machine with undo, when the facts say that `efr undo` can bring back
  every path that the call writes. Its paths are judged as writes on their own reasons, so a
  denied path stays denied (`src/engine/tests/destructive.rs`).
- A change of efr's settings (the settings tool) asks in every mode but full mode,
  also in `auto` and also when every rule allows everything; no rule is read for it.
  A turn from a remote origin is denied it, also in full mode. `Engine::names_secrets`
  says whether a rule's resource names secrets, the rules the settings tool refuses
  to write.
- Outside full mode, a write-sealed root (efr's config) is denied for writing
  whatever any rule says, the user's and the conversation's included; a write of a
  directory above it, or above a secret no rule opens, asks even when a rule allows
  it.
- In the `auto` mode a shell call is at least `Contain`: no rule lifts the sandbox,
  and a path or network requirement that a built-in rule asks about is contained too.
  Each exit asks on a reason of its own (`Cause::Exit`), a secret or efr's config is
  denied, a user's `ask` or `deny` rule keeps `Cause::Rule`, and `nested_shell` is
  denied. A remote turn in `auto` is contained as a local one. `read_file` and
  `write_file` keep the `cautious` path rules, plus an exit for a sandbox mask, for a
  floor inside a write root, and for a write that a built-in rule asks about outside
  the turn's project and `$SCRATCH` (its path reason is then `Contain` with
  `Cause::ExitDecides`, so a lost exit still asks). `tests/it/corpus.rs` runs the 110
  lines of the command corpus (`tests/fixtures/auto-corpus.toml`) and checks the
  `auto` column of each line with no need (`C`, or `G`, `S` or `D` for a refusal of
  the delete guard, of a privileged program or of a rule) and the `full` and
  `full_exits` columns. The phase columns `p1`, `pa`, `pb`, `pd`, `pd2`, `pe` and
  `exits` are the record of the design before r014, the guesses that a line gave in
  each phase; the tests check only that they stay consistent with each other, and
  full mode's default column and the conversation's corpus test read them.
- The rule of `auto` (ADR 0029) holds as an invariant in two parts. For each line of
  the corpus and for generated lines, `decide` in `auto` with no `needs` gives no exit,
  no view and no question: it gives `Contain`, or a refusal by a rule of the user, by
  efr's built-in deny of its own secret and config, by the delete guard or for a
  privileged program. And for each such line L and each of a set of needs N, the
  exits, the views and the launch of (L, N) equal those of (`true`, N); the only
  difference allowed is a refusal or a stricter route from the reads that stay (the
  rules, the one-command rule, the delete guard, the refusal of `sudo` and the two
  labels). `Launch::Unsandboxed` comes only with `needs.outside`.
- Every exit starts with the approver of its kind (`ExitKind::user_only`): `outside`,
  `privilege`, `masked_read`, `desktop_ipc`, `persistence`, `synced_write`,
  `above_root`, and `host` with an `open_network` grant take the strict route. A
  `write` goes to the classifier; a floor file edit of a file tool goes to it only
  when a user message names the file and while `AutoSupport::floor_backup` holds. A
  socket of a credential agent or under a mask stays with the user; a socket inside a
  secret or efr's own roots is a floor.
- A write of efr's own programs, or of its runtime, data or state roots outside
  `$SCRATCH` and efr's trash, is denied in every mode but full mode (`Cause::EfrOwn`),
  and in `auto` a shell write there is a `config` exit.
- A shell call that starts a background job (`Requirements::background`) has the exits
  of the same line in the foreground, except that no delete counts as covered by undo:
  the job's call answers at once, and undo of its turn needs `--force` while it may
  still write. A part that no job may hold is denied in every mode
  (`Cause::NotAsJob`). Outside `auto` the engine refuses, also after a yes, a program
  that runs as another user (`run0`, `sudo`), a command of a row that outlives a job
  (`docker run -d`, `systemd-run --user`, `systemctl --user start`, `crontab -e`) and a
  declared write of a floor file; a desktop form, a bus or a mask read no longer refuses
  a job there. Outside `auto` and full mode each job asks the user
  (`Subject::Job`, `Cause::JobAsks`), whatever the rules say, and a remote turn runs as
  `cautious`, so it asks too (`src/engine/tests/jobs.rs`). A full job starts
  with no question; it refuses a command of a row and a privileged program (the job
  rule) and the hard refusal of the delete guard, and runs every other line, also a
  declared write of a floor file.
- In full mode (`src/engine/tests/full.rs`, `src/full/tests.rs`) the effect is never
  `Contain` or `Ask` (property `full_never_asks_and_refuses_only_what_it_keeps`). A
  call is refused only by the hard refusal of the delete guard (the catch table
  `full_refuses_a_delete_of_home_or_root`; `full_runs_a_delete_that_it_does_not_refuse`
  and `full_refuses_the_false_blocks_that_it_names` hold what it does not read and
  what it refuses by mistake), a user's or a conversation's `deny` rule, a user's or a
  conversation's `ask` rule (`Cause::AskRuleInFull`), the job rule, a remote origin
  and an input error. Everything else runs, by one table
  (`full_runs_what_it_asked_about_before`, which also checks that `auto` keeps its
  result): `sudo`, `docker run`, `crontab -e`, a write of `~/.zshrc`, a read of a
  secret, a write of efr's config, a tree read over a secret, the settings tool, a
  file tool delete that undo does not cover. Every exit stays in `Decision::exits` for
  the record. The decision does not change with the sandbox support of the machine.
  `tests/it/corpus.rs` checks the `full` and `full_exits` columns of each corpus row on
  the phase E machine and on one with no sandbox support (`full_corpus_rows_match`):
  each row runs, with an exit for each declared write, but the explicit `G` of row
  106, the hard refusal; no row goes to the classifier, and `auto` keeps every result
  (`auto_is_unchanged_by_full`).
- On a machine that runs NetView calls, a shell call in `auto` with `needs.view`
  `network` runs contained with `Grant::NetView` and no exit, so no classifier and no
  question. A call with no view gets none, whatever its line.
- `PRIVILEGED` holds the same six programs in every mode, so a user's `docker` rule
  keeps working in `cautious`. In `auto` a contained call with such a program on the
  strict split is refused at once, and with `needs.outside` its exit is `privilege`.
- A write of the project's root itself is not a project write, so it asks.

- Secrets are denied by default, for reading and writing. Only the machine policy (the
  user's configuration) can open one, explicitly: with a rule that names secrets, the
  class or an `under` path at or below a secret location. A rule for a wider resource
  (`read any allow`, `under = "~"`, the project) never opens a secret and can only
  make a decision about one stricter; a conversation's rules never loosen a secret or
  a system path, they can only tighten it (property). A sealed root, the daemon's own
  credentials, is denied whatever any rule says.
- Outside `auto`, a turn from the phone needs approval for everything outside
  `$SCRATCH`: an `Allow` becomes `Ask`, `Deny` stays `Deny`. In `auto` a phone turn
  follows the policy of an `auto` turn of the shell. Any origin other than shell, CLI or proxy,
  including one added to the protocol later, counts as remote (property: the phone is
  never looser than the shell).
- A call that declares no requirement is allowed for the shell, the CLI and the proxy,
  and needs approval for every remote origin, because the engine cannot see what an
  undeclared call does (fail closed).
- Every form of `~` classifies alike: a secret reached through a linked home is
  still a secret (property: both forms of a path get the same class).
- `~`, `/` and the directories above `~`, in any form of `~`, are never treated as a
  project, even when the registry lists one: the project rule then matches nothing. Only the user data of the
  turn's own registered project is free to write.
- A scratch path of `/`, `~` or a directory above `~`, in any form of `~`, makes
  nothing scratch.
- A relative path, or a requirement that no rule matches, is denied (fail closed).
  Adding a requirement never loosens a decision (property).
- A command line is allowed only when every simple command in it is (property: no
  operator joins an asked command to an allowed one), so allowing `git status` never
  allows `git status; rm -rf ~`. A line that `command::analyze` cannot split is
  allowed only by the rules whose resource is `any`, which ask by default (property: no
  line with a `$(` or backquote outside single quotes is allowed by the defaults); a
  command rule that asks or denies can still make it stricter through the commands
  that the lenient split finds in it.
- A rule that asks or denies is never looser after v0.0.5's readings (OQL4, OQL9)
  than in v0.0.4 (property, `policy/tests/places.rs`): a match through a reading of
  the global options or through a dir that efr cannot prove only makes the effect
  stricter.
- `sudo`, `sudoedit`, `doas`, `su`, `pkexec` and `run0`, also behind a wrapper such as
  `env` or inside a substitution, always need approval: no command pattern matches
  them and an `allow` from a rule for every command line becomes `ask`.
- A path read with everything below it (`ReadTree`, which the shell tool declares for
  recursive searches, recursive listings and globs) needs approval when a secret that
  no rule allows lies below it, so `rg TOKEN ~/.aws` asks although `rg` is allowed and
  `~/.aws` is user config; naming a secret itself, as `cat ~/.ssh/id_ed25519` does, is
  denied.

What the engine cannot see, the caller owns: tools resolve relative paths before they
declare them, and the daemon adds what each declared path reaches through a symbolic
link (`ToolRequirements::with_real_paths`), so the shell tool's `cat notes`, where
`notes` links into `~/.ssh`, also declares the key. A link that a glob expands to, or
one below the root of a recursive search that the program follows, is not seen. A
pattern trusts that a program name means in the hidden shell what it says. The
hidden zsh removes global and suffix aliases, and every alias or function named like
a program of a command rule (the daemon passes them as
`efr_shell::ShellConfig::trusted_programs`); a program earlier on the `PATH` under
that name still runs instead. No repository configuration may run a program for
`git status` either: a `.git` is user config, so the model cannot write one without
approval, but configuration that a repository already has, or includes from its work
tree, still runs.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-permissions
```

Every test feeds literal inputs and asserts decisions; nothing touches the file system,
the network or the clock, and nothing needs Zig.

## Benches

Ignored tests that `just bench-perf` runs in release. They use the bench helpers of
`efr-test-support`, a dev-dependency only. A size that takes more than 10 s stops its
ladder, and a ladder that stops fails its bench. A cost that grows with the line has a
budget on its slope: below 1.3, where a linear cost has about 1. Each bench writes its
report before it checks its budget. These tests read the clock, and the scan bench
starts processes.

- `bench_perf_scan_nesting` (`src/exits/scan/tests.rs`): the lenient scan on `$(` 100,
  1k, 10k and 50k times, with and without the closing parens, on a thread with a
  stack of 2 MiB. Each depth runs in a child process (this test binary again, with
  `EFR_BENCH_SCAN_CASE`), because a stack overflow kills the process. Budget: every
  depth returns, with one segment for each level that the scan reads (64 at most) and
  one for the rest, and the slope stays below 1.3.
- `bench_perf_run_forms` (`tests/it/perf.rs`): `Engine::decide` with 20 user `ask`
  rules on `rm f1..fN` and `time rg x f1..fN`, N = 100, 1k, 5k and 10k, with the
  growth of the peak resident set. Budget: the slope of each line.
- `bench_perf_git_forms` (`tests/it/perf.rs`): `Engine::decide` with an `ask` rule
  for `git push` with `under` on `env` and then `git` N times, N = 100, 1k, 5k and
  10k. Each git form read its views over the rest of the line: 10k took 0.8 s.
  Budget: the line asks (the rule reads at most `MAX_FORMS` forms), and the slope.
- `bench_perf_rule_readings` (`tests/it/perf.rs`, v0.0.5): `Engine::decide` in
  `cautious` with `allow` for every command line and `ask` rules for
  `systemctl restart` and for `git push` with `under`, on three lines of N words, N =
  100, 1k, 5k and 10k: `systemctl` with N unknown options before `restart` (OQL4), N
  `cd`s before `git push` (OQL9), and `git push` with a substitution of N words, which
  `analyze` cannot split (OQL9). v0.0.4 allowed all three. Budget: each line asks,
  and the slope of each line. The line of `cd`s also runs in `auto` and in full mode,
  with the exits and the guard, N = 1k, 10k and 50k. Each segment of the lenient split
  (`exits/scan.rs`) copied the targets of the `cd`s before it, so 10k `cd`s took
  10.7 s in `auto`, and the guard (`exits/critical.rs`) read each list again for each
  segment, so 2k `cd`s took 41 s in full mode. Now the segments share one list
  (`scan::Cds`) and the guard walks it once (`DirWalk`). Budget: the slopes, and 10k
  `cd`s below 100 ms in each mode (about 10 ms and 15 ms). Two more lines of `cd`s
  end with `rm -rf *` (the dir of the command) and `rm -rf $X/*` (the empty reading of
  full mode), in `auto` and in full mode (efr's r017 plan, 3.3). The guard kept its
  deletes in a list and looked each new one up in it, so 10k `cd`s before `rm -rf *`
  took 1.4 s; a set (`Guard::seen`) makes it linear (about 8 ms).
- `bench_perf_decide_paths` (`tests/it/perf.rs`): `Engine::decide` in full mode on
  `rm -f` of 100, 1k and 6,400 files with each file declared as a write and its facts,
  as efrd gives them, in the project and outside it (`auto` gives no exit for a
  declared write of a line). Outside the project each file is an exit, and
  each exit looks up the facts of its path in maps (`exits/facts.rs`), not in the
  lists of `CallFacts`. Budget: the slope of each place. Each exit outside still holds
  its own copy of the text of the `rm` command, which is most of the rest of the cost.
- `bench_perf_decide_line` (`tests/it/perf.rs`): the base cost of one
  `Engine::decide` in `auto` on a typical line and on a line of 100 KB. It holds the
  scan of the delete guard, which reads each shell line of `auto` (efr's r014 plan,
  3.9, budget below 1 ms with the other new parts).
