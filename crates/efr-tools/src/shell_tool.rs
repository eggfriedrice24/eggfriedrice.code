//! `shell`: a command line in the conversation's hidden zsh, through
//! `efr_shell::CommandRunner`.

mod declare;
mod facts;
mod prompts;
mod quiet;
mod reads;
mod writes;

pub use facts::{
    JobStartFacts, JobStartState, grant_words, grants_list, job_no_route_note, job_refused_text,
    job_start_note,
};
pub(crate) use facts::{MOUNTS_NOTE, grants_note, no_route_note};

use std::borrow::Cow;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use efr_protocol::{
    BlockReason, Blocked, BusKind, BusRefusal, FLOOR_CREATED, InputWait, JobInfo, Needs,
    SandboxSummary, SurfaceChange,
};
use efr_shell::{
    CommandResult, CommandRunner, Completion, OutputUpdate, RunMode, RunProgress, RunRequest,
    ShellError,
};
use efr_stdx::shell_words::{self, GIT_VALUE_OPTIONS};
use schemars::{JsonSchema, Schema, SchemaGenerator};
use serde::Deserialize;
use serde_json::Value;

use self::quiet::ProbeLine;
use crate::output::{DEFAULT_OUTPUT_LIMIT, truncate_around};
use crate::tool::parse_input;
use crate::{Tool, ToolContext, ToolError, ToolOutputSink, ToolRequirements, ToolResult, ToolSpec};

/// The input of `shell`.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct ShellInput {
    /// What this call is for, in a few plain words,
    /// such as `find where rex gets started`. The user sees it in place of a long command.
    // NOTE: text of the model for the user's view only. Clients read it from the
    // input on the wire; no permission code and no reviewer record reads it, and a
    // long one is no error (efr's r016 plan, W2).
    #[serde(default)]
    #[schemars(length(max = 80))]
    #[cfg_attr(not(test), expect(dead_code, reason = "only clients and the tests read it"))]
    purpose: Option<String>,
    /// The command line, as you would type it at a zsh prompt. It may span several
    /// lines.
    command: String,
    /// How many seconds to wait for the command to end before answering with what is
    /// known; the command keeps running after that. Default 30, at most 600.
    #[serde(default)]
    timeout_seconds: Option<u64>,
    /// True to type the command into a shell that runs inside the hidden one (one you
    /// started with `sudo -i`, `bash` or `ssh`), which has no efr integration. The auto
    /// mode refuses it.
    #[serde(default)]
    nested_shell: bool,
    /// Only in the auto mode: what the command, its scripts or its job need beyond the
    /// sandbox. efr reads no line to find a need. Name the narrowest member that fits,
    /// with a short reason, on the first call; the reviewer judges each need. Other
    /// modes ignore it.
    #[serde(default)]
    #[schemars(with = "NeedsInput")]
    needs: Option<Needs>,
    /// True starts the line as a background job and answers after at most 2 seconds
    /// with the job's id and its output file. The job runs on after this turn, at a low
    /// priority and with
    /// no terminal, until it ends, max_minutes passes or job_stop stops it. You get a
    /// notice when it ends; do not poll. Outside auto, the user is asked before each
    /// job starts. Not with timeout_seconds or nested_shell.
    #[serde(default)]
    background: bool,
    /// The time limit of the job in minutes, from 1 to 1440; default 60. When the user
    /// names a time, name that time plus at most 1 minute, such as 2 for a job of 1
    /// minute, and add no time for setup. When you know or can read how long the command
    /// runs, name that time plus at most 1 minute. Keep the default for work with no end
    /// of its own, such as a server, and for work whose run time you cannot know or read,
    /// such as a build. efr cuts a longer limit to its own maximum (480 unless the user
    /// changed it). Only with background.
    #[serde(default)]
    #[schemars(range(min = 1, max = 1440))]
    max_minutes: Option<u32>,
    /// Wakes you when a line of the job's output matches pattern, a regular expression.
    /// Only with background.
    #[serde(default)]
    watch: Option<WatchInput>,
}

/// The `watch` member of a `shell` call: a pattern that wakes the model when a line of
/// the job's output matches it.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct WatchInput {
    /// A regular expression of at most 200 characters, such as `error|panic`.
    #[schemars(length(min = 1, max = 200))]
    pub pattern: String,
    /// How many notices of matches may wake you, from 1 to 10; default 3. Lines that
    /// match within 1 second are one notice. The user's limit can cut the number.
    #[serde(default)]
    #[schemars(range(min = 1, max = 10))]
    pub max_wakes: Option<u8>,
}

impl WatchInput {
    /// The longest pattern, in characters.
    pub const MAX_PATTERN_CHARS: usize = 200;
    /// The most wakes that a call may ask for.
    pub const MAX_WAKES: u8 = 10;
    /// The wakes of a watch that names no `max_wakes`.
    pub const DEFAULT_WAKES: u8 = 3;
}

/// What a `shell` call with `background: true` asks for, besides its line.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct JobRequest {
    /// The time limit in minutes that the model asked for, from 1 to
    /// [`JobRequest::MAX_MINUTES`]; `None` takes the default of `jobs.default_minutes`.
    pub max_minutes: Option<u32>,
    /// The watch pattern.
    pub watch: Option<WatchInput>,
}

impl JobRequest {
    /// The longest time limit that a call may name, in minutes. The daemon cuts it to
    /// `jobs.max_minutes`.
    pub const MAX_MINUTES: u32 = 1_440;
}

/// The job that the `shell` call with `input` asks for; `None` for a call that runs in
/// the foreground. An input that does not match the schema, or whose job members do
/// not fit together, is the error that the model reads.
pub fn job_request(input: &Value) -> Result<Option<JobRequest>, ToolError> {
    let input: ShellInput = parse_input(ShellTool::NAME, input)?;
    let line = shell_words::split(&input.command);
    check_job(&input, interactive(&input, &line))?;
    Ok(input
        .background
        .then_some(JobRequest { max_minutes: input.max_minutes, watch: input.watch }))
}

/// The answer of a `shell` call that started the job `id` with `command`, whose output
/// goes to `output` (as the model reads it, such as `$SCRATCH/jobs/j3.out`) and which
/// ends after `minutes` at most. `clamped` says that efr cut a longer limit that the
/// model asked for (efr's auto spec, section 13.8).
pub fn job_started_text(
    id: &str,
    command: &str,
    output: &str,
    minutes: u32,
    clamped: bool,
) -> String {
    let command = flat(command);
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    let limit = if clamped {
        format!("time limit: {minutes} {unit} (the most that efr allows)")
    } else {
        format!("time limit: {minutes} {unit}")
    };
    format!(
        "job {id} started: {command}\noutput: {output}\n{limit}\nYou will get a notice when it \
         ends. Do not poll. Do other work, or end your response."
    )
}

/// The answer of a `shell` call whose running command the user moved into the job
/// `info` (Ctrl+B in `efr`), after the call ran for `after`. efrd puts it after the
/// output so far. The hidden shell of the next call is a new one in `cwd`. `contained`
/// says that the command runs in the sandbox, where a moved command gets no port
/// forwards and no reach.
pub fn job_moved_text(info: &JobInfo, after: Duration, cwd: &Path, contained: bool) -> String {
    let id = &info.id;
    let seconds = after.as_secs();
    let output = info.output.display();
    let limit = info.ends_by.as_second().saturating_sub(info.started_at.as_second()).max(0);
    let minutes = (limit + 30) / 60;
    let unit = if minutes == 1 { "minute" } else { "minutes" };
    let ports = if contained {
        "efr does not forward the ports of a moved command, and the command no longer \
         reaches the forwarded ports of other jobs; to open a server in the browser, start \
         it with background: true. "
    } else {
        ""
    };
    format!(
        "[the user moved this command to the background after {seconds}s: job {id}. The \
         output so far is above; the rest goes to {output}. Time limit: {minutes} {unit}. \
         You get a notice when it ends; do not poll. The hidden shell is new: the \
         variables, functions and aliases of the old one are gone. {ports}cwd {cwd}]",
        cwd = cwd.display(),
    )
}

/// The most characters of the command that the answer of a job start names.
const JOB_COMMAND_CHARS: usize = 200;

/// Why the job members of `input` do not fit together, or `Ok` (efr's auto spec,
/// section 13.8): `max_minutes` and `watch` need `background: true`, and a job takes
/// no `timeout_seconds`, no `nested_shell` and no line that may wait for input at the
/// terminal (`interactive`), because its stdin is `/dev/null`.
fn check_job(input: &ShellInput, interactive: bool) -> Result<(), ToolError> {
    const NEEDS_BACKGROUND: &str = "needs background: true";
    const JOB: &str = "background: true";
    let refuse =
        |member: &'static str, reason: &'static str| Err(ToolError::InvalidJob { member, reason });
    if !input.background {
        if input.max_minutes.is_some() {
            return refuse("max_minutes", NEEDS_BACKGROUND);
        }
        if input.watch.is_some() {
            return refuse("watch", NEEDS_BACKGROUND);
        }
        return Ok(());
    }
    if input.timeout_seconds.is_some() {
        return refuse(
            JOB,
            "does not take timeout_seconds; a job runs until it ends or max_minutes passes",
        );
    }
    if input.nested_shell {
        return refuse(JOB, "does not take nested_shell; run that line in the foreground");
    }
    if interactive {
        return refuse(
            JOB,
            "cannot run a line that may wait for input at the terminal, such as sudo, ssh or \
             an editor: a job has no terminal; run that part in the foreground",
        );
    }
    if input.max_minutes.is_some_and(|minutes| minutes == 0 || minutes > JobRequest::MAX_MINUTES) {
        return refuse("max_minutes", "is from 1 to 1440");
    }
    if let Some(watch) = &input.watch {
        let chars = watch.pattern.chars().count();
        if chars == 0 || chars > WatchInput::MAX_PATTERN_CHARS {
            return refuse("watch.pattern", "is 1 to 200 characters");
        }
        if watch.max_wakes.is_some_and(|wakes| wakes == 0 || wakes > WatchInput::MAX_WAKES) {
            return refuse("watch.max_wakes", "is from 1 to 10");
        }
    }
    Ok(())
}

/// True when the line of `input` (split as `line`) may wait for input at the terminal:
/// a nested shell, or a program such as `sudo`, `ssh` or an editor. A line that the
/// split cannot read whole is also scanned without its quotes.
fn interactive(input: &ShellInput, line: &shell_words::Line) -> bool {
    let commands = programs_of(line);
    let mut interactive = input.nested_shell
        || commands.iter().any(|(program, _)| INTERACTIVE.contains(&program.as_str()));
    if line.opaque {
        interactive |= programs(&input.command).iter().any(|program| INTERACTIVE.contains(program));
    }
    interactive
}

/// The schema of `needs` as the model sees it: [`Needs`] with the limits that
/// `Needs::check` holds, and what each member is for. The descriptions steer the model
/// to the narrowest member: a model that does not know that a bus or a write grant
/// exists asks to run outside the sandbox, with the user's full rights.
struct NeedsInput;

/// The description of `shell` as the model reads it (efr's r014 plan, 3.6). Its second
/// paragraph is the rule of `auto`: the whole floor of the sandbox, and that a call gets
/// more only through `needs`. Each `needs.<member>` that it names is a member of
/// [`Needs`], which a test holds.
const DESCRIPTION: &str = "Run a command line in this conversation's own hidden zsh. The \
    shell lives as long as the conversation: cd, exported variables and aliases carry over \
    between calls. It has the user's environment and startup files, and it starts in the \
    user's working directory. The user does not see this shell, and no full-screen program \
    works in it: a command that opens an editor (git commit without -m, crontab -e) fails at \
    once. Give a command its text yourself (git commit -m) or use write_file. Give each \
    call a purpose of a few words; the user sees it in place of a long command.\n\
    \n\
    In the auto permission mode, every call runs in a sandbox and gets more only when you \
    name it in needs. efr does not read the line, a script or the output to find what a \
    command needs. In the sandbox, a command reads files as the user does and writes in the \
    turn's project, the registered project of the shell's directory, $SCRATCH, /tmp and the \
    tool caches. It reaches only the hosts of the user's allow list, through efr's proxy, \
    when it is on. All else fails or shows the sandbox: ping, UDP and tools that ignore the \
    proxy have no network; logins (token files, ~/.ssh, agent sockets, token variables, the \
    keyring) read as empty, and a .env file of a project holds one comment line of efr in \
    place of its content, so never report such a file as empty or without values, and git \
    sees a tracked one as changed, so never stage or commit it from the sandbox; there is \
    no socket, bus, device or desktop of the user; ss, ip and findmnt show the sandbox, and \
    df gives the right sizes with the sandbox's list of mounts. In a background job df shows \
    the sizes of the job's start. When a command, a script or a job needs more, name it in \
    needs on the first call; do not ask the user first. Do not run a call in the sandbox \
    first to see whether it fails: when you know that it writes outside the write roots \
    (such as a git push to a path outside the project), reaches a host off the list or needs \
    a login, name the need on that call. Name a need only on the call that uses it. The reviewer judges each need \
    against the user's messages, and the command runs in the sandbox with exactly these \
    grants. When a call fails for access, or a note of efr says that the sandbox refused \
    something, run the part that failed again with the narrowest need that fits. \
    needs.outside is the only way out of the sandbox and the last resort: for sudo (efr \
    refuses sudo without it), for a change of a service, a timer or cron, for a write that \
    efr cannot open in the sandbox, and when no other member fits. Run sudo only when the \
    request needs root: the user names sudo, or asks for a change or a read that only root \
    can do. Do not add a sudo read as a fallback. When a service such as docker does not \
    run, or an extra read fails without root, report that and its cause, and give the user \
    the sudo command that shows more; do not run it. A line with needs.outside \
    or with a login (unmask, env, keyring, an agent's socket) must hold one command, apart \
    from read-only helpers such as echo or tail, with no $VAR but $SCRATCH, no $(...) and no \
    here-document, and it cannot run as a job: run it in the foreground with \
    timeout_seconds. The one login that a job can hold is the unmask of the project's own \
    .env, such as for a dev server. A line outside the sandbox does not see exports or functions of \
    sandboxed commands. gh needs hosts api.github.com, unmask ~/.config/gh/hosts.yml and \
    keyring: its accounts are in the file and, on most desktops, its token is in the \
    keyring. ssh, scp, rsync and \
    git over ssh need sockets $SSH_AUTH_SOCK, unmask ~/.ssh and hosts with the host and its \
    ssh port, such as github.com:22; when the proxy is on, efr sends ssh through it to that \
    one host and port, so set no ProxyCommand of your own. Run git add and git commit before git push. \
    In auto, nested_shell is refused.\n\
    \n\
    background: true starts the line as a job. The answer comes after at most 2 seconds, \
    with a job id, an output file and what the sandbox refused the job in that time. The job \
    keeps the grants of its needs and runs until it ends, max_minutes passes (default 60, at \
    most 480, unless the user changed them) or job_stop stops it. You get a notice when it \
    ends, and one when the sandbox first refuses it the network outside the proxy; do not \
    poll and do not sleep. watch wakes you when lines of the job's output match a pattern. \
    To monitor a log, a build, a test run or a deploy, start it as a job with watch and end \
    your turn. Make the command print one line for each event, give a pattern that matches \
    every end state, the failure and the success, make the pattern match a change, such as \
    the first crossing of a mark, not each check (a batch that repeats the reading of the \
    last notice does not wake you), and name a max_minutes as short as the \
    wait needs: when the user names a time, that time plus at most 1 minute, with no time \
    for setup; when you know or can read how long the command runs, such as a script that \
    you wrote or read, that time plus at most 1 minute. Keep the default for work with no \
    end of its own, such as a server, and for work whose run time you cannot know or read, \
    such as a build. Lines that match within 1 second reach you as one notice of at most 20 \
    lines, the first 10 and the last 10. A watch gives you 3 notices unless you name \
    max_wakes, and at most 10; a conversation gets at most 6 notices in one hour, and all \
    conversations together at most 12 in one hour, unless the user changed these limits. After the last notice the job runs on. The notice of the \
    job's end always comes; when the live_state block says that it waits for the user's \
    next prompt, it starts no turn. Processes that a normal call starts with &, nohup or \
    setsid stop when the call ends.\n\
    \n\
    The answer has the output, the exit code and the directory after the command. A command \
    still running at the timeout holds the shell; efr tells the user, and the next call \
    fails at once while that command waits for input, else waits for it to end. When a \
    command waits for input (a sudo password, a [Y/n] question, a password of rsync, scp or \
    git over ssh), efr shows the wait to the user, who can answer it while they follow the \
    turn; the command then keeps running past timeout_seconds, up to their interactive limit \
    (60 minutes unless they changed it). A command that waits for a password while nobody \
    follows the turn is stopped at once. A password that nobody typed is no refusal: when \
    the same read works without sudo, such as journalctl or systemctl status as the user, \
    run that form and say what it does not show. Never ask the user to type an answer at their own \
    prompt. An answer to a question shows in the output and a password never does; behind a \
    program with a terminal of its own (sudo, ssh, docker exec), that program decides. Do \
    not start an ssh ControlMaster or use an ssh control socket (-S, -o ControlPath). Set \
    nested_shell when the command must go to a shell you started inside this one, such as \
    sudo -i or ssh.";

/// What each member of `needs` is for, as the model reads it.
const NEEDS_MEMBERS: &[(&str, &str)] = &[
    (
        "write",
        "Paths to write outside the sandbox's write roots. Name one file when one file is \
         enough: it opens only that file, and efr makes a new file empty before the command \
         runs, so a write that keeps a file that is there (cp -n, set -o noclobber, wget -nc) \
         skips it or fails: use cp or >. To keep a file that was there before, test it with \
         [ -s file ]. The command must write the file in place (>, >>, tee, cp), \
         not replace it with \
         a rename (sed -i, mv); for such a change, use the edit tool. Name a directory only \
         when the request is about the directory. End \
         the word with / for a directory that does not exist yet; efr makes it first. A \
         directory opens all that is in it, but the command cannot remove or rename the \
         directory itself: run that one rmdir or mv with needs.outside. A path in another \
         registered project opens that project. efr cannot open a file that runs code later \
         (such as ~/.zshrc), a hidden path or a path outside the home directory: use \
         write_file or edit, or needs.outside.",
    ),
    (
        "hosts",
        "Hosts that the proxy does not list, such as gitlab.com or api.github.com: the \
         default list has no GitHub API host, so curl of the GitHub API needs it, as gh \
         does. For ssh, name the host \
         with its ssh port, such as github.com:22, or ssh://host:2222 for another port: efr \
         opens that one host and port through its proxy, when it is on. Any other port that \
         is not 443 or \
         80, an IP address or localhost opens the whole network. When the proxy is on, a \
         host with a private address, such as one of the LAN or a tailnet, needs \
         needs.network. A server for the user's \
         browser runs as a job; a contained call reaches its forwarded port on 127.0.0.1 \
         with no need.",
    ),
    (
        "network",
        "The machine's whole network with no proxy: ping, traceroute, a Wi-Fi or DNS check, \
         UDP, the LAN. Only for a call that sends to the network. A read of local state (a \
         file, /proc, /sys, a log in $SCRATCH, iw ... get) needs no network; keep such a \
         read out of the network call.",
    ),
    (
        "view",
        "Read-only views of the machine, with no review. network: the machine's sockets, \
         links, routes and counters for ss, ip and /proc/net; the call sends nothing, and ss \
         -p names no process of the machine (for the owners, run that one ss with \
         needs.outside; it shows the owners of the user's processes only, so say that the \
         others stay hidden). mounts: df and findmnt on \
         the line itself. system_bus and session_bus: status and list queries, such as \
         systemctl status; the view does not serve NetworkManager, so a read with nmcli, \
         such as of the Wi-Fi network, needs bus system, and iw needs needs.network. view \
         network goes \
         only with write, unmask and \
         the mounts view; \
         beside needs.network it is not needed.",
    ),
    (
        "sockets",
        "Unix sockets to connect to, such as the ssh agent's as $SSH_AUTH_SOCK. The docker \
         socket gives root, so it gets the review of needs.outside and cannot go to a job. \
         A path of needs may start with a variable of the user's shell.",
    ),
    (
        "bus",
        "The whole message bus, system or session, for a call that changes something, and \
         bus system for a read with nmcli that shows no secret. For other reads, use view.",
    ),
    (
        "desktop",
        "The control sockets of the user's desktop, by name: hyprland (hyprctl), sway \
         (swaymsg), i3, niri, wayland (wl-copy, wl-paste), x11 (xdotool, xclip).",
    ),
    ("device", "A device node, such as /dev/nvme0n1."),
    (
        "unmask",
        "Masked paths to read: a project's .env, or a tool's login, such as its token file \
         or ~/.ssh. Name the hidden file or folder itself, such as ~/.config/gh/hosts.yml: a \
         folder above it is an error.",
    ),
    (
        "env",
        "Names of shell variables that hold a tool's login, such as GH_TOKEN, which the \
         sandbox removes.",
    ),
    (
        "keyring",
        "The keyring (the Secret Service). The call can read every unlocked entry, so name \
         it only when the tool keeps its login there, as gh and git credential helpers do \
         on most desktops.",
    ),
    (
        "outside",
        "Runs the whole line outside the sandbox with the user's full rights. No other \
         member goes with it.",
    ),
    ("reason", "Why the command needs this, in one sentence. Required. The user reads it."),
];

impl JsonSchema for NeedsInput {
    fn schema_name() -> Cow<'static, str> {
        Cow::Borrowed("Needs")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        let mut schema = Needs::input_schema();
        if let Some(Value::Object(properties)) = schema.get_mut("properties") {
            for (name, text) in NEEDS_MEMBERS {
                if let Some(Value::Object(member)) = properties.get_mut(*name) {
                    member.insert("description".to_owned(), Value::from(*text));
                }
            }
        }
        match schema {
            Value::Object(map) => Schema::from(map),
            _ => Schema::default(),
        }
    }
}

/// How a call's line is typed: into a nested shell with sentinels, or into the hidden
/// zsh as its marks allow.
fn mode(input: &ShellInput) -> RunMode {
    if input.nested_shell { RunMode::Sentinel } else { RunMode::Auto }
}

/// Runs a command line in the conversation's hidden zsh: one long-lived interactive
/// shell with the user's environment and startup files, whose working directory and
/// variables carry over from call to call. The user does not see its screen; a person
/// who follows the turn can answer a command that waits for input. A call that the user
/// approved because it may wait for input keeps running past its timeout while such a
/// person follows, up to [`ToolContext::interactive_limit`].
///
/// It declares the command line, `interactive` for commands that may wait for input
/// at the terminal (`sudo`, `ssh`, an editor, or any nested shell), `may_prompt` for
/// commands that may ask for a password through ssh (`rsync` to another host, `scp`,
/// `git` over the network, a remote shell in `-e` or `GIT_SSH_COMMAND`) and `network`
/// for commands that usually reach the network (`curl`, `git pull`, package installs).
/// They come from the command's words and are a heuristic: the engine judges the
/// command line itself too.
///
/// It also declares the paths the line names, resolved against the hidden shell's
/// directory: every operand of every program as a read (so `cat ~/.ssh/id_ed25519`
/// meets the secrets rule although `cat` may run freely), recursive searches, listings
/// and globs as reads of everything below their directory, the working directory of a
/// search that names no path, and output redirections and the operands of the writer
/// programs (`rm`, `rmdir`, `mkdir`, `touch`, `mv`, `cp`, `ln`, `chmod`, `truncate`,
/// `tee`, and `git rm`, `git mv` and `git worktree add`) as writes. What the text
/// cannot show, such as the files a script or a build writes, it cannot declare; the
/// engine asks for a line it cannot read.
#[derive(Debug, Clone)]
pub struct ShellTool {
    runner: Arc<dyn CommandRunner>,
    output_limit: usize,
    default_timeout: Duration,
    max_timeout: Duration,
}

impl ShellTool {
    /// The tool's name.
    pub const NAME: &'static str = "shell";

    /// The tool over `runner` (the daemon's `ShellSessions`), with a 32 KiB output
    /// limit, a 30 second default timeout and a 10 minute maximum.
    pub fn new(runner: Arc<dyn CommandRunner>) -> Self {
        ShellTool {
            runner,
            output_limit: DEFAULT_OUTPUT_LIMIT,
            default_timeout: RunRequest::DEFAULT_TIMEOUT,
            max_timeout: Duration::from_secs(600),
        }
    }

    /// Sets the most bytes of output the model sees.
    #[must_use]
    pub fn with_output_limit(mut self, output_limit: usize) -> Self {
        self.output_limit = output_limit;
        self
    }

    /// Sets the timeout of a call that names none, and the largest a call may name.
    #[must_use]
    pub fn with_timeouts(mut self, default: Duration, max: Duration) -> Self {
        self.default_timeout = default;
        self.max_timeout = max;
        self
    }

    /// How long a call with `input` waits for its command.
    fn timeout(&self, input: &ShellInput) -> Duration {
        input
            .timeout_seconds
            .map_or(self.default_timeout, Duration::from_secs)
            .min(self.max_timeout)
    }

    /// The model's answer for `result`, after the command ran for `waited`, with what
    /// the sandbox reports after it. `launch` says how the call ran: in the auto
    /// sandbox with its grants, in the exit child, or typed into the hidden shell.
    fn render(
        &self,
        result: &CommandResult,
        waited: Duration,
        launch: &Launched<'_>,
    ) -> ToolResult {
        let contained = launch.run.is_some_and(efr_shell::SandboxRun::contained);
        let mut summary = result.sandbox.as_ref().map(|sandbox| sandbox.summary.clone());
        let mut tainted = summary.as_ref().is_some_and(|summary| !summary.survivors.is_empty());
        if result.completion == Completion::SandboxFailed {
            match sandbox_failure(result) {
                // The client shows why on its own line (efr's auto spec, section 14.7).
                SandboxFailure::NotStarted(reason) => {
                    summary.get_or_insert_default().setup_error = Some(reason);
                }
                // NOTE: a launcher lost after the start may leave the call's processes
                // stopped or running on the shell's terminal (efr's auto spec, 3.13).
                SandboxFailure::Lost(_) => tainted = true,
            }
        }
        let rendered = self
            .render_run(result, waited, contained)
            .with_sandbox(summary)
            .with_sandbox_failed(result.completion == Completion::SandboxFailed)
            .with_shell_tainted(tainted);
        match &result.sandbox {
            Some(sandbox) if result.completion != Completion::SandboxFailed => {
                let failed =
                    result.completion == Completion::Finished && result.exit_code != Some(0);
                let mut notes = Vec::new();
                if let Some(hidden) = &sandbox.hidden_cwd {
                    notes.push(format!(
                        "[efr: the shell is in {}, which the sandbox hides; this call started \
                         in $SCRATCH.]",
                        hidden.display()
                    ));
                }
                if sandbox.started && !sandbox.state_kept {
                    notes.push("[efr: the shell state of this call was not kept.]".to_owned());
                }
                notes.push(sandbox_notes(&sandbox.summary, failed, launch));
                notes.retain(|note| !note.is_empty());
                let notes = notes.join("\n");
                if notes.is_empty() {
                    rendered
                } else {
                    ToolResult { output: format!("{}\n{notes}", rendered.output), ..rendered }
                }
            }
            _ => rendered,
        }
    }

    /// The model's answer for the run of `result`, after the command ran for `waited`.
    fn render_run(&self, result: &CommandResult, waited: Duration, contained: bool) -> ToolResult {
        let cut = truncate_around(&result.output, self.output_limit, result.gap);
        let mut text = cut.text;
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        let cwd = result.cwd_after.display();
        let seconds = waited.as_secs();
        // NOTE: the call answers while its command goes on in the hidden shell, which
        // takes no other call until it ends; the conversation records that.
        let left_running = matches!(
            result.completion,
            Completion::Interactive | Completion::FullScreen | Completion::StillRunning
        );
        let is_error = match result.completion {
            Completion::Finished => {
                let status =
                    result.exit_code.map_or_else(|| "unknown".to_owned(), |code| code.to_string());
                text.push_str(&format!("[exit code {status}, cwd {cwd}]"));
                result.exit_code != Some(0)
            }
            Completion::NotStarted => {
                text.push_str(&format!(
                    "[the command did not run: the line was empty, did not parse, or was \
                     unfinished (an unclosed quote) and was cancelled; cwd {cwd}]"
                ));
                true
            }
            Completion::Interactive => {
                text.push_str(&format!(
                    "[still running after {seconds}s and waiting for input. efr shows the \
                     wait to the user, who answers it in efr's view or after ,shell; never \
                     ask the user to type it at their prompt. Nobody answered in time. The \
                     command keeps running and holds the hidden shell: the next call fails \
                     at once while it waits. cwd {cwd}. The screen ends with:]\n"
                ));
                text.push_str(result.screen_tail.as_deref().unwrap_or_default());
                false
            }
            // NOTE: the user is never asked about a full-screen program, so the text
            // must not say that they could have answered it.
            Completion::FullScreen => {
                text.push_str(&format!(
                    "[still running after {seconds}s: a full-screen program (an editor, a \
                     pager, top) waits at the terminal. Nobody can use it, so it runs until \
                     it ends by itself or the user stops it with ,shell, and the next call \
                     waits for that. Tell the user. Prefer commands that do not take over the \
                     screen. cwd {cwd}. The screen ends with:]\n"
                ));
                text.push_str(result.screen_tail.as_deref().unwrap_or_default());
                false
            }
            // NOTE: sandboxed code can fake a password prompt, so efr never types a
            // secret into a contained call; only an approved exit runs outside.
            Completion::Unanswered if contained => {
                text.push_str(&format!(
                    "[stopped: the command asked for a secret inside the sandbox; efr does \
                     not type secrets into sandboxed commands; ask with needs.outside if it \
                     needs one. cwd {cwd}]"
                ));
                true
            }
            Completion::SandboxFailed => {
                match sandbox_failure(result) {
                    SandboxFailure::NotStarted(reason) => text.push_str(&format!(
                        "[the sandbox could not start: {reason}. The command did not run. cwd \
                         {cwd}]"
                    )),
                    SandboxFailure::Lost(reason) => text.push_str(&format!(
                        "[the sandbox's launcher failed: {reason}. The command may have run; \
                         check what it did before you run it again. cwd {cwd}]"
                    )),
                }
                true
            }
            Completion::Unanswered => {
                text.push_str(&format!(
                    "[stopped: the command asked for hidden input, such as a password, and no \
                     user could answer it at a terminal, so efr interrupted it. If the task \
                     only reads, and the same command works without sudo, run that form. \
                     Else ask the user to run the command in their own terminal, or to \
                     follow this turn in their terminal while you try again. cwd {cwd}]"
                ));
                true
            }
            _ => {
                text.push_str(&format!(
                    "[still running after {seconds}s; the next call waits for it to end. The \
                     user can stop it with ,shell. cwd {cwd}. The screen ends with:]\n"
                ));
                text.push_str(result.screen_tail.as_deref().unwrap_or_default());
                false
            }
        };
        ToolResult::ok(text)
            .with_truncated(cut.truncated || result.truncated())
            .with_exit_code(result.exit_code)
            .with_error(is_error)
            .with_left_running(left_running)
    }
}

#[async_trait]
impl Tool for ShellTool {
    fn spec(&self) -> ToolSpec {
        ToolSpec::for_input::<ShellInput>(Self::NAME, DESCRIPTION)
    }

    fn requirements(
        &self,
        ctx: &ToolContext,
        input: &Value,
    ) -> Result<ToolRequirements, ToolError> {
        let input: ShellInput = parse_input(Self::NAME, input)?;
        // NOTE: a line outside the sandbox reads `$SCRATCH` as the scratch dir, as the
        // one-command rule does, so the engine judges the real paths behind it, links
        // and `..` too (efr's r015 fix plan, B6).
        let scratch = input
            .needs
            .as_ref()
            .filter(|needs| needs.outside)
            .map(|_| ctx.scratch.to_string_lossy());
        let line = shell_words::split_with_scratch(&input.command, scratch.as_deref());
        let commands = programs_of(&line);
        let interactive = interactive(&input, &line);
        let may_prompt = prompts::may_prompt(&line, &input.command);
        let mut network = commands.iter().any(|(program, args)| reaches_network(program, args))
            || networked_git(&input.command);
        if line.opaque {
            // NOTE: the split may miss a program inside quotes or a substitution, so the
            // coarse scan that ignores quotes adds what it finds.
            let coarse = programs(&input.command);
            network |= coarse.iter().any(|program| NETWORK.contains(program));
        }
        if let Some(needs) = &input.needs {
            needs.check().map_err(|source| ToolError::InvalidNeeds { source })?;
        }
        check_job(&input, interactive)?;
        let declared = declare::declared(&line, ctx.command_dir(), ctx.home.path());
        let timeout = self.timeout(&input);
        // NOTE: a job never gets the count: its stderr is its output file.
        let probe = (!input.background)
            .then(|| ProbeLine::of(&input.command, &line))
            .flatten()
            .map(|probe| probe.ask());
        let mut requirements = ToolRequirements::none()
            .with_command(input.command)
            .with_command_dir(ctx.command_dir())
            .with_interactive(interactive)
            .with_may_prompt(may_prompt)
            .with_network(network)
            .with_needs(input.needs)
            .with_nested(input.nested_shell)
            .with_timeout(timeout)
            .with_background(input.background)
            .with_max_minutes(input.max_minutes)
            .with_watch(input.watch.is_some())
            .with_probe(probe.unwrap_or_default());
        for path in declared.reads {
            requirements = requirements.with_read(path);
        }
        for path in declared.trees {
            requirements = requirements.with_read_tree(path);
        }
        for path in declared.writes {
            requirements = requirements.with_write(path);
        }
        Ok(requirements)
    }

    /// A call takes a manual input unless its line goes to a nested shell or starts a
    /// shell or a REPL: the hidden shell refuses one there, because the text would run
    /// as a command line once the command ends. A background job takes none either: its
    /// stdin is `/dev/null`, and the call answers at once. An input that does not parse
    /// takes none; its call fails anyway.
    fn takes_manual_input(&self, input: &Value) -> bool {
        parse_input::<ShellInput>(Self::NAME, input).is_ok_and(|input| {
            !input.background && efr_shell::takes_manual_answers(mode(&input), &input.command)
        })
    }

    async fn invoke(
        &self,
        ctx: ToolContext,
        input: Value,
        out: &mut dyn ToolOutputSink,
    ) -> Result<ToolResult, ToolError> {
        let input: ShellInput = parse_input(Self::NAME, &input)?;
        let timeout = self.timeout(&input);
        let mode = mode(&input);
        // NOTE: the hard or the soft flag: the hidden shell keeps a password wait of a
        // command left running only for a flagged line that a person approved (DS52).
        let line = shell_words::split(&input.command);
        let flagged = interactive(&input, &line) || prompts::may_prompt(&line, &input.command);
        // NOTE: `requirements` read the same line, but the `Tool` trait carries no state
        // from it to `invoke`, which parses the input and splits the line again too. One
        // scan of a command line costs microseconds against a run of a process.
        let probe = ProbeLine::of(&input.command, &line);
        let request = RunRequest::new(input.command, ctx.cwd.clone())
            .with_timeout(timeout)
            .with_mode(mode)
            .with_call(ctx.ids.call_id)
            .with_forget_credentials(ctx.forget_credentials)
            .with_forget_before(ctx.forget_before)
            .with_interactive_limit(ctx.interactive_limit)
            .with_input_limit(ctx.input_limit)
            .with_approval(flagged, ctx.approved_by)
            .with_sandbox(ctx.sandbox.clone())
            .with_scratch(ctx.scratch.clone());
        let mut progress = Relay { out };
        let started = ctx.clock.now();
        match self.runner.run_command(ctx.ids.conversation_id, request, &mut progress).await {
            Ok(result) => {
                // NOTE: a call that a person followed may have run past its timeout, and
                // the model must learn how long it really waited.
                let ran =
                    Duration::try_from(ctx.clock.now().duration_since(started)).unwrap_or_default();
                let launch = Launched { run: ctx.sandbox.as_ref(), home: ctx.home.path() };
                let quiet = probe.is_some_and(|probe| probe.quiet(&result));
                Ok(self.render(&result, timeout.max(ran), &launch).with_quiet(quiet))
            }
            // NOTE: nothing clears a busy shell from here: an interrupt reaches the shell
            // only for a call in flight, and this one never started.
            Err(ShellError::Busy { .. }) => Ok(ToolResult::error(
                "The shell is busy: an unfinished command line or another run holds it, and \
                 nobody can clear it from here now. The command was not run. Tell the user; \
                 a new conversation (,new in their terminal) gets a fresh shell.",
            )),
            Err(ShellError::NotReady { fresh: true, .. }) => {
                Ok(ToolResult::error(not_ready_text(NotReady::Fresh, timeout)))
            }
            // NOTE: the run cannot tell which command holds the shell; efrd waits for a
            // shell before a sandboxed call and names it (`NotReady::Running`).
            Err(ShellError::NotReady { .. }) => {
                Ok(ToolResult::error(not_ready_text(NotReady::Held, timeout)))
            }
            Err(ShellError::HeldBy { command, waiting, .. }) => {
                // NOTE: only outside `auto` can the model type into a nested shell.
                let nested = ctx.sandbox.is_none()
                    && !efr_shell::takes_manual_answers(RunMode::Auto, &command);
                let secret = waiting == InputWait::Hidden;
                let held = NotReady::Waiting { command, input: waiting, secret, nested };
                Ok(ToolResult::error(not_ready_text(held, timeout)))
            }
            Err(ShellError::Exited { .. }) => Ok(ToolResult::error(
                "The shell exited while the command ran. The next call starts a new shell in \
                 the user's working directory; variables and the directory of the old one are \
                 gone.",
            )),
            Err(ShellError::NoIntegration { .. }) => Ok(ToolResult::error(NO_INTEGRATION)),
            Err(ShellError::InvalidCommand { reason }) => Ok(ToolResult::error(format!(
                "The command cannot be typed into a shell: {reason}."
            ))),
            Err(source) => Err(ToolError::Shell { source }),
        }
    }
}

/// The model's answer for a call of full mode in a hidden shell without efr's zsh
/// integration, which could not clear sudo's cached password before the command.
const NO_INTEGRATION: &str = "full mode needs efr's zsh integration in the hidden shell, \
     so it can clear sudo's cached password; this shell started without it. The command \
     was not run. Tell the user.";

/// What holds the hidden shell when a call cannot run in it, for
/// [`not_ready_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum NotReady {
    /// No command ran in the shell yet, and it did not show a ready prompt: the user's
    /// startup files may wait for input or draw a prompt that efr cannot read.
    Fresh,
    /// An earlier command still runs in the shell, and the call cannot tell which.
    Held,
    /// A command that an earlier call left running holds the shell and does not wait
    /// for input.
    Running {
        /// The first 200 characters of its line.
        command: String,
        /// How long it has run.
        ran: Duration,
    },
    /// A command that an earlier call left running holds the shell and waits for input.
    Waiting {
        /// The first 200 characters of its line.
        command: String,
        /// What it waits for.
        input: InputWait,
        /// True when it may wait for a password: a hidden wait, or a visible one whose
        /// prompt looks like a password prompt, of a command outside the sandbox.
        secret: bool,
        /// True when the model can type into it with `nested_shell`: outside `auto`, and
        /// the command is a shell or a REPL (`efr_shell::takes_manual_answers` is false
        /// for it).
        nested: bool,
    },
}

/// The model's answer for a call that did not run because the hidden shell was not
/// ready within `timeout`: what holds it, and what the model can do.
pub fn not_ready_text(held: NotReady, timeout: Duration) -> String {
    let seconds = timeout.as_secs();
    match held {
        NotReady::Fresh => format!(
            "The shell did not show a ready prompt within {seconds}s, so the command was not \
             run. No command ran in this shell yet: the user's startup files (.zshrc) may \
             wait for input or draw a prompt that efr cannot read. Tell the user."
        ),
        NotReady::Held => format!(
            "The shell did not reach its prompt within {seconds}s, so the command was not \
             run: an earlier command still runs in it. Wait for it, or tell the user that \
             ,shell shows it and stops it."
        ),
        NotReady::Running { command, ran } => format!(
            "The hidden shell is busy: `{}` still runs (for {}). The command was not run. \
             Wait for it, or tell the user that ,shell stops it.",
            flat(&command),
            rough(ran)
        ),
        NotReady::Waiting { command, nested: true, .. } => format!(
            "The hidden shell is busy: `{}` still runs and waits for input. The command was \
             not run. If it is a shell or a REPL that you started inside this one, call \
             again with nested_shell set to type into it. Else tell the user, who answers or \
             stops it with ,shell.",
            flat(&command)
        ),
        NotReady::Waiting { command, secret, .. } => {
            let what = if secret { "a password" } else { "input" };
            format!(
                "The hidden shell is busy: `{}` still runs and waits for {what}. efr told the \
                 user, who answers or stops it with ,shell. The command was not run. Do not \
                 call shell again until the user acts, and do not ask the user to type \
                 anything at their prompt; a background job cannot reach that command.",
                flat(&command)
            )
        }
    }
}

/// `command` on one line, at most [`JOB_COMMAND_CHARS`] characters.
fn flat(command: &str) -> String {
    let flat = command.split_whitespace().collect::<Vec<_>>().join(" ");
    if flat.chars().count() <= JOB_COMMAND_CHARS {
        flat
    } else {
        let mut cut: String = flat.chars().take(JOB_COMMAND_CHARS).collect();
        cut.push_str("...");
        cut
    }
}

/// `duration` in rough words: `40 s`, `3 min`, `2 h` or `5 d`.
fn rough(duration: Duration) -> String {
    let secs = duration.as_secs();
    match secs {
        0..60 => format!("{secs} s"),
        60..3_600 => format!("{} min", secs / 60),
        3_600..86_400 => format!("{} h", secs / 3_600),
        _ => format!("{} d", secs / 86_400),
    }
}

/// How a call ran, for the notes after its output.
struct Launched<'a> {
    /// The sandboxed call as efrd prepared it, with the grants of its launch; `None`
    /// for a line typed into the hidden shell.
    run: Option<&'a efr_shell::SandboxRun>,
    /// The user's home directory, which a grant's path names as `~`.
    home: &'a Path,
}

/// How a sandboxed run failed, with the launcher's reason.
enum SandboxFailure {
    /// The command did not run: the setup failed, or the launcher never started it.
    NotStarted(String),
    /// The launcher failed after it started the command, which may have run.
    Lost(String),
}

/// Why a sandboxed run failed. The output is never read for a reason, because
/// sandboxed code may have written it.
fn sandbox_failure(result: &CommandResult) -> SandboxFailure {
    let Some(sandbox) = result.sandbox.as_ref() else {
        return SandboxFailure::NotStarted("the launcher ended before it started".to_owned());
    };
    match (&sandbox.setup_error, &sandbox.launch_error) {
        (Some(reason), _) => SandboxFailure::NotStarted(reason.trim().to_owned()),
        (None, Some(reason)) => SandboxFailure::Lost(reason.trim().to_owned()),
        (None, None) => SandboxFailure::Lost("the launcher ended without its result".to_owned()),
    }
}

/// What the launcher reported about a call, for the model: names only, never values.
///
/// A contained call that failed gets the grants of its launch (F4); one whose sends
/// found no route, the kernel's count (F3); one whose `df` showed the sandbox's mounts,
/// a note of its own (F5). efr never reads the output for a denial, because the
/// command wrote it: injected text must not steer the model toward a grant.
fn sandbox_notes(summary: &SandboxSummary, failed: bool, launch: &Launched<'_>) -> String {
    let mut notes: Vec<String> = Vec::new();
    let run = launch.run.filter(|run| run.contained());
    if let Some(run) = run.filter(|_| summary.confined) {
        if failed {
            notes.push(grants_note(&run.grants, launch.home));
        }
        notes.extend(no_route_note(summary.no_route, run.proxied));
        if summary.mounts_hidden {
            notes.push(MOUNTS_NOTE.to_owned());
        }
    }
    if !summary.kept_out.is_empty() {
        notes.push(format!(
            "[efr: these exports stay in the sandbox: {}. Later contained calls see them; \
             the hidden shell and a command that runs outside the sandbox do not.]",
            summary.kept_out.join(", ")
        ));
    }
    if !summary.dropped.is_empty() {
        notes.push(format!(
            "[efr: these exports were dropped, and no later call sees them: {}.]",
            summary.dropped.join(", ")
        ));
    }
    if !summary.background_stopped.is_empty() {
        notes.push(format!(
            "[efr: these background jobs stopped when the command ended: {}. To keep a \
             process running, call shell with background: true.]",
            summary.background_stopped.join(", ")
        ));
    }
    if !summary.survivors.is_empty() {
        notes.push(format!(
            "[efr: these processes of the command could not be ended: {}. They may still \
             read the terminal, so the next call starts in a new hidden shell, in the \
             user's working directory, without the variables of this one.]",
            summary.survivors.join(", ")
        ));
    }
    // NOTE: the call's own limit is efrd's; the note names the key without the number.
    notes.extend(blocked_note(&summary.blocked, summary.blocked_more, 0));
    // NOTE: a made floor (A10) is no git setting, so it gets its own sentence.
    let (made_floors, quarantined): (Vec<&SurfaceChange>, Vec<&SurfaceChange>) = summary
        .surface_changes
        .iter()
        .filter(|change| change.quarantined)
        .partition(|change| change.rule == FLOOR_CREATED);
    if !quarantined.is_empty() {
        notes.push(format!(
            "[efr: the command changed git settings that run code; efr moved them out of \
             the way, and the user decides whether to keep them: {}.]",
            shown_paths(&quarantined)
        ));
    }
    if !made_floors.is_empty() {
        notes.push(format!(
            "[efr: the command made a path that efr protects, because what is there can \
             run code outside the sandbox later; efr moved it to the quarantine, and the \
             user decides whether to keep it: {}.]",
            shown_paths(&made_floors)
        ));
    }
    notes.join("\n")
}

/// The paths of `changes`, joined for a model note.
fn shown_paths(changes: &[&SurfaceChange]) -> String {
    let paths: Vec<String> =
        changes.iter().map(|change| change.path.display().to_string()).collect();
    paths.join(", ")
}

/// The model's note for the refusals of efr's network proxy in a call or a job (phase
/// D2, DP28): one sentence per reason, in the order in which the reasons first come,
/// each with the hosts that got it, and one for the refusals that `blocked` leaves out
/// (`more`). `max_upload_bytes` is the upload limit of the call; 0 leaves the number out.
/// `None` when the proxy refused nothing.
pub fn blocked_note(blocked: &[Blocked], more: u32, max_upload_bytes: u64) -> Option<String> {
    if blocked.is_empty() && more == 0 {
        return None;
    }
    let mut reasons: Vec<(BlockReason, Vec<String>)> = Vec::new();
    for entry in blocked {
        let host = format!("{}:{}", entry.host, entry.port);
        match reasons.iter_mut().find(|(reason, _)| *reason == entry.reason) {
            Some((_, hosts)) if !hosts.contains(&host) => hosts.push(host),
            Some(_) => {}
            None => reasons.push((entry.reason, vec![host])),
        }
    }
    let mut lines: Vec<String> = reasons
        .into_iter()
        .map(|(reason, hosts)| block_sentence(reason, &hosts.join(", "), max_upload_bytes))
        .collect();
    if more > 0 {
        let connections = if more == 1 { "connection" } else { "connections" };
        lines.push(format!("[efr: the network proxy also refused {more} more {connections}.]"));
    }
    Some(lines.join("\n"))
}

/// The model's note about the bus calls that efr's bus filter refused in a call or a
/// job (phase E, DE11), or that the filter stopped during it (DE8): one sentence that
/// names each refused call as data, with how to ask for the whole bus, and one that
/// says the filter stopped. `refused` comes from the filter's log, with each name,
/// member and path checked against the D-Bus grammar; `more` counts the refusals that
/// it leaves out. `None` when there is nothing to say.
pub fn bus_note(refused: &[BusRefusal], more: u32, stopped: bool) -> Option<String> {
    let mut lines: Vec<String> = Vec::new();
    let count = refused
        .iter()
        .fold(u64::from(more), |count, entry| count.saturating_add(u64::from(entry.count)));
    if count > 0 {
        let calls: Vec<String> = refused.iter().map(refused_call).collect();
        let what = if count == 1 { "a call".to_owned() } else { format!("{count} calls") };
        let mut list = calls.join("; ");
        if more > 0 && !list.is_empty() {
            list.push_str(&format!("; {more} more"));
        }
        let listed = if list.is_empty() { String::new() } else { format!(": {list}") };
        lines.push(format!(
            "[efr: the bus filter refused {what}{listed}. For the whole bus for one command, \
             call shell again with needs.bus.]"
        ));
    }
    if stopped {
        lines.push(
            "[efr: the bus filter stopped during the command, so its bus calls after that \
             failed.]"
                .to_owned(),
        );
    }
    (!lines.is_empty()).then(|| lines.join("\n"))
}

/// One refused call of [`bus_note`]: `bus=system name=N member=M path=P`, without an
/// empty member and path (a refusal of the bus itself), and with `(N times)`.
fn refused_call(entry: &BusRefusal) -> String {
    let bus = match entry.bus {
        BusKind::System => "system",
        BusKind::Session => "session",
        _ => "unknown",
    };
    let mut text = format!("bus={bus} name={}", entry.name);
    if !entry.member.is_empty() {
        text.push_str(&format!(" member={}", entry.member));
    }
    if !entry.path.is_empty() {
        text.push_str(&format!(" path={}", entry.path));
    }
    if entry.count > 1 {
        text.push_str(&format!(" ({} times)", entry.count));
    }
    text
}

/// The sentence of [`blocked_note`] for `reason` and the hosts `hosts`.
fn block_sentence(reason: BlockReason, hosts: &str, max_upload_bytes: u64) -> String {
    let refused = format!("[efr: the network proxy refused {hosts}:");
    match reason {
        BlockReason::NotAllowed => format!(
            "{refused} not on the allow list. To reach a host, call shell again with \
             needs.hosts, with the port when it is not 443. For ssh, name the host with its \
             ssh port: github.com:22, or ssh://host:2222 for another port.]"
        ),
        BlockReason::PrivateAddress => format!(
            "{refused} it resolves to a local or private address. A host grant does not \
             help. For a host of the LAN, use needs.network.]"
        ),
        BlockReason::SniMismatch => format!(
            "{refused} the TLS server name was not the host of the connection. Do not try \
             another way.]"
        ),
        BlockReason::NotTls => format!(
            "{refused} the connection sent no TLS hello with a server name, or it asked for \
             Encrypted Client Hello. For ssh, name the host with its ssh port in needs.hosts, \
             such as github.com:22. Else do not try another way.]"
        ),
        BlockReason::IpLiteral => {
            format!("{refused} the command named an IP address. Do not try another way.]")
        }
        BlockReason::UploadLimit if max_upload_bytes > 0 => format!(
            "[efr: the network proxy cut {hosts}: the command sent more than \
             {max_upload_bytes} bytes, the upload limit of a call (network.max_upload_bytes).]"
        ),
        BlockReason::UploadLimit => format!(
            "[efr: the network proxy cut {hosts}: the command sent more than the upload limit \
             of a call (network.max_upload_bytes).]"
        ),
        BlockReason::Denied => format!(
            "{refused} efr denies this host for this command (the deny list, or a credential \
             that the sandbox cannot hide; a note above says which). A host grant does not \
             help. Do not try another way.]"
        ),
        BlockReason::Method => format!("{refused} plain http allows only GET and HEAD.]"),
        BlockReason::BadRequest => format!("{refused} the request was malformed.]"),
        BlockReason::Limit => format!("{refused} the command had too many open connections.]"),
        _ => format!("{refused} for a reason that this build does not know.]"),
    }
}

/// Passes what a run hears on to the call's output sink.
struct Relay<'a> {
    out: &'a mut dyn ToolOutputSink,
}

impl RunProgress for Relay<'_> {
    fn update(&mut self, update: &OutputUpdate) {
        self.out.update(&update.tail, update.bytes);
    }

    fn input_changed(&mut self, wait: InputWait, looks_secret: bool) {
        self.out.input_changed(wait, looks_secret);
    }

    fn can_answer_hidden(&mut self) -> bool {
        self.out.can_answer_hidden()
    }

    fn can_answer(&mut self) -> bool {
        self.out.can_answer()
    }
}

/// Programs that may wait for input at the terminal.
const INTERACTIVE: &[&str] = &[
    "sudo", "su", "doas", "pkexec", "passwd", "chsh", "ssh", "sftp", "ftp", "telnet", "vi", "vim",
    "nvim", "nano", "emacs", "less", "more", "man", "top", "htop", "btop",
];

/// Programs that usually reach the network. `pacman` reaches it only to sync, install
/// or upgrade; [`reaches_network`] reads its options when the line is plain.
const NETWORK: &[&str] = &[
    "curl", "wget", "ssh", "scp", "sftp", "rsync", "ftp", "telnet", "nc", "ncat", "ping", "dig",
    "nslookup", "host", "pacman", "yay", "paru", "apt", "apt-get", "dnf", "zypper", "brew", "pip",
    "pip3", "pipx", "npm", "pnpm", "yarn", "npx", "docker", "podman", "flatpak", "snap",
];

/// The git subcommands that reach a remote.
const GIT_NETWORK: &[&str] = &["clone", "fetch", "pull", "push", "ls-remote", "submodule"];

/// Words that run the program after them.
const WRAPPERS: &[&str] =
    &["sudo", "doas", "env", "command", "builtin", "exec", "nohup", "time", "nice"];

/// The program of each simple command of the split `line` with its arguments, past
/// leading assignments and wrappers such as `sudo` or `env` (which count themselves),
/// as base names. `command -v` and `command -V` only look a program up.
fn programs_of(line: &shell_words::Line) -> Vec<(String, Vec<String>)> {
    let mut programs = Vec::new();
    for command in &line.commands {
        let mut rest = command.program_and_args();
        while let Some((first, args)) = rest.split_first() {
            let program = first.text.rsplit('/').next().unwrap_or(&first.text).to_owned();
            let args: Vec<String> = args.iter().map(|word| word.text.clone()).collect();
            let looks_up =
                program == "command" && args.iter().any(|arg| arg == "-v" || arg == "-V");
            let wraps = WRAPPERS.contains(&program.as_str()) && !looks_up;
            programs.push((program, args));
            if !wraps {
                break;
            }
            let next = rest[1..].iter().position(|word| {
                !word.text.starts_with('-') && !shell_words::is_assignment(&word.text)
            });
            rest = match next {
                Some(at) => &rest[1 + at..],
                None => &[],
            };
        }
    }
    programs
}

/// The subcommands of `npm`, `pnpm` and `yarn` that run the project's own scripts
/// instead of fetching packages.
const NODE_LOCAL: &[&str] = &["run", "run-script", "test", "build", "lint", "start"];

/// True when `program` with `args` usually reaches the network.
fn reaches_network(program: &str, args: &[String]) -> bool {
    // NOTE: a script may reach the network as a build or a test may; the permission
    // modes judge running it, and only installing packages declares the network.
    if matches!(program, "npm" | "pnpm" | "yarn")
        && args.first().is_some_and(|first| NODE_LOCAL.contains(&first.as_str()))
    {
        return false;
    }
    if program != "pacman" {
        return NETWORK.contains(&program);
    }
    // Querying, searching and showing read the local databases; syncing, installing,
    // upgrading, downloading and refreshing the file database fetch from mirrors.
    let Some(operation) = args.iter().find(|arg| arg.starts_with('-')) else {
        return true;
    };
    if operation.starts_with("--") {
        return !matches!(operation.as_str(), "--query" | "--remove" | "--deptest" | "--database");
    }
    let letters = &operation[1..];
    match letters.chars().next() {
        Some('Q' | 'R' | 'T' | 'D') => false,
        Some('S') => {
            letters.contains(['y', 'u', 'w'])
                || !letters[1..].chars().any(|c| matches!(c, 's' | 'i' | 'l' | 'g' | 'p'))
        }
        Some('F') => letters.contains('y'),
        _ => true,
    }
}

/// The program of each simple command in `line`: split at `;`, `|`, `&`, newlines,
/// parentheses and backquotes, past leading `NAME=value` assignments and wrappers
/// such as `sudo` or `env` (which count themselves), as base names. Quoting is not
/// parsed, so it finds a program too many rather than too few, for a line that the
/// split could not read whole.
fn programs(line: &str) -> Vec<&str> {
    let mut programs = Vec::new();
    for segment in segments(line) {
        for word in segment.split_whitespace() {
            let word = word.trim_matches(['"', '\'', '$', '{', '}']);
            if word.is_empty() || shell_words::is_assignment(word) || word.starts_with('-') {
                continue;
            }
            let program = word.rsplit('/').next().unwrap_or(word);
            programs.push(program);
            if !WRAPPERS.contains(&program) {
                break;
            }
        }
    }
    programs
}

/// The segments of `line` at `;`, `|`, `&`, newlines, parentheses and backquotes, as
/// the coarse scans read them, which do not parse quotes.
fn segments(line: &str) -> impl Iterator<Item = &str> {
    line.split([';', '|', '&', '\n', '(', ')', '`'])
}

/// The subcommand of the first `git` of `segment`, past the options of git itself, with
/// the words after it.
fn git_subcommand(segment: &str) -> Option<(&str, std::str::SplitWhitespace<'_>)> {
    let mut words = segment.split_whitespace();
    words.by_ref().find(|word| *word == "git")?;
    loop {
        let word = words.next()?;
        if GIT_VALUE_OPTIONS.contains(&word) {
            words.next();
        } else if !word.starts_with('-') {
            return Some((word, words));
        }
    }
}

/// True when a `git` command in `line` uses a subcommand that reaches a remote.
fn networked_git(line: &str) -> bool {
    segments(line).any(|segment| {
        git_subcommand(segment).is_some_and(|(subcommand, _)| GIT_NETWORK.contains(&subcommand))
    })
}

#[cfg(test)]
mod tests;
