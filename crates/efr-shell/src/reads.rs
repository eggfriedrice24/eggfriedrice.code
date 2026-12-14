//! Whether a process of the job in a terminal's foreground waits in a read of that
//! terminal: the fact that tells a prompt from a command that printed part of a line
//! and then works or sleeps (D18).
//!
//! A look reads the fact only for a terminal in line mode with echo on, when the output
//! was quiet for `visible_input_quiet` and the cursor's row reads like no question
//! (`input.rs`). It reads it once for each quiet row, never on a tick: the caller keeps
//! the answer until the shell prints again or another job holds the terminal.
//!
//! [`ProcReads`] reads `/proc`: the `stat` of each process, to find the members of the
//! process group and their controlling terminal, then the `syscall` file of each of
//! their threads. A thread that waits in `read`, `readv` or `pread` on a descriptor of
//! its controlling terminal reads the terminal. A thread that waits in `poll`, `select`
//! or `epoll_wait` may wait for the terminal or for something else; that is not known.
//! Each other thread, also one that runs or sleeps, does not read it.
//!
//! The kernel gives `/proc/<pid>/syscall` only to a reader with ptrace access to the
//! process (`PTRACE_MODE_ATTACH`), which the Yama setting `ptrace_scope` of the user's
//! machine can refuse. efrd starts the hidden shells, so it is their ancestor, which
//! `ptrace_scope = 1` allows; a value of 2 or 3 refuses. A refusal is an error of
//! [`ForegroundReads::reads_terminal`], and the shell then keeps "not known" with no
//! further read ([`ShellReads`]), so a machine that refuses the read pays for one
//! failed read for each shell. The kernel also refuses the read for a process of another
//! user, such as a command that runs as root through `sudo`: that is "not known" for
//! that read only, and the next quiet row reads again.

use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use efr_protocol::ConversationId;

/// Whether a process of a terminal's foreground group reads the terminal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum ReadsTerminal {
    /// A thread of the group waits in a read of the terminal.
    Yes,
    /// No thread of the group waits for the terminal: they run, sleep or wait for
    /// something else.
    No,
    /// efr cannot tell: the kernel refused the read, or a thread waits in a call that
    /// can wait for the terminal among other things.
    NotKnown,
}

/// Reads whether a process of a process group reads its controlling terminal.
///
/// [`ProcReads`] is the real one. A call reads files of `/proc`, so the shell manager
/// runs it on the blocking pool.
pub trait ForegroundReads: Send + Sync + fmt::Debug {
    /// Whether a process of process group `group` waits in a read of its controlling
    /// terminal. An error means that `/proc` refused to tell, such as when the kernel
    /// refuses the ptrace access that `/proc/<pid>/syscall` needs. A process that ends
    /// during the read is no error: it reads nothing.
    fn reads_terminal(&self, group: u32) -> io::Result<ReadsTerminal>;
}

/// [`ForegroundReads`] through `/proc`.
#[derive(Debug, Clone)]
pub struct ProcReads {
    root: PathBuf,
    /// The user of efrd: a refusal for a process of this user says that the kernel
    /// refuses the read; one for a process of another user does not.
    uid: u32,
}

impl Default for ProcReads {
    fn default() -> Self {
        ProcReads { root: PathBuf::from("/proc"), uid: rustix::process::getuid().as_raw() }
    }
}

impl ProcReads {
    /// Reads a tree laid out as `/proc` at `root`, for a test.
    #[cfg(test)]
    pub(crate) fn at(root: &Path) -> Self {
        ProcReads { root: root.to_path_buf(), ..ProcReads::default() }
    }

    /// The same reader as efrd of the user `uid`, for a test.
    #[cfg(test)]
    pub(crate) fn for_user(self, uid: u32) -> Self {
        ProcReads { uid, ..self }
    }
}

impl ForegroundReads for ProcReads {
    fn reads_terminal(&self, group: u32) -> io::Result<ReadsTerminal> {
        if READS.is_empty() {
            // NOTE: the numbers of the system calls are known for x86_64 and aarch64
            // only; elsewhere a look waits as when the kernel refuses the read.
            return Err(io::ErrorKind::Unsupported.into());
        }
        let mut found = ReadsTerminal::No;
        for entry in fs::read_dir(&self.root)? {
            let Ok(entry) = entry else { continue };
            let is_pid = entry.file_name().to_str().is_some_and(|name| name.parse::<u32>().is_ok());
            if !is_pid {
                continue;
            }
            let dir = entry.path();
            let Some(stat) = read_proc(&dir.join("stat"))? else { continue };
            let Some((pgrp, tty)) = group_and_terminal(&stat) else { continue };
            if pgrp != group || tty == 0 {
                continue;
            }
            match process_reads(&dir, tty, self.uid)? {
                ReadsTerminal::Yes => return Ok(ReadsTerminal::Yes),
                ReadsTerminal::NotKnown => found = ReadsTerminal::NotKnown,
                ReadsTerminal::No => {}
            }
        }
        Ok(found)
    }
}

/// What the threads of the process in `dir`, whose controlling terminal is `tty`
/// (field 7 of its `stat`), wait for. The kernel refuses the read also for a process of
/// another user than `uid`, such as a command that runs as root through `sudo`, `su`
/// or `doas`: that refusal says nothing of the machine, so it is not known for this read
/// only, with no error.
fn process_reads(dir: &Path, tty: u32, uid: u32) -> io::Result<ReadsTerminal> {
    match thread_reads(dir, tty) {
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => {
            let other = fs::metadata(dir).is_ok_and(|meta| meta.uid() != uid);
            if other { Ok(ReadsTerminal::NotKnown) } else { Err(error) }
        }
        reads => reads,
    }
}

/// What the threads of the process in `dir`, whose controlling terminal is `tty`, wait
/// for; an error when the kernel refuses the read.
fn thread_reads(dir: &Path, tty: u32) -> io::Result<ReadsTerminal> {
    let tasks = match fs::read_dir(dir.join("task")) {
        Ok(tasks) => tasks,
        // The process ended.
        Err(error) if error.kind() != io::ErrorKind::PermissionDenied => {
            return Ok(ReadsTerminal::No);
        }
        Err(error) => return Err(error),
    };
    let mut found = ReadsTerminal::No;
    for task in tasks {
        let Ok(task) = task else { continue };
        let Some(text) = read_proc(&task.path().join("syscall"))? else { continue };
        match call_of(&text) {
            Some(Call::Read(fd)) => match is_terminal(dir, fd, tty) {
                Some(true) => return Ok(ReadsTerminal::Yes),
                Some(false) => {}
                None => found = ReadsTerminal::NotKnown,
            },
            Some(Call::Wait) => found = ReadsTerminal::NotKnown,
            None => {}
        }
    }
    Ok(found)
}

/// True when descriptor `fd` of the process in `dir` is the terminal `tty`; `None`
/// when it cannot be read.
fn is_terminal(dir: &Path, fd: u32, tty: u32) -> Option<bool> {
    match fs::metadata(dir.join("fd").join(fd.to_string())) {
        Ok(meta) => {
            let device = meta.rdev();
            Some((rustix::fs::major(device), rustix::fs::minor(device)) == tty_device(tty))
        }
        // The descriptor was closed meanwhile.
        Err(error) if error.kind() == io::ErrorKind::NotFound => Some(false),
        Err(_) => None,
    }
}

/// The major and minor number of a `tty_nr` of `/proc/<pid>/stat`: the minor in bits
/// 31 to 20 and 7 to 0, the major in bits 15 to 8.
fn tty_device(tty: u32) -> (u32, u32) {
    ((tty >> 8) & 0xfff, (tty & 0xff) | ((tty >> 12) & 0xf_ff00))
}

/// Reads a file of `/proc`: `None` when the process ended (any error but a refusal),
/// an error when the kernel refused the read.
fn read_proc(path: &Path) -> io::Result<Option<String>> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Err(error),
        Err(_) => Ok(None),
    }
}

/// The process group and the controlling terminal (`tty_nr`) of a `stat` line: fields
/// 5 and 7. The name in field 2 can hold spaces and `)`, so the fields are counted
/// after the last `)`.
fn group_and_terminal(stat: &str) -> Option<(u32, u32)> {
    let mut fields = stat.get(stat.rfind(')')? + 1..)?.split_ascii_whitespace();
    let group = fields.nth(2)?.parse().ok()?;
    let tty = fields.nth(1)?.parse::<i32>().ok()?;
    Some((group, u32::from_ne_bytes(tty.to_ne_bytes())))
}

/// What a thread waits in, from its `syscall` file.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    /// A read of descriptor `fd`.
    Read(u32),
    /// A wait for one of several descriptors.
    Wait,
}

/// The call of a `syscall` line: its number in decimal, then its arguments in hex. A
/// thread that runs says `running`, and one that waits outside a call `-1`; neither
/// waits for input.
fn call_of(text: &str) -> Option<Call> {
    let mut fields = text.split_ascii_whitespace();
    let number = fields.next()?.parse::<i64>().ok()?;
    let number = u64::try_from(number).ok()?;
    if WAITS.contains(&number) {
        return Some(Call::Wait);
    }
    if !READS.contains(&number) {
        return None;
    }
    let fd = fields.next()?.strip_prefix("0x")?;
    let fd = u64::from_str_radix(fd, 16).ok()?;
    Some(Call::Read(u32::try_from(fd).ok()?))
}

/// `read`, `pread64`, `readv`, `preadv` and `preadv2`.
#[cfg(target_arch = "x86_64")]
const READS: &[u64] = &[0, 17, 19, 295, 327];
/// `poll`, `select`, `epoll_wait`, `pselect6`, `ppoll`, `epoll_pwait` and
/// `epoll_pwait2`.
#[cfg(target_arch = "x86_64")]
const WAITS: &[u64] = &[7, 23, 232, 270, 271, 281, 441];

/// `read`, `readv`, `pread64`, `preadv` and `preadv2`.
#[cfg(target_arch = "aarch64")]
const READS: &[u64] = &[63, 65, 67, 69, 286];
/// `epoll_pwait`, `pselect6`, `ppoll` and `epoll_pwait2`.
#[cfg(target_arch = "aarch64")]
const WAITS: &[u64] = &[22, 72, 73, 441];

#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const READS: &[u64] = &[];
#[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
const WAITS: &[u64] = &[];

/// The reader of the fact for one hidden shell. After the first refusal it answers
/// [`ReadsTerminal::NotKnown`] with no read, so a machine whose kernel refuses the read
/// pays for one failed read only.
#[derive(Debug, Clone)]
pub(crate) struct ShellReads {
    reads: Arc<dyn ForegroundReads>,
    refused: Arc<AtomicBool>,
}

impl ShellReads {
    pub(crate) fn new(reads: Arc<dyn ForegroundReads>) -> Self {
        ShellReads { reads, refused: Arc::new(AtomicBool::new(false)) }
    }

    /// Whether a process of `group`, the job in the foreground of the shell of
    /// `conversation`, reads the terminal. The read runs on the blocking pool.
    pub(crate) async fn of(&self, conversation: ConversationId, group: u32) -> ReadsTerminal {
        if self.refused.load(Ordering::Relaxed) {
            return ReadsTerminal::NotKnown;
        }
        let reads = Arc::clone(&self.reads);
        let read = tokio::task::spawn_blocking(move || reads.reads_terminal(group)).await;
        match read {
            Ok(Ok(reads)) => {
                tracing::debug!(%conversation, group, ?reads, "whether the job reads the terminal");
                reads
            }
            Ok(Err(error)) => {
                self.refused.store(true, Ordering::Relaxed);
                tracing::info!(%conversation, %error, "efr cannot read whether a command reads the terminal; a prompt that reads like no question counts as a wait after the longer quiet");
                ReadsTerminal::NotKnown
            }
            // NOTE: the blocking pool runs no task while the runtime shuts down.
            Err(_) => ReadsTerminal::NotKnown,
        }
    }
}

#[cfg(test)]
mod tests;
