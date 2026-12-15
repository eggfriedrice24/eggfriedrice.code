//! `jobs.stop`: stop one background job (`efr jobs stop`, the stop key of the view).
//!
//! The conversation is the one that the params name, else the active conversation of
//! the terminal that the connection's `hello` named. The method needs `operate`, which a
//! model-side peer never holds: the model stops its jobs with the `job_stop` tool, and
//! a process of a job can never stop a job through the socket. The stop counts as the
//! user's (`stopped_by: user`) and the answer waits for the job's end. A job that ended
//! already answers with its final state, so a retry gets the same job; an unknown job
//! is `not_found`, which a retried command id gets again from its receipt. `efr jobs
//! stop` shows the row of the end that the answer waited for, so the terminal of the
//! request gets no notice line of that end (`Connections::showing`). The view shows
//! the end from its subscription, not from the answer.

use efr_protocol::{ConversationId, JobStopBy, JobsStop, JobsStopResult, Seq};
use efr_transport::{ConnectionContext, Responder};

use crate::jobs::JobKey;
use crate::methods::prompt_send::ensure_exists;
use crate::state::State;
use crate::{DaemonError, receipts};

const METHOD: &str = "jobs.stop";

pub(crate) async fn handle(
    state: &State,
    context: &ConnectionContext,
    params: JobsStop,
    responder: &Responder,
) -> Result<(), DaemonError> {
    let command_id = params.command_id;
    if receipts::answer_again(state, command_id, METHOD, responder).await? {
        return Ok(());
    }
    let conversation_id = match conversation_of(state, context, &params) {
        Ok(conversation_id) => conversation_id,
        Err(error) => return Err(receipts::refuse(state, command_id, METHOD, error).await),
    };
    // NOTE: `efr jobs stop` shows the row of the job's end, so its terminal gets no
    // notice of that end. A stop from another terminal, or from a view that subscribed
    // to the conversation, leaves the notice rule as it is.
    let mut showing = state.connections.showing(context.conn_id(), conversation_id);
    match stop(state, conversation_id, params).await {
        Ok((result, ended)) => {
            responder.item(&result).await?;
            if let Some(seq) = ended {
                showing.shows(seq);
            }
            Ok(())
        }
        Err(error) => Err(receipts::refuse(state, command_id, METHOD, error).await),
    }
}

/// The conversation that `params` names, else the active conversation of the
/// connection's terminal.
fn conversation_of(
    state: &State,
    context: &ConnectionContext,
    params: &JobsStop,
) -> Result<ConversationId, DaemonError> {
    match params.conversation_id {
        Some(conversation_id) => Ok(conversation_id),
        None => state
            .connections
            .tty(context.conn_id())
            .and_then(|tty| state.conversations.current(&tty))
            .map(|(_, slot)| slot.conversation_id)
            .ok_or(DaemonError::NoActiveConversation),
    }
}

/// Stops the job of `params` in `conversation_id`; the answer, and the sequence number
/// of the `job_ended` that the stop waited for.
async fn stop(
    state: &State,
    conversation_id: ConversationId,
    params: JobsStop,
) -> Result<(JobsStopResult, Option<Seq>), DaemonError> {
    ensure_exists(state, conversation_id).await?;
    let not_found = || DaemonError::JobNotFound { conversation_id, job_id: params.job_id.clone() };
    let key = JobKey::of(conversation_id, &params.job_id).ok_or_else(not_found)?;
    let end = state.jobs.stop_end(key, JobStopBy::User).await?;
    let job = end.info;
    tracing::info!(conversation = %conversation_id, job = %job.id, state = job.state.as_str(), "jobs.stop answered");
    Ok((JobsStopResult { job }, end.seq))
}

#[cfg(test)]
mod tests;
