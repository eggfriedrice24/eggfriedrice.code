use pretty_assertions::assert_eq;

use super::{CallProof, ChangeKind, FileChange, FileChanges, MAX_LISTED_FILES};

fn file(path: &str, added: u32, removed: u32) -> FileChange {
    FileChange {
        path: path.to_owned(),
        kind: ChangeKind::Modified,
        from: None,
        added,
        removed,
        binary: false,
        uncounted: false,
    }
}

#[test]
fn from_files_sorts_counts_and_cuts_the_list() {
    let mut files: Vec<FileChange> =
        (0..MAX_LISTED_FILES + 3).map(|n| file(&format!("f{n:03}"), 2, 1)).collect();
    files.reverse();
    let changes = FileChanges::from_files(files);
    assert_eq!(changes.files.len(), MAX_LISTED_FILES);
    assert_eq!(changes.files[0].path, "f000");
    assert_eq!(changes.more, 3);
    assert_eq!(changes.count(), MAX_LISTED_FILES as u64 + 3);
    assert_eq!((changes.added, changes.removed), (106, 53));
}

#[test]
fn an_empty_list_is_empty() {
    assert!(FileChanges::from_files(Vec::new()).is_empty());
    assert!(!FileChanges::from_files(vec![file("a", 0, 0)]).is_empty());
}

#[test]
fn with_files_adds_to_the_list_and_to_the_totals_of_the_files_left_out() {
    let roots: Vec<FileChange> =
        (0..MAX_LISTED_FILES + 2).map(|n| file(&format!("f{n:03}"), 2, 1)).collect();
    let home = FileChange { uncounted: true, ..file("~/.zshrc", 0, 0) };
    let joined = FileChanges::from_files(roots).with_files(vec![file("~/a.desktop", 6, 0), home]);
    assert_eq!(joined.count(), MAX_LISTED_FILES as u64 + 4);
    assert_eq!(joined.files.len(), MAX_LISTED_FILES);
    assert_eq!(joined.files[0].path, "f000");
    assert_eq!((joined.added, joined.removed), (2 * (MAX_LISTED_FILES as u32 + 2) + 6, 52));
    let alone = FileChanges::default().with_files(vec![file("~/a.desktop", 6, 0)]);
    assert_eq!((alone.count(), alone.added, alone.removed), (1, 6, 0));
}

#[test]
fn optional_members_are_left_out() {
    let json = serde_json::to_value(file("src/a.rs", 3, 1)).unwrap();
    assert_eq!(
        json,
        serde_json::json!({ "path": "src/a.rs", "kind": "modified", "added": 3, "removed": 1 })
    );
}

#[test]
fn each_proof_has_its_snake_case_name_and_a_new_one_reads_as_unknown() {
    for (proof, name) in [
        (CallProof::Unchanged, "unchanged"),
        (CallProof::Off, "off"),
        (CallProof::TooLarge, "too_large"),
        (CallProof::Failed, "failed"),
        (CallProof::RunsOn, "runs_on"),
        (CallProof::Uncovered, "uncovered"),
        (CallProof::GitChanged, "git_changed"),
    ] {
        assert_eq!(serde_json::to_value(proof).unwrap(), serde_json::json!(name));
        assert_eq!(serde_json::from_value::<CallProof>(serde_json::json!(name)).unwrap(), proof);
    }
    let later: CallProof = serde_json::from_value(serde_json::json!("a_later_proof")).unwrap();
    assert_eq!(later, CallProof::Unknown);
}
