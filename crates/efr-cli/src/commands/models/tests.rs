use efr_protocol::{
    AdminStatusResult, CatalogOrigin, CatalogStatus, Method, ModelInfo, ModelSource,
    ModelsListResult, Origin, ProviderStatus,
};
use efr_render::{Glyphs, RenderOptions};
use efr_test_support::design::{Depth, Frame, assert_rows, check_rows_where, soft_wrap};
use jiff::SignedDuration;
use pretty_assertions::assert_eq;

use super::{listing, names};
use crate::error::Exit;
use crate::run;
use crate::terminal::TermFacts;
use crate::testing::{TestEnv, bare, capture, command, design_options, models, now};

/// The listing in a pipe: no colour, no underline.
fn plain(list: &ModelsListResult, signed_out: &[String]) -> String {
    listing(list, signed_out, None, now(), &RenderOptions::new(100).with_terminal(false))
}

/// A model of the catalog of `provider` with a window of 200k and the efforts `efforts`,
/// whose default effort is the last one.
fn claude(id: &str, provider: &str, efforts: &[&str]) -> ModelInfo {
    ModelInfo {
        id: id.to_owned(),
        provider: Some(provider.to_owned()),
        efforts: efforts.iter().map(|effort| (*effort).to_owned()).collect(),
        default_effort: efforts.last().map(|effort| (*effort).to_owned()),
        default: false,
        source: ModelSource::Builtin,
        context_window: Some(200_000),
        max_context_window: None,
        prefer_websockets: false,
        legacy: false,
    }
}

/// The list of TM-Commands frame 2: the work account of `anthropic-api` with three
/// models, an account `personal` that logged out with two, and the ChatGPT account `b`
/// with one.
fn accounts() -> ModelsListResult {
    const EFFORTS: [&str; 3] = ["low", "medium", "high"];
    let catalog = |provider: &str, origin, minutes| CatalogStatus {
        provider: Some(provider.to_owned()),
        origin,
        fetched_at: Some(now() - SignedDuration::from_mins(minutes)),
        label: None,
        signed_out: false,
        limits: None,
    };
    let work = "anthropic-api.work";
    let personal = "anthropic-api.personal";
    ModelsListResult {
        models: vec![
            ModelInfo { default: true, ..claude("claude-opus-5-5", work, &EFFORTS) },
            claude("claude-sonnet-5", work, &EFFORTS),
            claude("claude-haiku-4-5", work, &[]),
            claude("claude-opus-5-5", personal, &EFFORTS),
            claude("claude-sonnet-5", personal, &EFFORTS),
            ModelInfo {
                id: "gpt-5.5".to_owned(),
                efforts: ["minimal", "low", "medium", "high", "xhigh"].map(str::to_owned).into(),
                default_effort: Some("medium".to_owned()),
                context_window: Some(272_000),
                max_context_window: Some(872_000),
                ..claude("", "openai-subscription.b", &[])
            },
        ],
        catalog: Some(catalog(work, CatalogOrigin::Backend, 5)),
        catalogs: vec![
            catalog(work, CatalogOrigin::Backend, 5),
            catalog("openai-subscription.b", CatalogOrigin::Cache, 125),
        ],
    }
}

fn personal() -> Vec<String> {
    vec!["anthropic-api.personal".to_owned()]
}

/// TM-Commands frame 2, rows 1 to 13 (row 0 and row 14 are the user's prompt), in the
/// three depths: a terminal with no `,model` pick (T14). The rows of the models of the
/// accounts with a login compare by their text: LN7-Models draws their look in 0.0.17
/// (the marks bold, the window and the efforts muted), and
/// `a_pick_marks_its_model_as_ln7_models_draws_it` checks that look cell by cell. The
/// heads, the muted rows of the account that logged out and the legend keep their look.
#[test]
fn efr_models_is_the_design() {
    /// The rows of the check that are model rows of an account with a login.
    const MODEL_ROWS: [usize; 4] = [1, 2, 3, 10];
    let frame = Frame::load("TM-Commands", 2).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let out = listing(&accounts(), &personal(), None, now(), &options);
        let text_only = |row: usize, _| MODEL_ROWS.contains(&row);
        if let Err(problem) = check_rows_where(&frame, 1..=13, &out, depth, text_only) {
            panic!("the output differs from the design: {problem}");
        }
    }
}

/// The list of LN7-Models: the account `work` with three Claude models whose default
/// effort is `medium`, and the ChatGPT account `b` with one.
fn ln7_models() -> ModelsListResult {
    let mut list = accounts();
    list.models.retain(|model| model.provider.as_deref() != Some("anthropic-api.personal"));
    for model in &mut list.models {
        if !model.efforts.is_empty() && model.id.starts_with("claude") {
            model.default_effort = Some("medium".to_owned());
        }
    }
    list
}

/// LN7-Models frames 1 to 4 (rows 1 to 10 at 100 columns, 1 to 15 at 60, where the
/// terminal wraps the long rows) and frame 5 in ASCII: the pick `claude-sonnet-5` gets
/// `+` in a column of its own, and the legend is two rows.
#[test]
fn a_pick_marks_its_model_as_ln7_models_draws_it() {
    for number in 1..=5 {
        let frame = Frame::load("LN7-Models", number).unwrap();
        let last = if frame.cols == 100 { 10 } else { 15 };
        let depths: &[Depth] =
            if frame.depth == Depth::NoColor { &[Depth::NoColor] } else { &Depth::ALL };
        for &depth in depths {
            let mut options = design_options(depth, frame.cols);
            if number == 5 {
                options = options.with_glyphs(&Glyphs::ASCII);
            }
            let out = listing(&ln7_models(), &[], Some("claude-sonnet-5"), now(), &options);
            assert_rows(&frame, 1..=last, &soft_wrap(&out, frame.cols), depth);
        }
    }
}

#[test]
fn a_model_that_is_the_default_and_the_pick_shows_both_marks() {
    let out = listing(&ln7_models(), &[], Some("claude-opus-5-5"), now(), &plain_options());
    assert!(out.contains("\n*+ claude-opus-5-5 "), "{out}");
    assert!(out.contains("\n   claude-sonnet-5 "), "{out}");
}

/// A pick of `account/model` marks the row of that account, not the first account
/// that lists the model.
#[test]
fn the_pick_of_an_account_marks_the_row_of_that_account() {
    let mut list = ln7_models();
    let mut other = list.models[1].clone();
    other.provider = Some("anthropic-api.home".to_owned());
    list.models.push(other);
    list.catalogs.push(CatalogStatus {
        provider: Some("anthropic-api.home".to_owned()),
        origin: CatalogOrigin::Builtin,
        fetched_at: None,
        label: None,
        signed_out: false,
        limits: None,
    });
    let out = listing(&list, &[], Some("home/claude-sonnet-5"), now(), &plain_options());
    let home = out.split_once("\nhome ").unwrap().1;
    assert!(home.contains("\n + claude-sonnet-5 "), "{out}");
    assert!(out.contains("\n   claude-sonnet-5 "), "the row of work has no +: {out}");
    // The same id with no account marks the first account that lists it, where a turn
    // on it goes.
    let out = listing(&list, &[], Some("claude-sonnet-5"), now(), &plain_options());
    assert_eq!(out.matches(" + claude-sonnet-5 ").count(), 1, "{out}");
    assert!(out.split_once("\nhome ").unwrap().0.contains(" + claude-sonnet-5 "), "{out}");
}

/// A pick that the list does not have, such as a model of an account that logged out
/// since, keeps the column and the two rows of the legend, with no `+`.
#[test]
fn a_pick_that_the_list_does_not_have_marks_no_row() {
    let out = listing(&ln7_models(), &[], Some("gone-model"), now(), &plain_options());
    assert!(!out.lines().any(|line| line.starts_with(" +") || line.starts_with("*+")), "{out}");
    assert!(out.contains("\n*  claude-opus-5-5 "), "{out}");
    assert!(out.ends_with(
        "* the default of config.toml · + this terminal (,model) · underlined: the default \
         effort\n,model work/claude-sonnet-5 picks one · ,model default clears the choice\n"
    ));
}

/// The options of a pipe.
fn plain_options() -> RenderOptions {
    RenderOptions::new(100).with_terminal(false)
}

#[test]
fn a_pipe_gets_the_same_rows_without_colour() {
    let out = plain(&accounts(), &personal());
    let terminal =
        listing(&accounts(), &personal(), None, now(), &design_options(Depth::Ansi16, 100));
    assert_eq!(out, bare(&terminal));
    assert!(!out.contains('\x1b'));
}

#[test]
fn the_listing_marks_the_default_and_names_the_efforts() {
    insta::assert_snapshot!(plain(&models(), &[]), @"
    openai · ChatGPT plan · from the backend, fetched 5m ago
    * gpt-5.5            272k (up to 872k)  efforts low medium high xhigh
      gpt-5.4            128k               efforts low medium high
      my-model           window unknown     efforts unknown · from [openai] models

    * the default · underlined: the default effort · ,model openai/gpt-5.4 picks one
    ");
}

#[test]
fn names_are_the_ids_alone() {
    assert_eq!(names(&models()), "gpt-5.5\ngpt-5.4\nmy-model\n");
}

/// With more than one account, the completion of `,model` also offers each model of an
/// account with a login as `account/model`; a signed-out account gets none.
#[test]
fn names_add_the_account_of_each_model_when_there_are_more_accounts() {
    let mut list = accounts();
    list.catalogs.push(CatalogStatus {
        provider: Some("anthropic-api.personal".to_owned()),
        origin: CatalogOrigin::Cache,
        fetched_at: None,
        label: None,
        signed_out: true,
        limits: None,
    });
    insta::assert_snapshot!(names(&list), @"
    claude-opus-5-5
    claude-sonnet-5
    claude-haiku-4-5
    gpt-5.5
    work/claude-opus-5-5
    work/claude-sonnet-5
    work/claude-haiku-4-5
    b/gpt-5.5
    ");
}

/// Two kinds with an account of the same name: `,model work/...` names neither of them
/// (`efr_protocol::provider_named`), so each gets its full id, and the entry works.
#[test]
fn an_account_name_that_two_kinds_share_gets_the_full_id() {
    let mut list = accounts();
    list.models.push(ModelInfo { id: "gpt-6.1".to_owned(), ..claude("", "openai-api.work", &[]) });
    let names = names(&list);
    for entry in ["anthropic-api.work/claude-opus-5-5", "openai-api.work/gpt-6.1", "b/gpt-5.5"] {
        assert!(names.lines().any(|line| line == entry), "{entry} in {names}");
    }
    assert!(!names.lines().any(|line| line.starts_with("work/")), "{names}");
    let models: Vec<ModelInfo> = list.models.clone();
    for entry in names.lines().filter(|line| line.contains('/')) {
        let (name, _) = entry.split_once('/').unwrap();
        assert!(efr_protocol::provider_named(name, &models).is_some(), "{entry} resolves");
    }
}

/// A label of `[accounts.labels]` stands after the kind in the head of its account.
#[test]
fn the_head_of_an_account_names_its_label() {
    let mut list = accounts();
    list.catalogs[1].label = Some("Home plan".to_owned());
    let out = plain(&list, &personal());
    assert!(
        out.contains("\nb · ChatGPT plan · Home plan · from the cache, fetched 2h 5m ago\n"),
        "{out}"
    );
}

#[test]
fn the_models_of_each_provider_with_a_login_are_listed_under_their_provider() {
    let status = |provider: &str| CatalogStatus {
        provider: Some(provider.to_owned()),
        origin: CatalogOrigin::Builtin,
        fetched_at: None,
        label: None,
        signed_out: false,
        limits: None,
    };
    let mut list = models();
    list.catalog = Some(status("openai-subscription"));
    list.catalogs = vec![status("openai-subscription"), status("openai-api")];
    list.models[0].provider = Some("openai-subscription".to_owned());
    list.models[1].provider = Some("openai-subscription".to_owned());
    list.models[2].provider = Some("openai-api".to_owned());
    let mut again = list.models[0].clone();
    again.provider = Some("openai-api".to_owned());
    again.default = false;
    list.models.push(again);

    insta::assert_snapshot!(plain(&list, &[]), @"
    openai · ChatGPT plan · built into efr
    * gpt-5.5            272k (up to 872k)  efforts low medium high xhigh
      gpt-5.4            128k               efforts low medium high

    openai-api · OpenAI API · built into efr
      my-model           window unknown     efforts unknown · from [openai] models
      gpt-5.5            272k (up to 872k)  efforts low medium high xhigh

    * the default · underlined: the default effort · ,model openai/gpt-5.4 picks one
    ");
    // The completion offers each id once, then each model with its account.
    assert_eq!(
        names(&list),
        "gpt-5.5\ngpt-5.4\nmy-model\nopenai/gpt-5.5\nopenai/gpt-5.4\nopenai-api/my-model\n\
         openai-api/gpt-5.5\n"
    );
}

/// TM-Commands 2 (D2): an account that logged out and has no list keeps its head inside
/// its kind, not at the end.
#[test]
fn an_account_that_logged_out_keeps_its_head() {
    let mut list = accounts();
    list.models.retain(|model| model.provider.as_deref() != Some("anthropic-api.personal"));
    let out = plain(&list, &personal());
    assert!(
        out.contains(
            "  claude-haiku-4-5   200k            no efforts\n\npersonal · Claude API · signed \
             out\n\nb · ChatGPT plan · "
        ),
        "{out}"
    );
}

#[test]
fn an_account_with_no_list_yet_keeps_its_head() {
    // The only login is an account whose list did not come yet: no model, one catalog.
    let missing = CatalogStatus {
        provider: Some("anthropic-api.work".to_owned()),
        origin: CatalogOrigin::Missing,
        fetched_at: None,
        label: None,
        signed_out: false,
        limits: None,
    };
    let list = ModelsListResult {
        models: Vec::new(),
        catalog: Some(missing.clone()),
        catalogs: vec![missing.clone()],
    };
    assert_eq!(
        plain(&list, &[]),
        "work · Claude API · no list yet; efrd fetches it in the background\n"
    );
    // Next to an account that has its list, it stands after it, before the legend.
    let mut list = accounts();
    list.catalogs.push(CatalogStatus { provider: Some("openai-api".to_owned()), ..missing });
    let out = plain(&list, &personal());
    assert!(
        out.contains(
            "\nopenai-api · OpenAI API · no list yet; efrd fetches it in the background\n\n"
        ),
        "{out}"
    );
    assert!(out.ends_with("picks one\n"), "{out}");
}

#[test]
fn text_from_the_daemon_cannot_drive_the_terminal() {
    let mut list = models();
    list.models[0].id = "evil\x1b]52;c;aGk=\x07".to_owned();
    list.models[0].efforts = vec!["\x1b[2J".to_owned()];
    let signed_out = ["openai-subscription.b\x1b[2J".to_owned()];
    let options = design_options(Depth::Ansi16, 100);
    let out = bare(&listing(&list, &signed_out, None, now(), &options));
    assert!(!out.contains('\x1b'), "{out}");
    assert!(!names(&list).contains('\x1b'));
}

#[test]
fn the_listing_says_where_an_older_list_came_from() {
    let mut list = models();
    list.catalog = Some(CatalogStatus {
        provider: None,
        origin: CatalogOrigin::Cache,
        fetched_at: Some(now() - SignedDuration::from_hours(26)),
        label: None,
        signed_out: false,
        limits: None,
    });
    let text = plain(&list, &[]);
    assert!(text.starts_with("from the cache, fetched 1d 2h ago\n* gpt-5.5 "), "{text}");
    list.catalog = None;
    assert!(plain(&list, &[]).starts_with("* gpt-5.5 "), "an older daemon does not say");
}

#[test]
fn a_claude_list_names_its_provider_and_the_anthropic_table_of_the_config() {
    let mut list = models();
    list.models.retain(|model| model.id == "my-model");
    list.models[0].id = "claude-next".to_owned();
    list.catalog = Some(CatalogStatus {
        provider: Some("anthropic-api".to_owned()),
        origin: CatalogOrigin::Missing,
        fetched_at: None,
        label: None,
        signed_out: false,
        limits: None,
    });

    insta::assert_snapshot!(plain(&list, &[]), @"
    anthropic · Claude API · no list yet; efrd fetches it in the background
      claude-next        window unknown  efforts unknown · from [anthropic] models

    * the default · underlined: the default effort · ,model anthropic/claude-next picks one
    ");
}

#[tokio::test]
async fn efr_models_prints_the_daemons_list() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let ctx = env.context();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        assert_eq!(conn.hello().origin, Origin::Cli);
        conn.answer_models(&models()).await;
        conn.until_closed().await;
    };
    let line = command(&["models", "--names"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success, "{}", captured.stderr());
    assert_eq!(captured.stdout(), "gpt-5.5\ngpt-5.4\nmy-model\n");
}

/// A daemon's status with one account, `personal`, that logged out.
fn signed_out_status() -> AdminStatusResult {
    AdminStatusResult {
        daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
        version: "0.1.0".to_owned(),
        protocol: efr_protocol::PROTOCOL_VERSION,
        pid: 777,
        started_at: now(),
        screen_backend: "vt100".to_owned(),
        conversations: 0,
        shells: 0,
        providers: vec![ProviderStatus {
            provider: "anthropic-api.personal".to_owned(),
            logged_in: false,
            expires_at: None,
            active: false,
            login: None,
            key_hint: None,
            key_refused_at: None,
            key_checked_at: None,
            limits: None,
        }],
        catalog: None,
        roots: None,
        config: None,
        sandbox: None,
        sandbox_paths: None,
        full_mode: None,
        scratch: None,
    }
}

#[tokio::test]
async fn efr_models_asks_which_accounts_logged_out() {
    let env = TestEnv::new();
    let daemon = env.listen();
    let term = TermFacts { utf8: true, ..TermFacts::default() };
    let ctx = crate::context::Context { term, ..env.context() };
    let (mut out, captured) = capture();
    let mut list = accounts();
    list.models.retain(|model| model.provider.as_deref() != Some("anthropic-api.personal"));
    let script = async {
        let mut conn = daemon.accept().await;
        conn.answer_models(&list).await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::AdminStatus(_)), "{}", method.name());
        conn.reply(id, &signed_out_status()).await;
        conn.until_closed().await;
    };
    let line = command(&["models"]);
    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);
    assert_eq!(exit, Exit::Success, "{}", captured.stderr());
    assert!(captured.stdout().contains("\npersonal · Claude API · signed out\n"));
}

#[tokio::test]
async fn without_a_daemon_models_exits_with_three() {
    let env = TestEnv::new();
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["models"]), &env.context(), &mut out).await;
    assert_eq!(exit, Exit::NotRunning);
    assert!(captured.stderr().contains("systemctl --user start efrd"), "{}", captured.stderr());
}
