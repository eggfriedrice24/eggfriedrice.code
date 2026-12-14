//! Runs one parsed command line: gathers the context, dispatches to the command, and
//! turns the outcome into an exit code and, on failure, a message on stderr
//! (TM-Endings 14): `efr:` in `error` bold and the message in `text`, then, 2 columns
//! in on a row of its own, what fixes it: a command in `code`, or a muted sentence.

use efr_render::{Glyphs, RenderOptions};

use crate::cli::{Cli, Command};
use crate::commands::{
    away, compact, config, context, conversation, copy, device, diff, history, jobs, login, logout,
    models, new, paths, project, push, resume, sandbox, search, send, settings, shell, status,
    undo, warm,
};
use crate::context::Context;
use crate::error::{CliError, Exit};
use crate::format::{self, Tone};
use crate::output::Output;
use crate::terminal::TermFacts;

/// The runtime `efr` runs on: one thread. A command waits on one socket and, at most,
/// the key thread, so more workers would only be idle threads in every `,` line; the
/// file work goes to the blocking pool, which starts its threads on demand.
pub(crate) fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()
}

/// Runs `cli` in this process.
pub(crate) async fn main(cli: Cli, term: TermFacts) -> Exit {
    let mut out = Output::process();
    let options = stderr_options(&term, None);
    match Context::from_process(term).await {
        Ok(ctx) => run(&cli.command, &ctx, &mut out).await,
        Err(error) => match &cli.command {
            Command::Search(args) if args.is_hidden() => {
                search::without_context(args, &error, &mut out)
            }
            // NOTE: on any fault `efr notice` writes nothing, so the plugin prints the
            // plain text of its lines.
            Command::Notice(_) => Exit::DaemonError,
            _ => report(&error, &mut out, efr_config::DEFAULT_PROVIDER, &options),
        },
    }
}

/// Runs `command` with `ctx`, writing to `out`.
pub(crate) async fn run(command: &Command, ctx: &Context, out: &mut Output) -> Exit {
    // `config show` lists the warnings itself, and the forms of `efr search` that fzf
    // runs write nothing to stderr, which fzf would draw over its rows.
    let quiet = command.is_quiet();
    if !matches!(command, Command::Config(_)) && !quiet {
        for warning in &ctx.settings.warnings {
            out.err(&format!("efr: warning: {}\n", format::one_line(&warning.to_string())));
        }
    }
    let result = match command {
        Command::Send(args) => Box::pin(send::run(ctx, out, args)).await,
        Command::New(args) => Box::pin(new::run(ctx, out, args)).await,
        Command::Status => status::run(ctx, out).await,
        Command::History(args) => history::run(ctx, out, args).await,
        Command::Copy(args) => copy::run(ctx, out, args).await,
        Command::Resume(args) => resume::run(ctx, out, args).await,
        Command::Conversation(command) => conversation::run(ctx, out, command).await,
        Command::Search(args) => search::run(ctx, out, args).await,
        Command::Diff(args) => diff::run(ctx, out, args).await,
        Command::Undo(args) => Box::pin(undo::run(ctx, out, args)).await,
        Command::Compact(args) => compact::run(ctx, out, args).await,
        Command::Context(args) => context::run(ctx, out, args).await,
        Command::Away(args) => away::run(ctx, out, args).await,
        Command::Jobs(args) => Box::pin(jobs::run(ctx, out, args)).await,
        Command::Shell(args) => Box::pin(shell::run(ctx, out, args)).await,
        Command::Settings(args) => settings::run(ctx, out, args).await,
        Command::Models(args) => models::run(ctx, out, args).await,
        Command::Login(command) => login::run(ctx, out, command).await,
        Command::Logout(args) => logout::run(ctx, out, args).await,
        Command::Config(command) => config::run(ctx, out, command).await,
        Command::Paths(args) => paths::run(ctx, out, args).await,
        Command::Project(command) => project::run(ctx, out, command).await,
        Command::Sandbox(command) => sandbox::run(ctx, out, command).await,
        Command::Device(command) => Box::pin(device::run(ctx, out, command)).await,
        Command::Push(command) => push::run(ctx, out, command).await,
        Command::Warm(args) => warm::run(ctx, args).await,
        Command::Clip(args) => crate::clip::run(ctx, out, args).await,
        Command::Notice(args) => history::notice::run(ctx, out, args).await,
    };
    match result {
        Ok(()) => Exit::Success,
        Err(error) if quiet => error.exit(),
        Err(error) => {
            let options = stderr_options(&ctx.term, Some(&ctx.settings));
            report(&error, out, ctx.settings.provider(), &options)
        }
    }
}

/// The options for efr's own lines on stderr: the colours of the terminal and of
/// `settings`, when stderr is a terminal; plain otherwise.
fn stderr_options(term: &TermFacts, settings: Option<&crate::settings::Settings>) -> RenderOptions {
    let options = match settings {
        Some(settings) => term.render_options(80, settings),
        None => RenderOptions::new(80)
            .with_colour(term.colour())
            .with_width_method(term.width_method())
            .with_glyphs(Glyphs::for_locale(term.utf8)),
    };
    options.with_terminal(term.formats_stderr())
}

/// Writes the message for `error`, unless it needs none, and returns its exit code. A
/// login fix names the login of `provider`.
fn report(error: &CliError, out: &mut Output, provider: &str, options: &RenderOptions) -> Exit {
    if !error.is_silent() {
        out.err(&message_for(error, provider, options));
    }
    error.exit()
}

/// `efr: ` and the error with its sources on one line, then the fix 2 columns in on a
/// line of its own when there is one, with the default provider in a login fix; plain.
#[cfg(test)]
pub(crate) fn message(error: &CliError) -> String {
    message_for(error, efr_config::DEFAULT_PROVIDER, &RenderOptions::new(80).with_terminal(false))
}

/// `efr: ` and the error with its sources on one line, then the fix 2 columns in on a
/// line of its own when there is one; a login fix names the login of `provider`. The
/// rows are whole: a terminal wraps a long one, and a copy of the fix stays one line.
pub(crate) fn message_for(error: &CliError, provider: &str, options: &RenderOptions) -> String {
    let text = efr_stdx::with_causes(error);
    // NOTE: a refused icon names the icon as the user typed it, and the joiner of 👩‍💻
    // is what the message is about.
    let text = match error {
        CliError::IconRefused { .. } => format::one_line_words(&text),
        _ => format::one_line(&text),
    };
    let mut out = format::paint("efr:", Tone::FailureBold, options);
    out.push_str(&format::paint(&format!(" {text}"), Tone::Text, options));
    out.push('\n');
    if let Some(fix) = error.hint_for(provider) {
        out.push_str("  ");
        for (text, tone) in fix.pieces() {
            out.push_str(&format::paint(&text, tone, options));
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests;
