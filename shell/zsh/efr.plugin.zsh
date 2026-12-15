# efr.plugin.zsh - talk to the eggfriedrice.code daemon from an interactive zsh.
#
#   , <prompt>     send a prompt with this shell's context (queues behind a running turn).
#                  It goes to this terminal's conversation of the scope where you send
#                  it: the registered project that holds $PWD (also below its root), or
#                  the one conversation of home, every place in no project. The
#                  conversation changes when you send a prompt, not when you cd, and a
#                  line before the reply says when it changes. A paste of several
#                  lines that all start with `,` is one prompt for each line: the first
#                  runs, and the others wait behind it in their order, as Tab in the
#                  input row queues them. A paste with any other line is one prompt
#   ,              a line of just `,` toggles sticky agent mode, as Ctrl+Space does
#   ,new [prompt]  start a new conversation for the scope where you are; this
#                  terminal's other scopes keep theirs. Without a prompt, the next `,`
#                  line starts it
#   ,! <text>      steer the running turn instead of queueing (from another terminal;
#                  the input row below steers from this one)
#   ,compact [focus]
#                  make room in the model's context of this terminal's conversation
#                  now: efrd writes a summary of the earlier turns, keeps the newest
#                  ones word for word and starts no turn; the focus says what the
#                  summary must keep. While a turn runs, efrd refuses it: the turn
#                  compacts on its own when its context is full
#   ,context [id]  show what fills the model's context of this terminal's
#                  conversation: the model's last count, efr's estimate of the next
#                  request by part, the largest items, the compactions and the cache
#                  use; it shows no text of a message and starts no turn. The words
#                  go to `efr context` as they are, such as a conversation id or
#                  --json
#   ,resume [N]    find a conversation to continue: with fzf 0.46 or newer, a live
#                  search picker below the command line (type to search the titles
#                  and the text, Enter continues one here, Ctrl-O prints it, Esc
#                  closes); without fzf, the recent conversations, the ones of the
#                  current project first, each with its number, title, project, age
#                  and turns. `,resume N` (or an id, or 4 characters of one) makes that
#                  one this terminal's conversation for its project again: the next
#                  `,` prompt there continues it, its hidden shell starts in its last
#                  directory and its jobs report here. When another open terminal
#                  holds it, efr asks first; `,resume --take N` moves it with no
#                  question. `,resume <words>` searches: the picker opens with the
#                  words, or without fzf the best matches print. It hands over the
#                  shell context and the words, but no prompt and no turn settings.
#                  After it, the terminal takes the mode of the conversation, also
#                  `full`, through `,mode <mode>`
#   ,last [id]     show the last turn of this terminal's conversation with its work in
#                  full (`efr history --last -v`): each call with its whole command,
#                  its last output lines and its whole diff, and each answer as one
#                  row. The words go to `efr history` as they are, such as a
#                  conversation id. It starts no turn and hands nothing over
#   ,copy [id]     copy the last answer of this terminal's conversation to the
#                  clipboard as plain text (`efr copy`): no Markdown marks and no rows
#                  of work. efr writes it to the terminal (OSC 52) and says
#                  `copied the last answer (1.2 KB)`; in tmux with set-clipboard not
#                  `on`, in GNU screen and on the Linux console it says how to allow
#                  it instead. It starts no turn and hands nothing over
#   ,away          tell efr that you are away from this terminal's conversation: a
#                  question then waits only a short time (presence.away_wait_secs),
#                  and its call does not run; your next input there ends it
#   ,shell [id]    answer or stop a command that still runs in the hidden shell of
#                  this terminal's conversation, such as an rsync that waits for a
#                  password after its call timed out: it shows the command and the
#                  line that it waits at; Enter answers, Ctrl+C stops it, a second
#                  Ctrl+C closes the hidden shell, Esc leaves it. Type such a
#                  password only here, never at the prompt. It also runs in sticky
#                  mode
#   ,mode [m]      this terminal's permission mode for its prompts: manual, cautious,
#                  auto or full; without a value, show it with its source and the
#                  choices; `default` lets the config decide again: the terminal
#                  sends `default` with each prompt, and that ends the mode of the
#                  conversation. A value that efr keeps prints one muted line, such
#                  as `,mode: auto for this terminal from the next prompt`. After a
#                  prompt that named no mode, the terminal takes the mode that its
#                  turn ran in, never `full`, and prints that line on stderr. A
#                  prompt in a pipeline or in $(...) takes no mode. `,mode full`
#                  works only when efr's config sets permissions.allow_full = true:
#                  commands then run with your rights, with no sandbox and no
#                  questions, and efr says so once:
#                  `full mode for this terminal: no sandbox, no questions`. After
#                  that the corner shows `full` in the error colour. EFR_MODE=full from
#                  the environment is ignored when the plugin loads: only `,mode full`
#                  makes a terminal full
#   ,model [id]    the same for the model (`efr models` lists them): `,model: b/gpt-5.5
#                  medium for this terminal from the next prompt`. While a model is
#                  picked, the plugin exports EFR_TERMINAL_MODEL, and `efr models`
#                  marks that model with `+`
#   ,effort [e]    the same for the reasoning effort
#   ,<word> ...    a `,` word that names no plugin command and nothing that zsh
#                  could run is a prompt that starts with the word: `,run make`
#                  sends `run make`; a `,word` command of the user's own still runs,
#                  as does a line that defines one (`,mine() { ... }`),
#                  `,!word` steers with `word`, and a typo of a plugin command such
#                  as `,moed`, `,compcat`, `,contxet`, `,resmue`, `,aawy`, `,lsta`,
#                  `,shlel` or `,ocpy` stays on the line with a hint instead of running
#   , <word>       a `,` prompt that is one command word alone runs that command:
#                  `, resume` runs `,resume`, and so do `new`, `compact`, `context`,
#                  `last`, `away`, `shell` and `copy`; `mode`, `model` and `effort`
#                  may have one value that efr accepts (`, mode auto`). A prompt with
#                  any other word, such as `, resume the build`, stays a prompt
#   Ctrl+O         on an empty line, run `,last`; with text on the line, Ctrl+O does
#                  what it did before the plugin loaded
#   Ctrl+Space     toggle sticky agent mode: every line goes to the agent, except
#                  lines that start with `!` (run as shell commands) or `,` (the
#                  commands above), and a line of just a command word, as after
#                  `, ` above (`resume`, or `mode` with one value that efr accepts),
#                  which runs as its `,` command. The marker, the robot 🤖, stands
#                  before the typed text while it is on. With the prompt corner it
#                  carries nothing else; without the corner it carries the scope of
#                  the next prompt, such as `app 🤖 ` in a registered project and
#                  `⌂ 🤖 ` at home, and `full` in full mode: `full app 🤖 `. It shows
#                  with PREDISPLAY, so the prompt itself never changes. Where a
#                  terminal cannot draw the robot, the marker is `◆` (bold, in the
#                  accent colour): on the Linux console and a dumb terminal. A locale
#                  that is not UTF-8 shows `*` and `~`. EFR_STICKY_MARKER, set before
#                  the plugin is sourced, names another marker, one word, such as `◆`
#   🤖 <prompt>    what a prompt line becomes on Enter in sticky mode: the marker is
#                  an alias of `,`, so the screen and history keep the line that ran,
#                  and the line still goes to the agent when history recalls it. A
#                  line that starts with another marker (`◆`, or the robot when the
#                  marker is `◆`) does the same
#
# The prompt corner: the scope and the permission mode of the next prompt at the right
# edge of your zsh prompt, such as `app · auto`, `⌂ · cautious` or `app · full` (the
# scope in the text colour, the mode muted, `full` in the error colour). A project with
# an icon (`efr project icon 🍳`) shows the icon in place of its name, such as
# `🍳 · auto`, and its name again in a locale that is not UTF-8. One line in .zshrc,
# after the theme's own setup (starship, a framework, PROMPT and RPROMPT), sets it up:
#
#   efr_corner
#
# It keeps the theme's own right side, two blanks, then the corner, which ends at the
# right edge, so it stands in the same column on each prompt line up the scrollback.
# It turns prompt_subst on (a `$` in a plain theme string then expands), and it adds
# the corner again at each prompt when a theme sets RPROMPT again. A long typed line
# hides it, as zsh hides any right prompt, and `setopt transient_rprompt` removes it
# from the scrollback. For line 1 of a two-line prompt, `efr_corner export` instead
# exports EFR_CORNER_SCOPE and EFR_CORNER_MODE, or EFR_CORNER_FULL in full mode, at each
# prompt, for the theme to show (starship: `${env_var.EFR_CORNER_SCOPE}`), and leaves
# RPROMPT alone. The corner costs no fork: efrd writes the default mode and the colours
# of its palette to prompt.tsv in its runtime root, and the plugin reads that file
# again only when it changed. Before efrd ever ran, the corner shows the mode alone.
#
# While another terminal runs a turn in the same project, or outside projects in the
# same folder, the corner says so in front: `another terminal runs a turn here · app ·
# auto`, or `busy · app · auto` below 80 columns. efrd writes the running turns to
# turns.tsv in its runtime root and wakes the waiting prompt when a turn starts or
# ends, so the note comes and goes while you type, and the typed text stays. A terminal
# shows the note only after its first prompt, because efrd makes its wake at that
# prompt. Without the corner (or with `efr_corner export`), one row above the prompt
# says so when the other turn starts: `  ⠼ another terminal runs a turn here ·
# /dev/pts/4`; it stays in the scrollback.
#
# The scope of the next prompt shows before you send it: in the corner, in sticky mode
# without the corner, through efr_prompt_info, a function that prints `app` or `⌂`
# (`full app` in full mode) for your own prompt (`setopt prompt_subst;
# RPROMPT='$(efr_prompt_info)'`), and the variable $efr_scope, which precmd sets, for a
# prompt with no subshell (`RPROMPT='${efr_scope}'`). Home is every place that is in
# no registered project: it has one conversation, and writes there ask you. All of
# them double each `%` of a project's name, and each `!` while prompt_bang is on, so a
# prompt shows `50%` as `50%` and `a!` as `a!`, and not as a prompt escape or a history
# number. Only efr_corner changes RPROMPT, and nothing changes PROMPT. The plugin knows
# the scope with no fork and no git: efrd writes the registered projects to
# projects.tsv in its runtime root, one `<root><tab><name>` line each (with
# `<tab><icon>` after it for a project with an icon), and the plugin reads the file
# again only when it changed, then matches $PWD and ${PWD:A} by whole components, the
# deepest root first. Before efrd ever ran there is no file and no scope. Only the
# corner shows a project's icon; the sticky marker, efr_prompt_info and $efr_scope
# show its name. A line before the reply says when the conversation changed.
#
# A prompt is never parsed as shell syntax, and the line stays as typed on the screen
# and in history, except that a sticky prompt gets the marker in front and an unknown
# `,word` line gets a blank after its `,` (`,!word` one after its `,!`). The accept-line widget saves the prompt text, and `,`,
# `,new`, `,!` and `,compact` are aliases whose expansion ends in a comment marker, so
# zsh reads the rest of the line as a comment; the commands then take the saved text. The two
# options this needs (interactive_comments on, bang_hist off) hold for that one line
# only. A comment ends at the first newline, so a prompt that spans several lines runs
# as its first line alone, and the screen shows the other lines after it (POSTDISPLAY),
# as they were typed or pasted. History keeps the whole text, and Enter on it sends the
# same prompts again.
#
# An `@path` word of a prompt attaches that file (`, why is @docs/shot.png cut off`):
# efr reads the words, so the plugin only helps to type them. Tab after `@` on a `,`,
# `,new` or `,!` line completes a file name, and each `@path` word of a prompt line that
# names a regular file shows in the accent colour while you type (_efr_attach_colour).
#
# In Ghostty 1.4.0 or later, a paste into a prompt line attaches an image of the
# clipboard: the line gets `@<file>`, and text goes into the line as before
# (attachments.paste in efr's config, see _efr_paste_line). The terminal sends a paste
# event (OSC 5522) only while the line is a prompt line, and `efr clip` reads the
# clipboard. At each other line, zsh's own paste works as before.
#
# The plugin only observes and relays. The daemon derives git root, scope and
# permissions, so nothing here runs git. The one fork while you type is the warm-up of
# a prompt line (`efr warm` in the background, at most once for each line, see
# _efr_warm_line); a paste event runs `efr clip` (see _efr_clip_event).
#
# What the user typed reaches efr in its environment, never in its arguments: the
# context as EFR_CONTEXT, the last command line as EFR_LAST_COMMAND, the terminal's
# recent command lines as EFR_RECENT_COMMANDS, the prompt as EFR_PROMPT (the focus
# of `,compact` too), the prompts that a paste queues behind it as EFR_QUEUED_PROMPTS
# (one per line), the words of `,resume` as EFR_RESUME_WORDS and the paste event, with
# its one-time password, as EFR_CLIP_EVENT. Any local user can read a command line in
# /proc/<pid>/cmdline, while /proc/<pid>/environ is readable only by this user. The
# terminal's turn settings go
# the same way, as EFR_MODE, EFR_MODEL and EFR_EFFORT.
#
# While efr follows a turn at a terminal, the keys go to an input row below the turn
# (render.turn_input in efr's config): Enter steers the turn, Tab queues a prompt
# behind it, Esc interrupts it and Alt+Up takes back the newest prompt queued there.
# Text that is still in the row when efr ends comes back to the command line as
# `, <text>`: the plugin names a file in its runtime directory in EFR_DRAFT_FILE, efr
# writes the text there (mode 0600), and precmd reads the file, removes it and puts the
# text in the line editor with print -z. A prompt of several lines stays one prompt.
# The same way, the plugin names the `.mode` file beside it in EFR_MODE_FILE. efr
# writes the mode of the conversation there, and the terminal takes it after the run
# (see _efr_take_mode).
#
# When it loads at a terminal, the plugin asks the terminal once for its background
# colour (OSC 11) and exports EFR_TERMINAL_BG, dark or light, for render.theme = "auto"
# in efr's config. efr itself never asks the terminal anything.
#
# Written from scratch for this project (MIT); it is not derived from any terminal's
# shell integration.

[[ -o interactive ]] || return 0
# The daemon's own hidden shells read the user's .zshrc too; the plugin has no job
# there, and its hooks must stay out of the way of the hidden shell's integration.
[[ -n $EFR_HIDDEN_SHELL ]] && return 0

zmodload zsh/parameter zsh/zleparameter 2>/dev/null
zmodload -F zsh/files b:zf_mv b:zf_rm 2>/dev/null
zmodload -F zsh/datetime p:EPOCHSECONDS p:EPOCHREALTIME 2>/dev/null
zmodload -F zsh/stat b:zstat 2>/dev/null
zmodload -F zsh/system p:sysparams b:sysopen b:sysread 2>/dev/null
autoload -Uz add-zsh-hook is-at-least

typeset -g _efr_sticky=0
# This terminal's turn settings, which every `,` and `,new` prompt hands to efr: the
# permission mode, the model and the reasoning effort. Empty means that the daemon's
# config decides; for the mode, the mode of the conversation decides first, at most
# `auto`, and `default` (`,mode default`) means the config's mode. They start from
# EFR_MODE, EFR_MODEL and EFR_EFFORT; re-sourcing keeps what the terminal chose since.
# Full mode is never inherited: a terminal becomes full only through the `,mode full`
# path, which checks the gate and says what full mode does. `,resume` of a full
# conversation also runs that path (see _efr_take_mode).
if (( ! ${+_efr_turn_mode} )); then
  if [[ ${EFR_MODE-} == full ]]; then
    typeset -g _efr_turn_mode=
    print -u2 -- "efr: EFR_MODE=full is ignored here; use ,mode full"
  else
    typeset -g _efr_turn_mode=${EFR_MODE-}
  fi
fi
(( ${+_efr_turn_model} )) || typeset -g _efr_turn_model=${EFR_MODEL-}
(( ${+_efr_turn_effort} )) || typeset -g _efr_turn_effort=${EFR_EFFORT-}
# The model ids for completion and when they were read, so a burst of Tab presses runs
# `efr models` once a minute at most.
typeset -ga _efr_model_names
typeset -gi _efr_model_names_at
# 1 once the completions are registered with compinit's compdef.
typeset -gi _efr_completion_ready
# Not 0 while the line being accepted is a prompt that sticky mode sends to the agent:
# 2 when it starts with the marker, 1 when it starts with `, `.
typeset -gi _efr_prompt_line
# Where the per-user runtime directories live; tests point it at a temporary tree.
typeset -g _efr_run_user=${_efr_run_user:-/run/user}
# The last shell command line and its exit status, for the next `,` line, and the line
# that is running now. Declared without values so that re-sourcing keeps them.
typeset -g _efr_last_command _efr_last_command_status _efr_running
# Where the line that is running now started, and when (EPOCHREALTIME).
typeset -g _efr_running_cwd _efr_running_start
# The terminal's recent command lines for the next `,` line, oldest first, at most
# _efr_recent_max of them: each one a JSON object with its command, status, directory,
# end (EPOCHSECONDS) and duration in milliseconds, built once when it ends. A `,` line,
# an efr command and a line that starts with a blank (HIST_IGNORE_SPACE's rule) never
# go in. Declared without values so that re-sourcing keeps them.
typeset -ga _efr_recent
typeset -gi _efr_recent_max=10
# The most characters of a command line that the last command and each recent one keep.
# efrd shows only the first 400, and Linux refuses to start a program with one variable
# of more than 128 KiB.
typeset -gi _efr_command_max=2000
# The most bytes of the recent commands together, as the JSON that efr gets. The oldest
# go first.
typeset -gi _efr_recent_max_bytes=65536
# 1 after a bare `,new`: the next `,` line starts a new conversation. A conversation
# exists only once it has a prompt, so a bare `,new` can only remember the wish.
typeset -gi _efr_new_pending
# The prompt text the accept-line widget saved for the command of the line that runs
# now, and 1 while it is waiting there.
typeset -g _efr_stash
typeset -gi _efr_stash_set
# The prompts that a paste of `,` lines queues behind the first one, oldest first, for
# the command of the line that runs now (see _efr_split_line).
typeset -ga _efr_queue
# The whole text of a line of several lines whose first line alone runs, for history
# to keep instead of that first line (see _efr_add_history), or empty.
typeset -g _efr_history_line
# 1 after a line ran efr for a prompt, until the next precmd shows the cursor again.
typeset -gi _efr_called
# The user's own interactive_comments and bang_hist ("on" or "off") while a plugin
# line runs with its own settings, or empty.
typeset -ga _efr_saved_options
# The marks of the plugin and their plain-text forms for a locale that is not UTF-8:
# home (`⌂`, every place that is in no registered project), the marker of sticky mode
# and the separator of the corner (`·`). `⌂` and `·` have the "neutral" East Asian
# width, so a CJK locale keeps them one column wide: glibc's wcwidth, which
# zle uses, gives them one column in every UTF-8 locale, and Ghostty draws them one
# column wide whatever the locale (efr-screen-ghostty's widths test). The marker is
# also the sticky word (see _efr_sticky_word); `*` cannot be one, so a prompt line of
# sticky mode starts with `, ` in a locale that is not UTF-8.
#
# The marker of sticky mode is the robot, two columns wide, where a terminal can draw
# an emoji. No terminal says whether it can, so the plugin goes by what it knows: the
# Linux console and a dumb terminal cannot, and they get `◆` (U+25C6, one column, in
# the fonts of the console too). The plain-text form is `*`.
# NOTE: never `›` or `>`: a prompt theme often ends with such a character, and a
# second one after it reads as a part of the prompt.
# EFR_STICKY_MARKER names another marker, one word. The markers that are not chosen
# stay sticky words, so a line of history that starts with one of them still goes to
# the agent; `›` is among them, because a build before the release used it.
#
# A project's icon (see _efr_update_scope) shows only in a UTF-8 locale; in any other
# locale the corner shows the project's name, as `⌂` becomes `~`. _efr_utf8 is 1 in a
# UTF-8 locale. The row that says that another terminal runs a turn here starts with
# a frame of efr's spinner, `⠼`, and `*` in any other locale (see _efr_update_busy).
if [[ -o multibyte && ${LC_ALL:-${LC_CTYPE:-$LANG}} == *.[Uu][Tt][Ff](-|)8* ]]; then
  typeset -gi _efr_utf8=1
  typeset -g _efr_home_mark='⌂' _efr_separator='·' _efr_more='…' _efr_busy_mark='⠼'
  typeset -ga _efr_other_sticky_words=('🤖' '◆' '›')
  if [[ $TERM == (linux|dumb) ]]; then
    typeset -g _efr_marker='◆'
  else
    typeset -g _efr_marker='🤖'
  fi
else
  typeset -gi _efr_utf8=0
  typeset -g _efr_home_mark='~' _efr_marker='*' _efr_separator='-' _efr_more='...'
  typeset -g _efr_busy_mark='*'
  typeset -ga _efr_other_sticky_words=()
fi
# NOTE: only a single word can stand where the marker stands and be an alias of `,`.
if [[ -n ${EFR_STICKY_MARKER-} && $EFR_STICKY_MARKER != *[[:space:]]* ]]; then
  typeset -g _efr_marker=$EFR_STICKY_MARKER
fi
_efr_other_sticky_words=(${_efr_other_sticky_words:#$_efr_marker})
# The longest scope that the corner shows, in columns; a longer name is cut and ends
# with `…`.
# NOTE: 24 and not the 16 of the design notes: a name such as `eggfriedrice.code` (17
# columns) lost its end to save one column.
typeset -gi _efr_scope_cells=24
# 1 once efr_corner ran: the prompt has the corner, so the marker of sticky mode
# carries nothing else. 1 in _efr_corner_export when the corner goes to the exported
# variables instead of RPROMPT.
typeset -gi _efr_has_corner _efr_corner_export
# The corner's text with the prompt escapes of its colours, which precmd sets, and the
# RPROMPT that efr_corner made of the theme's own right side ($_efr_theme_rprompt) and
# the corner.
typeset -g _efr_corner_text _efr_corner_rprompt _efr_theme_rprompt _efr_theme_right
# The prompt file's stamp that _efr_read_prompt_file read last, the default mode that
# efrd wrote there, the colour of each role that it wrote, by role,
# notify.terminal (auto, on or off), the gate of the desktop notice, and
# attachments.paste (auto, on or off), the gate of the paste of an image.
typeset -g _efr_prompt_seen _efr_default_mode _efr_notify=auto _efr_paste=auto
typeset -gA _efr_colors
# The descriptor of this terminal's wake FIFO while this shell reads it (see
# _efr_open_wake), else empty. Re-sourcing keeps it, so the shell never opens a second.
typeset -g _efr_wake_fd=${_efr_wake_fd-}
# The scope of the next prompt for your own prompt (see efr_prompt_info): the name of
# the registered project that holds $PWD, the home mark (`⌂`) anywhere else, or
# empty while efrd never wrote its projects file. precmd sets it. Each `%` of the name
# is doubled, because a prompt reads `%` as the start of an escape, and so is each `!`
# while prompt_bang is on, because that option reads `!` as the history number.
typeset -g efr_scope=
# 1 when the user's prompt_bang was on at the last precmd or efr_prompt_info. They read
# it before `emulate -L zsh`, which turns the option off inside a function.
typeset -gi _efr_prompt_bang=0
# The same scope as efr_scope with its `%` as typed, for the marker in PREDISPLAY,
# which zle shows as plain text.
typeset -g _efr_scope_text=
# The scope as the corner shows it, with its `%` as typed: the project's icon in place
# of its name when it has one and the locale is UTF-8, else the same as
# _efr_scope_text. Only the corner and the variables of `efr_corner export` show the
# icon; the marker, efr_scope, the status rows and every line of efr keep the name.
typeset -g _efr_corner_scope=
# The root of the registered project that holds $PWD, as the projects file has it, or
# empty outside the projects (see _efr_update_scope).
typeset -g _efr_scope_root=
# The file of the running turns: its stamp that _efr_read_turns_file read last, and its
# lines. The terminal of a turn that another terminal runs at the place of the next
# prompt while the note says so, else empty (see _efr_update_busy); re-sourcing keeps
# it, so the note does not come twice.
typeset -g _efr_turns_seen _efr_busy=${_efr_busy-}
typeset -ga _efr_turn_lines
# The words of the corner and of the row while a turn of another terminal runs here,
# the same words as the status row of efr (ANOTHER_TURN in efr-cli).
typeset -g _efr_another_turn='another terminal runs a turn here'
# The projects file's stamp that _efr_read_projects read last, and its projects: their
# roots, names and icons (empty for none) in the order of the file, the deepest root
# first.
typeset -g _efr_projects_seen
typeset -ga _efr_project_roots _efr_project_names _efr_project_icons
# The config file and its stamp that _efr_config_mode read last, and the default mode
# that it gives.
typeset -g _efr_config_seen _efr_config_default_mode
# What the sticky words (see _efr_sticky_word) expand to. The backslash keeps zsh from
# expanding the `,` alias inside it again, which would leave a second `#` among the
# words of a quoted prompt.
typeset -g _efr_sticky_alias='\, #'
# The indicator that versions before PREDISPLAY put in front of PROMPT, removed once
# when such a shell sources this version.
typeset -g _efr_old_prompt_indicator='%F{magenta}efr>%f '

# --- helpers ----------------------------------------------------------------------

# whence is a builtin, so this costs no fork and sees a freshly installed binary.
_efr_available() {
  whence -p efr >/dev/null
}

_efr_missing() {
  print -u2 -- "efr: the efr binary is not on PATH; install it with 'just install'"
}

# Sets REPLY to $1 as a JSON string literal. Uses REPLY instead of command
# substitution so building the context forks nothing.
_efr_json_string() {
  emulate -L zsh
  local s=$1 code hex
  s=${s//\\/\\\\}
  s=${s//\"/\\\"}
  s=${s//$'\n'/\\n}
  s=${s//$'\t'/\\t}
  s=${s//$'\r'/\\r}
  # JSON forbids raw control characters; escape whatever is left.
  for code in {1..31}; do
    if [[ $s == *${(#)code}* ]]; then
      printf -v hex '\\u%04x' $code
      s=${s//${(#)code}/$hex}
    fi
  done
  REPLY="\"$s\""
}

# Sets REPLY to $1 as a JSON string, or null when empty.
_efr_json_string_or_null() {
  if [[ -n $1 ]]; then _efr_json_string "$1"; else REPLY=null; fi
}

# Sets REPLY to $1 as a JSON integer, or null when it is not one.
_efr_json_int_or_null() {
  if [[ $1 == <-> ]]; then REPLY=$1; else REPLY=null; fi
}

# Sets REPLY to the ShellContext JSON object the daemon expects:
# {pwd, oldpwd, tty, shell_pid, last_status, shlvl, ssh_connection, hostname}.
# $1 is the exit status of the user's previous command, captured by the caller.
_efr_context_json() {
  emulate -L zsh
  local -a fields
  _efr_json_string "$PWD";                    fields+=("\"pwd\":$REPLY")
  _efr_json_string_or_null "$OLDPWD";         fields+=("\"oldpwd\":$REPLY")
  _efr_json_string_or_null "$TTY";            fields+=("\"tty\":$REPLY")
  fields+=("\"shell_pid\":$$")
  _efr_json_int_or_null "$1";                 fields+=("\"last_status\":$REPLY")
  _efr_json_int_or_null "$SHLVL";             fields+=("\"shlvl\":$REPLY")
  _efr_json_string_or_null "$SSH_CONNECTION"; fields+=("\"ssh_connection\":$REPLY")
  _efr_json_string "$HOST";                   fields+=("\"hostname\":$REPLY")
  REPLY="{${(j:,:)fields}}"
}

# True when $1 can be a sticky word: one plain word that names nothing else. It is an
# alias of `,`, so it must hold nothing that zsh reads as syntax in a command word, and
# no command, function, builtin, reserved word or other alias may have its name.
_efr_free_word() {
  emulate -L zsh -o extended_glob
  [[ -n $1 && $1 != -* ]] || return 1
  # What zsh reads as syntax in a command word, and the `,` of the plugin's commands.
  [[ $1 != *[[:space:]\\\'\"\`\$\;\&\|\<\>\(\)\[\]\{\}\*\?\~\^\#\=\!,%]* ]] || return 1
  [[ ${aliases[$1]-$_efr_sticky_alias} == "$_efr_sticky_alias" ]] || return 1
  (( ! $+commands[$1] && ! $+functions[$1] && ! $+builtins[$1] && ! ${reswords[(Ie)$1]} ))
}

# Sets REPLY to the sticky word: the marker (the robot, or `◆`). A prompt line sent in
# sticky mode starts with it, where the marker stood, and it is an alias of `,`.
# Returns 1 when the marker can be no such word (`*` is a glob, see _efr_free_word); a
# prompt line then starts with `, ` instead.
_efr_sticky_word() {
  REPLY=$_efr_marker
  _efr_free_word "$REPLY" || { REPLY=; return 1 }
}

# Sets reply to every sticky word: the marker and the other markers, which lines of
# history may still start with. All are aliases of `,`.
_efr_sticky_words() {
  local word
  reply=()
  for word in $_efr_marker $_efr_other_sticky_words; do
    _efr_free_word "$word" && reply+=("$word")
  done
  return 0
}

# Makes each sticky word an alias of `,`. Runs when the plugin is sourced and on every
# prompt line in sticky mode, so a word that became free works at once.
_efr_alias_sticky_word() {
  local word
  local -a reply
  _efr_sticky_words
  for word in $reply; do
    [[ ${aliases[$word]-} == "$_efr_sticky_alias" ]] || alias -- "$word=$_efr_sticky_alias"
  done
}

# Sets REPLY to the sticky words as alternatives of a pattern, each after a `|`, such
# as `|›|🤖`, or to nothing without one.
_efr_sticky_pattern() {
  local word
  local -a reply
  _efr_sticky_words
  REPLY=
  for word in $reply; do
    REPLY+="|${(b)word}"
  done
}

# Sets REPLY to a pattern for the first word of a plugin line: `,new`, `,compact`,
# `,!`, `,` or a sticky word.
_efr_command_pattern() {
  _efr_sticky_pattern
  REPLY=",new|,compact|,!|,$REPLY"
}

# True when $1 runs one of this plugin's commands (`,`, `,new`, `,!`, `,compact`, a
# sticky word), which is not a shell command worth reporting as the last command.
_efr_is_plugin_line() {
  emulate -L zsh -o extended_glob
  local REPLY
  [[ $1 == [[:space:]]#,* ]] && return 0
  _efr_sticky_pattern
  [[ -n $REPLY ]] || return 1
  [[ $1 == [[:space:]]#(${~REPLY#|})([[:space:]]*|) ]]
}

# Sets REPLY to the line that runs for the line $1. A line that calls one of this
# plugin's commands comes back with its prompt quoted as one word, so zsh never reads
# the prompt as shell syntax: `?` and `*` as globs, `>` as a redirection, `;` or `|`
# as another command, an apostrophe as an unclosed quote, `!` as history. Any other
# line comes back as it is.
_efr_rewrite_line() {
  emulate -L zsh -o extended_glob
  _efr_command_pattern
  local commands=$REPLY
  REPLY=$1
  [[ $1 == (#b)([[:space:]]#)(${~commands})([[:space:]]##(*)|) ]] || return 0
  # The leading blanks stay: with hist_ignore_space they keep the line out of history.
  local lead=$match[1] cmd=$match[2] rest=${match[4]%%[[:space:]]##}
  if [[ -z $rest ]]; then
    REPLY=$lead$cmd
    return 0
  fi
  # (q) leaves `!` alone, and history expansion still sees it in the accepted line.
  local quoted=${(q)rest}
  REPLY="$lead$cmd ${quoted//\!/\\!}"
}

# Runs efr with the arguments after the first three, and hands it the context JSON $1,
# the last command line $2, the prompt $3, the prompts to queue behind it (see
# _efr_queue) one per line, the terminal's recent command lines (see
# _efr_recent) as a JSON array, the terminal's turn settings, the file for the text
# of the input row (see _efr_draft_file), the file for the mode of the conversation
# (see _efr_take_mode), whether the prompt has the corner
# (EFR_CORNER, so the status row does not show the scope and the mode again) and the
# mode that the corner shows now (EFR_SHOWN_MODE, see _efr_mode_now: the pick-up row
# names the mode of the conversation only when it is another one) in its
# environment. _efr_mode_now runs no program: it reads prompt.tsv again only when the
# file changed. The last command and the
# recent ones travel on their own, never inside the context: they can hold a secret,
# and the daemon keeps the context in its event log. Prefix assignments set the variables for
# this one command, so they never stay in the shell, and an empty one hides a value
# that the shell may have exported.
_efr_call() {
  # NOTE: not named prompt, which is zsh's special parameter for PS1.
  local context=$1 last_command=$2 text=$3
  shift 3
  local REPLY draft= mode_file= recent= shown queued=${(pj:\n:)_efr_queue}
  _efr_queue=()
  _efr_draft_file && draft=$REPLY && mode_file=$REPLY.mode
  _efr_recent_json && recent=$REPLY
  _efr_mode_now
  shown=$REPLY
  _efr_called=1
  EFR_CONTEXT=$context EFR_LAST_COMMAND=$last_command EFR_RECENT_COMMANDS=$recent \
    EFR_PROMPT=$text EFR_QUEUED_PROMPTS=$queued \
    EFR_MODE=$_efr_turn_mode EFR_MODEL=$_efr_turn_model EFR_EFFORT=$_efr_turn_effort \
    EFR_DRAFT_FILE=$draft EFR_MODE_FILE=$mode_file EFR_CORNER=$_efr_has_corner \
    EFR_SHOWN_MODE=$shown efr "$@"
  local code=$?
  [[ -n $mode_file ]] && _efr_take_mode $mode_file
  return $code
}

# Gives this terminal the mode of its conversation, which efr wrote to the file $1,
# then removes the file. zsh reads it with $(<file), without a fork, and takes only the
# 4 mode words. After a prompt that named no mode and ran in the conversation's mode,
# the terminal takes that mode, never `full`, and prints the muted line of `,mode` on
# stderr, so that the line never goes into the output of the prompt. With $2 `resume`
# the word goes through `,mode <word>`, so `full` too: that path checks the gate of
# full mode and prints its lines, and a refusal keeps the mode. A run in a subshell,
# such as in a pipeline or in $(...), only removes the file: a mode that it took would
# stay in the subshell.
_efr_take_mode() {
  emulate -L zsh
  local file=$1 word
  [[ -f $file ]] || return 0
  word=$(<$file)
  zf_rm -f -- $file 2>/dev/null
  [[ -n ${sysparams[pid]-} && ${sysparams[pid]} != $$ ]] && return 0
  [[ $word == (manual|cautious|auto|full) && $word != $_efr_turn_mode ]] || return 0
  if [[ $2 == resume ]]; then
    _efr_turn_setting mode $word
  elif [[ $word != full ]]; then
    typeset -g _efr_turn_mode=$word
    # Two columns in, as a row of the turn that took the mode (LN8-Pickup).
    _efr_print_painted muted "  ,mode: $word for this terminal from the next prompt" >&2
  fi
  return 0
}

# Sets REPLY to the recent commands (see _efr_recent) as one JSON array, or to an empty
# string when there is none. While the text has more than _efr_recent_max_bytes bytes,
# the oldest entries go.
_efr_recent_json() {
  # NOTE: without multibyte, ${#REPLY} counts bytes, which is what Linux limits.
  emulate -L zsh +o multibyte
  local -a entries=("${(@)_efr_recent}")
  REPLY=
  (( $#entries )) || return 0
  REPLY="[${(j:,:)entries}]"
  while (( ${#REPLY} > _efr_recent_max_bytes && $#entries > 1 )); do
    shift entries
    REPLY="[${(j:,:)entries}]"
  done
  (( ${#REPLY} <= _efr_recent_max_bytes )) || REPLY=
  return 0
}

# The pid namespace of this shell, by the inode of its link in /proc; empty when it
# cannot be read. A shell in a container (distrobox, toolbox) shares the runtime dir
# with the host but has pids of its own.
typeset -g _efr_pid_ns=
() {
  local -a ino
  zstat -A ino +inode /proc/self/ns/pid 2>/dev/null && _efr_pid_ns=$ino[1]
}

# The name of this shell's draft files: the pid, the time the plugin loaded and the
# pid namespace, so a later shell that gets the same pid never takes a file of this
# one. Sourcing the plugin again in the same shell keeps the name, so a run that
# started before still leaves its file where the prompt looks.
if [[ ${_efr_draft_name-} != "$$".* ]]; then
  typeset -g _efr_draft_name="$$.${${EPOCHREALTIME-}/./}"
  [[ $_efr_draft_name == *. ]] && _efr_draft_name+="$RANDOM$RANDOM"
  _efr_draft_name+=".${_efr_pid_ns:-0}"
  typeset -gi _efr_draft_count=0
fi

# Sets REPLY to the file where efr leaves the text that was still in the input row of a
# turn when it ended: a new file for each efr run, named after this shell, in the drafts
# directory of the runtime root (see _efr_runtime_root), which efr creates with mode
# 0700. Two runs before the next prompt do not overwrite each other: a run in a
# subshell, such as in a pipeline, counts in a copy of the count, so its name also
# holds the pid of that subshell. Returns 1 without a root.
_efr_draft_file() {
  _efr_runtime_root || return 1
  REPLY=$REPLY/drafts/$_efr_draft_name.$(( ++_efr_draft_count ))
  [[ -n ${sysparams[pid]-} && ${sysparams[pid]} != $$ ]] && REPLY+=.${sysparams[pid]}
  return 0
}

# Puts the text that efr handed back on the command line as a prompt: `, ` and the
# texts of this shell's files, oldest first, which may span several lines. Each file
# goes once it is read, so the text comes back once. $(<file) is read by zsh itself,
# without a fork. A mode file (see _efr_take_mode) that an interrupted run left goes
# unread: it holds no text.
_efr_take_draft() {
  emulate -L zsh
  local REPLY
  _efr_runtime_root || return 0
  local file text
  local -a texts
  for file in $REPLY/drafts/$_efr_draft_name.*(N.non); do
    if [[ $file == *.mode ]]; then
      zf_rm -f -- $file 2>/dev/null
      continue
    fi
    text=$(<$file)
    zf_rm -f -- $file 2>/dev/null
    [[ -n ${text//[[:space:]]/} ]] && texts+=($text)
  done
  (( $#texts )) || return 0
  print -rz -- ", ${(pj:\n:)texts}"
}

# Removes the draft files of shells that are gone, such as a terminal that closed while
# efr followed a turn: no prompt of theirs comes again to take them. Only the files of
# shells in this pid namespace: kill cannot see a shell of another one, which may still
# wait for its file.
_efr_clean_drafts() {
  emulate -L zsh
  local REPLY file
  local -a parts
  [[ -n $_efr_pid_ns ]] || return 0
  _efr_runtime_root || return 0
  for file in $REPLY/drafts/*(N.); do
    parts=(${(s:.:)file:t})
    (( $#parts >= 4 )) && [[ $parts[1] == <-> && $parts[1] != $$ ]] || continue
    [[ $parts[3] == $_efr_pid_ns ]] || continue
    kill -0 $parts[1] 2>/dev/null || zf_rm -f -- $file 2>/dev/null
  done
}

# Runs `efr settings` with the terminal's turn settings and the arguments "$@", such as
# `--mode=auto` for a value to check, and sets reply to the lines it printed. Returns
# efr's status; efr itself says on stderr what is wrong and lists the choices.
_efr_settings() {
  emulate -L zsh
  local out code
  out=$(EFR_MODE=$_efr_turn_mode EFR_MODEL=$_efr_turn_model EFR_EFFORT=$_efr_turn_effort \
    efr settings "$@")
  code=$?
  reply=(${(f)out})
  return $code
}

# Sets REPLY to the permission mode of a prompt sent now from this terminal, which the
# corner shows: the terminal's own value (`,mode`, where `default` counts as none),
# else the default that efrd wrote to prompt.tsv (see _efr_read_prompt_file), else,
# before efrd ever ran, the one of efr's config.toml (see _efr_config_mode), else
# `cautious`. efrd decides the mode of each turn: a terminal with no value takes the
# mode of its conversation after its first turn there (see _efr_take_mode).
_efr_mode_now() {
  if [[ -n $_efr_turn_mode && $_efr_turn_mode != default ]]; then
    REPLY=$_efr_turn_mode
  elif _efr_read_prompt_file && [[ -n $_efr_default_mode ]]; then
    REPLY=$_efr_default_mode
  else
    _efr_config_mode
  fi
}

# True when this terminal's prompts run in full mode (see _efr_mode_now).
_efr_full_mode() {
  local REPLY
  _efr_mode_now
  [[ $REPLY == full ]]
}

# Sets REPLY to the default mode of efr's config.toml for a prompt that names no mode:
# `permissions.mode` in its [permissions] table (or as the dotted key), `auto` in place
# of a `full` that `permissions.allow_full = true` does not allow, else `cautious`. The
# file is found by the rule of efr's config root: EFR_CONFIG_DIR, else
# $EFR_HOME/config, else $XDG_CONFIG_HOME/efr, else ~/.config/efr. It is read again
# only when its time or its size changed. Only the corner uses it, before efrd ever
# wrote prompt.tsv.
_efr_config_mode() {
  emulate -L zsh -o extended_glob
  local file
  if [[ -n $EFR_CONFIG_DIR ]]; then
    file=$EFR_CONFIG_DIR/config.toml
  elif [[ -n $EFR_HOME ]]; then
    file=$EFR_HOME/config/config.toml
  elif [[ $XDG_CONFIG_HOME == /* ]]; then
    file=$XDG_CONFIG_HOME/efr/config.toml
  else
    file=$HOME/.config/efr/config.toml
  fi
  local -A stat
  local stamp=$file
  zstat -H stat -- $file 2>/dev/null && stamp+=":$stat[mtime]:$stat[size]"
  if [[ $stamp != "$_efr_config_seen" ]]; then
    _efr_config_seen=$stamp
    local line table= key value mode= allow=
    if [[ -f $file && -r $file ]]; then
      for line in "${(@f)$(<$file)}"; do
        # Neither key takes a `#` or a blank in its value, so both can go.
        line=${${line%%\#*}//[[:space:]]/}
        case $line in
          (\[\[*) table='[]' ;;
          (\[*\]) table=${line[2,-2]} ;;
          (*=*)
            key=${line%%=*}
            value=${${line#*=}//[\"\']/}
            [[ -n $table ]] && key=$table.$key
            case $key in
              (permissions.mode) mode=$value ;;
              (permissions.allow_full) allow=$value ;;
            esac
            ;;
        esac
      done
    fi
    case $mode in
      (manual|cautious|auto) ;;
      (full) [[ $allow == true ]] || mode=auto ;;
      (*) mode=cautious ;;
    esac
    _efr_config_default_mode=$mode
  fi
  REPLY=$_efr_config_default_mode
}

# Sets REPLY to the prompt text of a plugin command called with the arguments "$@".
# After a typed line it is the text the accept-line widget saved, exactly as typed;
# the arguments are then only the comment marker that ended the alias. Called another
# way (from a script, or with aliases off), the words are the prompt, and a leading
# `#` left by the alias with interactive_comments off is dropped.
_efr_prompt_text() {
  emulate -L zsh
  if (( _efr_stash_set )); then
    REPLY=$_efr_stash
    _efr_stash=''
    _efr_stash_set=0
    return 0
  fi
  [[ $1 == '#' ]] && shift
  REPLY=${(j: :)@}
}

# Gives interactive_comments and bang_hist back their values from before a plugin
# line. Runs from preexec, once the line is parsed, and from precmd as a backstop.
_efr_restore_options() {
  (( ${#_efr_saved_options} == 2 )) || return 0
  if [[ $_efr_saved_options[1] == on ]]; then setopt interactive_comments; else unsetopt interactive_comments; fi
  if [[ $_efr_saved_options[2] == on ]]; then setopt bang_hist; else unsetopt bang_hist; fi
  _efr_saved_options=()
}

# --- commands ---------------------------------------------------------------------

function , {
  # Must be first: any other command would overwrite the status being reported.
  local last_status=$?
  emulate -L zsh
  _efr_prompt_text "$@"
  local text=$REPLY
  _efr_available || { _efr_missing; return 127 }
  if [[ -z ${text//[[:space:]]/} ]]; then
    print -u2 -- "usage: , <prompt>   (a line of just , or Ctrl+Space toggles sticky agent mode)"
    return 2
  fi
  # After an earlier `,` line, $? is efr's own status; report the status of the shell
  # command that goes with the last command line instead.
  [[ -n $_efr_last_command ]] && last_status=$_efr_last_command_status
  _efr_context_json $last_status
  local context=$REPLY
  if (( _efr_new_pending )); then
    _efr_new "$context" "$text"
  else
    _efr_call "$context" "$_efr_last_command" "$text" send
  fi
}

function ,new {
  local last_status=$?
  emulate -L zsh
  _efr_prompt_text "$@"
  local text=$REPLY
  _efr_available || { _efr_missing; return 127 }
  if [[ -z ${text//[[:space:]]/} ]]; then
    _efr_new_pending=1
    print -u2 -- "efr: the next , line starts a new conversation for its scope"
    return 0
  fi
  [[ -n $_efr_last_command ]] && last_status=$_efr_last_command_status
  _efr_context_json $last_status
  local context=$REPLY
  _efr_new "$context" "$text"
}

# Runs `efr new` with the context $1 and the prompt words after it. A pending bare
# `,new` is settled unless efr refused the command line (2) or found no daemon (3):
# then no conversation started.
_efr_new() {
  local context=$1
  shift
  _efr_call "$context" "$_efr_last_command" "${(j: :)@}" new
  local code=$?
  (( code == 2 || code == 3 )) || _efr_new_pending=0
  return $code
}

# Steering goes through `efr send --steer`, the CLI side of turn.steer. A steer joins
# the running turn, whose context is already set, so it carries no last command and no
# recent commands.
function ,! {
  local last_status=$?
  emulate -L zsh
  _efr_prompt_text "$@"
  local text=$REPLY
  _efr_available || { _efr_missing; return 127 }
  if [[ -z ${text//[[:space:]]/} ]]; then
    print -u2 -- "usage: ,! <text>   (steers the running turn)"
    return 2
  fi
  _efr_context_json $last_status
  # A running turn keeps its settings, so a steer hands none over. The locals hide the
  # terminal's values from _efr_call, which sees them through zsh's dynamic scope.
  local _efr_turn_mode= _efr_turn_model= _efr_turn_effort=
  local -a _efr_recent=() _efr_queue=()
  _efr_call "$REPLY" '' "$text" send --steer
}

# Makes room in the model's context of this terminal's conversation now, through
# `efr compact`: efrd prunes old tool output and writes a summary of the earlier turns.
# The words are the focus, which says what the summary must keep, and reach efr as
# EFR_PROMPT, as a prompt does. It starts no turn, so it hands over no last command, no
# recent commands and none of the terminal's turn settings: the compaction uses the
# conversation's model.
function ,compact {
  emulate -L zsh
  _efr_prompt_text "$@"
  local text=$REPLY
  _efr_available || { _efr_missing; return 127 }
  _efr_context_json ''
  # The locals hide the terminal's values from _efr_call, as for `,!`.
  local _efr_turn_mode= _efr_turn_model= _efr_turn_effort=
  local -a _efr_recent=() _efr_queue=()
  _efr_call "$REPLY" '' "$text" compact
}

# Shows what fills the model's context of this terminal's conversation, through `efr
# context`. It starts no turn, so it hands nothing over: no prompt, no context and no
# turn settings. The words are arguments of `efr context`, such as a conversation id,
# --model or --json, not a prompt.
function ,context {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  efr context "$@"
}

# Finds a conversation to continue, or makes one this terminal's conversation again,
# through `efr resume`: efr opens its fzf picker (or lists the recent conversations,
# the ones of the current project first), and `,resume N` (or a conversation id, or 4
# characters of one) continues that one here; other words search. It hands over the
# shell context, so efr knows the terminal, its shell and the directory, and nothing
# else: no prompt, no last command and no turn settings. A word that starts with `-`,
# such as --take, is an option of `efr resume`; the other words reach efr joined by
# blanks in EFR_RESUME_WORDS, never in its arguments, as a prompt does. After a resume
# the terminal takes the mode of the conversation, also `full`, through `,mode` (see
# _efr_take_mode).
function ,resume {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  local -a options words
  local word REPLY mode_file=
  for word in "$@"; do
    if [[ $word == -* ]]; then
      options+=($word)
    else
      words+=($word)
    fi
  done
  _efr_draft_file && mode_file=$REPLY.mode
  _efr_context_json ''
  EFR_CONTEXT=$REPLY EFR_RESUME_WORDS=${(j: :)words} EFR_MODE_FILE=$mode_file \
    efr resume "${options[@]}"
  local code=$?
  [[ -n $mode_file ]] && _efr_take_mode $mode_file resume
  return $code
}

# Shows the last turn of this terminal's conversation in full, through `efr history
# --last -v`: the whole command and the last output lines of each call, each diff
# whole, the thought rows and each answer as one row. It starts no turn, so it hands
# nothing over: no prompt, no context and no turn settings. The words are arguments of
# `efr history`, such as a conversation id.
function ,last {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  efr history --last -v "$@"
}

# Copies the last answer of this terminal's conversation to the clipboard as plain
# text, through `efr copy`: efr writes it to the terminal (OSC 52) and says what it
# copied in one muted row, or says how to let the terminal take it. It starts no turn
# and hands nothing over. The words are arguments of `efr copy`, such as a conversation
# id.
function ,copy {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  efr copy "$@"
}

# Tells efr that you are away from this terminal's conversation, through `efr away`:
# the reviewer of auto still decides most actions, but a question for you then waits
# only presence.away_wait_secs, and its call does not run. Your next input in the
# conversation ends it, so there is no command to come back. It takes no words and
# hands nothing over: no prompt, no context and no turn settings.
function ,away {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  if (( $# )); then
    print -u2 -- "usage: ,away"
    return 2
  fi
  efr away
}

# Answers or stops the command that a shell call left running in the hidden shell of
# this terminal's conversation, through `efr shell`. It is the one place to type a
# password for such a command: a line typed at the prompt goes to the shell, or in
# sticky mode to the agent. It hands nothing over: no prompt, no context and no turn
# settings. The words are arguments of `efr shell`, such as a conversation id.
function ,shell {
  emulate -L zsh
  _efr_available || { _efr_missing; return 127 }
  efr shell "$@"
}

# --- turn settings ----------------------------------------------------------------

function ,mode {
  _efr_turn_setting mode "$@"
}

function ,model {
  _efr_turn_setting model "$@"
}

function ,effort {
  _efr_turn_setting effort "$@"
}

# The commands `,mode`, `,model` and `,effort`: $1 names the setting, and the word
# after it is the value. Without a value, prints the setting that a prompt from this
# terminal gets now, with its source and the choices. `default` clears the terminal's
# value, so the config decides again. For the mode, the terminal keeps `default` and
# sends it with each prompt: it also ends the mode of the conversation, which a
# terminal with no value takes. Any other value is kept only when `efr settings`
# accepts it together with the terminal's other values; otherwise efr says why and
# lists the choices, and nothing changes. A value that is kept, or `default`, prints
# one muted line that says what the next prompt gets (see _efr_said_setting).
_efr_turn_setting() {
  emulate -L zsh
  local name=$1 var=_efr_turn_$1
  shift
  _efr_available || { _efr_missing; return 127 }
  if (( $# > 1 )); then
    print -u2 -- "usage: ,$name [<$name>|default]"
    return 2
  fi
  local value=$1
  local -a reply
  if [[ $value == default ]]; then
    if [[ $name == mode ]]; then
      typeset -g -- "$var=default"
    else
      typeset -g -- "$var="
    fi
    [[ $name == model ]] && _efr_export_terminal_model
    _efr_settings || return
    _efr_said_setting $name default
  elif [[ -n $value ]]; then
    # One word with `=`, so a value that starts with `-` stays a value for efr.
    _efr_settings "--$name=$value" || return
    typeset -g -- "$var=$value"
    [[ $name == model ]] && _efr_export_terminal_model
    _efr_said_setting $name set
  else
    _efr_settings || return
    _efr_print_setting $name
  fi
}

# Exports EFR_TERMINAL_MODEL while this terminal has a `,model` pick, so `efr models`
# marks the row of that model with `+`, and unsets it when the pick is cleared. The
# plugin also runs it when it loads, so a shell that started from this one, with its
# own pick or none, shows no stale mark.
_efr_export_terminal_model() {
  if [[ -n $_efr_turn_model ]]; then
    export EFR_TERMINAL_MODEL=$_efr_turn_model
  else
    unset EFR_TERMINAL_MODEL
  fi
}
_efr_export_terminal_model

# Prints the line of the setting $1 from reply, the output of `efr settings`. A value
# that this terminal set reached efr as a flag or a variable; the line says so in the
# terminal's words instead.
_efr_print_setting() {
  emulate -L zsh
  local name=$1 line
  for line in $reply; do
    [[ $line == "$name = "* ]] || continue
    if [[ -n ${(P)${:-_efr_turn_$name}} ]]; then
      line=${line/"  # --$name"/"  # this terminal (,$name)"}
      line=${line/"  # EFR_${(U)name}"/"  # this terminal (,$name)"}
    fi
    print -r -- "$line"
  done
}

# Sets REPLY to the value of the setting $1 in reply, the output of `efr settings`; empty
# when it is not set there.
_efr_setting_value() {
  local line
  REPLY=
  for line in $reply; do
    [[ $line == "$1 = "* ]] || continue
    REPLY=${${line#"$1 = "}%%  \#*}
    [[ $REPLY == \(*\) ]] && REPLY=
    return 0
  done
}

# Prints what the next prompt from this terminal gets after `,$1 <value>` ($2 `set`) or
# `,$1 default` ($2 `default`), muted: `,model: b/gpt-5.5 medium for this terminal from
# the next prompt`. The model names its effort too. `,mode full` prints nothing here:
# `efr settings` already said what full mode does.
_efr_said_setting() {
  emulate -L zsh
  local name=$1 how=$2 what REPLY
  _efr_setting_value $name
  what=$REPLY
  [[ $name == mode && $what == full && $how == set ]] && return 0
  if [[ $name == model ]]; then
    _efr_setting_value effort
    [[ -n $REPLY ]] && what+=" $REPLY"
  fi
  [[ -n $what ]] || what="the daemon's default"
  if [[ $how == set ]]; then
    _efr_print_painted muted ",$name: $what for this terminal from the next prompt"
  else
    _efr_print_painted muted ",$name: $what from the next prompt; the config decides"
  fi
}

# --- sticky agent mode ------------------------------------------------------------

# Shows the marker before the typed text while sticky mode is on: the robot, or `◆`
# (bold, in the accent colour), and, without the prompt corner, what the corner would
# show before it: `full` (in the error colour) in full mode and the muted scope of the
# next prompt (see _efr_update_scope), such as `full app 🤖 `. With the corner, the
# marker alone.
# Without a projects file the scope is left out. With $1 `tag` only the part before
# the marker stays, for a prompt line whose first word $2 takes the marker's place and
# keeps its look; with `hide` nothing shows. PREDISPLAY is not part of the buffer and leaves PROMPT alone,
# so it works with any prompt theme, including one whose prompt starts with a newline,
# and history never sees it. Only a command line gets it, never a continuation line or
# a value that vared edits. Runs from the line-init hook, on every toggle and when a
# line is accepted.
_efr_show_indicator() {
  # NOTE: zle gives region_highlight back with other offsets than it was given, so the
  # plugin's own entries are found by their memo, not by their text. The colours of the
  # @path words go too, and come back at the next redraw.
  region_highlight=(${region_highlight:#*memo=efr*})
  _efr_attach_seen=
  if (( _efr_sticky )) && [[ $1 != hide && $CONTEXT == start ]]; then
    local REPLY start
    local -a mine
    PREDISPLAY=
    if (( ! _efr_has_corner )); then
      if _efr_full_mode; then
        _efr_zle_style error
        [[ -n $REPLY ]] && mine+=("P0 4 $REPLY memo=efr")
        PREDISPLAY+='full '
      fi
      _efr_update_scope
      if [[ -n $_efr_scope_text ]]; then
        start=${#PREDISPLAY}
        PREDISPLAY+=$_efr_scope_text
        _efr_zle_style muted
        [[ -n $REPLY ]] && mine+=("P$start ${#PREDISPLAY} $REPLY memo=efr")
        PREDISPLAY+=' '
      fi
    fi
    if [[ $1 != tag ]]; then
      start=${#PREDISPLAY}
      PREDISPLAY+=$_efr_marker
      _efr_zle_style accent
      mine+=("P$start ${#PREDISPLAY} $REPLY,bold memo=efr")
      PREDISPLAY+=' '
    elif [[ -n $2 ]]; then
      # The marker that took its place on the line keeps its look.
      _efr_zle_style accent
      mine+=("0 ${#2} $REPLY,bold memo=efr")
    fi
    region_highlight+=($mine)
  else
    PREDISPLAY=''
  fi
}

_efr_line_init() {
  _efr_warmed=0
  _efr_show_indicator
  # NOTE: zsh calls no line-pre-redraw hook for the first draw of a line, and no
  # line-finish hook after Ctrl+C; ZLE wrote the end of its bracketed paste, which turns
  # mode 5522 off (_efr_paste_mode), at the end of the line before. So the paste state
  # starts again here: an empty sticky line is a prompt line from its first draw.
  _efr_paste_on=0 _efr_paste_prompt=0
  _efr_paste_line
}

# --- warm-up of the next prompt's connection ----------------------------------------

# 1 once the line being edited started the warm-up of its prompt's connection.
typeset -gi _efr_warmed

# While the user types a prompt line, efrd makes the connection to the model provider
# ready, so the prompt does not wait for a handshake after Enter. The hook runs before
# each redraw of the line, but it acts once for each line: when the line is a prompt
# that starts with `, ` or `,new ` and some text, or in sticky mode at the first key of
# a line that does not start with `!` or `,`. It then starts `efr warm` in the
# background, with no wait and no output, and only while the daemon's socket exists.
# Until then it costs a few tests of a variable, with no fork. `efr warm` sends the
# terminal, the directory and the terminal's model, never the typed text, and efrd
# runs no model for it. EFR_WARM=0 turns the warm-up off; the hook reads it for each
# line, so a change in a shell that runs counts from the next line.
_efr_warm_line() {
  (( _efr_warmed )) && return 0
  [[ $CONTEXT == start && -n $BUFFER && ${EFR_WARM-} != 0 ]] || return 0
  emulate -L zsh -o extended_glob
  if [[ $BUFFER != ,(new|)[[:space:]]##[^[:space:]]* ]]; then
    (( _efr_sticky )) && [[ $BUFFER == [^!,[:space:]]* ]] || return 0
  fi
  _efr_warmed=1
  local REPLY
  _efr_runtime_root || return 0
  [[ -S $REPLY/daemon.sock ]] || return 0
  _efr_available || return 0
  local -a args=(warm)
  [[ -n $TTY ]] && args+=(--tty $TTY)
  if (( _efr_new_pending )) || [[ $BUFFER == ,new[[:space:]]* ]]; then
    args+=(--new)
  fi
  EFR_MODE= EFR_MODEL=$_efr_turn_model EFR_EFFORT= efr $args </dev/null >/dev/null 2>&1 &!
}

# Turns sticky agent mode on (1) or off (0); turning it on fails while efr is missing.
_efr_set_sticky() {
  (( $1 )) && ! _efr_available && return 1
  _efr_sticky=$1
  _efr_show_indicator
  zle -R
}

_efr_toggle_sticky() {
  _efr_set_sticky $(( ! _efr_sticky )) ||
    zle -M "efr: not on PATH; sticky agent mode is unavailable"
  return 0
}

# True when $1 is a line of just `,`, which toggles sticky agent mode.
_efr_is_toggle_line() {
  emulate -L zsh -o extended_glob
  [[ $1 == [[:space:]]#,[[:space:]]# ]]
}

# Sets REPLY to the line that runs for the line $1 when $1 is a bare setting word in
# sticky mode: exactly `mode`, `model` or `effort`, alone or with one value, becomes
# `,mode`, `,model` or `,effort` with that value. A value counts only when it is
# `default` or `efr settings` accepts it with the terminal's other values, so a
# prompt that merely starts with the word (`model the database schema`, `effort
# matters`) still goes to the agent. A value must also look like an id (letters,
# digits and `.`, `_`, `:`, `/`, `-`), because the line runs as shell code and a
# daemon without a model list accepts any model: `model a;b` is a prompt, never `b`.
# Returns 1 for any other line.
_efr_setting_line() {
  emulate -L zsh -o extended_glob
  [[ $1 == (#b)[[:space:]]#(mode|model|effort)([[:space:]]##([^[:space:]]##)|)[[:space:]]# ]] ||
    return 1
  local name=$match[1] value=$match[3]
  if [[ -n $value && $value != default ]]; then
    [[ $value == [[:alnum:]._:/-]## ]] || return 1
    _efr_available || return 1
    local -a reply
    _efr_settings "--$name=$value" >/dev/null 2>&1 || return 1
  fi
  # Quoted all the same, so the line can never hold more than the one value.
  REPLY=",$name${value:+ ${(q)value}}"
}

# The plugin commands that one word names with no value: `new` for `,new` and so on.
# _efr_command_word_line, _efr_split_line and _efr_mistyped_command read this one list.
# `mode`, `model` and `effort` take a value and have their own rule
# (_efr_setting_line).
typeset -ga _efr_command_words=(new compact context resume last away shell copy)

# Sets REPLY to the line that runs for the prompt text $1 when the text is one plugin
# command word alone (_efr_command_words): `new`, `compact`, `context`, `resume`,
# `last`, `away`, `shell` or `copy` becomes `,new` and so on, and `mode`, `model` or
# `effort` with at most one value becomes the line of _efr_setting_line. This is the
# rule of a `, ` line and of a line in sticky mode. Returns 1 for any other text, which
# stays a prompt.
_efr_command_word_line() {
  emulate -L zsh -o extended_glob
  if [[ $1 == (#b)[[:space:]]#(${(j:|:)~_efr_command_words})[[:space:]]# ]]; then
    REPLY=",$match[1]"
    return 0
  fi
  _efr_setting_line "$1"
}

# Sets REPLY to the line that runs for the line $1 when it is a `,` prompt whose text
# is one command word alone (see _efr_command_word_line): `, resume` (or the sticky
# word, a blank and `resume`) becomes `,resume`. The blanks before it stay. Returns 1
# for any other line, also for a prompt of several lines.
_efr_comma_command_line() {
  emulate -L zsh -o extended_glob
  local word
  _efr_sticky_pattern
  word=$REPLY
  [[ $1 == (#b)([[:space:]]#)(,${~word})[[:space:]]##(*) ]] || return 1
  local lead=$match[1] text=${match[3]%%[[:space:]]##}
  [[ $text != *$'\n'* ]] || return 1
  _efr_command_word_line "$text" || return 1
  REPLY=$lead$REPLY
}

# Sets REPLY to the line that runs for the accepted line $1. In sticky agent mode a
# line goes to the agent unless it is a plugin line (`,` and the commands above, or a
# line that history recalled with the sticky word in front), starts with `!` (an
# escape hatch for one shell command), is a bare command word (see
# _efr_command_word_line), or is empty. Such a prompt line gets the marker in front, so
# the line looks on the screen as it did while it was typed; when the marker is no
# sticky word, it gets `, ` instead. Nothing else changes. Outside sticky mode every
# line runs as typed. Sets _efr_prompt_line to 2 for a prompt line that starts with the
# marker, to 1 for one that starts with `, ` and to 0 for any other.
_efr_line_to_run() {
  emulate -L zsh -o extended_glob
  local line=$1
  _efr_prompt_line=0
  if (( ! _efr_sticky )) || _efr_is_plugin_line "$line"; then
    REPLY=$line
  elif [[ $line == '!'* ]]; then
    REPLY=${line#!}
  elif [[ -z ${line//[[:space:]]/} ]]; then
    REPLY=$line
  elif _efr_command_word_line "$line"; then
    :
  elif _efr_sticky_word; then
    REPLY="$REPLY $line"
    _efr_prompt_line=2
  else
    REPLY=", $line"
    _efr_prompt_line=1
  fi
}

# Sets REPLY to the line $1 with a blank after its leading `,` when its first word is a
# `,` word that names nothing zsh could run: no plugin command, and no alias,
# function, builtin, reserved word or command of the user's. `,run sudo pacman -Syu`
# becomes the prompt line `, run sudo pacman -Syu`, so the word is part of the prompt
# instead of a `command not found`. A word that starts with `!` is a steer that lost
# its blank: `,!stop` becomes `,! stop`. Returns 1 for any other line, which stays as
# it is.
_efr_unknown_comma_line() {
  emulate -L zsh -o extended_glob
  [[ $1 == (#b)([[:space:]]#),([^[:space:]]##)(*) ]] || return 1
  # A line that defines a `,` function, such as `,mine() { ... }`, is shell code: the
  # name it defines cannot be found before the line runs.
  [[ $match[2]$match[3] == [^[:space:]\(]##[[:space:]]#'()'* ]] && return 1
  # whence knows every kind of name that zsh runs, the plugin's own commands too.
  whence -- ",$match[2]" >/dev/null && return 1
  if [[ $match[2] == '!'?* ]]; then
    REPLY="$match[1],! ${match[2]#!}$match[3]"
  else
    REPLY="$match[1], $match[2]$match[3]"
  fi
}

# True when $1 and $2 differ by exactly one letter added, dropped, changed, or two
# neighbours swapped.
_efr_one_edit() {
  emulate -L zsh
  local a=$1 b=$2 i=1
  if (( ${#a} > ${#b} )); then
    a=$2 b=$1
  fi
  (( ${#b} - ${#a} <= 1 )) || return 1
  while (( i <= ${#a} )) && [[ ${a[i]} == "${b[i]}" ]]; do
    (( i++ ))
  done
  if (( ${#a} < ${#b} )); then
    [[ ${a[i,-1]} == "${b[i+1,-1]}" ]]
  elif (( i > ${#a} )); then
    return 1
  else
    [[ ${a[i+1,-1]} == "${b[i+1,-1]}" ]] && return 0
    [[ ${a[i]} == "${b[i+1]}" && ${a[i+1]} == "${b[i]}" && ${a[i+2,-1]} == "${b[i+2,-1]}" ]]
  fi
}

# Sets REPLY to a hint when the first word of the line $1 is a typo of a plugin
# command's `,` word, such as `,moed` for `,mode`: one edit away from `,mode`,
# `,model`, `,effort` or a word of _efr_command_words with 6 letters or more
# (`,compact`, `,context`, `,resume`), or the letters of a shorter word of that list
# (`,new`, `,away`, `,last`, `,shell`, `,copy`) in another order. Only the order counts
# for the short words, because one edit from them is also the start of a prompt such
# as `,now`, `,sway`, `,list`, `,spell` or `,cozy`. `,salt`, `,slat` and `,lats` are
# words, so they stay prompts. A word that zsh could run is no typo. Returns 1 for any
# other line.
_efr_mistyped_command() {
  emulate -L zsh -o extended_glob
  [[ $1 == (#b)[[:space:]]#,([[:alpha:]]##)([[:space:]]*|) ]] || return 1
  local word=$match[1] name meant=
  whence -- ",$word" >/dev/null && return 1
  # `model` first: `,modl` is one edit from both, and more likely `,model` with a
  # letter lost.
  for name in model mode effort ${(M)_efr_command_words:#??????*}; do
    if _efr_one_edit $word $name; then
      meant=$name
      break
    fi
  done
  if [[ -z $meant && $word != (salt|slat|lats) ]]; then
    for name in ${_efr_command_words:#??????*}; do
      if [[ ${(j::)${(os::)word}} == ${(j::)${(os::)name}} ]]; then
        meant=$name
        break
      fi
    done
  fi
  [[ -n $meant ]] || return 1
  REPLY="efr: ,$word is no command; did you mean ,$meant? \`, $word\` sends a prompt"
}

# For a plugin line $1 (`,`, `,new`, `,!`, `,compact` or the sticky word, followed by
# a prompt or a focus, which may span several lines): saves the prompt for the command
# and the user's two options for _efr_restore_options, sets REPLY to the line that
# runs (see _efr_cut_line) and returns 0. The caller then sets the options, because an
# emulate here would undo them. Any other line returns 1 and changes nothing.
_efr_stash_line() {
  emulate -L zsh -o extended_glob
  _efr_command_pattern
  [[ $1 == (#b)[[:space:]]#(${~REPLY})[[:space:]]##(*) ]] || return 1
  local rest=${match[2]%%[[:space:]]##}
  [[ -n $rest ]] || return 1
  _efr_stash=$rest
  _efr_stash_set=1
  _efr_saved_options=($options[interactivecomments] $options[banghist])
  _efr_cut_line "$1"
}

# For a line $1 of several lines that are all `,` prompts (blank lines aside): `, `
# and the text, a `,word` that names nothing (see _efr_unknown_comma_line), or the
# sticky word and the text; the first one may also be `,new` and the text. Saves the
# first prompt for the command as _efr_stash_line does, and the others in _efr_queue,
# for efr to queue behind it. Sets REPLY to the line that runs (see _efr_cut_line) and
# returns 0. A line that is a command word alone (`, resume`, `, mode auto`) is no
# prompt. Any other line returns 1 and changes nothing: it stays one prompt.
_efr_split_line() {
  emulate -L zsh -o extended_glob
  [[ $1 == *$'\n'* ]] || return 1
  local word line text
  _efr_sticky_pattern
  word=$REPLY
  local first=",new|,$word" later=",$word"
  local -a texts
  for line in "${(@f)1}"; do
    [[ -n ${line//[[:space:]]/} ]] || continue
    _efr_unknown_comma_line "$line" && line=$REPLY
    if (( $#texts )); then
      [[ $line == (#b)[[:space:]]#(${~later})[[:space:]]##(*) ]] || return 1
    else
      [[ $line == (#b)[[:space:]]#(${~first})[[:space:]]##(*) ]] || return 1
    fi
    text=${match[2]%%[[:space:]]##}
    [[ -n $text ]] || return 1
    # The words of _efr_command_word_line, without its call of efr for a value.
    [[ $text == (${(j:|:)~_efr_command_words}) ]] && return 1
    [[ $text == (mode|model|effort)([[:space:]]##[^[:space:]]##|) ]] && return 1
    texts+=("$text")
  done
  (( $#texts > 1 )) || return 1
  _efr_stash=$texts[1]
  _efr_stash_set=1
  _efr_queue=("${(@)texts[2,-1]}")
  _efr_saved_options=($options[interactivecomments] $options[banghist])
  _efr_cut_line "$1"
}

# Sets REPLY to the part of the line $1 that runs: up to the end of its first line
# that is not blank. When lines that are not blank follow, sets _efr_shown_rest to them,
# from the newline on, for the screen to show after it, and _efr_history_line to $1
# without the blanks at its end; otherwise empties both.
_efr_cut_line() {
  emulate -L zsh -o extended_glob
  REPLY=$1
  _efr_shown_rest=
  _efr_history_line=
  [[ $1 == (#b)([[:space:]]#[^[:space:]][^$'\n']#)(*) ]] || return 0
  [[ -n ${match[2]//[[:space:]]/} ]] || return 0
  REPLY=$match[1]
  _efr_shown_rest=$match[2]
  _efr_history_line=${1%%[[:space:]]##}
}

# Wraps whatever accept-line was before (another plugin's widget or the builtin),
# so loading order with other plugins keeps working. The wrapped widget runs outside
# any emulate, with the user's own options.
_efr_accept_line() {
  # Only a command line is the plugin's: a continuation line (PS2) or a value that
  # vared edits is accepted as it is.
  if [[ $CONTEXT != start ]]; then
    zle _efr_orig_accept_line
    return
  fi
  # A line of just `,` toggles sticky agent mode, as Ctrl+Space does: nothing runs and
  # nothing lands in history. Without efr it runs, and `,` says what is missing.
  if _efr_is_toggle_line "$BUFFER" && _efr_set_sticky $(( ! _efr_sticky )); then
    BUFFER=''
    return 0
  fi
  # A typo of a plugin command would otherwise become a prompt, and so a model call:
  # the line stays for the user to fix, and a blank after the `,` still sends it.
  if _efr_mistyped_command "$BUFFER"; then
    zle -M "$REPLY"
    return 0
  fi
  local sticky_prompt=0
  if (( _efr_sticky )); then
    _efr_line_to_run "$BUFFER"
    [[ $REPLY == "$BUFFER" ]] || BUFFER=$REPLY
    # The line that runs takes the marker's place on the screen: a prompt line starts
    # with the marker where it stood, after the scope that stays without the corner, so
    # nothing moves, and a `!` line shows the command that runs. A prompt line that
    # starts with `, ` shows as one.
    if (( _efr_prompt_line == 2 )); then
      _efr_show_indicator tag "$_efr_marker"
    else
      _efr_show_indicator hide
    fi
    _efr_alias_sticky_word
    sticky_prompt=$_efr_prompt_line
  fi
  _efr_unknown_comma_line "$BUFFER" && BUFFER=$REPLY
  # A prompt line that sticky mode made is no command word: _efr_line_to_run checked.
  (( sticky_prompt )) || ! _efr_comma_command_line "$BUFFER" || BUFFER=$REPLY
  local _efr_shown_rest=
  if _efr_split_line "$BUFFER" || _efr_stash_line "$BUFFER"; then
    # The line stays as typed. The alias ends in `#`, which starts a comment only with
    # interactive_comments on, and bang_hist off keeps `!` in the prompt literal.
    # NOTE: of a prompt over several lines only the first line runs, because the
    # comment ends at the newline; the others show after it, as they were.
    if [[ -n $_efr_shown_rest ]]; then
      BUFFER=$REPLY
      POSTDISPLAY=$_efr_shown_rest
    fi
    setopt interactive_comments
    unsetopt bang_hist
  elif _efr_is_plugin_line "$BUFFER"; then
    # Any other plugin line, such as a bare `,new`: the alias's `#` must stay a plain
    # word for this line, and the rewrite quotes a prompt as one word.
    _efr_rewrite_line "$BUFFER"
    BUFFER=$REPLY
    _efr_saved_options=($options[interactivecomments] $options[banghist])
    unsetopt interactive_comments
  fi
  # NOTE: zsh redraws the line once more after accept-line, and the rewrite above can
  # make a prompt line of it only now. The prompt warms its connection itself.
  _efr_warmed=1
  zle _efr_orig_accept_line
}

# --- scope of the next prompt ------------------------------------------------------

# Reads efrd's projects file (projects.tsv in the runtime root, see _efr_runtime_root)
# into _efr_project_roots, _efr_project_names and _efr_project_icons, again only when
# its inode, time or size changed: efrd replaces it by a rename, so each write is a new
# inode. Each line is `<root><tab><name>`, or `<root><tab><name><tab><icon>` for a
# project with an icon, the deepest root first. efrd writes no tab in a name, so the
# second tab starts the icon. Returns 1 when there is no file, such as before efrd ever
# ran. It runs no program: zstat is a builtin, and zsh reads $(<file) itself.
_efr_read_projects() {
  emulate -L zsh
  local REPLY file
  local -A stat
  if ! _efr_runtime_root || ! zstat -H stat -- $REPLY/projects.tsv 2>/dev/null; then
    _efr_projects_seen=
    _efr_project_roots=()
    _efr_project_names=()
    _efr_project_icons=()
    return 1
  fi
  file=$REPLY/projects.tsv
  local stamp="$file:$stat[inode]:$stat[mtime]:$stat[size]"
  # NOTE: a plugin from before the icon, sourced again in a running shell, read the
  # file without the icons; the count tells that, so it reads the file once more.
  [[ $stamp == "$_efr_projects_seen" ]] && (( $#_efr_project_icons == $#_efr_project_roots )) &&
    return 0
  _efr_projects_seen=$stamp
  _efr_project_roots=()
  _efr_project_names=()
  _efr_project_icons=()
  local line rest
  [[ -r $file ]] || return 0
  for line in "${(@f)$(<$file)}"; do
    [[ $line == /*$'\t'* ]] || continue
    _efr_project_roots+=("${line%%$'\t'*}")
    rest=${line#*$'\t'}
    _efr_project_names+=("${rest%%$'\t'*}")
    if [[ $rest == *$'\t'* ]]; then
      _efr_project_icons+=("${rest#*$'\t'}")
    else
      _efr_project_icons+=('')
    fi
  done
  return 0
}

# Sets _efr_scope_text to the scope of a prompt sent now: the name of the registered
# project whose root holds $PWD, or else ${PWD:A} (its links resolved), as efrd routes;
# the home mark (`⌂`) anywhere else; empty without a projects file. A root matches
# only whole components: ~/p/app holds ~/p/app/src but not ~/p/apple. The deepest root
# wins. Sets _efr_corner_scope to the same, but to the project's icon when it has one
# and the locale is UTF-8. Sets efr_scope to _efr_scope_text with each `%` doubled for
# a prompt, and each `!` too while _efr_prompt_bang is 1. Sets _efr_scope_root to the
# root of that project, or to nothing.
_efr_update_scope() {
  emulate -L zsh
  if ! _efr_read_projects; then
    _efr_scope_text= _efr_corner_scope= efr_scope= _efr_scope_root=
    return 0
  fi
  local form root best= name= icon=
  local -i i
  for form in $PWD ${PWD:A}; do
    for (( i = 1; i <= $#_efr_project_roots; i++ )); do
      root=$_efr_project_roots[i]
      [[ $form == "$root" || $form == "$root"/* || $root == / ]] || continue
      if (( ${#root} > ${#best} )); then
        best=$root
        name=$_efr_project_names[i]
        icon=$_efr_project_icons[i]
      fi
    done
    [[ -n $best ]] && break
  done
  _efr_scope_root=$best
  if [[ -n $best ]]; then
    _efr_scope_text=${name:-${best:t}}
  else
    _efr_scope_text=$_efr_home_mark
  fi
  if [[ -n $icon ]] && (( _efr_utf8 )); then
    _efr_corner_scope=$icon
  else
    _efr_corner_scope=$_efr_scope_text
  fi
  efr_scope=${_efr_scope_text//\%/%%}
  (( _efr_prompt_bang )) && efr_scope=${efr_scope//\!/!!}
  return 0
}

# Prints the scope of a prompt sent now, for your own prompt: the project's name, such
# as `app`, or `⌂` at home, after `full` and a blank while the terminal's prompts run in
# full mode. No colours, and nothing without a projects file. Each `%` of the name is
# doubled, as in $efr_scope, and each `!` while prompt_bang is on, so a prompt with
# prompt_subst shows it as typed. It starts no program, but $(efr_prompt_info) is a
# subshell; the variable $efr_scope needs none, and efr_corner shows the mode too.
# For example:
#   setopt prompt_subst; RPROMPT='$(efr_prompt_info)'
efr_prompt_info() {
  if [[ -o prompt_bang ]]; then _efr_prompt_bang=1; else _efr_prompt_bang=0; fi
  emulate -L zsh
  _efr_update_scope
  [[ -n $efr_scope ]] || return 0
  if _efr_full_mode; then
    print -r -- "full $efr_scope"
  else
    print -r -- "$efr_scope"
  fi
}

# --- the prompt corner -------------------------------------------------------------

# Reads efrd's prompt file (prompt.tsv in the runtime root, see _efr_runtime_root) into
# _efr_default_mode, _efr_colors, _efr_notify and _efr_paste, again only when its
# inode, time or size changed, as _efr_read_projects reads the projects file. Each line
# is `<key><tab><value>`: `mode`, `color.<role>`, `notify` and `paste` (on or off; no
# line is auto). Returns 1 when there is no file, such as before efrd ever ran. It runs
# no program.
_efr_read_prompt_file() {
  emulate -L zsh -o extended_glob
  local REPLY file
  local -A stat
  if ! _efr_runtime_root || ! zstat -H stat -- $REPLY/prompt.tsv 2>/dev/null; then
    _efr_prompt_seen= _efr_default_mode= _efr_notify=auto _efr_paste=auto
    _efr_colors=()
    return 1
  fi
  file=$REPLY/prompt.tsv
  local stamp="$file:$stat[inode]:$stat[mtime]:$stat[size]"
  [[ $stamp == "$_efr_prompt_seen" ]] && return 0
  _efr_prompt_seen=$stamp
  _efr_default_mode= _efr_notify=auto _efr_paste=auto
  _efr_colors=()
  local line key value
  [[ -r $file ]] || return 0
  for line in "${(@f)$(<$file)}"; do
    [[ $line == *$'\t'* ]] || continue
    key=${line%%$'\t'*} value=${line#*$'\t'}
    case $key in
      (mode) [[ $value == (manual|cautious|auto|full) ]] && _efr_default_mode=$value ;;
      (notify) [[ $value == (auto|on|off) ]] && _efr_notify=$value ;;
      (paste) [[ $value == (auto|on|off) ]] && _efr_paste=$value ;;
      (color.(text|muted|accent|warning|error))
        [[ $value == (\#[[:xdigit:]](#c6)|<0-15>) ]] && _efr_colors[${key#color.}]=$value ;;
    esac
  done
  return 0
}

# Sets REPLY to the depth of colour of this terminal, by efr's own rule: `none` when
# NO_COLOR is set and not empty, `true` when COLORTERM says truecolor or 24bit, else
# `16`, the terminal's 16 colours.
_efr_depth() {
  if [[ -n ${NO_COLOR-} ]]; then
    REPLY=none
  elif [[ ${(L)COLORTERM-} == (truecolor|24bit) ]]; then
    REPLY=true
  else
    REPLY=16
  fi
}

# Sets REPLY to the colour of the role $1 that efrd wrote to prompt.tsv, as zsh writes
# it in a prompt or a highlight (`#8695b7` or a slot such as `8`), when a terminal of
# the depth $2 (see _efr_depth) shows it: in truecolor only. Returns 1 without one.
_efr_role_colour() {
  REPLY=
  [[ $2 == true ]] || return 1
  _efr_read_prompt_file
  REPLY=${_efr_colors[$1]-}
  [[ -n $REPLY ]]
}

# Sets REPLY to the role $1 of efr's palette as prompt escapes around the text $2,
# which must already be a prompt's text (`%` doubled). The role's colour from
# prompt.tsv in truecolor, else its default in 16 colours: `muted` dim, `accent` and
# `warning` slot 3, `error` slot 1, `text` the terminal's own; without colour, `muted`
# dim and the other three bold. A prompt has no escape for dim: it is SGR 2 between
# `%{` and `%}`.
_efr_prompt_paint() {
  emulate -L zsh
  local role=$1 text=$2 depth
  _efr_depth
  depth=$REPLY
  if _efr_role_colour $role $depth; then
    REPLY="%F{$REPLY}$text%f"
    return 0
  fi
  case $role:$depth in
    (muted:*) REPLY="%{"$'\e[2m'"%}$text%{"$'\e[22m'"%}" ;;
    (error:16) REPLY="%F{1}$text%f" ;;
    ((accent|warning):16) REPLY="%F{3}$text%f" ;;
    ((error|accent|warning):*) REPLY="%B$text%b" ;;
    (*) REPLY=$text ;;
  esac
}

# Sets REPLY to the role $1 as a style of zle's region_highlight, or to nothing when the
# role shows plain: the role's colour in truecolor, else `accent` slot 3 and `error`
# slot 1, and bold without colour. zle has no dim, so `muted` shows plain without a
# colour of its own.
_efr_zle_style() {
  emulate -L zsh
  local role=$1 depth
  _efr_depth
  depth=$REPLY
  if _efr_role_colour $role $depth; then
    REPLY="fg=$REPLY"
    return 0
  fi
  case $role:$depth in
    (error:16) REPLY='fg=1' ;;
    ((accent|warning):16) REPLY='fg=3' ;;
    ((error|accent|warning):none) REPLY='bold' ;;
    (*) REPLY= ;;
  esac
}

# Sets REPLY to the SGR sequence that starts the role $1 in text that the plugin prints
# (a notice, the line of a setting), by the rules of _efr_prompt_paint; empty for a role
# that shows plain. Only a terminal gets one: not a pipe or a file.
_efr_term_style() {
  emulate -L zsh
  local role=$1 depth colour
  REPLY=
  [[ -t 1 ]] || return 0
  _efr_depth
  depth=$REPLY
  if _efr_role_colour $role $depth; then
    colour=$REPLY
    if [[ $colour == \#* ]]; then
      REPLY=$'\e'"[38;2;$(( 16#${colour[2,3]} ));$(( 16#${colour[4,5]} ));$(( 16#${colour[6,7]} ))m"
    elif (( colour < 8 )); then
      REPLY=$'\e'"[3${colour}m"
    else
      REPLY=$'\e'"[9$(( colour - 8 ))m"
    fi
    return 0
  fi
  case $role:$depth in
    (muted:*) REPLY=$'\e[2m' ;;
    (error:16) REPLY=$'\e[31m' ;;
    ((accent|warning):16) REPLY=$'\e[33m' ;;
    ((error|accent|warning):none) REPLY=$'\e[1m' ;;
    (*) REPLY= ;;
  esac
}

# Prints the pieces $2, $4, ... in the roles $1, $3, ... (see _efr_term_style) as one
# line.
_efr_print_painted() {
  emulate -L zsh
  local out= REPLY
  while (( $# >= 2 )); do
    _efr_term_style $1
    if [[ -n $REPLY ]]; then
      out+=$REPLY$2$'\e[0m'
    else
      out+=$2
    fi
    shift 2
  done
  print -r -- "$out"
}

# Sets _efr_corner_text to the corner of a prompt sent now, as prompt escapes: the scope
# as the corner shows it (_efr_corner_scope, see _efr_update_scope: the project's icon,
# else its name, or `⌂`) in the text colour, cut to _efr_scope_cells columns, then
# ` · ` and the mode (see _efr_mode_now) muted, or `full` in the error colour. Without a
# projects file, the mode alone. While another terminal runs a turn at the place of the
# next prompt (see _efr_update_busy), `another terminal runs a turn here` in the warning
# colour and ` · ` stand in front of it, and `busy` below 80 columns (LN7-Status). With
# `efr_corner export`, it exports the scope and the
# mode instead (EFR_CORNER_SCOPE, EFR_CORNER_MODE or EFR_CORNER_FULL). Then puts the
# corner back in RPROMPT when the theme set it again (see efr_corner). Runs from precmd
# after _efr_update_scope and _efr_update_busy, and from the wake of the prompt when the
# note came or went, only when efr_corner ran.
# NOTE: zsh puts RPROMPT at the right edge by the width that it counts for each
# character, so an icon of 2 columns (an emoji) and one of 1 (a Nerd Font glyph) both
# end at the edge. efrd writes only an icon that the rule of the crate efr-scope
# (check_icon) allows: one whose width zsh and the terminal count the same.
_efr_update_corner() {
  (( _efr_has_corner )) || return 0
  local REPLY scope=$_efr_corner_scope mode text= sep
  _efr_mode_now
  mode=$REPLY
  if (( ${(m)#scope} > _efr_scope_cells )); then
    local -i cut=$(( _efr_scope_cells - ${(m)#_efr_more} ))
    while (( ${(m)#scope} > cut )); do
      scope=${scope[1,-2]}
    done
    scope+=$_efr_more
  fi
  if (( _efr_corner_export )); then
    if [[ -n $scope ]]; then
      export EFR_CORNER_SCOPE=$scope
    else
      unset EFR_CORNER_SCOPE
    fi
    if [[ $mode == full ]]; then
      unset EFR_CORNER_MODE
      export EFR_CORNER_FULL=full
    else
      unset EFR_CORNER_FULL
      export EFR_CORNER_MODE=$mode
    fi
    return 0
  fi
  if [[ -n $_efr_busy ]]; then
    if (( COLUMNS < 80 )); then
      _efr_prompt_paint warning busy
    else
      _efr_prompt_paint warning $_efr_another_turn
    fi
    text=$REPLY
    _efr_prompt_paint muted " $_efr_separator "
    text+=$REPLY
  fi
  if [[ -n $scope ]]; then
    scope=${scope//\%/%%}
    (( _efr_prompt_bang )) && scope=${scope//\!/!!}
    _efr_prompt_paint text $scope
    text+=$REPLY
    sep=" $_efr_separator "
  fi
  if [[ $mode == full ]]; then
    if [[ -n $sep ]]; then
      _efr_prompt_paint muted $sep
      text+=$REPLY
    fi
    _efr_prompt_paint error full
    text+=$REPLY
  else
    _efr_prompt_paint muted "$sep$mode"
    text+=$REPLY
  fi
  _efr_corner_text=$text
  efr_corner
}

# Puts the prompt corner at the right edge of the prompt: the scope and the permission
# mode of the next prompt, such as `app · auto`. Call it once in .zshrc, after the
# theme's own setup. The theme's right side (RPROMPT) stays in front of the corner,
# with two blanks between them when it shows anything; it runs once for each prompt,
# as before. It turns prompt_subst on, and it runs again at each prompt, so a theme that
# sets RPROMPT again keeps the corner. `efr_corner export` exports the corner's parts
# instead (see _efr_update_corner) and leaves RPROMPT alone, for a theme that shows
# them itself, such as on line 1 of a two-line prompt.
efr_corner() {
  typeset -g _efr_has_corner=1
  if [[ $1 == export ]]; then
    typeset -g _efr_corner_export=1
    return 0
  fi
  (( _efr_corner_export )) && return 0
  [[ -n $_efr_corner_rprompt && $RPROMPT == "$_efr_corner_rprompt" ]] && return 0
  _efr_theme_rprompt=$RPROMPT
  if [[ -z $RPROMPT ]]; then
    _efr_corner_rprompt='${_efr_corner_text}'
  elif [[ -o prompt_subst ]]; then
    # NOTE: the theme's string runs once, assigned as it expands, and gives the two
    # blanks only when it shows something. It stays in a variable: a `}` of it, as in
    # `%F{4}`, would end the expansion early.
    _efr_corner_rprompt='${_efr_theme_right::=${(e)_efr_theme_rprompt}}${_efr_theme_right:+  }${_efr_corner_text}'
  else
    _efr_corner_rprompt='${_efr_theme_rprompt}  ${_efr_corner_text}'
  fi
  setopt prompt_subst
  RPROMPT=$_efr_corner_rprompt
}

# --- daemon notices ---------------------------------------------------------------

# Sets REPLY to the daemon's runtime root by the one rule that efr_stdx's Dirs::runtime
# follows too: EFR_RUNTIME_DIR (which `just run` sets), else $EFR_HOME/runtime, else
# $XDG_RUNTIME_DIR/efr, else /run/user/$UID/efr when /run/user/$UID exists, belongs to
# this user and has mode 0700. An empty variable counts as unset, and so does an
# XDG_RUNTIME_DIR that is not absolute, as the XDG specification says. Returns 1 when
# there is no root: EFR_RUNTIME_DIR or EFR_HOME is not absolute, or nothing applies.
_efr_runtime_root() {
  emulate -L zsh
  if [[ -n $EFR_RUNTIME_DIR ]]; then
    REPLY=$EFR_RUNTIME_DIR
  elif [[ -n $EFR_HOME ]]; then
    REPLY=$EFR_HOME/runtime
  elif [[ $XDG_RUNTIME_DIR == /* ]]; then
    REPLY=$XDG_RUNTIME_DIR/efr
  else
    local dir=$_efr_run_user/$UID
    local -a mode
    [[ -d $dir && -O $dir ]] || return 1
    zstat -A mode +mode -- $dir 2>/dev/null || return 1
    (( (mode[1] & 8#7777) == 8#700 )) || return 1
    REPLY=$dir/efr
  fi
  [[ $REPLY == /* ]]
}

# When this shell loaded the plugin, in whole seconds. A notice file that was last
# written before it belongs to an earlier terminal with the same name, such as one
# before a reboot, and is dropped unseen. Re-sourcing keeps the first value. 0, when
# zsh/datetime is missing, drops nothing.
(( ${+_efr_shell_start} )) || typeset -gi _efr_shell_start=${${EPOCHREALTIME-0}%%[.,]*}

# Sets REPLY to the notice file of this terminal under the runtime root:
# notices/<tty>, with $TTY without /dev/ and each / as -, so /dev/pts/3 is pts-3.
# Returns 1 without a terminal or a runtime root.
_efr_notice_file() {
  [[ -n $TTY ]] || return 1
  _efr_runtime_root || return 1
  REPLY="$REPLY/notices/${${TTY#/dev/}//\//-}"
}

# The daemon leaves notices (a question waiting, a finished turn, a job's end) in one
# file per terminal under its runtime root; the prompt shows them, one row each. Moving
# the file first means a notice written while printing lands in a new file instead of
# being lost. The rule of _efr_shell_start works per file: the time of the file is the
# time of its last line, so one new line keeps the older lines of the same file too.
# A line is muted. A line with tabs is pieces with roles of their own,
# `<role><tab><text>` one after the other, such as a failed exit code in the error
# colour and a waiting question in the warning colour.
# A marked line, `view:<conversation>:<first seq>-<last seq><tab><tab>` and then its
# pieces, is the end of a turn that a job notice started or a job row (ADR 0032). The
# marked lines that follow one another go to one `efr notice`, which writes their rows
# to the terminal as `efr history` does, or writes nothing and fails; only then each
# line prints its pieces. Only a first field of that form with an empty second field
# is a mark, so no other text of the file becomes an argument. A plugin before 0.0.17
# prints the mark as nothing.
_efr_print_notices() {
  emulate -L zsh -o extended_glob
  local REPLY
  _efr_notice_file || return 0
  local file=$REPLY
  [[ -s $file ]] || return 0
  local shown="$file.shown.$$"
  zf_mv -f -- "$file" "$shown" 2>/dev/null || return 0
  local -a mtime
  if (( _efr_shell_start > 0 )) && zstat -A mtime +mtime -- "$shown" 2>/dev/null \
      && (( mtime[1] < _efr_shell_start )); then
    zf_rm -f -- "$shown" 2>/dev/null
    return 0
  fi
  local line
  local -a fields marks marked
  for line in "${(@f)$(<$shown)}"; do
    fields=("${(@ps:\t:)line}")
    if (( $#fields >= 2 )) && [[ $fields[1] == view:[0-9a-f-]##:<->-<-> && -z $fields[2] ]]; then
      marks+=(${fields[1]#view:})
      marked+=("$line")
      continue
    fi
    _efr_notice_rows $#marks $marks $marked
    marks=() marked=()
    if [[ $line == *$'\t'* ]]; then
      _efr_print_painted "${(@ps:\t:)line}"
    else
      _efr_print_painted muted "$line"
    fi
  done
  _efr_notice_rows $#marks $marks $marked
  zf_rm -f -- "$shown" 2>/dev/null
}

# Writes the rows of the marked lines of the notice file that follow one another:
# $1 marks (`<conversation>:<first>-<last>`), then the lines. It runs `efr notice`
# once with the marks, with stdin from /dev/null and stdout on the terminal, and reads
# only its exit code: efr makes one write of all rows, or none within its deadline of
# 1 s and fails. When efr fails, each line prints its pieces after the mark, the plain
# text that efrd wrote.
_efr_notice_rows() {
  emulate -L zsh
  local -i count=$1
  (( count )) || return 0
  shift
  local -a marks=("${(@)argv[1,count]}")
  shift $count
  efr notice $marks </dev/null 2>/dev/null && return 0
  local line
  for line in "$@"; do
    _efr_print_painted "${(@)${(@ps:\t:)line}[3,-1]}"
  done
}

# --- the wake of a waiting prompt -------------------------------------------------

# efrd wakes a waiting prompt when it writes a notice for this terminal. After each
# line of the notice file it writes one line to the terminal's FIFO next to it
# (notices/<tty>.wake): the body of a desktop notice for a row that needs you, such as
# `app: a question waits`, else an empty line. While the prompt waits, zle watches the
# FIFO (zle -F), and _efr_notice_wake prints the rows above the prompt at once, keeps
# the typed text, and sends the desktop notice. Only the marked lines of the end of a
# job notice turn and of a job row start a program, one `efr notice` with a deadline
# of 1 s (ADR 0032); every other line prints with no program. A notice that comes
# while a program runs in this terminal shows at the next prompt, as before, and
# precmd sends no desktop notice: you are at the terminal then.
#
# efrd makes the FIFO at a prompt of this terminal, because zsh has no builtin that
# makes one. The plugin opens it for reading and writing, so it never sees an end,
# without blocking, and with close-on-exec, so no program that you start keeps it. One
# shell per terminal reads it: the plugin exports EFR_WAKE_TTY=<tty>:<pid>, and a
# nested zsh on the same terminal leaves the FIFO to a shell that still runs and shows
# its notices at its next prompt. After `exec zsh` the pid stays, so the new shell
# opens the FIFO again. Each process of the user can write the FIFO, so the plugin
# trusts no text of it: a body loses its control characters and keeps 200 characters.

# Opens the wake FIFO of this terminal and registers _efr_notice_wake for it, when the
# FIFO exists, this shell does not read it yet and no other shell on this terminal
# does. Runs from precmd; it runs no program.
_efr_open_wake() {
  emulate -L zsh
  [[ -n $TTY && -z $_efr_wake_fd ]] || return 0
  (( $+builtins[sysopen] )) || return 0
  local REPLY owner=${EFR_WAKE_TTY-} fd
  if [[ $owner == "$TTY":<-> && ${owner##*:} != $$ ]] && kill -0 ${owner##*:} 2>/dev/null; then
    return 0
  fi
  _efr_notice_file || return 0
  [[ -p $REPLY.wake ]] || return 0
  sysopen -rw -o cloexec,nonblock,nofollow -u fd $REPLY.wake 2>/dev/null || return 0
  _efr_wake_fd=$fd
  export EFR_WAKE_TTY="$TTY:$$"
  zle -F -w $fd _efr_notice_wake
}

# Sets REPLY to what waits in the wake FIFO now, at most 64 KiB, the size of a pipe;
# the rest wakes the prompt again. Returns 1 when the descriptor fails.
_efr_drain_wake() {
  emulate -L zsh
  local chunk
  local -i reads=0
  REPLY=
  while (( reads++ < 8 )); do
    sysread -s 8192 -t 0 -i $_efr_wake_fd chunk
    case $? in
      (0) REPLY+=$chunk ;;
      (4) return 0 ;;
      (*) return 1 ;;
    esac
  done
}

# Stops reading the wake FIFO: removes the handler and closes the descriptor. The
# notices then show at the next prompt.
_efr_close_wake() {
  emulate -L zsh
  [[ -n $_efr_wake_fd ]] || return 0
  zle -F $_efr_wake_fd 2>/dev/null
  exec {_efr_wake_fd}<&-
  _efr_wake_fd=
  [[ ${EFR_WAKE_TTY-} == "$TTY:$$" ]] && unset EFR_WAKE_TTY
  return 0
}

# Empties the wake FIFO with no desktop notice, before precmd prints the notices.
_efr_skip_wake() {
  [[ -n $_efr_wake_fd ]] || return 0
  local REPLY
  _efr_drain_wake || _efr_close_wake
}

# Returns 0 when a desktop notice may go to this terminal: notify.terminal (see
# _efr_read_prompt_file) allows it (see _efr_terminal_allows).
_efr_notify_wanted() {
  _efr_read_prompt_file
  _efr_terminal_allows $_efr_notify
}

# Returns 0 when the setting $1 (auto, on or off) of a feature of the terminal allows
# it, by efr's own rule: on, or auto in Ghostty $2 or later (any version when $2 is
# empty) with no terminal multiplexer (tmux, GNU screen, zellij); and stdout is a
# terminal. It runs no program.
_efr_terminal_allows() {
  emulate -L zsh
  [[ -t 1 ]] || return 1
  case $1 in
    (on) return 0 ;;
    (off) return 1 ;;
  esac
  [[ ${(L)TERM_PROGRAM-} == ghostty && $TERM != (screen|tmux)* ]] || return 1
  (( ! ${+TMUX} && ! ${+STY} && ! ${+ZELLIJ} )) || return 1
  [[ -z $2 ]] || is-at-least $2 ${TERM_PROGRAM_VERSION:-0}
}

# The widget of zle -F for the wake FIFO: prints the notices of this terminal above the
# waiting prompt, then sends the desktop notice of each body (OSC 777, title efr) when
# _efr_notify_wanted allows it. It starts a program only for marked lines: one
# `efr notice` (see _efr_print_notices). efrd also wakes the prompt with an empty line
# when the file of the running turns changed: when the note of another terminal came or
# went (see _efr_update_busy), the widget draws the corner again with zle reset-prompt,
# which keeps the typed text; when it did not, it draws nothing again, so the typed line
# does not flicker. On an error of the descriptor it stops reading the FIFO.
_efr_notice_wake() {
  emulate -L zsh
  local REPLY body
  if ! _efr_drain_wake; then
    _efr_close_wake
    return 0
  fi
  # NOTE: each body once: Ghostty shows the same text only once in 5 seconds anyway.
  local -a bodies=(${(fu)REPLY})
  if _efr_notice_file && [[ -s $REPLY ]]; then
    zle -I
    _efr_print_notices
  fi
  if _efr_update_busy 1 && (( _efr_has_corner && ! _efr_corner_export )); then
    _efr_update_corner
    zle reset-prompt
  fi
  if (( $#bodies )) && _efr_notify_wanted; then
    for body in $bodies; do
      body=${body//[[:cntrl:]]/}
      print -rn -- $'\e]777;notify;efr;'"${body[1,200]}"$'\e\\'
    done
  fi
  zle -R
}

# --- another terminal runs a turn here ---------------------------------------------

# Reads efrd's file of the running turns (turns.tsv in the runtime root, see
# _efr_runtime_root) into _efr_turn_lines, again only when its inode, time or size
# changed, as _efr_read_projects reads the projects file. Each line is
# `<tty><tab><conversation id><tab><place>`: the terminal of the turn (`-` for none,
# such as a turn of the phone) and the root of the turn's project, else the turn's
# directory. efrd writes the file at its start and an empty one at its stop. Returns 1
# when there is no file. It runs no program.
_efr_read_turns_file() {
  emulate -L zsh
  local REPLY file
  local -A stat
  if ! _efr_runtime_root || ! zstat -H stat -- $REPLY/turns.tsv 2>/dev/null; then
    _efr_turns_seen=
    _efr_turn_lines=()
    return 1
  fi
  file=$REPLY/turns.tsv
  local stamp="$file:$stat[inode]:$stat[mtime]:$stat[size]"
  [[ $stamp == "$_efr_turns_seen" ]] && return 0
  _efr_turns_seen=$stamp
  _efr_turn_lines=()
  [[ -r $file ]] && _efr_turn_lines=("${(@f)$(<$file)}")
  return 0
}

# Sets REPLY to the terminal of a turn that another terminal runs at the place of a
# prompt sent now, and returns 0; returns 1 with none. The place is the root of the
# project that holds $PWD (_efr_scope_root, see _efr_update_scope), else $PWD or
# ${PWD:A}, as efrd writes it. A turn of this terminal ($TTY) and a turn with no
# terminal do not count: the note names a terminal.
_efr_other_turn() {
  emulate -L zsh
  REPLY=
  _efr_read_turns_file || return 1
  local line tty place
  for line in $_efr_turn_lines; do
    [[ $line == *$'\t'*$'\t'* ]] || continue
    tty=${line%%$'\t'*} place=${${line#*$'\t'}#*$'\t'}
    [[ -n $tty && $tty != - && $tty != "$TTY" ]] || continue
    if [[ -n $_efr_scope_root ]]; then
      [[ $place == "$_efr_scope_root" ]] || continue
    else
      [[ $place == "$PWD" || $place == "${PWD:A}" ]] || continue
    fi
    REPLY=$tty
    return 0
  done
  return 1
}

# Sets _efr_busy to the terminal of a turn that another terminal runs at the place of
# the next prompt (see _efr_other_turn), or to nothing, and returns 0 when the note came
# or went (LN7-Status). The note shows only while this shell reads the wake FIFO
# (_efr_wake_fd): efrd wakes the prompt when a turn starts or ends, and a shell that
# gets no wake could not take the note away in time. efrd makes the FIFO at the first
# prompt of a terminal, so a terminal that sent no prompt yet shows no note. The prompt
# corner shows the note (see _efr_update_corner). With no corner, or with `efr_corner
# export`, one row above the prompt says so once when the note comes, `  ⠼ another
# terminal runs a turn here · /dev/pts/4`, without the terminal below 80 columns; the
# row stays in the scrollback after the other turn ended. $1 is 1 inside a widget, where
# the row goes above the line that zle shows. Runs from precmd after _efr_update_scope,
# and from the wake of the prompt. It runs no program.
_efr_update_busy() {
  emulate -L zsh
  local REPLY was=$_efr_busy
  _efr_busy=
  [[ -n $_efr_wake_fd ]] && _efr_other_turn && _efr_busy=$REPLY
  (( !$#_efr_busy == !$#was )) && return 1
  if [[ -n $_efr_busy ]] && (( ! _efr_has_corner || _efr_corner_export )); then
    (( $1 )) && zle -I
    local -a row=(muted "$_efr_busy_mark " warning $_efr_another_turn)
    (( COLUMNS >= 80 )) && row+=(muted " $_efr_separator $_efr_busy")
    # NOTE: the two blanks of the lane have no role, so the row prints them first.
    print -rn -- '  '
    _efr_print_painted "${row[@]}"
  fi
  return 0
}

# --- last command -----------------------------------------------------------------

# preexec gets the line as typed, just before it runs. The line is parsed by then, so
# a plugin line's own options can go.
_efr_preexec() {
  _efr_running=$1
  _efr_running_cwd=$PWD
  _efr_running_start=${EPOCHREALTIME-}
  _efr_restore_options
  _efr_paste_end
}

# Puts the whole text of a prompt over several lines in history, where zsh would keep
# only the first line, the one that ran (see _efr_cut_line). Enter on it sends the same
# prompts again. zsh's rule for a line with a blank in front still holds: such a line
# keeps out of history.
_efr_add_history() {
  local line=$_efr_history_line
  _efr_history_line=
  [[ -n $line ]] || return 0
  [[ -o hist_ignore_space && $line == [[:blank:]]* ]] && return 0
  print -sr -- "$line"
  # A history of its own for the first line, which zsh drops once the line is saved.
  fc -p
}

# Keeps the line that just finished, with its status, unless it ran a plugin command.
# It keeps the first _efr_command_max characters of the line. A line that starts with a
# blank stays private (HIST_IGNORE_SPACE's rule): efr gets no last command for it, and
# not the line before it either.
_efr_remember_command() {
  emulate -L zsh
  if [[ -n $_efr_running ]] && ! _efr_is_plugin_line "$_efr_running"; then
    if [[ $_efr_running == [[:blank:]]* ]]; then
      _efr_last_command=''
    else
      _efr_last_command=${_efr_running[1,_efr_command_max]}
    fi
    _efr_last_command_status=$1
    _efr_remember_recent $1
  fi
  _efr_running=''
}

# Adds the line that just finished, with its status $1, to the terminal's recent
# commands (see _efr_recent), unless it starts with a blank or runs efr itself. The
# JSON is built here, once, without a fork, so a `,` line only joins the entries. It
# keeps the first _efr_command_max characters of the line, as the last command does.
_efr_remember_recent() {
  emulate -L zsh -o extended_glob
  local line=${_efr_running[1,_efr_command_max]} REPLY entry
  [[ $line == [[:blank:]]* || -z ${line//[[:space:]]/} ]] && return 0
  [[ $line == efr([[:space:]]*|) ]] && return 0
  _efr_json_string "$line"
  entry="{\"command\":$REPLY"
  [[ $1 == <-> ]] && entry+=",\"status\":$1"
  if [[ -n $_efr_running_cwd ]]; then
    _efr_json_string "$_efr_running_cwd"
    entry+=",\"cwd\":$REPLY"
  fi
  [[ ${EPOCHSECONDS-} == <-> ]] && entry+=",\"ended\":$EPOCHSECONDS"
  if [[ -n $_efr_running_start && -n ${EPOCHREALTIME-} ]]; then
    local -i ms=$(( (EPOCHREALTIME - _efr_running_start) * 1000 ))
    (( ms >= 0 )) && entry+=",\"duration_ms\":$ms"
  fi
  _efr_recent+=("$entry}")
  (( $#_efr_recent > _efr_recent_max )) && _efr_recent=("${(@)_efr_recent[-_efr_recent_max,-1]}")
  return 0
}

# Shows the cursor after a line that ran efr. efr hides it while a turn runs and shows
# it on every way out that it controls; this covers the rest, such as a kill -9.
_efr_show_cursor() {
  (( _efr_called )) || return 0
  _efr_called=0
  [[ -t 1 ]] && print -rn -- $'\e[?25h'
  return 0
}

_efr_precmd() {
  # Must be first: the status of the line that just finished.
  local exit_status=$?
  _efr_show_cursor
  _efr_restore_options
  # A saved prompt that no command took (the line failed before it ran) must not
  # leak into the next one.
  _efr_stash=''
  _efr_stash_set=0
  _efr_queue=()
  _efr_history_line=
  _efr_remember_command $exit_status
  _efr_take_draft
  _efr_open_wake
  _efr_skip_wake
  _efr_print_notices
  _efr_register_completion
  if [[ -o prompt_bang ]]; then _efr_prompt_bang=1; else _efr_prompt_bang=0; fi
  _efr_update_scope
  _efr_update_busy 0
  _efr_update_corner
}

# --- terminal background ----------------------------------------------------------

# Sets EFR_TERMINAL_BG to dark or light, for render.theme = "auto" in efr's config. It
# asks the terminal once, when the plugin loads: OSC 11 (the background colour), then
# DA1, which every terminal answers, so its reply marks the end. A background whose
# luminance (0.299 R + 0.587 G + 0.114 B) is over one half is light. No reply to OSC 11
# before the DA1 reply means dark.
#
# The plugin reads until the DA1 reply comes, for at most one second, also over a slow
# ssh connection: a reply that came later would go to the line editor as typed text.
# Only a terminal that answers nothing makes the shell start one second later.
#
# efr never asks itself: a reply comes in on stdin, and efr would take the keys that the
# user typed ahead for the shell. Here no key is lost: there is no question when keys
# wait already (their reply would come after them), and keys typed while the replies
# are on their way go back to the line editor without the replies. When the DA1 reply
# does not come, only the keys before the first escape go back. A value set by hand, a
# re-source, a terminal that is not one or a dumb one ask nothing.
_efr_probe_background() {
  emulate -L zsh
  setopt extended_glob
  [[ -z ${EFR_TERMINAL_BG-} && -t 0 && -t 1 && ${TERM:-dumb} != dumb ]] || return 0
  zmodload zsh/zselect 2>/dev/null || return 0
  zmodload -F zsh/datetime p:EPOCHREALTIME 2>/dev/null || return 0
  # zselect -t counts hundredths of a second; 0 only looks. It writes what it found to
  # an array of its own, so it never touches REPLY or reply.
  local -a ready
  zselect -a ready -t 0 -r 0 && return 0
  local saved
  saved=$(command stty -g 2>/dev/null) || return 0
  command stty -icanon -echo min 1 time 0 2>/dev/null || return 0
  print -rn -- $'\e]11;?\e\\\e[c'
  local answer='' key=''
  local -F deadline=$(( EPOCHREALTIME + 1 )) left
  local -i hundredths ended=0
  while (( (left = deadline - EPOCHREALTIME) > 0 )); do
    (( hundredths = left * 100 + 1 ))
    zselect -a ready -t $hundredths -r 0 || continue
    read -r -s -k 1 -u 0 key || break
    answer+=$key
    if [[ $answer == *$'\e['\?[0-9\;]#c ]]; then
      ended=1
      break
    fi
  done
  command stty $saved 2>/dev/null
  # What is not a reply was typed: it goes back to the line editor.
  local typed
  if (( ended )); then
    typed=${answer%$'\e['\?[0-9\;]#c}
    typed=${typed/$'\e]11;'[^$'\a\e']#($'\a'|$'\e\\')}
  else
    typed=${answer%%$'\e'*}
  fi
  [[ -n $typed ]] && print -rz -- $typed
  local background=dark
  if [[ $answer == (#b)*$'\e]11;rgb:'([[:xdigit:]]##)/([[:xdigit:]]##)/([[:xdigit:]]##)* ]]; then
    local -F red=$(( 16#$match[1] / (16.0 ** $#match[1] - 1) ))
    local -F green=$(( 16#$match[2] / (16.0 ** $#match[2] - 1) ))
    local -F blue=$(( 16#$match[3] / (16.0 ** $#match[3] - 1) ))
    (( 0.299 * red + 0.587 * green + 0.114 * blue > 0.5 )) && background=light
  fi
  typeset -gx EFR_TERMINAL_BG=$background
  return 0
}

# --- the @path words of a prompt line ---------------------------------------------

# 0 when the line $1 is a prompt line: its first word is `,`, `,new` or `,!` and a blank
# or the end of the line follows it, or sticky mode is on and the line does not start
# with `!` or `,`, also when it is empty. A caller passes BUFFER, which it read once.
_efr_is_prompt_line() {
  [[ $1 == ,(new|!|)([[:space:]]*|) ]] && return 0
  (( _efr_sticky )) && [[ $1 != [,!]* ]]
}

# The BUFFER that the colours of its @path words were made for; empty after a change
# of the line's highlights that removed them (_efr_show_indicator).
typeset -g _efr_attach_seen

# Colours each @path word of a prompt line that names a regular file in the accent
# colour, by the rule of efr's own `attach.rs`: `@` at the start or after a blank, then
# a path in quotes, or up to the next blank that no backslash escapes; a path that names
# nothing is tried once more without the marks of a sentence at its end (`@shot.png?`).
# `~/` starts at $HOME, a relative path at $PWD. It runs before each redraw, but it acts
# only when BUFFER changed and holds an `@`: one `[[ -f ]]` test for each word, with no
# fork. ZLE cannot hold an OSC 8 link, so the line has no link.
#
# Each read of the ZLE special BUFFER makes a string of the whole line, so the hook
# reads it once into `line`, first, and takes a word with one expansion; only a word
# with a backslash is walked one character at a time. A pasted prompt of some KB with
# many `@` words then costs no more than a short line for each key.
_efr_attach_colour() {
  local line=$BUFFER
  [[ $line == "$_efr_attach_seen" ]] && return 0
  _efr_attach_seen=$line
  region_highlight=(${region_highlight:#*memo=efr-attach})
  [[ $CONTEXT == start && $line == *@* ]] || return 0
  _efr_is_prompt_line $line || return 0
  emulate -L zsh -o extended_glob
  local REPLY file quote rest
  local -a ends
  integer at=1 end last n=${#line} marks
  while (( at <= n )); do
    at=${line[(ib:at:)@]}
    (( at > n )) && break
    if (( at > 1 )) && [[ ${line[at-1]} != [[:space:]] ]]; then
      (( at++ ))
      continue
    fi
    quote=${line[at+1]}
    rest=${line[at+1,-1]}
    if [[ $quote == [\"\'] ]]; then
      rest=${rest[2,-1]}
      [[ $rest == *$quote* ]] || break
      file=${rest%%$quote*}
      last=at+2+${#file}
    else
      quote=
      file=${rest%%[[:space:]]*}
      last=at+${#file}
      if [[ $file == *\\* ]]; then
        file= end=at+1
        while (( end <= n )) && [[ ${line[end]} != [[:space:]] ]]; do
          [[ ${line[end]} == '\' ]] && (( end < n )) && (( end++ ))
          file+=${line[end]}
          (( end++ ))
        done
        last=end-1
      fi
    fi
    if [[ -z $file ]]; then
      :
    elif _efr_attach_file $file; then
      ends+=("$(( at - 1 )) $last")
    elif [[ -z $quote ]]; then
      marks=$(( ${#file} - ${#${file%%[.,;:!?]##}} ))
      if (( marks && marks < ${#file} )) &&
        [[ ${line[last-marks+1,last]} == "${file[-marks,-1]}" ]] &&
        _efr_attach_file ${file[1,-marks-1]}; then
        ends+=("$(( at - 1 )) $(( last - marks ))")
      fi
    fi
    at=last+1
  done
  (( ${#ends} )) || return 0
  _efr_zle_style accent
  [[ -n $REPLY ]] || return 0
  region_highlight+=(${^ends}" $REPLY memo=efr-attach")
}

# 0 when the path $1 of an @path word names a regular file.
_efr_attach_file() {
  if [[ $1 == '~/'* ]]; then
    [[ -f $HOME/${1#\~/} ]]
  else
    [[ -f $1 ]]
  fi
}

# --- the paste of an image into a prompt line -------------------------------------

# 1 while mode 5522 of the terminal is on, and 1 while the line was a prompt line at the
# last redraw. Re-sourcing keeps them.
typeset -gi _efr_paste_on _efr_paste_prompt
# The failed reads of a paste in this shell, and 1 once the paste stays off for the rest
# of this shell.
typeset -gi _efr_paste_failed _efr_paste_off
# The most bytes and seconds of a paste event that the widget reads: an event is about
# 150 to 400 bytes, the list of its types is at most 4096 bytes as base64, and the
# terminal writes all of it at once.
typeset -gi _efr_clip_event_max=8192 _efr_clip_event_secs=1
# The texts of the paste that the plugin shows itself. efr gives each other text.
typeset -g _efr_clip_stopped='efr: the clipboard read stopped. Nothing was added.'
typeset -g _efr_clip_again='efr: the clipboard read failed again. Pastes on , lines are text again in this shell.'

# Runs before each redraw. When the line becomes a prompt line (_efr_is_prompt_line) and
# _efr_paste_wanted allows it, it turns mode 5522 on, so that a paste comes as an event
# (OSC 5522) for _efr_clip_event and not as text. When the line stops being one, it
# turns the mode off. It acts only when that changed, with no fork.
_efr_paste_line() {
  (( _efr_paste_off )) && return 0
  emulate -L zsh
  # NOTE: not named prompt, which is zsh's special parameter for PS1.
  integer line=0
  [[ $CONTEXT == start ]] && _efr_is_prompt_line $BUFFER && line=1
  (( line == _efr_paste_prompt )) && return 0
  _efr_paste_prompt=line
  if (( line )) && _efr_paste_wanted; then
    _efr_paste_mode 1
  else
    _efr_paste_mode 0
  fi
}

# 0 when a paste may come as an event: attachments.paste (see _efr_read_prompt_file)
# allows it in Ghostty 1.4.0 or later (see _efr_terminal_allows), efr is there to read
# it, and the shell knows its terminal.
_efr_paste_wanted() {
  [[ -n $TTY ]] && _efr_available || return 1
  _efr_read_prompt_file
  _efr_terminal_allows $_efr_paste 1.4.0
}

# Turns mode 5522 on (1) or off (0), when it is not so already. While it is on, the end
# string of ZLE's bracketed paste turns it off too: ZLE writes that string at each end
# of a line, also at Ctrl+C, and before a widget starts a program (edit-command-line,
# the fzf widgets), so no program that runs from the line gets the mode.
_efr_paste_mode() {
  (( $1 == _efr_paste_on )) && return 0
  _efr_paste_on=$1
  if (( $1 )); then
    print -rn -- $'\e[?5522h'
    [[ ${zle_bracketed_paste[2]-} == *$'\e[?5522l'* ]] ||
      zle_bracketed_paste[2]+=$'\e[?5522l'
  else
    print -rn -- $'\e[?5522l'
    (( ${+zle_bracketed_paste} )) &&
      zle_bracketed_paste[2]=${zle_bracketed_paste[2]//$'\e[?5522l'}
  fi
}

# Turns mode 5522 off at the end of a line, before a command runs and when the shell
# exits, so no program that runs gets the mode.
_efr_paste_end() {
  _efr_paste_prompt=0
  _efr_paste_mode 0
}

# Turns the paste off for the rest of this shell and shows the message $1: pastes on
# prompt lines are text again.
_efr_paste_stop() {
  _efr_paste_off=1
  _efr_paste_end
  zle -M -- $1
}

# The widget of `ESC ] 5522 ;`, the start of an OSC 5522 packet. It reads the rest of
# the packets with `read -k`, at most _efr_clip_event_max bytes and seconds, to the packet
# with the status DONE or an error. The first packet of a paste event has a password.
# Then `efr clip` reads the clipboard on the terminal itself, with the event in
# EFR_CLIP_EVENT: the environment, never the arguments, because the password is a
# secret. A packet with no password, such as a reply that came too late, goes to `efr
# clip --drain`, which reads the rest of the reply and drops it, so it never becomes
# typed text. efr answers `<kind>\0<text>\0`, then the keys that came during the read,
# which go back to the line (zle -U):
#
#   file    an image, or text over 16 KiB: the line gets `@<file> `
#   text    the line gets the text
#   error   a message, and nothing is added
#   failed  a read that failed: a message; the second one in this shell turns the
#           paste off
#   off     the terminal does not allow the read: a message, and the paste is off
#   wait    no reply in 3 s, so the terminal can ask the user to allow the read: the
#           message shows, and `efr clip --wait` waits for the reply with the same
#           event. It sends no second read, because the password works once. The
#           widget does not return between the two, so zle reads no byte of the reply.
#   none    Esc or Ctrl+C gave up the wait: the message goes, and nothing is added
#
# The drain answers an empty kind.
_efr_clip_event() {
  emulate -L zsh -o extended_glob
  local rest= c previous= packet out kind text typed= wait=--can-wait
  local -F deadline=$(( EPOCHREALTIME + _efr_clip_event_secs )) left
  integer event=0 ended=0
  while (( ${#rest} < _efr_clip_event_max )); do
    left=$(( deadline - EPOCHREALTIME ))
    (( left > 0 )) && read -k 1 -t $left c || break
    rest+=$c
    if [[ $c != $'\a' && ( $c != '\' || $previous != $'\e' ) ]]; then
      previous=$c
      continue
    fi
    previous=
    packet=${rest##*$'\e]5522;'}
    (( event )) || [[ $packet == *:pw=* ]] || break
    event=1
    if [[ $packet == type=read:status=(DONE|E[[:upper:]]##)[^[:upper:]]* ]]; then
      ended=1
      break
    fi
  done
  while :; do
    if (( ended )); then
      out=$(EFR_CLIP_EVENT=$'\e]5522;'$rest efr clip $wait --tty $TTY --shell $$ \
        2>/dev/null; print -n .)
    else
      out=$(efr clip --drain --tty $TTY 2>/dev/null; print -n .)
    fi
    out=${out%.}
    if [[ $out == *$'\0'*$'\0'* ]]; then
      kind=${out%%$'\0'*} out=${out#*$'\0'}
      text=${out%%$'\0'*} typed+=${out#*$'\0'}
    else
      kind=
    fi
    [[ $kind == wait && $wait == --can-wait ]] || break
    # zle shows a message only at a redraw, and the wait blocks the widget.
    zle -M -- $text
    zle -R
    wait=--wait
  done
  # An event that did not end in time, or a read with no answer, failed.
  (( event && ! (ended && $#kind) )) && kind=failed text=$_efr_clip_stopped
  # The row of the wait goes; a kind with a message shows its own. zle clears a
  # message only after a redraw.
  [[ $wait == --wait ]] && zle -R && zle -M -- ''
  case $kind in
    (file)
      [[ -z $LBUFFER || $LBUFFER == *[[:space:]] ]] || LBUFFER+=' '
      LBUFFER+="@$text "
      ;;
    (text) LBUFFER+=$text ;;
    (error) zle -M -- $text ;;
    (failed)
      if (( ++_efr_paste_failed >= 2 )); then
        _efr_paste_stop $_efr_clip_again
      else
        zle -M -- $text
      fi
      ;;
    (off) _efr_paste_stop $text ;;
  esac
  [[ -n $typed ]] && zle -U -- $typed
  return 0
}

# --- completion -------------------------------------------------------------------

# The arguments of `,mode`, `,model` and `,effort`: `default` and the names that efr
# accepts. Only the first argument completes.
_efr_complete_mode() {
  (( CURRENT == 2 )) || return 1
  compadd -- default manual cautious auto full
}

_efr_complete_model() {
  (( CURRENT == 2 )) || return 1
  _efr_load_model_names
  compadd -- default $_efr_model_names
}

# The efforts that the terminal's model takes, from the choices `efr settings` lists.
_efr_complete_effort() {
  (( CURRENT == 2 )) || return 1
  local -a reply efforts
  local line
  _efr_settings 2>/dev/null
  line=${(M)reply:#effort = *}
  [[ $line == *'; choices: '* ]] && efforts=(${(s:, :)${line##*; choices: }})
  compadd -- default $efforts
}

# The words of a `,`, `,new` or `,!` line: after `@` a file name, which attaches the
# file; each other word as zsh completes it with no rule of its own.
_efr_complete_prompt() {
  if compset -P '@'; then
    _files
  else
    _default
  fi
}

# The widget of Tab. With interactive_comments set (oh-my-zsh and prezto set it), the
# alias of `,` makes the rest of a prompt line a comment, and zsh would complete there
# with no words. On a prompt line the widget turns the option off for the completion,
# so the words go to _efr_complete_prompt as they do with the default options; then it
# runs the widget that Tab had before (_efr_tab_widget).
_efr_complete_word() {
  if [[ -o interactive_comments ]] && _efr_is_prompt_line $BUFFER; then
    setopt local_options no_interactive_comments
  fi
  zle ${_efr_tab_widget:-expand-or-complete}
}

# The widget of Ctrl+O. On an empty line at the start of a command it runs `,last`, the
# last turn of this terminal's conversation in full, as a line that the user typed.
# With text on the line, or in a line that goes on (PS2) or in vared, it runs the
# widget that Ctrl+O had before in this keymap (_efr_last_widgets).
_efr_last_key() {
  if [[ -z $BUFFER && $CONTEXT == start ]]; then
    BUFFER=',last'
    zle accept-line
    return
  fi
  local keymap=$KEYMAP
  if [[ $keymap == main ]]; then
    keymap=${${(z)"$(bindkey -lL main)"}[3]}
    [[ $keymap == viins ]] || keymap=emacs
  fi
  local widget=${_efr_last_widgets[$keymap]-}
  [[ -n $widget && $widget != undefined-key ]] && zle $widget
}

# Reads what `,model` takes with `efr models --names`, at most once a minute: the model
# ids, and with more than one account each model as account/model, such as b/gpt-6.1-sol.
_efr_load_model_names() {
  (( ${#_efr_model_names} && EPOCHSECONDS - _efr_model_names_at < 60 )) && return 0
  _efr_model_names=(${(f)"$(efr models --names 2>/dev/null)"})
  _efr_model_names_at=$EPOCHSECONDS
}

# Registers the completions once compinit has defined compdef. A plugin is often
# sourced before compinit runs, so precmd tries again until it can.
_efr_register_completion() {
  (( _efr_completion_ready || ! $+functions[compdef] )) && return 0
  compdef _efr_complete_mode ,mode
  compdef _efr_complete_model ,model
  compdef _efr_complete_effort ,effort
  compdef _efr_complete_prompt , ,new ,!
  _efr_completion_ready=1
}

# --- wiring -----------------------------------------------------------------------

# Calls the builtin accept-line through its dot name, which no plugin can rebind.
_efr_builtin_accept_line() {
  zle .accept-line
}

# Saves the accept-line that was there before, so _efr_accept_line can call it. A user
# widget (another plugin's) is aliased. The builtin is NOT aliased: an alias of a
# builtin has type "builtin", and plugins such as zsh-autosuggestions rebind every
# builtin widget to a wrapper that calls `zle .<name>`, which exists only for real
# builtins, so Enter would fail with "No such widget". A user widget that calls
# `zle .accept-line` is wrapped correctly. Re-sourcing must not wrap our own widget
# (that would recurse), but it repairs an alias left by an older version.
case ${widgets[_efr_orig_accept_line]-} in
  '')
    if [[ ${widgets[accept-line]} == user:* ]]; then
      zle -A accept-line _efr_orig_accept_line
    else
      zle -N _efr_orig_accept_line _efr_builtin_accept_line
    fi
    ;;
  builtin)
    zle -N _efr_orig_accept_line _efr_builtin_accept_line
    ;;
esac
zle -N accept-line _efr_accept_line
zle -N _efr_toggle_sticky
zle -N _efr_notice_wake
zle -N _efr_clip_event
zle -N _efr_complete_word
# The widget that Tab had, once: a re-source keeps it.
if [[ -z ${_efr_tab_widget-} ]]; then
  typeset -g _efr_tab_widget=${${(z)"$(bindkey -M emacs '^I')"}[2]}
  [[ -z $_efr_tab_widget || $_efr_tab_widget == _efr_complete_word ]] &&
    _efr_tab_widget=expand-or-complete
  bindkey -M emacs '^I' _efr_complete_word
  bindkey -M viins '^I' _efr_complete_word
fi
zle -N _efr_last_key
# The widgets that Ctrl+O had in the emacs and the viins keymap, once: a re-source
# keeps them. The vicmd keymap keeps its own Ctrl+O.
if (( ! ${+_efr_last_widgets} )); then
  typeset -gA _efr_last_widgets
  # A function of its own, so the loop leaves a `keymap` of the user alone.
  () {
    local keymap
    for keymap in emacs viins; do
      _efr_last_widgets[$keymap]=${${(z)"$(bindkey -M $keymap '^O')"}[2]}
      [[ $_efr_last_widgets[$keymap] == _efr_last_key ]] && _efr_last_widgets[$keymap]=
      bindkey -M $keymap '^O' _efr_last_key
    done
  }
fi
autoload -Uz add-zle-hook-widget
add-zle-hook-widget line-init _efr_line_init
add-zle-hook-widget line-pre-redraw _efr_warm_line
add-zle-hook-widget line-pre-redraw _efr_attach_colour
add-zle-hook-widget line-pre-redraw _efr_paste_line
add-zle-hook-widget line-finish _efr_paste_end
# Each alias ends in a comment marker; see the header. Recursion cannot happen: zsh does
# not expand an alias again inside its own expansion, so `,` reaches the function.
alias ,=', #' ,new=',new #' ,compact=',compact #'
alias ',!=,! #'
_efr_alias_sticky_word
# A shell that ran a version before PREDISPLAY still has its indicator in PROMPT.
[[ $PROMPT == "$_efr_old_prompt_indicator"* ]] && PROMPT=${PROMPT#"$_efr_old_prompt_indicator"}
# Ctrl+Space sends NUL (^@) in common terminals.
bindkey -M emacs '^@' _efr_toggle_sticky
bindkey -M viins '^@' _efr_toggle_sticky
# The start of an OSC 5522 packet, which zsh binds to nothing by default.
bindkey -M emacs $'\e]5522;' _efr_clip_event
bindkey -M viins $'\e]5522;' _efr_clip_event
bindkey -M vicmd $'\e]5522;' _efr_clip_event
add-zsh-hook precmd _efr_precmd
add-zsh-hook preexec _efr_preexec
add-zsh-hook zshexit _efr_paste_end
add-zsh-hook zshaddhistory _efr_add_history
_efr_register_completion
_efr_probe_background
_efr_clean_drafts

_efr_available || print -u2 -- "efr.plugin.zsh: efr is not on PATH; the , commands stay inactive until it is installed"
