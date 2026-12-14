//! Clocks, ids and stores shared by the unit tests of this crate.
//!
//! `efr-test-support` provides the general `TestClock`, but it depends on this crate,
//! so these few helpers stay local.

use std::fmt::Debug;
use std::future::ready;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use efr_protocol::{
    CallId, CommandId, ConversationId, DeviceId, ErrorBody, ErrorCode, Event, InputWait, Origin,
    PtyId, QuestionId, Scope, ShellContext, TurnId, TurnSettings, Usage,
};
use efr_stdx::time::{Clock, Sleep};
use jiff::{SignedDuration, Timestamp};
use rusqlite::Connection;

use crate::search::{SearchApplied, SearchPage};
use crate::writer::DEFAULT_BROADCAST_CAPACITY;
use crate::{Migrations, StoreError, StoreWriter, WriterHandle, db, search, sql};

/// The instant every test clock starts at: 2026-10-04T12:00:00Z, plus a nanosecond
/// part that the store must drop.
pub(crate) fn start() -> Timestamp {
    Timestamp::new(1_791_115_200, 123_456_789).unwrap()
}

/// A clock that moves only when a test moves it. Its sleeps finish at once and move
/// it forward by their duration.
#[derive(Debug)]
pub(crate) struct TestClock {
    now: Mutex<Timestamp>,
}

impl TestClock {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(TestClock { now: Mutex::new(start()) })
    }

    pub(crate) fn advance(&self, by: Duration) {
        let mut now = self.now.lock().unwrap();
        *now = now.checked_add(SignedDuration::try_from(by).unwrap()).unwrap();
    }
}

impl Clock for TestClock {
    fn now(&self) -> Timestamp {
        *self.now.lock().unwrap()
    }

    fn sleep(&self, duration: Duration) -> Sleep {
        self.advance(duration);
        Box::pin(ready(()))
    }
}

fn id<T>(kind: u32, n: u64) -> T
where
    T: FromStr,
    T::Err: Debug,
{
    format!("{kind:08x}-0000-7000-8000-{n:012x}").parse().unwrap()
}

pub(crate) fn conversation(n: u64) -> ConversationId {
    id(1, n)
}

pub(crate) fn turn(n: u64) -> TurnId {
    id(2, n)
}

pub(crate) fn command(n: u64) -> CommandId {
    id(3, n)
}

pub(crate) fn call(n: u64) -> CallId {
    id(4, n)
}

pub(crate) fn pty(n: u64) -> PtyId {
    id(5, n)
}

pub(crate) fn device(n: u64) -> DeviceId {
    id(7, n)
}

pub(crate) fn question(n: u64) -> QuestionId {
    id(8, n)
}

/// The input wait of call `call` of turn 1 changes to `input`.
pub(crate) fn input_changed(call: u64, input: InputWait) -> Event {
    Event::ToolCallInputChanged {
        turn_id: turn(1),
        call_id: self::call(call),
        input,
        looks_secret: false,
    }
}

/// The model's question `n` of turn 1, asked by call 9.
pub(crate) fn user_question(n: u64) -> Event {
    Event::UserQuestionRequested {
        turn_id: turn(1),
        call_id: call(9),
        question_id: question(n),
        question: "Which database?".to_owned(),
        options: Vec::new(),
    }
}

/// The quarantine question `n` of turn 1, about call 8.
pub(crate) fn surface_question(n: u64) -> Event {
    Event::SurfaceQuestionRequested {
        turn_id: turn(1),
        call_id: call(8),
        question_id: question(n),
        changes: Vec::new(),
    }
}

/// Each way that the turn `turn` ends: completed, failed, interrupted and cancelled.
pub(crate) fn turn_ends(turn: u64) -> [Event; 4] {
    let turn_id = self::turn(turn);
    [
        Event::TurnCompleted {
            turn_id,
            usage: None,
            changes: None,
            context: None,
            stop: None,
            undo: None,
        },
        Event::TurnFailed {
            turn_id,
            error: ErrorBody::new(ErrorCode::Internal, "provider down"),
            usage: None,
            context: None,
            changes: None,
            undo: None,
            account_out: None,
        },
        Event::TurnInterrupted {
            turn_id,
            usage: None,
            context: None,
            changes: None,
            undo: None,
            stopped_call: None,
        },
        Event::TurnCancelled { turn_id },
    ]
}

/// The phone `n`: a device with its own key (the X9.63 form, every coordinate byte `n`),
/// paired from the node `node-n` of the user 42 in the tailnet `T1`, with the phone's
/// scopes.
pub(crate) fn phone(n: u8) -> crate::devices::NewDevice {
    use crate::devices::{DevicePeer, DevicePublicKey, NewDevice};
    use efr_protocol::ScopeName;

    let mut key = [n; DevicePublicKey::LEN];
    key[0] = 0x04;
    let peer = DevicePeer {
        node_stable_id: format!("node-{n}"),
        user_id: 42,
        tailnet_stable_id: "T1".to_owned(),
    };
    NewDevice::new(
        device(u64::from(n)),
        format!("iPhone {n}"),
        DevicePublicKey::from_x963(&key).unwrap(),
        format!("SHA256:{n:02x}"),
        peer,
        &[ScopeName::Read, ScopeName::Operate, ScopeName::Approve],
    )
    .unwrap()
}

pub(crate) fn created(tty: Option<&str>) -> Event {
    Event::ConversationCreated { origin: Origin::Shell, tty: tty.map(str::to_owned), route: None }
}

pub(crate) fn login(provider: &str) -> Event {
    Event::LoginCompleted { provider: provider.to_owned() }
}

/// Turn `turn` completes with a usage of 10 tokens in and 2 out.
pub(crate) fn completed(turn: u64) -> Event {
    Event::TurnCompleted {
        turn_id: self::turn(turn),
        usage: Some(Usage::new(10, 2)),
        changes: None,
        context: None,
        stop: None,
        undo: None,
    }
}

/// Job 1 of `conversation`, a contained `journalctl -f` that call `call` of turn `turn`
/// started.
pub(crate) fn job_started(conversation: ConversationId, turn: u64, call: u64) -> Event {
    let job = efr_protocol::JobInfo {
        id: efr_protocol::JobId::nth(1),
        conversation_id: conversation,
        turn_id: self::turn(turn),
        call_id: self::call(call),
        command: "journalctl -f".to_owned(),
        launch: efr_protocol::Launch::contained(),
        state: efr_protocol::JobState::Running,
        started_at: sql::truncate_to_micros(start()),
        ends_by: sql::truncate_to_micros(start()),
        ended_at: None,
        exit_code: None,
        stopped_by: None,
        output: "/d/scratch/x/jobs/j1.out".into(),
        output_bytes: 0,
        watch: None,
        wakes: 0,
        forwards: Vec::new(),
        moved_from: None,
        waits_input: false,
        cgroup: None,
    };
    Event::JobStarted {
        turn_id: job.turn_id,
        call_id: job.call_id,
        job,
        launcher_pid: 4343,
        launcher_start: 99,
    }
}

/// A writer over a migrated in-memory database.
pub(crate) fn memory_writer(clock: Arc<TestClock>) -> (WriterHandle, StoreWriter) {
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    StoreWriter::spawn(conn, clock, DEFAULT_BROADCAST_CAPACITY).unwrap()
}

/// A writer over a migrated database file at `path`.
pub(crate) fn file_writer(path: &Path) -> (WriterHandle, StoreWriter) {
    let mut conn = db::open(path).unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    StoreWriter::spawn(conn, TestClock::new(), DEFAULT_BROADCAST_CAPACITY).unwrap()
}

/// Rounds of an indexer whose text rules keep each text as it is, until the index has
/// every event.
pub(crate) async fn index_all(writer: &WriterHandle) {
    loop {
        let current = on_writer(writer, search::state).await.unwrap();
        if current.indexed_seq == current.newest_seq {
            return;
        }
        let after = current.indexed_seq;
        let page = on_writer(writer, move |conn| search::pending(conn, after)).await.unwrap();
        let page = SearchPage {
            after,
            through: page.through,
            redaction: current.redaction,
            docs: page.rows,
            drops: page.drops,
        };
        assert_eq!(writer.search_apply(page).await.unwrap(), SearchApplied::Applied);
    }
}

/// Runs the integrity check of the full text index, which fails on a damaged index.
pub(crate) fn fts_integrity_check(conn: &Connection) -> Result<(), StoreError> {
    conn.execute("INSERT INTO search_fts (search_fts) VALUES ('integrity-check')", [])?;
    Ok(())
}

pub(crate) fn path(text: &str) -> PathBuf {
    PathBuf::from(text)
}

/// A prompt for turn `turn`, sent from `/etc/nixos`.
pub(crate) fn queued(turn: u64, text: &str) -> Event {
    Event::PromptQueued {
        turn_id: self::turn(turn),
        command_id: command(turn),
        text: text.to_owned(),
        origin: Origin::Shell,
        context: Some(ShellContext::new("/etc/nixos")),
        settings: TurnSettings::default(),
        steers: Vec::new(),
        attachments: Vec::new(),
    }
}

/// Turn `turn` starts in `cwd`, scoped to that path.
pub(crate) fn started(turn: u64, cwd: &str) -> Event {
    Event::TurnStarted {
        turn_id: self::turn(turn),
        cwd: cwd.into(),
        scope: Scope::Path(cwd.into()),
        settings: None,
        unread_attachments: Vec::new(),
    }
}

/// The compaction `n` of a conversation, whose cut is after the whole turn `through`
/// (inside it, before message `message`, when given), with a summary when `summary`.
pub(crate) fn compacted(n: u64, through: u64, message: Option<u32>, summary: bool) -> Event {
    Event::ConversationCompacted(efr_protocol::Compaction {
        compaction_id: id(6, n),
        turn_id: None,
        trigger: efr_protocol::CompactionTrigger::Manual,
        focus: None,
        model: "test-model".to_owned(),
        window: 272_000,
        limit: 206_720,
        tokens_before: 230_000,
        tokens_after: 20_000,
        through_turn: turn(through),
        through_message: message,
        kept_turns: 1,
        pruned_outputs: if summary { 0 } else { 3 },
        pruned_tokens: if summary { 0 } else { 30_000 },
        omitted_turns: 0,
        omitted_messages: 0,
        fresh: summary.then(|| format!("<fresh-context>\nfresh {n}\n</fresh-context>")),
        summary: summary.then(|| format!("## Task and state\nsummary {n}")),
        usage: None,
    })
}

/// Runs `f` on the writer's connection.
pub(crate) async fn on_writer<T: Send + 'static>(
    writer: &WriterHandle,
    f: impl FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
) -> Result<T, StoreError> {
    writer.run(move |state| f(&state.conn)).await
}

/// Every row of `table` as text, ordered by the first column.
pub(crate) fn dump(conn: &Connection, table: &str) -> Vec<String> {
    let mut stmt = conn.prepare(&format!("SELECT * FROM {table} ORDER BY 1")).unwrap();
    let columns = stmt.column_count();
    stmt.query_map([], |row| {
        let values: Vec<String> = (0..columns)
            .map(|index| row.get_ref(index).map(|value| format!("{value:?}")))
            .collect::<Result<_, _>>()?;
        Ok(values.join(" | "))
    })
    .unwrap()
    .map(Result::unwrap)
    .collect()
}
