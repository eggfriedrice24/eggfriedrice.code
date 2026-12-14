use std::path::{Path, PathBuf};

use efr_protocol::{DeleteForm, RefusalKind};
use pretty_assertions::assert_eq;

use super::{CriticalDelete, CriticalTarget, CriticalWhy};

const HOME: &str = "/home/u";

fn delete(path: &str, why: CriticalWhy) -> CriticalDelete {
    CriticalDelete {
        part: format!("rm -rf {path}"),
        target: CriticalTarget::Path { path: PathBuf::from(path), why },
        whole: true,
        resolved: false,
        empty: false,
        if_empty: Vec::new(),
    }
}

#[test]
fn a_critical_delete_names_its_target_below_home_with_a_tilde() {
    let home = Path::new(HOME);
    assert_eq!(delete(HOME, CriticalWhy::Home).describe(home), "~ (your home directory)");
    assert_eq!(delete("/", CriticalWhy::Root).describe(home), "/ (the root directory)");
    assert_eq!(
        delete("/home/u/p/app", CriticalWhy::ProjectRoot).describe(home),
        "~/p/app (a project)"
    );
    assert_eq!(delete("/etc", CriticalWhy::SystemDir).describe(home), "/etc (a system directory)");
    assert_eq!(
        delete("/home/user2", CriticalWhy::SystemDir).describe(home),
        "/home/user2 (a system directory)",
        "a path that only starts with the same letters is not below home"
    );
}

#[test]
fn an_unreadable_target_is_the_word_as_the_line_wrote_it() {
    let delete = CriticalDelete {
        part: "rm -rf \"$X\"/*".to_owned(),
        target: CriticalTarget::Unreadable { word: "\"$X\"/*".to_owned() },
        whole: true,
        resolved: false,
        empty: false,
        if_empty: Vec::new(),
    };
    assert_eq!(delete.describe(Path::new(HOME)), "\"$X\"/* (efr cannot read the target)");
    assert_eq!(delete.target.to_string(), "\"$X\"/* (efr cannot read the target)");
    let kind = RefusalKind::Delete {
        tree: "\"$X\"/*".to_owned(),
        why: "efr cannot read the target".to_owned(),
        if_empty: Vec::new(),
    };
    assert_eq!(delete.refusal_kind(Path::new(HOME)), kind);
}

/// The kind of a refusal has the parts of the text that the user reads: the tree with
/// `~`, why, and the names of the empty reading (efr's r017 slice 2 plan, D23).
#[test]
fn the_refusal_kind_of_a_delete_gives_the_text_that_the_user_reads() {
    let home = Path::new(HOME);
    let plain = delete(HOME, CriticalWhy::Home);
    let words = plain.refusal_kind(home).delete_words(DeleteForm::Whole);
    assert_eq!(words, Some(format!("deletes {}", plain.describe(home))));
    let named = CriticalDelete {
        empty: true,
        if_empty: vec![vec!["$SUB".to_owned()]],
        ..delete(HOME, CriticalWhy::Home)
    };
    let words = named.refusal_kind(home).delete_words(DeleteForm::Whole);
    assert_eq!(words.as_deref(), Some("deletes ~ if $SUB is empty"));
}
