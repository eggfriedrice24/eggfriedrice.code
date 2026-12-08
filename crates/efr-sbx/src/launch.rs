//! One contained launch: bwrap with the plan's arguments on an fd, the inner policy on
//! another, and the pipes back (the spec's sections 3.2 and 3.10).
//!
//! The launch opens every bind source (`FdTable`: one descriptor per bind), writes the
//! argument list and the policy to memfds, clears `FD_CLOEXEC` on exactly the
//! descriptors bwrap and the inner stage take by number, and starts bwrap with the
//! filtered environment. bwrap's stderr is a pipe to the launcher, never the terminal,
//! so its setup messages land in `setup_error` and never in the tool output. Three
//! threads drain the records, bwrap's stderr and the status stream while bwrap runs, so
//! a child that writes its records late never blocks on a full pipe.
//!
//! A call whose spec asks for the count of its stderr (`count_stderr`, for a line that
//! ends in a probe) gets the write end of a pipe as the terminal of the inner stage, in
//! place of a copy of the launcher's stderr. A fourth thread copies each chunk to the
//! launcher's stderr and counts the bytes, also a line that the child shell writes at
//! its start. So the call's stderr is no terminal (`isatty(2)` is false), and its lines
//! can reach the screen a little later than the lines of its stdout. The inner stage
//! does not change. Every other call keeps the terminal as it was.
//!
//! When the plan has cache overlays, or the call has a network namespace of its own,
//! the inner stage sends its process id once bwrap's setup is done and waits. The
//! launcher opens the counters of the call's network namespace through that process
//! (`no_route.rs`), and runs `efr-sbx layers` on it, which lets the call's own group
//! open ICMP sockets (`net.ipv4.ping_group_range`, so `ping` fails at the route and
//! counts), mounts the overlays with `index=off` and `xino=off` (bwrap cannot), sends
//! the descriptors of the upper dirs back over a socket pair, and exits; then the
//! launcher sends `g`. A failed helper fails the launch as a setup failure when the plan
//! has overlays, and the call does not run; with no overlay, the call runs all the same.

mod status;

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{IoSliceMut, Read, Seek, Write};
use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd};
use std::os::unix::process::ExitStatusExt;
use std::path::Path;
use std::process::Stdio;
use std::thread::JoinHandle;

use efr_sandbox::{
    CacheLayers, FdTable, InnerPolicy, LaunchFds, LaunchTiming, LayersSync, MountPlan, SandboxSpec,
    encode_args,
};
use rustix::event::{PollFd, PollFlags};
use rustix::fs::{MemfdFlags, Mode, OFlags};
use rustix::io::FdFlags;
use rustix::net::{
    AddressFamily, RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, SocketFlags, SocketType,
};
use rustix::pipe::PipeFlags;
use rustix::process::{Pid, PidfdFlags};

pub(crate) use self::status::{BwrapExit, Ending, ending, parse_status};
use crate::error::SbxError;
use crate::real_fs::RealFs;
use crate::timings::Timings;
use crate::{exit_child, fds, no_route, os, signals};

/// The most bytes of bwrap's stderr and of its status stream that the launcher keeps.
const MAX_SIDE_BYTES: usize = 64 * 1024;

/// What one launch needs besides the plan.
pub(crate) struct Launch<'a> {
    /// The call's spec.
    pub(crate) spec: &'a SandboxSpec,
    /// Its checked plan.
    pub(crate) plan: &'a MountPlan,
    /// Where the call starts inside.
    pub(crate) cwd: &'a Path,
    /// What the inner stage runs once the sandbox is in place.
    pub(crate) argv: Vec<OsString>,
    /// The environment of bwrap and everything inside.
    pub(crate) env: BTreeMap<OsString, OsString>,
    /// Where the child's stdout goes; `None` keeps the launcher's.
    pub(crate) stdout: Option<OwnedFd>,
    /// A job: bwrap gets `/dev/null` as stdin, never the lifeline, and the child's
    /// stderr is the launcher's stdout, the output pipe.
    pub(crate) job: bool,
    /// Count the child's stderr (`SandboxSpec::count_stderr`; never for a job): its
    /// stderr is a pipe, which a thread copies to the launcher's stderr and counts.
    pub(crate) count_stderr: bool,
}

impl std::fmt::Debug for Launch<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // NOTE: the environment's values never reach a log.
        f.debug_struct("Launch").field("cwd", &self.cwd).field("argv", &self.argv).finish()
    }
}

/// How a launch went.
#[derive(Debug)]
pub(crate) struct Outcome {
    /// How the launch ended.
    pub(crate) ending: Ending,
    /// The records stream, or `None` when it passed the size limit.
    pub(crate) records: Option<Vec<u8>>,
    /// How long each step of the launch took.
    pub(crate) timings: Vec<LaunchTiming>,
    /// The upper dirs of the cache overlays, in the order of the plan, as the layer
    /// helper sent them; empty without overlays or when they did not come.
    pub(crate) uppers: Vec<OwnedFd>,
    /// How often the kernel found no route for a send of the call, read after the call
    /// ended; `None` for a call in the host's network namespace, or when the counters
    /// did not open.
    pub(crate) no_route: Option<u32>,
    /// How many bytes the child wrote to its stderr; `None` without
    /// [`Launch::count_stderr`], when the copy thread failed, or when a read of the
    /// pipe failed.
    pub(crate) stderr_bytes: Option<u64>,
}

/// Runs the launch. `opened` runs once every bind source is open and before bwrap
/// starts: the launcher writes `started` there.
pub(crate) fn run(
    launch: &Launch<'_>,
    opened: &mut dyn FnMut() -> Result<(), SbxError>,
) -> Result<Outcome, SbxError> {
    let mut timings = Timings::start();
    let fs = RealFs;
    let mut table = FdTable::new(&fs);
    let (status_read, status_write) = pipe("make the status pipe")?;
    let (records_read, records_write) = pipe("make the records pipe")?;
    // NOTE: a job has no terminal: its stderr joins its stdout on the output pipe, and
    // the launcher's own stderr is efrd's log file. A counted call gets a pipe, whose
    // bytes the launcher copies to its own stderr.
    let (terminal, counted) = if launch.job {
        let copy = rustix::io::fcntl_dupfd_cloexec(std::io::stdout().as_fd(), 3);
        (copy.map_err(|error| SbxError::os("copy the terminal", error.into()))?, None)
    } else if launch.count_stderr {
        let (read, write) = pipe("make the stderr pipe")?;
        (write, Some(read))
    } else {
        let copy = rustix::io::fcntl_dupfd_cloexec(std::io::stderr().as_fd(), 3);
        (copy.map_err(|error| SbxError::os("copy the terminal", error.into()))?, None)
    };
    let mut policy =
        InnerPolicy::new(launch.plan, records_write.as_raw_fd(), Some(terminal.as_raw_fd()));
    policy.argv.clone_from(&launch.argv);
    // The handshake with the layer helper: the inner stage writes on `ready` and reads
    // `go`; the launcher holds the other two ends.
    let layers = launch.plan.cache_layers();
    let own_network = launch.plan.unshares_network();
    let handshake = if layers.is_some() || own_network {
        let (ready, ready_inside) = pipe("make the layer pipes")?;
        let (go_inside, go) = pipe("make the layer pipes")?;
        policy.layers_sync =
            Some(LayersSync { ready_fd: ready_inside.as_raw_fd(), go_fd: go_inside.as_raw_fd() });
        if layers.is_some() {
            policy.cwd = Some(launch.cwd.to_path_buf());
        }
        Some(Handshake { layers, own_network, ready, go, inside: [ready_inside, go_inside] })
    } else {
        None
    };
    let policy = memfd("efr-sbx-policy", &policy.to_json()?)?;
    let fds = LaunchFds { status: status_write.as_raw_fd(), policy: policy.as_raw_fd() };
    let all = launch.plan.bwrap_args(&mut table, &fds, launch.cwd)?;
    // bwrap reads options from --args but drops a command that comes there, so the
    // command after `--` stays on the command line; it holds no path of the plan.
    let split = all.iter().position(|arg| arg == "--").unwrap_or(all.len());
    let (options, command_line) = all.split_at(split);
    let args = memfd("efr-sbx-args", &encode_args(options))?;
    opened()?;
    let mut passed: Vec<BorrowedFd<'_>> =
        [&status_write, &records_write, &terminal, &policy, &args].map(AsFd::as_fd).to_vec();
    if let Some(handshake) = &handshake {
        passed.extend(handshake.inside.iter().map(AsFd::as_fd));
    }
    for fd in &passed {
        inherit(*fd)?;
    }
    for number in table.numbers() {
        // FdTable owns these descriptors until it drops below, after bwrap started.
        fds::inherit_number(number)
            .map_err(|error| SbxError::os("pass a bind source to bwrap", error))?;
    }
    drop(passed);
    timings.lap("launch_open");
    let mut command = os::command(&launch.spec.runtime.bwrap);
    command
        .arg("--args")
        .arg(args.as_raw_fd().to_string())
        .args(command_line)
        .env_clear()
        .envs(&launch.env)
        .stdin(if launch.job { Stdio::null() } else { Stdio::inherit() })
        .stderr(Stdio::piped());
    if let Some(stdout) = &launch.stdout {
        let copy = stdout.try_clone().map_err(|error| SbxError::os("copy stdout", error))?;
        command.stdout(Stdio::from(copy));
    }
    // NOTE: an init that bwrap leaves behind must become the launcher's child, so that
    // end_orphans can end it (see there).
    rustix::process::set_child_subreaper(Some(rustix::process::getpid()))
        .map_err(|error| SbxError::os("become a child subreaper", error.into()))?;
    let spawned = command.spawn();
    // The launcher's copies of what bwrap took close now, so the readers see the end
    // of each pipe when the last process inside is gone.
    drop((status_write, records_write, terminal, policy, args, table));
    let helper = handshake.map(|Handshake { layers, own_network, ready, go, inside }| {
        drop(inside);
        (layers, own_network, ready, go)
    });
    let mut child = spawned
        .map_err(|source| SbxError::Spawn { program: launch.spec.runtime.bwrap.clone(), source })?;
    // NOTE: a SIGINT between the last check and the fork reached only the launcher.
    signals::forward_interrupt();
    let stderr = child.stderr.take().map(OwnedFd::from);
    let records = reader("efr-sbx-records", records_read, launch.spec.limits.max_bytes)?;
    let errors = match stderr {
        Some(fd) => Some(reader("efr-sbx-stderr", fd, MAX_SIDE_BYTES)?),
        None => None,
    };
    let statuses = reader("efr-sbx-status", status_read, MAX_SIDE_BYTES)?;
    let copier = match counted {
        Some(fd) => Some(copy_stderr(fd)?),
        None => None,
    };
    let mut mounts = None;
    let mut uppers = Vec::new();
    let mut counter = None;
    // NOTE: bwrap's end, beside the ready line: when Ctrl+C ends bwrap before it set
    // the init's parent-death signal, the init lives on with the write end of `ready`,
    // and a plain read would wait for it forever (see `end_orphans`).
    let bwrap = Pid::from_raw(i32::try_from(child.id()).unwrap_or(0))
        .and_then(|pid| rustix::process::pidfd_open(pid, PidfdFlags::empty()).ok());
    let layers_failed = helper.and_then(|(layers, own_network, ready, go)| {
        let pid = ready_line(ready, bwrap.as_ref());
        timings.lap("bwrap_setup");
        let pid = pid?;
        if own_network {
            counter = pid.trim().parse().ok().and_then(no_route::Counter::open);
        }
        if layers.is_some() {
            mounts = mount_namespace(&pid);
        }
        let mounted = mount_layers(launch, layers, own_network, &pid, go);
        timings.lap("layers");
        match mounted {
            Ok(sent) => {
                uppers = sent;
                None
            }
            Err(reason) => Some(reason),
        }
    });
    let exit = child.wait().map_err(|error| SbxError::os("wait for bwrap", error))?;
    end_orphans();
    timings.lap("child");
    // NOTE: the last reference to the call's mount namespace goes here, in a process
    // that is not exiting, so the kernel tears the overlays down before this returns.
    // When the last process inside drops it, the kernel does so a few milliseconds
    // later, and the next call of the conversation would find its upper dir in use.
    drop(mounts);
    // NOTE: after every process of the call is gone: the open files still read the
    // namespace's final counters.
    let no_route = counter.as_mut().and_then(no_route::Counter::read);
    drop(counter);
    let records = join(records)?;
    let errors = match errors {
        Some(errors) => join(errors)?.unwrap_or_default(),
        None => Vec::new(),
    };
    let statuses = join(statuses)?.unwrap_or_default();
    // NOTE: like the records, the pipe ends when the last process of the call is gone:
    // the namespace's init took every process along, so a background process that kept
    // its stderr cannot hold the launcher here.
    let stderr_bytes = copier.and_then(|copier| copier.join().ok().flatten());
    timings.lap("teardown");
    let bwrap = match (exit.code(), exit.signal()) {
        (Some(code), _) => BwrapExit::Code(code),
        (None, signal) => BwrapExit::Signal(signal.unwrap_or_default()),
    };
    let ending = match layers_failed {
        Some(reason) => Ending::SetupFailed {
            reason: format!("the cache overlays did not mount: {reason}"),
            inner: false,
        },
        None => ending(parse_status(&statuses), &String::from_utf8_lossy(&errors), bwrap),
    };
    Ok(Outcome { ending, records, timings: timings.into_steps(), uppers, no_route, stderr_bytes })
}

/// Copies the call's stderr from `fd` to the launcher's own stderr on a thread of its
/// own, and counts the bytes, until the pipe ends ([`copy_counted`]).
fn copy_stderr(fd: OwnedFd) -> Result<JoinHandle<Option<u64>>, SbxError> {
    let task = move || copy_counted(File::from(fd), std::io::stderr());
    std::thread::Builder::new()
        .name("efr-sbx-stderr-copy".to_owned())
        .spawn(task)
        .map_err(|error| SbxError::os("start the stderr copy thread", error))
}

/// Copies `from` to `out` until it ends, and counts the bytes read. A write that
/// fails, such as on a terminal that closed, drops the rest of the copy but not the
/// count, so the child never blocks on a full pipe. `None` after a read that failed:
/// the count then misses bytes, and a count that is too low must not say that a
/// command wrote nothing to its stderr.
fn copy_counted(mut from: impl Read, mut out: impl Write) -> Option<u64> {
    let mut chunk = [0_u8; 16 * 1024];
    let mut copying = true;
    let mut count = 0_u64;
    loop {
        let read = match from.read(&mut chunk) {
            Ok(0) => return Some(count),
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => return None,
        };
        count = count.saturating_add(u64::try_from(read).unwrap_or(u64::MAX));
        if copying {
            copying = out.write_all(chunk.get(..read).unwrap_or_default()).is_ok();
        }
    }
}

/// Ends what bwrap left behind once it exited. bwrap clones the namespace's init and
/// only then sets the init's parent-death signal. When Ctrl+C ends bwrap in between,
/// the init waits for bwrap forever: it is the init of its namespace, so it ignores
/// every signal from outside but SIGKILL, and it holds the pipes of the launch open,
/// so the launcher would never see their end. The launcher is a child subreaper, so
/// such an init is its child now; SIGKILL ends it and every process in its namespace.
/// After a normal end, bwrap leaves nothing, and this finds nothing.
fn end_orphans() {
    for (pid, _) in exit_child::descendants() {
        let _ = rustix::process::kill_process(pid, rustix::process::Signal::KILL);
    }
    // Waits for each child until none is left (ECHILD).
    while let Ok(Some(_)) = rustix::process::wait(rustix::process::WaitOptions::empty()) {}
}

/// The layer helper's handshake of one launch.
struct Handshake<'a> {
    /// The cache overlays, when the plan has any.
    layers: Option<&'a CacheLayers>,
    /// True when the call has a network namespace of its own: the launcher opens its
    /// counters, and the helper sets its ping range.
    own_network: bool,
    /// The launcher's read end: the inner stage's process id comes here.
    ready: OwnedFd,
    /// The launcher's write end: one `g` lets the inner stage go on.
    go: OwnedFd,
    /// The ends that bwrap passes to the inner stage.
    inside: [OwnedFd; 2],
}

/// The mount namespace of the process that the inner stage named in `line`.
fn mount_namespace(line: &str) -> Option<OwnedFd> {
    let pid = line.trim().parse::<u32>().ok()?;
    let path = format!("/proc/{pid}/ns/mnt");
    rustix::fs::open(path.as_str(), OFlags::RDONLY | OFlags::CLOEXEC, Mode::empty()).ok()
}

/// Runs the layer helper on the inner stage, which sent `line` (its process id) when
/// bwrap's setup was done, and lets the inner stage go on when the helper succeeded.
/// `ping` asks the helper to set the ping range of the call's network namespace.
/// Returns the upper dirs that the helper sent back, or the reason when the helper
/// failed on a plan with overlays: then `go` closes unanswered, and the inner stage
/// stops before the call runs. With no overlay, a failed helper only leaves the ping
/// range as it was, and the call runs. When bwrap fails first, `ready` ends without a
/// line, the helper never runs, and bwrap's own message tells why.
fn mount_layers(
    launch: &Launch<'_>,
    layers: Option<&CacheLayers>,
    ping: bool,
    line: &str,
    go: OwnedFd,
) -> Result<Vec<OwnedFd>, String> {
    let Ok(pid) = line.trim().parse::<u32>() else {
        return Err(format!("the inner stage sent {line:?}, not a process id"));
    };
    let uppers = match (run_helper(launch, layers, ping, pid), layers) {
        (Ok(uppers), _) => uppers,
        (Err(reason), Some(_)) => return Err(reason),
        (Err(_), None) => Vec::new(),
    };
    File::from(go).write_all(b"g").map_err(|error| format!("the inner stage left: {error}"))?;
    Ok(uppers)
}

/// Runs `efr-sbx layers` on the inner stage `pid`, with the overlays of `layers` on its
/// stdin (none when `None`) and `--ping` when `ping`, and returns the upper dirs that
/// it sent back, or the reason why it failed.
fn run_helper(
    launch: &Launch<'_>,
    layers: Option<&CacheLayers>,
    ping: bool,
    pid: u32,
) -> Result<Vec<OwnedFd>, String> {
    let plan = match layers {
        Some(layers) => layers.to_json().map_err(|error| error.to_string())?,
        None => Vec::new(),
    };
    // NOTE: the helper's stdout carries the descriptors of the upper dirs back; a
    // failed socket pair only loses the list of cache deletes.
    let (uppers, helper_end) = match upper_socket() {
        Ok((ours, theirs)) => (Some(ours), Stdio::from(theirs)),
        Err(_) => (None, Stdio::null()),
    };
    let mut command = os::command(&launch.spec.runtime.launcher);
    command.arg("layers").arg("--pid").arg(pid.to_string());
    if ping {
        command.arg("--ping");
    }
    let helper = command
        .env_clear()
        .current_dir("/")
        .stdin(Stdio::piped())
        .stdout(helper_end)
        .stderr(Stdio::piped())
        .spawn();
    let mut helper = helper.map_err(|error| format!("efr-sbx layers did not start: {error}"))?;
    let sent = match helper.stdin.take() {
        Some(mut stdin) => stdin.write_all(&plan),
        None => Err(std::io::ErrorKind::BrokenPipe.into()),
    };
    let output = helper
        .wait_with_output()
        .map_err(|error| format!("efr-sbx layers did not end: {error}"))?;
    if !output.status.success() {
        let text = String::from_utf8_lossy(&output.stderr).trim().to_owned();
        return Err(if text.is_empty() {
            format!("efr-sbx layers ended with {}", output.status)
        } else {
            text
        });
    }
    if let Err(error) = sent {
        return Err(format!("efr-sbx layers did not get the plan: {error}"));
    }
    Ok(uppers.map(|socket| receive_uppers(&socket)).unwrap_or_default())
}

/// The socket pair over which the layer helper sends the upper dirs: the launcher's end
/// and the helper's stdout.
fn upper_socket() -> rustix::io::Result<(OwnedFd, OwnedFd)> {
    rustix::net::socketpair(AddressFamily::UNIX, SocketType::SEQPACKET, SocketFlags::CLOEXEC, None)
}

/// The descriptors that the layer helper sent on `socket` before it exited, in order,
/// each close-on-exec. A message that carries something else ends the list.
fn receive_uppers(socket: &OwnedFd) -> Vec<OwnedFd> {
    let mut uppers = Vec::new();
    loop {
        let mut bytes = [0_u8; 64];
        let mut space = [std::mem::MaybeUninit::uninit(); rustix::cmsg_space!(ScmRights(64))];
        let mut control = RecvAncillaryBuffer::new(&mut space);
        let flags = RecvFlags::DONTWAIT | RecvFlags::CMSG_CLOEXEC;
        let received =
            rustix::net::recvmsg(socket, &mut [IoSliceMut::new(&mut bytes)], &mut control, flags);
        match received {
            Ok(message) if message.bytes > 0 => {
                for item in control.drain() {
                    if let RecvAncillaryMessage::ScmRights(fds) = item {
                        uppers.extend(fds);
                    }
                }
            }
            _ => return uppers,
        }
    }
}

/// The inner stage's ready line on `ready`, as [`read_line`] reads it; `None` when
/// bwrap, whose pidfd is `bwrap`, ended before the line came. Without a pidfd it is a
/// plain read.
fn ready_line(ready: OwnedFd, bwrap: Option<&OwnedFd>) -> Option<String> {
    if let Some(bwrap) = bwrap {
        loop {
            let mut fds = [PollFd::new(&ready, PollFlags::IN), PollFd::new(bwrap, PollFlags::IN)];
            match rustix::event::poll(&mut fds, None) {
                Ok(_) => {}
                Err(rustix::io::Errno::INTR) => continue,
                Err(_) => break,
            }
            // NOTE: the line wins when both came: bwrap ends only after the call.
            if !fds[0].revents().is_empty() {
                break;
            }
            if !fds[1].revents().is_empty() {
                return None;
            }
        }
    }
    read_line(ready)
}

/// The first line on `fd` without its newline, at most 64 bytes; `None` when the pipe
/// ends before a line.
fn read_line(fd: OwnedFd) -> Option<String> {
    let mut file = File::from(fd);
    let mut line = Vec::new();
    let mut byte = [0_u8; 1];
    while line.len() < 64 {
        match file.read(&mut byte) {
            Ok(1) if byte == *b"\n" => return Some(String::from_utf8_lossy(&line).into_owned()),
            Ok(1) => line.extend_from_slice(&byte),
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            _ => return None,
        }
    }
    Some(String::from_utf8_lossy(&line).into_owned())
}

fn pipe(what: &'static str) -> Result<(OwnedFd, OwnedFd), SbxError> {
    rustix::pipe::pipe_with(PipeFlags::CLOEXEC).map_err(|error| SbxError::os(what, error.into()))
}

/// A memfd holding `bytes`, read from its start.
fn memfd(name: &str, bytes: &[u8]) -> Result<OwnedFd, SbxError> {
    let fd = rustix::fs::memfd_create(name, MemfdFlags::CLOEXEC)
        .map_err(|error| SbxError::os("make a memfd", error.into()))?;
    let mut file = File::from(fd);
    file.write_all(bytes).map_err(|error| SbxError::os("fill a memfd", error))?;
    file.rewind().map_err(|error| SbxError::os("rewind a memfd", error))?;
    Ok(OwnedFd::from(file))
}

/// Clears `FD_CLOEXEC`, so bwrap inherits the descriptor.
fn inherit(fd: BorrowedFd<'_>) -> Result<(), SbxError> {
    rustix::io::fcntl_setfd(fd, FdFlags::empty())
        .map_err(|error| SbxError::os("pass a descriptor to bwrap", error.into()))
}

pub(crate) type ReadTask = JoinHandle<std::io::Result<Option<Vec<u8>>>>;

/// Reads `fd` to its end on a thread of its own: at most `limit` bytes are kept, and
/// `None` means there were more. The rest is read and dropped, so the writer never
/// blocks.
pub(crate) fn reader(name: &str, fd: OwnedFd, limit: usize) -> Result<ReadTask, SbxError> {
    let task = move || {
        let mut file = File::from(fd);
        let mut kept = Vec::new();
        let mut chunk = [0_u8; 16 * 1024];
        let mut over = false;
        loop {
            let read = match file.read(&mut chunk) {
                Ok(0) => break,
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(error) => return Err(error),
            };
            if !over && kept.len() + read <= limit {
                kept.extend_from_slice(chunk.get(..read).unwrap_or_default());
            } else {
                over = true;
            }
        }
        Ok((!over).then_some(kept))
    };
    std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(task)
        .map_err(|error| SbxError::os("start a reader thread", error))
}

pub(crate) fn join(handle: ReadTask) -> Result<Option<Vec<u8>>, SbxError> {
    match handle.join() {
        Ok(Ok(bytes)) => Ok(bytes),
        Ok(Err(error)) => Err(SbxError::os("read a pipe from bwrap", error)),
        Err(_) => Err(SbxError::os("read a pipe from bwrap", std::io::ErrorKind::Other.into())),
    }
}

/// The variables of the launcher's own environment.
pub(crate) fn own_env() -> BTreeMap<OsString, OsString> {
    os::vars()
}

/// The value of `name` in `env`.
pub(crate) fn env_value<'a>(
    env: &'a BTreeMap<OsString, OsString>,
    name: &str,
) -> Option<&'a OsStr> {
    env.get(OsStr::new(name)).map(OsString::as_os_str)
}

#[cfg(test)]
mod tests;
