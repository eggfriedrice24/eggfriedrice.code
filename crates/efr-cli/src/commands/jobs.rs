//! `efr jobs`: the background jobs of a conversation (`jobs.list`), and the stop of one
//! (`jobs.stop`).
//!
//! `efr jobs` and `efr jobs list` list the jobs of this terminal's conversation (the
//! newest whose `tty` is the terminal on stdin), else of the newest conversation, with
//! a muted line on stderr that says which; `--conversation` names another, and `--all`
//! lists the jobs of every conversation with its title. One row per job, newest first:
//! its id, its state, when it ends or ended, the size of its output and its command,
//! with the ports that efr forwards for a running job, such as `(ports 8765, 5173)`,
//! `(moved by you)` for a job that the user moved from a running call with Ctrl+B, and
//! a mark when processes of the job may still run.
//!
//! `efr jobs stop <id>` stops a job of the same conversation. efrd answers when the job
//! ended, so the command then shows the row of its end, as a turn shows it, and the last
//! lines of its output. The facts that only the job's `job_ended` holds (its tail, its
//! survivors, a lost launcher, what the surface guard found) come from the newest page
//! of the conversation's log; `efr jobs list` names from them what the guard found in
//! the state of a job that it stopped. An unknown job is the daemon's `not_found` (exit
//! 1).
//!
//! A command and a tail come from a program: they go through `format::jobs`, which
//! makes control and format characters visible.

use std::collections::HashMap;
use std::path::Path;

use efr_protocol::{
    ConversationHistory, ConversationHistoryResult, ConversationId, ConversationsList,
    ConversationsListResult, Event, JobFacts, JobId, JobsList, JobsListResult, JobsStop,
    JobsStopResult, Method, Origin,
};
use efr_render::RenderOptions;
use efr_transport::client::Client;

use crate::cli::{JobsArgs, JobsCommand, JobsListArgs, JobsStopArgs};
use crate::commands::history::{Picked, choose};
use crate::context::Context;
use crate::error::CliError;
use crate::format::jobs::{self as job_lines, ListRow};
use crate::live::effective_width;
use crate::output::Output;

/// The events of the conversation's log that `efr jobs` reads for the facts of the
/// jobs' ends.
const LOG_PAGE: u32 = 500;

/// The conversations whose titles `efr jobs list --all` reads.
const TITLES: u32 = 200;

pub(crate) async fn run(ctx: &Context, out: &mut Output, args: &JobsArgs) -> Result<(), CliError> {
    match &args.command {
        None => list(ctx, out, &args.list).await,
        Some(JobsCommand::List(list_args)) => list(ctx, out, list_args).await,
        Some(JobsCommand::Stop(stop_args)) => stop(ctx, out, stop_args).await,
    }
}

/// Writes the muted line on stderr that says which conversation the command picked,
/// when it is not this terminal's ([`Picked::said`]).
fn picked_line(ctx: &Context, out: &mut Output, picked: Option<Picked>, another: &str) {
    if let Some(picked) = Picked::said(picked) {
        let options = ctx.render_options(effective_width(ctx.screen.size()));
        out.err(&picked.note(another, &options));
    }
}

/// The `job_ended` events of the newest page of `conversation`'s log, newest last.
async fn job_ends(client: &Client, conversation: ConversationId) -> Vec<Event> {
    let method = Method::ConversationHistory(ConversationHistory {
        conversation_id: conversation,
        cursor: None,
        limit: Some(LOG_PAGE),
    });
    match client.call::<ConversationHistoryResult>(method).await {
        Ok(page) => page
            .events
            .into_iter()
            .map(|envelope| envelope.event)
            .filter(|event| matches!(event, Event::JobEnded { .. }))
            .collect(),
        Err(error) => {
            tracing::debug!(error = %error, "the ends of the jobs could not be read");
            Vec::new()
        }
    }
}

async fn list(ctx: &Context, out: &mut Output, args: &JobsListArgs) -> Result<(), CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    let conversation_id = if args.all {
        None
    } else {
        let chosen = choose(&client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
        let Some((id, picked)) = chosen else {
            return out.out("no conversations yet\n");
        };
        picked_line(ctx, out, picked, "efr jobs list --conversation <id> lists another");
        Some(id)
    };
    let method = Method::JobsList(JobsList { conversation_id });
    let listed: JobsListResult = client.call(method).await?;
    if listed.jobs.is_empty() {
        let none = if args.all { "no jobs\n" } else { "no jobs in this conversation\n" };
        return out.out(none);
    }
    let titles = if args.all { titles(&client).await? } else { HashMap::new() };
    // NOTE: only the job's end names its survivors, a lost launcher and what the guard
    // found.
    let mut ends: HashMap<JobId, JobFacts> = HashMap::new();
    if let Some(conversation) = conversation_id {
        for event in job_ends(&client, conversation).await {
            if let Some(facts) = JobFacts::of(&event)
                && let Some(job_id) = facts.job_id()
            {
                ends.insert(job_id.clone(), facts);
            }
        }
    }
    let rows: Vec<ListRow<'_>> = listed
        .jobs
        .iter()
        .map(|job| ListRow {
            job,
            conversation: args.all.then(|| {
                titles
                    .get(&job.conversation_id)
                    .cloned()
                    .unwrap_or_else(|| job.conversation_id.to_string())
            }),
            end: ends.get(&job.id),
        })
        .collect();
    let options = ctx.render_options(effective_width(ctx.screen.size()));
    out.out(&job_lines::list(&rows, ctx.clock.now(), args.all, ctx.home.as_deref(), &options))
}

/// The title of each listed conversation, `(untitled)` for one with none.
async fn titles(client: &Client) -> Result<HashMap<ConversationId, String>, CliError> {
    let method = Method::ConversationsList(ConversationsList {
        cursor: None,
        limit: Some(TITLES),
        tty: None,
    });
    let list: ConversationsListResult = client.call(method).await?;
    Ok(list
        .conversations
        .into_iter()
        .map(|summary| (summary.id, summary.title.unwrap_or_else(|| "(untitled)".to_owned())))
        .collect())
}

async fn stop(ctx: &Context, out: &mut Output, args: &JobsStopArgs) -> Result<(), CliError> {
    // NOTE: the hello names the terminal, so efrd writes it no notice line of the end
    // that this command shows (`Connections::showing`).
    let client = ctx.connect(Origin::Cli, ctx.tty.as_deref()).await?;
    let chosen = choose(&client, args.conversation.as_deref(), ctx.tty.as_deref()).await?;
    let Some((conversation_id, picked)) = chosen else {
        return Err(CliError::NoConversationForJobs);
    };
    picked_line(ctx, out, picked, "efr jobs stop --conversation <id> stops a job of another");
    let method = Method::JobsStop(JobsStop {
        command_id: ctx.command_id(),
        conversation_id: Some(conversation_id),
        job_id: args.job.clone(),
    });
    let stopped: JobsStopResult = client.call(method).await?;
    let ends = job_ends(&client, conversation_id).await;
    let ended = ends.iter().rev().find(|event| ended_job(event) == Some(&stopped.job.id));
    let options = ctx.render_options(effective_width(ctx.screen.size()));
    out.out(&stop_report(&stopped, ended, ctx.home.as_deref(), &options))
}

/// The job that a `job_ended` names.
fn ended_job(event: &Event) -> Option<&JobId> {
    match event {
        Event::JobEnded { job_id, .. } => Some(job_id),
        _ => None,
    }
}

/// What `efr jobs stop` prints: the rows of the job's end, as a turn and `efr notice`
/// show them (`format::jobs::event_rows`: a batch of matched lines that waited, then the
/// end), then the last lines of its output, each after `  │ `, from its `job_ended` when
/// the log holds it. efrd writes no notice line of that end to the terminal of the stop,
/// so these are the only rows of it there.
pub(crate) fn stop_report(
    stopped: &JobsStopResult,
    ended: Option<&Event>,
    home: Option<&Path>,
    options: &RenderOptions,
) -> String {
    let mut out = match ended {
        Some(event) => job_lines::event_rows(event, home, options),
        None => job_lines::notice_row(&job_lines::info_facts(&stopped.job), home, options),
    };
    for row in ended_tail(ended) {
        out.push_str("  \u{2502} ");
        out.push_str(&row);
        out.push('\n');
    }
    out
}

/// The last lines of the tail of a `job_ended`, safe to print.
fn ended_tail(ended: Option<&Event>) -> Vec<String> {
    match ended {
        Some(Event::JobEnded { tail, .. }) => {
            job_lines::tail_lines(tail, job_lines::STOP_TAIL_LINES)
        }
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests;
