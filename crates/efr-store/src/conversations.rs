//! The conversations and turns projections.
//!
//! The writer keeps them in step with the event log inside each batch's transaction.
//! They serve `conversations.list`, the summary in a subscription snapshot, and the
//! reconciliation after a restart; the log stays the source of truth.

use std::collections::HashMap;
use std::path::PathBuf;

use efr_protocol::{
    Attention, CommandId, ConversationId, ConversationStatus, ConversationSummary, Event,
    EventEnvelope, RouteScope, Scope, Seq, TurnId,
};
use jiff::Timestamp;
use rusqlite::{Connection, OptionalExtension as _, Row, params};

use crate::{StoreError, approvals, sql, waits};

const CONVERSATIONS: &str = "conversations";
const TURNS: &str = "turns";

/// The start of the prompt column of a turn that a job notice started, before the ids
/// of its jobs.
pub const WAKE_PROMPT: &str = "job notice: ";

/// The longest title taken from a prompt, in characters.
const TITLE_CHARS: usize = 80;

/// Where a turn is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnStatus {
    /// Waiting behind another turn.
    Queued,
    /// Held by an earlier daemon at a restart (`prompt_held`). No daemon holds a
    /// prompt any more; the next start records a held one as not run.
    Held,
    /// Running.
    Running,
    /// Finished normally.
    Completed,
    /// Ended with an error.
    Failed,
    /// Stopped by the user.
    Interrupted,
    /// Running when the daemon stopped, and cancelled at the next start.
    Cancelled,
    /// Taken back by the user before it started (`prompt_withdrawn`); it never runs.
    Withdrawn,
}

impl TurnStatus {
    /// Every status.
    pub const ALL: [TurnStatus; 8] = [
        TurnStatus::Queued,
        TurnStatus::Held,
        TurnStatus::Running,
        TurnStatus::Completed,
        TurnStatus::Failed,
        TurnStatus::Interrupted,
        TurnStatus::Cancelled,
        TurnStatus::Withdrawn,
    ];

    /// The name stored in the `status` column, such as `running`.
    pub const fn as_str(self) -> &'static str {
        match self {
            TurnStatus::Queued => "queued",
            TurnStatus::Held => "held",
            TurnStatus::Running => "running",
            TurnStatus::Completed => "completed",
            TurnStatus::Failed => "failed",
            TurnStatus::Interrupted => "interrupted",
            TurnStatus::Cancelled => "cancelled",
            TurnStatus::Withdrawn => "withdrawn",
        }
    }

    /// True for a turn that will never run again.
    pub const fn is_finished(self) -> bool {
        matches!(
            self,
            TurnStatus::Completed
                | TurnStatus::Failed
                | TurnStatus::Interrupted
                | TurnStatus::Cancelled
                | TurnStatus::Withdrawn
        )
    }

    fn from_column(text: &str) -> Result<Self, StoreError> {
        TurnStatus::ALL
            .into_iter()
            .find(|status| status.as_str() == text)
            .ok_or_else(|| sql::decode_error(TURNS, "status", sql::UnknownName(text.to_owned())))
    }
}

/// A turn as the projection holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct Turn {
    /// The turn.
    pub id: TurnId,
    /// Its conversation.
    pub conversation_id: ConversationId,
    /// The client's id for the `prompt.send` that queued it.
    pub command_id: Option<CommandId>,
    /// The prompt.
    pub prompt: String,
    /// Where it is now.
    pub status: TurnStatus,
    /// The sequence number of its `prompt_queued` event.
    pub queued_seq: Seq,
    /// When it started running.
    pub started_at: Option<Timestamp>,
    /// When it finished.
    pub ended_at: Option<Timestamp>,
    /// The sequence number of its newest event.
    pub last_seq: Seq,
    /// True for a turn that a job notice started, not a prompt. Its `command_id` is
    /// `None`, and its `prompt` names the jobs, such as `job notice: j3, j4`.
    pub wake: bool,
}

/// Brings the conversation and its turns up to date with one event of the
/// conversation.
pub(crate) fn apply(
    conn: &Connection,
    conversation_id: ConversationId,
    envelope: &EventEnvelope,
) -> Result<(), StoreError> {
    let id = conversation_id.to_string();
    let seq = sql::seq(envelope.seq);
    let at = sql::micros(envelope.at);
    if let Event::ConversationCreated { origin, tty, route } = &envelope.event {
        create(conn, conversation_id, origin, tty.as_deref(), route.as_ref(), seq, at)?;
    } else {
        let touched = conn.execute(
            "UPDATE conversations SET updated_at = ?2, last_seq = ?3 WHERE id = ?1",
            params![id, at, seq],
        )?;
        if touched == 0 {
            return Err(StoreError::UnknownConversation { conversation_id });
        }
    }

    match &envelope.event {
        Event::PromptQueued { turn_id, command_id, text, context, .. } => {
            conn.execute(
                "INSERT INTO turns (id, conversation_id, command_id, prompt, status, queued_seq, \
                 last_seq) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?6)",
                params![
                    turn_id.to_string(),
                    id,
                    command_id.to_string(),
                    text,
                    TurnStatus::Queued.as_str(),
                    seq
                ],
            )?;
            conn.execute(
                "UPDATE conversations SET title = COALESCE(title, ?2) WHERE id = ?1",
                params![id, title_from(text)],
            )?;
            if let Some(context) = context {
                conn.execute(
                    "UPDATE conversations SET cwd = ?2 WHERE id = ?1",
                    params![id, sql::path_text(&context.pwd)],
                )?;
                // NOTE: only a prompt from the row's own terminal makes its slot the
                // current one; the first pid that it names stays, so a nested shell
                // never takes the slot from the outer one (DV1).
                if let Some(tty) = &context.tty {
                    conn.execute(
                        "UPDATE conversations SET routed_seq = ?3, \
                         shell_pid = COALESCE(shell_pid, ?4) WHERE id = ?1 AND tty = ?2",
                        params![id, tty, seq, context.shell_pid],
                    )?;
                }
            }
        }
        Event::TerminalAttached { tty, route, shell_pid, .. } => {
            fill_routes(conn, tty)?;
            let route = sql::to_json(route, "route")?;
            conn.execute(
                "UPDATE conversations SET tty = NULL WHERE tty = ?1 AND route = ?2 AND id <> ?3",
                params![tty, route, id],
            )?;
            conn.execute(
                "UPDATE conversations SET tty = ?2, route = ?3, shell_pid = ?4, routed_seq = ?5 \
                 WHERE id = ?1",
                params![id, tty, route, shell_pid, seq],
            )?;
        }
        Event::JobNotice { turn_id, job_id, woke: true, .. } => {
            // NOTE: the first notice that starts a turn makes its row, as a prompt does
            // for its turn; the turn's `turn_started` follows in the same batch.
            conn.execute(
                "INSERT INTO turns (id, conversation_id, command_id, prompt, status, queued_seq, \
                 last_seq, wake) VALUES (?1, ?2, NULL, ?3, ?4, ?5, ?5, 1) \
                 ON CONFLICT (id) DO UPDATE SET prompt = turns.prompt || ', ' || ?6 \
                 WHERE turns.wake = 1",
                params![
                    turn_id.to_string(),
                    id,
                    format!("{WAKE_PROMPT}{job_id}"),
                    TurnStatus::Queued.as_str(),
                    seq,
                    job_id.as_str(),
                ],
            )?;
        }
        Event::PromptHeld { turn_id } => {
            conn.execute(
                "UPDATE turns SET status = ?2 WHERE id = ?1",
                params![turn_id.to_string(), TurnStatus::Held.as_str()],
            )?;
        }
        Event::TurnStarted { turn_id, cwd, scope, .. } => {
            conn.execute(
                "UPDATE turns SET status = ?2, started_at = ?3 WHERE id = ?1",
                params![turn_id.to_string(), TurnStatus::Running.as_str(), at],
            )?;
            conn.execute(
                "UPDATE conversations SET cwd = ?2, scope = ?3, route = COALESCE(route, ?4) \
                 WHERE id = ?1",
                params![
                    id,
                    sql::path_text(cwd),
                    sql::to_json(scope, "scope")?,
                    sql::to_json(&route_of_scope(Some(scope)), "route")?
                ],
            )?;
        }
        Event::ScopeChanged { to, .. } => {
            conn.execute(
                "UPDATE conversations SET scope = ?2 WHERE id = ?1",
                params![id, sql::to_json(to, "scope")?],
            )?;
        }
        Event::TurnCompleted { turn_id, .. } => finish(conn, turn_id, TurnStatus::Completed, at)?,
        Event::TurnFailed { turn_id, .. } => finish(conn, turn_id, TurnStatus::Failed, at)?,
        Event::TurnInterrupted { turn_id, .. } => {
            finish(conn, turn_id, TurnStatus::Interrupted, at)?
        }
        Event::TurnCancelled { turn_id } => finish(conn, turn_id, TurnStatus::Cancelled, at)?,
        Event::PromptWithdrawn { turn_id, .. } => {
            finish(conn, turn_id, TurnStatus::Withdrawn, at)?;
        }
        _ => {}
    }

    if let Some(turn_id) = envelope.event.turn_id() {
        conn.execute(
            "UPDATE turns SET last_seq = ?2 WHERE id = ?1",
            params![turn_id.to_string(), seq],
        )?;
    }
    Ok(())
}

fn create(
    conn: &Connection,
    conversation_id: ConversationId,
    origin: &efr_protocol::Origin,
    tty: Option<&str>,
    route: Option<&RouteScope>,
    seq: i64,
    at: i64,
) -> Result<(), StoreError> {
    let id = conversation_id.to_string();
    let exists: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM conversations WHERE id = ?1)",
        [&id],
        |row| row.get(0),
    )?;
    // NOTE: a deleted conversation never comes back under its id.
    if exists || crate::deletes::is_deleted(conn, conversation_id)? {
        return Err(StoreError::ConversationExists { conversation_id });
    }
    let route = route.map(|route| sql::to_json(route, "route")).transpose()?;
    match (tty, &route) {
        (Some(tty), Some(route)) => {
            // A terminal has one conversation per scope key: the newest one of the key.
            fill_routes(conn, tty)?;
            conn.execute(
                "UPDATE conversations SET tty = NULL WHERE tty = ?1 AND route = ?2",
                params![tty, route],
            )?;
        }
        (Some(tty), None) => {
            // NOTE: an event from before routing by scope: the daemon of then kept one
            // conversation per terminal, so a rebuild of an old log gives its rows.
            conn.execute("UPDATE conversations SET tty = NULL WHERE tty = ?1", [tty])?;
        }
        (None, _) => {}
    }
    conn.execute(
        "INSERT INTO conversations (id, origin, status, tty, created_at, updated_at, last_seq, \
         route, routed_seq) VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8)",
        params![
            id,
            sql::wire_name(origin, "origin")?,
            sql::wire_name(&ConversationStatus::Idle, "conversation status")?,
            tty,
            at,
            seq,
            route,
            tty.map(|_| seq)
        ],
    )?;
    Ok(())
}

/// Gives every row of `tty` without a route the key of its scope, as a start of the
/// daemon reads it ([`slots`]), before a rule compares routes.
fn fill_routes(conn: &Connection, tty: &str) -> Result<(), StoreError> {
    let mut stmt =
        conn.prepare("SELECT id, scope FROM conversations WHERE tty = ?1 AND route IS NULL")?;
    let rows = stmt
        .query_map([tty], |row| Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?)))?
        .collect::<Result<Vec<_>, _>>()?;
    for (id, scope) in rows {
        let route = route_of_column(None, scope)?;
        conn.execute(
            "UPDATE conversations SET route = ?2 WHERE id = ?1",
            params![id, sql::to_json(&route, "route")?],
        )?;
    }
    Ok(())
}

/// The scope key of a turn's scope: its project, or `outside` for every other place.
pub fn route_of_scope(scope: Option<&Scope>) -> RouteScope {
    match scope {
        Some(Scope::Project(id)) => RouteScope::Project(*id),
        _ => RouteScope::Outside,
    }
}

/// The scope key of a row from its `route` and `scope` columns: the route, else the
/// key of the scope. A route that this build cannot read counts as `outside`, the key
/// that never picks a conversation up.
fn route_of_column(route: Option<String>, scope: Option<String>) -> Result<RouteScope, StoreError> {
    if let Some(route) = route {
        return Ok(match serde_json::from_str(&route) {
            Ok(RouteScope::Unknown) | Err(_) => RouteScope::Outside,
            Ok(route) => route,
        });
    }
    let scope =
        scope.map(|text| sql::from_json::<Scope>(&text, CONVERSATIONS, "scope")).transpose()?;
    Ok(route_of_scope(scope.as_ref()))
}

/// One slot of a terminal as the projection holds it: the conversation that the
/// terminal `tty` keeps for the scope key `route`.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct SlotRow {
    /// The terminal.
    pub tty: String,
    /// The scope key.
    pub route: RouteScope,
    /// The conversation.
    pub conversation_id: ConversationId,
    /// The pid of the shell that holds the slot, when it said.
    pub shell_pid: Option<u32>,
    /// The sequence number of the slot's newest routed event.
    pub routed_seq: Seq,
}

/// Every slot of every terminal, in one query: the rows with a tty, with no window of
/// events. A row without a route gets the key of its scope; a row without a routed
/// sequence number counts as the oldest.
pub fn slots(conn: &Connection) -> Result<Vec<SlotRow>, StoreError> {
    let mut stmt = conn.prepare(
        "SELECT id, tty, route, scope, shell_pid, COALESCE(routed_seq, 0) \
         FROM conversations WHERE tty IS NOT NULL ORDER BY last_seq",
    )?;
    let raw = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<i64>>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter()
        .map(|(id, tty, route, scope, shell_pid, routed_seq)| {
            Ok(SlotRow {
                tty,
                route: route_of_column(route, scope)?,
                conversation_id: sql::parse(&id, CONVERSATIONS, "id")?,
                shell_pid: shell_pid.and_then(|pid| u32::try_from(pid).ok()),
                routed_seq: sql::to_seq(routed_seq, CONVERSATIONS, "routed_seq")?,
            })
        })
        .collect()
}

/// The scope key of a conversation: its `route` column, else the key of its scope.
/// `None` for a conversation that does not exist.
pub fn route(
    conn: &Connection,
    conversation_id: ConversationId,
) -> Result<Option<RouteScope>, StoreError> {
    let row: Option<(Option<String>, Option<String>)> = conn
        .query_row(
            "SELECT route, scope FROM conversations WHERE id = ?1",
            [conversation_id.to_string()],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?;
    row.map(|(route, scope)| route_of_column(route, scope)).transpose()
}

/// The newest conversation (by its last activity) whose scope key is `route`, in any
/// status, of those that a terminal held: the only candidate of a pick-up (F4). A
/// conversation that no terminal ever held, such as one of `efr send` from a script or
/// one that the phone started, has no `routed_seq` and is never a candidate (DV55).
pub fn newest_of_route(
    conn: &Connection,
    route: &RouteScope,
) -> Result<Option<ConversationSummary>, StoreError> {
    conn.query_row(
        &format!(
            "SELECT {SUMMARY_COLUMNS} FROM conversations \
             WHERE route = ?1 AND routed_seq IS NOT NULL \
             ORDER BY updated_at DESC, last_seq DESC LIMIT 1"
        ),
        [sql::to_json(route, "route")?],
        RawSummary::from_row,
    )
    .optional()?
    .map(RawSummary::decode)
    .transpose()
}

/// Every conversation that the terminal `tty` holds, one per scope key, its current
/// one first: the slot with the newest routed event.
pub fn of_tty(conn: &Connection, tty: &str) -> Result<Vec<ConversationSummary>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SUMMARY_COLUMNS} FROM conversations WHERE tty = ?1 \
         ORDER BY COALESCE(routed_seq, 0) DESC, last_seq DESC"
    ))?;
    let raw = stmt.query_map([tty], RawSummary::from_row)?.collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawSummary::decode).collect()
}

/// One conversation of the list of `,resume`: what a list shows, its scope key and its
/// prompt turns.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub struct RecentRow {
    /// What a list shows about it.
    pub summary: ConversationSummary,
    /// Its scope key: its `route` column, else the key of its scope.
    pub route: RouteScope,
    /// Its prompt turns: a turn that a job notice started and a prompt that was taken
    /// back before it ran do not count.
    pub turns: u32,
}

/// Up to `limit` conversations for the list of `,resume`: the ones whose scope key is
/// `first` first, then all others, each part newest first by its last activity.
pub fn recent(
    conn: &Connection,
    first: Option<&RouteScope>,
    limit: u32,
) -> Result<Vec<RecentRow>, StoreError> {
    const ORDER: &str = "ORDER BY updated_at DESC, last_seq DESC LIMIT";
    let first = first.map(|route| sql::to_json(route, "route")).transpose()?;
    let mut raw = Vec::new();
    match &first {
        Some(route) => {
            let mut stmt = conn.prepare(&format!("{RECENT_SELECT} WHERE route = ?1 {ORDER} ?2"))?;
            raw.extend(
                stmt.query_map(params![route, limit], RawRecent::from_row)?
                    .collect::<Result<Vec<_>, _>>()?,
            );
            let rest = u32::try_from(raw.len()).map_or(0, |taken| limit.saturating_sub(taken));
            let mut stmt = conn.prepare(&format!(
                "{RECENT_SELECT} WHERE route IS NULL OR route <> ?1 {ORDER} ?2"
            ))?;
            raw.extend(
                stmt.query_map(params![route, rest], RawRecent::from_row)?
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
        None => {
            let mut stmt = conn.prepare(&format!("{RECENT_SELECT} {ORDER} ?1"))?;
            raw.extend(
                stmt.query_map(params![limit], RawRecent::from_row)?
                    .collect::<Result<Vec<_>, _>>()?,
            );
        }
    }
    let mut count = conn.prepare(
        "SELECT COUNT(*) FROM turns WHERE conversation_id = ?1 AND wake = 0 AND status <> ?2",
    )?;
    raw.into_iter()
        .map(|RawRecent { summary, route }| {
            let turns: i64 = count
                .query_row(params![summary.id, TurnStatus::Withdrawn.as_str()], |row| row.get(0))?;
            let route = route_of_column(route, summary.scope.clone())?;
            Ok(RecentRow {
                summary: summary.decode()?,
                route,
                turns: u32::try_from(turns).unwrap_or(u32::MAX),
            })
        })
        .collect()
}

/// The rows of the list of `,resume` of the conversations `ids`, in their order, for
/// the rows that a search found. An id with no conversation has no row.
pub fn rows(conn: &Connection, ids: &[ConversationId]) -> Result<Vec<RecentRow>, StoreError> {
    let mut stmt = conn.prepare(&format!("{RECENT_SELECT} WHERE id = ?1"))?;
    let mut count = conn.prepare(
        "SELECT COUNT(*) FROM turns WHERE conversation_id = ?1 AND wake = 0 AND status <> ?2",
    )?;
    let mut rows = Vec::with_capacity(ids.len());
    for id in ids {
        let Some(RawRecent { summary, route }) =
            stmt.query_row([id.to_string()], RawRecent::from_row).optional()?
        else {
            continue;
        };
        let turns: i64 = count
            .query_row(params![summary.id, TurnStatus::Withdrawn.as_str()], |row| row.get(0))?;
        let route = route_of_column(route, summary.scope.clone())?;
        rows.push(RecentRow {
            summary: summary.decode()?,
            route,
            turns: u32::try_from(turns).unwrap_or(u32::MAX),
        });
    }
    Ok(rows)
}

/// When each conversation of `ids` last had an event (`updated_at`), for the scratch
/// collector of efrd. An id with no conversation has no entry.
pub fn updated_at(
    conn: &Connection,
    ids: &[ConversationId],
) -> Result<HashMap<ConversationId, Timestamp>, StoreError> {
    let mut stmt = conn.prepare("SELECT updated_at FROM conversations WHERE id = ?1")?;
    let mut out = HashMap::with_capacity(ids.len());
    for id in ids {
        let at: Option<i64> = stmt.query_row([id.to_string()], |row| row.get(0)).optional()?;
        if let Some(at) = at {
            out.insert(*id, sql::to_timestamp(at, CONVERSATIONS, "updated_at")?);
        }
    }
    Ok(out)
}

/// The shortest start of each id of `ids`, at least 8 characters, that no other
/// conversation of the store shares, for a list that shows short ids. The ids of one
/// minute share their first 8 hex digits, so a fixed length would not do.
pub fn short_ids(conn: &Connection, ids: &[ConversationId]) -> Result<Vec<String>, StoreError> {
    let mut before =
        conn.prepare("SELECT id FROM conversations WHERE id < ?1 ORDER BY id DESC LIMIT 1")?;
    let mut after =
        conn.prepare("SELECT id FROM conversations WHERE id > ?1 ORDER BY id LIMIT 1")?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let text = id.to_string();
        let mut shared = 0;
        for stmt in [&mut before, &mut after] {
            let neighbour: Option<String> = stmt.query_row([&text], |row| row.get(0)).optional()?;
            if let Some(neighbour) = neighbour {
                let common =
                    text.bytes().zip(neighbour.bytes()).take_while(|(a, b)| a == b).count();
                shared = shared.max(common);
            }
        }
        // NOTE: the 9th character of every id is a `-`, so two ids that share 8
        // characters share 9, and a start never ends with a `-`.
        let len = (shared + 1).max(SHORT_ID_CHARS).min(text.len());
        out.push(text[..len].to_owned());
    }
    Ok(out)
}

/// The shortest short id.
const SHORT_ID_CHARS: usize = 8;

/// A row of [`recent`] before it is decoded.
struct RawRecent {
    summary: RawSummary,
    route: Option<String>,
}

impl RawRecent {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(RawRecent { summary: RawSummary::from_row(row)?, route: row.get(SUMMARY_COUNT)? })
    }
}

fn finish(
    conn: &Connection,
    turn_id: &TurnId,
    status: TurnStatus,
    at: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE turns SET status = ?2, ended_at = ?3 WHERE id = ?1",
        params![turn_id.to_string(), status.as_str(), at],
    )?;
    Ok(())
}

/// True for an event that can change the `status` or the `attention` of its
/// conversation: the life of a prompt and a turn, an approval, an input wait, the end
/// of a call and a question. [`crate::projection::apply`] calls [`refresh_status`]
/// only after such an event, and not after each output update of a call.
pub(crate) fn changes_status(event: &Event) -> bool {
    matches!(
        event,
        Event::PromptQueued { .. }
            | Event::PromptHeld { .. }
            | Event::PromptWithdrawn { .. }
            | Event::JobNotice { woke: true, .. }
            | Event::TurnStarted { .. }
            | Event::TurnCompleted { .. }
            | Event::TurnFailed { .. }
            | Event::TurnInterrupted { .. }
            | Event::TurnCancelled { .. }
            | Event::ApprovalRequested { .. }
            | Event::ApprovalResolved { .. }
            | Event::ApprovalExpired { .. }
            | Event::ToolCallInputChanged { .. }
            | Event::ToolCallCompleted { .. }
            | Event::SurfaceQuestionRequested { .. }
            | Event::SurfaceQuestionAnswered { .. }
            | Event::UserQuestionRequested { .. }
            | Event::UserQuestionAnswered { .. }
    )
}

/// Recomputes what the conversation is doing and who can act on it from its turns,
/// approvals and waits, in one `UPDATE`, so neither depends on the order in which
/// events arrived.
///
/// `status`: a pending approval or a quarantine question of the running turn gives
/// `awaiting_approval`; else a running turn gives `running`; else `idle`.
///
/// `attention`, in this order: a question of the model in the running turn gives
/// `answer`; a pending approval that only the terminal may answer, or a call that
/// waits for a line, gives `terminal` when no other approval and no quarantine
/// question waits; with no running turn, a last ended turn that failed gives `failed`;
/// else none.
pub(crate) fn refresh_status(
    conn: &Connection,
    conversation_id: ConversationId,
) -> Result<(), StoreError> {
    // NOTE: the status `pending` is a literal, so the partial index `approvals_pending`
    // serves the approvals; with a bound value, SQLite reads the whole table.
    const _: () = assert!(matches!(approvals::PENDING.as_bytes(), b"pending"));
    conn.execute(
        "WITH run AS (SELECT id FROM turns WHERE conversation_id = ?1 AND status = ?2), \
         facts AS (SELECT \
           EXISTS (SELECT 1 FROM run) AS running, \
           EXISTS (SELECT 1 FROM approvals WHERE conversation_id = ?1 AND status = 'pending' \
                   AND local_only = 0 AND turn_id IN run) AS shared, \
           EXISTS (SELECT 1 FROM approvals WHERE conversation_id = ?1 AND status = 'pending' \
                   AND local_only = 1 AND turn_id IN run) AS local, \
           EXISTS (SELECT 1 FROM waits WHERE conversation_id = ?1 AND kind = ?3 \
                   AND turn_id IN run) AS input, \
           EXISTS (SELECT 1 FROM waits WHERE conversation_id = ?1 AND kind = ?4 \
                   AND turn_id IN run) AS question, \
           EXISTS (SELECT 1 FROM waits WHERE conversation_id = ?1 AND kind = ?5 \
                   AND turn_id IN run) AS surface, \
           (SELECT status FROM turns WHERE conversation_id = ?1 AND status IN (?6, ?7, ?8, ?9) \
            ORDER BY queued_seq DESC LIMIT 1) AS last_ended) \
         UPDATE conversations SET (status, attention) = (SELECT \
           CASE WHEN shared OR local OR surface THEN ?10 WHEN running THEN ?11 ELSE ?12 END, \
           CASE WHEN question THEN ?13 \
                WHEN (local OR input) AND NOT shared AND NOT surface THEN ?14 \
                WHEN NOT running AND last_ended = ?7 THEN ?15 END \
           FROM facts) \
         WHERE id = ?1",
        params![
            conversation_id.to_string(),
            TurnStatus::Running.as_str(),
            waits::INPUT,
            waits::QUESTION,
            waits::SURFACE,
            TurnStatus::Completed.as_str(),
            TurnStatus::Failed.as_str(),
            TurnStatus::Interrupted.as_str(),
            TurnStatus::Cancelled.as_str(),
            sql::wire_name(&ConversationStatus::AwaitingApproval, "conversation status")?,
            sql::wire_name(&ConversationStatus::Running, "conversation status")?,
            sql::wire_name(&ConversationStatus::Idle, "conversation status")?,
            Attention::Answer.as_str(),
            Attention::Terminal.as_str(),
            Attention::Failed.as_str(),
        ],
    )?;
    Ok(())
}

/// Empties both tables before a rebuild; turns first, for the foreign key.
pub(crate) fn clear(conn: &Connection) -> Result<(), StoreError> {
    conn.execute_batch("DELETE FROM turns; DELETE FROM conversations;")?;
    Ok(())
}

/// A title from a prompt: its first line that is not blank, trimmed, shortened to 80
/// characters. `None` for a blank prompt.
pub(crate) fn title_from(prompt: &str) -> Option<String> {
    let line = prompt.lines().map(str::trim).find(|line| !line.is_empty())?;
    if line.chars().count() <= TITLE_CHARS {
        return Some(line.to_owned());
    }
    let mut title: String = line.chars().take(TITLE_CHARS - 3).collect();
    title.truncate(title.trim_end().len());
    title.push_str("...");
    Some(title)
}

/// Up to `limit` conversations, the most recently updated first, that were last
/// updated before the event `before` (all of them when `before` is `None`). The
/// `last_seq` of the last summary is the `before` of the next page.
pub fn list(
    conn: &Connection,
    before: Option<Seq>,
    limit: u32,
) -> Result<Vec<ConversationSummary>, StoreError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SUMMARY_COLUMNS} FROM conversations \
         WHERE last_seq < ?1 ORDER BY last_seq DESC LIMIT ?2"
    ))?;
    let raw = stmt
        .query_map(params![before.map_or(i64::MAX, sql::seq), limit], RawSummary::from_row)?
        .collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawSummary::decode).collect()
}

/// One conversation, as a list shows it.
pub fn get(
    conn: &Connection,
    conversation_id: ConversationId,
) -> Result<Option<ConversationSummary>, StoreError> {
    conn.query_row(
        &format!("SELECT {SUMMARY_COLUMNS} FROM conversations WHERE id = ?1"),
        [conversation_id.to_string()],
        RawSummary::from_row,
    )
    .optional()?
    .map(RawSummary::decode)
    .transpose()
}

/// Every turn of a conversation, oldest first.
pub fn turns(conn: &Connection, conversation_id: ConversationId) -> Result<Vec<Turn>, StoreError> {
    query_turns(
        conn,
        "SELECT id, conversation_id, command_id, prompt, status, queued_seq, started_at, ended_at, \
         last_seq, wake FROM turns WHERE conversation_id = ?1 ORDER BY queued_seq",
        params![conversation_id.to_string()],
    )
}

/// The latest start of a turn of `conversation_id` that was queued before `turn_id`:
/// since when a job counts for the facts of a call of `turn_id`. One scalar query, so
/// a conversation of many turns reads no prompt. `None` when no earlier turn started,
/// and when `turn_id` is not a turn of the conversation, so every job counts.
pub fn previous_turn_start(
    conn: &Connection,
    conversation_id: ConversationId,
    turn_id: TurnId,
) -> Result<Option<Timestamp>, StoreError> {
    let started: Option<i64> = conn.query_row(
        "SELECT MAX(started_at) FROM turns WHERE conversation_id = ?1 AND queued_seq < \
         (SELECT queued_seq FROM turns WHERE id = ?2 AND conversation_id = ?1)",
        params![conversation_id.to_string(), turn_id.to_string()],
        |row| row.get(0),
    )?;
    started.map(|value| sql::to_timestamp(value, TURNS, "started_at")).transpose()
}

/// One turn, with the conversation it belongs to.
pub fn turn(conn: &Connection, turn_id: TurnId) -> Result<Option<Turn>, StoreError> {
    let mut found = query_turns(
        conn,
        "SELECT id, conversation_id, command_id, prompt, status, queued_seq, started_at, ended_at, \
         last_seq, wake FROM turns WHERE id = ?1",
        params![turn_id.to_string()],
    )?;
    Ok(found.pop())
}

/// Every turn that has not finished (queued, held or running), across conversations,
/// oldest first: what the reconciliation after a restart looks at.
pub fn unfinished_turns(conn: &Connection) -> Result<Vec<Turn>, StoreError> {
    query_turns(
        conn,
        "SELECT id, conversation_id, command_id, prompt, status, queued_seq, started_at, ended_at, \
         last_seq, wake FROM turns WHERE status IN (?1, ?2, ?3) ORDER BY queued_seq",
        params![
            TurnStatus::Queued.as_str(),
            TurnStatus::Held.as_str(),
            TurnStatus::Running.as_str()
        ],
    )
}

fn query_turns(
    conn: &Connection,
    statement: &str,
    params: impl rusqlite::Params,
) -> Result<Vec<Turn>, StoreError> {
    let mut stmt = conn.prepare(statement)?;
    let raw = stmt.query_map(params, RawTurn::from_row)?.collect::<Result<Vec<_>, _>>()?;
    raw.into_iter().map(RawTurn::decode).collect()
}

/// The columns of a [`ConversationSummary`], in the order that [`RawSummary::from_row`]
/// reads them. A macro, so that [`RECENT_SELECT`] can join it at compile time.
macro_rules! summary_columns {
    () => {
        "id, title, status, created_at, updated_at, last_seq, cwd, scope, tty, attention"
    };
}

/// The columns of every read of a [`ConversationSummary`].
const SUMMARY_COLUMNS: &str = summary_columns!();

/// How many columns [`SUMMARY_COLUMNS`] names: a read that adds a column after them
/// reads it at this index.
const SUMMARY_COUNT: usize = {
    let (bytes, mut index, mut commas) = (SUMMARY_COLUMNS.as_bytes(), 0, 0);
    while index < bytes.len() {
        if bytes[index] == b',' {
            commas += 1;
        }
        index += 1;
    }
    commas + 1
};

/// The select of a [`RawRecent`]: the summary and the `route` column.
const RECENT_SELECT: &str = concat!("SELECT ", summary_columns!(), ", route FROM conversations");

struct RawSummary {
    id: String,
    title: Option<String>,
    status: String,
    created_at: i64,
    updated_at: i64,
    last_seq: i64,
    cwd: Option<String>,
    scope: Option<String>,
    tty: Option<String>,
    attention: Option<String>,
}

impl RawSummary {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(RawSummary {
            id: row.get(0)?,
            title: row.get(1)?,
            status: row.get(2)?,
            created_at: row.get(3)?,
            updated_at: row.get(4)?,
            last_seq: row.get(5)?,
            cwd: row.get(6)?,
            scope: row.get(7)?,
            tty: row.get(8)?,
            attention: row.get(9)?,
        })
    }

    fn decode(self) -> Result<ConversationSummary, StoreError> {
        Ok(ConversationSummary {
            id: sql::parse(&self.id, CONVERSATIONS, "id")?,
            title: self.title,
            status: sql::from_wire(&self.status, CONVERSATIONS, "status")?,
            attention: self
                .attention
                .map(|text| sql::from_wire(&text, CONVERSATIONS, "attention"))
                .transpose()?,
            created_at: sql::to_timestamp(self.created_at, CONVERSATIONS, "created_at")?,
            updated_at: sql::to_timestamp(self.updated_at, CONVERSATIONS, "updated_at")?,
            last_seq: sql::to_seq(self.last_seq, CONVERSATIONS, "last_seq")?,
            cwd: self.cwd.map(PathBuf::from),
            scope: self
                .scope
                .map(|text| sql::from_json::<Scope>(&text, CONVERSATIONS, "scope"))
                .transpose()?,
            tty: self.tty,
        })
    }
}

struct RawTurn {
    id: String,
    conversation_id: String,
    command_id: Option<String>,
    prompt: String,
    status: String,
    queued_seq: i64,
    started_at: Option<i64>,
    ended_at: Option<i64>,
    last_seq: i64,
    wake: i64,
}

impl RawTurn {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(RawTurn {
            id: row.get(0)?,
            conversation_id: row.get(1)?,
            command_id: row.get(2)?,
            prompt: row.get(3)?,
            status: row.get(4)?,
            queued_seq: row.get(5)?,
            started_at: row.get(6)?,
            ended_at: row.get(7)?,
            last_seq: row.get(8)?,
            wake: row.get(9)?,
        })
    }

    fn decode(self) -> Result<Turn, StoreError> {
        Ok(Turn {
            id: sql::parse(&self.id, TURNS, "id")?,
            conversation_id: sql::parse(&self.conversation_id, TURNS, "conversation_id")?,
            command_id: self
                .command_id
                .map(|text| sql::parse(&text, TURNS, "command_id"))
                .transpose()?,
            prompt: self.prompt,
            status: TurnStatus::from_column(&self.status)?,
            queued_seq: sql::to_seq(self.queued_seq, TURNS, "queued_seq")?,
            started_at: self
                .started_at
                .map(|value| sql::to_timestamp(value, TURNS, "started_at"))
                .transpose()?,
            ended_at: self
                .ended_at
                .map(|value| sql::to_timestamp(value, TURNS, "ended_at"))
                .transpose()?,
            last_seq: sql::to_seq(self.last_seq, TURNS, "last_seq")?,
            wake: self.wake != 0,
        })
    }
}

#[cfg(test)]
mod tests;
