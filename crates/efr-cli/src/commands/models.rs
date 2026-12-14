//! `efr models` (TM-Commands frame 2, LN7-Models): the daemon's model list, grouped by
//! account the way `,model` takes them, in the order of `catalogs` (by kind, as `efr
//! status` and the phone show them; a signed-out account stands inside its kind). Each
//! account has a head, `work · anthropic-api · from the backend, fetched 5m ago`, and a
//! row for each model: `*` before the default, the id, the window (and the largest one
//! that the config's list of models can set), muted, and the efforts, muted, with the
//! model's default effort underlined. An account that logged out keeps its head with
//! `signed out`, and its rows are muted. A last muted line says what the marks mean and
//! how `,model` picks one. A turn on a model goes to the first account with a login that
//! lists it. With `--names`, only the ids, each once, one per line, which the zsh plugin
//! completes `,model` from.
//!
//! When this terminal has a `,model` pick (`EFR_TERMINAL_MODEL`, which the plugin
//! exports while the pick is set), each row has a second mark column: `+` before the
//! model of the pick, found as `efr settings` finds it, so `*+` marks a model that is
//! both. The legend is then two rows, the marks and then how to pick or clear the
//! choice (LN7-Models). With no pick the rows have one mark column and the legend one
//! row, as before.
//!
//! The daemon lists the models of the accounts with a login; `admin.status` names the
//! accounts that logged out, so the listing asks for it too. A daemon that cannot
//! answer it leaves those out.

use std::fmt::Write as _;

use jiff::Timestamp;
use unicode_width::UnicodeWidthStr as _;

use efr_protocol::{
    AdminStatus, AdminStatusResult, Method, ModelInfo, ModelSource, ModelsList, ModelsListResult,
    Origin,
};
use efr_render::{Attrs, RenderOptions, Role};
use efr_stdx::env::Var;

use crate::cli::ModelsArgs;
use crate::commands::settings::find_model;
use crate::context::Context;
use crate::error::CliError;
use crate::format::accounts::account_of;
use crate::format::context::count;
use crate::format::status::{origin, separator};
use crate::format::{self, Tone, accounts, paint};
use crate::live::effective_width;
use crate::output::Output;

/// The provider whose models `[anthropic] models` adds.
const ANTHROPIC: &str = "anthropic-api";

/// The narrowest column of the ids, so the blocks of the accounts line up.
const ID_COLUMNS: usize = 17;

/// The narrowest column of the windows, so the blocks of the accounts line up.
const WINDOW_COLUMNS: usize = 14;

pub(crate) async fn run(
    ctx: &Context,
    out: &mut Output,
    args: &ModelsArgs,
) -> Result<(), CliError> {
    let client = ctx.connect(Origin::Cli, None).await?;
    let list: ModelsListResult = client.call(Method::ModelsList(ModelsList {})).await?;
    if args.names {
        return out.out(&names(&list));
    }
    let signed_out =
        match client.call::<AdminStatusResult>(Method::AdminStatus(AdminStatus {})).await {
            Ok(status) => status
                .providers
                .into_iter()
                .filter(|provider| !provider.logged_in && provider.provider.contains('.'))
                .map(|provider| provider.provider)
                .collect(),
            Err(error) => {
                tracing::debug!(error = %error, "the accounts that logged out could not be read");
                Vec::new()
            }
        };
    // NOTE: a value that is not UTF-8 counts as no pick: the mark is a hint, and the
    // list still shows.
    let terminal = ctx.env.var(Var::TerminalModel).ok().flatten();
    let options = ctx.render_options(effective_width(ctx.screen.size()));
    out.out(&listing(&list, &signed_out, terminal.as_deref(), ctx.clock.now(), &options))
}

/// What `,model` takes, one on each line, for the completion of the zsh plugin: each id
/// once, in the order of the list, then each model of an account with a login as
/// `account/model`, such as `b/gpt-6.1-sol`, the way `,model` names an account. An
/// account that shares its name with another provider of the list gets its full id
/// (`openai-api.work/gpt-6.1`), which `,model` takes. A signed-out account gets no
/// entry: a turn on it fails until a login.
pub(crate) fn names(list: &ModelsListResult) -> String {
    let providers = accounts::listed_providers(list);
    let ids: Vec<&str> = providers.iter().map(String::as_str).collect();
    let mut seen = std::collections::HashSet::new();
    let bare = list
        .models
        .iter()
        .filter(|model| seen.insert(format::one_line(&model.id)))
        .map(|model| format!("{}\n", format::one_line(&model.id)));
    let signed_out = |id: &str| {
        list.catalogs
            .iter()
            .any(|catalog| catalog.signed_out && catalog.provider.as_deref() == Some(id))
    };
    let usable: Vec<(&str, &ModelInfo)> = list
        .models
        .iter()
        .filter_map(|model| Some((model.provider.as_deref()?, model)))
        .filter(|(provider, _)| !signed_out(provider))
        .collect();
    // NOTE: with one account the bare ids say it all.
    let kinds: std::collections::HashSet<&str> = usable.iter().map(|(id, _)| *id).collect();
    let mut named = std::collections::HashSet::new();
    let accounts: Vec<String> = usable
        .iter()
        .filter(|_| kinds.len() > 1)
        .map(|(provider, model)| {
            format!("{}/{}", accounts::command_name(provider, &ids), format::one_line(&model.id))
        })
        .filter(|name| named.insert(name.clone()))
        .map(|name| format!("{name}\n"))
        .collect();
    bare.chain(accounts).collect()
}

/// One account of the listing: its provider id and its models.
struct Account<'a> {
    provider: Option<&'a str>,
    models: Vec<&'a ModelInfo>,
    signed_out: bool,
}

/// The marks before the id of a model row.
#[derive(Clone, Copy)]
struct Marks<'a> {
    /// This terminal has a `,model` pick: each row has the column of `+`.
    picked: bool,
    /// The model of the pick, when the list has it.
    model: Option<&'a ModelInfo>,
}

/// The listing: a block for each account at `now`, apart by a blank line, then the
/// muted rows of the marks. `signed_out` names the accounts that logged out, and
/// `terminal` is this terminal's `,model` pick.
pub(crate) fn listing(
    list: &ModelsListResult,
    signed_out: &[String],
    terminal: Option<&str>,
    now: Timestamp,
    options: &RenderOptions,
) -> String {
    let marks = Marks {
        picked: terminal.is_some(),
        model: terminal.and_then(|value| find_model(value, &list.models)),
    };
    let fallback = list.catalog.as_ref().and_then(|catalog| catalog.provider.as_deref());
    // NOTE: efrd marks an account that `[accounts]` names with no login in `models.list`;
    // an older one lists only the accounts with a login, and `admin.status` names the
    // others.
    let is_out = |provider: Option<&str>| {
        provider.is_some_and(|id| {
            signed_out.iter().any(|out| out == id)
                || list
                    .catalogs
                    .iter()
                    .any(|catalog| catalog.signed_out && catalog.provider.as_deref() == Some(id))
        })
    };
    let mut accounts: Vec<Account<'_>> = Vec::new();
    for model in &list.models {
        let provider = model.provider.as_deref().or(fallback);
        match accounts.iter_mut().find(|account| account.provider == provider) {
            Some(account) => account.models.push(model),
            None => {
                let signed_out = is_out(provider);
                accounts.push(Account { provider, models: vec![model], signed_out });
            }
        }
    }
    // An account whose list did not come yet has no model. It keeps its head, which says
    // where its list stands, so the command never prints nothing for a login.
    for catalog in list.catalogs.iter().chain(&list.catalog) {
        let provider = catalog.provider.as_deref();
        if !accounts.iter().any(|account| account.provider == provider) {
            accounts.push(Account { provider, models: Vec::new(), signed_out: is_out(provider) });
        }
    }
    for id in signed_out {
        if !accounts.iter().any(|account| account.provider == Some(id.as_str())) {
            accounts.push(Account { provider: Some(id), models: Vec::new(), signed_out: true });
        }
    }
    // NOTE: the order of `catalogs`, so an account with no list yet stands where efrd
    // puts it, inside its kind (TM-Commands 2), as in `efr status`.
    let order: Vec<&str> = list
        .catalogs
        .iter()
        .chain(&list.catalog)
        .map(|catalog| catalog.provider.as_deref().unwrap_or(""))
        .collect();
    efr_protocol::order_by_list(&mut accounts, |account| account.provider.unwrap_or(""), &order);
    let mut out = String::new();
    for account in &accounts {
        block(&mut out, list, account, marks, now, options);
        out.push('\n');
    }
    if !list.models.is_empty() {
        for row in legend(&accounts, marks.picked, options) {
            let _ = writeln!(out, "{}", paint(&row, Tone::Dim, options));
        }
    } else if out.ends_with("\n\n") {
        // No model, so no legend: the blank line that stands before it goes too.
        out.pop();
    }
    out
}

/// The block of one account: its head, then a row for each of its models.
fn block(
    out: &mut String,
    list: &ModelsListResult,
    account: &Account<'_>,
    marks: Marks<'_>,
    now: Timestamp,
    options: &RenderOptions,
) {
    let dot = separator(options);
    let catalog = match account.provider {
        Some(id) => list
            .catalogs
            .iter()
            .chain(&list.catalog)
            .find(|catalog| catalog.provider.as_deref() == Some(id)),
        None => list.catalog.as_ref(),
    };
    match account.provider {
        Some(id) => {
            let name = account_of(id);
            // NOTE: the kind in words, as `efr status` names it (TM-Commands 2), and the
            // user's own name of the account from `[accounts.labels]` after it.
            let mut kind = accounts::kind_words(id);
            let label = catalog.and_then(|catalog| catalog.label.as_deref()).map(format::one_line);
            if let Some(label) = label.filter(|label| *label != name) {
                let _ = write!(kind, "{dot}{label}");
            }
            out.push_str(&paint(&name, Tone::TextBold, options));
            out.push(' ');
            let dot = dot.trim_start();
            if account.signed_out {
                out.push_str(&paint(
                    &format!("{dot}{kind} {}", dot.trim_end()),
                    Tone::Dim,
                    options,
                ));
                out.push(' ');
                out.push_str(&paint("signed out", Tone::Attention, options));
            } else {
                let mut rest = format!("{dot}{kind}");
                if let Some(catalog) = catalog {
                    let _ = write!(rest, " {dot}{}", origin(catalog, now));
                }
                out.push_str(&paint(&rest, Tone::Dim, options));
            }
            out.push('\n');
        }
        // NOTE: an older daemon names no provider: the head says where the list came from.
        None => {
            if let Some(catalog) = catalog {
                let _ = writeln!(out, "{}", paint(&origin(catalog, now), Tone::Dim, options));
            }
        }
    }
    let ids: Vec<String> = account.models.iter().map(|model| format::one_line(&model.id)).collect();
    let windows: Vec<String> = account.models.iter().map(|model| window(model)).collect();
    let id_width = ids.iter().map(|id| id.width()).max().unwrap_or(0).max(ID_COLUMNS);
    let window_width =
        windows.iter().map(|window| window.width()).max().unwrap_or(0).max(WINDOW_COLUMNS);
    for ((model, id), window) in account.models.iter().zip(&ids).zip(&windows) {
        let mut pieces: Vec<(String, Ink)> = Vec::new();
        let mark = |on: bool, glyph: &str| {
            if on { (glyph.to_owned(), Ink::Mark) } else { (" ".to_owned(), Ink::Text) }
        };
        pieces.push(mark(model.default, "*"));
        if marks.picked {
            pieces.push(mark(marks.model.is_some_and(|picked| std::ptr::eq(picked, *model)), "+"));
        }
        pieces.push((format!(" {id}{}  ", " ".repeat(id_width - id.width())), Ink::Text));
        pieces.push((format!("{window}{}  ", " ".repeat(window_width - window.width())), Ink::Dim));
        pieces.extend(efforts(model));
        match model.source {
            ModelSource::Builtin => {}
            ModelSource::Config => {
                pieces.push((format!("{dot}from {}", config_table(account.provider)), Ink::Dim));
            }
            _ => pieces.push((format!("{dot}from elsewhere"), Ink::Dim)),
        }
        if account.signed_out {
            // NOTE: the rows of an account that logged out are muted, with no marks.
            let text: String = pieces.iter().map(|(text, _)| text.as_str()).collect();
            let _ = writeln!(out, "{}", paint(&text, Tone::Dim, options));
            continue;
        }
        for (text, ink) in &pieces {
            out.push_str(&match ink {
                Ink::Text => paint(text, Tone::Text, options),
                Ink::Dim => paint(text, Tone::Dim, options),
                Ink::Mark => options.paint_with(Role::Accent, Attrs::BOLD, text),
                Ink::DefaultEffort => options.paint_with(Role::Text, UNDERLINE, text),
            });
        }
        out.push('\n');
    }
}

/// How a piece of a model row looks (LN7-Models): the marks in the accent colour and
/// bold, the id in the text colour, the window and the efforts muted, and the default
/// effort underlined in the text colour.
#[derive(Clone, Copy)]
enum Ink {
    Text,
    Dim,
    Mark,
    DefaultEffort,
}

/// The underline of the default effort.
const UNDERLINE: Attrs = Attrs { underline: true, ..Attrs::NONE };

/// The efforts of `model`: `efforts` and each effort muted, with the model's default
/// effort underlined in the text colour; `no efforts` for a model of the catalog that
/// takes none, `efforts unknown` for one that efr does not know.
fn efforts(model: &ModelInfo) -> Vec<(String, Ink)> {
    if model.efforts.is_empty() {
        let words = match model.source {
            ModelSource::Builtin => "no efforts",
            _ => "efforts unknown",
        };
        return vec![(words.to_owned(), Ink::Dim)];
    }
    let mut pieces = vec![("efforts".to_owned(), Ink::Dim)];
    for effort in &model.efforts {
        let effort = format::one_line(effort);
        pieces.push((" ".to_owned(), Ink::Dim));
        let default = model.default_effort.as_deref() == Some(effort.as_str());
        pieces.push((effort, if default { Ink::DefaultEffort } else { Ink::Dim }));
    }
    pieces
}

/// The muted last rows: what the marks and the underline mean, and how `,model` picks a
/// model, with the first model that is not the default as the example. Its account has
/// the name that `,model` takes (`accounts::command_name`). With no pick (`picked` is
/// false) it is one row; with a pick, two (LN7-Models): the marks, with `+` for this
/// terminal, then how to pick and how `,model default` clears the choice.
fn legend(accounts: &[Account<'_>], picked: bool, options: &RenderOptions) -> Vec<String> {
    let dot = separator(options);
    let ids: Vec<&str> = accounts.iter().filter_map(|account| account.provider).collect();
    let example = accounts.iter().filter(|account| !account.signed_out).find_map(|account| {
        let model = account.models.iter().find(|model| !model.default)?;
        let id = format::one_line(&model.id);
        Some(match account.provider {
            Some(provider) => format!("{}/{id}", accounts::command_name(provider, &ids)),
            None => id,
        })
    });
    let picks = example.map(|example| format!(",model {example} picks one"));
    if !picked {
        let mut line = format!("* the default{dot}underlined: the default effort");
        if let Some(picks) = picks {
            let _ = write!(line, "{dot}{picks}");
        }
        return vec![line];
    }
    let marks = format!(
        "* the default of config.toml{dot}+ this terminal (,model){dot}underlined: the default \
         effort"
    );
    let clears = ",model default clears the choice";
    let how = match picks {
        Some(picks) => format!("{picks}{dot}{clears}"),
        None => clears.to_owned(),
    };
    vec![marks, how]
}

/// The config's list of models of `provider` (or of its kind, for an account), which
/// adds the models that its catalog does not hold. An older daemon names no provider;
/// it runs only OpenAI.
fn config_table(provider: Option<&str>) -> &'static str {
    match provider.map(efr_protocol::provider_kind) {
        Some(ANTHROPIC) => "[anthropic] models",
        _ => "[openai] models",
    }
}

/// The window of `model`, such as `272k (up to 872k)`, or `window unknown`.
fn window(model: &ModelInfo) -> String {
    match (model.context_window, model.max_context_window) {
        (Some(window), Some(max)) if max > window => {
            format!("{} (up to {})", count(window), count(max))
        }
        (Some(window), _) => count(window),
        (None, _) => "window unknown".to_owned(),
    }
}

#[cfg(test)]
mod tests;
