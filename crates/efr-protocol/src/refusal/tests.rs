use pretty_assertions::assert_eq;
use rstest::rstest;
use serde_json::json;

use super::{DeleteForm, ONE_COMMAND_SHORT, RefusalKind};

fn delete(tree: &str, why: &str, groups: Vec<Vec<&str>>) -> RefusalKind {
    RefusalKind::Delete {
        tree: tree.to_owned(),
        why: why.to_owned(),
        if_empty: groups
            .into_iter()
            .map(|group| group.into_iter().map(str::to_owned).collect())
            .collect(),
    }
}

#[rstest]
#[case::one_name(vec![vec!["$BUILD"]], "deletes / if $BUILD is empty")]
#[case::one_word_with_two_names(
    vec![vec!["$ROOT", "$NAME"]],
    "deletes / if $ROOT and $NAME are empty",
)]
#[case::two_words(vec![vec!["$OUT"], vec!["$CACHE"]], "deletes / if $OUT or $CACHE is empty")]
#[case::three_words(
    vec![vec!["$A"], vec!["$B"], vec!["$C"]],
    "deletes / if $A, $B or $C is empty",
)]
#[case::a_substitution(
    vec![vec!["$(git rev-parse …)"]],
    "deletes / if $(git rev-parse …) is empty",
)]
#[case::mixed_groups(
    vec![vec!["$A", "$B"], vec!["$C"]],
    "deletes / if $A and $B are empty, or if $C is empty",
)]
fn the_whole_words_name_every_group(#[case] groups: Vec<Vec<&str>>, #[case] want: &str) {
    let kind = delete("/", "the root directory", groups);
    assert_eq!(kind.delete_words(DeleteForm::Whole).as_deref(), Some(want));
}

#[test]
fn the_row_of_mixed_groups_names_the_first_group_only() {
    let kind = delete("/", "the root directory", vec![vec!["$A", "$B"], vec!["$C"]]);
    let first = "deletes / if $A and $B are empty";
    assert_eq!(kind.delete_words(DeleteForm::FirstGroup).as_deref(), Some(first));
    assert_eq!(kind.delete_words(DeleteForm::NoParenthesis).as_deref(), Some(first));
    assert_eq!(kind.delete_words(DeleteForm::IfEmpty).as_deref(), Some("deletes / if empty"));
}

#[test]
fn a_delete_with_no_names_drops_its_parenthesis_last() {
    let kind = delete("~", "your home directory", Vec::new());
    let whole = "deletes ~ (your home directory)";
    assert_eq!(kind.delete_words(DeleteForm::Whole).as_deref(), Some(whole));
    assert_eq!(kind.delete_words(DeleteForm::FirstGroup).as_deref(), Some(whole));
    assert_eq!(kind.delete_words(DeleteForm::NoParenthesis).as_deref(), Some("deletes ~"));
    assert_eq!(kind.delete_words(DeleteForm::IfEmpty).as_deref(), Some("deletes ~"));
}

#[test]
fn each_form_is_no_longer_than_the_one_before() {
    for kind in [
        delete("~", "your home directory", Vec::new()),
        delete("/", "the root directory", vec![vec!["$A", "$B"], vec!["$C"]]),
        delete("~", "your home directory", vec![vec!["$OLD_CHECKOUT"]]),
    ] {
        let lengths: Vec<usize> = DeleteForm::ALL
            .iter()
            .map(|form| kind.delete_words(*form).map_or(0, |words| words.chars().count()))
            .collect();
        assert!(lengths.windows(2).all(|pair| pair[0] >= pair[1]), "{kind:?}: {lengths:?}");
    }
}

#[test]
fn only_a_delete_has_delete_words() {
    assert_eq!(RefusalKind::OneCommand.delete_words(DeleteForm::Whole), None);
    assert_eq!(RefusalKind::Unknown.delete_words(DeleteForm::Whole), None);
    assert_eq!(ONE_COMMAND_SHORT, "one command only");
}

#[test]
fn a_kind_that_this_build_does_not_know_reads_as_unknown() {
    let kind: RefusalKind = serde_json::from_value(json!({"kind": "too_loud", "db": 90})).unwrap();
    assert_eq!(kind, RefusalKind::Unknown);
}

#[test]
fn a_delete_with_no_names_leaves_the_member_out() {
    let kind = delete("~", "your home directory", Vec::new());
    assert_eq!(
        serde_json::to_value(&kind).unwrap(),
        json!({"kind": "delete", "tree": "~", "why": "your home directory"})
    );
}
