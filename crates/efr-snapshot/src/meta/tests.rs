use std::collections::{BTreeMap, BTreeSet};

use pretty_assertions::assert_eq;

use super::{MAX_LEFT_OUT, MAX_TOUCHED, Meta};
use crate::capture::{LeftOut, LeftOutReason};

#[test]
fn a_line_of_an_older_commit_reads_with_defaults() {
    let text = "tree 1\n\nefr turn t pre\n\nefr-meta: {\"conversation\":\"c\",\"turn\":\"t\",\
        \"root\":\"/p\",\"shown\":\"\",\"head\":\"ref: refs/heads/main\",\"at\":\"x\",\
        \"hidden\":[\".env\"]}\n";
    let meta = Meta::of_commit(text);
    assert_eq!(meta.shown, "");
    assert_eq!(meta.hidden, [".env"]);
    assert_eq!(meta.phase, "");
    assert!(meta.left_out.is_empty() && meta.touched.is_empty() && !meta.failed);
    assert_eq!(Meta::of_commit("no line here"), Meta::default());
}

#[test]
fn a_record_past_the_cap_keeps_the_first_paths_in_the_line_and_names_its_blob() {
    let paths: BTreeSet<String> = (0..=MAX_TOUCHED).map(|n| format!("f/{n:05}")).collect();
    let mixed: BTreeSet<String> = ["f/00001".to_owned()].into();
    let mut meta = Meta { touched_blob: Some("old".to_owned()), ..Meta::default() };
    assert!(meta.set_record(&paths, &mixed, false, None), "a new record needs its own blob");
    assert_eq!((meta.touched.len(), meta.touched_more), (MAX_TOUCHED, true));
    assert!(meta.mixed.is_empty(), "past the cap the blob holds the mixed paths");
    assert_eq!(meta.touched_blob, None);
    assert_eq!(meta.record_ref("refs/x/touched"), "");
    let known = Some("b10b".to_owned());
    assert!(!meta.set_record(&paths, &mixed, false, known.clone()), "the known blob serves");
    assert_eq!(meta.touched_blob, known);
    assert_eq!(meta.record_ref("refs/x/touched"), "update refs/x/touched b10b\n");
    assert_eq!(Meta::of_commit(&meta.message()), meta);
    let within: BTreeSet<String> = paths.into_iter().take(3).collect();
    assert!(!meta.set_record(&within, &mixed, false, known.clone()), "the line is the record");
    assert_eq!((meta.touched.len(), meta.touched_more), (3, false));
    assert_eq!(meta.mixed, ["f/00001"]);
    assert_eq!(meta.touched_blob, None);
    assert!(!meta.message().contains("touched_blob"), "a line within the cap names no blob");
    assert_eq!(Meta::of_commit(&meta.message()), meta);
    assert!(meta.set_record(&within, &mixed, true, None), "a cut record needs its blob");
    assert_eq!((meta.touched.len(), meta.touched_more), (3, true));
    assert!(meta.mixed.is_empty(), "the blob of a cut record holds the mixed paths");
    meta.set_record(&within, &BTreeSet::new(), false, None);
    assert!(!meta.message().contains("mixed"), "a record with no mixed path names none");
}

#[test]
fn a_line_reads_back_what_it_wrote_with_the_left_out_record_cut() {
    let mut meta = Meta { turn: "t".to_owned(), phase: "pre".to_owned(), ..Meta::default() };
    let many: Vec<LeftOut> = (0..MAX_LEFT_OUT + 5)
        .map(|n| LeftOut { path: format!("big/{n:05}"), reason: LeftOutReason::TooLarge })
        .collect();
    meta.set_left_out(&many);
    meta.set_modes(&BTreeMap::from([(".env".to_owned(), 0o600)]));
    let message = meta.message();
    assert!(message.starts_with("efr turn t pre\n\nefr-meta: {"), "{message}");
    assert!(message.contains("\"reason\":\"too_large\""), "{message}");
    let back = Meta::of_commit(&message);
    assert_eq!(back, meta);
    assert_eq!(back.left_out.len(), MAX_LEFT_OUT);
    assert_eq!(back.left_out_more, 5);
    assert_eq!(back.modes[".env"], 0o600);
}
