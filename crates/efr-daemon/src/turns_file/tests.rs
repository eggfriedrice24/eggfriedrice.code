use std::os::fd::OwnedFd;
use std::os::unix::fs::PermissionsExt as _;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use efr_protocol::{
    CommandId, ConversationId, Event, JobId, NoticeKind, Origin, ProjectId, Scope, Seq,
    ShellContext, TurnId,
};
use efr_store::{Batch, Committed};
use efr_test_support::{TestClock, TestDirs, TestStore, Wait};
use pretty_assertions::assert_eq;
use rustix::fs::{Mode, OFlags};
use tokio::sync::broadcast;
use tokio::sync::broadcast::error::RecvError;
use tokio_util::sync::CancellationToken;

use super::{Line, Parts, Running, follow_with, path, publish, text};
use crate::notices::{NOTICES_DIR, wake_fifo};

fn id(n: u128) -> uuid::Uuid {
    uuid::Uuid::from_u128(n)
}

fn conversation(n: u128) -> ConversationId {
    ConversationId::from_uuid(id(n))
}

fn turn(n: u128) -> TurnId {
    TurnId::from_uuid(id(100 + n))
}

/// The registered project of the tests, whose root is [`ROOT`].
fn project() -> ProjectId {
    ProjectId::from_uuid(id(70))
}

const ROOT: &str = "/home/u/p/app";

#[test]
fn each_running_turn_is_a_line_with_its_terminal_its_conversation_and_its_place() {
    let line = |tty: Option<&str>, n, place: &str| Line {
        tty: tty.map(str::to_owned),
        conversation: conversation(n),
        place: place.into(),
    };
    let lines = [
        line(Some("/dev/pts/4"), 1, ROOT),
        line(None, 2, ROOT),
        line(Some("/dev/pts/5"), 3, "/etc/nixos"),
        line(Some("/dev/pts/6"), 4, "/home/u/a\tb"),
        line(Some("/dev/pts/6"), 5, "/home/u/a\nb"),
        line(Some("/dev/pts/\r7"), 6, "/home/u"),
    ];

    let text = String::from_utf8(text(&lines)).unwrap();

    let (one, two, three) = (conversation(1), conversation(2), conversation(3));
    assert_eq!(
        text,
        format!("/dev/pts/4\t{one}\t{ROOT}\n-\t{two}\t{ROOT}\n/dev/pts/5\t{three}\t/etc/nixos\n")
    );
}

/// Opens the FIFO at `path` as the plugin does: read and write, without blocking.
fn reader(path: &Path) -> OwnedFd {
    rustix::fs::open(path, OFlags::RDWR | OFlags::NONBLOCK | OFlags::CLOEXEC, Mode::empty())
        .unwrap()
}

/// What waits in the FIFO of `fd` now.
fn drained(fd: &OwnedFd) -> String {
    let mut text = Vec::new();
    let mut buf = [0_u8; 256];
    loop {
        match rustix::io::read(fd, &mut buf) {
            Ok(0) | Err(rustix::io::Errno::AGAIN) => break,
            Ok(read) => text.extend_from_slice(&buf[..read]),
            Err(errno) => panic!("{errno}"),
        }
    }
    String::from_utf8(text).unwrap()
}

#[test]
fn a_write_that_changes_the_file_wakes_each_prompt_and_the_same_text_wakes_none() {
    let root = tempfile::tempdir().unwrap();
    let notices = root.path().join(NOTICES_DIR);
    let file = path(root.path());
    let fifo = reader(&wake_fifo::ensure(&notices, "/dev/pts/3").unwrap().unwrap());

    assert!(publish(&file, &notices, b"a\n").unwrap());
    assert_eq!(drained(&fifo), "\n");
    assert!(!publish(&file, &notices, b"a\n").unwrap(), "the same text");
    assert_eq!(drained(&fifo), "", "no wake for the same text");
    assert!(publish(&file, &notices, b"").unwrap());
    assert_eq!(drained(&fifo), "\n");

    assert_eq!(std::fs::read(&file).unwrap(), b"");
    assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
}

#[test]
fn a_write_with_no_notices_directory_wakes_none() {
    let root = tempfile::tempdir().unwrap();

    assert!(publish(&path(root.path()), &root.path().join(NOTICES_DIR), b"a\n").unwrap());

    assert!(!root.path().join(NOTICES_DIR).exists());
}

/// A store and a runtime root for the task.
struct Scene {
    _clock: TestClock,
    store: TestStore,
    runtime: tempfile::TempDir,
}

impl Scene {
    async fn new() -> Self {
        let clock = TestClock::new();
        let store = TestStore::open(clock.shared()).await.unwrap();
        Scene { _clock: clock, store, runtime: tempfile::tempdir().unwrap() }
    }

    /// The task's parts: the engine knows the root of [`project`] only.
    fn parts(&self) -> Parts {
        Parts {
            readers: self.store.readers().clone(),
            runtime: self.runtime.path().to_path_buf(),
            roots: Arc::new(|id: &ProjectId| (*id == project()).then(|| PathBuf::from(ROOT))),
        }
    }

    async fn append(&self, batch: Batch) -> Committed {
        self.store.writer().append(batch).await.unwrap()
    }

    /// Conversation `n`, held by the terminal `tty`.
    async fn created(&self, n: u128, tty: Option<&str>) -> Committed {
        let created = Event::ConversationCreated {
            origin: Origin::Shell,
            tty: tty.map(str::to_owned),
            route: None,
        };
        self.append(Batch::new().event(conversation(n), created)).await
    }

    /// Turn `n` of conversation `n` starts from a prompt of `origin` that the terminal
    /// `tty` sent from `cwd`, in `scope`.
    async fn start(
        &self,
        n: u128,
        origin: Origin,
        tty: Option<&str>,
        cwd: &str,
        scope: Scope,
    ) -> Committed {
        let context = tty.map(|tty| {
            let mut context = ShellContext::new(cwd);
            context.tty = Some(tty.to_owned());
            context
        });
        let queued = Event::PromptQueued {
            turn_id: turn(n),
            command_id: CommandId::from_uuid(id(200 + n)),
            text: "fix the test".to_owned(),
            origin,
            context,
            settings: efr_protocol::TurnSettings::default(),
            steers: Vec::new(),
            attachments: Vec::new(),
        };
        let batch = Batch::new()
            .event(conversation(n), queued)
            .event(conversation(n), started(n, cwd, scope));
        self.append(batch).await
    }

    /// Turn `n` of conversation `n` ends.
    async fn end(&self, n: u128) -> Committed {
        let completed = Event::TurnCompleted {
            turn_id: turn(n),
            usage: None,
            changes: None,
            context: None,
            stop: None,
            undo: None,
        };
        self.append(Batch::new().event(conversation(n), completed)).await
    }

    fn file(&self) -> String {
        std::fs::read_to_string(path(self.runtime.path())).unwrap_or_default()
    }

    /// The FIFO of the terminal `/dev/pts/9`, open as the plugin holds it.
    fn fifo(&self) -> OwnedFd {
        let notices = self.runtime.path().join(NOTICES_DIR);
        reader(&wake_fifo::ensure(&notices, "/dev/pts/9").unwrap().unwrap())
    }
}

fn started(n: u128, cwd: &str, scope: Scope) -> Event {
    Event::TurnStarted {
        turn_id: turn(n),
        cwd: PathBuf::from(cwd),
        scope,
        settings: None,
        unread_attachments: Vec::new(),
    }
}

/// The place of a turn is its project's root, else its working directory; its
/// terminal is the one of its prompt, none for the phone, and the one of its
/// conversation for a turn of job notices. A turn that ended has no line.
#[tokio::test]
async fn the_store_gives_each_running_turn_its_terminal_and_its_place() {
    let scene = Scene::new().await;
    for n in 1..=6 {
        scene.created(n, Some(&format!("/dev/pts/{n}"))).await;
    }
    let project_scope = Scope::Project(project());
    scene.start(1, Origin::Shell, Some("/dev/pts/1"), "/home/u/p/app/src", project_scope).await;
    scene.start(2, Origin::Phone, None, "/home/u", Scope::Machine).await;
    scene
        .start(3, Origin::Shell, Some("/dev/pts/3"), "/etc/nixos", Scope::Path("/etc".into()))
        .await;
    let notice = Event::JobNotice {
        conversation_id: conversation(4),
        turn_id: turn(4),
        job_id: JobId::nth(1),
        notice_kind: NoticeKind::Exited,
        woke: true,
        source_seq: Seq::new(1),
        not_user_input: true,
        text: "<job/>".to_owned(),
        facts: None,
    };
    let wake = started(4, "/home/u/x", Scope::Machine);
    scene.append(Batch::new().event(conversation(4), notice).event(conversation(4), wake)).await;
    let gone = Scope::Project(ProjectId::from_uuid(id(71)));
    scene.start(5, Origin::Shell, Some("/dev/pts/5"), "/home/u/old", gone).await;
    scene.start(6, Origin::Shell, Some("/dev/pts/6"), "/home/u", Scope::Machine).await;
    scene.end(6).await;

    let parts = scene.parts();
    let mut running = Running::default();
    running.reread(&parts).await;
    running.write(&parts).await;

    let c = conversation;
    let want = [
        format!("/dev/pts/1\t{}\t{ROOT}", c(1)),
        format!("-\t{}\t/home/u", c(2)),
        format!("/dev/pts/3\t{}\t/etc/nixos", c(3)),
        format!("/dev/pts/4\t{}\t/home/u/x", c(4)),
        format!("/dev/pts/5\t{}\t/home/u/old", c(5)),
    ];
    assert_eq!(scene.file(), format!("{}\n", want.join("\n")));
}

/// Waits until the file holds `want` and the FIFO of `fifo` got `wakes` empty lines,
/// and then checks that no other line came.
async fn until_written(scene: &Scene, fifo: &OwnedFd, want: &str, wakes: usize) {
    let mut got = String::new();
    Wait::new("the file and the wake")
        .until(|| {
            got.push_str(&drained(fifo));
            scene.file() == want && got.len() >= wakes
        })
        .await
        .unwrap();
    assert_eq!(got, "\n".repeat(wakes), "one wake for each change");
}

/// The file at start replaces the file of an efrd that crashed; the start and the end
/// of a turn each write the file and wake the prompts once; a batch that changes no
/// line wakes none; the stop writes the empty file.
#[tokio::test]
async fn the_task_writes_the_file_at_start_at_each_change_and_empty_at_its_stop() {
    let scene = Scene::new().await;
    scene.created(1, Some("/dev/pts/4")).await;
    std::fs::write(path(scene.runtime.path()), "/dev/pts/8\tstale\t/home/u\n").unwrap();
    let fifo = scene.fifo();
    let (sender, receiver) = broadcast::channel(16);
    let stop = CancellationToken::new();
    let task = tokio::spawn(follow_with(scene.parts(), receiver, stop.clone()));
    until_written(&scene, &fifo, "", 1).await;

    let start = scene.start(1, Origin::Shell, Some("/dev/pts/4"), ROOT, Scope::Project(project()));
    sender.send(start.await).unwrap();
    let line = format!("/dev/pts/4\t{}\t{ROOT}\n", conversation(1));
    until_written(&scene, &fifo, &line, 1).await;

    sender.send(scene.created(2, None).await).unwrap();
    sender.send(scene.end(1).await).unwrap();
    until_written(&scene, &fifo, "", 1).await;

    scene.created(3, Some("/dev/pts/5")).await;
    let start = scene.start(3, Origin::Shell, Some("/dev/pts/5"), "/home/u", Scope::Machine);
    sender.send(start.await).unwrap();
    until_written(&scene, &fifo, &format!("/dev/pts/5\t{}\t/home/u\n", conversation(3)), 1).await;
    stop.cancel();
    task.await.unwrap();

    assert_eq!(scene.file(), "", "an efrd that stopped leaves no lines");
    assert_eq!(drained(&fifo), "\n");
}

/// When the broadcast lagged, the store gives the lines: a turn whose end was lost
/// goes, and a turn whose start was lost comes.
#[tokio::test]
async fn a_lag_reads_the_running_turns_from_the_store() {
    let scene = Scene::new().await;
    scene.created(1, Some("/dev/pts/4")).await;
    scene.start(1, Origin::Shell, Some("/dev/pts/4"), "/home/u", Scope::Machine).await;
    let parts = scene.parts();
    let mut running = Running::default();
    let lost = Line {
        tty: Some("/dev/pts/7".to_owned()),
        conversation: conversation(9),
        place: ROOT.into(),
    };
    running.by_turn.insert(turn(9), lost);

    running.take(&parts, Err(RecvError::Lagged(3))).await;
    running.write(&parts).await;

    assert_eq!(scene.file(), format!("/dev/pts/4\t{}\t/home/u\n", conversation(1)));
}

/// efrd runs the task from its start to its stop.
#[tokio::test]
async fn efrd_writes_the_file_from_its_start_and_leaves_it_empty() {
    let dirs = TestDirs::new().unwrap();
    let clock = TestClock::new();
    let file = path(dirs.dirs().runtime());
    std::fs::write(&file, "/dev/pts/8\tstale\t/home/u\n").unwrap();

    let daemon = crate::testing::serve(&dirs, &clock).await;
    Wait::new("the file of this efrd")
        .until(|| std::fs::read(&file).is_ok_and(|text| text.is_empty()))
        .await
        .unwrap();
    daemon.stop().await;

    assert_eq!(std::fs::read_to_string(&file).unwrap(), "");
}
