//! `efr history --json`: the daemon's answer as JSON, for scripts (D15 of plan r017
//! slice 2).
//!
//! The answer stays a JSON value, so a member that a newer efrd adds is kept. `--list`
//! prints the answer of `conversations.list`. Else the conversation is the one that
//! `efr history` shows, and `--json` prints its page of `conversation.history` as it
//! came, with `next_cursor`, or with `--last` the events of its last turn, which
//! [`last_turn`] finds as `--last` does, with no cursor. With no conversation it prints
//! an empty page. Nothing on stdout is painted; the line that names a picked
//! conversation goes to stderr.

use efr_transport::client::Client;
use serde_json::Value;

use super::{Page, Picked, choose, last_turn, list_method, page_method};
use crate::cli::HistoryArgs;
use crate::context::Context;
use crate::error::CliError;
use crate::live::effective_width;
use crate::output::Output;

/// Prints the answer that `args` ask for as JSON.
pub(super) async fn print(
    ctx: &Context,
    out: &mut Output,
    args: &HistoryArgs,
    client: &Client,
) -> Result<(), CliError> {
    if args.list {
        let answer: Value = client.call(list_method(args)).await?;
        return out.json(&answer);
    }
    let chosen = choose(client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
    let Some((conversation_id, picked)) = chosen else {
        return out.json(&Page::<Value> { events: Vec::new(), next_cursor: None });
    };
    if let Some(picked) = Picked::said(picked) {
        let options = ctx.render_options(effective_width(ctx.screen.size()));
        out.err(&picked.note("efr history --list --json lists them all", &options));
    }
    if args.last {
        let (events, _) = last_turn::<Value>(client, conversation_id, args.limit).await?;
        return out.json(&Page { events, next_cursor: None });
    }
    let answer: Value = client.call(page_method(conversation_id, args)).await?;
    out.json(&answer)
}

#[cfg(test)]
mod tests;
