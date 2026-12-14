use std::path::Path;
use std::sync::Arc;

use efr_holder::{PtyHolder as _, Signal, SignalTarget, SpawnSpec};
use efr_protocol::ConversationId;
use efr_pty::LocalPtyHolder;
use efr_test_support::Wait;
use pretty_assertions::assert_eq;

use super::{ForegroundReads as _, ProcReads, ReadsTerminal, ShellReads, tty_device};
use crate::testing::{FakeReads, SIZE};

/// The process group of the job in the tests.
const GROUP: u32 = 4242;

/// `/dev/null` (1:3) as a `tty_nr`: the fake processes take it as their terminal, so the
/// descriptor links of the tree point at a real device.
const NULL_TTY: u32 = (1 << 8) | 3;

const NULL: &str = "/dev/null";

/// A tree laid out as `/proc`.
struct Tree(tempfile::TempDir);

impl Tree {
    fn new() -> Tree {
        Tree(tempfile::tempdir().unwrap())
    }

    fn root(&self) -> &Path {
        self.0.path()
    }

    /// Process `pid` of process group `group` on the terminal `tty`, whose threads wait
    /// in the calls of `syscalls`, with descriptor 0 a link to `fd0`.
    fn process(&self, pid: u32, group: u32, tty: u32, syscalls: &[&str], fd0: &Path) {
        let dir = self.root().join(pid.to_string());
        std::fs::create_dir_all(dir.join("fd")).unwrap();
        // The name holds a space and a `)`, as a name may.
        let stat = format!("{pid} (a) b) S 1 {group} {group} {tty} {group} 4194560 0 0\n");
        std::fs::write(dir.join("stat"), stat).unwrap();
        for (n, syscall) in syscalls.iter().enumerate() {
            let task = dir.join("task").join((pid * 10 + u32::try_from(n).unwrap()).to_string());
            std::fs::create_dir_all(&task).unwrap();
            std::fs::write(task.join("syscall"), format!("{syscall}\n")).unwrap();
        }
        std::os::unix::fs::symlink(fd0, dir.join("fd").join("0")).unwrap();
    }

    fn reads(&self) -> ReadsTerminal {
        ProcReads::at(self.root()).reads_terminal(GROUP).unwrap()
    }
}

/// A `syscall` line of a read of descriptor 0, as x86_64 and aarch64 number it.
fn read_of_fd0() -> String {
    let number = if cfg!(target_arch = "aarch64") { 63 } else { 0 };
    format!("{number} 0x0 0x7ffd3cab03f0 0x1000 0x0 0x0 0x0 0x7ffd3cab03f0 0x7fe81c51205d")
}

/// A `syscall` line of a `ppoll`.
fn ppoll() -> String {
    let number = if cfg!(target_arch = "aarch64") { 73 } else { 271 };
    format!("{number} 0x7ffe 0x2 0x0 0x0 0x8 0x0 0x7ffe 0x7f91")
}

/// A `syscall` line of a `clock_nanosleep` on x86_64 (`nanosleep` on aarch64), as
/// `sleep` waits; neither is a read.
const SLEEPS: &str = "230 0x0 0x0 0x7ffe29446270 0x7ffe294462c0 0x0 0x0 0x7ffe 0x7f91";

/// A `syscall` line of a `wait4` on x86_64 (`kill` on aarch64): no read.
const WAITS_FOR_A_CHILD: &str = "61 0xffffffff 0x7ffe 0x0 0x0 0x0 0x0 0x7ffe 0x7f91";

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn a_thread_that_reads_its_terminal_reads_it() {
    let tree = Tree::new();
    // The parent waits for its child; the child reads the terminal in a second thread.
    tree.process(100, GROUP, NULL_TTY, &[WAITS_FOR_A_CHILD], Path::new(NULL));
    tree.process(101, GROUP, NULL_TTY, &["running", &read_of_fd0()], Path::new(NULL));
    assert_eq!(tree.reads(), ReadsTerminal::Yes);
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn a_job_that_sleeps_or_reads_another_file_reads_nothing() {
    let tree = Tree::new();
    let file = tree.root().join("data");
    std::fs::write(&file, "x").unwrap();
    tree.process(100, GROUP, NULL_TTY, &[SLEEPS, "-1 0x7ffe 0x7f91", "running"], &file);
    tree.process(101, GROUP, NULL_TTY, &[&read_of_fd0()], &file);
    // Another group reads its terminal; it is not the job.
    tree.process(200, 9999, NULL_TTY, &[&read_of_fd0()], Path::new(NULL));
    // A process with no terminal is no member of the job's terminal.
    tree.process(300, GROUP, 0, &[&read_of_fd0()], Path::new(NULL));
    assert_eq!(tree.reads(), ReadsTerminal::No);
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn a_wait_for_several_descriptors_is_not_known() {
    let tree = Tree::new();
    tree.process(100, GROUP, NULL_TTY, &[&ppoll()], Path::new(NULL));
    assert_eq!(tree.reads(), ReadsTerminal::NotKnown);
    tree.process(101, GROUP, NULL_TTY, &[&read_of_fd0()], Path::new(NULL));
    assert_eq!(tree.reads(), ReadsTerminal::Yes, "a read of the terminal wins");
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn a_group_with_no_process_and_entries_that_are_no_process_read_nothing() {
    let tree = Tree::new();
    std::fs::create_dir_all(tree.root().join("self")).unwrap();
    std::fs::write(tree.root().join("uptime"), "1.0 2.0\n").unwrap();
    // A process that ended between the list and the read of its files.
    std::fs::create_dir_all(tree.root().join("400")).unwrap();
    assert_eq!(tree.reads(), ReadsTerminal::No);
}

/// A refusal for a process of another user (`sudo`) is not known for that read, with no
/// error, so the shell reads again at its next quiet row; a refusal for a process of
/// efrd's user is the kernel's refusal of the read, an error.
#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[test]
fn a_refusal_for_a_process_of_another_user_is_not_known_for_that_read() {
    use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _};

    let tree = Tree::new();
    tree.process(100, GROUP, NULL_TTY, &[&read_of_fd0()], Path::new(NULL));
    let syscall = tree.root().join("100/task/1000/syscall");
    std::fs::set_permissions(&syscall, std::fs::Permissions::from_mode(0o000)).unwrap();
    // NOTE: root reads a file with no permissions, so there the test has no refusal.
    if std::fs::read(&syscall).is_ok() {
        return;
    }
    let owner = std::fs::metadata(tree.root().join("100")).unwrap().uid();
    let other = ProcReads::at(tree.root()).for_user(owner.wrapping_add(1));
    assert_eq!(other.reads_terminal(GROUP).unwrap(), ReadsTerminal::NotKnown);
    let own = ProcReads::at(tree.root()).for_user(owner).reads_terminal(GROUP);
    assert_eq!(own.unwrap_err().kind(), std::io::ErrorKind::PermissionDenied);
    // The next process of the job reads the terminal: the refusal does not hide it.
    tree.process(101, GROUP, NULL_TTY, &[&read_of_fd0()], Path::new(NULL));
    assert_eq!(other.reads_terminal(GROUP).unwrap(), ReadsTerminal::Yes);
}

#[test]
fn a_tty_nr_names_its_major_and_minor() {
    // /dev/pts/208 is 136:208, and a minor over 255 keeps its high bits.
    assert_eq!(tty_device(35024), (136, 208));
    assert_eq!(tty_device((136 << 8) | 0x34 | (0x12 << 20)), (136, 0x1234));
}

/// Starts `line` with `/bin/sh -c` on a PTY of its own, as the PTY holder starts a
/// hidden shell: it leads a session and a process group, with the PTY as its
/// controlling terminal. Returns its process group.
async fn spawn(holder: &LocalPtyHolder, n: u8, line: &str) -> (u32, efr_protocol::PtyId) {
    let pty_id = format!("01920000-0000-7000-8000-0000000000f{n}").parse().unwrap();
    let spec = SpawnSpec::new(pty_id, "/bin/sh", "/", SIZE)
        .args(["-c", line])
        .var("PATH", "/usr/bin:/bin");
    let handle = holder.spawn(spec).await.unwrap();
    // NOTE: the master stays open in the holder until the release.
    (handle.child_pid, pty_id)
}

#[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
#[tokio::test]
async fn a_real_process_that_reads_its_terminal_reads_it_and_one_that_sleeps_not() {
    let holder = LocalPtyHolder::new();
    let (reader, reader_pty) = spawn(&holder, 1, "read -r line").await;
    let (sleeper, sleeper_pty) = spawn(&holder, 2, "sleep 60").await;
    let reads = ProcReads::default();
    // NOTE: this process is the parent of both, which the Yama setting 1 allows; a
    // kernel that refuses the read errs, and the shell then waits after the longer
    // quiet, which the session tests check.
    // The shell may not have reached its read yet.
    let answer = Wait::new("the read of the shell")
        .until_some(|| {
            let now = (reads.reads_terminal(reader), reads.reads_terminal(sleeper));
            matches!(&now, (Ok(ReadsTerminal::Yes), Ok(_)) | (Err(_), _)).then_some(now)
        })
        .await;
    for pty in [reader_pty, sleeper_pty] {
        let _ = holder.signal(pty, Signal::Kill, SignalTarget::Child).await;
        let _ = holder.release(pty).await;
    }
    match answer.unwrap() {
        (Ok(reader), Ok(sleeper)) => {
            assert_eq!((reader, sleeper), (ReadsTerminal::Yes, ReadsTerminal::No));
        }
        (Err(error), _) => {
            assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied, "{error}");
        }
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn a_shell_never_asks_again_after_a_refusal() {
    let fake = Arc::new(FakeReads::default());
    fake.set(None);
    let reads = ShellReads::new(Arc::clone(&fake) as _);
    let conversation: ConversationId = "01920000-0000-7000-8000-0000000000aa".parse().unwrap();
    assert_eq!(reads.of(conversation, GROUP).await, ReadsTerminal::NotKnown);
    fake.set(Some(ReadsTerminal::Yes));
    assert_eq!(reads.of(conversation, GROUP).await, ReadsTerminal::NotKnown, "kept");
    assert_eq!(fake.asked(), 1, "one failed read for the shell");
    // Another shell asks for itself.
    let other = ShellReads::new(Arc::clone(&fake) as _);
    assert_eq!(other.of(conversation, GROUP).await, ReadsTerminal::Yes);
}
