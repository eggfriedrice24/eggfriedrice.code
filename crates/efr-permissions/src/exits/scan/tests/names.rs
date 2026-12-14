//! The names of the expansions of a word ([`expansion_names`]): one for each
//! [`OPAQUE`] mark that the split gives the word, with the words of a refusal of the
//! delete guard (efr's r017 slice 2 plan, D23).

use pretty_assertions::assert_eq;
use proptest::prelude::*;
use rstest::rstest;

use super::super::{OPAQUE, expansion_names};
use super::scan;

#[rstest]
#[case::variable("$BUILD/", &["$BUILD"])]
#[case::quoted("\"$ROOT/$NAME\"/*", &["$ROOT", "$NAME"])]
#[case::braced("${OUT:-x}", &["$OUT"])]
#[case::braced_flags("${(e)x}", &["${…}"])]
#[case::special("$1/$?", &["$1", "$?"])]
#[case::substitution("\"$(git rev-parse --show-toplevel)\"/*", &["$(git rev-parse …)"])]
#[case::option_second("$(mktemp -d)", &["$(mktemp …)"])]
#[case::one_word("$(prefix)", &["$(prefix)"])]
#[case::backquotes("`dirname x`/", &["`dirname x`"])]
#[case::arithmetic("$((1 + 2))", &["$((…))"])]
#[case::process("<(ls a b)", &["<(ls a …)"])]
#[case::single_quotes("'$X'/$Y", &["$Y"])]
#[case::escaped("\\$X/$Y", &["$Y"])]
#[case::ansi_quote("$'a'/$Y", &["$Y"])]
#[case::single_quote_in_double("\"'$X'\"", &["$X"])]
#[case::none("~/x", &[])]
fn each_expansion_has_a_name(#[case] raw: &str, #[case] names: &[&str]) {
    assert_eq!(expansion_names(raw), names, "{raw:?}");
}

/// A random piece of one word: expansions, quotes and plain text.
fn piece() -> impl Strategy<Value = &'static str> {
    prop::sample::select(vec![
        "$X",
        "${a}",
        "${b:-c d}",
        "$(echo a b)",
        "$(ls)",
        "$((1+2))",
        "`pwd`",
        "$'a'",
        "$?",
        "$",
        "\"",
        "'",
        "\\$Y",
        "x",
        "/",
        "~",
        "*",
        "<(ls)",
    ])
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4096))]

    /// Each word that the split reads has a name for each of its marks, so the names of
    /// a refusal belong to the expansions that the empty reading emptied.
    #[test]
    fn each_mark_of_a_word_has_one_name(pieces in prop::collection::vec(piece(), 1..10)) {
        let line = format!("rm -rf {}", pieces.concat());
        for segment in scan(&line).iter().filter(|segment| !segment.too_deep) {
            for (word, raw) in segment.words.iter().zip(&segment.raw) {
                let marks = word.chars().filter(|c| *c == OPAQUE).count();
                prop_assert_eq!(expansion_names(raw).len(), marks, "{:?} in {:?}", raw, line);
            }
        }
    }
}
