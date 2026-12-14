//! `efr send`: send a prompt to the terminal's conversation and follow the reply, or,
//! with `--steer`, add text to the running turn.
//!
//! The zsh plugin hands the shell context, the last command line, the recent command
//! lines and the prompt over in `EFR_CONTEXT`, `EFR_LAST_COMMAND`,
//! `EFR_RECENT_COMMANDS` and `EFR_PROMPT`, not as arguments: any local user can read a
//! command line in `/proc/<pid>/cmdline`, while `/proc/<pid>/environ` is readable only
//! by the user's own processes. The arguments stay for use by hand, and an argument
//! wins over its variable. The recent commands have no argument.
//!
//! For a paste whose lines are all `,` prompts, the plugin hands the first one over in
//! `EFR_PROMPT` and the others in `EFR_QUEUED_PROMPTS`, one per line. They go behind
//! the first one, in their order: with the input row, efrd queues them at once, as Tab
//! in the row does, and the view follows each one; without the row, each one goes when
//! the turn before it ended. Those that did not go go back to the shell as `,` lines.

mod recent;
mod shell;

use std::collections::VecDeque;

use efr_protocol::{
    ConversationId, ConversationsList, ConversationsListResult, Method, Mode, Origin, PromptSend,
    PromptSendResult, RecentCommand, Seq, ShellContext, TurnSettings, TurnSteer, TurnSteerResult,
};
use efr_render::{RenderOptions, render_trace};
use efr_stdx::env::Var;
use efr_transport::client::{Client, ClientError};

use super::history;
use crate::attach::{self, Failure, Places, Words};
use crate::cli::{LastCommand, SendArgs};
use crate::context::Context;
use crate::error::CliError;
use crate::follow::{self, Compose, Look, Row, Target, TurnView};
use crate::format::Pieces;
use crate::format::route;
use crate::format::{self, Tone};
use crate::keys::KeyReader;
use crate::live::effective_width;
use crate::notify::{self, Notices};
use crate::output::Output;
use crate::progress;
use crate::row::RowLine;
use crate::turn_settings::Asked;

/// Conversations asked for per page while looking for the terminal's active one.
const PAGE: u32 = 100;
/// Pages read at most while looking for it; the active one is recently updated.
const MAX_PAGES: usize = 10;

/// The conversation that a prompt names.
#[derive(Debug)]
pub(crate) enum Named {
    /// A whole id, such as the conversation of the prompt before.
    Id(ConversationId),
    /// What `--conversation` took: an id or the start of one, which
    /// [`history::resolve`] finds on the connection that sends the prompt. A whole id
    /// costs no read of the list.
    Start(String),
}

impl Named {
    /// The id of the conversation, from `client`.
    async fn id(&self, client: &Client) -> Result<ConversationId, CliError> {
        match self {
            Named::Id(id) => Ok(*id),
            Named::Start(query) => history::resolve(client, query).await,
        }
    }
}

/// A prompt ready to send.
#[derive(Debug)]
pub(crate) struct Prompt {
    pub(crate) conversation: Option<Named>,
    pub(crate) new_conversation: bool,
    pub(crate) text: String,
    pub(crate) context: ShellContext,
    pub(crate) last_command: Option<LastCommand>,
    /// The terminal's recent commands, oldest first.
    pub(crate) recent_commands: Vec<RecentCommand>,
    /// The turn settings that the prompt asks for.
    pub(crate) settings: TurnSettings,
}

/// The parts of a prompt that the zsh plugin hands over, each from its argument or,
/// without one, from its variable.
#[derive(Debug)]
pub(crate) struct Handover {
    pub(crate) context: ShellContext,
    /// `shell` when the context came from the plugin, `cli` when it is the process's.
    pub(crate) origin: Origin,
    pub(crate) last_command: Option<LastCommand>,
    /// From the variable only: no argument takes them.
    pub(crate) recent_commands: Vec<RecentCommand>,
    pub(crate) text: String,
    /// The prompts to queue behind `text`, in their order; from the variable only.
    pub(crate) queued: Vec<String>,
}

impl Handover {
    /// Reads the handover for a command with these arguments.
    pub(crate) fn read(
        ctx: &Context,
        context_json: Option<&str>,
        last_command: Option<&LastCommand>,
        prompt: &[String],
    ) -> Result<Handover, CliError> {
        let var = |var| ctx.env.var(var).map_err(|source| CliError::Environment { source });
        let context = match context_json {
            Some(json) => Some(("--context-json", json.to_owned())),
            None => var(Var::Context)?.map(|json| (Var::Context.name(), json)),
        };
        let origin = origin_of(context.is_some());
        let context = shell_context(ctx, context)?;
        let last_command = match last_command {
            Some(line) => Some(line.clone()),
            None => var(Var::LastCommand)?.map(LastCommand::from),
        };
        let recent_commands =
            var(Var::RecentCommands)?.map(|json| recent::parse(&json)).unwrap_or_default();
        let text = if prompt.is_empty() {
            var(Var::Prompt)?.unwrap_or_default()
        } else {
            prompt_text(prompt)
        };
        let queued = var(Var::QueuedPrompts)?.map(|lines| queued(&lines)).unwrap_or_default();
        Ok(Handover { context, origin, last_command, recent_commands, text, queued })
    }
}

pub(crate) async fn run(ctx: &Context, out: &mut Output, args: &SendArgs) -> Result<(), CliError> {
    let handover = Handover::read(
        ctx,
        args.context_json.as_deref(),
        args.last_command.as_ref(),
        &args.prompt,
    )?;
    let Handover { context, origin, last_command, recent_commands, text, queued } = handover;
    if text.trim().is_empty() {
        return Err(CliError::EmptyPrompt);
    }
    if args.steer {
        // A steer joins a turn whose context is set, so a last command, the recent
        // commands and prompts to queue have no place.
        return steer(ctx, out, args.conversation.as_deref(), &context, origin, text).await;
    }
    let prompt = Prompt {
        conversation: args.conversation.clone().map(Named::Start),
        new_conversation: false,
        text,
        context,
        last_command,
        recent_commands,
        settings: Asked::read(ctx, &args.settings)?.to_wire(),
    };
    send(ctx, out, origin, prompt, queued).await
}

/// Sends `prompt` and follows the turn that answers it, then the prompts of `queued`
/// in their order. On a terminal with `render.turn_input` on, the input row's key
/// reader starts first, so the keys typed while the prompt goes out land in the row; a
/// failure before the turn is followed hands what they typed back to the shell, with
/// the queued prompts that did not go.
pub(crate) async fn send(
    ctx: &Context,
    out: &mut Output,
    origin: Origin,
    prompt: Prompt,
    queued: Vec<String>,
) -> Result<(), CliError> {
    let mut reader = if row_wanted(ctx) {
        ctx.keys
            .keep()
            .inspect_err(|error| tracing::debug!(%error, "the input row cannot read keys"))
            .ok()
    } else {
        None
    };
    let mut queued = VecDeque::from(queued);
    let compose = compose(&prompt);
    let mut result = send_and_follow(ctx, out, origin, prompt, &mut reader, &mut queued).await;
    // NOTE: with the input row, efrd took the queued prompts already. Without it, each
    // one goes when the turn before it ended, so its answer shows here too.
    while let Ok(conversation) = result {
        let Some(text) = queued.pop_front() else { break };
        let next = Prompt {
            conversation: Some(Named::Id(conversation)),
            new_conversation: false,
            text,
            context: compose.context.clone(),
            last_command: compose.last_command.clone(),
            recent_commands: compose.recent_commands.clone(),
            settings: compose.settings.clone(),
        };
        result = send_and_follow(ctx, out, origin, next, &mut None, &mut VecDeque::new()).await;
    }
    let unsent = unsent(&queued);
    if let Some(reader) = reader {
        give_back(ctx, out, reader, &unsent).await;
    } else if !unsent.is_empty() {
        hand_back(ctx, out, &unsent).await;
    }
    result.map(|_| ())
}

/// What a queued prompt sends with: the same as the prompt before it.
fn compose(prompt: &Prompt) -> Compose {
    Compose {
        context: prompt.context.clone(),
        last_command: prompt.last_command.clone(),
        recent_commands: prompt.recent_commands.clone(),
        settings: prompt.settings.clone(),
    }
}

/// The prompts of `EFR_QUEUED_PROMPTS`: one per line, without the blank lines.
fn queued(lines: &str) -> Vec<String> {
    lines.lines().filter(|line| !line.trim().is_empty()).map(str::to_owned).collect()
}

/// The queued prompts that did not go, as the text that goes back to the shell: the
/// plugin puts `, ` before it, and each later prompt starts its own line with `, `, so
/// Enter sends them again as a paste of `,` lines does.
fn unsent(queued: &VecDeque<String>) -> String {
    queued.iter().map(String::as_str).collect::<Vec<_>>().join("\n, ")
}

/// True when a followed turn gets the input row: `render.turn_input` is on, and stdin
/// and stdout are terminals.
fn row_wanted(ctx: &Context) -> bool {
    ctx.settings.render.turn_input && ctx.keys.available() && ctx.term.formats_stdout()
}

/// Stops `reader`, which no turn took over, and hands the keys that it read back to the
/// shell, then `unsent` (see [`unsent`]) on a line of its own.
async fn give_back(ctx: &Context, out: &mut Output, reader: KeyReader, unsent: &str) {
    let mut line = RowLine::default();
    for key in reader.stop_keeping().await {
        line.key(key);
    }
    let text = match (line.text(), unsent) {
        (typed, "") => typed.to_owned(),
        ("", unsent) => unsent.to_owned(),
        (typed, unsent) => format!("{typed}\n, {unsent}"),
    };
    hand_back(ctx, out, &text).await;
}

/// Hands `text` back to the shell, or shows it as a note when it cannot go there.
async fn hand_back(ctx: &Context, out: &mut Output, text: &str) {
    if let Some(note) = crate::draft::hand_back(ctx, text).await {
        let options = ctx.render_options(effective_width(ctx.screen.size()));
        out.err(&render_trace(&note, &options));
    }
}

/// Sends `prompt` and follows the turn, with the input row when `reader` holds its key
/// reader; the follow loop takes the reader. With the row, the prompts of `queued` go
/// behind it first, and the view follows them too. Returns the conversation.
async fn send_and_follow(
    ctx: &Context,
    out: &mut Output,
    origin: Origin,
    prompt: Prompt,
    reader: &mut Option<KeyReader>,
    queued: &mut VecDeque<String>,
) -> Result<ConversationId, CliError> {
    let compose = compose(&prompt);
    let words = Words::find(&prompt.text, &Places::of(ctx, &prompt.context.pwd));
    warn(ctx, out, &words.notes);
    let client = ctx.connect(origin, prompt.context.tty.as_deref()).await?;
    let result = send_prompt(ctx, out, &client, prompt, &words).await?;
    let conversation = result.conversation_id;
    let size = ctx.screen.size();
    let options = ctx.render_options(effective_width(size));
    let render = &ctx.settings.render;
    let look = Look::of(render, progress::wanted(render.progress, &ctx.term));
    let glyphs = options.glyphs();
    let scope = result
        .route
        .as_ref()
        .map(|route| route::scope_mark(&route.scope, ctx.home.as_deref(), glyphs));
    let label = result.route.as_ref().map(|route| &route.scope);
    let place = notify::place(label, Some(compose.context.pwd.as_path()));
    let notices = Notices::of(&ctx.settings.notify, &ctx.term, place);
    let first = first_line(ctx, &result, &options);
    let mut view = TurnView::new(result.turn_id, options)
        .with_home(ctx.home.clone())
        .with_scratch(format::ScratchDir::new(&client.hello().paths.scratch_root, conversation))
        .with_look(look)
        .with_notices(notices)
        .with_scope(scope)
        // The plugin says when the prompt line has the corner. A value that is no flag
        // counts as no corner: the row then shows the scope, which is never wrong.
        .with_corner(ctx.env.flag(Var::Corner).unwrap_or(false))
        .with_settings(result.settings.clone())
        .with_model(result.settings.as_ref())
        .with_zone(ctx.time_zone.clone())
        .with_file_links(!ctx.term.ssh)
        .with_call_files((!ctx.term.ssh).then(|| follow::call_files::dir_in(ctx.dirs.runtime())));
    if reader.is_some() {
        view = view.with_input();
    }
    // NOTE: a reply has no first line: the prompt corner showed the scope and the mode
    // (`DECISIONS.md`). A line comes only when the terminal's conversation changed. It
    // comes from the prompt.send result, so it stands before the first event; the
    // follow loop writes it in its first frame (DV4, DV52).
    if let Some(line) = first {
        let step = view.route_row(&line, size);
        out.err(&step.err);
        out.out(&step.out)?;
    }
    // NOTE: at most once a day for each repository; efrd decides (DV53).
    if let Some(hint) = result.route.as_ref().and_then(|route| route.hint.as_ref()) {
        let line = route::hint_line(hint, ctx.home.as_deref(), glyphs);
        let step = view.event_row(&line, size);
        out.err(&step.err);
        out.out(&step.out)?;
    }
    if result.queued {
        view.queue();
        let step = view.note("queued behind the running turn", size);
        out.err(&step.err);
        out.out(&step.out)?;
    }
    if view.has_row() {
        queue_behind(ctx, &client, out, &mut view, &compose, conversation, queued).await?;
    }
    view.start();
    let after = Seq::new(result.seq.get().saturating_sub(1));
    let target = Target { conversation, turn: result.turn_id, after };
    let row = reader.take().map(|reader| Row { compose, reader, origin });
    let followed = follow::follow(ctx, &client, out, &mut view, target, row).await;
    // NOTE: also when the follow ends with an error: the turn ran in the mode.
    if let Some(mode) = view.carried_mode() {
        crate::mode_file::hand_over(ctx, mode).await;
    }
    followed?;
    Ok(conversation)
}

/// Queues the prompts of `queued` behind the followed one in `conversation`, as Tab in
/// the input row does, so the view follows each one after the turn before it. When
/// efrd refuses one, it and those after it go into the row, and a note says why.
async fn queue_behind(
    ctx: &Context,
    client: &Client,
    out: &mut Output,
    view: &mut TurnView,
    compose: &Compose,
    conversation: ConversationId,
    queued: &mut VecDeque<String>,
) -> Result<(), CliError> {
    let size = ctx.screen.size();
    while let Some(text) = queued.front() {
        let (words, prompt) = compose.prompt(ctx, conversation, text);
        for note in &words.notes {
            let step = view.event_row(&[(note.clone(), Tone::Attention)], size);
            out.err(&step.err);
            out.out(&step.out)?;
        }
        let sent = prompt.text.clone();
        let failure = match attach::send(ctx, client, prompt, &words).await {
            Ok(result) => {
                queued.pop_front();
                view.queued_prompt(result.turn_id, sent, false);
                continue;
            }
            Err(failure) => failure,
        };
        let step = match failure {
            Failure::NotAttached(note) => view.event_row(&[(note, Tone::Attention)], size),
            Failure::Lost => view.note(&format!("not queued: {}", CliError::UploadLost), size),
            Failure::Client(ClientError::Server { body }) => {
                view.note(&format!("not queued: {}", format::one_line(&body.message)), size)
            }
            Failure::Client(error) => return Err(error.into()),
        };
        for text in queued.drain(..) {
            view.row_append(&text);
        }
        out.err(&step.err);
        out.out(&step.out)?;
    }
    Ok(())
}

/// Sends `prompt` with the files that its `words` name, without following the turn. A
/// file that cannot attach sends nothing, and its note goes to stderr. A conversation
/// that the prompt names by the start of its id is found first: a start that matches
/// none or more than one sends nothing.
pub(crate) async fn send_prompt(
    ctx: &Context,
    out: &mut Output,
    client: &Client,
    prompt: Prompt,
    words: &Words,
) -> Result<PromptSendResult, CliError> {
    let conversation_id = match &prompt.conversation {
        Some(named) => Some(named.id(client).await?),
        None => None,
    };
    let params = PromptSend {
        command_id: ctx.command_id(),
        conversation_id,
        new_conversation: prompt.new_conversation,
        text: words.sent_text(&prompt.text),
        context: Some(prompt.context),
        last_command: prompt.last_command.map(LastCommand::into_string),
        recent_commands: prompt.recent_commands,
        settings: prompt.settings,
        attachments: Vec::new(),
    };
    match attach::send(ctx, client, params, words).await {
        Ok(result) => Ok(result),
        Err(Failure::NotAttached(note)) => {
            warn(ctx, out, &[note]);
            Err(CliError::NotAttached)
        }
        Err(Failure::Lost) => Err(CliError::UploadLost),
        Err(Failure::Client(error)) => Err(error.into()),
    }
}

/// Writes `notes` to stderr in the `warning` role, one row each, such as `not
/// attached: @src is a directory`.
fn warn(ctx: &Context, out: &mut Output, notes: &[String]) {
    if notes.is_empty() {
        return;
    }
    let options = ctx.render_options(effective_width(ctx.screen.size()));
    for note in notes {
        out.err(&format!("{}\n", format::paint(note, Tone::Attention, &options)));
    }
}

/// The `↪` line of a reply whose prompt changed the terminal's conversation (TM-Scope
/// 19), for a window with `options`; `None` when the conversation did not change, for a
/// prompt from no terminal, and for a terminal's first prompt. A pick-up names the mode
/// of its turn when the plugin says that the corner showed another one
/// (`EFR_SHOWN_MODE`, LN8-Pickup).
fn first_line(ctx: &Context, result: &PromptSendResult, options: &RenderOptions) -> Option<Pieces> {
    let route = result.route.as_ref()?;
    let switch = route.switch.as_ref()?;
    let runs_as = result
        .settings
        .as_ref()
        .and_then(|settings| crate::mode_file::runs_as(settings, shown_mode(ctx)));
    Some(route::switch_line(
        switch,
        &route.scope,
        ctx.clock.now(),
        ctx.home.as_deref(),
        runs_as,
        options,
    ))
}

/// The mode that the prompt corner showed when the prompt went (`EFR_SHOWN_MODE`);
/// `None` without the variable or with a word that is no mode.
fn shown_mode(ctx: &Context) -> Option<Mode> {
    ctx.env.var(Var::ShownMode).ok().flatten()?.parse().ok()
}

/// Adds `text` to the running turn of the conversation that `conversation` names (its
/// id or the start of it), or of the terminal's active one.
async fn steer(
    ctx: &Context,
    out: &mut Output,
    conversation: Option<&str>,
    context: &ShellContext,
    origin: Origin,
    text: String,
) -> Result<(), CliError> {
    let tty = context.tty.as_deref();
    if conversation.is_none() && tty.is_none() {
        return Err(CliError::SteerNeedsConversation);
    }
    let attaches = attach::names_file(ctx, &context.pwd, &text);
    let client = ctx.connect(origin, tty).await?;
    let conversation_id = match (conversation, tty) {
        (Some(query), _) => history::resolve(&client, query).await?,
        (None, Some(tty)) => active_conversation(&client, tty).await?,
        (None, None) => return Err(CliError::SteerNeedsConversation),
    };
    let method = Method::TurnSteer(TurnSteer {
        command_id: ctx.command_id(),
        conversation_id,
        turn_id: None,
        text,
        if_late: None,
    });
    let _: TurnSteerResult = client.call(method).await?;
    let size = ctx.screen.size();
    let options = ctx.render_options(effective_width(size));
    let mut line = String::new();
    if attaches {
        line.push_str(&render_trace(attach::STEER_NOTE, &options));
    }
    line.push_str(&render_trace("steered the running turn", &options));
    if options.is_terminal() {
        out.out(&line)
    } else {
        out.err(&line);
        Ok(())
    }
}

/// The current conversation of `tty`: the one of its last prompt, `,new` or resume.
/// efrd answers the `tty` filter with that terminal's conversations, the current one
/// first, in one page; an older efrd ignores it and lists every conversation, which
/// the scan of the pages reads as before.
pub(crate) async fn active_conversation(
    client: &Client,
    tty: &str,
) -> Result<ConversationId, CliError> {
    let mut cursor = None;
    for _ in 0..MAX_PAGES {
        let method = Method::ConversationsList(ConversationsList {
            cursor: cursor.take(),
            limit: Some(PAGE),
            tty: Some(tty.to_owned()),
        });
        let page: ConversationsListResult = client.call(method).await?;
        if let Some(found) =
            page.conversations.iter().find(|summary| summary.tty.as_deref() == Some(tty))
        {
            return Ok(found.id);
        }
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    Err(CliError::NoActiveConversation { tty: tty.to_owned() })
}

/// The shell context to send: the plugin's, given as JSON with the name of the
/// argument or variable it came from, or, typed by hand, the working directory and the
/// terminal on stdin. Either way its desktop variables are the six names of this
/// process's environment ([`Context::desktop`]), which the shell passed on, never
/// what the JSON says.
fn shell_context(
    ctx: &Context,
    json: Option<(&'static str, String)>,
) -> Result<ShellContext, CliError> {
    let mut context = match json {
        Some((input, json)) => serde_json::from_str(&json)
            .map_err(|source| CliError::InvalidContext { input, source })?,
        None => {
            let mut context = ShellContext::new(ctx.cwd.clone().unwrap_or_default());
            context.tty.clone_from(&ctx.tty);
            // NOTE: typed by hand in a terminal, the shell is efr's parent when it runs
            // on the same terminal (VR1-9); efrd then lets the slot go once it ends.
            context.shell_pid = ctx.tty.as_deref().and_then(shell::parent_on);
            context
        }
    };
    context.desktop.clone_from(&ctx.desktop);
    Ok(context)
}

/// The origin a connection announces: the shell when the plugin sent its context,
/// otherwise `efr` used by hand or from a script.
fn origin_of(from_plugin: bool) -> Origin {
    if from_plugin { Origin::Shell } else { Origin::Cli }
}

/// The prompt words joined with single spaces, as the shell split them.
fn prompt_text(words: &[String]) -> String {
    words.join(" ")
}

#[cfg(test)]
mod tests;
