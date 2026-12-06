//! What efr must hold before a call so that `efr undo` can bring back what the call
//! writes (efr's auto spec 10.8, phase B): the copies of a home write.
//!
//! The engine only asks. The daemon answers each ask in [`CallFacts::covered`](crate::CallFacts::covered), and an
//! ask with no answer is never covered, so a lost fact keeps the question.

use std::path::Path;

use efr_protocol::ExitKind;

use super::{ExitNeed, Facts, WriteBind, existing_kind};
use crate::{AutoSupport, CoverAsk, TargetKind};

/// The asks that the daemon answers for a write of `path` outside the snapshot roots:
/// the file itself, the directory itself, and its parent directory, which a contained
/// call of full mode may get whole ([`WriteBind::Parent`]), and which efrd makes first
/// for a path of `needs.write` when it is missing ([`WriteBind::MakeFirstDir`]). The
/// facts come before the bind is known, so the request holds all three. The parent is
/// left out when it is the home directory, above it, or a dir that many programs share,
/// which no bind opens.
pub(super) fn write_asks(path: &Path, home: &Path) -> Vec<CoverAsk> {
    let mut asks = vec![CoverAsk::Home(path.to_path_buf()), CoverAsk::HomeDir(path.to_path_buf())];
    if let Some(parent) = path.parent()
        && !home.starts_with(parent)
        && !super::envelope::shared_home_dir(parent, home)
    {
        asks.push(CoverAsk::HomeDir(parent.to_path_buf()));
    }
    asks
}

/// What efrd copies into its home store before an exit of `kind` writes `path`, while
/// it keeps the store ([`AutoSupport::floor_backup`]): a file as itself, a directory
/// with what it holds, and for a bind of the parent ([`WriteBind::Parent`]) the parent
/// with what it holds, because the call can change any file there (spec 10.8). Nothing
/// for a secret, efr's own config and a device or socket. `kind_fact` is what a fact
/// says `path` is, `None` when no fact says.
pub(super) fn write_copies(
    kind: ExitKind,
    path: &Path,
    kind_fact: Option<Option<TargetKind>>,
    bind: Option<&WriteBind>,
    support: &AutoSupport,
) -> Vec<CoverAsk> {
    if !support.floor_backup || matches!(kind, ExitKind::Secret | ExitKind::Config) {
        return Vec::new();
    }
    let path = path.to_path_buf();
    let dir = kind == ExitKind::AboveRoot || kind_fact == Some(Some(TargetKind::Dir));
    match bind {
        Some(WriteBind::Target | WriteBind::MakeDir) => vec![CoverAsk::HomeDir(path)],
        Some(WriteBind::MakeFirstDir(dir)) => vec![CoverAsk::HomeDir(dir.clone())],
        Some(WriteBind::Parent(parent)) => {
            vec![CoverAsk::Home(path), CoverAsk::HomeDir(parent.clone())]
        }
        _ if kind_fact == Some(Some(TargetKind::Other)) => Vec::new(),
        _ if dir => vec![CoverAsk::HomeDir(path)],
        _ => vec![CoverAsk::Home(path)],
    }
}

/// Sets what efrd copies before the write of `need` ([`write_copies`] of its kind,
/// target and bind), [`ExitNeed::backup_before_write`] when that is anything, and
/// whether `facts` say that every copy is covered.
pub(crate) fn set_copies(need: &mut ExitNeed, facts: Option<&Facts<'_>>, support: &AutoSupport) {
    let Some(path) = need.target.clone() else { return };
    let kind_fact = existing_kind(facts, &path);
    need.copies = write_copies(need.kind, &path, kind_fact, need.bind.as_ref(), support);
    need.backup_before_write = !need.copies.is_empty();
    need.covered = covered(&need.copies, facts);
}

/// Whether the daemon covers every ask of `copies`, for the exit record: `None` when
/// there is nothing to copy, `Some(false)` when a fact is missing.
fn covered(copies: &[CoverAsk], facts: Option<&Facts<'_>>) -> Option<bool> {
    (!copies.is_empty()).then(|| {
        copies.iter().all(|ask| facts.is_some_and(|facts| facts.coverage(ask).is_covered()))
    })
}

#[cfg(test)]
mod tests;
