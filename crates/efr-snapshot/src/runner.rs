//! How this crate runs git on a store: hardened, under a timeout, off the async
//! workers.
//!
//! Every command goes through `efr_scope::Git::command` (no prompt, no optional locks,
//! the variables that point git elsewhere removed) and then gets the store's own
//! `GIT_DIR` and `GIT_INDEX_FILE`, the root as `GIT_WORK_TREE` when it reads files, no
//! system or global config, and `-c` settings that switch off everything that could
//! run code or write outside the store: fsmonitor, hooks, the untracked cache,
//! automatic gc, line-end conversion. No filter or diff driver is defined, so a
//! `.gitattributes` in a root cannot run anything. The store's own `info/attributes`
//! turns off every attribute that changes bytes, and no other attribute file outside
//! the root is read (`core.attributesFile=/dev/null`, `GIT_ATTR_NOSYSTEM=1`), so each
//! blob holds the exact bytes of its file. This runner never reads or writes the
//! project's own `.git`; the project's refs and objects go through the second hardened
//! mode of `project_git.rs`, which a snapshot uses to read them and only an applied
//! undo uses to write them.

use std::ffi::{OsStr, OsString};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;

use efr_scope::{Git, Home};
use efr_stdx::time::Clock;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::process::ChildStderr;

use crate::SnapshotError;
use crate::store::Store;

/// The `-c` settings of every command.
const HARDENING: &[&str] = &[
    "core.fsmonitor=false",
    "core.hooksPath=/dev/null",
    "core.untrackedCache=false",
    "core.autocrlf=false",
    "core.safecrlf=false",
    "core.symlinks=true",
    "core.attributesFile=/dev/null",
    "core.quotePath=false",
    "gc.auto=0",
    "gc.autoDetach=false",
    "maintenance.auto=false",
    "diff.noprefix=false",
    "diff.renames=true",
    "commit.gpgSign=false",
];

/// Variables that would change what a command does, beyond those `Git::command`
/// removes.
const SCRUBBED_ENV: &[&str] = &[
    "GIT_EXTERNAL_DIFF",
    "GIT_DIFF_OPTS",
    "GIT_ATTR_SOURCE",
    "GIT_REPLACE_REF_BASE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_SHALLOW_FILE",
    "GIT_QUARANTINE_PATH",
    "GIT_ICASE_PATHSPECS",
    "GIT_GLOB_PATHSPECS",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_TRACE",
    "GIT_EDITOR",
    "GIT_PAGER",
];

/// The most bytes of a command's standard error that [`Run::stderr`] keeps.
pub(crate) const MAX_STDERR_BYTES: usize = 8 * 1024;

/// What one command printed and whether it succeeded.
#[derive(Debug, Default)]
pub(crate) struct Output {
    pub(crate) success: bool,
    /// The exit code, `None` when a signal ended the command.
    pub(crate) code: Option<i32>,
    pub(crate) stdout: Vec<u8>,
    /// The first [`MAX_STDERR_BYTES`] of the standard error with [`Run::stderr`], else
    /// empty.
    pub(crate) stderr: Vec<u8>,
}

impl Output {
    /// The first line of the standard error that starts with `fatal:`, else empty.
    pub(crate) fn fatal_line(&self) -> String {
        let stderr = String::from_utf8_lossy(&self.stderr);
        stderr.lines().find(|line| line.starts_with("fatal:")).unwrap_or_default().to_owned()
    }
}

/// One command on a store.
#[derive(Debug, Default)]
pub(crate) struct Run<'a> {
    /// The root, set as `GIT_WORK_TREE` and the working directory; without it the
    /// command runs in the store's directory and reads no file of the root.
    pub(crate) work_tree: Option<&'a Path>,
    /// Bytes for the command's standard input.
    pub(crate) stdin: Option<Vec<u8>>,
    /// Parts of the command's standard input, written as they come, after `stdin`; the
    /// input ends when the sender goes.
    pub(crate) feed: Option<tokio::sync::mpsc::Receiver<Vec<u8>>>,
    /// Reads every pathspec literally, so a file name such as `*` or `:(top)` names
    /// only itself.
    pub(crate) literal: bool,
    /// The author and committer time of a commit, in git's `<seconds> +0000` form.
    pub(crate) commit_time: Option<String>,
    /// Keeps the first [`MAX_STDERR_BYTES`] of the standard error in
    /// [`Output::stderr`]; without it the standard error goes nowhere.
    pub(crate) stderr: bool,
    /// An index file in place of the store's persistent one, for a tree that efr
    /// builds from other trees.
    pub(crate) index: Option<&'a Path>,
}

/// Runs git on stores.
#[derive(Debug, Clone)]
pub(crate) struct Runner {
    git: Git,
    home: Home,
    clock: Arc<dyn Clock>,
    timeout: Duration,
    excludes_file: Option<PathBuf>,
}

impl Runner {
    pub(crate) fn new(
        git: Git,
        home: Home,
        clock: Arc<dyn Clock>,
        timeout: Duration,
        excludes_file: Option<PathBuf>,
    ) -> Self {
        Runner { git, home, clock, timeout, excludes_file }
    }

    pub(crate) fn clock(&self) -> &Arc<dyn Clock> {
        &self.clock
    }

    /// The git command of a run in `cwd` with `args`, before any hardening: the
    /// environment of `efr_scope::Git::command` and [`SCRUBBED_ENV`] removed.
    pub(crate) fn bare_command(&self, cwd: &Path, args: &[OsString]) -> tokio::process::Command {
        let mut command = self.git.command(cwd, &self.home, args);
        for name in SCRUBBED_ENV {
            command.env_remove(name);
        }
        command
    }

    /// Runs `git <args>` on `store` as `run` says.
    pub(crate) async fn run<S: AsRef<OsStr>>(
        &self,
        store: &Store,
        args: &[S],
        run: Run<'_>,
    ) -> Result<Output, SnapshotError> {
        let cwd = run.work_tree.unwrap_or(store.dir());
        let mut all: Vec<OsString> = Vec::new();
        for setting in HARDENING {
            all.push("-c".into());
            all.push((*setting).into());
        }
        if let Some(file) = &self.excludes_file {
            let mut setting = OsString::from("core.excludesFile=");
            setting.push(file);
            all.push("-c".into());
            all.push(setting);
        }
        all.extend(args.iter().map(|arg| arg.as_ref().to_owned()));
        let mut command = self.bare_command(cwd, &all);
        let index = run.index.map_or_else(|| store.index(), Path::to_path_buf);
        command
            .env("GIT_DIR", store.git_dir())
            .env("GIT_INDEX_FILE", index)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("LC_ALL", "C");
        match run.work_tree {
            Some(root) => command.env("GIT_WORK_TREE", root),
            None => command.env_remove("GIT_WORK_TREE"),
        };
        if run.literal {
            command.env("GIT_LITERAL_PATHSPECS", "1");
        } else {
            command.env_remove("GIT_LITERAL_PATHSPECS");
        }
        if let Some(time) = &run.commit_time {
            command
                .env("GIT_AUTHOR_NAME", "efr")
                .env("GIT_AUTHOR_EMAIL", "efr@localhost")
                .env("GIT_AUTHOR_DATE", time)
                .env("GIT_COMMITTER_NAME", "efr")
                .env("GIT_COMMITTER_EMAIL", "efr@localhost")
                .env("GIT_COMMITTER_DATE", time);
        }
        if run.stderr {
            command.stderr(Stdio::piped());
        }
        self.execute_fed(command, run.stdin, run.feed).await
    }

    /// Runs `command` off the async workers under the timeout, with `stdin` as its
    /// standard input.
    pub(crate) async fn execute(
        &self,
        command: tokio::process::Command,
        stdin: Option<Vec<u8>>,
    ) -> Result<Output, SnapshotError> {
        self.execute_fed(command, stdin, None).await
    }

    /// Runs `command` as [`Runner::execute`] does, with the parts of `feed` written to
    /// its standard input after `stdin`, while its output is read.
    async fn execute_fed(
        &self,
        mut command: tokio::process::Command,
        stdin: Option<Vec<u8>>,
        feed: Option<tokio::sync::mpsc::Receiver<Vec<u8>>>,
    ) -> Result<Output, SnapshotError> {
        if stdin.is_some() || feed.is_some() {
            command.stdin(Stdio::piped());
        }
        let work = async move {
            // NOTE: spawning returns only once the child has changed into its working
            // directory, and on a hung mount that never ends; the blocking pool holds
            // it instead of an async worker.
            let mut child = tokio::task::spawn_blocking(move || command.spawn())
                .await
                .map_err(io::Error::other)??;
            let pipe = child.stdin.take();
            let stderr = child.stderr.take();
            let (written, output, stderr) = tokio::join!(
                write_input(pipe, stdin, feed),
                child.wait_with_output(),
                first_bytes(stderr, MAX_STDERR_BYTES)
            );
            written?;
            let mut output = output?;
            output.stderr = stderr?;
            Ok::<_, io::Error>(output)
        };
        match self.clock.timeout(self.timeout, work).await {
            Ok(Ok(output)) => Ok(Output {
                success: output.status.success(),
                code: output.status.code(),
                stdout: output.stdout,
                stderr: output.stderr,
            }),
            Ok(Err(source)) => Err(SnapshotError::RunGit { program: "git".into(), source }),
            Err(_) => Err(SnapshotError::GitTimedOut { after: self.timeout }),
        }
    }

    /// Runs `git <args>` and fails when git fails; `command` names it in the error.
    pub(crate) async fn checked<S: AsRef<OsStr>>(
        &self,
        store: &Store,
        command: &'static str,
        args: &[S],
        run: Run<'_>,
    ) -> Result<Vec<u8>, SnapshotError> {
        let output = self.run(store, args, run).await?;
        if output.success {
            Ok(output.stdout)
        } else {
            Err(SnapshotError::GitFailed { command, store: store.git_dir().to_path_buf() })
        }
    }

    /// `update-ref --stdin` with `commands` in `store`, whose gate the caller holds.
    pub(crate) async fn update_refs(
        &self,
        store: &Store,
        commands: String,
    ) -> Result<(), SnapshotError> {
        self.checked(
            store,
            "update-ref",
            &["update-ref", "--stdin"],
            Run { stdin: Some(commands.into_bytes()), ..Run::default() },
        )
        .await?;
        Ok(())
    }

    /// Creates the bare repository of `store`: `git init --bare` with no template, so
    /// it holds no sample hooks, outside any root.
    pub(crate) async fn init(&self, store: &Store) -> Result<(), SnapshotError> {
        let mut args: Vec<OsString> = vec![
            "-c".into(),
            "init.defaultBranch=efr".into(),
            "init".into(),
            "--bare".into(),
            "--quiet".into(),
            "--template=".into(),
        ];
        args.push(store.git_dir().as_os_str().to_owned());
        let mut command = self.git.command(store.dir(), &self.home, &args);
        command
            .env_remove("GIT_DIR")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", "/dev/null");
        let work = async move {
            let child = tokio::task::spawn_blocking(move || command.spawn())
                .await
                .map_err(io::Error::other)??;
            child.wait_with_output().await
        };
        match self.clock.timeout(self.timeout, work).await {
            Ok(Ok(output)) if output.status.success() => Ok(()),
            Ok(Ok(_)) => Err(SnapshotError::GitFailed {
                command: "init",
                store: store.git_dir().to_path_buf(),
            }),
            Ok(Err(source)) => Err(SnapshotError::RunGit { program: "git".into(), source }),
            Err(_) => Err(SnapshotError::GitTimedOut { after: self.timeout }),
        }
    }

    /// Runs `job`, a look at the file system, on the blocking pool under the timeout.
    pub(crate) async fn blocking<T, F>(&self, path: &Path, job: F) -> Result<T, SnapshotError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        match self.clock.timeout(self.timeout, tokio::task::spawn_blocking(job)).await {
            Ok(Ok(value)) => Ok(value),
            Ok(Err(_)) => Err(SnapshotError::TaskFailed),
            Err(_) => Err(SnapshotError::InspectTimedOut {
                path: path.to_path_buf(),
                after: self.timeout,
            }),
        }
    }
}

/// Writes `stdin`, then each part of `feed`, to `pipe`, and closes it. git can stop
/// before it reads its input (a fatal error, such as a held index lock); its exit code
/// and stderr say why, so a broken pipe is no error of its own.
async fn write_input(
    pipe: Option<tokio::process::ChildStdin>,
    stdin: Option<Vec<u8>>,
    feed: Option<tokio::sync::mpsc::Receiver<Vec<u8>>>,
) -> io::Result<()> {
    let Some(mut pipe) = pipe else { return Ok(()) };
    let broken = |result: io::Result<()>| match result {
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(true),
        Err(error) => Err(error),
        Ok(()) => Ok(false),
    };
    if let Some(bytes) = stdin
        && broken(pipe.write_all(&bytes).await)?
    {
        return Ok(());
    }
    if let Some(mut feed) = feed {
        while let Some(part) = feed.recv().await {
            if broken(pipe.write_all(&part).await)? {
                return Ok(());
            }
        }
    }
    Ok(())
}

/// The first `most` bytes of `pipe`. The rest is read and dropped, so the command never
/// waits on a full pipe.
async fn first_bytes(pipe: Option<ChildStderr>, most: usize) -> io::Result<Vec<u8>> {
    let Some(mut pipe) = pipe else {
        return Ok(Vec::new());
    };
    let mut kept = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = pipe.read(&mut chunk).await?;
        if read == 0 {
            return Ok(kept);
        }
        let room = most.saturating_sub(kept.len());
        kept.extend_from_slice(&chunk[..read.min(room)]);
    }
}
