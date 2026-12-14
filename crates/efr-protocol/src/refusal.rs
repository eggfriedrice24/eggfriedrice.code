//! Why efr refused a call, as parts that a client fits to the width of its row
//! (`tool_call_completed.refusal_kind`, v0.0.17), and the call that an interrupt
//! stopped (`turn_interrupted.stopped_call`).
//!
//! The `refusal` of `tool_call_completed` stays the whole text for a person. The kind
//! gives a client the parts of that text, so a narrow row can drop a part and keep the
//! rest. efrd writes `refusal` from the same words ([`RefusalKind::delete_words`]), so
//! the text and the row cannot differ.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::changes::FileChanges;
use crate::ids::CallId;

/// The short words of a [`RefusalKind::OneCommand`] refusal, for a row that has no
/// room for the first part of the reason.
pub const ONE_COMMAND_SHORT: &str = "one command only";

/// What kind of refusal stopped a call before it ran.
///
/// On the wire an object with a `kind` member: `{"kind": "one_command"}` or
/// `{"kind": "delete", "tree": "/", "why": "the root directory", "if_empty":
/// [["$BUILD"]]}`. A kind that this build does not know reads as `unknown`; a client
/// then shows `refusal` as it is.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
#[non_exhaustive]
pub enum RefusalKind {
    /// The rule that a line outside the sandbox, or a line with a login, is one command
    /// alone. A row with no room for the reason says [`ONE_COMMAND_SHORT`].
    OneCommand,
    /// The delete guard refused a delete of a whole tree.
    Delete {
        /// The tree that the line deletes, with the home directory as `~`: `/`, `~`, or
        /// the word of a target that efr cannot read.
        tree: String,
        /// Why a delete of the tree is critical, in a few words: `the root directory`,
        /// `your home directory`. A row with names in `if_empty` does not show it.
        why: String,
        /// The names whose empty value makes the line delete `tree`, as groups: the
        /// delete needs all names of one group empty (`and`), and one group is enough
        /// (`or`). So `rm -rf "$A/$B"/* "$C"/*` is `[["$A", "$B"], ["$C"]]`. A name is
        /// a variable (`$BUILD`) or the start of a substitution (`$(git rev-parse …)`).
        /// Empty when the line deletes `tree` as it is.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        if_empty: Vec<Vec<String>>,
    },
    /// A kind that this build does not know.
    #[serde(other)]
    Unknown,
}

/// The forms of the words of a [`RefusalKind::Delete`], from the longest to the
/// shortest. A row takes the first form that fits; a pipe and `-v` take
/// [`DeleteForm::Whole`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DeleteForm {
    /// Every group: `deletes / if $A and $B are empty, or if $C is empty`, or with no
    /// names `deletes ~ (your home directory)`.
    Whole,
    /// The first group only: `deletes / if $A and $B are empty`. With no names as
    /// [`DeleteForm::Whole`].
    FirstGroup,
    /// With no names the tree only: `deletes ~`. With names as
    /// [`DeleteForm::FirstGroup`].
    NoParenthesis,
    /// The tree and `if empty`: `deletes ~ if empty`. With no names `deletes ~`.
    IfEmpty,
}

impl DeleteForm {
    /// Every form, from the longest to the shortest.
    pub const ALL: [DeleteForm; 4] =
        [DeleteForm::Whole, DeleteForm::FirstGroup, DeleteForm::NoParenthesis, DeleteForm::IfEmpty];
}

impl RefusalKind {
    /// The words of a refused delete in `form`, such as `deletes / if $BUILD is empty`,
    /// with no mark and no `refused`. `None` for each other kind.
    ///
    /// ```
    /// use efr_protocol::{DeleteForm, RefusalKind};
    ///
    /// let kind = RefusalKind::Delete {
    ///     tree: "/".into(),
    ///     why: "the root directory".into(),
    ///     if_empty: vec![vec!["$OUT".into()], vec!["$CACHE".into()]],
    /// };
    /// let words = kind.delete_words(DeleteForm::Whole);
    /// assert_eq!(words.as_deref(), Some("deletes / if $OUT or $CACHE is empty"));
    /// let short = kind.delete_words(DeleteForm::IfEmpty);
    /// assert_eq!(short.as_deref(), Some("deletes / if empty"));
    /// ```
    pub fn delete_words(&self, form: DeleteForm) -> Option<String> {
        let RefusalKind::Delete { tree, why, if_empty } = self else { return None };
        let groups: Vec<&Vec<String>> = if_empty.iter().filter(|group| !group.is_empty()).collect();
        let Some(first) = groups.first() else {
            return Some(match form {
                DeleteForm::Whole | DeleteForm::FirstGroup => format!("deletes {tree} ({why})"),
                DeleteForm::NoParenthesis | DeleteForm::IfEmpty => format!("deletes {tree}"),
            });
        };
        let condition = match form {
            DeleteForm::Whole => condition(&groups),
            DeleteForm::FirstGroup | DeleteForm::NoParenthesis => condition(&[first]),
            DeleteForm::IfEmpty => "if empty".to_owned(),
        };
        Some(format!("deletes {tree} {condition}"))
    }
}

/// The condition of `groups`: `if $BUILD is empty`, `if $ROOT and $NAME are empty`,
/// `if $A, $B or $C is empty` for groups of one name each, else each group with its
/// own `if`, joined by `, or `.
fn condition(groups: &[&Vec<String>]) -> String {
    if groups.len() > 1 && groups.iter().all(|group| group.len() == 1) {
        let names: Vec<&str> = groups.iter().map(|group| group[0].as_str()).collect();
        return format!("if {} is empty", listed(&names, "or"));
    }
    let parts: Vec<String> = groups
        .iter()
        .map(|group| {
            let names: Vec<&str> = group.iter().map(String::as_str).collect();
            let verb = if names.len() > 1 { "are" } else { "is" };
            format!("if {} {verb} empty", listed(&names, "and"))
        })
        .collect();
    parts.join(", or ")
}

/// `names` as a list for a person: `$A`, `$A and $B`, `$A, $B and $C`, with `word` in
/// place of `and`.
fn listed(names: &[&str], word: &str) -> String {
    match names {
        [] => String::new(),
        [one] => (*one).to_owned(),
        [head @ .., last] => format!("{} {word} {last}", head.join(", ")),
    }
}

/// The call that an interrupt stopped, and what it changed before it stopped
/// (`turn_interrupted.stopped_call`, v0.0.17). efr knows what the call changed only at
/// the end of its turn, so it comes with the end event and not with the call's own
/// `tool_call_completed`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StoppedCall {
    /// The call.
    pub call_id: CallId,
    /// The files that the call changed before it stopped, as efr's snapshots show them.
    /// Absent when it changed nothing, and when efr took no snapshot.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<FileChanges>,
}

#[cfg(test)]
mod tests;
