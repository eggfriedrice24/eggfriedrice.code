//! The work that [`link_names`] does once for each call: the names of the needs behind
//! links. It gives the same answers as the function of v0.0.4 that scanned a list for
//! each item (kept here as the reference).

use std::path::PathBuf;

use proptest::prelude::*;

use super::super::{ExitNeed, link_names};
use crate::CallFacts;
use efr_protocol::{ExitKind, ExitSource};

/// `link_names` as v0.0.4 wrote it: the links and the needs scanned for each need.
fn listed_link_names(mut needs: Vec<ExitNeed>, facts: Option<&CallFacts>) -> Vec<ExitNeed> {
    let Some(facts) = facts.filter(|facts| !facts.links.is_empty()) else {
        return needs;
    };
    let mut added: Vec<(usize, Vec<String>)> = Vec::new();
    for (at, need) in needs.iter().enumerate() {
        let Some(target) = &need.target else { continue };
        for (link, _) in facts.links.iter().filter(|(_, real)| real == target) {
            let names = needs
                .iter()
                .filter(|other| other.target.as_ref() == Some(link))
                .flat_map(|other| other.names.iter().cloned());
            added.push((at, names.collect()));
        }
    }
    for (at, names) in added {
        let need = &mut needs[at];
        for name in names {
            if !need.names.contains(&name) {
                need.names.push(name);
            }
        }
    }
    needs
}

/// The paths of [`link_needs`] and of its links.
const LINK_PATHS: [&str; 4] = ["/home/u/.zshrc", "/home/u/d/.zshrc", "/home/u/d/x", "/etc/x"];

/// Random needs whose targets are [`LINK_PATHS`] or none, with repeated names.
fn link_needs() -> impl Strategy<Value = Vec<ExitNeed>> {
    let kinds = [ExitKind::Write, ExitKind::Persistence, ExitKind::Config];
    let names = ["zshrc", "my zshrc", "x", "d"];
    let need = (
        0..kinds.len(),
        prop::option::of(0..LINK_PATHS.len()),
        prop::collection::vec(0..names.len(), 0..4),
    )
        .prop_map(move |(kind, target, named)| {
            let mut need = ExitNeed::new(kinds[kind], "write_file", ExitSource::Predicted);
            need.target = target.map(|at| PathBuf::from(LINK_PATHS[at]));
            need.names = named.into_iter().map(|at| names[at].to_owned()).collect();
            need
        });
    prop::collection::vec(need, 0..12)
}

/// Random links between [`LINK_PATHS`], with repeats.
fn links() -> impl Strategy<Value = Vec<(PathBuf, PathBuf)>> {
    let link = (0..LINK_PATHS.len(), 0..LINK_PATHS.len()).prop_map(|(link, real)| {
        (PathBuf::from(LINK_PATHS[link]), PathBuf::from(LINK_PATHS[real]))
    });
    prop::collection::vec(link, 0..10)
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2048))]

    /// Each need gets the names of the same links in the same order.
    #[test]
    fn link_names_are_the_listed_ones(needs in link_needs(), links in links()) {
        let facts = CallFacts { links, ..CallFacts::default() };
        prop_assert_eq!(
            link_names(needs.clone(), Some(&facts)),
            listed_link_names(needs.clone(), Some(&facts))
        );
        prop_assert_eq!(link_names(needs.clone(), None), listed_link_names(needs, None));
    }
}
