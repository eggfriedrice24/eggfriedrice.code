use std::path::Path;

use efr_config::Settings;
use efr_conversation::{ToolOutcome, Toolbox as _};
use efr_protocol::{CallProof, ChangeKind, ConversationId, FileChange, FileChanges, TurnId};
use efr_snapshot::{HomeSide, ObjectId};
use pretty_assertions::assert_eq;
use serde_json::json;

use crate::tools::home_count::HomeChange;
use crate::tools::tests::{Kept, call_of, canonical_temp, home_write, kept};

/// A `write_file` of `content` to the home file `path` as call `n` of turn 2, with the
/// approved exit that copies it first.
async fn write(kept: &Kept, path: &Path, n: u128, content: &str) -> ToolOutcome {
    let mut write =
        call_of(2, n, "write_file", json!({"path": path, "content": content}), &kept.home);
    write.context = write.context.with_exits(vec![home_write(path)]);
    let mut sink = |_: &str, _: u64| {};
    kept.toolbox.invoke(write, &mut sink).await
}

/// A shell call `n` of turn 2 that writes `content` to the home file `path` as a
/// command does: no written diff of its own, the copies before and after it, and the
/// proof `proof` of its root snapshots.
async fn by_hand(
    kept: &Kept,
    path: &Path,
    n: u128,
    content: &[u8],
    proof: CallProof,
) -> ToolOutcome {
    let mut call = call_of(2, n, "shell", json!({"command": "true"}), &kept.home);
    call.context = call.context.with_exits(vec![home_write(path)]);
    let copying = kept.toolbox.copy_before(&call.context).await.unwrap().unwrap();
    std::fs::write(path, content).unwrap();
    let outcome = ToolOutcome::ok("").with_proof(Some(proof));
    kept.toolbox.finish_copy(&call.context, copying, outcome).await
}

async fn turn_changes(kept: &Kept) -> Option<FileChanges> {
    let id = |n: u128| uuid::Uuid::from_u128(n);
    kept.toolbox
        .turn_changes(ConversationId::from_uuid(id(1)), TurnId::from_uuid(id(2)))
        .await
        .changes
}

fn file(path: &str, kind: ChangeKind, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

#[tokio::test]
async fn a_call_counts_a_new_file_outside_the_roots_in_its_changes() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let desktop = kept.home.join(".local/share/applications/a.desktop");
    std::fs::create_dir_all(desktop.parent().unwrap()).unwrap();

    let outcome = by_hand(&kept, &desktop, 1, b"1\n2\n3\n4\n5\n6\n", CallProof::Uncovered).await;

    let changes = outcome.changes.unwrap();
    assert_eq!(
        changes.files,
        [file("~/.local/share/applications/a.desktop", ChangeKind::Added, 6, 0)]
    );
    assert_eq!((changes.added, changes.removed, changes.more), (6, 0, 0));
    assert_eq!(outcome.proof, None, "a call with changes proves nothing");
    let [backup] = outcome.backups.try_into().unwrap();
    assert_eq!(backup.path, desktop);
}

#[tokio::test]
async fn a_call_with_snapshots_off_keeps_its_proof_with_a_file_outside_the_roots() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "old\n").unwrap();

    let outcome = by_hand(&kept, &notes, 1, b"new\n", CallProof::Off).await;

    assert_eq!(outcome.changes.unwrap().files, [file("~/notes.md", ChangeKind::Modified, 1, 1)]);
    assert_eq!(outcome.proof, Some(CallProof::Off));
}

#[tokio::test]
async fn a_call_that_changes_no_file_outside_the_roots_keeps_its_proof_and_changes() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "same\n").unwrap();

    let outcome = by_hand(&kept, &notes, 1, b"same\n", CallProof::Unchanged).await;

    assert_eq!(outcome.changes, None);
    assert_eq!(outcome.proof, Some(CallProof::Unchanged));
    assert_eq!(turn_changes(&kept).await, None);
}

#[tokio::test]
async fn a_turn_counts_a_file_outside_the_roots_once_from_its_first_copy_to_its_last() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");

    let first = write(&kept, &notes, 1, "1\n2\n3\n4\n5\n6\n").await;
    let second = write(&kept, &notes, 2, "1\n2\n3\nfour\n5\n6\n").await;

    assert_eq!(first.changes.unwrap().files, [file("~/notes.md", ChangeKind::Added, 6, 0)]);
    assert_eq!(second.changes.unwrap().files, [file("~/notes.md", ChangeKind::Modified, 1, 1)]);
    let turn = turn_changes(&kept).await.unwrap();
    assert_eq!(turn.files, [file("~/notes.md", ChangeKind::Added, 6, 0)]);
    assert_eq!((turn.added, turn.removed), (6, 0));
}

#[tokio::test]
async fn a_turn_that_brings_a_file_outside_the_roots_back_lists_no_change() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let notes = kept.home.join("notes.md");
    std::fs::write(&notes, "old\n").unwrap();

    write(&kept, &notes, 1, "new\n").await;
    write(&kept, &notes, 2, "old\n").await;

    assert_eq!(turn_changes(&kept).await, None);
}

#[tokio::test]
async fn a_masked_file_outside_the_roots_counts_with_no_lines() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let masked = kept.home.join(".aws/config");
    std::fs::create_dir_all(masked.parent().unwrap()).unwrap();
    std::fs::write(&masked, "[default]\n").unwrap();

    let outcome =
        by_hand(&kept, &masked, 1, b"[default]\nregion = x\n", CallProof::Uncovered).await;

    let uncounted =
        FileChange { uncounted: true, ..file("~/.aws/config", ChangeKind::Modified, 0, 0) };
    assert_eq!(outcome.changes.unwrap().files, std::slice::from_ref(&uncounted));
    let turn = turn_changes(&kept).await.unwrap();
    assert_eq!(turn.files, [uncounted]);
    assert_eq!((turn.added, turn.removed), (0, 0));
}

#[tokio::test]
async fn a_binary_file_outside_the_roots_counts_with_no_lines() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let blob = kept.home.join("a.bin");
    std::fs::write(&blob, "a\0b").unwrap();

    let outcome = by_hand(&kept, &blob, 1, b"text\n", CallProof::Uncovered).await;

    let binary = FileChange { binary: true, ..file("~/a.bin", ChangeKind::Modified, 0, 0) };
    assert_eq!(outcome.changes.unwrap().files, std::slice::from_ref(&binary));
    assert_eq!(turn_changes(&kept).await.unwrap().files, [binary]);
}

#[tokio::test]
async fn a_file_outside_the_roots_over_the_count_limit_counts_with_no_lines() {
    let (_temp, root) = canonical_temp();
    let kept = kept(&root, Settings::default()).await;
    let big = kept.home.join("big.log");
    std::fs::write(&big, "x\n").unwrap();

    let content = "y\n".repeat(super::MAX_COUNTED_BYTES / 2 + 1);
    let outcome = by_hand(&kept, &big, 1, content.as_bytes(), CallProof::Uncovered).await;

    let uncounted = FileChange { uncounted: true, ..file("~/big.log", ChangeKind::Modified, 0, 0) };
    assert_eq!(outcome.changes.unwrap().files, [uncounted]);
}

#[test]
fn a_home_change_is_a_change_when_its_sides_differ_or_a_copy_misses_it() {
    let blob = |byte: u8| ObjectId::parse(&format!("{byte:02x}").repeat(20)).unwrap();
    let change =
        |before: HomeSide, after: HomeSide| HomeChange { path: "/home/u/a".into(), before, after };
    let file = |byte: u8, mode: u32| HomeSide::File { blob: blob(byte), mode: Some(mode) };

    assert!(!change(file(1, 0o644), file(1, 0o644)).changed());
    assert!(change(file(1, 0o644), file(2, 0o644)).changed());
    assert!(change(file(1, 0o644), file(1, 0o755)).changed(), "a mode is a change");
    assert!(!change(HomeSide::Missing, HomeSide::Missing).changed());
    assert!(change(HomeSide::Missing, file(1, 0o644)).changed());
    assert!(change(HomeSide::NotCovered, HomeSide::NotCovered).changed(), "nobody can tell");
}
