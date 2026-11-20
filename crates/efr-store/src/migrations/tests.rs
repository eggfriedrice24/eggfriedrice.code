use std::os::unix::fs::PermissionsExt as _;

use pretty_assertions::assert_eq;
use rusqlite::Connection;

use super::*;
use crate::db;

fn tables(conn: &Connection) -> Vec<String> {
    let mut stmt = conn
        .prepare(
            "SELECT name FROM sqlite_schema WHERE type = 'table' AND name NOT LIKE 'sqlite_%' \
             ORDER BY name",
        )
        .unwrap();
    stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect()
}

fn count(conn: &Connection, table: &str) -> i64 {
    conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}

#[test]
fn the_migrations_validate() {
    Migrations::new().validate().unwrap();
}

#[test]
fn every_file_in_the_directory_is_a_step_in_order() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/migrations");
    let mut names: Vec<String> = fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| name.ends_with(".sql"))
        .collect();
    names.sort();
    assert_eq!(names.len(), STEPS.len());
    for (index, name) in names.iter().enumerate() {
        let (number, noun) = name.trim_end_matches(".sql").split_once('_').unwrap();
        assert_eq!(number, format!("{:04}", index + 1), "{name} is out of sequence");
        assert!(
            noun.chars().all(|c| c.is_ascii_lowercase() || c == '_'),
            "{name} breaks the NNNN_<noun>.sql rule"
        );
    }
}

#[test]
fn a_new_database_migrates_to_the_latest_version_without_a_backup() {
    let mut conn = db::open_in_memory().unwrap();
    let report = Migrations::new().migrate(&mut conn, None).unwrap();
    assert_eq!(report, MigrationReport::new(0, 16, None, false));
    assert!(report.applied());
    assert_eq!(Migrations::version(&conn).unwrap(), 16);
    assert_eq!(
        tables(&conn),
        [
            "approvals",
            "attachments",
            "compactions",
            "conversation_deletes",
            "conversations",
            "device_push",
            "devices",
            "events",
            "job_notices",
            "jobs",
            "outbox",
            "receipts",
            "recording_segments",
            "search_docs",
            "search_fts",
            "search_fts_config",
            "search_fts_data",
            "search_fts_docsize",
            "search_fts_idx",
            "search_state",
            "search_titles",
            "shells",
            "turn_messages",
            "turns",
            "waits",
        ]
    );
}

#[test]
fn migrating_twice_does_nothing_the_second_time() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();
    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();
    assert_eq!(report, MigrationReport::new(16, 16, None, false));
    assert!(!report.applied());
    assert!(!backups.exists(), "a new database needs no backup");
}

#[test]
fn an_existing_database_is_backed_up_before_it_migrates() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 2).unwrap();
    conn.execute_batch(
        "INSERT INTO events (seq, kind, payload, created_at) \
         VALUES (1, 'login_completed', '{\"kind\":\"login_completed\",\"provider\":\"openai\"}', 0)",
    )
    .unwrap();

    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

    let backup = backups.join("efr.sqlite.2");
    assert_eq!(report, MigrationReport::new(2, 16, Some(backup.clone()), true));
    assert_eq!(Migrations::version(&conn).unwrap(), 16);
    let mode = fs::metadata(&backup).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
    let dir_mode = fs::metadata(&backups).unwrap().permissions().mode() & 0o777;
    assert_eq!(dir_mode, 0o700);
    let copy = db::open(&backup).unwrap();
    assert_eq!(Migrations::version(&copy).unwrap(), 2);
    assert_eq!(count(&copy, "events"), 1);
    assert!(!tables(&copy).contains(&"receipts".to_owned()));
}

#[test]
fn a_leftover_temporary_backup_and_an_older_copy_are_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir(&backups).unwrap();
    fs::write(backups.join(".efr.sqlite.1.tmp"), b"half a copy").unwrap();
    fs::write(backups.join("efr.sqlite.1"), b"an older copy").unwrap();
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 1).unwrap();

    Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

    assert!(!backups.join(".efr.sqlite.1.tmp").exists());
    let copy = db::open(&backups.join("efr.sqlite.1")).unwrap();
    assert_eq!(Migrations::version(&copy).unwrap(), 1);
}

#[test]
fn only_the_newest_copies_stay_after_a_migration() {
    assert_eq!(KEPT_BACKUPS, 2);
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir(&backups).unwrap();
    for name in ["efr.sqlite.1", "efr.sqlite.3", "efr.sqlite.4", "efr.sqlite.x", "notes"] {
        fs::write(backups.join(name), b"an older copy").unwrap();
    }
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 5).unwrap();

    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

    // The new copy of version 5 and the newest one before it stay.
    let mut pruned = report.pruned.clone();
    pruned.sort();
    assert_eq!(pruned, [backups.join("efr.sqlite.1"), backups.join("efr.sqlite.3")]);
    assert_eq!(report.not_pruned, Vec::new());
    let mut left: Vec<String> = fs::read_dir(&backups)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    left.sort();
    assert_eq!(left, ["efr.sqlite.4", "efr.sqlite.5", "efr.sqlite.x", "notes"]);
}

#[test]
fn the_copy_just_taken_always_stays() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    fs::create_dir(&backups).unwrap();
    for name in ["efr.sqlite.8", "efr.sqlite.9"] {
        fs::write(backups.join(name), b"a copy of another database").unwrap();
    }
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 2).unwrap();

    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

    assert_eq!(report.pruned, [backups.join("efr.sqlite.8")]);
    assert!(backups.join("efr.sqlite.2").exists() && backups.join("efr.sqlite.9").exists());
}

#[test]
fn a_start_with_no_migration_prunes_too() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();
    fs::create_dir(&backups).unwrap();
    for version in [4, 7, 9] {
        fs::write(backups.join(format!("efr.sqlite.{version}")), b"a copy").unwrap();
    }

    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

    assert!(!report.applied());
    assert_eq!(report.pruned, [backups.join("efr.sqlite.4")]);
    assert!(backups.join("efr.sqlite.7").exists() && backups.join("efr.sqlite.9").exists());
}

/// A copy that the prune cannot remove keeps the kind of its error, so the log of efrd
/// says why it stays.
#[test]
fn a_copy_that_stays_names_why() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();
    fs::create_dir(&backups).unwrap();
    for version in [4, 7, 9] {
        fs::write(backups.join(format!("efr.sqlite.{version}")), b"a copy").unwrap();
    }
    fs::set_permissions(&backups, fs::Permissions::from_mode(0o500)).unwrap();

    let report = Migrations::new().migrate(&mut conn, Some(&backups));
    fs::set_permissions(&backups, fs::Permissions::from_mode(0o700)).unwrap();

    let report = report.unwrap();
    assert_eq!(report.pruned, Vec::<PathBuf>::new());
    assert_eq!(
        report.not_pruned,
        [(backups.join("efr.sqlite.4"), io::ErrorKind::PermissionDenied)]
    );
}

#[test]
fn an_in_memory_database_gets_no_backup() {
    let dir = tempfile::tempdir().unwrap();
    let backups = dir.path().join("backups");
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().steps.to_version(&mut conn, 1).unwrap();
    let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();
    assert_eq!(report.backup, None);
    assert!(!backups.exists());
}

#[test]
fn a_database_from_a_newer_build_is_refused() {
    let mut conn = db::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", 17).unwrap();
    let error = Migrations::new().migrate(&mut conn, None).unwrap_err();
    assert!(matches!(error, StoreError::SchemaTooNew { found: 17, supported: 16 }), "{error:?}");
}

static BROKEN: &[M<'static>] = &[
    M::up("CREATE TABLE first (x INTEGER);"),
    M::up("CREATE TABLE second (x INTEGER); THIS IS NOT SQL;"),
];

#[test]
fn a_failing_file_leaves_the_database_at_the_last_good_version() {
    let mut conn = db::open_in_memory().unwrap();
    let error = Migrations::from_steps(BROKEN, &[]).migrate(&mut conn, None).unwrap_err();
    assert!(matches!(error, StoreError::Migrate { .. }), "{error:?}");
    assert_eq!(Migrations::version(&conn).unwrap(), 1);
    assert_eq!(tables(&conn), ["first"]);
}

#[test]
fn events_cannot_be_changed_or_deleted() {
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    conn.execute_batch(
        "INSERT INTO events (seq, kind, payload, created_at) VALUES (1, 'x', '{}', 0)",
    )
    .unwrap();
    assert!(conn.execute("UPDATE events SET kind = 'y'", []).is_err());
    assert!(conn.execute("DELETE FROM events", []).is_err());
    assert_eq!(count(&conn, "events"), 1);
}

#[test]
fn payload_columns_must_hold_json() {
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    let result = conn.execute(
        "INSERT INTO events (seq, kind, payload, created_at) VALUES (1, 'x', 'not json', 0)",
        [],
    );
    assert!(result.is_err());
}

#[test]
fn migrating_an_existing_database_rebuilds_the_projections() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 1).unwrap();
    let id = crate::testing::conversation(1);
    conn.execute(
        "INSERT INTO events (seq, conversation_id, kind, payload, created_at) \
         VALUES (1, ?1, 'conversation_created', '{\"kind\":\"conversation_created\",\"origin\":\"cli\"}', 0)",
        [id.to_string()],
    )
    .unwrap();

    Migrations::new().migrate(&mut conn, None).unwrap();

    let summary = crate::conversations::get(&conn, id).unwrap().unwrap();
    assert_eq!(summary.last_seq.get(), 1);
}

#[test]
fn fts5_is_compiled_in() {
    let conn = db::open_in_memory().unwrap();
    let mut stmt = conn.prepare("PRAGMA compile_options").unwrap();
    let options: Vec<String> =
        stmt.query_map([], |row| row.get(0)).unwrap().map(Result::unwrap).collect();
    assert!(options.iter().any(|option| option == "ENABLE_FTS5"), "{options:?}");
    assert!(options.iter().any(|option| option == "ENABLE_DBSTAT_VTAB"), "{options:?}");
}

#[test]
fn a_new_database_starts_an_empty_search_index() {
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    let state: (i64, i64, i64) = conn
        .query_row("SELECT id, indexed_seq, redaction FROM search_state", [], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        })
        .unwrap();
    assert_eq!(state, (1, 0, 0));
    assert_eq!(count(&conn, "search_docs"), 0);
    assert_eq!(count(&conn, "search_titles"), 0);
    let index: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_schema WHERE type = 'index' \
             AND name = 'conversations_updated'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(index, 1);
    // The table of DQ5 (external content, two UNINDEXED columns, an INTEGER kind, the
    // prefix index) passes FTS5's own check, empty and with a row.
    integrity_check(&conn);
    fill_search_tables(&conn);
    integrity_check(&conn);
    let found: i64 = conn
        .query_row("SELECT rowid FROM search_fts WHERE search_fts MATCH 'rsy*'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(found, 1);
    let automerge: i64 = conn
        .query_row("SELECT v FROM search_fts_config WHERE k = 'automerge'", [], |row| row.get(0))
        .unwrap();
    assert_eq!(automerge, 8);
}

fn integrity_check(conn: &Connection) {
    conn.execute("INSERT INTO search_fts (search_fts) VALUES ('integrity-check')", []).unwrap();
}

/// Writes a doc, a title and a cursor to the search tables with plain SQL.
fn fill_search_tables(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO search_docs (seq, conversation_id, kind, text) VALUES (1, 'c', 0, 'rsync');
         INSERT INTO search_fts (rowid, text, conversation_id, kind) VALUES (1, 'rsync', 'c', 0);
         INSERT INTO search_titles (conversation_id, title, first_seq) VALUES ('c', 'rsync', 1);
         UPDATE search_state SET indexed_seq = 1, redaction = 1;",
    )
    .unwrap();
}

fn search_rows(conn: &Connection) -> Vec<Vec<String>> {
    ["search_docs", "search_titles", "search_state"]
        .iter()
        .map(|table| crate::testing::dump(conn, table))
        .collect()
}

#[test]
fn projection_rebuild_keeps_the_search_tables() {
    let mut conn = db::open_in_memory().unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    fill_search_tables(&conn);
    let before = search_rows(&conn);

    let tx = conn.transaction().unwrap();
    projection::rebuild(&tx).unwrap();
    tx.commit().unwrap();

    assert_eq!(search_rows(&conn), before);
    integrity_check(&conn);
}

#[test]
fn a_later_migration_keeps_the_search_tables() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().migrate(&mut conn, None).unwrap();
    fill_search_tables(&conn);
    let before = search_rows(&conn);
    // A later step that rebuilds the projections, as a future migration may.
    let steps: Vec<M<'static>> =
        STEPS.iter().cloned().chain([M::up("CREATE TABLE later (x INTEGER);")]).collect();
    let steps: &'static [M<'static>] = Box::leak(steps.into_boxed_slice());

    let report = Migrations::from_steps(steps, REBUILDS).migrate(&mut conn, None).unwrap();

    assert_eq!((report.from, report.to, report.rebuilt), (16, 17, true));
    assert_eq!(search_rows(&conn), before);
    integrity_check(&conn);
}

/// The migrations of this build up to `version`, for a test of a step that a later
/// step that rebuilds must not hide.
fn up_to(version: usize) -> Migrations {
    Migrations::from_steps(&STEPS[..version], &REBUILDS[..version])
}

/// A database at `version` whose log holds a `conversation_created` that no projection
/// shows yet, so only a rebuild makes its row.
fn database_with_an_unprojected_event(dir: &Path, version: usize) -> Connection {
    let mut conn = db::open(&dir.join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, version).unwrap();
    let envelope = efr_protocol::EventEnvelope {
        seq: efr_protocol::Seq::new(1),
        conversation_id: Some(crate::testing::conversation(1)),
        at: crate::sql::truncate_to_micros(crate::testing::start()),
        event: crate::testing::created(Some("pts-1")),
    };
    crate::events::insert(&conn, &envelope).unwrap();
    conn
}

#[test]
fn a_start_that_stopped_before_the_rebuild_rebuilds_at_the_next_start() {
    let dir = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(dir.path(), 13);
    // The start marked the rebuild and ran step 14, then stopped before the rebuild.
    mark_rebuild(&conn, true).unwrap();
    Migrations::new().steps.to_version(&mut conn, 14).unwrap();
    assert_eq!(count(&conn, "conversations"), 0);

    let report = Migrations::new().migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (14, 16, true));
    assert_eq!(count(&conn, "conversations"), 1);
    assert!(!rebuild_pending(&conn).unwrap(), "the rebuild clears the mark");
    let again = Migrations::new().migrate(&mut conn, None).unwrap();
    assert!(!again.rebuilt, "one rebuild");

    // A migration that rebuilds leaves no mark behind.
    let from_13 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_13.path(), 13);
    let report = Migrations::new().migrate(&mut conn, None).unwrap();
    assert!(report.rebuilt);
    assert!(!rebuild_pending(&conn).unwrap());
}

#[test]
fn migration_9_needs_no_rebuild() {
    let from_8 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_8.path(), 8);
    let report = up_to(13).migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (8, 13, false));
    assert_eq!(count(&conn, "conversations"), 0);

    let from_7 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_7.path(), 7);
    let report = Migrations::new().migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (7, 16, true));
    assert_eq!(count(&conn, "conversations"), 1);
}

#[test]
fn migrations_15_and_16_add_their_tables_with_no_rebuild() {
    let from_14 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_14.path(), 14);
    let report = Migrations::new().migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (14, 16, false));
    assert_eq!(count(&conn, "conversations"), 0, "no rebuild replays the log");
    assert_eq!(count(&conn, "attachments"), 0);
    assert_eq!(count(&conn, "device_push"), 0);
    integrity_check(&conn);
}

#[test]
fn migration_10_needs_no_rebuild_and_keeps_the_log_append_only() {
    let id = crate::testing::conversation(1);
    let from_9 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_9.path(), 9);
    let report = up_to(13).migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (9, 13, false));
    assert_eq!(count(&conn, "conversations"), 0);

    // An event of a conversation without a tombstone stays.
    let refused = conn.execute("DELETE FROM events WHERE seq = 1", []);
    assert!(refused.is_err(), "{refused:?}");
    // With a tombstone after it, it may go; the tombstone event itself may not.
    conn.execute(
        "INSERT INTO conversation_deletes (conversation_id, seq, requested_at, parts) \
         VALUES (?1, 2, 0, '{}')",
        [id.to_string()],
    )
    .unwrap();
    conn.execute(
        "INSERT INTO events (seq, conversation_id, kind, payload, created_at) \
         VALUES (2, ?1, 'conversation_deleted', '{\"kind\":\"conversation_deleted\",\"origin\":\"cli\"}', 0)",
        [id.to_string()],
    )
    .unwrap();
    assert!(conn.execute("DELETE FROM events WHERE seq = 2", []).is_err());
    assert_eq!(conn.execute("DELETE FROM events WHERE seq = 1", []).unwrap(), 1);
    assert!(conn.execute("UPDATE events SET kind = 'x' WHERE seq = 2", []).is_err());
}

#[test]
fn migration_11_adds_an_empty_devices_table_and_needs_no_rebuild() {
    let from_10 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_10.path(), 10);
    let report = up_to(13).migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (10, 13, false));
    assert_eq!(count(&conn, "conversations"), 0);
    assert_eq!(crate::devices::list(&conn).unwrap(), []);
    integrity_check(&conn);
}

/// Writes the docs `zebrafish` (1) and `rsync` (2) to the search tables, then removes
/// doc 1 as the delete of a conversation does: with the FTS5 'delete' of its text.
fn delete_a_doc(conn: &Connection) {
    conn.execute_batch(
        "INSERT INTO search_docs (seq, conversation_id, kind, text) VALUES (1, 'c', 0, 'zebrafish');
         INSERT INTO search_fts (rowid, text, conversation_id, kind) VALUES (1, 'zebrafish', 'c', 0);
         INSERT INTO search_docs (seq, conversation_id, kind, text) VALUES (2, 'd', 0, 'rsync');
         INSERT INTO search_fts (rowid, text, conversation_id, kind) VALUES (2, 'rsync', 'd', 0);
         INSERT INTO search_fts (search_fts, rowid, text, conversation_id, kind) \
             VALUES ('delete', 1, 'zebrafish', 'c', 0);
         DELETE FROM search_docs WHERE seq = 1;",
    )
    .unwrap();
}

/// True when a segment of the index still holds the bytes of `word`.
fn segments_hold(conn: &Connection, word: &str) -> bool {
    conn.query_row(
        "SELECT COUNT(*) FROM search_fts_data WHERE instr(block, CAST(?1 AS BLOB)) > 0",
        [word],
        |row| row.get::<_, i64>(0),
    )
    .unwrap()
        > 0
}

/// Decision 5: after migration 12, a delete removes the tokens of a doc from the FTS5
/// segments at once. Before it, the segments keep them until a merge.
#[test]
fn migration_12_makes_a_delete_remove_the_tokens_of_the_index() {
    let mut before = db::open_in_memory().unwrap();
    Migrations::new().steps.to_version(&mut before, 11).unwrap();
    delete_a_doc(&before);
    assert!(segments_hold(&before, "zebrafish"), "the control: version 11 keeps the tokens");

    let from_11 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_11.path(), 11);
    let report = up_to(13).migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (11, 13, false));
    let option: i64 = conn
        .query_row("SELECT v FROM search_fts_config WHERE k = 'secure-delete'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(option, 1);
    delete_a_doc(&conn);
    assert!(!segments_hold(&conn, "zebrafish"));
    assert!(segments_hold(&conn, "rsync"));
    integrity_check(&conn);
    let found: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM search_fts WHERE search_fts MATCH 'zebrafish'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(found, 0);
}

/// The plan of the receipts delete of one step of a conversation delete.
fn receipts_plan(conn: &Connection) -> Vec<String> {
    let mut stmt =
        conn.prepare(&format!("EXPLAIN QUERY PLAN {}", crate::deletes::DELETE_RECEIPTS)).unwrap();
    let rows = stmt.query_map(["c", "1", "2"], |row| row.get::<_, String>(3)).unwrap();
    rows.collect::<Result<_, _>>().unwrap()
}

/// After migration 13, a step of a conversation delete finds the receipts of its events
/// through the index `receipts_seq`. Before it, each step read the whole table.
#[test]
fn migration_13_lets_a_delete_step_find_its_receipts_by_the_index() {
    let mut before = db::open_in_memory().unwrap();
    Migrations::new().steps.to_version(&mut before, 12).unwrap();
    let plan = receipts_plan(&before);
    assert!(plan.iter().any(|step| step == "SCAN receipts"), "the control: {plan:?}");

    let from_12 = tempfile::tempdir().unwrap();
    let mut conn = database_with_an_unprojected_event(from_12.path(), 12);
    let report = up_to(13).migrate(&mut conn, None).unwrap();
    assert_eq!((report.from, report.to, report.rebuilt), (12, 13, false));
    let plan = receipts_plan(&conn);
    assert!(plan.iter().all(|step| !step.starts_with("SCAN receipts")), "{plan:?}");
    assert!(plan.iter().any(|step| step.contains("INDEX receipts_seq")), "{plan:?}");
    integrity_check(&conn);
}

/// Migration 14 rebuilds the projections, so the old rows get `local_only` and
/// `attention` from the log, with no backfill in the file.
#[test]
fn migration_14_fills_local_only_and_attention_from_the_log() {
    use efr_protocol::{ApprovalDecision, Attention, ConversationStatus, Event, Origin};
    use pretty_assertions::assert_eq;

    use crate::testing;

    let dir = tempfile::tempdir().unwrap();
    let mut conn = db::open(&dir.path().join("efr.sqlite")).unwrap();
    Migrations::new().steps.to_version(&mut conn, 13).unwrap();
    let id = testing::conversation(1);
    let [_, failed, ..] = testing::turn_ends(1);
    let log = [
        testing::created(Some("pts-1")),
        testing::queued(1, "update the system"),
        testing::started(1, "/etc/nixos"),
        Event::ApprovalRequested {
            turn_id: testing::turn(1),
            call_id: testing::call(1),
            summary: "sudo nixos-rebuild switch".to_owned(),
            diff_preview: None,
            interactive: true,
            exit: None,
            expires_in_secs: None,
            local_only: true,
            reason: None,
        },
        Event::ApprovalResolved {
            turn_id: testing::turn(1),
            call_id: testing::call(1),
            decision: ApprovalDecision::Allow,
            origin: Origin::Shell,
        },
        failed,
    ];
    for (index, event) in log.into_iter().enumerate() {
        let envelope = efr_protocol::EventEnvelope {
            seq: efr_protocol::Seq::new(index as u64 + 1),
            conversation_id: Some(id),
            at: crate::sql::truncate_to_micros(testing::start()),
            event,
        };
        crate::events::insert(&conn, &envelope).unwrap();
    }

    let report = Migrations::new().migrate(&mut conn, None).unwrap();

    assert_eq!((report.from, report.to, report.rebuilt), (13, 16, true));
    let local_only: i64 = conn
        .query_row(
            "SELECT local_only FROM approvals WHERE call_id = ?1",
            [testing::call(1).to_string()],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(local_only, 1);
    let summary = crate::conversations::get(&conn, id).unwrap().unwrap();
    assert_eq!(
        (summary.status, summary.attention),
        (ConversationStatus::Idle, Some(Attention::Failed))
    );
    assert_eq!(count(&conn, "waits"), 0);
    integrity_check(&conn);
}

/// The checked-in databases, one per schema version: `fixtures/db/efr.sqlite.<n>`.
fn fixture_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures").join("db")
}

fn fixture_conversation() -> efr_protocol::ConversationId {
    crate::testing::conversation(1)
}

#[test]
fn every_fixture_database_migrates_to_the_latest_version() {
    let latest = Migrations::new().latest();
    let mut names: Vec<String> = fs::read_dir(fixture_dir())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort_by_key(|name| {
        name.rsplit('.').next().and_then(|version| version.parse::<u32>().ok()).unwrap_or(0)
    });
    // A new migration ships with a fixture at its version.
    let expected: Vec<String> =
        (1..=latest).map(|version| format!("efr.sqlite.{version}")).collect();
    assert_eq!(names, expected);

    for version in 1..=latest {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("efr.sqlite");
        fs::copy(fixture_dir().join(format!("efr.sqlite.{version}")), &path).unwrap();
        let backups = dir.path().join("backups");
        let mut conn = db::open(&path).unwrap();

        let report = Migrations::new().migrate(&mut conn, Some(&backups)).unwrap();

        assert_eq!((report.from, report.to), (version, latest), "efr.sqlite.{version}");
        assert_eq!(report.backup.is_some(), version < latest, "efr.sqlite.{version}");
        let log = crate::events::read_after(&conn, efr_protocol::Seq::ZERO, 100).unwrap();
        assert!(log.len() >= 6, "efr.sqlite.{version} lost events");
        let summary = crate::conversations::get(&conn, fixture_conversation()).unwrap().unwrap();
        assert_eq!(summary.title.as_deref(), Some("update the system"), "efr.sqlite.{version}");
        assert_eq!(summary.status, efr_protocol::ConversationStatus::Idle);
        assert_eq!(summary.attention, None, "efr.sqlite.{version}");
        if version >= 3 {
            let receipt = crate::receipts::lookup(&conn, crate::testing::command(1)).unwrap();
            assert!(receipt.is_some(), "efr.sqlite.{version} lost its receipt");
            assert!(!crate::outbox::open_items(&conn).unwrap().is_empty());
        }
        let saved = crate::turn_messages::of_conversation(&conn, fixture_conversation()).unwrap();
        assert_eq!(saved.len(), usize::from(version >= 5), "efr.sqlite.{version}");
        let compactions = crate::compactions::latest(&conn, fixture_conversation()).unwrap();
        assert_eq!(compactions.newest.is_some(), version >= 6, "efr.sqlite.{version}");
        let jobs = crate::jobs::of_conversation(&conn, fixture_conversation(), 10).unwrap();
        assert_eq!(jobs.len(), usize::from(version >= 7), "efr.sqlite.{version}");
        let turns = crate::conversations::turns(&conn, fixture_conversation()).unwrap();
        assert!(turns.iter().all(|turn| !turn.wake), "efr.sqlite.{version}");
        // The search index starts empty, and efrd fills it from the log.
        let cursor: i64 =
            conn.query_row("SELECT indexed_seq FROM search_state", [], |row| row.get(0)).unwrap();
        assert_eq!(cursor, 0, "efr.sqlite.{version}");
        let deletes = crate::deletes::pending(&conn).unwrap();
        assert_eq!(deletes.len(), usize::from(version >= 10), "efr.sqlite.{version}");
        let devices = crate::devices::list(&conn).unwrap();
        let active: Vec<bool> = devices.iter().map(crate::devices::Device::is_active).collect();
        let expected: &[bool] = if version >= 11 { &[true, false] } else { &[] };
        assert_eq!(active, expected, "efr.sqlite.{version}");
        integrity_check(&conn);
    }
}

/// The events every fixture holds: one finished turn and a login.
fn fixture_events() -> Vec<(Option<efr_protocol::ConversationId>, efr_protocol::Event)> {
    use efr_protocol::{Event, Usage};
    let id = Some(fixture_conversation());
    vec![
        (id, crate::testing::created(Some("pts-1"))),
        (id, crate::testing::queued(1, "update the system")),
        (id, crate::testing::started(1, "/etc/nixos")),
        (
            id,
            Event::AssistantMessageCompleted {
                turn_id: crate::testing::turn(1),
                index: 0,
                text: "Running nixos-rebuild switch.".to_owned(),
            },
        ),
        (
            id,
            Event::TurnCompleted {
                turn_id: crate::testing::turn(1),
                usage: Some(Usage::new(812, 64)),
                changes: None,
                context: None,
                stop: None,
                undo: None,
            },
        ),
        (None, Event::LoginCompleted { provider: "openai".to_owned() }),
    ]
}

/// Leaves the database as one small file: no write-ahead log, 1 KiB pages.
fn compact(conn: &Connection) {
    conn.pragma_update_and_check(None, "journal_mode", "DELETE", |_| Ok(())).unwrap();
    conn.pragma_update(None, "page_size", 1024).unwrap();
    conn.execute_batch("VACUUM").unwrap();
}

/// A database at an old `version`, written the way a build of that version would
/// have: events, the projections that existed, and receipts and outbox rows from
/// version 3.
fn write_old_fixture(path: &Path, version: u32) {
    let mut conn = db::open(path).unwrap();
    Migrations::new().steps.to_version(&mut conn, version as usize).unwrap();
    let start = crate::testing::start();
    for (index, (conversation_id, event)) in fixture_events().into_iter().enumerate() {
        let at = start.checked_add(jiff::SignedDuration::from_secs(index as i64)).unwrap();
        let envelope = efr_protocol::EventEnvelope {
            seq: efr_protocol::Seq::new(index as u64 + 1),
            conversation_id,
            at: crate::sql::truncate_to_micros(at),
            event,
        };
        crate::events::insert(&conn, &envelope).unwrap();
    }
    let id = fixture_conversation().to_string();
    let turn = crate::testing::turn(1).to_string();
    if version >= 2 {
        conn.execute(
            "INSERT INTO conversations (id, origin, title, status, tty, cwd, scope, created_at, \
             updated_at, last_seq) VALUES (?1, 'shell', 'update the system', 'idle', 'pts-1', \
             '/etc/nixos', '{\"kind\":\"path\",\"value\":\"/etc/nixos\"}', 0, 4, 5)",
            [&id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO turns (id, conversation_id, command_id, prompt, status, queued_seq, \
             started_at, ended_at, last_seq) VALUES (?1, ?2, ?3, 'update the system', \
             'completed', 2, 2, 4, 5)",
            [&turn, &id, &crate::testing::command(1).to_string()],
        )
        .unwrap();
    }
    if version >= 3 {
        conn.execute(
            "INSERT INTO receipts (command_id, method, outcome, result, seq, created_at) \
             VALUES (?1, 'prompt.send', 'accepted', '{\"queued\":false}', 2, 1)",
            [&crate::testing::command(1).to_string()],
        )
        .unwrap();
        conn.execute_batch(
            "INSERT INTO outbox (kind, payload, replay_safe, created_at, claimed_at) \
             VALUES ('notify.tty', '{\"tty\":\"pts-1\"}', 1, 1, 2);
             INSERT INTO outbox (kind, payload, replay_safe, created_at) \
             VALUES ('provider.turn', '{}', 0, 1);",
        )
        .unwrap();
    }
    compact(&conn);
}

/// A database at the latest version, written through the store itself.
async fn write_latest_fixture(path: &Path, recordings: &Path) {
    use efr_protocol::{ApprovalDecision, Event, Origin};
    use serde_json::json;

    use crate::outbox::NewOutboxItem;
    use crate::receipts::NewReceipt;
    use crate::{Batch, Store, StoreConfig};

    let clock = crate::testing::TestClock::new();
    let mut config = StoreConfig::in_data_dir(path.parent().unwrap());
    config.path = path.to_path_buf();
    config.backups = None;
    let store = Store::open(config, clock.clone()).await.unwrap();
    let id = fixture_conversation();
    let mut events = fixture_events().into_iter();
    let mut first = Batch::new();
    for (conversation_id, event) in events.by_ref().take(2) {
        first = first.event(conversation_id.unwrap(), event);
    }
    let first = first
        .event(
            id,
            Event::ShellStarted {
                pty_id: crate::testing::pty(1),
                cwd: "/etc/nixos".into(),
                pid: Some(4242),
            },
        )
        .receipt(NewReceipt::accepted(
            crate::testing::command(1),
            "prompt.send",
            json!({ "queued": false }),
        ))
        .enqueue(NewOutboxItem::replay_safe("notify.tty", json!({ "tty": "pts-1" })))
        .enqueue(NewOutboxItem::process_bound("provider.turn", json!({})));
    store.writer().append(first).await.unwrap();
    let approval = [
        Event::ApprovalRequested {
            turn_id: crate::testing::turn(1),
            call_id: crate::testing::call(1),
            summary: "nixos-rebuild switch".to_owned(),
            diff_preview: None,
            interactive: false,
            exit: None,
            expires_in_secs: None,
            local_only: false,
            reason: None,
        },
        Event::ApprovalResolved {
            turn_id: crate::testing::turn(1),
            call_id: crate::testing::call(1),
            decision: ApprovalDecision::Allow,
            origin: Origin::Shell,
        },
    ];
    let mut rest = Batch::new();
    for (index, (conversation_id, event)) in events.enumerate() {
        rest = match conversation_id {
            Some(id) => rest.event(id, event),
            None => rest.global_event(event),
        };
        if index == 0 {
            for event in approval.clone() {
                rest = rest.event(id, event);
            }
        }
    }
    let messages = crate::turn_messages::NewTurnMessages::new(
        id,
        crate::testing::turn(1),
        "openai-subscription",
        "gpt-5.5",
        vec![
            json!({ "role": "user", "content": [{ "kind": "text", "text": "update the system" }] }),
            json!({
                "role": "assistant",
                "content": [{ "kind": "text", "text": "Running nixos-rebuild switch." }],
                "provider_raw": [{ "type": "reasoning", "encrypted_content": "opaque" }],
            }),
        ],
    );
    store.writer().append(rest.turn_messages(messages)).await.unwrap();
    // NOTE: a pruning alone, so the saved messages of the turn stay.
    let pruned = crate::testing::compacted(1, 1, None, false);
    store.writer().append(Batch::new().event(id, pruned)).await.unwrap();
    let job = efr_protocol::JobInfo {
        id: efr_protocol::JobId::nth(1),
        conversation_id: id,
        turn_id: crate::testing::turn(1),
        call_id: crate::testing::call(2),
        command: "journalctl -f".to_owned(),
        launch: efr_protocol::Launch::contained(),
        state: efr_protocol::JobState::Running,
        started_at: crate::sql::truncate_to_micros(crate::testing::start()),
        ends_by: crate::sql::truncate_to_micros(crate::testing::start()),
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
    let job_started = Event::JobStarted {
        turn_id: job.turn_id,
        call_id: job.call_id,
        job,
        launcher_pid: 4343,
        launcher_start: 99,
    };
    let job_ended = Event::JobEnded {
        job_id: efr_protocol::JobId::nth(1),
        state: efr_protocol::JobState::Exited,
        exit_code: Some(0),
        stopped_by: None,
        output_bytes: 12,
        ran_secs: 1,
        tail: "-- No entries --\n".to_owned(),
        matched: Vec::new(),
        matched_dropped: 0,
        surface_changes: Vec::new(),
        quarantined: false,
        survivors: Vec::new(),
        launcher_lost: false,
        output_truncated: false,
        blocked: Vec::new(),
        blocked_more: 0,
        bus_refused: Vec::new(),
        bus_refused_more: 0,
        no_route: 0,
    };
    store.writer().append(Batch::new().event(id, job_started).event(id, job_ended)).await.unwrap();
    // NOTE: a second conversation whose delete stopped after its tombstone, from version
    // 10 on: a later build must still finish it.
    let gone = crate::testing::conversation(2);
    let deleted = Batch::new()
        .event(gone, crate::testing::created(Some("pts-2")))
        .event(gone, crate::testing::queued(2, "a deleted prompt"))
        .event(gone, Event::ConversationDeleted { origin: Origin::Cli });
    store.writer().append(deleted).await.unwrap();
    // NOTE: from version 11 on, an active phone that a connection saw and a revoked one.
    store.writer().device_insert(crate::testing::phone(1)).await.unwrap();
    store.writer().device_touch(crate::testing::device(1)).await.unwrap();
    store.writer().device_insert(crate::testing::phone(2)).await.unwrap();
    store.writer().device_revoke(crate::testing::device(2)).await.unwrap();
    let recordings = crate::recording::Recordings::new(
        recordings,
        store.writer().clone(),
        store.readers().clone(),
        clock,
    );
    let mut recorder = recordings.start(crate::testing::pty(1)).await.unwrap();
    recorder.append(b"$ nixos-rebuild switch\r\n").await.unwrap();
    recorder.close().await.unwrap();
    drop(recordings);
    store.close().await;
    compact(&db::open(path).unwrap());
}

/// Writes `fixtures/db/`. Run it only to add the fixture of a new version:
/// `cargo nextest run -p efr-store --run-ignored only write_fixture_databases`.
/// A fixture of a shipped version is never rewritten.
#[tokio::test]
#[ignore = "writes fixtures/db; run by hand when a migration is added"]
async fn write_fixture_databases() {
    let latest = Migrations::new().latest();
    fs::create_dir_all(fixture_dir()).unwrap();
    for version in 1..=latest {
        let target = fixture_dir().join(format!("efr.sqlite.{version}"));
        if target.exists() {
            continue;
        }
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("efr.sqlite");
        if version == latest {
            write_latest_fixture(&path, &dir.path().join("recordings")).await;
        } else {
            write_old_fixture(&path, version);
        }
        fs::copy(&path, &target).unwrap();
    }
}

#[test]
fn migration_0008_rebuilds_the_route_columns() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("efr.sqlite");
    let mut conn = db::open(&path).unwrap();
    Migrations::new().steps.to_version(&mut conn, 7).unwrap();
    let id = crate::testing::conversation(1);
    let project: efr_protocol::ProjectId = "00000009-0000-7000-8000-000000000001".parse().unwrap();
    let mut context = efr_protocol::ShellContext::new("/srv/app");
    context.tty = Some("pts-1".to_owned());
    context.shell_pid = Some(4242);
    let queued = efr_protocol::Event::PromptQueued {
        turn_id: crate::testing::turn(1),
        command_id: crate::testing::command(1),
        text: "fix it".to_owned(),
        origin: efr_protocol::Origin::Shell,
        context: Some(context),
        settings: efr_protocol::TurnSettings::default(),
        steers: Vec::new(),
        attachments: Vec::new(),
    };
    let old = [
        crate::testing::created(Some("pts-1")),
        queued,
        efr_protocol::Event::TurnStarted {
            turn_id: crate::testing::turn(1),
            cwd: "/srv/app".into(),
            scope: efr_protocol::Scope::Project(project),
            settings: None,
            unread_attachments: Vec::new(),
        },
    ];
    for (index, event) in old.into_iter().enumerate() {
        let envelope = efr_protocol::EventEnvelope {
            seq: efr_protocol::Seq::new(index as u64 + 1),
            conversation_id: Some(id),
            at: crate::sql::truncate_to_micros(crate::testing::start()),
            event,
        };
        crate::events::insert(&conn, &envelope).unwrap();
    }

    let report = Migrations::new().migrate(&mut conn, None).unwrap();

    assert_eq!((report.from, report.to), (7, Migrations::new().latest()));
    let rows = crate::conversations::slots(&conn).unwrap();
    assert_eq!(
        rows,
        [crate::conversations::SlotRow {
            tty: "pts-1".to_owned(),
            route: efr_protocol::RouteScope::Project(project),
            conversation_id: id,
            shell_pid: Some(4242),
            routed_seq: efr_protocol::Seq::new(2),
        }]
    );
}
