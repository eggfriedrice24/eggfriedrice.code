# efr-cli

## Purpose

`efr`, the command-line relay to the daemon. The zsh plugin
(`shell/zsh/efr.plugin.zsh`) runs it for every `,` line; people run it for status,
history, login and settings. It parses arguments, calls the daemon over the Unix
socket through `efr_transport::client`, and prints. The daemon decides everything; `efr` keeps no
state and never writes the daemon's database or credentials.

| Command | Protocol | Notes |
|---|---|---|
| `efr send [--context-json <json>] [--last-command <text>] [--conversation <id>] [--mode <m>] [--model <id>] [--effort <e>] [--] [prompt]` | `prompt.send`, then `conversation.subscribe` after the prompt's `seq`, with `conversation.history` for the events that a cut snapshot leaves out; from the input row `turn.steer`, `prompt.send`, `turn.interrupt` and `prompt.withdraw` | follows the turn until it ends, and then each prompt queued from its input row; `--conversation` takes an id or the start of one, which it finds on the connection that sends the prompt (`history::resolve`, as `efr history` does: one read of the list, none for a whole id; a start that matches none or more than one sends nothing); the prompts of `EFR_QUEUED_PROMPTS` (one per line, from a paste of `,` lines) go behind it into its conversation, with the same handover: with the input row all at once, as Tab queues them, and the view follows each one; without the row each one when the turn before it ended; when efrd refuses one, it and those after it go into the row with the note `not queued: <message>`, and those that never went go back to the shell as `, ` lines (`draft.rs`); `efr new` does the same; a reply has no first line of its own: only when the result's `route` names a switch of the terminal's conversation does an event line come (`format/route.rs`), such as `↪ back to "fix the tests" in app (2 h ago)`; a pick-up names the mode of its turn when `EFR_SHOWN_MODE` names another one, `↪ picked up "fix the proxy test" in app (25 min ago) · runs as cautious · ,new starts fresh` (the mode in `text`; no mode part next to a fallback row), and in a narrow lane it drops the age, then the place, then ` starts fresh`, and last cuts the title in its middle at its words (LN8-Pickup); when `route.hint` names a git repository at home, one line says so, such as `⌂ ~/p/tool is a git repo but not a project: writes there ask you. efr project add ~/p/tool` (the sentence muted, the command in `code`; a path that is no plain shell word shows in full, in single quotes); typed by hand on a terminal, the context names efr's parent as its shell when that runs on the same terminal (`tty_nr` of `/proc/<ppid>/stat` against the device of stdin) |
| `efr send --steer [--context-json <json>] [--conversation <id>] [--] [text]` | `conversations.list` with `tty` to find the terminal's current conversation (the one of its last prompt; an older efrd ignores the filter, and the scan of the pages finds the newest row with the tty), `turn.steer` | `--conversation` takes an id or the start of one (`history::resolve`; a whole id needs no read of the list) and skips the lookup; a steer takes no turn settings |
| `efr new [--context-json <json>] [--last-command <text>] [--mode <m>] [--model <id>] [--effort <e>] [--] [prompt]` | `prompt.send` with `new_conversation` | the prompt is required (exit 2 without one); the plugin's bare `,new` sends nothing and makes the next `,` line run `efr new` |
| `efr settings [--mode <m>] [--model <id>] [--effort <e>]` | `models.list`; `admin.status` for `--mode auto` and `--mode full` | the mode, model and effort that a prompt with these values would use, one `key = value  # source; choices: ...` line each; a value the daemon would refuse exits 2 with the choices; `--mode auto` with a sandbox that is not available prints a warning on stderr with the reason (turns run as `cautious`); `--mode full` exits 2 with the daemon's text, and prints nothing on stdout, when the config does not allow full mode (`full mode is off; to turn it on, run efr config set permissions.allow_full true ...`) or efrd cannot run it (`full mode cannot run: efrd runs as root`), else it prints two lines on stderr: `full mode for this terminal: no sandbox, no questions` and `efr undo reverts the project and the files efr saw · ,mode default goes back`. A daemon that does not report full mode leaves the check to `permissions.allow_full` as `efr` reads the file; the daemon checks each prompt again. Only the flag checks and warns: `EFR_MODE=full` (the terminal's choice that the plugin hands over) does not |
| `efr models [--names]` | `models.list`, `admin.status` | the models by account, in the form that `,model` takes them (TM-Commands frame 2), in the order of `catalogs`, grouped by kind as `efr status` shows them: a head for each account, `work · Claude API · from the backend, fetched 5m ago` (the name bold, the rest muted; `anthropic` and `openai` name the default account of a provider; the kind in words as `efr status` names it; the label of `[accounts.labels]` after the kind, such as `b · ChatGPT plan · Home plan · ...`), then a row for each model: `*` (accent, bold) before the default, the id, the context window and the largest one that the config's list (`[openai] models` or `[anthropic] models`) can set (`272k (up to 872k)`), muted, and `efforts low medium high`, muted, with the model's default effort underlined in the text colour (LN7-Models; `no efforts` for a model of the catalog that takes none, `efforts unknown` and `· from [openai] models` for one that only the config adds); an account that `admin.status` lists without a login, or that `models.list` marks `signed_out`, keeps its head with `signed out` (warning), its rows muted; a muted last line, `* the default · underlined: the default effort · ,model work/claude-sonnet-5 picks one`; when this terminal has a `,model` pick (`EFR_TERMINAL_MODEL`, which the zsh plugin exports while the pick is set), each row gets a second mark column, `+` (accent, bold) before the model of the pick as `efr settings` finds it (`account/model` marks the row of that account, a bare id the first account that lists it), so a model that is both shows `*+`, and the legend is two rows: `* the default of config.toml · + this terminal (,model) · underlined: the default effort`, then `,model work/claude-sonnet-5 picks one · ,model default clears the choice` (LN7-Models; with no pick, TM-Commands 2 with its one row, T14); the id column is at least 17 cells and the window column at least 14, so the blocks line up; `--names` asks only `models.list` and prints only the ids, each once, for completion, then, when more than one account with a login lists models, each model as `account/model` (`b/gpt-6.1-sol`), the way `,model` names an account, and with the full id (`openai-api.work/gpt-6.1`) when another provider has the same account name; the example of the last line follows the same rule; a signed-out account gets none |
| `efr status` | `admin.status`, `models.list` | the design's rows (TM-Commands frame 1): a muted label in a column of 12 cells (wider for a longer label, such as `restart needed`), the value in `text`, and a colour only where something is wrong or needs care; three groups apart by a blank row. `efrd` (the version, the protocol, how long it is up and the socket, apart by ` · `), `config` (the path with `~`, `→` and the target of a link, `(absent)`), `config error` (error), `restart needed` and `config held` (warning); `accounts` (TM-Accounts 8, 9): one row for each provider and account, in the order in which efrd sends them: the order of `models.list`, then the providers that it does not name, grouped by kind (`efr_protocol::order_by_list` and `group_by_kind`: the kinds in the order in which they first come, and in a kind the account of new conversations first, then the default account of the kind, so a signed-out account stands inside its kind; `efr status` does not sort them again): the name that `,model` takes (none for the default account of a kind; the column goes when no account has a name), the kind in words (`Claude API`, `ChatGPT plan`, `OpenAI API`, `format::accounts::kind_words`), and `logged in` (success) with `token expires in 6d 6h` or the key's hint (`key sk-ant-…a1b2`, the cut in the mark of the locale), `refused 5m ago` (warning) for a key that its provider refused, `not checked since efrd started` (muted) for a key that efrd has not checked since it started (the daemon keeps refusals in memory only), `signed out` (warning) and the command that logs in again (code, `efr login anthropic --account personal`) for an account with no login, `not logged in` (muted), `active` (bold); under each account with a login its `limits`, 2 columns in: one row per window (`5-hour     92%  resets 14:20`, the window muted, the percent in `text` under 80 %, `warning` from 80 %, `error` at 100 % with `reached`; NO_COLOR bold from 80 %), then a reached limit that is no window (`requests  reached · resets 14:03`, `reached` in `error`); the reset as `14:20`, `Mon 09:00` within a week, else `Oct 14 12:00`, in the user's time zone; limits older than 5 minutes say `· 12m ago` on their first row; below 80 columns the token, the key, the login command and `active` go and the age gets its own row; `models`: where the list of each account came from (`work: from the backend, fetched 5m ago`, from `models.list`; an older daemon's one list); `sandbox`: `ready` (success) `· Landlock ABI 10 · bubblewrap 0.13.0 · network proxy` or `unavailable` (warning) with the reason and `auto runs as cautious`, then `sandbox fix`; the network is `proxy`, `none`, or `none (proxy self-test failed)`; with a ready sandbox `netview` (`yes`, `no (<reason>)`, `off (network.netview = false)`) and `bus filter` (`on`, or `off` with the reason); `scratch` (warning) when the scratch dirs use more than `efr_protocol::SCRATCH_WARNING_BYTES` (5 GiB) of disk: `12.4 GB in 37 dirs · biggest 8.1 GB: <dir>`, the biggest dir by its name in the scratch root (`scratch/` in the data dir that `efr paths` names), and only the total below 80 columns (no row from a daemon that reports no use); `full mode`: `allowed`, `off (permissions.allow_full is false)` or `refused (<why>)` (warning); `default mode full` (error) when `config.toml`, as `efr` reads it, makes full mode the default, with `efrd cannot run it, so a turn that names no mode runs as auto` when efrd refuses it. Times have two units at most and leave out a second unit of zero (`5m`, `2h 5m`). Says on stderr how to log in when the active provider is not logged in or its provider refused its key (an earlier daemon that names none: when no provider is logged in). A pipe gets the same rows with no colour |
| `efr history [conversation] [--limit n] [--cursor c] [--verbose] [--last] [--json]`, `efr history --list [--json]` | `conversations.list`, `conversation.history` | `--json` (not with `--verbose`) prints the daemon's answer for scripts, as it came, so a member of a newer efrd stays (`commands/history/json.rs`): with `--list` the answer of `conversations.list`; else the page of the conversation that the command shows, with `next_cursor`; with `--last` the events of its last turn, found as `--last` finds them (`last_turn`, generic over the form of an event), with no cursor; with no conversation an empty page; no read of `conversations.recent`, nothing painted, and the line that names a picked conversation on stderr; without a conversation, the newest conversation of this terminal (the first listed whose `tty` is the terminal on stdin), else the newest of all, after a dim line that says so (none for the terminal's own); `--list` lists the recent conversations with their ids (`format::conversations`); a conversation is its id or the start of it (4 characters or more); the lines of each turn show together, and the turns show in the order that they started, not in event order; a prompt that never started (taken back, cancelled or still waiting) shows where it was in the queue, after the turns whose prompts were queued before it, with its note (`withdrawn before it ran`); the look of TM-Commands frame 4: a head, `fix steer race in turn loop · app · 019a9b11 · 3 turns` (the title bold, the rest muted; the title, the place and the turns from `conversations.recent`, at most 50 rows; else `(no title)`, the start of the id and the turns that the page started), a blank row (none with `--last`), each prompt as `› <first line>  14:31` (the mark `accent`, the prompt bold, the time of its `prompt_queued` in the local zone muted, further lines at 2 columns), under it at 2 columns a muted line with the model as `,model` takes it, its effort and the mode (`work/claude-opus-5-5 high · cautious`; a provider with no account gives the model alone, or `openai/gpt-6.1-sol` when the settings of the turn say `many_accounts`) and on a terminal a blank row under it, the fallback note when `auto` ran as `cautious`, every other row of the turn at 2 columns, with no blank row between rows and one before prose (`Block::Row`), each call as the view's row at its end (`follow::Call::row`: its mark, its label, its time or its exit code, and the command row of a long command; no diff and no tail; each read on a row of its own; with `--verbose` the full form of the view (`format::full`, LN6-Full): the whole command wrapped under its text, the last output lines and the whole diff, and on a terminal a call that efr holds in full writes its file as the view does (`follow/call_files.rs`, with file links on, not over SSH); a call whose end the page does not hold gets the row that names it at the end of its turn, after a question with no answer, which shows as it asked), an approval as its two rows (`? allow network (github.com) for git push`, then `› allow`, `› allow always`, `› allow · phone` or `› no answer`, `follow::answered_rows`; with `--verbose` a long question wraps under its text), a question of the model as `?` and `›` rows (`format::card::question_answer`, also `› skipped`), a text of the model before a call as one dim note row (the whole note with `--verbose`) and a steer as `› <text>` at column 0, the lines of a patch of several files under its row, and the end lines of the view (`format::ending`: the stop reason, the end rows from the builder of the view, `changes::end_rows` (the changes row of a completed turn, with the names and the undo hint, also when no call of the turn is on the page; else the undo line, or for a turn that undo cannot take back the count of the changed files), the changes row as pieces and the rows under it muted; a turn that `efr undo` took back, whose newest `undo_applied` on the pages that the command read is an undo and not a redo, has no undo hint, `✓ done`, `■ interrupted` or `✗ failed` with the time from the turn's `turn_started`, the reason of a failed turn and its fix under it at 4 columns, each on its row, as the view writes them (`error::turn_failure`, `ending::failure_rows`, TM-Endings 21: `efr login anthropic` for an expired login of the provider of the turn); a turn whose account was out keeps the limit on that row, muted, `✗ failed  2m 10s  the ChatGPT plan reached its usage limit (resets 14:20)`, and not the offer, TM-Accounts 7), the line of a switch of model from `format::route::model_line` with ` · 14:40`, between the turns before the prompt of its turn with a blank row on each side and the counts of a compaction that came right after it, and without `--verbose` a muted last line, `efr history --verbose adds the whole commands, the output lines, the diffs and the tokens`; with `--verbose` the transcript ends with the done row, and the prompt theme sets the space above the next prompt; the sandbox's notes, exits, the reviewer's allow, refusal and pause lines, the away expiry, the freed space of cache deletes, each change of presence (`away (efr away)`, `away (no input for a while)`, `back (input)`), quarantine questions and turn-end reports show as dim lines; background jobs show as the view shows them (a call that starts a job ends with ` (background)`, then `job j3 started · ...`, a call that the user moved to the background with Ctrl+B shows `→ $ make deploy  moved to job j3 after 42s`, then `job j3 · $SCRATCH/jobs/j3.out`, and one line `your move covered: ...` for each exit that the answer to the move covered, each end of a job, a matched line, a notice that did not start a turn, a send that the sandbox refused and each port that efr forwards or not, with the URL as an OSC 8 link on a terminal, each as rows in the lane where its event stands in the log, inside the turn that ran then), and a turn that a job notice started shows one head row in the lane where a prompt would stand, once however many notices it took, `↪ job j1 (CPU monitor): a job notice started this turn (not your input)` (`format::jobs::wake_head`, LN7-Wake: the mark in `accent` and the rest muted, all in the error colour for a turn that failed; it names the jobs of all its notices and the title of the conversation from `conversations.recent`, and in a narrow lane it cuts the title first, then says `a job notice turn (not you)`), and a notice that rode in a prompt's turn shows the row of the facts of its source event (`format::jobs::riding_rows`), or from an efrd before v0.0.17, whose notice has no facts, `the model also reads a notice of job j3; it is not your input`; each compaction of the model's context shows at its place with the line that the turn showed (see "Context" below); `--verbose` adds the last lines of each job's output (the tail of its `job_ended`) and the text of each notice, indented and through `format::lines`, and the record of each exit (`exit_requested`: its line, targets with the backup fact, hosts, programs and counts with the reviewer's refusals, the size of a file tool's edit, the git code of a git line that runs outside when it made the exit yours only (`git code: ...`), never a user message or the edit itself) and how it was judged (`exit allowed by full mode` when full mode let it through with no review and no question; for the reviewer also its model, the step of its chain, its time, a verdict from the turn's cache, the models that it skipped and `asked again for a real reason` when it asked its model again), under the row of each shell call the needs that it declared (`needs: hosts github.com:22, network, view network`, `format::sandbox::needs_line`: each member with its words, no reason, through `format::one_line`; a view has no record, so only this line shows it), the thought rows (`▸ <title>  thought 4s`), the reasons of the reviewer under the row of its call at 4 columns, the tokens on the done row of a completed turn (`✓ done  4m 12s · ctx 46% · 88.2k in · 5.1k out`) and one muted line of tokens under an interrupted or failed turn (`18.2k in, 1.1k out, cache 91%, wrote 1.2k (1h)`, `format::usage_line`, numbers only), and the focus and the summary of each compaction as dim lines; the partial answer of an interrupted turn shows once: the completion of a text that an earlier event already printed prints nothing; `--limit` and `--cursor` page its events; `--last` shows only the last turn of the conversation: it reads pages of `--limit` events back from the newest (at most 50 pages) until it holds the `prompt_queued` of that turn (or the job notice that started it), and shows only that turn's events; its head ends `turn 4 of 4` (`last turn` when the page has no head), and on a terminal each answer is one row, `● <first words>… (12 rows)`, cut to the width; in a pipe the answer stays whole. `,last` of the zsh plugin, and Ctrl+O on an empty line, run `efr history --last -v` (LN6-Full), which leaves out the rows that only audit a call (the snapshots, the needs line and the record of an exit with its judge; `Transcript::audit`), as the last-* frames draw it; on a terminal each dim line of the transcript wraps at its words in the lane, each next row 2 columns in from its indent |
| `efr copy [conversation]` | `conversations.list` (no conversation named), `conversation.history` | the last answer of the conversation that `efr history` would show (LN7-Copy; `,copy` of the zsh plugin): the last `assistant_message_completed` of the last turn that has one, also after a turn that was stopped before its answer (`history::last_answer`, at most 50 pages back), with each citation mark as ` [n]` (`plain_marks`, the rule of the view), as plain text (`efr_render::plain_text`): no `●`, no `**`, no backticks and no rows of work; a list item keeps `- `. On a terminal one write to stdout: the text in one OSC 52 write (`ESC ] 52 ; c ; <base64> BEL`), then the muted row `copied the last answer (1.2 KB)` (the size of the plain text, `efr_stdx::text::byte_size`). A terminal that takes no such write gets a muted row on stderr, `efr: this terminal does not take clipboard writes (OSC 52); in tmux: set -g set-clipboard on`, exit 1: GNU screen (`STY`), the Linux console (`TERM=linux`), and tmux (`TMUX`) unless `tmux show-options -gqv set-clipboard` says `on` within 1 s (its default, `external`, takes no write of a program; `TermFacts::clipboard_writes`). Any other terminal gets the write, because efr cannot ask it. Off a terminal it prints the text and a newline. With no answer in the conversation, or no conversation, the muted row `efr: no answer to copy yet` on stderr, exit 1 (T4) |
| `efr diff [--turn <id>] [--conversation <id>] [--stat [--all]]` | `conversations.list` to find the conversation, `conversation.diff` (read scope); `conversation.history` for `--all` | what a turn changed in the files of its project, from the daemon's snapshots: by default the last turn of this terminal's conversation (the newest whose `tty` is the terminal on stdin), else of the newest conversation, with a dim line on stderr that says which; `--turn` asks for that turn and looks nothing up, `--conversation` takes an id or the start of one; on a terminal the diff is painted in the `diff.*` roles with the files' syntax colours, then a dim `… N more lines` for a diff the daemon cut and the line of the files, `3 files changed  +24 -7  src/a.rs, notes.md`; in a pipe stdout holds the daemon's diff alone (tabs and newlines kept, other control characters as stand-ins), for `git apply` or a pager; `--stat` starts with a table of the groups of the files (see "Groups of changed files" below) when a file is not code, then lists each file with its kind (in a column 9 wide), path and counts, then the totals, `3 files changed  +24 -4` in `text` with the counts in colour; `--stat --all` adds up every turn of the conversation that changed files, from the ends of its turns in its history (`conversation.history`, every page of 500 events, which efr reads one at a time and keeps only the ends of the turns that changed files and the undos of; past 1,000 pages a dim line on stderr says that only the turns of the newest 1,000 count), without a turn that `efr undo` took back (an `undo_applied` without a later redo): one entry per path with the lines of every turn, the kind of the turns when they agree, else `new` for a file that the first turn made and no later turn deleted, `deleted` for a file that the last turn deleted, `renamed` for a renamed file that later turns changed, and `changed` for the rest (a path is relative to the project of its turn, so the same path in two projects is one entry, and a file that one turn lists and another leaves out counts twice in `N files`), and a dim `2 turns of the newest conversation that changed files` on stderr; an ignored file such as `.env` shows in the list, and the daemon's diff has only a line `<path>: ignored file, content not shown` for it; a turn that changed nothing says so on stderr (exit 0); no conversation, an unknown turn or a conversation with no finished turn (`not_found`) is an error (exit 1) that names the turn |
| `efr undo [--turn <id>] [--conversation <id>] [--list] [--dry-run] [--yes] [--force] [--redo]` | `conversations.list` to find the conversation, `turn.undo` (operate scope) twice: a dry run, then the apply | takes back the file and ref changes of a turn, from efr's snapshots: by default the newest turn of this terminal's conversation that is not undone, else of the newest conversation, with a dim line on stderr that says which; `--turn` names the turn, `--conversation` takes an id or the start of one. It shows the preview first, one row per path (`restore`, `trash`, `delete`, `command`, `skip` and `not covered` with the reason, such as `skip b.txt (changed after the turn; --force overwrites it)`), one row per ref (`ref main 1a2b3c4 -> 5d6e7f8`) and the daemon's notes, then asks `undo? y = yes, n = no` (one key; Esc says no, Ctrl+C exits 130). The apply names the turn of the preview, and efrd checks each path again; then one line says what it did: `undone: 2 files restored, 1 file moved to ~/.local/share/efr/undo-trash/u-.../`. `--dry-run` stops after the preview, `--yes` needs no question, `--force` also overwrites a path that changed after the turn, `--redo` takes back the newest undo (`redo? y = yes, n = no`, `redone: ...`), and `--list` lists the turns (id, `undone` or `stopped`, `auto` or `full`, title) and changes nothing. A preview with nothing to do says `nothing to undo`. A preview whose rows act only with `--force` (changed after the turn, no record after the turn, a later turn not undone) fails without `--force`, before the question: `efr undo changed nothing: 1 path acts only with --force; efr undo --force acts on it` (exit 1). Without a terminal and without `--yes` it shows the preview, says `efr undo needs a terminal or --yes; nothing changed` and exits 2. A refusal of efrd (`conflict`, `busy`, `forbidden`) is an error (exit 1) with its message and, for a newer turn that is not undone or an undo that needs `--force`, a hint |
| `efr compact [--conversation <id>] [focus]` | `conversations.list` to find the conversation, `conversation.compact` (operate scope) | makes room in the model's context now: efrd writes a summary of the earlier turns and keeps the newest ones word for word; it never starts a turn. The focus (the words, else `EFR_PROMPT`; blank is none) says what the summary must keep. By default it compacts this terminal's conversation, else the newest one, with a dim line on stderr that says which; `--conversation` takes an id or the start of one. On a terminal a status row (`⠼ compacting context  4s`) shows while efrd works and goes before the result. Then one line says what came of it, as a turn shows a compaction: `context compacted (efr compact): 140k → 19k tokens · kept 3 turns · summary 3.2k`, muted on a terminal. A refusal of efrd (`conflict` while a turn runs or when nothing lies before the newest turns) is an error (exit 1) with its message. No conversation is an error (exit 1). Ctrl+C stops the wait, not the compaction (exit 130, with a note) |
| `efr context [conversation] [--model <id>] [--json]` | `conversations.list` to find the conversation, `conversation.context` (read scope) | what fills the model's context of a conversation (`format/context_report.rs`): the model, its window (with a note when efrd does not know it) and the point where it compacts; the provider's last count with the `ctx N%` gauge in its role's colour, else the reason why there is none; efrd's estimate of the next request without its prompt, with one row per part (`system`, `tools`, `summary`, `prompts`, `preambles`, `notices`, `answers`, `tool calls`, `tool outputs`, `pruned`), each with its count in the `muted` role; the five largest items with their turn and the label that `efr history` shows (`output of $ cargo test, turn 12`); the compactions and the newest one; the cache (`last turn 91%; conversation 83% read, 210k written (200k for 1h)`, the last turn only from 2,048 input tokens). It never prints the text of a message, and a label goes through `one_line`. On a terminal a line is cut to the width and the colours show only when it fits; in a pipe the lines are plain. By default it shows this terminal's conversation, else the newest one, with a dim line on stderr that says which; no conversation prints `no conversations yet`. `--model` counts for another model; `--json` prints the daemon's answer as it came |
| `efr resume [N, conversation or words] [--take]` | `conversations.search` (read scope) for the picker and a search; `conversations.recent` (read scope) for the list; `conversation.resume` (operate scope) with N or an id; `conversations.list` to match an id start; `conversation.history` for Ctrl-O | without an argument, on a terminal, the search picker of `picker.rs`: fzf below the command line (`--height=40%`, never full screen, its rows cleared when it ends), with the rows of `efr search --picker` for the empty query (the recent conversations, the current scope first). Its look is TM-Commands frame 6: the prompt `> ` with the count at the right end of its line (`--info=inline-right`, `--no-separator`), the muted key line `enter resumes · ctrl-o prints · ctrl-d deletes · esc closes` under it (fzf's header; the board draws it under the rows, which only fzf's footer of 0.63 and newer can do), then the rows. Each key runs `efr search --picker` and each move of the focus `efr search --preview`, the same efr (`current_exe`), on the context's terminal (`--tty`), in the context's directory; the preview is on the right from about 100 columns, else below. Enter resumes the row as N does, Ctrl-O prints the conversation as `efr history <id>` does and moves nothing, Ctrl-D asks on one line below the closed picker and deletes the row's conversation as `efr conversation delete` does (also its questions of a held or a busy conversation), then opens the picker again with the query that it had (fzf prints it first, `--print-query`) and new rows, Esc closes and changes nothing (exit 0), Ctrl+C exits 130 with no message, SIGTERM and SIGHUP end fzf first. The picker opens only when stdin and stdout are terminals, `TERM` is set and not `dumb`, the context names a terminal, `resume.picker` is not `list`, an `fzf` is in an absolute directory of `PATH`, `fzf --version` answers within 1 s with 0.46 or newer, the path of efr and the terminal's name are UTF-8 with no control character, `{` or `}`, and efrd announces `search`. Else, or when fzf fails, the list as before (`format/resume.rs`), with one muted line when the reason is one the user may not expect (`fzf 0.44.1 is older than 0.46, so efr shows the list`, an unsafe path, no version, `fzf ended with status 2`). The list: the ones of the scope of the working directory first, then the others, each part newest first, at most 10, each with its number at 3 columns, its title (`(no title)` without one), its place (the project's name, `⌂ home` outside every project, `~ home` in a locale that is not UTF-8, `removed project`), how long ago it was active, its prompt turns and a muted mark (`this terminal`, `open in /dev/pts/4`), with three blanks after the title and the place and two after the rest (TM-Scope frame 11), then the muted line `,resume N continues one here` (`efr resume N` when the plugin did not run it). On a terminal the titles are cut so a row fits; in a pipe nothing is cut or coloured. The words come from the arguments, else from `EFR_RESUME_WORDS`. One or two digits are N in the list that efrd computes then; a whole id, or at least 4 characters of hex digits and `-` that start exactly one id, is that conversation (two or more matches are exit 2 with the matches); any other words are a search: the picker opens with them as its query (in fzf's environment as `FZF_DEFAULT_OPTS=--query=...`, never in its arguments), and without the picker the plain list of `efr search` prints (at most 10 rows, `,resume <id> continues one here`). The terminal, its shell and the directory come from `EFR_CONTEXT`, else from the process; without a terminal a resume is exit 2. The line after it names the title (TM-Scope frame 19: the mark `accent`, the sentence `text`, the rest `muted`): `↪ resumed "fix the tests" (app, 2 h ago)`, with `; it continues at your next prompt in ~/p/app` (`at home`) when the directory is in another scope, or `↪ "fix the tests" is this terminal's app conversation` (`home conversation`) when the terminal held it. When another open terminal holds it, efr asks on one line, `"why is the build slow" is open in /dev/pts/4. Move it here? [y/N]` (`y` moves it with a new command and `take`; `n`, Enter and Esc move nothing); in a pipe it exits 1 with the hint `efr resume --take N moves it`. `--take` moves the conversation of N or an id with no question; without words it is a usage error. An efrd from before says `efrd is older than this efr; restart it: systemctl --user restart efrd` |
| `efr conversation delete <id> [--yes] [--force]` | `conversations.list` to match an id start and find the title; `conversation.delete` (terminal scope) | deletes a conversation and everything that efr keeps of it (`commands/conversation.rs`, the lines in `format/delete.rs`). On a terminal efr asks first, `Delete "why is the build slow"? Nothing takes a delete back. [y/N]` (`y` deletes; `n`, Enter and Esc delete nothing, `nothing was deleted`); `--yes` asks nothing, and without a terminal efr deletes only with `--yes` (else exit 2, `efr conversation delete needs a terminal or --yes; nothing was deleted`). When efrd answers `held`, efr asks `"..." is open in /dev/pts/4. Delete it there too? [y/N]` and sends a new command with `force`; when it is `busy` with `{"busy": "turn"}`, it asks `A turn runs in "...". Stop it and delete? [y/N]` and sends a new command with `stop`; in a pipe both fail with the hint `--force`, which sends both from the start. An undo that runs is an error with no question. The muted line after it: `deleted "..."`, with `; efrd stopped its background job` (or `its N background jobs`), and one line on stderr for each path that an older efrd could not remove (efrd now removes the files after its answer, and its log names a path that stays). An efrd from before says to restart it |
| `efr search [--limit N] [--json] [--] <words>...` | `conversations.search` (read scope; efrd answers a user-side peer only) | the conversations whose titles or text match the words, best first (`format/search.rs`): efrd searches the titles, the prompts, the answers and the commands that the agent ran, never the output of a command, with the secrets that it recognises replaced. Each row has the cells of the list of `efr resume` (title, scope, age, turns, holder) and the shortest start of the id that no other conversation shares, which `efr resume` takes; a muted line under it holds the best match, with the matching words in the `accent` role. At most 10 rows (`--limit`, 200 at most), then a muted line when efrd still indexes old conversations (`indexing: 40%`) or stopped early (`partial: time cap`), and `efr resume <id> continues one here` (`,resume <id>` from the plugin). On a terminal the titles and the matches are cut so a row fits; in a pipe nothing is cut or coloured. `--json` prints the daemon's answer as it came, with the measures of the search (`stats`). No words is a usage error (exit 2) whose hint names `,resume`; a query of more than 256 characters or 16 words is one too, before any call. Words on the command line show in the process list, so the help names `,resume <words>`, which keeps them out of it |
| `efr search --picker --tty <tty>`, `efr search --preview <id> --tty <tty>` (hidden) | `conversations.search` with `limit` 50, `conversation.search` | the two commands that the picker of `,resume` runs in fzf, on each key and each move of the focus. The query comes from `FZF_QUERY`, never from an argument. `--picker` waits 50 ms on the clock (a key in that time makes fzf end it first), then prints a header line (an empty id, a tab, the muted key line, and a muted note: `indexing: 40%`, `partial: time cap`, `efrd does not answer`, or the error without the query) and one row per conversation: the id, a tab, then the title (at most 48 columns), the place, the age, the turns, the holder and the snippet, in the columns of the list of `,resume`, each row at most 640 bytes with its colours, so a list of 50 stays within 32 KiB. `--preview` waits 30 ms, then prints the title and each match under a muted line with its kind and age, cut to `FZF_PREVIEW_COLUMNS` (80 without it); an empty id prints nothing. Both write nothing to stderr: no log, no config warning, no error message (a failure is the note, a busy efrd an empty list), and both exit 0 |
| `efr away [--conversation <id>]` | `conversations.list` to find the conversation, `presence.set` (operate scope) | tells efr that the user is away from a conversation: the reviewer of `auto` still decides most actions, but a question for the user then waits only `presence.away_wait_secs`, and its call does not run. The next input of the user in the conversation ends it, so there is no command to come back. By default it sets this terminal's conversation, else the newest one, with a dim line on stderr that says which; `--conversation` takes an id or the start of one. One muted line says what changed and how long a question waits, from the `[presence]` table of the `config.toml` that `efr` reads: `away: a question now waits 5 minutes, then its call does not run; your next input here ends this` (`away already:` when it was away). No conversation is an error (exit 1) |
| `efr warm [--tty <tty>] [--new]` (hidden) | `provider.warm` (operate scope) | makes the connection of this terminal's next prompt ready: efrd opens or checks the provider's connection and refreshes a login token that ends soon, and runs no model. It sends the terminal (`--tty`, else the one on stdin), the working directory and the model of `EFR_MODEL` (with its provider when it has the form `provider/model`), never any text of the prompt; `--new` says that the next prompt starts a new conversation. The zsh plugin starts it in the background once for each prompt line while the user types it, unless `EFR_WARM=0` is set. It writes nothing; a failure, such as no daemon, only sets the exit code |
| `efr notice <conversation>:<first>-<last>...` (hidden) | `conversation.history`, `conversations.recent` (read scope) | writes the rows of a job notice turn or of a job event above a waiting prompt (ADR 0032, LN7-Wake): the zsh plugin runs it once for the marked lines of the notice file that follow one another (`view:<conversation>:<first seq>-<last seq>`, a tab, a tab, then the plain text), each mark an argument, stdin from `/dev/null`, stdout on the terminal (`commands/history/notice.rs`). It writes only when stdout is a terminal, so the rows have its width, colours and glyphs. For each mark it reads the events of the range and 20 more from the newest (at most 500), then, while the events do not reach the first one of the range, the page before them from the cursor, at most 3 reads; the range of a turn keeps only the events of that turn. The rows come from the transcript of `efr history` (`history::notice_rows`): the row of a job event, or the head row of the turn (`format::jobs::wake_head`, with the title from `conversations.recent`), its work, its answer rendered and cut between its lines to the room of a held text (`fold::Talk::room` of the screen, `fold::cut_at_block`) with `… 5 more rows · ,last shows all` for the rest, a blank row and its end rows, then one blank row. No model row. All rows go out in one write, or none: off a terminal, for a mark that is not one, a failed read, a range that the reads do not reach, or after 1 s in all, it writes nothing, no error either, and exits 1, and the plugin prints the plain text of the lines. It reads no key and no stdin |
| `efr jobs [list] [--all] [--conversation <id>]`, `efr jobs stop <id> [--conversation <id>]` | `conversations.list` to find the conversation, `jobs.list` (read scope) or `jobs.stop` (operate scope), then `conversation.history` (the newest page) for the facts of the jobs' ends | the background jobs of this terminal's conversation, else of the newest one, with a dim line on stderr that says which; `--conversation` takes an id or the start of one, and `--all` lists the jobs of every conversation with the conversation's title first. The look of TM-Commands frame 3: a muted head, `job  state  when  output  command` (`conversation` first with `--all`), then one row per job, newest first, in columns: `j3   running         ends in 52m 3s    1.2 MB  npm run dev  (port 5173)`, with `ended 2m ago` for a job that ended (the column of the time is at least 16 cells, so the output column stays still), its state (`exit 101` in `error`, `running` in `success`, `stopped by you`, `timed out`, `stopped (efrd restarted)` and the rest `muted`; `failed` in `error`, a stop by the surface guard in `warning` with what it found, `stopped (git settings)`, `stopped (~/.config/autostart)`, or `stopped (a protected change)` when the page holds no end of the job), the size of its output (one decimal under 10 of its unit: `2.0 KB`, `14 KB`), the first line of its command cut to 60 columns, then muted marks: the ports that efr forwards for a running job (`(port 5173)`, `(ports 8765, 5173)`, from `JobInfo::forwards`), `(moved by you)` for a job that the user moved from a running call with Ctrl+B (`JobInfo::moved_from`), its cgroup; a mark that needs care in `warning`: `(waits for input; efr jobs stop ends it)` and `(its processes may still run)` when its `job_ended` named survivors or a lost launcher. Without `--all`, a muted last line after a blank row: `efr jobs stop j3 · efr jobs --all lists every conversation` (the stop part names the newest running job). `efr jobs stop j3` waits until efrd ended the job, then prints the row of its end, as the view shows it, and the last 10 lines of its output, each after `  │ `. An unknown job is efrd's `not_found` (exit 1); a word that is not a job id is a usage error (exit 2). Every command and every line of output goes through `format::lines` or `format::one_line` |
| `efr shell [conversation]` | `conversations.list` to find the conversation (as `efr jobs` does), `shell.status` (read scope), then on a terminal `conversation.subscribe` with `answers_input`, `input.respond`, `shell.interrupt` and `call.background` (terminal scope) | the command that a shell call left running in the hidden shell, which takes no other call until it ends: `the hidden shell is free`, else one line, such as `the hidden shell runs: rsync -a ... (for 4m 10s; you approved it)`, and the row that it waits at. While a call of a running turn runs in the hidden shell (`shell.status` answers `call`), one line names it, `the hidden shell runs a call of the turn: read x (for 4m 10s); answer it in its turn view`, and efr ends with no key read and no request for it. On a terminal it stays inline until the command ends: Enter answers the wait with the call's id (hidden for a hidden wait, not shown for a visible wait that looks secret, shown for a plain question; a command in the sandbox gets no answer that may be a secret), Ctrl+C sends `shell.interrupt`, a second Ctrl+C asks `close the hidden shell? [y/n]` and `y` sends it with `close`, Ctrl+B while the command waits for nothing sends `call.background` with its call id (OQS16: a command in the sandbox moves at once, one outside it after the question `move this command to the background? [y/n]` with the preview's token), and `efr shell` ends with `<command> moved to the background as job j2; efr jobs shows it`; Esc leaves the command as it is. The key reader stops on every way out, also an error, SIGTERM and SIGHUP, and throws away what is still unread. Without a terminal on stdin it shows the command and ends, and it refuses to read a password (exit 2). The plugin's `,shell` runs it, also in sticky mode |
| `efr sandbox check` | `admin.sandbox_check` | the daemon runs its sandbox probe now; one line per check (`ok`, `warn`, `fail` with its fix, `skip`), the warnings, the launch cost, then `netview yes`, `netview no (...)` or `netview off (network.netview = false)`, `network proxy`, `network none` or `network none (proxy self-test failed)`, `bus filter on` or `bus filter off (<reason>)` as in `efr status`, and `auto: ready`, or `auto: unavailable: <reason>`; exit 1 when it is unavailable |
| `efr sandbox explain PATH` | `sandbox.explain` (read scope) | whether a contained command can read and write PATH (relative to the current directory, which also picks the project), and why: `read yes`, `write no: a shell startup file (floor); a write goes to the reviewer when a message of yours names the file, and efr copies the file first, so efr undo reverts it; else you decide; a write is a persistence exit`; `, user only` follows the exit only for a kind that only the user approves and whose reason names no reviewer, such as a synced write |
| `efr sandbox allow` | `admin.status` when the daemon runs | the always-allow rules of `config.toml` (`[[sandbox.allow]]`, phase E), read from the file as the daemon reads it: one row per rule, `sandbox.allow[0]  write under ~/notes`, and `; disabled: <reason>` for a rule that efrd disabled because it no longer passes a floor check (from the sandbox warnings of `admin.status`); `no always rules in <path>` when there is none. Without a daemon, or when the daemon reads another file, a dim note on stderr says that efr cannot say which rules are disabled. A file with an error exits 1 with its place |
| `efr sandbox allow add [--yes] host HOST[:PORT]`, `... write DIR [--project DIR]`, `... socket PATH` | `admin.config_reload`, then `admin.status` | adds one always rule at the end of `[[sandbox.allow]]` through `efr-config`'s writer (`Edit::add_table_entry`), which keeps comments and layout. A host without a port gets 443; a relative path joins the current directory, and `.` and `..` parts go away before efr writes it. It shows the rule in words and asks `add sandbox.allow: <rule>? y/n` with one key, as `remove` does; `--yes` adds it with no question. A rule that the file has already prints `sandbox.allow[N] is this rule already: <rule>` and changes nothing. After the write: `<path>: added sandbox.allow[N]: <rule>`, then a reload, and when efrd disables the new rule, a line on stderr with efrd's reason and the `remove` command. No terminal and no `--yes`, or a port that is no number, exits 2 and changes nothing |
| `efr sandbox allow remove N` | `admin.config_reload` | shows rule N in words and asks `remove sandbox.allow[N]: <rule>? y/n` with one key (Esc says no, Ctrl+C exits 130); `y` removes it through `efr-config`'s writer (`Edit::remove_table_entry`), which keeps comments and layout and writes the file behind a link, and only when entry N still holds that rule when it writes; then a reload, as after `efr config set`. A number that the file does not have, or no terminal on stdin, exits 2 and changes nothing; a rule that changed after the question exits 1. The settings tool cannot write `sandbox.allow` |
| `efr login openai [--account NAME]` | `admin.login_openai` (stream) | prints the authorize URL, opens it only when `EFR_OPEN_BROWSER` is on, waits for completion; `--account NAME` logs in to one more ChatGPT account, `openai-subscription.<NAME>`, with a new sign-in in the browser |
| `efr login openai-api [--from-env] [--no-check]`, `efr login anthropic [--from-env] [--no-check]` (also `anthropic-api`) | `admin.login_api_key` | the key comes from a prompt that does not show it when stdin is a terminal, else from stdin (at most 4096 bytes), or with `--from-env` from `OPENAI_API_KEY` or `ANTHROPIC_API_KEY` of this process; never from an argument. It is trimmed and goes to the daemon as `SecretText`. `checking the key...` on stderr while the daemon checks it, unless `--no-check`; then `logged in to <provider> with key <hint>` (`(not checked)` without the check). For `openai-api`, one line says that OpenAI bills the API key per token, apart from a ChatGPT plan. When the provider is not the one of new conversations, a line says that `efr models` now lists its models and a turn on a model that only it lists goes to it, and how to make it the provider of new conversations (`efr config set model.provider <id>`, with no restart). `--account NAME` stores the key as one more account of the provider, `<provider>.<NAME>` (such as `anthropic-api.work`), which runs at once; the hint then says that a model that the default account lists too goes to the provider of new conversations first. An unset variable, an empty key or more than a key on stdin exits 2 before any connection; a refused key exits 1 with the server's message; a check that got no answer exits 1 with a hint for `--no-check` |
| `efr logout <provider> [--account NAME]` | `admin.logout` | `openai` (or `openai-subscription`), `openai-api` or `anthropic` (or `anthropic-api`), with `--account` for one more account of it; says that a key stays valid at its provider and where to revoke it, or that the provider was not logged in. A logout of the provider of new conversations gets a warning on stderr: the provider stays configured, so its turns fail until a new login, with the login command |
| `efr config show` | `admin.status` when the daemon runs | every key of `config.toml` with its value and source, then what `efr` uses (the theme, and for `auto` the background that chose it, the code theme, colour, roots), then the file the daemon reads, its reload error and `restart_needed`, with a warning when the daemon reads another file; as TOML |
| `efr config check [path]` | none, else `models.list` | the file checked with the daemon's schema, the theme names, the theme file of `render.palette` and its code theme; an error names its line, column and key; exit 0 or 1. When the daemon runs, a `context_window` of `[openai] models` (or of `[anthropic] models` for `anthropic-api`) above the largest window of its model gets a note: efrd uses the largest one. A `[model] name` of another company than `[model] provider` (`efr_config::ForeignModel`) gets a warning with the fix; the exit stays 0, because the file is valid and only its turns fail |
| `efr config edit` | `admin.config_reload` | creates a missing file from the commented example (never through a link to nothing), runs `$VISUAL`, else `$EDITOR`, else `vi` (through `sh`, so an editor with arguments works) on the file behind a link when `config.toml` is one, so an editor that saves by replacing the file keeps the link, checks the file, offers to edit again on an error when stdin is a terminal, then asks the daemon to reload |
| `efr config set <key> <value>`, `efr config unset <key>` | `admin.config_reload` | one scalar or list key through `efr-config`'s writer: comments and layout stay, a link stays and its target is written, a value the daemon would refuse is never written; then a reload. `efr config set model.provider openai-api` also says that OpenAI bills the API key per token |
| `efr config schema` | none | the JSON schema of `config.toml` |
| `efr config reload` | `admin.config_reload`; `admin.status` when the daemon did not apply the file and its error names no key and no place | applied, or the file's error (exit 1), and the keys that wait for a restart, then each warning of the reload as a dim line (`warning: sandbox.allow[0] is disabled: ...`; a foreign `[model] name`, an always rule that a floor disables, a bus filter that the reload turned off), also after `set`, `unset`, `edit` and `efr sandbox allow remove`; a valid file that efrd holds because it loosens permissions while or after full mode ran says `the change is held; the old settings and projects stay:` and efrd's reason (the hold can keep `projects.toml` too, so the line names no file) (exit 1). The status tells a held file (`held`, no reload error) from a file with an error |
| `efr project list` | `projects.list` | one line per registered project: its name (`-` for none) and its root; when a project has an icon, a column of 2 cells before the names: the icon, or blanks (TM-Scope 30); with none, the registry file and how to add one |
| `efr project add [PATH] [--name NAME]` | `admin.project_add` | registers PATH (relative to the current directory; the daemon resolves links), or without PATH the git work tree that holds the current directory, else the directory, which may not be the home directory or `/`; the daemon writes `projects.toml` with its comments and reloads; a reload that fails is a warning on stderr, because the file is written; a project that efrd holds because a full turn runs prints efrd's sentence of the hold after `efr:` (the error names no key and no place, and `admin.status` says `held`), and the same goes for `rename`, `icon` and `remove` |
| `efr project rename NAME [PATH]` | `admin.project_rename` | gives the project with the root PATH (relative to the current directory; the daemon also tries it with links resolved) the name NAME, or without PATH the project of the git work tree that holds the current directory, else of the directory; NAME is any text that is not empty or only blanks, else a usage error; the daemon keeps the project's id, its place and the file's comments, and reloads, which writes the projects file of the prompt corner; the line is `renamed the project NAME  ROOT` (TM-Scope 21, as for `add`); a project that has the name already stays as it is; a root that no project has exits 1 and names `efr project list` |
| `efr project icon ICON [PATH]`, `efr project icon --clear [PATH]` | `admin.project_icon` | gives the project an icon, which the prompt corner shows in place of its name, or takes it away; PATH as for `rename` (with `--clear`, the one word after it is the PATH; an ICON and a PATH with `--clear` is a usage error); the daemon checks the icon (`efr_scope::check_icon`: one emoji or symbol of 1 or 2 columns; no joined emoji, flag, skin tone, variation selector or control character) and a refusal prints its reason after `efr:` with the icon as typed, exit 1 (TM-Scope 29); the line is `set the icon of the project NAME to ICON  ROOT` or `removed the icon of the project NAME  ROOT`; the same icon again, or a clear without an icon, changes nothing |
| `efr project remove PATH` | `admin.project_remove` | takes the project with that root out, the same way; a root that no project has exits 1 |
| `efr device add [--name NAME] [--invert]` | `device.pair_start` (admin scope), then `device.pair_confirm` | pairs a phone with efrd over Tailscale (`commands/device.rs`); it needs a terminal for its question and opens no pairing in a pipe (exit 2); prints the QR code of the `started` item inline, below the command line, as text in half blocks with a quiet zone of 4 modules (`commands/device/qr.rs`, level M, about 55 columns; no colour: a lit module shows in the terminal's foreground, so the code reads dark on light on a dark terminal; `--invert` lights the other modules for a light terminal), then when the token expires; a window that is narrower than the code gets a note; the token shows only in the code; on `pending` it prints the phone's name (with the given `--name` beside it), its Tailscale node and user, its system when Tailscale knows it, and the key's fingerprint, each on one line with control characters made visible, and asks `Pair this phone? [y/N]`: `y` sends `accept: true`, `n`, Enter or Esc sends `accept: false`; the end of the pairing while the question is open (an expiry) ends the question; `paired` prints the start of the new device id with the revoke command; a no prints `nothing was paired` on stderr and exits 0; `expired` and `attempts` exit 1; Ctrl+C drops the request, which ends the pairing and spends nothing more (exit 130); a refusal with `remote` in its data (`off`, `not_listening`) gets a hint: the `efr config set remote.enabled true` and restart, or `tailscale status` |
| `efr device list [--json]` | `device.list` (admin scope) | one row per device, the oldest first: the first 8 characters of its id, its name, `push on` (muted) when efrd has its push token, its Tailscale node StableID, `paired <age>`, then `seen <age>`, `never connected` or `revoked <age>`; with none, how to pair one; `--json` prints the answer as it came |
| `efr device revoke ID` | `device.list` to match an id start and find the name, `device.revoke` (admin scope) | takes a whole id, or a start of at least 4 characters that matches exactly one device (two or more exit 2, none exits 1); prints the name, the short id and the time of the revoke; a second revoke prints the time of the first; efrd closes the device's open connections |
| `efr push test` | `admin.push_test` (admin scope) | sends a test notice to each phone that has push on, through the Expo push service (`commands/push.rs`, TM-Commands 0.0.13); efrd answers after the receipts, in about 14 s; one line for each phone, its name padded to the longest, then `sent`, `sent to Expo, no receipt yet`, `not sent: <code>.` with the hint of a known code (`DeviceNotRegistered`, `InvalidCredentials`, `UNAUTHORIZED`, `MessageRateExceeded`, `TOO_MANY_REQUESTS`) or `not sent: no answer from exp.host.`; with no phone, the one muted line `no paired phone has push on` |
| `efr paths [--json]` | `admin.status` when the daemon runs | each root with its source (`EFR_<ROOT>_DIR`, `EFR_HOME`, XDG, `/run/user`) and whether it exists, `config.toml`, the database, `secrets/` and the socket; then the daemon's roots, with a warning on stderr for each one that differs; a daemon with the sandbox adds the launcher's copy (with its source and whether its SHA-256 matches), bubblewrap and its version, and the sandbox's state and runtime directories |

`efr project` goes through the daemon, because `efr-scope` owns `projects.toml` and the
CLI may not depend on it; without a daemon it exits 3 like the other daemon commands.

A command that finds an error in a config file prints it and exits 1. Without a
daemon, the commands that change the file say that it reads the file when it starts.

The zsh plugin runs a bare `efr send`, `efr send --steer`, `efr new` or `efr compact`
(and `efr away` for `,away`, `efr context` with the words of `,context` and `efr copy`
with the words of `,copy`, which hand nothing over, and `efr resume` with the options of `,resume`, which hands over only
`EFR_CONTEXT` and its other words in `EFR_RESUME_WORDS`)
and hands the shell context, the last command line, the recent command lines and the
prompt over in the environment: `EFR_CONTEXT`, `EFR_LAST_COMMAND`,
`EFR_RECENT_COMMANDS` and `EFR_PROMPT`, and for a paste of `,` lines the prompts to
queue behind it in `EFR_QUEUED_PROMPTS`. For `efr compact`, `EFR_PROMPT` holds the
focus, and the plugin hands over no last command, no recent commands and no turn
settings. Any local user can read a command
line in `/proc/<pid>/cmdline`; `/proc/<pid>/environ` is readable only by the user's
own processes. `--context-json`, `--last-command` and the prompt words do the same by
hand, and each wins over its variable; the recent commands have no argument. The
variables reach no child process (`efr`
starts only `xdg-open`, through `efr_stdx::process::command`, which removes them) and
no log: `LastCommand` and `efr_stdx::env::Env` show them in `Debug` by length only.
The plugin also sets `EFR_DRAFT_FILE`, where `efr send` and `efr new` put the text that
is still in the input row when they end (`draft.rs`, below), and `EFR_MODE_FILE`, where
`efr` puts the mode that the terminal takes from its conversation (`mode_file.rs`):
`efr send` and `efr new` after a turn that ran in the conversation's mode because its
prompt named no mode (never `full`; nothing after a turn that fell back), and `efr
resume` after a resume of a conversation with a mode (also `full`). It sets
`EFR_SHOWN_MODE` to the mode that the corner shows: the `↪` row of a pick-up names
the mode of the turn only when it is another one (`mode_file::runs_as`, LN8-Pickup).

Turn settings: `efr send` and `efr new` ask for a permission mode, a model and a
reasoning effort with `--mode`, `--model` and `--effort`, else with `EFR_MODE`,
`EFR_MODEL` and `EFR_EFFORT`, in which the plugin hands over the terminal's choice.
The plugin does not take `full` from an `EFR_MODE` that it inherits when it loads:
only the `,mode full` path makes a terminal full, which `,resume` of a full
conversation also runs. `efr send` with `EFR_MODE=full` in a script
still asks for full mode for that prompt, and efrd checks the gate. A
flag wins over its variable, and an empty variable counts as unset. Each value left
out is not sent, and the daemon's config decides it when the turn starts
(`prompt.send` `params.settings`); a mode left out runs in the mode of the
conversation, at most `auto`, when a prompt of the plugin picked one. The mode
`default` (`--mode default`, `EFR_MODE=default`) sends `default_mode`: the mode of the
config. From the plugin it also ends the mode of the conversation; `efr send --mode`
is for one prompt and never sets or ends it. The CLI checks only the mode's name, before it
connects (exit 2 with the choices); the daemon checks the model and the effort against
its model list. `efr send --steer` takes no settings, because a running turn keeps its
own, and it ignores the variables. `efr settings` shows what a prompt would get: the
model list and the default model come from the daemon (`models.list`), the default
mode and effort from `config.toml` as `efr` reads it, so they match the daemon's when
both read the same config root. Each line names its source: a flag, a variable, the
file's path, `default`, `the daemon's default`, the model's default effort, or none
sent (the backend chooses). A model whose efforts `models.list` leaves empty takes any
effort.

The last command travels as `prompt.send` `params.last_command`, never inside the
context: the daemon gives it to the turn's preamble and records it in no event. The
recent commands travel the same way, as `params.recent_commands` (and in the `queue`
of a late steer from the input row). `EFR_RECENT_COMMANDS` is a JSON array, oldest
first, of `command`, `status`, `cwd`, `ended` (Unix seconds) and `duration_ms`
(`commands/send/recent.rs`); `efr` reads the newest 10, and a value that does not
parse sends the prompt without them. The
context is decoded as a `ShellContext`, so a `last_command` member that a caller puts
there is dropped. Without a context (typed by hand), the context is the working
directory and the terminal on stdin, and the connection's origin is `cli` instead of
`shell`.

Replies:

- The parts of the lanes (r016, `format.rs`), which the rows of a turn use: the
  columns `LANE` (2), `DETAIL` (4) and `COMMAND` (6); `row_room`, the width of the
  window up to 100, less 1; `lane_options`, the options of the rows of work (the width
  less the lane); `lane_room`, the room of a cut row of work after the lane, and
  `lane_fit`, the widest row of work that stays whole (a row that fits the window, at
  most 100 columns); `cut` with the `more` glyph of the locale, `cut_words` (after the
  last whole word), `cut_middle` (the start, the mark, the last 18 columns),
  `cut_pieces` and `cut_pieces_at_words` (a cut piece always ends with the mark, also
  when it fills the room and text follows it); `wrap_words`, a greedy word wrap with a
  hang and a row limit; `lane_rows`, the rows under a row at their column; `tilde_in`,
  a path below home with `~`; and `Piece`, the table of the depths: the tone of each
  piece of a row (`Tone::DimItalic` for a purpose, a lane note and the title of a
  thought).
- The lane (T3 of r016, `follow/view.rs`: `options_of` and `laned`). On a terminal
  the work of a turn stands 2 columns in, dim: the rows of the calls, the notes, the
  verdicts, the `⇄` and `↪` start lines, the chips, the sandbox trace, the compaction
  line, the wait rows, the job rows and the end rows. The view renders them in the
  options of the lane and puts 2 spaces before each row. In a call block the diff rows
  and the output lines stand at column 4 and the command row at column 6. The answer,
  a steer, a question card and the answer line of a question stay at column 0. One
  blank row stands under the prompt line (`Spacing::under_prompt`, also after a
  queued prompt), and none after the done row: the prompt theme of the shell sets
  the space above the next prompt. A row of work that does not fit the
  window (at most 100 columns) is cut at `lane_room`, so a cut row ends 1 column
  before the window or at column 99: a label or a command after its last whole word,
  an output line, a verdict and a note at a character, with `…`. The body of a call
  row goes first, so its mark and its end stay. Off a terminal (a pipe) no lane
  stands and nothing is cut (D18).
- The frame of a turn (`DECISIONS.md` of the terminal look, `follow/view/ending.rs`,
  `format/route.rs`, `format/ending.rs`). A reply has no first line: the prompt line
  shows the scope and the mode. A line comes only when something changed, as pieces
  with their roles (the mark in `accent`, the sentence in `text`, the rest muted, a
  command in `code`): `↪` when the terminal's conversation changed (from the
  `prompt.send` result, so before the first event), then `⇄` for a `model_switched`
  event, such as `⇄ b/gpt-5.5 medium  was work/claude-opus-5-5 high`: each side as
  `,model` takes it (the account of the provider id, the model, the effort of the
  event, else of `turn_started`). The `⇄` line waits in the live zone until the next
  block: when a compaction of the turn comes first, the line ends with `· context
  compacted 86k → 6k` and the compaction has no line of its own; else the line commits
  as it is, with `· cache starts cold` when only the provider or the account changed;
  then both sides name their account, the default one by its short name too (`was
  openai/gpt-6.1-sol medium`, TM-Accounts 6).
  The settings that a prompt set get no line, and a full turn gets no line either. The
  view keeps the settings of the `prompt.send` result for the status row
  (`TurnView::with_settings`).
- When stdout is a terminal (and `TERM` is not `dumb`), each assistant message streams
  through an `efr_render::Renderer`. Committed output is written once; the live zone
  changes in place, and a frame writes only what changed, in one write call, inside
  synchronized output (`CSI ? 2026 h` and `l`). The live zone keeps where each row of
  its lines starts (`live/layout.rs`). A line that stays the same on the same rows is
  not written. A line that changed only in its last row is written from its first
  cell that changed, after its colours and its link are opened again, and the rest of
  the row is erased when the old row was longer. So text that streams at the end of a
  line writes only its new characters, and a tick writes only the status row. At the
  first line that changed in another way, the frame moves to its first cell that
  changed, erases to the end of the screen and writes from there to the end. Committed
  output takes the place of the top lines of the live zone, so a block that commits as
  it stands writes nothing. The live zone is clipped to one row less than the screen,
  by rows: the last lines that fit whole, and above them the last rows of the line
  before them, with the colours and the link of the line opened again. So a paragraph
  line that is taller than the screen shows its newest rows. When it grows by rows,
  the frame deletes as many rows at the top of the live zone (`CSI M`), and nothing
  above the live zone moves. The rows are counted as the terminal wraps: a wide
  character that does not fit at the end of a row starts the next row. After a resize
  a frame erases the whole live zone and writes it again: cursor up over the old live
  zone's rows, counted again at the new width, and erase to the end of the screen. A
  known limit: a live zone that fills the screen cannot be erased whole after a
  resize. When the screen gets narrower, the terminal can wrap its rows into more rows
  than the screen has. When it gets lower, the old rows are more than the new screen
  has. The terminal pushes the top rows into the scrollback, where no cursor move
  reaches them, so they stay there, and the text is written again below them when it
  commits. Since the clip by rows, each long paragraph line can fill the screen, not
  only a tall list or table.
- Events change the view; they write nothing themselves. The follow loop writes frames:
  a change shows at once when the last frame that showed new text is 16 ms old, else
  when the 16 ms are up, so the text gets at most 60 frames a second. A frame that a
  late timer wrote counts from the time it was due, so the period stays 16 ms. A
  frame with no new text (an event such as the persisted update of text that drafts
  showed, or the tick of the status row every 100 ms) does not move this clock, so
  the next text does not wait for it; when a change waits, the tick waits too and goes
  with that frame. A question, an answer, a key, the end
  of the turn and an error show at once. At the end of a turn the last frame goes out
  first, and then the key thread stops. The thread waits in `poll` on the terminal and
  on a wake pipe (`keys.rs`), and a read never waits (`VMIN` 0, `VTIME` 0), so a stop
  reaches it at once and the shell's prompt comes back with no wait. Once the thread
  sees the stop, it reads no byte more: what is typed after it is the shell's. A resize of the window (SIGWINCH) draws the
  live zone again at the new width. At Ctrl+Z (SIGTSTP) the follow erases the live
  zone (`LiveZone::erase`), writes what `TurnView::restore` gives (the cursor, bracketed
  paste off, no progress bar), gives the terminal the settings that it had before the
  key mode (`KeyReader::suspend`), and only then stops the process. So the shell writes
  its stop line where the live zone was, and no old row of it stays above. The handler
  of SIGTSTP comes with the first follow of a process (`context::CtrlZ`, on
  `armed.rs`), because tokio never removes a handler: a command that follows no turn
  (`efr history`, a read of stdin) keeps the default action. From the first follow on,
  a Ctrl+Z while no follow waits for it, such as between two queued turns, stops the
  process at once. That stop is a SIGSTOP (`signal_hook::low_level::emulate_default_handler`;
  a handler cannot be removed without unsafe code), so zsh says `suspended (signal)`.
  After `fg` (SIGCONT) the shell's lines stand below the place of the old live zone:
  the next frame starts a new live zone below them, moves nothing above the cursor, and
  hides the cursor again. The times come from the injected clock.
- When the follow starts, a named thread (`syntax-load`) starts, once in a process.
  It loads the syntax data of code blocks (`efr_render::Preload`). Then the follow
  sends it each complete line of the text drafts that holds three backticks or
  tildes: when such a line opens a fenced block, the thread readies the block's
  grammar while the label line shows (about 14 ms for Rust, up to 125 ms for
  TypeScript). So the first code block of a reply does not wait for it in a frame,
  and a reply without code pays nothing on its frames. Nothing waits for the thread:
  the process can end while it runs. Without colour it loads nothing.
- The subscription asks for drafts (`drafts: true`): the text, the reasoning and the
  tool input of the running turn before the daemon records them, each as it comes
  (efrd holds back only the drafts of a remote client such as the phone).
  Draft text merges with the persisted updates of its message by byte offset: a
  persisted update that repeats text that drafts showed changes nothing, a draft that
  starts past the text held (an earlier one was dropped) waits for the next persisted
  update, and `assistant_message_completed` stays the truth. A draft of another turn,
  or one older than an event of the turn that ends what drafts show (the end of a
  message, the start of a tool call, the end of the turn; the daemon's rule), changes
  nothing. A steer or an interrupt request moves nothing: the conversation records
  them, not the turn, so the drafts after them still name the turn's own last event. An older
  daemon sends no drafts, and the text then comes with the persisted updates.
- All text that arrived goes into the renderer at the next frame, so it shows within
  one frame of its arrival; nothing holds it back to pace it. What streams is what
  `efr_render::render` makes of the whole text.
- While the model reasons (`reasoning` drafts), the status row says `thinking`, and
  nothing else shows (the frame `thinking-live`, the user decision of 2026-12-09): no
  row shows the title or the words of the reasoning, so the live zone keeps its height
  when a phase starts and ends, and nothing of it goes to the scrollback or to a pipe.
  The status row holds no words of the reasoning (`State::detail` in `status.rs`).
  `efr history -v` shows the thought rows from `thought_ended`. The reasoning goes
  nowhere else from the client.
- While a turn runs on a terminal, the last row of the live zone is the status row
  (TM-Live), at column 2 in the lane of the rows of work, with the width of the lane
  (T9 of r016):
  `⠼ preparing shell   9s   ctx 12%   work/claude-opus-5-5 high   app   <detail>`.
  With the input row, a blank row stands between it and the input row.
  The fields stand three spaces apart in a fixed order: a braille spinner (one frame
  each 100 ms) in the `accent` role and a space, the state in the `muted` role with its
  note two spaces after it, from 1 s on the time since `turn_started` (`12s`, `1m 05s`,
  `1h 02m 05s`), the gauge of the model's context (see "Context" below), the model as
  `,model` takes it (`account/model effort`, from the result's `settings` and then from
  `turn_started`; the account is the part after the `.` of the provider, and the short
  name of a default account, such as `openai`, only while the settings say
  `many_accounts`), the scope of
  the prompt from the result's `route` (the project's name, or the home mark and the
  directory, `format::route::scope_mark`) with ` · full` in a turn in full mode
  (`turn_started` with `mode: full`, `full` in the `error` role), and last the detail,
  what changes all the time (`State::detail` in `status.rs`). A queued turn shows no
  gauge and no model. The states: `waiting for the running turn` (a queued prompt),
  `waiting for the model`, `thinking` (a reasoning draft, with no detail),
  `writing`, `preparing <tool>` (a tool input draft, the newest call of the answer;
  its size is the detail, such as `3.2 KB`, and from the `tail` of its drafts the
  newest words of an input that the model has written for 1 s (`WORDS_AFTER`) follow
  the size, by the rules of `follow/view/newest.rs`: whole words in at most 50 columns
  (`WORDS_COLUMNS`), cut from the start with `…`, whose start moves 4 words at a time
  (`WORDS_STEP`), with the escapes `\n`, `\r` and `\t` of its JSON and each newline as
  a space; the JSON is not parsed), `connecting` (a `connecting` draft: the model call
  connects or sends, shown only from 0.5 s on, `CONNECT_AFTER`, so a fast connect does
  not flash; `connected` ends it), `trying again in 2s (the provider answered 503)` (a
  `retrying` draft: its wait counts down in whole seconds, then `trying again (...)`
  until the next draft or event; a later wait adds `try 3`), `running <tool>` (a call
  of the running turn that a queued prompt waits behind), `waiting for an answer` (an
  approval that another client must answer), `reviewer checks` (LN7-Calls 1: it names
  who decides, so nothing reads as a question to you; no card, no `?`, no bell) with
  what the reviewer reviews as its detail at the end of the row, in the `text` role
  (from `exit_review_started` until the
  reviewer's `exit_judged`: the line of the call from its `exit_requested` record, or
  for a file tool what it opens; the call's own row hides meanwhile), and `compacting
  context` (a `compacting` draft, until the turn's `conversation_compacted`, the next
  `context` draft or the end of the turn). The notes stand after the scope and before
  the detail, in the `warning` role without bold: the fullest window of the newest
  `limits` draft of the turn's account from 90 %, such as `5-hour 92%`, first, as it
  changes seldom (TM-Accounts 10, TM-Sequence 14; under 90 % none, a later draft under
  90 % takes it away); `no data for 25s` after 20 s without an event or a draft while it waits for the
  model or writes (the state then says `waiting for the model`), and `away` while efr
  counts the user away from the conversation (`presence_changed`, from `efr away`,
  `,away` or no input for a while), until the next `presence_changed` says present;
  last `another terminal runs a turn here` while a turn of another terminal runs in the
  same project, or outside projects in the same folder (LN7-Status, D8 of r017 slice
  2). The follow loop reads that from `<runtime dir>/turns.tsv`, which efrd writes
  (`follow/turns_file.rs`): at a tick it looks at the file at most once a second with
  one `stat`, and reads it only when its stamp (inode, time, size) changed. It reads no
  projects file: the place of the turn is the place of the line of its own
  conversation, and a line counts when it has another conversation, a terminal that is
  not `-` and not the terminal of the own line, and the same place. With no own line
  the row has no note.
  While a call runs and the status row hides, the call's own row shows `full` after its
  time, then the gauge, then the note of another terminal (`status::AnotherTurn`, the
  one fit of both rows: the short form keeps the label `MIN_WORDS` columns, the long
  form only a whole label). A narrow row drops, in this order: the detail, the long form of the note of
  another terminal (`another turn here` then stands for it, as at 60 columns), the
  account and the effort of
  the model, the model, the gauge, the notes; the state keeps 10 columns (`MIN_WORDS`), and the
  state, the time, the scope and `full` never go. A directory of the scope keeps 10
  columns too and is cut from the left, at a `/` when it can (`⌂ …/nftables.d`). A
  band of three characters in the
  `text` role moves over the state one character per tick, then rests for a second. The
  band starts with a reset (SGR 0), so it shows on a dim `muted` and on a `muted` with
  a colour. `render.motion = false` shows a still `•` and no band. A tick (every 100 ms
  on the injected clock) that changes only the status row writes only that row:
  carriage return, cursor up to the row, erase the line, the row (and back down to the
  cursor in the input row when there is one). While the user is asked
  something here (an approval, the quarantine question, an answer line) the row goes
  and its time stops; the 20 s of a stall count again from the answer. Without the
  input row, the cursor is hidden while the row shows; with it, the cursor waits in the
  input row. The cursor comes back for a
  question and on every way out: the end of the turn, Ctrl+C, SIGTERM and SIGHUP, an
  error, a panic (the hook in `output.rs`) and the default action of SIGQUIT; and
  before a stop (Ctrl+Z). The zsh plugin's precmd
  shows it again after any line that ran `efr`, for a `kill -9`.
- The end of a turn is one blank line, then its end lines with no blank line between
  them (`Block::End`): the stop reason, the changes row or the line of `efr undo`, a
  muted line for each file at home that has one (`changed ~/.zshrc · efr undo reverts
  it`), what no snapshot covers and what full mode let through, then the outcome line.
  A completed turn: `✓ done  42s · ctx 43%`, the mark in `success`, `done` in `text`
  and the rest muted after two spaces: the time from the `at` of `turn_started` to the
  `at` of the end event (from 1 s) and the gauge of the event's `context` (muted
  here). `format::ending::done_line` takes `verbose`: only with it (`efr history
  --verbose` and the boards of the terminal design) come the output tokens and `cache
  N%`, the part of the
  turn's input that the provider's prompt cache served: `cached_input_tokens` times 100
  divided by `input_tokens`, rounded down, so a cache write counts as a miss. It shows
  only when the input is at least 2048 tokens (`CACHE_SHOWN_FROM`), because below 512
  tokens on Claude and 1024 on OpenAI no cache entry forms. An interrupted turn:
  `■ interrupted  12s · ctx 43%` (the mark in `warning`), with the row `your steer
  "use TurnState" goes again as a new prompt` under it, 2 columns in, muted, when the
  interrupt sent unread steers again. A failed turn: `✗ failed  9s` in `error` bold,
  then, 2 columns in, the daemon's message in `text` and the fix: a command in `code`
  (`efr login anthropic` for an `unauthorized` turn, the login of the provider that
  ran it; `,compact` or `efr new` for a full context), or a muted sentence
  (`error::turn_failure`). A turn whose `turn_failed` carries `account_out` names the
  limit in `text` (`the ChatGPT plan reached its usage limit. It resets at 14:20.`,
  the reset in the user's time zone, `on Mon at 09:00` on another day), then the offer
  of efrd: a muted line `gpt-6.1-sol also runs on b:` and each `,model b/gpt-6.1-sol`
  alone on its row in `code`; a full account whose reset comes first as `gpt-6.1-sol
  runs again on the ChatGPT plan at 14:20, before b:` and its command; a muted `personal
  is signed out: efr login anthropic --account personal` for each signed-out one; `no
  other account has room for <model> before 16:05` when efrd offers no account but
  `others_full` says that other accounts of the model are full for longer (the soonest
  of their resets, `14:20` or `Mon 09:00`; no time when none is known); `no
  other account runs <model>` when efrd names none (`format::accounts`, TM-Accounts 1
  to 5 and 17). A named account is `b` in the limit too (`b reached its usage limit.`),
  as in the offer and in `efr status` (errata 12). Before it shows the offer, the
  follow loop asks `models.list` for the providers (at most 2 s): an account whose
  name another provider also has, such as `work` of `openai-api.work` and
  `anthropic-api.work`, gets its full id in the command
  (`,model openai-api.work/gpt-6.1`), because `,model work/...` names neither. The
  command then prints no message of its own.
  `render.turn_summary = false` leaves out the time and the cost, and the line of a
  done turn. Piped output writes the same rows on stderr, plain.
- When `turn_completed` carries `stop`, a line before the end says why the model
  stopped: `! stopped: the answer reached the output limit (max_tokens)`, the mark and
  `stopped:` in `warning`, the sentence in `text`, the reason muted; `the model stopped
  with no answer` when the last model call gave no text and no tool call
  (`format::ending::stop_line`). It shows also with `render.turn_summary = false`, so a
  turn with no answer never ends in silence. `efr history` shows the plain line
  `format::turn_stop`.
- Context. A turn shows how full the model's context is with a gauge, `ctx N%`
  (`format/context.rs`). N is the tokens as a percent of the limit, rounded down: the
  limit is the point where efrd compacts (`[compaction] auto_at` percent of the
  model's window), or the hard cap (95%) when `[compaction] auto` is off, so 100% means
  that a compaction runs now. The gauge is in the `success` role below 50%, in the
  `warning` role from 50% and in the `error` role from 90%, each in the colour of the
  role only (`RenderOptions::tint`), so the warning level is not bold. Under `NO_COLOR`
  only the `error` level stands out, in bold. The status row has it always once a
  `context` draft came (the turn sends one before and after each model call), and so
  does the line of a running call, which takes the row's place; the newest count wins,
  and a compaction's `tokens_after` counts too. On a screen too narrow for it, the
  gauge goes first, so that the state keeps 10 columns. The end-of-turn line has it
  from the end event. Each `conversation_compacted` of the turn leaves one muted line
  in the scrollback (on stderr in a pipe), wrapped at the width with the rows after
  the first indented 2 columns, so its way out is never cut off:
  - `context compacted (auto): 231k → 24k tokens · kept 3 turns · summary 3.2k`, with
    `pruned 12 outputs` in place of the summary when pruning alone made room, and
    `(efr compact)` for a manual one;
  - `context full: the request was 281k of 272k tokens; compacted and retried` for an
    `overflow` one;
  - `context full: compaction did not free enough room (still 240k); run ,compact or
    efr new` when `tokens_after` is at or above the limit (a miss of the breaker),
    and `...; run efr new` after a manual one.

  The summary size is the `output_tokens` of the summary request, else the summary's
  bytes / 4. The counts read `999`, `3.2k`, `24k`, `207k`, `1.2M`. A turn that fails
  for its context (`internal` with `data.cause = "context_overflow"`) shows the
  daemon's message, which names `,compact`.
- A turn whose `turn_completed` carries `changes` (its first snapshot against its
  last) ends with the changes row right before that one, also with
  `render.turn_summary = false` and in a pipe (on stderr): `2 files changed  +4
  desktop.txt, ~/.config/imv/config · efr undo reverts them`
  (`format::changes::turn_row`, as pieces: the count in `text`, the counts in colour,
  the rest muted). One file shows its path; more show at most three names, in the
  order of the calls that changed them (a file that no call names comes last), then
  `(+N more)`. A file of the project shows its base name, a file outside it the whole
  path that efrd gives it (`~/`, `$SCRATCH/` or absolute;
  `format::changes::shown_name`). The hint ` · efr undo reverts them` (`it` for one
  file) comes when undo can take the turn back and a shell call changed a file
  (`call_block` sets the flag). When the row does not fit the window, each path
  outside the project is cut in its middle with its file name whole
  (`~/…/imv.desktop`, `fit_names`); when the row still does not fit, the first names
  that fit stay and ` (+N)` counts every file with no name (`main.rs (+2)`, LN8-Ends 2
  at 60), and when not even the first name fits so, the names go. The
  changes row takes the place of the line of `efr undo` of a completed turn, also when
  no call of the turn changed a file, such as a turn whose only write is by a job. A
  turn that changed no file has no such row. An interrupted or failed turn that undo
  cannot take back counts its files (`format::changes::count_line`). `efr diff` keeps
  `format::changes::turn_line`, with the paths. One builder,
  `format::changes::end_rows`, makes the end rows of a turn for the view and for `efr
  history`; the parity test (`testing/parity.rs`) plays one turn through both and
  compares their rows of work.
- Groups of changed files (`format/groups.rs`): the groups of `[diff.groups]` in
  `config.toml` match first, in the order of the file (`efr_config::DiffGroups`), then
  the built-in groups from the path: `generated` (lock files such as `Cargo.lock`,
  `package-lock.json`, `yarn.lock`, `pnpm-lock.yaml`, `poetry.lock` and `go.sum`, a
  `*.snap` file, a file below `fixtures/`), `tests` (below `tests/`, `test/`,
  `__tests__/` or `spec/`, a `tests.rs`, a name such as `a_test.go`, `a.test.ts`,
  `a_spec.rb` or `a.spec.ts`), `docs` (a `*.md` file, a file below `docs/`), else
  `code`. The first group that matches wins. The files that a list leaves out (more
  than 50) have no group. The table of `efr diff --stat` has one row per group with
  changed lines, the largest first, then `not listed` for the lines of the files that
  the list leaves out, then `total`: a muted label, `+N` in the `success` role and
  `-N` in the `error` role, each column aligned, a count of 0 left out. A row without
  changed lines (a group of binary files) is left out. Only `efr diff --stat` uses the
  groups: the line of a turn and the undo line name no group. In a pipe it is plain
  text.
- The progress bar of the terminal's tab (OSC 9;4): an indeterminate bar (`9;4;3`)
  while the turn runs, sent again on every tick, a paused one (`9;4;4`) while the user
  is asked something, `9;4;0` on every way out, and `9;4;2;100` when the turn failed.
  `render.progress = "auto"` sends it only to Ghostty 1.2 or later
  (`TERM_PROGRAM=ghostty` and `TERM_PROGRAM_VERSION`), kitty 0.47 or later
  (`TERM_PROGRAM=kitty`) and Windows Terminal (`WT_SESSION`), never through a
  terminal multiplexer (below); other terminals read OSC 9 as a notification. `on` sends it whenever stdout
  is a terminal, `off` never. No query decides any of this: a query needs a reply on
  stdin, which would take the keys typed ahead for the shell.
- A turn is a list of blocks with one blank line between them: prose, a tool call, a
  question, a note. There is no blank line inside a block, between notes that follow
  each other, between a question and the line of its answer, and between `✓ allowed`
  and the call that it allowed.
- A tool call is one row (TM-Calls), named by what it does: `$ cargo test` for a shell
  call, `read src/main.rs` and `write src/main.rs` for the file tools, `edit <path>`
  for the edit tool of a Claude model, `settings ...` for the settings tool,
  `<tool>: <detail>` for any other. An `apply_patch` call is named by its files: one
  file gives `edit <path>`, `write <path>` (a new file), `delete <path>` or `move <a>
  → <b>`, more files give `patch 3 files`. The path of a file tool shows as the user
  knows it (`format::call::short_path`, also in `efr history` and in the diff of a
  file tool's question): `$SCRATCH/plan.md` in the conversation's scratch dir (the
  scratch root of `hello` and a name that passes `efr_protocol::scratch_name_is_of`,
  with no file read), relative to the turn's directory below it, `~/` below the home
  directory (also for a turn that runs in the home directory: `~/p/app/README`, not
  `p/app/README`), else whole. The first column is a scan line of one
  glyph (`Glyphs`): `✓` (`success`) went well, `✗` (bold `error`) failed, `!`
  (`warning`) refused before it ran, `·` (`muted`) denied, `→` (`accent`) moved to a
  job or left running in the hidden shell; the spinner while it runs. The name is
  `muted`:

  ```text
  ✓ $ cargo test -p app  38s
  ✗ $ make  exit 2 · 1.5s
      make: *** No rule to make target 'all'.  Stop.
  ! $ curl -sI https://example.com  refused · no network in the sandbox
  · $ cargo update -p rusqlite  did not run
  → $ cargo test --workspace  moved to job j4 after 42s
  ```

  A call that went well is muted but its mark, with its time after two spaces from 2 s
  on (`ROW_TIME`; `format::took` without `.0`: `2.4s`, `9s`, `2m 12s`); a file tool
  shows no time. A failed call has what it ran in `text`, `exit 2` or `failed` in
  `error`, then ` · ` and its time from 0.1 s on (`full::FULL_TIME`: under it the time
  reads `0.0s`, which tells nothing, so the row has none), and keeps the last three lines
  of its output with text in them under it, 4 columns in, muted (LN6-Fail 9 and 10),
  with the spaces at their start and the home directory as `~` (from the last
  `tool_call_output_updated`, else from the output that the model got, without efr's
  own notes in brackets at its end). On a terminal a line that does not fit is cut in
  its middle and keeps its last 18 columns (`call::ERROR_END`), so the line number at
  its end stays. A refused call (`tool_call_completed` with a `refusal`, or a call that
  the reviewer or efr's floor refused) has `refused` in `warning` and ` · <why>`
  muted; a sandbox that could not start says so in the same shape. On a terminal the
  why of a refusal is its short words (`call::short_reason`): its first reason, and
  for a need that efr cannot serve the member and its words, such as `write
  ~/.local/share/applications/imv.desktop`. `fit_reason` cuts the why to the room that
  the mark, the label and `refused` leave: a path in its middle, else after its last
  whole word. A why of `MIN_REASON` (8) columns or less stays whole; with less room
  than that the row ends at `refused`. A refusal with the kind `one_command`
  (`refusal_kind`, D5 and D38 of r017 slice 2) keeps the first part of its reason while
  the label keeps `LABEL_FLOOR` (16) columns, else it says `one command only` while the
  label keeps them, and the label is cut to its room (LN7-Calls 3: `! enable rex and
  check that…  refused · one command only` at 60 columns); with less room the rule
  above holds. A refused delete (the kind `delete`, D23, LN8-Refusals) shows `$ ` and
  its command, also when the call has a purpose, because the words name parts of the
  command, then `refused` and the words of the kind (`RefusalKind::delete_words`): `! $ rm -rf "$BUILD"/*  refused ·
  deletes / if $BUILD is empty`. When the row does not fit (`call::delete_row`), the
  command is cut in its middle down to `LABEL_FLOOR` columns, with 3/5 of what stays
  from its start (`format::cut_command`); then the words drop their parenthesis
  (`deletes ~`); then the command is cut down to `COMMAND_FLOOR` (10) columns, then
  keeps only its program (`$ sudo…`), then `$ …`; only then the names become `if
  empty`. `!`, `refused` and the tree never go. A line with a group of two names or
  more and other groups shows its first group (T13). A pipe, the full form and `efr
  history -v` keep
  the whole text. A call that the
  user denied, or whose approval expired, never ran: its muted row says `did not run`
  and follows the line of the answer at once. No blank line stands between calls, and
  one between a run of calls and prose (`Block::Row`).
- The label of a finished shell call (the spec row "Naming", `CallText::label` in
  `format/call.rs`) follows one rule: a command of one line and 40 columns or less is
  `$ cmd`; else the purpose that the model gave the call (`purpose` in its input), cut
  after a whole word at 40 columns, muted and italic (in `text` and italic for a real
  error); else the programs of the command (`efr_stdx::shell_words::facts`), such as
  `which, systemctl ×2, rg ×3` (`x2` in ASCII), cut the same way; else `$ ` and the
  start of the command. A label that is not the whole command gets a muted command
  row under it, 4 columns further in: `$ `, the start of the first line cut after a
  word, then `  (3 commands)` for a line of several commands or `  (here-doc, 12
  lines)` for a here-document; a single long command has no count. The text after
  `$ ` is the command of the model, never rewritten. A refused call and a call that
  did not run have no command row, and a call that moved to a job names its command,
  cut: `→ $ cargo test --workspace…  moved to job j4 after 42s`. efr reads only the
  first 200 characters of a purpose, drops its escape sequences, control and format
  characters, folds its blanks and drops each `$` at its start. Off a terminal nothing is
  cut but the label. The running row of such a call shows the whole command under the
  label (see the running call below).

  ```text
  ✓ write the imv config  4.1s
      $ mkdir -p ~/.config/imv && cat >…  (here-doc, 3 lines)
  ✗ rg  exit 2
      $ rg -n 'Exec=(imv' ~/.local/share/applications
  ```

- A finished row of work that does not fit the window is cut at `lane_room` (see the
  lane above), also the changes row, the end rows and the `↪` and `⇄` rows: the
  label, the command row and a lane note after a whole word, a diff row at a
  character, the last lines of an error in their middle. The time and what follows it
  stand after the label. Only the rows at column 0 (the answer, a steer, a question
  card and its answer line) stay one logical row, which the terminal wraps. The live
  rows (the status row, the running call, the input row, a card that waits) fit the
  width, because efr draws them again.
- A text of the model (T8 of r016). On a terminal the answer starts with `●` at
  column 0 (`RenderOptions::with_answer_mark`; a pipe gets no mark). A text waits held
  in the live zone, with the mark, while it has room: 10 rows or a third of the screen
  rows, whichever is smaller (`format::fold::Talk::room`). `format::fold::Talk` then
  gives its form from the next event: the start of a call of a tool that is not
  `ask_user`, or of a web call, makes it a lane note; `ask_user`, a question of the
  model, a steer that the model read, an interrupt and the end of the turn make it an
  answer; a text past its room is an answer at once, and the blocks that are complete
  go to the scrollback. Any other event decides nothing: a block that comes while the
  text is held waits, and is written after the text with the blank rows that it takes
  after that form. Every way out of the follow (`TurnView::close`) writes a held text
  as an answer. A lane note is one row at column 2 in `Tone::DimItalic`
  (`format::fold::note_row`): the text as one plain line (no Markdown marks, through
  `plain_words` and `tilde_in`), cut after its last whole word that fits the lane. It
  is a `Block::Row`, so no blank row stands between it and the call, and it ends a run
  of folded calls. From the first `tool_input` draft of a work tool the live zone draws
  the held text in the note form; the scrollback gets the note only at the start of
  the call.
- Calls that changed nothing and follow each other with nothing between them fold
  into one row (`format/fold.rs`, `view/fold.rs`): `✓ 3 checks  look for imv in the
  installer (exit 1) · find which image viewer it installs (+1)`. `format::fold::Proof`
  decides which call folds, from the events of the turn. The view and `efr history`
  use the same proof and the same row (`format::fold::row`). A call folds only when
  each fact of the proof is true (section 4 of the r016 plan): stdout is a terminal;
  the mode of the turn is known and is not `full`; the mode is `auto` or the turn has
  a project; no call of the turn had `proof: off` or `too_large`. A read folds when it
  went well. A shell call folds when it ran contained, no exit, job or question names
  it, it ended with an exit code, its `proof` is `unchanged` with no `changes`, its
  exit code is 0 or efrd marked it `quiet`, and efr has no note for it (no blocked
  host, bus refusal, stopped background process, survivor, surface change or setup
  error). The row names the items in the order of the calls, each quiet probe that
  failed first with `(exit N)` in the warning role, whole items while the row fits,
  `(+n)` for the rest, the images that the reads took, and the sum of the times from
  2 s (whole seconds from 10 s). A run of one call is the row of that call alone, with
  no command row. The row grows in the live zone and is written once when anything
  else is written: a message, another call, an answer, a steer, a question, the end of
  the turn. A thought, a status and a draft break nothing: the turn view writes no
  row for a thought. Off a
  terminal and with `efr history --verbose` nothing folds (D13).
- Ctrl+O in the input row (byte 0x0f, `Action::Full`) opens and closes a view of the
  newest run in full in the live zone (`TurnView::toggle_fold`, the user decision of
  2026-12-08 that replaced the print of D11): a muted head row
  `ctrl+o · the 2 checks in full` (`the check in full` for one call), then each call
  in the full form (`full::fold_block`), with no link and no file, and a blank row
  under it. It stands under the row of the run when the run still grows. The newest
  run is the run that grows, else the newest run that was written (`Fold::calls`); a
  new turn and the end of a turn forget it (`Fold::forget`), so a press before a
  queued prompt's turn opens nothing. Nothing of the view goes to the scrollback, and
  the run goes on as it was. An open view follows the newest run: a call that joins or
  a new run shows at once, with no frame without the view, so it never flickers.
  While the view is open, the hint says `ctrl+o less`. A press before the first run
  does nothing, and so does a press while a card or an answer line holds the keys and
  with `render.calls = "full"`. The view hides while a card shows and closes at the
  end of the turn: the rows in the scrollback stay folded, and `,last` shows them in
  full.
  `Fold` keeps the rows of the view for one width with the rows that each line takes,
  so a frame builds and measures them only after a change or a resize, and inserts
  only the rows that show. The room: the live zone takes at most the rows of the
  screen less one (`live::max_rows`), and the view takes what the other rows of the
  zone leave, but at most half of the screen rows (`TurnView::fold_view_fit`). A
  window that gets smaller pushes the top rows of the live zone into the scrollback,
  where no cursor move reaches them; with the half, a window that loses fewer rows
  than the screen rows above the zone pushes out only rows of the scrollback. A
  window that loses more can leave rows of the view in the scrollback: that is the
  limit of a live zone inline in the shell. A view taller than its room shows its last
  rows under `… n more rows · ,last shows all` at column 2, muted
  (`full::more_rows`), so the status row, a running call and the input row keep their
  place; with no room it shows nothing. A resize measures the room again.
- The full form (`format/full.rs`, section 7 of the r016 plan) is one pure builder,
  `full_call`: the mark, then what names the call with nothing cut (a shell call names
  its whole purpose, `CallText::full_label`), then how it ended, with the time from
  100 ms. Under a shell call whose head is not its command stands the command at
  column 6 of the screen: `$ ` and one command for each row, cut after each top-level
  `;`, `&&`, `||` and line break (`CallText::command_parts`); the command text is never
  rewritten. A contained call that ran with a view of the host (`Grant::NetView`, a
  `Grant::BusFilter`) has its muted `sandbox:` row next, at column 4, wrapped at its
  words with each next row at the same column (D6, LN7-Calls 4): `sandbox: writes in
  the project, $SCRATCH, private /tmp; no network; session bus view`
  (`format::sandbox::call_trace`, from `sandbox::Launched` of its `launch`, which the
  view and `efr history` fill in one place; `Call::traced`). So the full form of the
  view, Ctrl+O, `,last` and `efr history -v` all show it. A call with no view has no
  such row. Under it at column 4 stand the last 3 lines of output, each with the home
  as `~`, and above them a muted row that counts the lines with text before them,
  `… 212 earlier lines` (`full::earlier_lines`, LN7-Calls 6; `...` in ASCII), from
  `call::output_lines` (`LastLines`). An output that efr cut in its middle
  (`truncated`) has no such row: its count would be wrong. On a terminal each row wraps at its spaces at the window width, at most 100
  columns (D24): a command under the text after `$ ` (column 8), an output line under
  its first character; no `\` and no mark. Off a terminal nothing wraps. A command of
  more than one row is an OSC 8 link to `<runtime dir>/calls/<call id>.txt`, which
  holds the whole command (D15), with file links on (not over SSH). The builder writes
  no file: it names those calls in `Written::files`, and the follow loop writes them
  through `follow/call_files.rs` (`CallFiles`): mode 0600 in a dir of mode 0700, only
  when the file does not exist yet, and one sweep of files older than 7 days for each
  process.
- `render.calls = "full"` (`Look::full`) folds nothing: each call is written in the
  full form when it ends, a lane note shows whole (`format::fold::whole_note`), a later
  edit of a file shows its diff too, and the hint does not name Ctrl+O. A diff shows
  whole, each row wrapped under its text, as with `efr history -v`. `efr history` does
  not read the key.
- A quiet probe (`quiet: true`: a nonzero exit with a silent stderr, such as `rg` that
  finds nothing) that does not fold is no error row: `Outcome::Quiet` gives the dim
  `✗ label  exit N`, with its time from 2 s, and keeps its command row.
- Web search (`follow/view/web.rs`, `format/web.rs`, TM-Web): the provider runs it
  inside the model call, and efrd records each step (`web_call_started`,
  `web_call_completed`). A step adds no row to the live zone: the status row says
  `searching` (`opening` for a page), counts the time from the first step that runs,
  and ends with the newest query, page or find (`"Proton" in protondb.com`) and `+2`
  for the others, the detail cut first with `+2` kept. When a step ends, its row is
  written once, in the order in which the steps started (`format::web::Order`): `✓ web
  <query>  10 results · 6s` (all muted but the mark; the count only when the provider
  gives it, `0 results` too; a long query cut after its last whole word with `…`, the
  count and the time never cut), `✓ web open <host/path>  2s` (the page in `link`, an
  OSC 8 link to the whole URL, a long path cut in the middle), `! web <query>  too many
  requests · 1s` (`!` and the reason in `warning`, no tail). A find never has a row; a
  step that started as a search without a query (OpenAI names the action only at the
  end) and ended as a find holds back no row after it. The
  report of the turn (`turn_web_report`) brings the list of the cited pages after the
  answer, one blank row before it: `[1] <URL>  <title>`, the number and the title
  muted, the URL whole in `link` (the title is cut, then left out, before a URL is
  touched), and the count of the searches last on the cost of the outcome line, `·
  5 searches` or `5 searches, stored copy`, with the muted row `a stored copy of the
  web can be some days old · ,mode auto searches the live web` under it for the first
  such turn of a conversation (`· web.search = "cached" in config.toml asks for it in
  each mode` when `stored_copy_reason` is `setting`, and only the first part for a
  reason that efr does not know). The citation marks are Markdown in the text that efrd
  writes (` [[1]](<url>)`); `efr-render` shows them as `[1]` in `link`. When stdout is
  not a terminal, the rows and the list go to stderr, plain, in the same order, and
  the raw markdown on stdout has each mark as ` [1]` too (`follow::plain_marks`; a
  mark that a draft cut waits for its end), as has `efr history` off a terminal. `efr
  history` writes the same rows from the same events, with the whole query on one row
  (the terminal wraps a long one), and `--verbose` adds under a search its
  first three results and `… 5 more · cited: 1, 3`, and under an open its finds.
- On a terminal, a call of the followed turn shows in the live zone while it runs, at
  column 2 in the lane (T9 of r016, the frames `live-command`, `live-fold` and
  `live-edit`): the spinner (`accent`), the name (`muted`) and what it does (`text`)
  cut to the lane with `…` at the cut, from 1 s on how long it has run after two
  spaces, then the tag `full` in `error` in a full turn and the gauge of the context
  after three spaces each, such as `⠹ $ cargo test -p app  12s   ctx 43%`. A command
  whose label is not the whole command (`format::Label::long`, such as a long command
  or one of several lines) shows by its label, such as `⠹ cargo, jq  12s`, and the
  command stands under it, muted: `$ cmd` at column 6, the next rows at column 8, each
  line of the command on a row of its own, wrapped at its spaces, 4 rows at most, the
  4th ending with ` …` when more is left (`Call::fit`, which wraps again only when the
  width changes). Then come the last three lines of its output with text in them (from
  `tool_call_output_updated`), at column 4, muted, cut to the width, with the spaces
  at their start kept and `~` for the home directory (`call::tail`). A running edit,
  patch or file tool is its row only, with no diff. The status row hides meanwhile,
  because the call's row carries the spinner. A call whose approval waits shows
  nothing until the answer, and its time counts from the answer. One rule,
  `Call::started_by`, starts the time of a call at the reviewer's allow of its exit,
  at an always rule that covered it, or at the allow of its approval, in the view and
  in `efr history`.
- What a call changed comes with its `tool_call_completed`, from the daemon's own
  snapshots, so it works in every project, git or not. No snapshot takes `$SCRATCH`:
  only the row of a file tool names a file there, from the tool's own diff. A file
  write's row names its file, muted as its word is (LN5-Imv), and the lines that it
  added (`success`) and removed (`error`), from its `changes`, else counted from its
  `diff`: `✓ edit src/turn.rs  +5 -1`, `✓ write notes.md new  +12` (`new` muted),
  `✓ delete src/cache.rs  -212`, `✓ move a.rs → b.rs  +1 -1`, `✓ patch 3 files  +9
  -2`. The diff of the first edit of a file in the turn follows
  (`format::patch::layout`), 2 columns into the lane; a later edit of the same file
  is its row only (`Kept::edited`, the spec row "Diffs"). No file headers, no line
  numbers, no bar. A hunk header is short, `@@ 88 impl Turn` (the first line of the
  new side and git's function context without its `{`), in `diff.hunk`; the hunk of a
  new file shows no row, and neither does a first hunk with no function context,
  whose place the row of the file gives (TM-Diffs 1). A line is its sign (bold in
  `diff.add` or `diff.remove`), one space and its text with the file's syntax colours
  (`efr_render::diff_lines`), on the tint of its kind in truecolor, from column 0 of
  the window (`format::lane_rows` keeps the tint under the lane) to 1 column after
  the text (no `ESC [ K`, reset before the newline); a line that stays has two spaces
  in place of its sign. On a terminal a line wider than the room of the lane is cut
  there with `…` at a character and keeps its tint (D22, D23); it never wraps. The cut
  rule (D20, `patch::shown_lines`): the lines up to the 4th changed line, then a muted
  `… n more lines` for the lines left out and the lines that the daemon cut (its last
  line `... N more lines`), when 3 or more lines are left; else every line. No hint
  of `efr diff`. `render.diff_lines` and `render.diff_lines_long` have no effect
  (D17). A deleted file shows the muted row `deleted; its lines are in efr diff` in
  place of a diff. The diff of an `apply_patch` call of several files holds the diffs
  of its files one after another, each with its `---` and `+++` lines; the CLI cuts it
  at each file (`format::patch::file_diffs`; the lines of a hunk are counted from its
  header, so a removed line `-- note` stays in its hunk) and shows one row for each
  file at 2 columns (the path in `text`, a muted `new`, `delete` or `move` before it,
  its counts from the call's `changes`), each with its diff at 4 columns when the file
  is new to the turn.
  A shell call that ran and has `changes` names them on its row after its label, the
  fact (`format::changes::call_fact`, the spec row "A call that changed something"):
  `✓ write the imv config  new ~/.config/imv/config +3`, `✓ tidy the build
  deleted 14 files`, `✓ $ cargo add rusqlite -p efr-store  changed Cargo.toml +1 ·
  Cargo.lock +18`. Each kind (`changed`, `new`, `deleted`, `renamed a → b`) in the
  order that it first comes, muted, then its files in `text`, at most 2, else `N
  files`: the base name of a file of the project, the whole path of a file outside it
  (`~/` below the home directory, `$SCRATCH/`, else absolute); the counts of a file
  with `+N` in the `success` role and `-N` in the `error` role, none for a binary or
  uncounted file; ` · ` muted between them, and `(+N more)` for the files that the
  list left out. When every listed file has one kind and they are more than 2, the
  fact counts all of them, also the files that the list left out, and all of it is
  muted: `✓ $ rm -rf ~/.cache/yay  deleted 1 812 files` (LN7-Calls 5). Every count of
  files groups its thousands with a space (`format::grouped`, `format::files`). The label keeps its room: a fact that does not fit after it drops
  whole items and ends with ` …` (`format::changes::cut_fact`), so each file keeps its
  counts; when not even the first item fits, the path of its file is cut in its middle
  with the file name whole (`new ~/…/imv.desktop +6`), else the fact is cut with `…`.
  A connection that efr's proxy blocked gets a muted row with the host in `warning`:
  `network: blocked registry.npmjs.org:443 (not on the allow list) · 3 times`. Every
  path passes through `format::one_line`. The row of a call says what changed in the
  roots while the call ran, not who changed it: the snapshots cannot tell, so a file
  that another conversation or the user's editor saved at the same time shows too.
  The turn's line counts only the files that a call of the turn changed.
- When stdout is not a terminal, the rows go to stderr in plain text, in the order
  that a terminal keeps them: the question of a call and the line of its answer, then
  the row of the call when it ends (with the last lines of a failure's output). The
  row says how the call ended, so nothing of it shows before its end. Nothing wraps
  there, because no screen sets a width.
- A question is a card in the live zone, below the rest, after one empty row
  (TM-Questions, `format/card.rs`):

  ```text
   ?  allow outside the sandbox
      cd ~/p/app && find target/debug/build \
          -path '*ghostty*' -type f | awk '{print $1}'
      runs with your full rights: files, secrets, network
      programs  cd, find, awk
      y allow   n deny
  ```

  The badge ` ? ` is the `warning` role in reverse video and bold (bold `?` without
  colour), then a space and the title in the `warning` role and bold. Each row stands
  four columns in, with no frame and no bar. What runs is in the `text` role, one row
  for each line of a command, wrapped as in a call's block, its next rows four columns
  further in; a line that ends in the shell's own `\` gets the muted mark of a cut.
  A label is muted, two spaces, then its value in the `text` role: `why`, `asks for`
  (the parts of a long line that ask), `programs`, `efr` (efr's own facts) and `the
  model says`. The risk row and the expiry are in the `warning` role. The last row
  gives the keys in the `warning` role and bold with what they do muted, three spaces
  between pairs, or the muted row `waiting for another client to answer`. A text row
  wider than the screen goes on in the next row, two more columns in. The title of an
  approval says what a "yes" allows: `allow this command`, `allow this write`, `allow
  this read`, or for an exit `allow outside the sandbox`, `allow ~/notes writable for
  this call` and the like. An exit that asks for network alone for this call is `allow
  network`, with one muted `host` row for each host, such as `host  index.crates.io:443
  · not on the allow list` (TM-Questions 3); its answer line names the hosts as
  `network (index.crates.io)`. The exit of a file tool has the title of its tool
  (`allow this write`), and in a project its `why` row says `write outside the project`
  after the diff (TM-Questions 2). The diff of a file tool's question takes the place
  of the row that names its file, right under the title, with the paths of its headers
  from the turn's directory or with `~`. While a card shows, the status row and the
  input row hide, so the card is the last thing on the screen, also when another client
  answers it. An approval of the turn that the followed one waits behind
  starts `the running turn asks:`. A diff stands at the card's indent: a row with the
  file of its headers and its counts (`hyprland.conf  +1 -1`, the counts in the
  `success` and the `error` role), the short hunk header (`@@ 41 input`, in the
  `diff.hunk` role), and each line from `efr_render::diff_lines` with its sign, one
  space and the code, its tint under the text and 1 column after it, one row for each
  line with no cut (TM-Narrow). Without colour a removed line is dim and the signs are
  bold.
  `render.bell = true` writes one BEL with the frame that first shows a card.
- The approval of an `edit` call has the title `allow this edit`, and its preview shows
  as that of a patch of one file: a row that names the file, then its diff. Under the
  call that ran, its diff shows as a write's does.
- The approval of an `apply_patch` call has the title `allow this patch`. Its preview
  shows the diff of every file of the patch, none left out but what the daemon cut,
  each after a row that names the file: the path, `new <path>` with `new` muted, and
  `delete <path>` or `move <from> → <to>` whole in the `warning` role, because a "yes"
  allows a delete or a move. The daemon marks them with a line `delete <path>` or
  `move <from> -> <to>` before the diff of that file; the CLI reads the headers as
  well. The rows of a diff are as in a call's block, one row for each line, and the
  file headers stay out.
- A shell call's card shows each line of its command when the summary quotes exactly
  the command of the call's `tool_call_started`; what the summary says besides follows
  after `why:`. Any other summary shows as one plain row. Only a last line of plain
  names counts as the line of the parts that ask; anything else stays on the first
  row. `efr history` joins both with `; `, as the daemon's notices do. The summary of a
  question in a job notice turn starts with `(job notice turn) `
  (`efr_protocol::WAKE_QUESTION`): the card puts it at the end of the title, such as
  `? allow this command (job notice turn)`, and reads the rest as any summary, so the
  command keeps its rows.
- When the question is answered, its card gives its place to two rows at column 0
  between blank rows (the spec row "Questions", LN5-Long 2, `answer_rows` in
  `follow/view/asking.rs`, the one writer of the approvals, the quarantine question and
  the model's question): `? <question>` (`?` in `accent`, bold in NO_COLOR, the question
  in `text`), then `› <answer>` (`›` in `accent`, the answer bold), with muted words
  after ` · `. The question of an approval is `allow <what> for <short name>`
  (`format::card::approval_question`): what it asks for (the value of the `why` row,
  else the hosts, else the title after `allow `), and the program of the command with
  its next word when that word is plain (`git push`, `cargo update`), the first program
  of a command of several; with nothing to name, the title of the card. The answers:
  `› allow`, `› deny`, `› allow always`, `› allow · phone` for an answer from the phone
  (an answer from another terminal reads as one from here), `› no answer · after 10 min`
  for an approval that expired (the time from the daemon's clock of the request and of
  the expiry) and `› no answer · you were away` (`approval_expired` with `away`); the
  row of the call that follows says that it did not run. On a terminal the answer of
  an `a` answer waits for `always_rule_saved`, and the two make one row: `› allow
  always · saved as sandbox.allow[2]: …`; any other event of the turn writes it alone.
  The quarantine question ends with `› keep`, `› leave in quarantine` or `› no answer`.
  The questions of the stop key and of the background key keep one line
  (`answer_text`, TM-Questions 7): `✓ stopping job j3`, `✗ the command runs on
  here`. While efr counts the user away, the card of a question has the muted row
  `efr counts you away: this question waits only a short time, then the call does
  not run`. A line of efr's own wider than the screen is one row, which the terminal
  wraps. The command is written once, in the block of the call that follows, also
  when the call did not run. A card taller than the screen (the live
  zone must stay smaller than the screen, or rows that scroll off the top could never
  be erased) is written to the scrollback whole instead, with its keys left in the
  live zone; the rows of the answer then follow it. In the scrollback the card is a
  finished row: efr cuts none of its lines for the width (TM-Narrow). When stdout is not a terminal,
  the card goes to stderr whole, then the `›` row of the answer right under it and a
  blank row, then the rows of the call.
- The model's question (`ask_user`, v0.0.12, TM-Questions 0.0.12,
  `format::card::user_question`): the badge and the question as the title (with
  `(job notice turn)` after it in a wake turn), one row per option, `1 <label>
  <description>` (the digit in the `warning` role and bold while a digit answers, the
  label in `text`, the description muted), and the keys `t type an answer   esc skip`.
  Every text of the model goes through `format::one_line`. A digit 1 to N answers at
  once; Esc skips; Ctrl+C interrupts the turn, as at every card. `t` opens a visible
  answer line in the card (`AnswerLine`, at most 1024 bytes) with the muted row `Do not
  type a password or a token here.` and the keys `enter send   esc back to the
  options`; Enter on an empty line sends nothing, and Esc goes back to the options. A
  key typed before the card showed never answers it, and a byte of an escape sequence
  (an arrow, F5) never counts as a key: `answer::Sequences` drops the sequences in one
  place for every card. The view hides the row of the `ask_user` call, in the view and
  in `efr history`. When the question ends, its two rows take the card's place
  (`format::card::question_answer`): `? <question>`, then `› <label>`, `› <typed text>`
  (cut to one row on a terminal), `› <label> · phone`, `› skipped` or `› no answer`
  (nobody answered, also while the user was away, or the user interrupted the turn).
  `efr history` shows the same two rows.
  When another client must answer, the card has the row `waiting for another client to
  answer` and muted digits. A refused answer (`not_found`, `conflict`, `forbidden`,
  `invalid`) is the note `the answer was not taken: <message>`; the quarantine question
  gives that note for `invalid` too. `efr` sets `answers_questions` in
  `conversation.subscribe` exactly when it can read keys (stdin is a terminal), so a
  piped `efr send` is no answerer, and its question takes the away wait. A queued
  prompt shows and can answer a question that the running turn waits for. A client
  that joins a waiting turn builds the card from the log. `efr history` shows a
  question with no end as `? <question>` and the options 4 columns in (the digits
  muted).
- The desktop notice (`notify.rs`, v0.0.12): `efr` writes OSC 777, `ESC ] 777 ;
  notify ; efr ; <body> ESC \`, in the frame of the followed view. `notify::wanted` is
  the one gate: `notify.terminal = "auto"` only when `TERM_PROGRAM` is Ghostty
  (`TermFacts::ghostty`, which `width_method` and `progress::draws_it` use too), with no
  multiplexer (`TMUX`, `STY`, `ZELLIJ` set, or `TERM` that starts with `screen` or
  `tmux`) and stdout a terminal that is not dumb; `on` in any terminal with formatted
  stdout; `off` never. The body is `<place>: <what>` (`efr_stdx::text::notice_body`):
  `notify::place` gives the project name of the route scope, else the last part of the
  scope directory, else the last part of the shell's `$PWD`, else `~`. Two notices go
  out. First, when a card (an approval, the quarantine question, the model's question,
  the question of Ctrl+X or Ctrl+B) or an answer line waits here `WAIT_AFTER` (10 s)
  and no key came: `app: a question waits` or `app: a command waits for input`, once per
  wait (`WaitNotice`). A key or the end of the wait stops it, and a card that another
  client must answer sends none. Second, at the end of the last turn of the view when
  it took at least `notify.after_secs` (default 30; 0 sends one for every turn):
  `app: done in 4m 12s` or `app: failed after 1m 3s`, from the daemon's clock between
  the start and the end of the turn, waits included. An interrupted, cancelled or
  withdrawn turn sends none. `Look` carries the setting and the place
  (`settings.rs`, `commands/send.rs`).
- `efr history --list` has a state column of 22 columns with the words of one rule,
  `RowState` in `format/status.rs` (`row_state(status, attention)`): `needs approval`
  (`awaiting_approval` and not `terminal`), `needs an answer` and `answer in the
  terminal` in the `warning` role, `running` muted, `failed` in the `error` role, and no
  word for an idle conversation (it said `idle` and `awaiting approval` before). A pipe
  gets the same rows without colour. `efr status` lists no conversations, so the words
  are only there. The phone app's `rowState` (`app/src/lib/protocol/status.ts`) has the
  same order.
- The `auto` sandbox (`docs/sandbox.md`). With `render.calls = "full"` and off a
  terminal, a turn in which a call ran in the sandbox (`tool_call_started` with a
  contained `launch`, not refused) ends with one muted line (on a terminal wrapped at
  its words in the lane, each next row 2 columns further in; the folded turn has none,
  as the Lanes boards draw it),
  `sandbox: writes in the project, $SCRATCH, private /tmp; no network`, before
  the end-of-turn line, with `network through efr's proxy` in place of `no network`
  when a contained call ran with the proxy (`SandboxSummary.proxied`, phase D2, also on
  the outcome of a job's start from v0.0.4), `host network` when a contained call had
  `Grant::OpenNetwork` (this wins over the proxy), and
  `; host network view (no sending)` at its end when a contained call had
  `Grant::NetView` (the buses of a call are on the `sandbox:` row under that call in
  the full form, not here). When the turn's end event names roots that the turn changed
  (`TurnUndoInfo.roots` but `$SCRATCH`), the line names them first:
  `sandbox: wrote in app and lib; could write $SCRATCH, private /tmp; ...`
  (`format::sandbox::contained_trace`, `TraceNetwork`). A failed contained call ends
  `✗ exit 2 · 1.5s`, as any other. A call's `sandbox` summary adds muted rows under its
  result: `network: blocked <host>:<port> (<reason>)` (the reason `denied for this
  command` for a host that a deny holds, from v0.0.4; with `; N times` when the proxy
  refused it more than once), `network: and N more refused` for the refusals past the
  list (`blocked_more`), the bus calls that the bus filter refused (phase E,
  `bus_refused`): `bus: refused system org.freedesktop.systemd1 Manager.StartUnit`,
  with the member
  after the service's own name, `; N times` for a count over one, and `bus: and N more
  refused` (`bus_refused_more`), each part through `format::one_line` because the
  command wrote it, and the background jobs that stopped. `efr history` and `efr jobs`
  show no `bus:` line yet. A sandbox that could
  not start is the call's result: `✗ the sandbox could not start: <reason>; efr checks
  it again`. A turn whose `auto` fell back to `cautious`
  (`EffectiveSettings.fallback`) starts with `auto is not available here; this turn
  runs as cautious: <reason>`. A turn that asked for full mode and runs with less
  starts with `this turn runs as <mode>: <reason>`, such as `this turn runs as auto: a
  turn that a job notice starts runs with at most auto` or, for a prompt with no mode
  in a conversation whose pick is `full`, `this turn runs as auto: full mode needs
  ,mode full in this terminal`: full mode needs no sandbox. In a lane where that note
  does not fit, it is `this turn runs as auto: full needs ,mode full here`, in the view
  and in `efr history` (LN8-Pickup).
- Full mode (`docs/permissions.md`, "Full mode"). A turn whose `turn_started` says
  `mode: full` has no line of its own (`,mode full` says it once). Each `exit_judged`
  with the judge `full` and an allow counts what its exit opens, as the reviewer's lines
  name it (`write ~/notes.txt`, `upload (git push)`), each once; before the end of the
  turn one muted line says `efr saw 2 actions that full mode let through: write
  ~/notes.txt, upload (git push)`, with the first three and then `...`. A turn with no
  such verdict has no line, never `0 actions`. It names only what efr saw on a line, not
  what a script did. Full mode asks no question from v0.0.17. A question of an older
  efrd that starts its summary with a line such as
  `full mode still asks for this: delete of ~ (your home directory)` shows it as its
  first row in the `warning` role, and a question with `expires_in_secs` gets the row
  `expires in 2 min` in the `warning` role.
- Background jobs (`docs/sandbox.md`, "Background jobs"). A call that starts a job
  (`background: true` in its input) shows `(background)`, muted, after its time.
  Its `job_started` comes before the call ends, so the row of the call has the muted
  row `job j3 started · output $SCRATCH/jobs/j3.out · ends in 180 min` under it
  (TM-Calls frame 14). Decision of r016: this row keeps `started`, `output` and the
  time limit. Only a job that the user moved gets the short row `job j4 ·
  $SCRATCH/jobs/j4.out`, because the `→` row above it already says that the call moved
  and after how long; the model chose the limit of its own job, and no Lanes board
  draws that row. A job outlives
  its turn, so `job_ended`, `job_watch_matched`, `job_notice_held`, `job_refused` and
  `job_port_forwarded` belong to the conversation: the view shows them before it looks
  at the turn, as it does for `presence_changed`, while it follows any turn of the
  conversation, each as rows in the lane (`Block::Row`, LN7-Notices) from one builder,
  `format::jobs::event_rows` and `notice_row`, which `efr history` and `efr jobs stop`
  use too. The rows of a job whose start call has not ended wait for the block of that
  call, in the view and in `efr history`, so the end of a job that ends at once stands
  under the row that started it (`jobs::row_event_job`). A row is a mark and the muted
  words of `JobFacts::words`, with the running
  time as `4m 12s` (`efr_stdx::text::elapsed`) and a path below the home directory as
  `~/...`: `✓ job j3 ended after 4m 12s · npm run build` (`✓` in `success`), `✗ job j4
  ended after 42s  exit 101 · cargo test --workspace · efr jobs` (`✗` bold in `error`,
  `exit 101` in `error`), `■ job j2 stopped by you · npm run dev` (all muted), `■ job
  j3 timed out after 1h 00m 00s`, `■ job j3 stopped because efrd restarted`, `■ job j3
  stopped: full mode was turned off` (`efr jobs` lists it as `stopped (full mode
  off)`), the stop of the surface guard with what it found (`■ job j3 stopped: it made
  ~/.config/autostart (quarantined) · ./install.sh`, `it changed git settings`, or
  both kinds, `it changed git settings and made ~/.config/autostart`; the `■` in
  `warning`, LN8-Floor 2), and ` · processes of the job may still run` when its end
  named survivors or a lost launcher. `efr history -v` names the rest of the facts of
  the end under its row (`format::jobs::end_details`: the size of the output, `its
  launcher was lost`, how many processes may still run, `efr could not write all of its
  output to the file`, the refusals of efr's proxy, `network: blocked a.test:443 (not on
  the allow list), b.test:443 (not TLS) and 2 more`, from `JobEnded.blocked` and
  `blocked_more`, and the tries that the sandbox refused). A watch batch is one row,
  `↳ job j3 matched: <line>` for one line, else `↳ job j3 matched 20 lines (19 not
  shown): <first line>`, where the count is the first line, the other lines of the event
  and the dropped ones, through `format::one_line`; a held notice says what holds it,
  `· job j7 waits for your next prompt · the hourly limit of all conversations (12) is
  reached` (`HeldReason::words` with the limit and whose limit it is); a send that the
  sandbox refused a running job is `· job j3: 40 s after its start, the sandbox refused
  1 try to reach the network; it still runs`. A row that fits the lane stays whole; else
  it gives way part by part: ` · efr jobs` goes first, then the end of the command is
  cut after a whole word, then `(quarantined)` goes, then the guard keeps only the names
  (`stopped: git settings and ~/.config/autostart`); the matched line is cut after a
  whole word, where a `/` also ends a word (`FAIL src/…`); the reason of a held notice
  goes to a detail row under its text in its short words (`the hourly limit of all
  conversations is reached`); a refused send and a port wrap at their words. Off a
  terminal a row is whole and goes to stderr. On a terminal a job row never stands
  inside an answer: before any text of the answer it stands where it comes, and the
  answer gets one blank row after it; while text of the answer shows, held or
  streaming, the row waits and stands after the whole answer (M3). Each `job_port_forwarded`
  (`format::jobs::forward`, the texts of efrd's notices) is a `·` row:
  `job j1 listens on 127.0.0.1:8765 -> http://localhost:8765` (an address of IPv6 in
  brackets, `[::1]:5173`), with the URL as an OSC 8 link when the output is a terminal
  and links are on, `job j1 listens on 127.0.0.1:8765; not forwarded: 127.0.0.1:8765
  is in use on this machine` (or `... in use by job j2`), `...; not forwarded: efr does
  not forward port 6379 (a service port)`, `...; not forwarded: the job forwards 8
  ports already` and `job j1: port 8765 is no longer forwarded (jobs.forward_ports is
  off)`; an outcome that this build does not know shows `job j1 listens on
  127.0.0.1:8765` without a reason, and the address and the reason go through
  `format::one_line`, also in `efr history`. A call that the user moved to the background
  with Ctrl+B (see "The input row" below) is the row `→ $ make deploy  moved to job j3
  after 42s` (`→` in `accent`, `moved to job j3` in `text`, the rest muted), then the
  muted line of its job 4 columns in, `job j3 · $SCRATCH/jobs/j3.out` (LN5-Long 2, the
  spec row "efr rows"), from the `job_started` that names the call in `moved_from`.
  A notice that rides in the followed turn shows the row of the facts of its source
  event (`format::jobs::riding_rows`), so the notices of the jobs that ended between
  turns open the turn of the next prompt (LN7-Notices "At the next prompt"); a notice
  of an efrd before v0.0.17 has no facts and shows `the model also reads a notice of
  job j3; it is not your input`. A turn that a job notice started, which a prompt of
  this view waits behind, shows one head row in the lane, `↪ job j1: a job notice
  started this turn (not your input)` (`format::jobs::wake_head`, the mark in
  `accent`), after the last of its notices, so it names the jobs of all of them; the
  view knows no title of the conversation. The newest page of the log says so for a
  turn that started before the prompt. Between
  turns, the notices file shows a job's end at the next prompt.
- Each file outside the project that runs code later and that a call of the turn
  changed (`home_file_changed` with `floor`, such as `~/.zshrc` after a floor file edit
  that the reviewer allowed) gets one muted line at the end of the turn, after the
  sandbox's line and before the line of the files that the turn changed and the
  end-of-turn line: `changed ~/.zshrc · efr undo reverts it`. A covered file that the
  changes row of a completed turn lists gets no line: the row names and counts it
  (D42). A file outside the roots that efr could not copy gets `changed ~/.aws/config
  · efr undo cannot revert it (masked)`; the reason comes from the turn's `not
  covered` names, which then leave it out. A covered file that runs no code gets no
  line: the line of the turn counts it.
  A file that several calls changed gets one line (`format::changes::add_home_change`):
  the backup and the real file of the last event count, and it is covered only when
  each event says so. `efr history` shows the same line once, at the first event, and
  none for a covered file that the changes of the completed turn list.
  An event from before the home store names its copy as before: `changed ~/.zshrc;
  backup at ~/.local/share/efr/file-backups/<conversation>/<turn>/1/.zshrc`, or for a
  file that did not exist before `changed <path>, which did not exist before; record
  at <dir>/meta.json`. A file changed through a link names the path that you know and
  its real file: `changed ~/.config/hypr/x.conf (real file ~/dotfiles/hypr/x.conf);
  ...`. The lines come however the turn ended, also after a failure or an interrupt,
  and they show whole, in rows of the screen. `efr history` shows the same line at its
  place in the turn.
- A turn whose end event says that `efr undo` can take it back (`undo.undoable`, only
  after an `auto` turn) ends with `changed 4 files  +12 -3  in eggfriedrice.code and 2
  in ~ · efr undo reverts this turn` in place of the line of the files
  (`format::changes::undo_line`, as pieces: the count in `text`, the counts in
  colour, the rest muted): the files of the roots by their shown names (`a`, `a and
  b`, `a, b and c`; with home files the roots joined by commas), and the home files.
  When the line does not fit the lane, such as at 60 columns, the place goes:
  `changed 213 files  +2 -1  efr undo reverts this turn` (LN8-Refusals 3).
  The count leaves out each file of `changes` that no entry of `undo.roots` counts
  (from v0.0.16 `changes` lists the home files too), so a home file counts once.
  Only home files: `changed 1 file  in ~ · efr undo reverts this turn`. Only moved
  refs, in the form of the changes row (LN7-Ends): `2 refs moved  main, tag v0.0.17 ·
  efr undo reverts them`, the refs by name from `undo.roots[].ref_names` (a branch by
  its name, `tag <name>`, `stash`, `HEAD`, and `(+N more)`); below 80 columns, or when
  the row does not fit the lane, a tag has no word `tag`, and then the names go; from
  an older efrd, which names no ref, `in <root>`. Then `not covered: target/ (ignored, large), refs of app
  (shallow)`, at most five names and `and N more`. These lines show whole, also after a
  failure or an interrupt. Another turn keeps the line of its files. A completed turn
  with a changes row shows the changes row in place of the first of these lines
  (`format::changes::lists_files`); the `not covered:` line stays. When some entries of
  the changes row need `efr undo --force`, because another program or a job also
  changed them (`undo.forced`, LN8-Ends), the hint counts the others for every kind of
  call, `efr undo reverts 2`, and goes when there are none (`changes::UndoHint`, the
  same for the undo line), and the first muted row below names them:
  `also changed by another program · efr undo --force reverts it` when it is all of
  them, else `1 also changed by another program · notes.txt · efr undo --force reverts
  it`. When the row does not fit, the path goes, then `reverts it`
  (`format::changes::forced_row`). Below the changes row (or the
  undo line) a muted row names the files that changed in the turn's roots with no call
  of the turn (`undo.other_files`, LN7-Ends): `1 file changed by another program ·
  docs/shot.png · efr undo leaves it`, or `2 files changed by another program · <first
  path> · efr undo leaves them`. When the row does not fit the window, such as at 60
  columns, the path goes (`format::changes::other_files_row`). A turn where only
  another program changed files shows this row and no changes row. `efr history` and
  `,last` show it too.
- `efr history` shows an undo (`undo_applied`) as one line, such as `undid turn <id>: 2
  files restored, 1 moved to the undo trash, 1 skipped (changed after the turn)`, and a
  redo as `redid the undo of turn <id>: ...`. `--verbose` adds each snapshot:
  `snapshot before the turn of app: 120 files, 3 left out, 45 ms (1a2b3c4)`. efrd
  copies files in the home directory before a call, not before the turn, so a turn can
  have more than one such line: `home copy before a call: 1 file, 10 ms (06fefe4)`.
- An approval with `exit` (an action that leaves the sandbox) shows the whole line of
  the call from its `exit_requested` record instead of the summary, each line of a
  command of several on its own row. A line that runs outside the sandbox also gets
  the risk row `runs with your full rights: files, secrets, network` in the `warning`
  role and `programs:` with every program word as a plain name. A program in a write
  root or changed this turn also shows the path it resolves to and the mark
  `(untrusted: written in the sandbox; in a write root, changed this turn)` in the
  `warning` role; a word that resolves to nothing gets `(not found)`. `why:` names what
  leaves (`write ~/.zshrc`, `network (example.com)`, `sudo (you may need to type your
  password)`); a `privilege` exit with a socket grant, such as docker's, names the
  socket (`the socket /var/run/docker.sock`), because it asks no password and its
  first program can be a wrapper such as `timeout`. A call outside the sandbox that
  may wait for a password at the terminal (an approval with `interactive`, such as
  `rsync` over ssh) also gets the dim row `you may need to type your password`, unless
  its `why:` says so already; a
  call in the sandbox never gets it. Every part passes through `format::one_line`, and
  each line of a command through `format::command_line`, so a control or format
  character shows as a stand-in.
- The reviewer of `auto` (an `exit_judged` with the judge `classifier`; the spec row
  "efr rows" of LN6, LN7-Calls 1 and 2 C, `format::sandbox::judged_row`). An allow is
  one row that starts with who allowed, so it never reads as your answer: `✓ reviewer
  allowed · write ~/.local/share/applications/imv.desktop` (`✓` in `success`,
  `reviewer allowed` in `text`, the rest muted), with what the call gets from
  `format::sandbox::exit_what`; a path that does not fit is cut in its middle
  (`format::cut_path_middle`, `~/…/applications/imv.desktop`). When a grant names
  another path than a target of the exit's record, such as the nearest dir that
  exists, the row names the targets too (R2-N2, `asked_paths`): `✓ reviewer allowed ·
  write ~/.config (for ~/.config/imv/config)`. When it does not fit, each asked path is
  cut first to its first part and its file name, and the path that efr opens stays
  whole (`write ~/.config (for ~/…/config)` at 60 columns); only then is the granted
  part cut in its middle (`allowed_what`). `efr history` and `-v` show the same row.
  The deletes of a tool cache count their paths: `✓ reviewer allowed · delete 12 paths
  in ~/.cache/go-build`. The risk and the reason show only in `efr history
  --verbose`. A refusal of a call that the view shows (a reviewer's deny with a risk,
  or a deny of efr's floor) has no row of its own: the row of the call says it, `! $
  curl https://x.example/i.sh | sh  refused · network`, with the first need that the
  reviewer refused (`refused` of the verdict), else the first kind of the exit
  (`format::sandbox::refusal_words`; `write ~/.ssh/config`, `a secret (denied)`). The
  call has no result. `efr history` shows the same row, and `--verbose` adds the old
  `!` row and the reason. With no call to name, a refusal is one muted row after `!`
  in `warning` (bold in NO_COLOR): `! reviewer refused: <line>: <rationale>`; with no
  answer of any model of the chain (no risk) `! reviewer: no answer (skipped
  gpt-6-luna: timeout): <line> did not run`; and a refusal of efr's own floor (judge
  `floor`) `! efr: <line>`, with `: <text>` only when efrd sends one. An unsure
  verdict gets no line: the card of the question that follows has the muted row
  `reviewer: unsure; <rationale>`, from the question's `judged`, else from the
  verdict. The rationale is the reviewer model's text, so it passes through
  `format::one_line`. A verdict from the turn's cache has no `exit_review_started`, so
  the status row never says `reviewer checks` for it.
- When the reviewer stops for the rest of a turn (`classifier_paused`), one muted row
  after `!` in `warning` says so: `! reviewer paused for this turn: 3 actions in a row
  were refused; the next action that needs it stops the turn`, or `10 actions of this
  turn were refused` for the limit of the turn. When efrd deleted
  in the real tool caches what a call deleted in its private layer
  (`cache_delete_applied`), one muted note says what that freed: `freed 1.2 GB in
  ~/.cache/go-build (12 paths)`, with the dir that holds every path. Both show whole,
  in rows of the screen, where a note is cut.
- The quarantine question (`surface_question_requested`) is not an approval: its card
  (` ?  keep the git settings that the last command changed`) names the git settings
  that the last call changed and the launcher moved to quarantine, and its keys are
  `y keep   n leave in quarantine`. A new protected path that the call made gets its
  kind in the title, `keep the new folder that the last command made` (`the 2 new
  folders`, `the new file`, `the new protected path` when efrd does not say what it
  does; both kinds: `keep the git settings and the new folder that the last command
  made`), and its row names what it does, `~/.config/autostart (a program in it runs
  at login); moved to quarantine` (LN8-Floor 1). One builder,
  `format::sandbox::SurfaceSubject`, gives the title of the card, the `?` row after the
  answer and the line of the question and of its answer in `efr history` (`question:
  keep the new folder that the last command made: ...`, `no answer; the new folder
  stays in quarantine`). Its answer line is `✓ kept` or `✗ left in
  quarantine`. The answer goes with `sandbox.surface_respond` and the question's own
  `QuestionId`; nobody answering leaves the change in quarantine. At the end of an
  `auto` turn, the files that run code later outside the sandbox
  (`turn_surface_report`) show as three dim lines.
- Under `NO_COLOR` the blocks keep their structure and their marks, and the CLI's lines
  keep bold and dim, as the rest of the reply does, without a colour.
- When stdout is not a terminal, the raw markdown is written (with each citation mark
  as ` [n]`), and notes, calls and questions go to stderr, so stdout holds the reply
  alone.
- `RenderOptions` come from the window size (`TIOCGWINSZ` through rustix), `NO_COLOR`
  (no colour), `COLORTERM=truecolor` or `24bit` (24-bit colour, otherwise 16), `TERM`
  and whether stdout is a terminal, the way the terminal counts widths, and the theme
  and the colours from `config.toml`:

  ```toml
  [render]
  theme = "catppuccin-mocha"   # any name efr_render::Theme::from_name accepts, or auto
  theme_dark = "catppuccin-mocha"   # what auto takes on a dark background
  theme_light = "catppuccin-latte"  # what auto takes on a light background
  palette = "~/.config/efr/theme.toml"   # a theme file: [colors] and code_theme
  motion = true                # the spinner and the band of the status row
  turn_summary = true          # the line at the end of each turn
  progress = "auto"            # the progress bar of the tab: auto, on or off
  diff_lines = 20              # no effect since 0.0.16
  diff_lines_long = 8          # no effect since 0.0.16
  turn_input = true            # the input row below a running turn
  bell = false                 # one BEL when a question appears

  [render.colors]
  accent = "#f2c14e"           # "#rrggbb", an ANSI slot 0 to 15, or a name
  code_bg = "#121722"          # a background role: "#rrggbb" only, truecolor only
  ```

  Every colour of a reply and of the CLI's own lines goes through a role of
  `efr-render` (`text`, `muted`, `accent`, `heading`, `link`, `code`, `success`,
  `warning`, `error`, `quote`, `diff.add`, `diff.remove`, `diff.hunk`, and the three
  backgrounds `code.bg`, `diff.add.bg`, `diff.remove.bg`, whose keys are `code_bg`,
  `diff.add_bg` and `diff.remove_bg`; the list of
  `efr_config::COLOR_ROLES` is the same, and a test keeps them equal). The CLI's tones
  (`format::Tone`) map onto roles and the attributes they add, painted through
  `RenderOptions::paint_with`: notes are `muted`, what needs the user's care is
  `warning`, a failed exit code is `error`, and bold stays bold (SGR 1). The tones of
  the design's legend add `Text`, `TextBold`, `TextItalic`, `FailureBold`,
  `AttentionBold` and `Badge` (the question badge: `warning` in reverse and bold, a
  bold `?` without colour). A role takes its colour from
  `[render.colors]`, else from the theme file that `render.palette` names (`[colors]`
  with the same keys), else from the terminal's 16 colours (the accent is slot 3,
  yellow). A `#rrggbb` colour takes the nearest of the 16 colours without truecolor,
  and no colour under `NO_COLOR`. The theme file's `code_theme`, the path of a
  `.tmTheme` file (absolute, `~/...` or relative to the theme file), wins over `theme`
  for code blocks and diffs, and its `code_theme_ansi`, a `.tmTheme` file in bat's ANSI
  encoding, wins in 16 colours. The glyphs of efr's own lines come from one table,
  `efr_render::Glyphs`: Unicode when the locale is UTF-8 (`LC_ALL`, else `LC_CTYPE`,
  else `LANG`, as the zsh plugin reads it), else ASCII (`terminal.rs`). `theme = "auto"` takes `theme_dark` or `theme_light` as
  `EFR_TERMINAL_BG` says `dark` or `light`; the zsh plugin asks the terminal for its
  background once when it loads and sets the variable. Without it, `auto` takes the
  dark theme. `efr` itself sends no query. In Ghostty or Rex outside a terminal
  multiplexer (`TERM_PROGRAM` is `ghostty` or `rex`, in any letter case) widths count
  by grapheme cluster, as these terminals count them with no request (Ghostty has mode
  2027 on; efr sends no `CSI ? 2027 h`); everywhere else by code point. Rex is no
  Ghostty for the progress bar, the desktop notice and the paste. A multiplexer counts widths
  itself and keeps the outer `TERM_PROGRAM`: efr sees one when `TMUX` (tmux), `STY`
  (GNU screen) or `ZELLIJ` (zellij) is set, or `TERM` starts with `screen` or `tmux`. The live zone's rows, the cut of
  a line to the width and the status row use that count.

  `efr-config` reads and checks the whole file with the schema the daemon uses, unknown
  keys refused; the CLI uses `[render]`, and for `efr settings` `permissions.mode`,
  `model.name` and `model.effort`, and warns, without failing, when the file is not
  valid, names a theme `efr-render` does not have, or names a theme file or a code
  theme that cannot be read or used. The layers below apply then. `efr config check`
  and `efr config edit` check the theme names, the theme file and the code theme too.

The input row. When stdin and stdout are terminals and `render.turn_input` is on (the
default), `efr send` and `efr new` read keys for the whole turn into an input row, the
last part of the live zone, below the status row. Inline only: no alternate screen.

- The key thread starts before the prompt goes out and keeps the typeahead
  (`Keys::keep`), so the keys typed between Enter in zsh and the first frame land in
  the row. It turns off the terminal's map of carriage return to newline, so Enter and
  Ctrl+J are two keys, and an escape byte that no other byte follows within 0.1 s is
  Esc. Bracketed paste is on while the row exists (`CSI ? 2004 h`)
  and off on every way out, a panic and SIGQUIT included (`TurnView::restore`).
- The row is `› ` and the text, or the muted hint `enter steer · tab queue · esc
  interrupt · ctrl+o all` while it is empty (D43 of r016); with `render.calls =
  "full"` it ends at `esc interrupt`. A blank row stands above it. While a shell call
  of the followed turn that Ctrl+B can move has shown for 2 s (a short call never
  makes it flash), the hint starts with `ctrl+b background · `. A row too narrow for
  every key drops `tab queue`, then `enter steer`, then `esc interrupt`, then `ctrl+b
  background`, until the rest fit, and the rest keep their order (`input::DROP_ORDER`),
  so `ctrl+o all` stays longest; a row too narrow for the last key cuts it. At 60
  columns with a running shell call the hint is `ctrl+b background · esc interrupt ·
  ctrl+o all`. While Ctrl+O shows the calls in full, the last key is `ctrl+o less`
  (`input::FOLD_OPEN_HINT`), with the same drop order. The hint starts one column
  after the cursor, so the cursor stays on a blank cell and does not cover a letter of
  the hint; efr never
  changes the cursor shape. Typed text starts at the cursor. A long text goes on in
  the next row, at a grapheme cluster, by the width that the terminal counts; at most
  five rows show, the ones around the cursor. The cursor waits in the row where the
  next character goes (`live::Cursor`); the next frame starts there and moves up only
  over the rows above it.
- `row.rs` edits the line (Ctrl+X, Ctrl+B and Ctrl+O only say that the stop key, the
  background key or the key of the full form was pressed): printable text and UTF-8,
  Backspace and Delete (one grapheme cluster), Left and Right (also Ctrl+F; Ctrl+B
  does not move the cursor), Home and End, Ctrl+A, Ctrl+E, Ctrl+U (to the start of
  the line), Ctrl+K (to its end), Ctrl+W (the word before the cursor), Alt+B and
  Alt+F, Ctrl+J and Alt+Enter (a newline), and a bracketed paste, whose newlines never
  send. A tab shows as a blank and another control character as its stand-in. The row
  drops each OSC, DCS and APC string to its BEL or `ESC \`, and any other control
  character ends such a string, so a late reply of the terminal, such as a clipboard
  reply, is never typed into the row.
- Enter sends `turn.steer` for the followed turn with `if_late` set to queue it as
  `prompt.send` would, with the context, the last command and the settings that the
  plugin handed over. An empty Enter does nothing. Tab sends `prompt.send` to the
  conversation, queued behind the running turn. Alt+Up sends `prompt.withdraw` for the
  newest prompt that this view queued and puts its text into the row, after the text
  there on a line of its own. A prompt that already started (`conflict`) stays in the
  list with a note, so the view follows it until it ends; one that the daemon does not
  know (`not_found`) leaves the list. A send that fails puts the text back and says
  why.
- Ctrl+X asks to stop the newest running background job of the conversation. The
  view follows the conversation only from its prompt on, so `jobs.list` names the jobs
  first; with no running job, a muted note says `no job runs`. Else a card asks `? stop
  job j3 (npm run dev)` with the keys `y yes · n no`: `y` sends `jobs.stop` and leaves
  `✓ stopping job j3`, `n` or Esc leaves `✗ job j3 runs on`, and other keys wait. efrd
  answers `jobs.stop` when the job ended, so the loop waits for the answer beside the
  events, and the end shows from the job's `job_ended`; a refusal shows `job j3 was not
  stopped: <reason>`. A dropped request is cancelled on the daemon, so when the turn
  ends first, the command waits up to 10 s for that answer before it ends. A question
  of the turn takes the keys from this card. The key
  never interrupts the turn, and Esc never stops a job.
- Ctrl+B moves the running shell call of the followed turn to the background as a
  job, whatever the row holds: the row keeps its text, and the turn goes on at once.
  In tmux, press Ctrl+B twice (tmux's own key). The key acts only on a `shell` call of
  the followed turn that runs, does not start a job and waits for no approval; with
  no such call, the key acts on the call whose command was left running in the hidden
  shell, while that command waits for nothing (OQS16, `TurnView::background_call`
  from the view's `Left`); with neither, a muted note says `no running shell call or
  command left in the hidden shell to move`. A call of the turn that the followed prompt waits behind,
  such as a turn that a job notice started, is not one: the view may not have seen
  its start. The key sends `call.background` with no `confirm`. efrd moves a call in
  the sandbox at once, because it keeps its sandbox, and answers `moved`: the key
  press is the answer, also in `cautious` and `manual`. For a call outside the
  sandbox (an approved exit, `cautious`, `manual` or full mode) efrd answers a
  preview, and a card asks `? move this command to the background` with the lines of
  the command, `it keeps running with your full rights after the turn, for up to 60
  minutes` in the `warning` role, one muted row `as a job: ...` for each exit of the
  job decision, and the keys `y move · n no`. `y` leaves `✓ moving the command to the
  background` and sends `call.background` again with the preview's token in
  `confirm`; `n` or Esc leaves `✗ the command runs on here` and sends nothing; other
  keys wait. When the call ends while the card asks, the card leaves `✗ the command
  ended; nothing moved` and the keys go back to the row; when it begins to wait for
  input, the card leaves `✗ the command waits for input; nothing moved` and the answer
  line takes its place. Ctrl+B also acts while efr holds the keys for the call (a call
  allowed here that may ask for a password, an output line that looks like a password
  prompt, or the time after a password answer): it is no character of a password, and
  after the card the keys go back to the call as they were held, so text typed for the
  call never lands in the row. At the answer line of a call that waits for input,
  Ctrl+B sends nothing: a muted note says `the command was not moved: the command
  waits for input; answer it first`, and the key never goes into the answer. A
  refusal of efrd shows `the
  command was not moved: <reason>`, such as `the command waits for input`. efrd
  answers once it recorded the job, so the loop waits for that answer inline, at most
  15 s, and then says `efrd did not confirm the move; efr jobs shows whether it
  moved`. A question of the turn takes the keys from this card too. The key never
  interrupts the turn.
- Esc sends `turn.interrupt` with the unread steers of this view (`resend_steers`),
  this terminal's context, last command and settings for them (`resend_as`, as Enter
  sends them), and the prompts that it queued (`withdraw`). The prompts that the
  daemon took back come into the row after its text; the steers that it sent again
  become a prompt that runs next, with the note `interrupted to send your message`.
  The note waits for the end of the interrupted turn, so it comes after the call that
  Esc stopped and after the line of the end. When the followed prompt still waits
  behind another turn, Esc takes it back with `prompt.withdraw` instead, with the
  prompts after it: the newest first and the followed one last, so none of them can
  start in between. When the followed one started meanwhile (`conflict`), Esc
  interrupts it as above. A turn that Esc stopped, and after which nothing runs, ends
  the command as Ctrl+C does (exit 130, no message).
- Ctrl+C with text in the row clears the text. On an empty row it interrupts the turn
  and ends the command as before. It sends the unread steers of this view as
  `withdraw_steers` and the prompts that it queued as `withdraw`, which would run with
  nobody to follow them. Only the texts that the result names go back to the shell: a
  steer that it does not name was read by a model call, or stays part of the turn.
  When the followed prompt still waits behind another turn, Ctrl+C takes it back as
  Esc does, with the prompts after it, and their texts go back to the shell. When no
  answer comes in 3 s, or the connection ends before the last answer, nothing says
  what the daemon took back: the followed prompt that did not start, the unread
  steers and the queued prompts of this view all go back to the shell, with a note
  that efrd may still run them. A late `steering_withdrawn` would otherwise keep a
  steer from every model call and from the shell.
- Above the status row, each unread steer of this view shows as `↳ steer  <first
  line> · not read yet` and each queued prompt as `↳ queued  <first line>`, muted, at
  most 3 rows, then one row `↳ 2 more queued` (TM-Live 19); a steer that came too late
  is a queued prompt with ` · too late to steer, waits in the queue`. When
  `steering_delivered` names a steer, it goes to the scrollback as `› <text>`, the mark
  in the `accent` role and the text in the `text` role and bold, later lines two
  columns in, with one blank line above and below it (TM-Legend 27, TM-Sequence 12),
  and this view's own `turn_steered` gets no note. A queued prompt goes to the scrollback the
  same way when its turn starts.
- The view follows each prompt that it queued after the turn before it: the turn's end
  line, then the status row says `waiting for the running turn` until the next one
  starts. The command ends when the last one ends (`turn_completed`, `turn_failed`,
  `turn_interrupted`, `turn_cancelled` or `prompt_withdrawn`), with the exit code of
  that one; an earlier failure is a note. Steers that no model call read when their
  turn ended, and a queued prompt that a restart cancelled, come back into the row.
- A question, an answer line and the keys that an allowed call keeps take the keys
  first: the row hides, keeps its text, and comes back after. The keys typed before
  the question appeared go into the row: those that the reader queued, and those still
  in the terminal (`KeyReader::mark`). The mark counts them at once: the keys that
  the key thread took and the bytes that wait in the terminal (`FIONREAD`), in that
  order, and count again when the thread read a key meanwhile. So the count is never
  too high, and a key that the thread reads a moment after the question showed never
  goes into the row. A paste that the question cut goes on into the row until its end, for
  at most 1 s; then the row ends it with the text that came. A key among them that
  would send stays text there. When the keys come back, the row drops an escape
  sequence that the question cut. Before the keys go back to the row after an answer line, a call that
  asked for a password or the keys it kept, the reader throws away what is still
  unread (`KeyReader::flush`), so the rest of a password never lands in the row. The
  flush wakes the key thread, which does it at once. A key that the thread read just
  before it woke can go too: the thread cannot tell it from a key typed before.
- While the last line of a running call's output looks like a password prompt
  (`efr_protocol::looks_secret`) and the daemon reported no wait yet, the keys do not
  go to the row: they wait in a line that is never shown or sent, and Enter there
  does nothing (`Ask::Retain`, as for a call allowed here). The row hides meanwhile.
  The keys typed before the prompt showed stay the row's (the mark). A visible wait
  of the call takes that line as its answer line (not shown when it looks secret); a
  hidden wait, a new last line and the end of the call throw it away, zeroed. The
  daemon reports a wait only after a quiet time (about 1 s for a hidden one), and the
  output shows the prompt earlier, so without this a password typed at once would
  land in the row, and Enter would send it as a steer. Only an open last line holds
  the keys: a line that ends with a line break, as in the output of `grep password`,
  is not a prompt, and the daemon too tests only the line that the cursor is on.
- When the connection to efrd ends while the row exists (efrd restarts, the socket
  breaks), the view says so in a note, connects again as the command did (60 tries,
  0.25 s apart), and subscribes after the last event that it showed. The
  `turn_cancelled` events of a restarted efrd then put the texts of the cancelled
  prompts and of the unread steers back into the row, as for any cancelled turn. A
  steer or a prompt from the row whose answer was lost goes again with the same
  command id, so efrd answers from its receipt when it took the first one, and the
  text never goes twice. Ctrl+C, SIGTERM and SIGHUP stop the wait for efrd at once,
  and the text of that steer or prompt goes back to the shell. A restart ends the
  stream and then the connection; the end and the loss count against limits of their
  own (3 each, until the next event), so a restart counts once. A daemon of another
  protocol stops the tries at once. When efrd does not come back, or ends the
  subscription for good, the followed prompt that did not start, the unread steers
  and the queued prompts of this view go back to the shell with a note, because
  nothing says whether they will run. Without the row, a connection that ends is the
  command's error, as before.
- The gap of a subscription. The follow subscribes after the last event that it
  showed: first after the prompt's event, then again after an overflow or a new
  connection. When the gap is more than 128 events or 1 MiB, efrd sends a snapshot of
  the newest events with a `history_cursor`. The view then reads the events that the
  snapshot left out with `conversation.history` from that cursor, in pages of 128,
  back to the last event that it showed, and shows them first, in order. So each
  event shows once, also an event over 1 MiB, which no snapshot holds. efrd fails a
  page that is larger than one frame (16 MiB), so the view asks for that page again
  with half as many events and keeps that size for the rest of the gap. A lost
  connection during the read is a lost connection of the subscription; another
  refusal leaves the note `efr could not read the events before these: <message>`, and
  the view goes on with the events that it has. `efr shell` does not read the gap: it
  needs only what changed after `shell.status`, which are the newest events.
- At Ctrl+Z the terminal gets back the settings that it had before the key mode, on
  the thread of the follow and before the process stops. After `fg` the reader sets
  its mode again and the next frame turns bracketed paste on again.
- When `efr` ends, the text that is still in the row, with the keys that the reader
  did not hand over yet, goes back to the shell (`draft.rs`). The reader also hands over
  the keys that it reads until it stops (`KeyReader::stop_keeping`), so a key typed as
  the turn ends is never lost; the keys typed after that stay for the shell. The text is
  written to
  `EFR_DRAFT_FILE` as UTF-8, mode 0600, without a final newline, in a directory that it
  creates with mode 0700 when it is missing. The plugin's precmd puts it on the command
  line as `, <text>`. Without the variable, or when the write fails, one muted note
  `not sent: <text>` shows it. This happens on every way out: the end, Ctrl+C, Esc,
  SIGTERM and SIGHUP, an error, and a failure before the turn is followed.

With `render.turn_input = false`, or without a terminal on stdin or stdout, no key is
read for the row and everything below works as it did before the row.

Approvals show inline. When stdin is a terminal, `y` allows and `n` denies with one key:
a named thread puts the terminal into non-canonical mode without echo, discards keys
typed before the question, and restores the terminal before the command goes on or
exits. Without a terminal on stdin, the question waits for another client (the phone).

An exit question whose daemon offers an always rule (`ExitInfo.always`, phase E) also
takes `a`: its keys row is `y allow   n deny   a always…`. `a` does not answer at once.
The keys row becomes the confirm, two rows with the rule through `format::one_line`:
`always saves the rule  write under ~/notes`, then `y save the rule and allow   n back`
(TM-Questions 4), and the reader takes a new mark
(`KeyReader::mark`): a key typed before the confirm showed answers nothing and goes
nowhere. Then `y` sends `allow_always`, and any other key, Esc too, shows the question
again with no answer. The answer goes before the card gives its place: when efrd
refuses it (`forbidden`, `invalid`), the question stays open, a note says why, and the
keys row is `y allow   n deny` again. A question that offers no rule, and the
quarantine question, ignore `a`. On a terminal the answer line waits for what came of
the rule (`always_rule_saved`), and the two make one line: `✓ allowed always · saved as
sandbox.allow[2]: write under ~/notes`, `✓ allowed always · rule not saved: config.toml
is read-only; the command ran once`, or, when efrd wrote the rule but did not read the
file again in time, that a later command can ask once more. When stdout is not a
terminal, the answer line `✓ allowed always` comes first, then one line of the rule,
and the first rows of the call wait for that line. A call that an always rule covers asks nothing: one dim line,
`allowed by your rule sandbox.allow[2]: write under ~/notes: ~/notes writable` (what the
call got after `: `, as for an allow of the reviewer), comes before its rows, as
a reviewer's allow does, and `efr history` shows the same line.

Answers to a running command work the same way. `conversation.subscribe` sends
`answers_input: true` exactly when stdin is a terminal, so the daemon knows that a
person here can type. When `tool_call_input_changed` says that the running call waits
for input, the key thread starts (and discards typeahead), and the live zone shows the
command's prompt (its last output line), then the answer line in place of the input
row (TM-Live 21-23, `follow/view/waits.rs`): `?` in the `warning` role and bold, what
the command waits for in the `warning` role, two spaces and the keys muted, then `› `
in the `accent` role and what is typed. The program that the line names is the first
word of the call's command, such as `sudo`:

- `hidden` (echo off: `sudo`, `ssh`, `passwd`): `? password for sudo  typing is hidden ·
  enter answers`, and nothing typed is shown, not even dots. Echo being off is all
  that is checked: the prompt text comes from the command, so a program that fakes a
  `sudo` prompt would read the answer and could print it.
- `visible` (a `[Y/n]` question): `? the command waits for input  enter answers · ctrl+c
  stops the command`, and the CLI echoes what is typed. On a plain terminal the echo
  puts it in the output; behind a relay such as `sudo`'s own pty, the program on the
  inner terminal decides whether it is shown, and a password prompt of a program there
  counts as `visible` too.
- `visible` with `looks_secret` (a password prompt behind a relay, such as `ssh` or a
  `sudo -u` that runs `passwd`): `? looks like a password behind ssh  typing is not
  shown here; ssh decides the rest`, and the CLI shows nothing of what is typed. The
  answer still goes as a visible one, and keys typed while the call asks nothing more
  are thrown away until it completes, as for a hidden answer.
- A call in the sandbox (`launch` is `contained` in its `tool_call_started`) never gets
  an answer that may be a secret, because a prompt there can be a fake: a `hidden` wait
  and a `visible` wait that `looks_secret` show one note, `sandbox: the command asked
  for a password; efr does not type secrets into the sandbox`, and no answer line.
  efr-shell stops such a command at once. Only a plain `visible` wait asks. Such a call
  never offers `Ctrl+\` for a manual line either.

Printable text is added, Backspace removes one character, Ctrl+U clears the line, arrow
keys and other escape sequences are ignored, and Enter sends the line with
`input.respond` (an empty line too: it takes a question's default). After a visible or
manual answer is sent, a dim note says `answer sent`. A password (a hidden answer, or
a visible one behind a relay that looks secret) gets no note: the line under its
prompt said how it goes, and the command's own output shows what came of it. When the
daemon answers `conflict` or `not_found`, a note says that the command no longer waits
and nothing was sent. A wait of `none` or the
call's completion stops the key thread and drops any unsent text. A call that asked for
a hidden answer is the exception: until it completes, the key thread keeps running and
throws keys away, so a password typed again while `sudo` checks a wrong one neither
shows nor waits for the shell. A key thread that read an answer line discards unread
input before it restores echo, also when the turn ends or Ctrl+C ends the command. The
line is an `answer::AnswerLine`: at most `efr_protocol::InputRespond::MAX_TEXT_BYTES`
bytes, allocated once at that size, never in `Debug`, and zeroed when it is cleared,
sent or dropped; a hidden one never reaches the view, a log or a note. The copies of a
typed answer that are zeroed: the line (with the bytes that Backspace removed, at the
next clear, send or drop), the `SecretText` it becomes, and the encoded request frame
once it is written (`efr_transport::client`). The copies that are not: each key's byte in the key
thread's one-byte read buffer and in the key queue, the pieces of the frame that the
JSON encoder's growing buffer leaves in freed memory, and the frame's copy in the
connection's write buffer, until later frames overwrite it or the connection ends. When
stdout is not a terminal, the prompt and how to answer go to stderr once, and a visible
answer is echoed there on a line of its own after `› ` as it is typed (Backspace and
Ctrl+U erase what they remove); a hidden one never is. A prompt that waits behind
another turn counts as a person who can answer, so until its own turn starts it shows
the running turn's last output line and asks for the input that turn's command waits
for, also one asked before the prompt (found on the newest page of the log, as approvals
are). Without a terminal on stdin, one dim note says that the command waits for input
that `efr` cannot ask for here. Full-screen programs need an attach, which comes later.

Keys typed ahead are kept for a call that may wait for input, but only for one that the
user allowed here: when `approval_requested` carries `interactive` (the call may wait
for input at the terminal, such as `sudo`) and the `y` comes from this terminal, the key
thread that read it goes on, and every key typed while the call asks nothing goes into
a pending `AnswerLine`, without echo, never shown and never sent, with Enter dropped.
When the call reports a `visible` wait, the pending text (with the keys still queued)
starts the answer line: shown for a plain question, not shown when it `looks_secret`,
where a dim note says how many characters the line starts with and that Ctrl+U clears
them, since a stray key in front of a password would fail it unseen.
The user still presses Enter once the question is on the screen, so a `y` typed ahead
of a `[Y/n]` waits in the line instead of being sent blind. A `hidden` wait drops the
pending text, zeroed, and starts an empty line; so does a manual line. A wait that ends
keeps the keys for the call again, unless it asked for a password, which keeps them
being thrown away as above. A manual line that closes, sent or not, may have held a
password too, so from then on the call's keys are thrown away instead of kept, and
`Ctrl+\` still opens the next manual line. The call's completion, the turn's end or another approval
drops the pending text and stops the key thread, which discards unread input first.
Keys typed outside such a call, or during a call allowed elsewhere or that waits for
nothing, go to the input row, or without it stay typeahead for the user's shell as
before.

A command can also wait for input without a prompt that the daemon can see, such as a
program that reads a line after printing a newline. `efr` must not send keys to a
command just because it is silent: text typed then goes to the input row, or without
it stays typeahead for the user's shell. So
while a shell call of the followed turn runs, reports no wait, no key is read for it
and keys can be read here, ten seconds without output (`follow::SILENCE`, timed on the
injected clock from the call's last output, wait or answer) bring one dim line: `no
output for 10s · ctrl+\ types an input for the command` (TM-Live 24). Only while that line
is shown does `efr` take SIGQUIT (`quit.rs`): `Ctrl+\` opens an answer line, which goes
with `input.respond` `manual: true` (`? an input for the command  typing is not shown
here · ctrl+\ cancels`); after one answer the keys stop and the silence
starts again. The line is never shown as it is typed: no prompt was reported, so
nothing tells whether the command asks for a password (behind `ssh`, a remote `sudo`
prompt reports no wait), and the program's own echo still shows in its output tail.
Only a call whose `tool_call_started` carries `manual_input` offers the line; the
daemon leaves it off for a call whose command types into a shell that reads command
lines, where a manual answer would run as a command line. `Ctrl+\` again closes the
line unsent and brings the offer back. Output, a wait or an approval takes the offer
away. `efr` also takes SIGQUIT while it reads keys (an approval, an answer line), where
the default action would end it with the terminal left without echo; a press there
does nothing. Any other SIGQUIT keeps its default meaning: tokio's handler
stays installed once the key was first offered, so the listener does the default
action itself (`signal_hook::low_level::emulate_default_handler`), and `efr` ends by
SIGQUIT as it would without a handler. The terminal throws away typeahead when it
turns `Ctrl+\` into the signal, as it does for Ctrl+C. A call that the user approved
because it may wait for input keeps running past the model's timeout while this
terminal follows (`shell.interactive_timeout_minutes`); an answer after the call
completed is refused as `not_found`, which the CLI shows as the note that the command
no longer waits.

A command can go on in the hidden shell after its call answered the model, such as
after its timeout (`left_running` on `tool_call_completed`). The shell then takes no
other call until the command ends. The view shows it so:

- The call's row has `→` in the accent role in place of the check mark and ends with
  `still runs in the hidden shell`, muted, with the last lines of its output under it.
- `shell_command_detached` and `shell_command_input_changed` belong to the conversation,
  so they show while the view follows any turn of it. They and the call's completion
  come in either order; the view links them by the call id. While the command waits for
  input and keys can be read, an answer line asks for it as for a running call: a muted
  row `the hidden shell: <command>` with who approved the call (`you approved it`,
  `your rule allowed it`), the prompt row that the daemon read from the screen, muted
  and four columns in, and the answer line with its own keys, `enter answers · ctrl+c
  stops the command, not the turn`, then `› ` and what is typed. The answer
  goes with `input.respond` and the call's id. Ctrl+C there sends `shell.interrupt` for
  that call; a refusal, such as `the shell itself holds the terminal`, is a note. A
  command in the sandbox never gets a hidden answer, an answer to a wait that looks
  secret or a manual one: that wait is a note.
- The answer line takes the place of the input row at once, and an approval or another
  question takes the keys from it until it is answered. A call outside the sandbox that
  may ask for a password (its approval said `interactive`), or that asked for input here,
  holds the keys from its completion until its first wait is known, and a command that
  asked for a password holds them while it runs: what is typed then is thrown away. So a
  password typed for it never goes as a steer and never lands in the row. The text of an
  answer line never goes back to the shell; only the row's text does.
- `shell_command_ended` is one dim note, such as `rsync -a ... ended in the hidden
  shell` or `efr stopped rsync -a ... in the hidden shell: nobody answered its input in
  time`, and the line goes.
- At the end of the last followed turn, when the command still runs, one line says so:
  `the hidden shell still runs: rsync -a ... (it waits for a password)`. The word
  `password` shows only for a command outside the sandbox whose wait is hidden or looks
  secret; any other wait is `(it waits for input)`. When the wait can be answered here,
  `efr` does not end yet: the answer line stays, with `enter answers · ctrl+c stops it ·
  esc leaves it`, until the wait ends, the command ends, or Esc, which leaves the command
  waiting. Otherwise the line adds `· ,shell answers or stops it` and `efr` ends.
- Every text that holds the command or its prompt row goes through `format::one_line`.

Ctrl+C sends `turn.interrupt` for the followed turn and then ends the command (exit
130); the daemon stops the model and any running command. When the daemon stopped
the turn, the view follows it to its end before it ends the command (D7 and D27 of
plan r017 slice 2, `Follower::interrupt`): the row of the call that the interrupt
stopped stays (`Outcome::Interrupted`: `■ $ rm -rf dist node_modules/.cache
interrupted · 2s · deleted 212 files`, ASCII `#`), the changes row and the end row
`■ interrupted  9s · ctx 4%` follow, and no note. The end of that call
(`tool_call_completed` with `interrupted`) waits for the end of the turn, whose
`stopped_call` says what the call changed; the time goes first when the row does not
fit, then the command is cut in its middle (`format::cut_command`). `efr history`
writes the same row. The answer and the end share one wait of 3 s from the key
(`INTERRUPT_TIMEOUT`). Without the end in time, or at a second Ctrl+C, the view
closes with the row of the stopped call without its fact, then the note
(`interrupted after 2.3s`), as before. With the input row, it
first clears the row's text, and it takes back the prompts that the row queued and a
followed prompt that still waits (see above). Without the row, a followed prompt that
still waits behind another turn is not interrupted, and the CLI says so. During a login, Ctrl+C
closes the connection. What arrived stays on the screen.

SIGTERM (`kill`, `timeout`) and SIGHUP (the terminal closes) while a turn is followed
end the command with a last frame, which shows the cursor again and clears the
progress bar. Then the signal takes its default action, so the shell sees the signal.
The turn goes on in its conversation.

Exit codes: 0 success; 1 the daemon failed the request, the turn failed or was
interrupted elsewhere, the connection broke, or a config file has an error; 2 a usage
error; 3 no daemon listens, also because the socket path is longer than a socket
address holds; 130 Ctrl+C, or Esc in the input row when the turn that it stopped is
the last one; the signal itself (128 and its number in the shell) for
SIGTERM and SIGHUP during a turn.

An error outside a turn is `efr:` in `error` bold and the message in `text`, then, 2
columns in on a row of its own, what fixes it (`error::Fix`): a command alone in
`code`, so a double click copies it, or a muted sentence. A failure that a first run
meets gets the command that fixes it: no daemon (`systemctl --user start efrd`), a
turn that fails as `unauthorized` because the provider has no usable credentials
(the login of the provider: `efr login openai`, `efr login openai-api` or `efr login
anthropic-api`, with `--account` for an account), a turn that fails as `invalid` because the provider does not
serve the model (`name` under `[model]` in the daemon's `config.toml`, then a restart),
a daemon that does not answer (`journalctl --user -u efrd`), a socket path too long
for a socket address (a shorter `EFR_RUNTIME_DIR` or `EFR_HOME`), a missing
`XDG_RUNTIME_DIR` or `HOME` (`EFR_HOME` replaces both), and `efr` and `efrd` from
different builds.
`efr status` adds the login line on stderr when the active provider is not logged in
or its provider refused its key. A prompt that efrd refuses says the daemon's reason
as it is: a `[model] name` of another company names the fix, and a Claude model list
that efrd could not fetch names the cause or the login.

Logs go to stderr, filtered by `EFR_LOG` (default `warn`, because stderr shares the
terminal with the reply).

The code of a turn's look is split so that each part has its own files.
`follow/view.rs` holds the `TurnView` struct, the routing of each event
(`turn_event` is a short match), the frame and the live zone (`draw`, `live_body`).
`impl TurnView` blocks next to it hold the rest: `follow/view/calls.rs` (the start,
the output and the end of a tool call and the block it leaves), `asking.rs` (the
questions, their answer lines, the reviewer's verdicts and the always rules),
`ending.rs` (the start and the end of a turn and a compaction) and `waits.rs` (a
command that waits for input and the texts of each wait). `follow/view/fold.rs` holds
the run of folded calls (`Fold`); `format/fold.rs` holds the proof (`Proof`) and the
row of a run (`row`), which `efr history` uses too. `format.rs` keeps the tones,
the spacing and the small text helpers, and re-exports `format/call.rs` (the text of
a call), `format/ending.rs` (the lines of the end of a turn) and `format/status.rs`
(`efr status` and the other listings). `format/route.rs` has `model_line`, the seam of
the `⇄` line of a switch of model, which gives no piece yet. `format::Spacing` has the
design's kinds `Row`, `Steer` and `End` next to today's: no blank line between rows,
one between rows and prose, one above and one below a steer, one before the end lines
and none between them, none after the prompt line. `format::own_line` is the one
helper of the CLI's own lines, such as those of `efr push test`: painted on a
terminal, where a line wider than the screen goes on 2 columns further in. The texts
of a span (`4m 12s`), of the end of a turn and of a size (`2.1 MB`) come from
`efr_stdx::text`, so efrd and `efr` write the same words.

Attachments (ADR 0026, `docs/use/attachments.md`):

- `attach.rs` reads the `@path` words of a prompt (`@` at the start or after a blank,
  then an absolute path, `~/`, `./`, `../` or a path relative to the shell's
  directory; quotes and a backslash escape; a word that names nothing is tried once
  more without `.,;:!?` at its end). A word that names no regular file stays text, with
  a note only when it looks like a path. The sent text keeps each word as typed, but a
  clip file below `CLIPS_DIR` of the state root (`<shell>.<n>.<ext>`) goes as
  `@paste-<n>.<ext>` (`ClipName`, which `efr clip` also writes). A steer reads the
  words only for the note `attachments go with a prompt, not with a steer`
  (`attach::names_file`).
- `attach/upload.rs` uploads each file in chunks of `chunk_bytes` with
  `attachment.put` (origin `path` with the absolute path, or `clipboard` for a clip),
  then sends `prompt.send` with the upload ids, all on one connection. On an error
  after an upload it sends `attachment.discard`. On `not_found` with `missing_uploads`
  it uploads those files again and sends again, at most 3 times
  (`CliError::UploadLost`, `the upload did not arrive`). A file that cannot attach
  sends nothing: `CliError::NotAttached` prints its reason and exits 2 with no more
  text. It removes a clip file after the prompt went. A refusal whose `data` is
  `SecretFile` prints `not attached: <path> is a secret file.`
- `clip.rs` is `efr clip` (hidden, ADR 0027), which the widget of the paste event runs
  with the event in `EFR_CLIP_EVENT`. It opens `--tty` itself with no echo, no line
  editing and no signal keys (its `Terminal` puts the settings back when it drops),
  asks for the best image type and `text/plain` in one read with the password and the
  name `Paste event`, and reads the reply with `Packets` (OSC 5522 packets and the
  keys between them) and `Reply` (the deadlines 3 s to the first byte, then 1 s
  between bytes and 30 s from the first byte; the size limit
  `attachments.max_file_mib`, Ctrl+C). Keys typed before the reply start no deadline.
  Over a limit it reads on and drops the rest to `DONE` or 0.5 s of quiet. An image,
  and a text over 16 KiB, go to `<state>/clips/<shell>.<n>.<ext>` (0600, dir 0700; at
  most 10 for each shell, none older than 1 day). It prints `<kind> NUL <text> NUL
  <keys typed meanwhile>`, with the kinds `file`, `text`, `error`, `failed`, `off`,
  `wait` and `none`. With no byte in 3 s and the hidden `--can-wait`, which the
  plugin passes, it answers `wait` and the row of LN7-Attach (the separator from
  `Glyphs`); with no `--can-wait`, as from the plugin of 0.0.16, the read fails as it
  did then (`Asks`). `--wait` then sends no read (the password of a paste
  works once) and waits up to 120 s for the reply, and a lone Esc (no byte after it
  for 0.2 s) or Ctrl+C answers `none`. An `EPERM` under 250 ms after the read is the
  policy `clipboard-read = deny` (`off`); a later one, or one in the wait, is a click
  on Deny (`error` with the board text, and the paste stays on). A reply with no data
  for a listed image and no text is `error` with its own text, not the text of an
  empty clipboard. `--drain` reads a late reply to its end and prints an
  empty kind.
- `format/attach.rs` writes the rows of a prompt with attachments (the kind, the name,
  the pixels of an image, the size, `as a path`, all in `muted`) and the rows of
  `attachments_withheld`. A file that goes as a path says why after ` · `: the words of
  `AttachmentReason::words` with the `reason_limit` of its event, or for a file that
  the turn's model does not read, `efr_protocol::unread_words`; a broken image has the
  kind word `image`. When a chip says why, each file has its own `@` row and a row
  wider than the lane breaks before `as a path`; else the chips are one comma row that
  breaks only between two chips. Each next row starts 2 columns in, and off a terminal
  no row breaks (LN7-Attach). The name is an OSC 8 link to the copy
  (`efr_render::file_url_exact`), but with OSC 8 off or over SSH (`TermFacts::ssh`, the
  `SSH_CONNECTION` of the `efr` that prints). `follow/view/ending.rs` holds the row
  with the `⇄` line of the turn's start, and the follow view starts at the seq before
  the prompt's event (`Target::after`), so it reads `prompt_queued`. `efr history`
  writes the same row.

## Tier

Tier 4: a binary.

## Allowed dependencies

`efr-transport` (its `client` module, the protocol client), `efr-config`
(`config.toml`), `efr-render` (markdown to ANSI), `efr-protocol` (the wire types) and `efr-stdx` (paths, `Clock`, `Rng`, `EFR_*` variables, named
threads, `process::command`). `xtask/src/deps.rs` holds the allowlist. Not
`efr-transport`, not even in tests: the fake daemon of the tests speaks
`efr_protocol::framing` directly. Tests also use `efr-test-support` (a dev-dependency)
for `Wait`, which waits for a key thread, a view or the daemon's notice with a real
time limit, and for `TestClock`, which moves the frames and the ticks only when a test
moves it.

Third-party crates: `clap`, `tokio`, `futures`, `serde`, `serde_json`, `toml` (strings
in the output of `efr config show`), `jiff`, `rustix` (window size, termios, ttyname), `unicode-width`
(column alignment of listings and the echo of an answer), `unicode-segmentation` (a cut
to the width never splits a grapheme cluster), `tracing`, `tracing-subscriber`, `thiserror`, `zeroize` (the answer
line), `signal-hook` (the default action of SIGQUIT, SIGTERM, SIGHUP and SIGTSTP once
`efr`'s own handler is installed, without unsafe code), `qrcode` (the pairing code of `efr device add`,
without its default features, so with no dependency of its own).

`NO_COLOR`, `TERM`, `COLORTERM`, `TERM_PROGRAM`, `TERM_PROGRAM_VERSION`, `TMUX`, `STY`,
`ZELLIJ`, `WT_SESSION`, `SSH_CONNECTION`, `LC_ALL`, `LC_CTYPE` and `LANG` are read in
`terminal.rs` with `std::env::var_os`, and `VISUAL`, `EDITOR` and `HOME` in
`context.rs`: they are terminal and POSIX
conventions that `efr_stdx::env::Var` does not name. `FZF_QUERY` and
`FZF_PREVIEW_COLUMNS` are read in `context.rs` too: fzf exports them to the commands of
the picker of `,resume`, and the query reaches `efr search` there, never in its
arguments. `PATH` is read in `context.rs` only to find `fzf` for that picker; an entry
that is empty or not absolute is skipped, so a file of the current project never runs.
fzf gets `SHELL=/bin/sh` and none of `FZF_DEFAULT_OPTS`, `FZF_DEFAULT_OPTS_FILE` and
`FZF_DEFAULT_COMMAND` of the user, which could make it a popup or a full screen.
`OPENAI_API_KEY` and
`ANTHROPIC_API_KEY` are read in `context.rs` (`ProcessKeyInput`) only for
`efr login ... --from-env`, into a buffer that is zeroed when it is dropped: they are
the providers' conventions, and the daemon never reads them. `HOME` shortens the paths of the
sandbox's lines to `~/...` and expands a leading `~` in the paths of the theme file.
`EFR_TERMINAL_BG` is read through `efr_stdx::env`.

## Invariant

- No business logic: the daemon decides; `efr` turns arguments into protocol calls and
  replies into text. It never writes the daemon's database or credentials, and the
  login runs in the daemon.
- `output.rs` is the only module that writes to stdout or stderr.
- efr is not a TUI: no alternate screen, no full-screen view, no footer that stays,
  and committed output is written once and never redrawn. Only the live zone changes,
  and the status row goes before the prompt comes back. No terminal query is sent, and
  no key is read for the status row or a frame. The optional picker of `,resume` is
  fzf, inline below the command line, never full screen, and it clears its rows when it
  ends; fzf, not efr, may ask the terminal for the cursor position. efr starts no key
  thread and sets no terminal mode while fzf runs.
- The cursor is never left hidden on a way out that efr controls, and `output.rs`
  keeps the bytes that undo the view's changes for a panic and SIGQUIT.
- The terminal is never left in non-canonical mode: every path out of a turn stops the
  key thread, which restores the settings before it reports done.
- Text from the daemon or the model cannot drive the terminal: markdown goes through
  `efr-render`, and everything else the CLI prints passes through `format::one_line`,
  `format::lines` or `format::command_line`, which turn control characters into
  visible stand-ins.
- A hidden answer, one whose prompt looks secret, and a manual one are never written
  to stdout or stderr, never logged and never handed to the view; they leave the
  process only inside `input.respond`.
- An API key is never an argument and is never written to stdout or stderr or
  logged; it leaves the process only inside `admin.login_api_key`, and efr shows only
  the hint that the daemon answers.
- No key goes to a command while it is merely silent: only `Ctrl+\`, while the view
  offers it, opens an answer line. Without the input row, no key is read then at all;
  a SIGQUIT while no key is read and nothing is offered ends `efr` as it would without
  a handler.
- The text of the input row leaves `efr` only as a steer, a prompt, or the hand-back
  to the shell's file in the runtime directory, never in an argument. Keys read for an
  answer line that may be a password never reach the row.
- The last command line and the recent command lines never reach the shell context,
  and so never an event.
- What the plugin hands over in `EFR_CONTEXT`, `EFR_LAST_COMMAND`,
  `EFR_RECENT_COMMANDS`, `EFR_PROMPT`, `EFR_QUEUED_PROMPTS` and `EFR_RESUME_WORDS`
  reaches no child process (also not fzf and its commands) and no log.

## Tests

Run the tests of this crate alone, without the rest of the workspace:

```sh
cargo nextest run -p efr-cli
```

The test `glyphs` of the test binary checks that no source file of `efr-cli` or
`efr-render` writes a glyph of `efr_render::Glyphs` as a literal; the files of today
are listed there, and each slice of the terminal look takes out the files that it
moves to the table. `format/context/tests.rs` compares the context gauge with
TM-Legend frame 31 through `efr_test_support::design`, with the options of
`testing::design_options` (the design's palette in truecolor, the default one in 16
colours and without colour): the pattern of the tests of the terminal look. The rows
of web search have their tests against TM-Web: `format/web/tests.rs` (the rows of a
search, an open and a failure, the list of sources, the end lines and the rows of
`--verbose`), `follow/view/status/tests/design.rs` (the status row while the provider
searches), `follow/view/tests/layout/design/web.rs` (whole turns through a real view:
the order of three searches at once, the marks, the list and the count, a manual turn,
a pipe) and `commands/history/tests/web.rs` (`efr history` and `--verbose`).
`follow/view/tests/layout/design/web/turns.rs` joins the slices: the fixture streams of
efr-providers go through the real provider and the real turn of a test daemon
(`web/turns/daemon.rs`, against the fake servers of efr-test-daemon), and the turn's
events through a real view and `efr history`, against TM-Web 1 to 5, 8, 10, 12 to 15,
18 and 19, with the times of the board (the fake server sends a stream at once). It also
checks the gate: in manual mode and with `web.search = "off"` no request names a web
tool, on either provider.

Unit tests cover argument parsing (with `efr --help` snapshots), output formatting
(insta snapshots of status, listings, transcripts, config and rendered turns), the
live-zone redraw arithmetic for wrapped lines (including a proptest that the CLI's row
count agrees with the renderer's), the key thread on a real pseudo-terminal, and the
editing of an answer line. The login tests run `efr login openai-api` and
`efr login anthropic` against the fake daemon: a key from stdin (trimmed), from
`--from-env` and from the prompt that does not show it, an unset variable and an empty
stdin, a refused key, a check without an answer, the line about `[model] provider`, the
billing line of `openai-api`, and `efr logout` with the warning for the active
provider; no key shows in what efr prints. The `binary` tests run the built
`efr` with a key on stdin and in `ANTHROPIC_API_KEY`. The frame tests drive the view and the follow loop with
`efr-test-support`'s `TestClock`: snapshots of the frames and the status row at its
ticks, a burst of 50 events inside one frame time that gives one frame, a question
and the end that never wait, a tick that writes only the status row, text right after
a tick that shows at once, a tick while text waits that goes with its frame, a resize that
SIGWINCH stands for, a new live zone after SIGCONT, the cursor and the progress bar on
every way out, the allowlist
of the progress bar, drafts that merge with persisted updates without a line twice
(and without a log line), a dropped draft that heals, and a proptest that pushing text in any
pieces keeps what `render` makes of the whole text. The call tests cover the running rows with
the spinner, time, the lines of a command and three lines of output at 40 and 80
columns, the committed block of a call (with no time under 2 s, the exit code, the
refusal and the failure's last lines), the label of a long command (its purpose, in
italic in each depth, or its programs) with its command row, a moved call that names
its command, a call whose approval waits, and no blank line between calls. The naming
tests (`format/call/tests.rs`) hold each rule of the label, a purpose with escape
sequences, BEL and a right-to-left mark, a purpose that starts with `$`, a chain of 12
programs, the command rows of `imv-60`, `imv-100` and `delete-fact`, a here-document,
a quoted home path, ASCII, and the bench `bench_perf_purpose` (a purpose of 1 MB costs
one pass over 200 characters). The
design tests (`follow/view/tests/layout/design.rs`) play real events through a view
and compare the screen, cell by cell, with the frames of the Calls, Diffs, Legend,
LongTurn, BeforeAfter, Sequence, Depths, Endings, Commands and Narrow boards in
truecolor, 16 colours and `NO_COLOR` (`efr_test_support::design`; TM-Narrow 15 and 16
played at 100 and 60 columns, the long row of the diff cut with `…`). The TM boards
draw no lane, so a design test reads the output in the form of a TM board
(`testing::tm_form`, without the blank row under the prompt line and after the done
row), and its check (`testing::check_tm` and `testing::assert_tm`, with
`testing/tm.rs`) takes each row of the board in its Lanes form: in the lane, with no
time under 2 s, with no tokens, with base names, with the path of a file tool muted,
the last lines of an error muted, `moved to job j3` in `text`, or cut with `…`; a row
on a tint keeps it under the lane. Where the Lanes build changes the rows of a board
in another way (the files of a shell call on its row, the cut rule of a diff, a later
edit of a file with no diff, no `· efr diff` hint, the row of a moved job, the allow
and the refusal of the reviewer), the TM test leaves those rows out, checks their
text, and a Lanes test of the same subject owns them (`lanes/changes.rs`,
`lanes/errors.rs`). It leaves out the label row of a long command (the naming tests
own it) and the undo line of the board (the changes row tests own it), and the blank
rows that the Lanes build adds. A long command at 100 and 60 columns, in place of
TM-Narrow 19 and 20, is its label and its cut command row. The Lanes tests
(`follow/view/tests/layout/lanes.rs`) play the rex and imv turns of
`efr_test_support::design::turns`: every way at 60, 100 and 140 columns, in colour, in
`NO_COLOR` and through a pipe; the blank row under the prompt line, the call rows, the
done row as the last row, and the column of each row of work against
`rex-100` and `rex-60`; those rows cell by cell against LN6-Rex and LN6-Depths in
each depth; the changes row against `imv-100`, `imv-60` and LN5-Imv; and in a window of
140 columns a command row, an output line and a note of the reviewer cut at 99
columns, whole through a pipe. They also compare every row of the whole frames
`rex-*`, `imv-*` (its two turns, each played on its own), `long-*-note` (on a view with
the input row, so its steer is the user's own) and `talk-*` at 60 and 100 columns;
a fenced code block has no label row in efr or in the frames (r016 decision B). The
events of the long turn take 4m 12s, as its done row in the frames says. With
`Glyphs::ASCII`, no row of efr in the rex turn or the long turn holds a byte past
ASCII. The live tests (`lanes/live.rs`) play the live zone on a view with the input
row against
`thinking-live` (also the height of the live zone when a thought starts and ends),
`live-command`, `live-fold`, `live-edit`, `note-live-1` and
`note-live-2`; the frames `live-command` and `live-fold` show the hint without `ctrl+b
background`, which the rule of the hint puts first after 2 s, so the tests check the
hint on its own. The tests of the full form (`lanes/full.rs`) press Ctrl+O in the long
turn and compare the view in the live zone with `ctrl-o-100`, `ctrl-o-60`,
`ctrl-o-one-100` and `ctrl-o-one-60`, cell by cell with LN6-Full 6, 3, 7 and 4; they
press it before the first run, again to close the view, and while a newer run grows;
check the hint, the last rows of a view on a screen of 10 rows and the whole view after
a resize; check that the turn played with the key leaves the same rows as without it;
and play the rex turn and the long turn with `render.calls = "full"` at 60 and 100
columns (a snapshot), where the key shows nothing and the hint does not name it.
`format/full/tests.rs` holds the builder alone: the wrap, the rows off a terminal, the
link (on, off, and none for a command of one row) and the row of the hidden rows;
`follow/call_files/tests.rs` holds the writer (the modes, one write for each call,
the sweep once for each process); `follow/tests/row.rs` drives byte 0x0f through the
follow loop, also while a card holds the keys, and plays the whole output on a screen
to check that no row of the view stays. The fold tests (`lanes/fold.rs`)
compare the fold rows with the plain frames `fold-*`, `fold-cmd-probe`,
`probe-alone`, `probe-alone-cmd` and `snapshots-off` and with the fold rows of
`rex-*`, `imv-*` and `long-*`, then cell by cell with LN6-Fail, LN5-Fail, LN6-Rex,
LN5-Imv, LN5-Long and the depth boards, and
play one case for each event that ends a run and for each that does not. The tests of
what a call changed (`lanes/changes.rs`) compare the fact of a shell call with
`write-fact`, `delete-fact` and `short-fact`, a cut diff row with `diff-60`, the edit,
diff and write rows with `imv-100`, `imv-60` and cell by cell with LN5-Imv 2 and 4,
and the edit and diff rows of the long turn with `long-100-note`, `long-60-note`,
LN5-Long 2 and LN5-Depths 1 and 2: only its first edit of `turn.rs` shows its lines.
An edit under the home names its path from `~`. The tests of errors and efr's own
rows (`lanes/errors.rs`) compare a real error with `error-rg`, `error-pytest`, LN6-Fail
9 and 10 and LN5-Fail 14, its muted last lines cut in the middle with `long-*-note`
and LN5-Long 2 and 4, the purpose of a failed call (in `text` and italic, not dim) in
each depth, a probe with exit 1 that efrd does not call quiet, the allow of the
reviewer with `imv-100`, `imv-60` and LN5-Imv 2 and 4, and the moved call of the long
turn and the row of its job with `long-*-note`, LN5-Long 2 and 4 and LN5-Depths 1 and
2. The refusal of the rex turn is the row of its call (`rex-*`, LN6-Rex); in a window
of 140 columns the refusal names its need and no reason, also through a pipe. The
question tests (`lanes/questions.rs`) compare the model's question and the approval of
the push of the long turn, two rows between blank rows, with `long-100-note` and
`long-60-note` (where the question wraps), cell by cell with LN5-Long 2 and 4 and
LN5-Depths 1 and 2, and the live card with `live-question`. The TM tests of a whole turn
(`whole.rs`, `design.rs`) leave the one line of an answer out, and check the text of
its two rows. `format/patch/tests.rs` holds the
cut rule for 5, 6, 7 and 12 changed lines, and `format/changes/tests.rs` the fact.
`format/fold/tests.rs` holds the proof fact by fact and mode by mode, and the row;
`commands/history/tests/fold.rs` gives the same rows through `efr history`. A TM board
draws the fold of reads before the Lanes build (`read 4 files ...`): the TM tests
play turns with no mode, so no call folds, and the board's row stands for the row of
each read (`testing/tm.rs`). The colours inside the rows of a
diff are the render slice's, and those cells compare by their text and fill. The
whole-turn tests (`follow/view/tests/layout/whole.rs`) play the turns of
TM-BeforeAfter 4, TM-Sequence and TM-LongTurn 3 and 4 from their first line to their
end lines through one view with an input row, and compare every row between the two
prompt lines (and, for TM-Sequence, the screen at each moment, the live zone by its
text) with the frame, and the end lines after a diff of TM-Diffs 1: they catch what
falls between two elements, such as the blank lines between calls, prose, a thought
and a steer. With `EFR_WHOLE_PRINT=1` they
print each row next to the frame's. The layout
tests (`follow/view/tests/layout.rs`) play each case on a simulated screen 40 and 80
columns wide, with colour and with `NO_COLOR`, and through a pipe: a call that went
well, a failed call with its tail, a refused call, a command of several lines, a long
command, the file tools, a question for a grant in the sandbox, a question for a run
with full rights with an untrusted program, the answer lines, a card taller than the
screen, a whole turn with prose, two calls and a question, a file write with its
diff (a line wider than 40 columns cut with `…`, the `… N more lines` row, a diff
that the daemon cut), a shell call that names what it changed on its row (kinds, a
rename, a binary file, the files left out, a fact cut after its label), the line of
a turn that changed files (also files of several groups),
a whole turn that writes a file and runs a command, an `apply_patch` call of five
files (its line, one diff block per file with the cut rule on each, a new, a deleted and
a moved file), the question about that patch with every line of every file and the
delete and the move in the `warning` role, a patch of one file, and an `edit` call
with its question and the diff of its file.
`format/patch/tests.rs` checks the files and counts that the line of a patch reads
(both forms of the input, markers with spaces, a path with an escape), the rows of
the line, the split of a diff of several files (a removed line that looks like a
header, a cut at the end, the marks of a preview, a move without a hunk) and the
heading of each file. A view test shows `preparing apply_patch, 3.2 KB` from a draft,
then the patch's line, and a history test shows the line of a patch in both forms and
never its text. `format/changes/tests.rs`
checks the rows, the turn line, the undo line, the split of a diff, the list of `efr diff
--stat` and the table of the groups (colour, `NO_COLOR`, a pipe, `not listed`, none
for code alone, no row for a group without changed lines); `format/groups/tests.rs` checks the built-in groups as a table of
paths, the groups of the file before them and the breakdown; `commands/diff/tests.rs`
runs `efr diff` against a fake daemon (the conversation it picks, `--turn`, a
terminal, a pipe, a turn that changed nothing, no snapshot, no conversation,
`--stat --all` over two pages of history with an undone and a redone turn, the events that it keeps of each page, and the cap of 1,000 pages with its line) and snapshots its diff at 40 and 80 columns with colour
and with `NO_COLOR`. The context tests: `format/context/tests.rs` checks the percent
(rounded down, over 100, no limit), the level of each percent, the colour of each
level without bold and under `NO_COLOR`, the short counts and the line of each kind of
compaction (auto, manual, prune-only, overflow, a miss after auto and after manual);
`follow/view/tests/reasoning.rs` plays the reasoning on a simulated screen: the status
row alone with no words of a reasoning with or without a title, the height of the
live zone when a phase starts and ends, and a pipe;
`follow/view/tests/context.rs` snapshots the gauge in the status row at each level in
16 colours and under `NO_COLOR`, `compacting context` until the event and until the
next count, the gauge in a running call's line and where it goes on a narrow screen,
the end-of-turn line at each level, an interrupted turn with and without a count, a
pipe with the lines on stderr and no gauge, and a compaction of another turn; the
layout case `a_turn_that_compacts_its_context` plays a whole turn with three
compactions at 40 and 80 columns, with colour, under `NO_COLOR` and in a pipe.
`commands/undo/tests.rs` checks the preview rows and the report, and runs `efr undo`
against a fake daemon (a dry run, the question with a key, `--yes` with the turn of the
preview, `--list`, no terminal, a refusal with its hint). `commands/sandbox/allow/tests.rs`
runs `efr sandbox allow` on a commented `config.toml` (the disabled mark from a fake
daemon, no daemon, a daemon that reads another file, a bad rule) and `efr sandbox allow
remove N` (no terminal, a number that is not there, `n`, a rule that changed after the
question, `y` with the comments kept and the reload) and `efr sandbox allow add` (`y`
with the comments kept and the reload, a rule that efrd disables). The always-allow rules in the
view (`follow/view/tests/always.rs`, `follow/tests/always.rs`): the `a` key only where a
question offers a rule and never at the quarantine question, the confirm and keys typed
before it, a refused `a`, the saved and not-saved lines and the covered line; the
`bus:` lines of a call and the `bus filter` row of `efr status` have their own tests.
The view tests of the undo
lines are in `follow/view/tests/layout.rs` (`floor_edit_turn_end_line_names_path`,
`the_changes_row_takes_the_place_of_the_undo_line`, `turn_line_*`,
`interrupted_turn_shows_its_undo_line`, `old_backup_event_keeps_its_line`),
and a history test shows an undo and, with `--verbose`, the snapshots.
`commands/jobs/tests.rs` runs `efr jobs` against a fake daemon (the rows of a list
with the mark of a job whose processes may still run, `--all` with the titles, an
empty list, a stop with its line and its last 10 lines with a format character as a
stand-in, an unknown job, a word that is not a job id), and `format/jobs/tests.rs`
checks the row of each end of a job (with its time, `1m 59s` at 119 s and `2m 00s` at
120 s), a held notice with each limit, a refused send, a matched line and a tail through
`one_line` and `lines`, the rows of LN7-Notices 3 to 15 and LN8-Floor 13 to 19 cell by
cell, the columns of the list with the ports of a running job and the names of what the
guard found, the
line of each forward outcome (a snapshot, with an IPv6 address and an unknown outcome)
and its OSC 8 link only on a terminal. `follow/view/tests/jobs.rs` plays
a job's end, survivors, held notices, a matched line and a port's forward outside the
turn, the head row of a
wake turn once with the jobs of all its notices, the block of a background call with its job line, and the question of
the stop key; the layout case `view_shows_job_start_and_end` plays a whole turn with a
job at 40 and 80 columns, with colour, under `NO_COLOR` and in a pipe;
`follow/tests/row.rs` runs Ctrl+X against a fake daemon (`jobs.list`, the question,
`jobs.stop` for `y` and nothing for `n`, no `turn.interrupt`, `no job runs`, the head
row of the wake turn ahead from the newest page of the log); a history test shows a
job's lines, the head row of a wake turn once, with the title of the conversation, and, with `--verbose`, the tail and the notice with no escape
or format character.
The background key: `row/tests.rs` checks that Ctrl+B asks for the move with an empty
line and with text, after Alt too, and that Left still moves the cursor back;
`follow/view/input/tests.rs` and `follow/view/tests/input.rs` check that the hint names
Ctrl+B only with an empty row, and only after the shell call has shown for 2 s;
`follow/view/tests/jobs.rs` checks which call the key moves (not a background call, a
file tool, a moved call or a call of the turn ahead), the card of the question and its
answers, and the block of a moved call; the layout case
`a_moved_call_shows_its_job_in_place_of_a_result` plays a moved call at 40 and 80
columns, with colour, under `NO_COLOR` and in a pipe; `follow/tests/row.rs` runs Ctrl+B
against a fake daemon (a call in the sandbox moves at once with text in the row and no
`turn.interrupt`, a preview asks and `y` sends `confirm` with its token, `n` sends
nothing, the exits of the job decision, a refusal as a note, a note with no running
call, a call that ends while the card asks, a wait that ends the card, a call that
keeps its keys and gets them back after `n`, and Ctrl+B at the answer line of a call
that waits for input, which shows `the command was not moved: the command waits for
input; answer it first`, sends nothing and never goes into the answer); `format/jobs/tests.rs` and a history
test check the line of a moved job, the exits that the move covered, the row of `efr
jobs list` and the texts of the key. `tests/it/smoke.rs` (`efr_jobs_stop_works`) starts a job through
`efr-test-daemon`'s fake launcher and the `job_env` seam, then runs the built `efr jobs`,
`efr jobs stop j1` and `efr jobs stop j9`.
`commands/context/tests.rs` runs `efr context` against a fake daemon (the conversation
it picks with its line on stderr, `--json` with the daemon's answer as it came and
`--model`, no conversation), and `format/context_report/tests.rs` snapshots the lines
at 80 columns (`context_lines_at_80_columns`) and in a pipe (`context_in_a_pipe`), the
cut of a long line on a terminal only, the gauge on the estimate when there is no
count, and the cap when auto compaction is off.
`commands/resume/tests.rs` runs `efr resume` against a fake daemon: one or two digits
are N in the list, hex digits are an id start and other words a search, N sends the terminal and the
directory of `EFR_CONTEXT` and resumes row N, an id start that matches two
conversations fails with both, a `held` answer asks and `n` moves nothing while `y`
sends a new command with `take`, in a pipe it fails with the `--take` hint, an older
efrd's refusal says to restart it, and a resume without a terminal is a usage error.
With a scripted picker (`ScriptedPicker` in `testing.rs`): without fzf the list is the
same bytes as before; an fzf that is too old, an unsafe path of efr and a failed fzf
give the list and a muted line; Enter resumes the row with the first rows of the empty
query, Ctrl-O prints the history and moves nothing, Ctrl-D asks, deletes and opens the
picker again with its query (`n` deletes nothing and opens it again), Esc changes
nothing, Ctrl+C exits
130 with no message, SIGTERM ends with the signal; a held conversation asks; an efrd
that does not search, a pipe, `TERM=dumb` and `resume.picker = "list"` never look for
fzf; words from `EFR_RESUME_WORDS` and from the arguments are the first query, and
without the picker they print the plain list; an id start from the plugin that matches
one conversation resumes it, a hex word that matches none is a search, and `--take`
without words is a usage error.
`picker/tests.rs` snapshots the command line of fzf (an efr path with a blank and a
`'`) and checks it: `reload-sync` last in its own `--bind`, no `refresh-preview` (fzf
runs the preview again after each reload), no `{q}`, `--no-clear`, `--tmux`, `--popup` or `execute`; `exec_word` keeps the exact
bytes and refuses `{q}`, a newline and bytes that are not UTF-8; the `--query` of the
words; the colours of the default palette, of the eggfriedrice theme in 24-bit colour
(the values of its fzf extra) and without colour; the versions of `fzf --version`; what
each exit of fzf means; and the `PATH` walk past an empty entry, `.` and a relative
entry that holds an `fzf`.
`tests/it/picker.rs` runs the built `efr resume` on a pseudo-terminal against a fake
daemon with a fake `fzf` script, first on a `PATH` without `~/.local/bin`: its command
line runs the same efr, its environment has no private variable, none of the user's
fzf defaults and `SHELL=/bin/sh`, its reload searches for `FZF_QUERY` on the test's
daemon, the words of `,resume` reach it only as `--query`, no command line holds the
query or the words, Enter, Ctrl-O, Ctrl+C and a failed fzf act end to end, fzf 0.44.1
gives the list, and an `fzf` in a relative entry of the `PATH` never runs.
Its `e2e_fzf_` tests run the built `efr resume` with the real fzf against a
`TestDaemon` whose index holds three conversations. efr runs as the leader of its own
session with the pty as its controlling terminal (`setsid --ctty`), because fzf reads
its keys from `/dev/tty`. The test writes the keys, replays every byte on a `vt100`
screen (a dev-dependency for these tests only), and answers fzf's question for the
cursor position from that screen. They check Enter, Ctrl-O, Esc (exit 0), Ctrl+C (exit
130) and the words of `,resume` as the first query; that the picker is the prompt line
with the count at its end, the key line and the rows (TM-Commands frame 6); that the
header comes from each
reload, the list keeps its rows while a reload runs (the daemon's search hook holds
it), and the marks of the preview follow the query on the same row; and that no byte
switches to the alternate screen, no row of the picker stays, and the terminal is
cooked again. One test reports the time from a key to its new rows. They skip with a
message unless `EFR_TEST_FZF=1`; then a missing fzf or one older than 0.46 fails:

```sh
just test-fzf
```
`format/resume/tests.rs` snapshots the list at 80 columns and in a pipe
(`resume_list_at_80_columns`, `resume_list_in_a_pipe`) and the line after a resume
(`resume_line_in_another_scope`).
`commands/search/tests.rs` runs `efr search` against a fake daemon with a clock that
the test opens: `--picker` waits 50 ms before it connects, then sends the query of
`FZF_QUERY`, the terminal, its working directory and a limit of 50, and `--preview`
waits 30 ms and asks for the hits of its conversation; a failure of efrd, a busy efrd,
an older efrd and no efrd give a header on stdout and nothing on stderr, a config
warning never reaches stderr in the two forms, a preview of an empty id prints nothing,
a query over 256 characters fails before a call, no words is a usage error that names
`,resume`, and `--json` asks for the measures and prints the answer as it came.
`format/search/tests.rs` snapshots the picker's rows with and without matches, the
header with its notes, the preview at 40 and 80 columns and the plain list at 80
columns and in a pipe; a title with a tab, a newline and an OSC 52 sequence stays on
its row, 50 rows of the worst text stay within 32 KiB, and proptests check that the
clamped ranges of a match never panic and stay on characters.
`tests/it/search_cost.rs` runs the built `efr search --picker` against a fake daemon
that answers 50 rows and reports the time from the start to the exit without the wait,
the time of hello and the peak memory (from zsh's `time`); with
`EFR_TEST_SEARCH_GATE=1`, which `just bench-search` sets, it fails over 15 ms at p95
or 16 MiB. It also runs `,resume <words>` on a pseudo-terminal with a fake `fzf` that
closes at once, from the start of efr to its exit (the `PATH` walk, `fzf --version`,
hello and the first search), and fails over 30 ms at p95 with the gate.
`commands/compact/tests.rs` runs `efr compact` against a fake daemon (the
conversation it picks, the focus from the words and from `EFR_PROMPT`, a refusal, no
conversation, the status row on a terminal, Ctrl+C), and a history test shows the
compaction lines and, with `--verbose`, the focus and the summary with its control
characters as stand-ins. The card tests check
that every row fits the width and that the rows give the command back whole. The
colour tests run the status row, a call and a question in 16 colours, in truecolor and
under `NO_COLOR` with a palette of the user's, and check that `COLOR_ROLES` equals the
roles of `efr-render`; the settings tests lay `[render.colors]` over a theme file, read
a code theme by a path relative to the theme file, warn about a theme file or a code
theme that cannot be used, pick the theme of `auto` by `EFR_TERMINAL_BG`, and load
the theme file of the design system (`efr_test_support::design::DESIGN_THEME`): each
role takes the colour of the TM-Legend roles table, and both code themes load. The
width tests count the rows of ZWJ emoji, flags and variation selectors by code point
and by grapheme cluster, and redraw a live zone of such text both ways. The clip tests
show the last rows of a line taller than the screen on a test grid, with its colours
and link opened again, and cut a line of wide characters or clusters where the
terminal starts a row. The frame tests of `live/tests.rs` play random answers (words,
styles, links, wide characters, clusters, long words) in random pieces, with a status
row and an input row, through a live zone that writes only what changed and one that
writes the whole live zone each frame, onto a strict screen (`testing/screen.rs`:
cells with colours and links, wide characters, the wrap at the end of a row, the
scrollback, the erases and `CSI M`), and check after each frame that both screens are
the same; `follow/view/tests/changes.rs` does the same with whole turns of the view.
The other view tests use frames that write the whole live zone, because they read
the text of a frame. `output/tests.rs` checks on a datagram socket that a frame with
newlines is one write call. The end-to-end tests run whole commands against a fake
daemon on a socket in a temporary directory, with a fixed screen, scripted keys and a
Ctrl+C the test triggers; the input tests check the `input.respond` params and that no
byte written to the fake terminal holds a hidden answer. The silence tests use a clock
whose sleeps end when the test opens a gate and a `Ctrl+\` the test presses, and check
that no key reader starts before the key and that the key is waited for only while the
line offers it. `quit.rs` is tested with SIGQUITs that the test sends to its own process,
with a stand-in for the default action, which would end it; that test also covers
`armed.rs`, which Ctrl+Z shares. Ctrl+Z: `follow/tests.rs` triggers it with a stand-in
for the stop and checks that the erase and the restore go out before the stop and that
nothing above the cursor moves after `fg`; `live/tests.rs` checks the erase on a
simulated screen, with the cursor in the input row; `keys/tests.rs` checks on a pty
that a stop gives back the settings and `fg` sets the key mode again;
`follow/view/tests/stop.rs` writes and checks `tests/fixtures/stop/ctrl_z_and_fg.bin`,
the bytes that efr-screen-ghostty plays on libghostty-vt (`just test-ghostty`); and
`tests/it/stop.rs` checks that `efr history` stops by the default action of SIGTSTP
(a stop by efr's handler would be a SIGSTOP).
The input row: `row/tests.rs` checks each key of the line editor, grapheme clusters,
pastes, the limit and the layout (with a proptest that the cursor stays on a
character and every row fits); `follow/view/input/tests.rs` the row, the hint, the
five rows and the lines of what waits; `live/tests.rs` the cursor in the tail and a
tick above it on a simulated screen (`testing::Grid`); `follow/view/tests/input.rs`
snapshots the live zone with the row, a steer that a model call read and a queued
prompt that the view follows, and checks that the note of a resend comes after the
call that Esc stopped. `follow/tests/row.rs` runs the follow loop with the row
against a fake daemon: the params of Enter, Tab, Esc, Alt+Up and Ctrl+C, a late steer,
the prompts that the view follows, a question and a password that take the keys, the
cursor and bracketed paste, and the text that goes to `EFR_DRAFT_FILE`.
`follow/tests/gap.rs` runs the follow loop against a fake daemon that cuts the gap to
a snapshot: a gap of 300 events after an overflow, a gap with one event of 1.5 MiB, a
page too large for one frame that the view asks again with fewer events, and a refused
page that leaves a note; `follow/tests/row.rs` adds a restart of efrd whose snapshot
holds no event because its newest event is 1.5 MiB. Each event shows once and in order.
`draft/tests.rs` checks the file's mode and content and the note without the plugin;
`commands/send/tests.rs` the keys typed while the prompt goes out, a refused prompt
and `render.turn_input = false`, and the prompts of `EFR_QUEUED_PROMPTS`: queued at
once with the row and followed in their order, one after another without it, a refused
one in the row with its note, and those that never went back to the shell as `, `
lines (`commands/new/tests.rs`: into the new conversation); the key thread tests on a pseudo-terminal check the
typeahead that the row keeps, Enter and Ctrl+J, Esc, the flush, the keys that a stop
for the row keeps, and the mode after a stop; table tests check the count of a mark
while the thread reads (`keys/tests.rs`). `tests/it/smoke.rs` runs the built `efr send` on a pseudo-terminal against a
`TestDaemon` and checks that keys typed before it started go back to the shell's file
and that the terminal's mode comes back.
The integration tests are one test binary, `tests/it/main.rs`, with one module per
area (nextest names a test `efr-cli::it <module>::<test>`). `tests/it/binary.rs` runs the built `efr` against the same kind of fake daemon for exit
codes and the environment. It also replays the clipboard fixtures of
`tests/fixtures/clip/` (their README has the format) to the built `efr clip` on a
pseudo-terminal: the event, the exact read that `efr clip` must send, and the reply
of Ghostty with its gaps, whole, in small writes, or in the pieces of a slow link
with gaps under 1 s. `tests/it/notice.rs` runs the built `efr notice` on a
pseudo-terminal (the turn of LN7-Wake rendered: bold, no `**`, cut to the room of 24
rows) and in a pipe (no byte on stdout or stderr, exit 1). `tests/it/plugin/paste.rs`
drives the paste of the plugin on a pseudo-terminal; one of its tests runs the plugin
inside tmux and checks that mode 5522 does not reach the terminal. That test skips
where tmux is not installed; the image of `just test-shell-ubuntu` and the shell job
of CI install it. `tests/it/plugin.rs` sources `shell/zsh/efr.plugin.zsh` in
`zsh -f` with a fake `efr` that records its command line from `/proc` and the
variables it was handed, so a test can prove that no typed text reaches a command
line; three tests run the built `efr` behind the plugin against a `TestDaemon`: a
prompt, and `,mode full` with the gate off (the error, and the terminal keeps its
mode) and on (the warning on stderr once per `,mode full`, and never for a bare
`,mode` or another setting). The fake prints canned output for `efr settings` and `efr models`, so the tests cover
`,mode`, `,model` and `,effort` (a value is kept only when `efr settings` accepts it,
`default` clears it, a bare one prints its line; `,mode default` stays the terminal's
`default` and goes with each prompt), the mode that the terminal takes from
`EFR_MODE_FILE` (a pick-up takes the mode word with the muted line of `,mode`, never
`full` and no word that is no mode; `,resume` runs `,mode <word>`, also for `full`, and
a refusal keeps the mode; a mode file that an interrupted run left never reaches the
command line), the mode of the corner in `EFR_SHOWN_MODE` for the one command, the
handover of `EFR_MODE`,
`EFR_MODEL` and `EFR_EFFORT` to `,` and `,new` and not to `,!` or `,compact`,
`,compact` with its focus in `EFR_PROMPT` and no last command (a bare one too, and
one typed at a terminal with quotes, `$`, `*` and `!!`, which arrive as typed, and
the typo `,compcat`, which stays on the line with a hint), a bare `,away` that runs
`efr away` and hands nothing over (a word after it is a usage error; the typo `,aawy`
stays on the line, and `,sway ...`, one edit from it, is a prompt), `,context` and
`,context <words>`, which run `efr context` with the words and hand nothing over (the
typo `,contxet` stays on the line, and `,cortex ...` is a prompt), `,copy` and `,copy
<id>`, which run `efr copy` with the words and hand nothing over (`, copy` runs it
too; the typo `,ocpy` stays on the line, and `,cozy ...` is a prompt), the export of
`EFR_TERMINAL_MODEL` for `efr models` while a `,model` pick is set (unset by `,model
default`, and set or unset at load from the terminal's own pick), `,resume` with
the context, its options (`--take`) as arguments and its other words, N, an id or a
search, joined by one blank in `EFR_RESUME_WORDS` and never in the command line,
`, ` and a command word alone (`, resume`, `, new`, `, mode auto`), which runs that
command, as a line of just the word does in sticky mode, while any other word keeps
the line a prompt, a paste of `,` lines, which sends the first prompt and hands the
others over in `EFR_QUEUED_PROMPTS` (an unknown `,word` line is a prompt; a line that
is no `,` prompt, such as `, resume` or `,! steer`, keeps the paste one prompt), and a
prompt of several lines, which the screen shows as it was pasted, with no quoting,
and which history keeps whole (Up and Enter send it again; with `hist_ignore_space`
a blank in front keeps it out),
completion after
`compinit` (also of `full`), `EFR_MODE=full` from the environment, which the plugin
ignores at load with one line on stderr, and the runtime root of the notices (`EFR_RUNTIME_DIR`, `EFR_HOME`,
`XDG_RUNTIME_DIR`, then a private `/run/user/<uid>`, which a test points at a
temporary tree). The hand-back of the input row: `,` and `,new` name the shell's draft
file under the runtime root, precmd puts its text on the command line once as `, `
and the text (a blank text puts nothing), and on a pseudo-terminal the text that the
fake hands back waits on the next command line and runs as one prompt of two lines
with Enter. The question about the background runs against a driver that plays the
terminal on a pseudo-terminal: a light and a dark OSC 11 reply (ended by ST or BEL), a
terminal that answers only DA1, no reply at all (dark after one second), a reply that
comes after 300 ms (it sets the background and never reaches the line editor), keys
typed while the replies are on their way and between them (they stay for the shell,
without the replies), and no question without a terminal,
with keys typed ahead or with `EFR_TERMINAL_BG` set. The warm-up of a prompt line
runs on a pseudo-terminal with a pause after each part of the keys, as a person types:
one `efr warm --tty <tty>` for each `, ` prompt line, `,new` line (with `--new`) and
line of sticky mode, none for a plain command, none while the daemon has no socket,
none while `EFR_WARM=0` is set in the running shell,
and no text of the prompt in its command line or its environment. The widgets (the lone `,` and Ctrl+Space toggles, sticky mode, the
marker (the robot, `◆` on the Linux console, the word of `EFR_STICKY_MARKER`) alone
before the typed text and as the first word after Enter, the bare
command words of sticky mode, a `,word` that names nothing as a prompt, `full` before
the scope in sticky mode without the corner, the default mode of a `config.toml`
before efrd wrote `prompt.tsv`, until `,mode` or a change of the file says otherwise,
and the scope marker: the project's name or `⌂` before the marker from a
`projects.tsv` written by hand, the deepest root and whole components, a symlinked
directory, the ASCII marks without UTF-8, no program run while lines draw (a
fake `efr` and a fake `git` record nothing), a new read only when the file's inode,
time or size changed (`touch -d @<epoch>`, no sleep), `efr_prompt_info` and
`$efr_scope`, a `%` in a name (doubled for a prompt, as typed in the marker), a `!` in
a name (doubled for a prompt while `prompt_bang` is on, as typed in the marker), `PROMPT`
that never changes, and no marker without the file) are tested by typing
into an interactive `zsh -f -i` on a pseudo-terminal through zsh's own `zsh/zpty`
module, so ZLE reads every key as it does for a person. Its `e2e_` tests need zsh and
skip with a message unless `EFR_TEST_ZSH=1`:

```sh
EFR_TEST_ZSH=1 cargo nextest run -p efr-cli -E 'test(/^plugin::/)'
```

`tests/it/plugin/look.rs` compares the plugin's look with the frames of the design
(`efr_test_support::design`): it starts `zsh -i` with its own `ZDOTDIR` on a
pseudo-terminal of the frame's width, with a `.zshrc` whose prompt is the theme of the
board's row and which calls `efr_corner`, types keys, replays the bytes on a vt100
screen and compares rows cell by cell, in truecolor (with efrd's `prompt.tsv` of the
design's palette), 16 colours and `NO_COLOR`: the corner in each mode, at home, before
efrd ever ran, next to a theme's right side, on a plain and a two-line prompt, at 60
columns and hidden by a long line (TM-Scope 1-10), the marker of sticky mode with and
without the corner (TM-Scope 17, 18), TM-Legend 1-3, the line of `,model` and the
corner after `,mode full` (TM-Endings 5, 8), the prompt rows of TM-Endings 1-9, the
notices at the next prompt (TM-Endings 11-13), and the note of another terminal in
front of the corner and as the row above the prompt without the corner (LN7-Status
5-12).

`tests/it/plugin/busy.rs` checks the note of another terminal (D8 of r017 slice 2)
against a `turns.tsv` and a wake FIFO that the test writes as efrd does: a turn of
another terminal in the project (also from a folder of it), and outside projects in the
same folder, gives the note; a turn of this terminal, a turn with no terminal, a turn
in another place and a terminal with no wake FIFO give none; `busy` below 80 columns;
the wake runs `zle reset-prompt` only when the note came or went; without the corner,
or with `efr_corner export`, one row above the prompt says so once, with the other
terminal from 80 columns on; and on a pseudo-terminal the note comes and goes in the
corner while a command is typed, and the typed text stays.

`tests/it/plugin/wake.rs` drives the wake of a waiting prompt: the FIFO, the rows
above the prompt with the typed text kept, and the desktop notice. For the marked
lines of the notice file (ADR 0032) it checks with the fake `efr` that the marked
lines that follow one another run one `efr notice` with their marks, that a failed
`efr` leaves the plain text of each line, that a line with no mark, or with a field
that only looks like one, starts no program, and that the print function of the
0.0.16 plugin shows a marked line as its plain text with no id and no seq. With the
built `efr` and a fake daemon on a pseudo-terminal of 24 rows and 60 columns it checks
the rows of LN7-Wake above the prompt (the head row cut to 60 columns, bold with no
`**`, `… 3 more rows`), and that a daemon that does not answer ends `efr notice` at
its deadline of 1 s with the plain text.

`tests/it/smoke.rs` runs the built `efr` against a real daemon, `efr-test-daemon`'s
`TestDaemon`, in the test's process: the `efr --help` snapshot, `efr status`, and an
`efr send` round trip whose model is a local Responses server.

`tests/it/members.rs` takes each wire member of 0.0.17 from efrd to its row: a
`TestDaemon` with the fake launcher of `efr-test-daemon` makes the event in a real
scenario, and the built `efr` prints the row in a pipe or on a pseudo-terminal of 100,
60 or 40 columns. It covers the command of a job's end, the facts of a job notice, the
limit of a held notice, the reason of an attachment and its limit, the kind of a
refusal, the paths that only a forced undo reverts, what a new protected folder does,
the call that the hidden shell runs, an interrupted call with what it changed, and the
`projects.toml` entry of the config hold. The tests whose call runs in the hidden
shell need `EFR_TEST_ZSH=1`.

Nothing touches the network, the real home, config or runtime directory, and nothing
under test sleeps on real time: only `Wait` sleeps between its polls, and its limit
decides only when a failing test stops waiting.

## Benches

Ignored tests that `just bench-perf` runs in release. They use the bench helpers of
`efr-test-support`, a dev-dependency only. They report what they measure. A bench
with a budget fails when the budget fails; the list below names each budget. A size
that takes more than 10 s stops its ladder.

- `bench_perf_wrap_command` (`src/format/tests.rs`): `wrap_command` at 80 columns, by
  code point and by grapheme, on lines of 1 KB, 10 KB and 100 KB with and without
  spaces. Budget: each slope over bytes stays below 1.3.
- `bench_perf_card_frames` (`src/follow/view/tests/perf.rs`): 600 ticks of a view with
  a pending approval that shows a diff. It counts the calls of `Card::render` through
  a counter that only tests build (`format::card::RENDERS`). Budget: no call, because
  the ticks change neither the footer of the card nor the width.
- `bench_perf_input_row` (`src/follow/view/input/tests.rs`): 600 draws of the input
  row with 1 KB, 20 KB and 256 KB of text and the cursor at the end.
- `bench_perf_message_delta` (`src/follow/view/tests/perf.rs`): a reply of 10 KB,
  100 KB and 1 MB in drafts of 16 bytes, with no frame and with a frame for each
  1 KB. Budget: the slope of the drafts over bytes, without the last frame, stays
  below 1.3.
- `bench_perf_running_command` (`src/follow/view/tests/perf.rs`): 300 ticks of a view
  with a running shell call whose command has lines of 1 KB, 100 KB and 1000 KB.
  Budget: the slope of the ticks over the bytes stays below 0.3, because a frame
  borrows the command and does not copy it.
- `bench_perf_cli_first_write` (`tests/it/perf.rs`): measures the time from the spawn
  of `efr status` to the first byte at a fake daemon, and to the exit, with 0, 50 and
  200 permission rules, without and with a theme file. It also times `efr --version`.
- `bench_perf_cli_memory` (`tests/it/perf.rs`): measures the peak memory, the CPU time
  and the wall time of `efr diff` on a terminal for 2k, 10k and 20k lines, and of
  `efr send` that follows a nested code fence of 30 to 1,000 lines in drafts.
- `bench_perf_follow_gap` (`tests/it/perf.rs`): measures the wall time of `efr send`
  in a pipe whose subscription overflows and comes back as a cut snapshot, with a gap
  of 300, 1,000 and 3,000 events before the snapshot's 128. Budget: each run shows
  every event once and in order, efr reads the gap in `ceil((gap + 1) / 128)` pages of
  `conversation.history` and no more, and the slope of the time over the gap stays
  below 1.3.
- `bench_perf_cli_diff_all` (`tests/it/perf.rs`): measures the peak memory, the CPU
  time, the wall time and the pages of history of `efr diff --stat --all` on a
  terminal for a history of 2k, 10k and 20k events. Budget: at most one page for each
  500 events, and the peak grows less than 4 MiB from 2k to 20k events.
- `bench_perf_cli_send_start` (`tests/it/perf.rs`): measures the time from the spawn
  of `efr send` on a terminal to the hello, `prompt.send` and
  `conversation.subscribe` at a fake daemon, to the first byte and the first text on
  the terminal, and to the exit. The cases: no config, a palette, a code theme, 200
  rules, and an answer or an ack that comes 300 ms late.
- `bench_perf_stream_cadence` (`tests/it/perf/cadence.rs`): the real efrd on the
  system clock with a paced model (`efr_test_support::PacedModel`) and the built
  `efr send` on a terminal of 50x120. Each token holds a marker, and efrd and `efr`
  write their timing marks (`efr_stdx::mark`) to one file, so the bench follows each
  token from the model to the terminal. It reports the latency from the arrival to the
  frame (p50, p95, p99, max), the gaps between text frames, the stalls over 50 ms
  inside the stream and the stage where each one waited longest, the end of the turn
  (the last token to its frame and to the exit, in 12 answers whose length and start
  move), the `record_text` awaits and the store's writer jobs, and the time between
  each two points of the way. The scenario `reason` sends 2 s of reasoning first and
  checks that no delta of the reasoning stands on the terminal. `EFR_CADENCE_*`
  variables pick other scenarios and loads
  by hand (the module doc lists them).
- `bench_perf_draft_passes` (`tests/it/perf/cadence.rs`): the CPU time of the passes of
  one text draft of 8, 64 and 512 bytes from efrd's item to `efr`'s item.
- `bench_perf_stream_matrix` (`src/follow/tests/stream.rs`): the real follow loop on
  the real clock against a fake daemon that sends text drafts at a real pace. Each
  frame goes through a probe that only tests build (`testing/probe.rs`: CPU time,
  bytes, what the live zone erased and hid) and into a `vt100` screen, so the bench
  sees when each character first stands on a visible row. The cases: a paragraph of
  5,000 characters at 80x24, 120x40 and 200x60, two of 1,500 at 80x12, a table whose
  source passes 4 KiB, a fenced block in a list item, a fenced block of 200 lines, six
  paragraphs of prose at 120x40, and a mixed answer at 60 tokens a second, in bursts
  and in drafts 17 ms apart. It reports the reveal latency, the late characters and
  the ones that never stand on a visible row, the largest jump, the CPU, bytes and
  write calls of a frame, the rows that a frame erases, and the wait from a draft to
  the next draw. Budget: each character of a long paragraph or a wide table stands on
  a visible row, none more than 100 ms late. In each code case, the fenced block in a
  list item too, no frame adds more than 3 rows, no live row is off the screen, no
  character is more than 100 ms late, and no frame takes more than 4 ms of CPU, the
  first code block's included. Each frame is one write call, and the long paragraph
  at 120x40 sends at most 60 bytes for each source byte, the six paragraphs at most
  20.
- `bench_perf_stream_ladder` (`src/follow/view/tests/stream.rs`): the CPU time and the
  bytes of one frame of the view while the open last block holds 256 bytes to 64 KiB,
  for ten kinds of block (also a closed fenced block in a list item) at 80x24 and
  200x60, with the slope over the size. Budget: no streamed frame takes 16 ms of
  CPU. For a fenced block in a list item, open or closed, no frame takes 2 ms, and
  the largest frame of a rung writes at most twice the bytes of the largest frame at
  256 bytes, because each line of the block commits when it ends.
- `bench_perf_zsh_prompt` (`tests/it/plugin_cost.rs`): measures `_efr_preexec` and
  `_efr_precmd` over 200 prompts in zsh, the `source` of the plugin, and the redraw
  hooks of the warm-up (`_efr_warm_line`), of the `@path` colours
  (`_efr_attach_colour`) and of the paste mode (`_efr_paste_line`) for each key of the
  command line and of a prompt line, typed into a real line editor on a zsh/zpty
  pseudo-terminal, with 50 to 5,000 exported variables, 0 and 1,000 draft files, a
  deep `PWD`, a projects file and a long command line. Its budget: each hook takes less
  than 0.2 ms a key (p50 of each case; about 0.01 to 0.06 ms), and no key runs `efr`
  while the daemon has no socket.
