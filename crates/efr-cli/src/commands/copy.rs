//! `efr copy` (LN7-Copy; `,copy` of the zsh plugin): the last answer of a conversation
//! as plain text, to the clipboard of the terminal.
//!
//! The conversation is the one that `efr history` shows: the one named, else the newest
//! of this terminal, else the newest of all. The answer is the last
//! `assistant_message_completed` of its last turn (`history::last_turn_events`), as
//! `efr_render::plain_text` gives it after the citation marks read ` [n]`, by the rule
//! of the view (`plain_marks`): no `●`, no `**`, no backticks and no rows of work.
//!
//! On a terminal efr writes the text in one OSC 52 write and the muted row `copied the
//! last answer (1.2 KB)`, in one write to stdout. A terminal that takes no such write
//! (`TermFacts::clipboard_writes`) gets a muted row that says how to allow it, and
//! nothing is copied; in tmux efr asks `tmux show-options -gqv set-clipboard` once, with
//! a deadline of 1 s. Off a terminal efr prints the text. With no answer the muted row
//! says so (T4). A row of efr goes to stderr, and the command then exits 1.

use std::process::Stdio;
use std::time::Duration;

use efr_protocol::{Base64Bytes, Event, EventEnvelope, Origin};
use efr_render::RenderOptions;
use efr_stdx::time::Clock;

use crate::cli::CopyArgs;
use crate::commands::history;
use crate::context::Context;
use crate::error::CliError;
use crate::follow::plain_marks;
use crate::format::{Tone, paint};
use crate::live::effective_width;
use crate::output::Output;
use crate::terminal::ClipboardWrites;

/// The row when the last turn has no answer (T4).
pub(crate) const NO_ANSWER: &str = "efr: no answer to copy yet";

/// The row when the terminal takes no clipboard write (LN7-Copy, "Not supported").
pub(crate) const NOT_TAKEN: &str =
    "efr: this terminal does not take clipboard writes (OSC 52); in tmux: set -g set-clipboard on";

/// How long efr waits for tmux to name its option.
const TMUX_WAIT: Duration = Duration::from_secs(1);

pub(crate) async fn run(ctx: &Context, out: &mut Output, args: &CopyArgs) -> Result<(), CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    let chosen = history::choose(&client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
    let turn = match chosen {
        Some((conversation, _)) => history::last_turn_events(&client, conversation, None).await?,
        None => Vec::new(),
    };
    let text = last_answer(&turn).map(answer_text).unwrap_or_default();
    if text.is_empty() {
        return nothing(ctx, out, NO_ANSWER);
    }
    if !ctx.term.formats_stdout() {
        return out.out(&format!("{text}\n"));
    }
    let taken = match ctx.term.clipboard_writes() {
        ClipboardWrites::Taken => true,
        ClipboardWrites::AskTmux => tmux_takes(ctx.clock.as_ref()).await,
        ClipboardWrites::Refused => false,
    };
    if !taken {
        return nothing(ctx, out, NOT_TAKEN);
    }
    let options = ctx.render_options(effective_width(ctx.screen.size()));
    out.out(&format!("{}{}", osc52(&text), row(&copied(&text), &options)))
}

/// What the row says of `text`, the copied text: `copied the last answer (1.2 KB)`.
pub(crate) fn copied(text: &str) -> String {
    format!("copied the last answer ({})", efr_stdx::text::byte_size(text.len() as u64))
}

/// The muted row of `text`, with no prefix of its own (LN7-Copy, choice A).
pub(crate) fn row(text: &str, options: &RenderOptions) -> String {
    format!("{}\n", paint(text, Tone::Dim, options))
}

/// The text of the last answer of `events`, the events of one turn.
fn last_answer(events: &[EventEnvelope]) -> Option<&str> {
    events.iter().rev().find_map(|envelope| match &envelope.event {
        Event::AssistantMessageCompleted { text, .. } => Some(text.as_str()),
        _ => None,
    })
}

/// `answer`, the Markdown of an answer, as the clipboard gets it.
pub(crate) fn answer_text(answer: &str) -> String {
    efr_render::plain_text(&plain_marks(answer, true).0)
}

/// The OSC 52 write that puts `text` on the clipboard (`c`).
pub(crate) fn osc52(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", Base64Bytes::encode(text.as_bytes()))
}

/// Writes the muted row of `words` to stderr and ends the command with no copy.
fn nothing(ctx: &Context, out: &mut Output, words: &str) -> Result<(), CliError> {
    let options = ctx
        .render_options(effective_width(ctx.screen.size()))
        .with_terminal(ctx.term.formats_stderr());
    out.err(&row(words, &options));
    Err(CliError::NothingCopied)
}

/// True when tmux passes a clipboard write of a program on: its option `set-clipboard`
/// is `on`. Its default, `external`, takes no such write. No answer within
/// [`TMUX_WAIT`] counts as no.
async fn tmux_takes(clock: &dyn Clock) -> bool {
    let mut command = efr_stdx::process::command("tmux", "/");
    command
        .args(["show-options", "-gqv", "set-clipboard"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    match Clock::timeout(&clock, TMUX_WAIT, command.output()).await {
        Ok(Ok(output)) => output.status.success() && output.stdout.trim_ascii() == b"on",
        _ => false,
    }
}

#[cfg(test)]
mod tests;
