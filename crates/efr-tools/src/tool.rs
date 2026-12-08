//! The tool boundary: what a tool tells the model, what a call needs, what it returns.

use std::collections::HashSet;
use std::fmt;
use std::path::PathBuf;
use std::time::Duration;

use async_trait::async_trait;
use efr_protocol::{InputWait, Needs, SandboxSummary};
use efr_scope::Home;
use schemars::JsonSchema;
use serde::de::DeserializeOwned;
use serde_json::Value;

use crate::{ToolContext, ToolError, WrittenDiff, paths};

/// One tool the model can call.
///
/// The conversation asks [`requirements`](Tool::requirements) first and passes the
/// answer to the permission engine; only an allowed or approved call reaches
/// [`invoke`](Tool::invoke). A tool never asks for or grants a permission itself
/// (`xtask/src/deps.rs` forbids `efr-tools -> efr-permissions`), so declaring
/// everything a call touches is the tool's whole contract: the engine cannot judge
/// what a tool does not declare.
#[async_trait]
pub trait Tool: Send + Sync + fmt::Debug {
    /// The name, description and input schema the model sees. The registry asks once,
    /// when the tool is registered.
    fn spec(&self) -> ToolSpec;

    /// What a call with `input` needs: every path with its access mode, the command
    /// line it runs, and whether it talks to the network or may wait for input. Pure:
    /// it resolves paths lexically against the context and touches no file; the caller
    /// adds what they reach through symbolic links with
    /// [`ToolRequirements::with_real_paths`].
    fn requirements(&self, ctx: &ToolContext, input: &Value)
    -> Result<ToolRequirements, ToolError>;

    /// What a call with `input` would change, for the user who approves it, such as a
    /// diff of the file a write replaces. It reads but never changes anything; a call
    /// that cannot be previewed has none, and so does every tool by default.
    async fn preview(&self, _ctx: &ToolContext, _input: &Value) -> Option<String> {
        None
    }

    /// True when a call with `input` takes an input that the user chooses to type
    /// while it reports no wait, as a command that prints nothing for a while may need.
    /// Pure, like [`requirements`](Tool::requirements). No tool takes one by default.
    fn takes_manual_input(&self, _input: &Value) -> bool {
        false
    }

    /// Runs the call. Output that grows while the call runs goes to `out`.
    async fn invoke(
        &self,
        ctx: ToolContext,
        input: Value,
        out: &mut dyn ToolOutputSink,
    ) -> Result<ToolResult, ToolError>;
}

/// A tool as the model sees it. The conversation copies it into the provider's own
/// tool definition.
///
/// A function tool takes a JSON object that `input_schema` describes. A freeform tool
/// takes plain text that `grammar` describes, such as a patch; its `input_schema` is
/// the schema of its function form, one string member [`FREEFORM_INPUT`], which a
/// provider sends to a model that does not take freeform tools. Either way the tool
/// reads the text with [`freeform_text`].
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolSpec {
    /// The name the model calls the tool by, such as `shell`.
    pub name: String,
    /// What the tool does, for the model.
    pub description: String,
    /// The JSON Schema of the tool's input object; for a freeform tool, of its function
    /// form.
    pub input_schema: Value,
    /// The grammar of a freeform tool's text input; `None` for a function tool.
    pub grammar: Option<ToolGrammar>,
}

/// The grammar of a freeform tool's text input.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolGrammar {
    /// A Lark context-free grammar, the form the Responses API takes for a `custom`
    /// tool.
    Lark(String),
}

/// The member that holds the text when a freeform tool is called in its function form.
/// It must equal `efr_provider::FREEFORM_INPUT`; a test of the daemon, which knows both
/// crates, checks it.
pub const FREEFORM_INPUT: &str = "input";

/// The text of a freeform tool's call: the input itself when the model wrote it as
/// text (a JSON string), or the string member [`FREEFORM_INPUT`] of the function form.
/// `None` for any other input.
pub fn freeform_text(input: &Value) -> Option<&str> {
    match input {
        Value::String(text) => Some(text),
        Value::Object(members) => members.get(FREEFORM_INPUT).and_then(Value::as_str),
        _ => None,
    }
}

impl ToolSpec {
    /// A spec with an explicit schema.
    pub fn new(
        name: impl Into<String>,
        description: impl Into<String>,
        input_schema: Value,
    ) -> Self {
        ToolSpec { name: name.into(), description: description.into(), input_schema, grammar: None }
    }

    /// A freeform tool whose text input `grammar` describes. Its function form takes
    /// the text in the one string member [`FREEFORM_INPUT`].
    pub fn freeform(
        name: impl Into<String>,
        description: impl Into<String>,
        grammar: ToolGrammar,
    ) -> Self {
        let input_schema = serde_json::json!({
            "type": "object",
            "properties": {
                FREEFORM_INPUT: {
                    "type": "string",
                    "description": "The whole input of the tool as plain text, in the format that the tool's description gives.",
                },
            },
            "required": [FREEFORM_INPUT],
            "additionalProperties": false,
        });
        ToolSpec {
            name: name.into(),
            description: description.into(),
            input_schema,
            grammar: Some(grammar),
        }
    }

    /// A spec whose schema is generated from the input type `T` (schemars), without the
    /// `$schema` and `title` keys that provider APIs do not want.
    pub fn for_input<T: JsonSchema>(
        name: impl Into<String>,
        description: impl Into<String>,
    ) -> Self {
        let mut schema = schemars::schema_for!(T);
        schema.remove("$schema");
        schema.remove("title");
        ToolSpec::new(name, description, schema.to_value())
    }
}

/// Parses a call's input as `T`, naming the tool when it does not match.
pub(crate) fn parse_input<T: DeserializeOwned>(tool: &str, input: &Value) -> Result<T, ToolError> {
    T::deserialize(input)
        .map_err(|source| ToolError::InvalidInput { tool: tool.to_owned(), source })
}

/// What a call does with a path. Creating, replacing and deleting a file count as
/// writing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum AccessMode {
    /// The call reads the path or lists the directory.
    Read,
    /// The call reads the path and may read anything below it, as a recursive search
    /// or a glob does.
    ReadTree,
    /// The call creates, changes or deletes the path.
    Write,
}

/// One path a call touches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathAccess {
    /// The absolute path, resolved lexically from the call's input.
    pub path: PathBuf,
    /// What the call does with it.
    pub mode: AccessMode,
}

/// What one call needs, for the permission engine.
///
/// `Debug` shows the command line's length, not its text: a command can carry a
/// secret, such as `export TOKEN=...`.
#[derive(Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolRequirements {
    /// The paths the call reads or writes.
    pub paths: Vec<PathAccess>,
    /// The command line the call runs in the hidden shell.
    pub command: Option<String>,
    /// The directory the command line starts in.
    pub command_dir: Option<PathBuf>,
    /// True when the call talks to the network.
    pub network: bool,
    /// True when the call may wait for input at the terminal, such as a `sudo`
    /// password.
    pub interactive: bool,
    /// True when the call may ask for a password or a question at the terminal through
    /// a program that `interactive` does not cover, such as `rsync` to another host,
    /// `scp` or `git` over ssh (the soft flag). It adds no permission reason and does not
    /// refuse a job: it lets a call outside the sandbox run past the model's timeout
    /// while a person who can answer follows the turn.
    pub may_prompt: bool,
    /// What the model asks for beyond the `auto` sandbox (the shell tool's `needs`).
    /// Only the `auto` mode reads it.
    pub needs: Option<Needs>,
    /// True when the call types its line into a shell that runs inside the hidden one
    /// (the shell tool's `nested_shell`), which the `auto` mode refuses.
    pub nested: bool,
    /// How long the call may wait for its command, for a tool that runs one. The daemon
    /// waits no longer than this for the hidden shell before it plans a sandboxed call.
    pub timeout: Option<Duration>,
    /// True when the call deletes or moves a file (a delete or a move of
    /// `apply_patch`). Undo cannot bring such a file back yet, so the engine asks for it
    /// in every mode. The paths it touches are declared as writes too.
    pub destructive: bool,
    /// Each declared path that reaches another path through a symbolic link, with the
    /// path it reaches, as [`ToolRequirements::with_real_paths`] found them: a write of
    /// `~/.zshrc` that links into `~/dotfiles` gives `(~/.zshrc, ~/dotfiles/zsh/.zshrc)`.
    pub links: Vec<(PathBuf, PathBuf)>,
    /// True when the call starts a background job (the shell tool's
    /// `background: true`), which runs on after the call answers.
    pub background: bool,
    /// The time limit of the job in minutes that the call asked for (the shell tool's
    /// `max_minutes`); `None` takes the default.
    pub max_minutes: Option<u32>,
    /// True when the job has a watch pattern (the shell tool's `watch`).
    pub watch: bool,
    /// What the quiet rule of a probe asks of the sandbox's launcher for a `shell` call
    /// whose line ends in a probe. No permission code reads it.
    pub probe: ProbeAsk,
}

/// What the quiet rule of a probe asks of the sandbox's launcher for one contained
/// `shell` call, besides the line (efr's r016 plan, section 5). efrd copies it into the
/// call's spec; a job and a call outside the sandbox get neither.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProbeAsk {
    /// Count the bytes that the call writes to its stderr. Every line that ends in a
    /// probe asks for it, also when each stage hides its stderr: an error of zsh itself,
    /// such as a glob that matches nothing, still writes to the stderr of the call, and
    /// only the count shows it. False (the default) for a line that ends in no probe.
    pub count_stderr: bool,
    /// Say whether the child shell starts with `errexit`, `errreturn` or `pipefail` on:
    /// one of these options could give the line the exit code of another command.
    pub check_options: bool,
}

impl ToolRequirements {
    /// No requirements.
    pub fn none() -> Self {
        ToolRequirements::default()
    }

    /// Adds a path the call reads.
    #[must_use]
    pub fn with_read(mut self, path: impl Into<PathBuf>) -> Self {
        self.paths.push(PathAccess { path: path.into(), mode: AccessMode::Read });
        self
    }

    /// Adds a directory the call reads with everything below it.
    #[must_use]
    pub fn with_read_tree(mut self, path: impl Into<PathBuf>) -> Self {
        self.paths.push(PathAccess { path: path.into(), mode: AccessMode::ReadTree });
        self
    }

    /// Adds a path the call writes.
    #[must_use]
    pub fn with_write(mut self, path: impl Into<PathBuf>) -> Self {
        self.paths.push(PathAccess { path: path.into(), mode: AccessMode::Write });
        self
    }

    /// Adds, after each declared path that reaches the file system through a symbolic
    /// link, the path it reaches, with the same access, so the permission engine judges
    /// both: `cat notes` where `notes` links to `~/.ssh/id_ed25519` also declares the
    /// key, and the root of a recursive search that is a link also declares its target.
    /// A home reached through a link is not added, because the engine knows both forms
    /// of it, and nothing is added for a path the file system cannot resolve.
    ///
    /// The paths come from [`Tool::requirements`] lexically, so this is the one step
    /// that reads the file system. It blocks; async callers run it in `spawn_blocking`.
    #[must_use]
    pub fn with_real_paths(mut self, home: &Home) -> Self {
        // NOTE: one look-up of each dir for the whole call, so the paths below a dir
        // that does not exist cost nothing more.
        let mut forms = paths::RealForms::new(home);
        let mut paths: Vec<PathAccess> = Vec::with_capacity(self.paths.len());
        // NOTE: sets beside the lists, made at the first path that reaches another, so
        // a line of many such paths does not compare each with every path before it.
        let mut paths_seen: Option<HashSet<(PathBuf, AccessMode)>> = None;
        let mut links_seen: Option<HashSet<(PathBuf, PathBuf)>> = None;
        for access in self.paths {
            let real = if access.path.is_absolute() { forms.real_form(&access.path) } else { None };
            let mode = access.mode;
            if let Some(paths_seen) = &mut paths_seen {
                paths_seen.insert((access.path.clone(), mode));
            }
            let declared = real.is_some().then(|| access.path.clone());
            paths.push(access);
            let (Some(real), Some(declared)) = (real, declared) else { continue };
            let paths_seen = paths_seen.get_or_insert_with(|| {
                paths.iter().map(|known| (known.path.clone(), known.mode)).collect()
            });
            let links_seen = links_seen.get_or_insert_with(|| self.links.iter().cloned().collect());
            if links_seen.insert((declared.clone(), real.clone())) {
                self.links.push((declared, real.clone()));
            }
            if paths_seen.insert((real.clone(), mode)) {
                paths.push(PathAccess { path: real, mode });
            }
        }
        self.paths = paths;
        self
    }

    /// Sets the command line the call runs.
    #[must_use]
    pub fn with_command(mut self, command: impl Into<String>) -> Self {
        self.command = Some(command.into());
        self
    }

    /// Sets the directory the command line starts in.
    #[must_use]
    pub fn with_command_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.command_dir = Some(dir.into());
        self
    }

    /// Sets whether the call talks to the network.
    #[must_use]
    pub fn with_network(mut self, network: bool) -> Self {
        self.network = network;
        self
    }

    /// Sets whether the call may wait for input at the terminal.
    #[must_use]
    pub fn with_interactive(mut self, interactive: bool) -> Self {
        self.interactive = interactive;
        self
    }

    /// Sets whether the call may ask for a password or a question through a program
    /// that `interactive` does not cover.
    #[must_use]
    pub fn with_may_prompt(mut self, may_prompt: bool) -> Self {
        self.may_prompt = may_prompt;
        self
    }

    /// Sets what the model asks for beyond the `auto` sandbox.
    #[must_use]
    pub fn with_needs(mut self, needs: Option<Needs>) -> Self {
        self.needs = needs;
        self
    }

    /// Sets whether the call types its line into a nested shell.
    #[must_use]
    pub fn with_nested(mut self, nested: bool) -> Self {
        self.nested = nested;
        self
    }

    /// Sets how long the call may wait for its command.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    /// Sets whether the call deletes or moves a file.
    #[must_use]
    pub fn with_destructive(mut self, destructive: bool) -> Self {
        self.destructive = destructive;
        self
    }

    /// Sets whether the call starts a background job.
    #[must_use]
    pub fn with_background(mut self, background: bool) -> Self {
        self.background = background;
        self
    }

    /// Sets the time limit of the job that the call asked for.
    #[must_use]
    pub fn with_max_minutes(mut self, max_minutes: Option<u32>) -> Self {
        self.max_minutes = max_minutes;
        self
    }

    /// Sets whether the job has a watch pattern.
    #[must_use]
    pub fn with_watch(mut self, watch: bool) -> Self {
        self.watch = watch;
        self
    }

    /// Sets what the quiet rule of a probe asks of the sandbox's launcher.
    #[must_use]
    pub fn with_probe(mut self, probe: ProbeAsk) -> Self {
        self.probe = probe;
        self
    }
}

impl fmt::Debug for ToolRequirements {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolRequirements")
            .field("paths", &self.paths)
            .field("command", &self.command.as_ref().map(|command| CommandLength(command.len())))
            .field("command_dir", &self.command_dir)
            .field("network", &self.network)
            .field("interactive", &self.interactive)
            .field("may_prompt", &self.may_prompt)
            .field("needs", &self.needs)
            .field("nested", &self.nested)
            .field("timeout", &self.timeout)
            .field("destructive", &self.destructive)
            .field("background", &self.background)
            .field("max_minutes", &self.max_minutes)
            .field("watch", &self.watch)
            .field("probe", &self.probe)
            .finish()
    }
}

struct CommandLength(usize);

impl fmt::Debug for CommandLength {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "<{} bytes>", self.0)
    }
}

/// What a call returns to the model.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct ToolResult {
    /// The text the model sees, truncated in the middle when it is long.
    pub output: String,
    /// True when `output` was truncated.
    pub truncated: bool,
    /// True when the call failed: an error result for the model, or a command that
    /// did not exit with 0.
    pub is_error: bool,
    /// The exit status, for a tool that runs a command.
    pub exit_code: Option<i32>,
    /// What a call through the `auto` sandbox's launcher reported: names only, never
    /// values. `None` for a call that did not run through the launcher, or whose
    /// launcher wrote no result.
    pub sandbox: Option<SandboxSummary>,
    /// True when a call through the launcher could not start: the sandbox failed, not
    /// the command, so the daemon checks the sandbox again.
    pub sandbox_failed: bool,
    /// True when a process of the call may still hold the hidden shell's terminal: a
    /// launcher lost after it started the command, or a survivor of an approved exit.
    /// The daemon closes that shell, and the next call starts a new one.
    pub shell_tainted: bool,
    /// True when the call answered while its command goes on in the hidden shell (its
    /// timeout passed): the shell takes no other call until that command ends.
    pub left_running: bool,
    /// The files that a file tool changed and what it changed in each, in the order
    /// it changed them; empty for other tools and for a call that changed nothing.
    pub written: Vec<WrittenFile>,
    /// The image files that the call read, which the model sees as images: the file of
    /// a `read_file` call on a PNG, JPEG, GIF or WebP image. Empty for other calls.
    pub media: Vec<ToolMedia>,
    /// True when a `shell` call that exited with a code other than 0 is a quiet probe:
    /// a check such as `rg` or `test` that said "no" and wrote nothing to the
    /// terminal's stderr (efr's r016 plan, section 5). It stays an error for the model.
    pub quiet: bool,
}

/// An image file that a call read, with its bytes, for the daemon's intake of an
/// attachment. `Debug` shows only the length of the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ToolMedia {
    /// The file, absolute.
    pub path: PathBuf,
    /// Its bytes, at most the read limit of the tool.
    pub bytes: Vec<u8>,
}

impl fmt::Debug for ToolMedia {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ToolMedia")
            .field("path", &self.path)
            .field("bytes", &CommandLength(self.bytes.len()))
            .finish()
    }
}

/// A file that a file tool changed, and what it changed in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WrittenFile {
    /// The file, absolute: where it is after the call, or where it was for a delete.
    pub path: PathBuf,
    /// What happened to it.
    pub kind: WrittenKind,
    /// True when the file held bytes that are not UTF-8 text before the write, so no
    /// diff and no line counts are made.
    pub binary: bool,
    /// The diff of the change and its line counts: at most
    /// [`MAX_CALL_DIFF_LINES`](efr_protocol::MAX_CALL_DIFF_LINES) lines. `None` for a
    /// binary file and for a write that left the content as it was.
    pub diff: Option<WrittenDiff>,
}

/// What a file tool did to one file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WrittenKind {
    /// No file was there; the call created it.
    Created,
    /// The call replaced the content of a file that was there.
    Changed,
    /// The call removed the file.
    Deleted,
    /// The call moved the file here from `from`, maybe with a new content.
    Moved {
        /// Where the file was, absolute.
        from: PathBuf,
    },
}

impl ToolResult {
    /// A successful result.
    pub fn ok(output: impl Into<String>) -> Self {
        ToolResult {
            output: output.into(),
            truncated: false,
            is_error: false,
            exit_code: None,
            sandbox: None,
            sandbox_failed: false,
            shell_tainted: false,
            left_running: false,
            written: Vec::new(),
            media: Vec::new(),
            quiet: false,
        }
    }

    /// A failed result: the model reads `output` and decides what to do next.
    pub fn error(output: impl Into<String>) -> Self {
        ToolResult { is_error: true, ..ToolResult::ok(output) }
    }

    /// Marks the result as failed or not.
    #[must_use]
    pub fn with_error(mut self, is_error: bool) -> Self {
        self.is_error = is_error;
        self
    }

    /// Marks the output as truncated or not.
    #[must_use]
    pub fn with_truncated(mut self, truncated: bool) -> Self {
        self.truncated = truncated;
        self
    }

    /// Sets the exit status.
    #[must_use]
    pub fn with_exit_code(mut self, exit_code: Option<i32>) -> Self {
        self.exit_code = exit_code;
        self
    }

    /// Sets what the sandbox's launcher reported.
    #[must_use]
    pub fn with_sandbox(mut self, sandbox: Option<SandboxSummary>) -> Self {
        self.sandbox = sandbox;
        self
    }

    /// Marks the call as one whose sandbox could not start.
    #[must_use]
    pub fn with_sandbox_failed(mut self, failed: bool) -> Self {
        self.sandbox_failed = failed;
        self
    }

    /// Marks the hidden shell as one that a process of the call may still hold.
    #[must_use]
    pub fn with_shell_tainted(mut self, tainted: bool) -> Self {
        self.shell_tainted = tainted;
        self
    }

    /// Marks the call as one that answered while its command goes on in the hidden
    /// shell.
    #[must_use]
    pub fn with_left_running(mut self, left: bool) -> Self {
        self.left_running = left;
        self
    }

    /// Sets the files that a file tool changed.
    #[must_use]
    pub fn with_written(mut self, written: Vec<WrittenFile>) -> Self {
        self.written = written;
        self
    }

    /// Sets the image files that the call read.
    #[must_use]
    pub fn with_media(mut self, media: Vec<ToolMedia>) -> Self {
        self.media = media;
        self
    }

    /// Marks the call as a quiet probe or not.
    #[must_use]
    pub fn with_quiet(mut self, quiet: bool) -> Self {
        self.quiet = quiet;
        self
    }
}

/// Hears a call's output while it runs, and whether its command waits for input; the
/// conversation turns them into coalesced `ToolCallOutputUpdated` events and
/// `ToolCallInputChanged` events.
pub trait ToolOutputSink: Send {
    /// The end of the output so far and the size of all of it in bytes.
    fn update(&mut self, tail: &str, bytes: u64);

    /// The call's command started or stopped waiting for input; each change comes
    /// once. `looks_secret` is true for a visible wait whose prompt reads like a
    /// password prompt behind a relay, where the program on the inner terminal decides
    /// whether the answer is shown. Ignored by default.
    fn input_changed(&mut self, _wait: InputWait, _looks_secret: bool) {}

    /// Whether a person can answer hidden input, such as a password, for this call
    /// now. Asked when the command starts to wait for hidden input and again while it
    /// waits; `false` stops the command. True by default, which lets it wait until it
    /// ends or the call's timeout passes.
    fn can_answer_hidden(&mut self) -> bool {
        true
    }

    /// Whether a person who can type answers follows the call now, which keeps a call
    /// with an [`interactive_limit`](crate::ToolContext::interactive_limit) running past
    /// its timeout. False by default, which keeps the timeout.
    fn can_answer(&mut self) -> bool {
        false
    }
}

impl<F: FnMut(&str, u64) + Send> ToolOutputSink for F {
    fn update(&mut self, tail: &str, bytes: u64) {
        self(tail, bytes);
    }
}

#[cfg(test)]
mod tests;
