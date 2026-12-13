use std::path::{Path, PathBuf};

use efr_protocol::{
    AccountLimits, AdminStatusResult, Attention, CatalogOrigin, CatalogStatus, ConfigStatus,
    ConversationStatus, ConversationSummary, ConversationsListResult, FullModeStatus, LimitKind,
    LimitReached, LimitWindow, LoginKind, Mode, NetworkMode, PageCursor, ProviderStatus,
    SCRATCH_WARNING_BYTES, SandboxStatus, ScratchDirUsage, ScratchUsage, Seq,
};
use efr_render::{Glyphs, RenderOptions};
use efr_test_support::design::{Depth, Frame, assert_rows};
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp};
use pretty_assertions::assert_eq;

use super::{
    RowState, StatusView, conversations, limit_age, origin, row_state, short_span, status,
};
use crate::format::{Tone, paint};
use crate::testing::{bare, conversation, design_options, now};

fn before(seconds: i64) -> Timestamp {
    now() - SignedDuration::from_secs(seconds)
}

fn after(seconds: i64) -> Timestamp {
    now() + SignedDuration::from_secs(seconds)
}

/// A provider with no login.
fn provider(id: &str) -> ProviderStatus {
    ProviderStatus {
        provider: id.to_owned(),
        logged_in: false,
        expires_at: None,
        active: false,
        login: None,
        key_hint: None,
        key_refused_at: None,
        key_checked_at: None,
        limits: None,
    }
}

/// The work account of `anthropic-api`, the account of new conversations, logged in
/// with a key that a request used.
fn work() -> ProviderStatus {
    ProviderStatus {
        logged_in: true,
        active: true,
        login: Some(LoginKind::ApiKey),
        key_hint: Some("sk-ant-...a1b2".to_owned()),
        key_checked_at: Some(before(60)),
        ..provider("anthropic-api.work")
    }
}

/// A ready sandbox with efr's network proxy, the network view and the bus filter.
fn sandbox() -> SandboxStatus {
    SandboxStatus {
        available: true,
        reason: None,
        landlock_abi: Some(10),
        bwrap: Some(PathBuf::from("/usr/bin/bwrap")),
        bwrap_version: Some("0.13.0".to_owned()),
        network_mode: NetworkMode::Proxy,
        proxy: true,
        netview: true,
        bus_proxy: true,
        ..SandboxStatus::unavailable("")
    }
}

/// The daemon of TM-Commands frame 1: up 3d 4h, four accounts, a ready sandbox.
fn status_result() -> AdminStatusResult {
    AdminStatusResult {
        daemon_id: "019a9b1c-3d00-7a10-8b20-000000000007".parse().unwrap(),
        version: "0.0.5".to_owned(),
        protocol: 1,
        pid: 4242,
        started_at: before((3 * 24 + 4) * 3_600),
        screen_backend: "vt100".to_owned(),
        conversations: 2,
        shells: 1,
        // NOTE: in efrd's order (`efr_protocol::order_by_list`), which `efr status`
        // keeps.
        providers: vec![
            work(),
            provider("anthropic-api.personal"),
            provider("openai-subscription"),
            ProviderStatus {
                logged_in: true,
                expires_at: Some(after((6 * 24 + 6) * 3_600)),
                login: Some(LoginKind::Subscription),
                ..provider("openai-subscription.b")
            },
        ],
        catalog: Some(catalog("anthropic-api.work", CatalogOrigin::Backend, 5 * 60)),
        roots: None,
        config: Some(ConfigStatus {
            path: PathBuf::from("/home/u/.config/efr/config.toml"),
            exists: true,
            symlink_target: None,
            reload_error: None,
            restart_needed: Vec::new(),
            held: None,
        }),
        sandbox: Some(sandbox()),
        sandbox_paths: None,
        full_mode: Some(FullModeStatus { allowed: true, refused: None }),
        scratch: None,
    }
}

fn catalog(provider: &str, origin: CatalogOrigin, seconds: i64) -> CatalogStatus {
    CatalogStatus {
        provider: Some(provider.to_owned()),
        origin,
        fetched_at: Some(before(seconds)),
        label: None,
        signed_out: false,
        limits: None,
    }
}

/// The model lists of the two accounts with a login.
fn catalogs() -> Vec<CatalogStatus> {
    vec![
        catalog("anthropic-api.work", CatalogOrigin::Backend, 5 * 60),
        catalog("openai-subscription.b", CatalogOrigin::Cache, (2 * 60 + 5) * 60),
    ]
}

fn shown(
    result: &AdminStatusResult,
    catalogs: &[CatalogStatus],
    options: &RenderOptions,
) -> String {
    let view = StatusView {
        status: result,
        catalogs,
        socket: Path::new("/run/user/1000/efr/efrd.sock"),
        now: now(),
        file_mode: None,
        home: Some(Path::new("/home/u")),
        zone: &TimeZone::UTC,
    };
    status(&view, options)
}

/// `minutes` after `now` (a Sunday, 12:00 UTC).
fn later(minutes: i64) -> Timestamp {
    now() + SignedDuration::from_mins(minutes)
}

fn window(minutes: u32, used_percent: u8, resets_at: Timestamp) -> LimitWindow {
    LimitWindow { minutes: Some(minutes), used_percent, resets_at: Some(resets_at) }
}

/// The accounts of TM-Accounts 8 (TM-Commands 1 of round 6) in the order of an older
/// `models.list`: work, the default ChatGPT plan at 92 %, b at its 5-hour limit since 12
/// minutes, the OpenAI key at its requests limit, then personal, signed out. The rows
/// group them by kind (D2), so personal stands second, inside its kind, as the board
/// draws it.
fn accounts_board() -> (AdminStatusResult, Vec<CatalogStatus>) {
    let monday = later(21 * 60);
    let plan = AccountLimits {
        observed_at: before(60),
        windows: vec![window(300, 92, later(140)), window(10_080, 41, monday)],
        reached: None,
    };
    let full = AccountLimits {
        observed_at: before(12 * 60 + 37),
        windows: vec![window(300, 100, later(140)), window(10_080, 63, monday)],
        reached: Some(LimitReached { kind: LimitKind::Usage, resets_at: Some(later(140)) }),
    };
    let key = AccountLimits {
        observed_at: before(30),
        windows: Vec::new(),
        reached: Some(LimitReached { kind: LimitKind::Requests, resets_at: Some(later(123)) }),
    };
    let subscription = |id: &str, days: i64, limits: AccountLimits| ProviderStatus {
        logged_in: true,
        expires_at: Some(after(days * 3_600)),
        login: Some(LoginKind::Subscription),
        limits: Some(limits),
        ..provider(id)
    };
    let result = AdminStatusResult {
        providers: vec![
            work(),
            provider("anthropic-api.personal"),
            subscription("openai-subscription", 6 * 24 + 6, plan),
            subscription("openai-subscription.b", 12 * 24, full),
            ProviderStatus {
                logged_in: true,
                login: Some(LoginKind::ApiKey),
                key_hint: Some("sk-...9f2Q".to_owned()),
                key_checked_at: Some(before(60)),
                limits: Some(key),
                ..provider("openai-api")
            },
        ],
        ..status_result()
    };
    let catalogs = vec![
        catalog("anthropic-api.work", CatalogOrigin::Backend, 5 * 60),
        catalog("openai-subscription", CatalogOrigin::Backend, 60),
        catalog("openai-subscription.b", CatalogOrigin::Cache, (2 * 60 + 5) * 60),
        catalog("openai-api", CatalogOrigin::Backend, 60),
        CatalogStatus {
            signed_out: true,
            ..catalog("anthropic-api.personal", CatalogOrigin::Cache, 0)
        },
    ];
    (result, catalogs)
}

/// The account rows of `out`: from `accounts` to the row before `models`.
fn account_block(out: &str) -> String {
    let start = out.find("accounts").unwrap_or(0);
    let start = out[..start].rfind('\n').map_or(0, |at| at + 1);
    let end = out[start..].find("models").map_or(out.len(), |at| start + at);
    let end = out[..end].rfind('\n').map_or(end, |at| at + 1);
    out[start..end].to_owned()
}

/// TM-Accounts 8 and TM-Commands 1 of round 6: the kind in words, no name for the
/// default account of a kind, and the limits under each account with a login, 2 columns
/// in, the number in the colour of its level.
#[test]
fn efr_status_shows_the_limits_under_each_account() {
    let (result, catalogs) = accounts_board();
    let piped = shown(&result, &catalogs, &RenderOptions::new(100).with_terminal(false));
    insta::assert_snapshot!(account_block(&piped), @"
    accounts    work      Claude API    logged in · key sk-ant-…a1b2 · active
                personal  Claude API    signed out · efr login anthropic --account personal
                          ChatGPT plan  logged in · token expires in 6d 6h
                  5-hour     92%  resets 14:20
                  weekly     41%  resets Mon 09:00
                b         ChatGPT plan  logged in · token expires in 12d
                  5-hour    100%  reached · resets 14:20 · 12m ago
                  weekly     63%  resets Mon 09:00
                          OpenAI API    logged in · key sk-…9f2Q
                  requests  reached · resets 14:03
    ");
    let coloured = shown(&result, &catalogs, &design_options(Depth::Ansi16, 100));
    insta::assert_snapshot!(crate::testing::readable(&account_block(&coloured)), @r"
    \e[2maccounts\e[0m    work      Claude API    \e[32mlogged in\e[0m · key sk-ant-…a1b2 · \e[1mactive\e[0m
                personal  Claude API    \e[33msigned out\e[0m · \e[32mefr login anthropic --account personal\e[0m
                          ChatGPT plan  \e[32mlogged in\e[0m · token expires in 6d 6h
                  \e[2m5-hour    \e[0m\e[33m 92%\e[0m  \e[2mresets 14:20\e[0m
                  \e[2mweekly    \e[0m 41%  \e[2mresets Mon 09:00\e[0m
                b         ChatGPT plan  \e[32mlogged in\e[0m · token expires in 12d
                  \e[2m5-hour    \e[0m\e[31m100%\e[0m  reached · \e[2mresets 14:20\e[0m \e[2m· 12m ago\e[0m
                  \e[2mweekly    \e[0m 63%  \e[2mresets Mon 09:00\e[0m
                          OpenAI API    \e[32mlogged in\e[0m · key sk-…9f2Q
                  \e[2mrequests  \e[0m\e[31mreached\e[0m · \e[2mresets 14:03\e[0m
    ");
    let plain = shown(&result, &catalogs, &design_options(Depth::NoColor, 100));
    insta::assert_snapshot!(crate::testing::readable(&account_block(&plain)), @r"
    \e[2maccounts\e[0m    work      Claude API    logged in · key sk-ant-…a1b2 · \e[1mactive\e[0m
                personal  Claude API    \e[1msigned out\e[0m · efr login anthropic --account personal
                          ChatGPT plan  logged in · token expires in 6d 6h
                  \e[2m5-hour    \e[0m\e[1m 92%\e[0m  \e[2mresets 14:20\e[0m
                  \e[2mweekly    \e[0m 41%  \e[2mresets Mon 09:00\e[0m
                b         ChatGPT plan  logged in · token expires in 12d
                  \e[2m5-hour    \e[0m\e[1m100%\e[0m  reached · \e[2mresets 14:20\e[0m \e[2m· 12m ago\e[0m
                  \e[2mweekly    \e[0m 63%  \e[2mresets Mon 09:00\e[0m
                          OpenAI API    logged in · key sk-…9f2Q
                  \e[2mrequests  \e[0m\e[1mreached\e[0m · \e[2mresets 14:03\e[0m
    ");
}

/// TM-Accounts 9: at 60 columns the key, the token, the login command and `active` go,
/// and the age of the limits gets its own row.
#[test]
fn a_narrow_status_keeps_the_states_and_gives_the_age_its_own_row() {
    let (result, catalogs) = accounts_board();
    let narrow = shown(&result, &catalogs, &design_options(Depth::Ansi16, 60));
    insta::assert_snapshot!(bare(&account_block(&narrow)), @"
    accounts    work      Claude API    logged in
                personal  Claude API    signed out
                          ChatGPT plan  logged in
                  5-hour     92%  resets 14:20
                  weekly     41%  resets Mon 09:00
                b         ChatGPT plan  logged in
                  5-hour    100%  reached · resets 14:20
                  12m ago
                  weekly     63%  resets Mon 09:00
                          OpenAI API    logged in
                  requests  reached · resets 14:03
    ");
}

#[test]
fn a_pipe_gets_the_same_rows_without_colour() {
    let options = RenderOptions::new(100).with_terminal(false);
    let out = shown(&status_result(), &catalogs(), &options);
    assert!(!out.contains('\x1b'), "{out}");
    let terminal = shown(&status_result(), &catalogs(), &design_options(Depth::Ansi16, 100));
    assert_eq!(out, bare(&terminal));
    insta::assert_snapshot!(out, @"
    efrd        0.0.5 · protocol 1 · up 3d 4h · /run/user/1000/efr/efrd.sock
    config      ~/.config/efr/config.toml

    accounts    work      Claude API    logged in · key sk-ant-…a1b2 · active
                personal  Claude API    signed out · efr login anthropic --account personal
                          ChatGPT plan  not logged in
                b         ChatGPT plan  logged in · token expires in 6d 6h
    models      work: from the backend, fetched 5m ago · b: from the cache, fetched 2h 5m ago

    sandbox     ready · Landlock ABI 10 · bubblewrap 0.13.0 · network proxy
    netview     yes
    bus filter  on
    full mode   allowed
    ");
}

/// efrd's warnings about deletes in `auto` (efr's r014 plan, 5.5) each get a row in
/// `warning`; the other warnings of the sandbox stay for `efr sandbox check`.
#[test]
fn the_warnings_about_deletes_show_in_the_status() {
    let mut result = status_result();
    let mut sandbox = sandbox();
    sandbox.warnings = vec![
        "sandbox.ask_destructive has no effect since 0.0.15: auto does not review deletes in \
         the write roots; efr undo brings the files back"
            .to_owned(),
        "undo is off: auto does not review deletes in the write roots, and nothing brings the \
         files back"
            .to_owned(),
        "a warning of the probe".to_owned(),
    ];
    result.sandbox = Some(sandbox);
    let options = RenderOptions::new(200).with_terminal(false);
    let out = shown(&result, &catalogs(), &options);
    assert!(
        out.contains(
            "deletes     sandbox.ask_destructive has no effect since 0.0.15: auto does not \
             review deletes in the write roots; efr undo brings the files back\n"
        ),
        "{out}"
    );
    assert!(out.contains("deletes     undo is off: auto does not review deletes"), "{out}");
    assert!(!out.contains("a warning of the probe"), "{out}");
    let terminal = shown(&result, &catalogs(), &design_options(Depth::Ansi16, 200));
    assert!(terminal.contains("\x1b["), "{terminal}");
}

/// The scratch dirs get a row in `warning` only over 5 GiB of disk use (efr's r017
/// plan, T6); a daemon that reports no use, as an older one, gets none.
#[test]
fn the_scratch_dirs_get_a_row_over_the_limit() {
    let usage = |total_bytes, dirs| ScratchUsage {
        total_bytes,
        dirs,
        biggest: Some(ScratchDirUsage {
            path: PathBuf::from("/home/u/.local/share/efr/scratch/2026-12-01-build-1a2b3c4d"),
            bytes: 8_100_000_000,
        }),
    };
    let options = RenderOptions::new(200).with_terminal(false);
    let with = |scratch| shown(&AdminStatusResult { scratch, ..status_result() }, &[], &options);
    let out = with(Some(usage(12_400_000_000, 37)));
    insta::assert_snapshot!(out.lines().find(|line| line.starts_with("scratch")).unwrap(), @"scratch     12.4 GB in 37 dirs · biggest 8.1 GB: 2026-12-01-build-1a2b3c4d");
    let one = ScratchUsage { biggest: None, ..usage(SCRATCH_WARNING_BYTES + 1, 1) };
    let out = with(Some(one));
    assert!(out.contains("\nscratch     5.3 GB in 1 dir\n"), "{out}");
    assert!(!with(Some(usage(SCRATCH_WARNING_BYTES, 37))).contains("scratch"), "at the limit");
    assert!(!with(None).contains("scratch"), "an older daemon");
    let terminal = shown(
        &AdminStatusResult { scratch: Some(usage(12_400_000_000, 37)), ..status_result() },
        &[],
        &design_options(Depth::Ansi16, 200),
    );
    let row = terminal.lines().find(|line| line.contains("scratch")).unwrap();
    insta::assert_snapshot!(crate::testing::readable(row), @r"\e[2mscratch\e[0m     \e[33m12.4 GB in 37 dirs · biggest 8.1 GB: 2026-12-01-build-1a2b3c4d\e[0m");
    // The row fits 100 columns; below 80 it gives only the total.
    for (width, room) in [(100, 100), (60, 60)] {
        let screen = shown(
            &AdminStatusResult { scratch: Some(usage(12_400_000_000, 37)), ..status_result() },
            &[],
            &design_options(Depth::Ansi16, width),
        );
        let row = screen.lines().find(|line| line.contains("scratch")).unwrap();
        let plain = bare(row);
        assert!(plain.chars().count() <= room, "{width}: {plain}");
        assert_eq!(plain.contains("biggest"), width >= 80, "{width}: {plain}");
    }
}

#[test]
fn an_ascii_locale_gets_the_ascii_marks() {
    let options = RenderOptions::new(100).with_terminal(false).with_glyphs(&Glyphs::ASCII);
    let out = shown(&status_result(), &catalogs(), &options);
    assert!(out.is_ascii(), "{out}");
    assert!(out.starts_with("efrd        0.0.5 - protocol 1 - up 3d 4h - /run/"), "{out}");
    assert!(out.contains("logged in - key sk-ant-...a1b2 - active\n"), "{out}");
}

#[test]
fn an_older_daemon_shows_its_one_model_list() {
    let options = RenderOptions::new(100).with_terminal(false);
    let out = shown(&status_result(), &[], &options);
    assert!(out.contains("\nmodels      work: from the backend, fetched 5m ago\n"), "{out}");
    let older = AdminStatusResult {
        catalog: Some(CatalogStatus { provider: None, ..catalogs()[0].clone() }),
        sandbox: None,
        full_mode: None,
        config: None,
        ..status_result()
    };
    let out = shown(&older, &[], &options);
    assert!(out.contains("\nmodels      from the backend, fetched 5m ago\n\n"), "{out}");
    assert!(!out.contains("sandbox"), "{out}");
}

#[test]
fn a_key_says_when_it_was_refused_or_that_efrd_did_not_check_it() {
    let options = RenderOptions::new(100).with_terminal(false);
    let line = |provider: ProviderStatus| {
        let result = AdminStatusResult { providers: vec![provider], ..status_result() };
        let out = shown(&result, &[], &options);
        out.lines().find(|line| line.starts_with("accounts")).unwrap().to_owned()
    };
    let refused = ProviderStatus { key_refused_at: Some(before(3 * 60)), ..work() };
    assert_eq!(
        line(refused.clone()),
        "accounts    work  Claude API  logged in · key sk-ant-…a1b2 · refused 3m ago · active"
    );
    let hidden = ProviderStatus { key_hint: None, ..refused };
    assert_eq!(
        line(hidden),
        "accounts    work  Claude API  logged in · key refused 3m ago · active"
    );
    let unchecked = ProviderStatus { key_checked_at: None, ..work() };
    assert_eq!(
        line(unchecked.clone()),
        "accounts    work  Claude API  logged in · key sk-ant-…a1b2 · not checked since efrd \
         started · active"
    );
    let unchecked = ProviderStatus { key_hint: None, ..unchecked };
    assert_eq!(
        line(unchecked),
        "accounts    work  Claude API  logged in · key not checked since efrd started · active"
    );
    let expired = ProviderStatus {
        login: Some(LoginKind::Subscription),
        key_hint: None,
        expires_at: Some(before(90)),
        active: false,
        ..provider("openai-subscription")
    };
    let expired = ProviderStatus { logged_in: true, ..expired };
    assert_eq!(line(expired), "accounts    ChatGPT plan  logged in · token expired 1m 30s ago");
}

#[test]
fn the_rows_that_need_care_take_their_colour() {
    let options = design_options(Depth::Ansi16, 100);
    let refused = efr_protocol::FullRefusal::Root;
    let result = AdminStatusResult {
        providers: Vec::new(),
        config: Some(ConfigStatus {
            exists: false,
            restart_needed: vec!["model.provider".to_owned()],
            ..status_result().config.unwrap()
        }),
        sandbox: Some(SandboxStatus {
            fix: Some("install bubblewrap".to_owned()),
            ..SandboxStatus::unavailable("bubblewrap is not installed")
        }),
        full_mode: Some(FullModeStatus { allowed: true, refused: Some(refused) }),
        ..status_result()
    };
    let view = StatusView {
        status: &result,
        catalogs: &[],
        socket: Path::new("/s"),
        now: now(),
        file_mode: Some(Mode::Full),
        home: Some(Path::new("/home/u")),
        zone: &TimeZone::UTC,
    };
    let out = status(&view, &options);
    insta::assert_snapshot!(crate::testing::readable(&out), @r"
    \e[2mefrd\e[0m            0.0.5 · protocol 1 · up 3d 4h · /s
    \e[2mconfig\e[0m          ~/.config/efr/config.toml\e[2m (absent)\e[0m
    \e[2mrestart needed\e[0m  \e[33mmodel.provider (systemctl --user restart efrd)\e[0m

    \e[2maccounts\e[0m        \e[2mnone configured\e[0m
    \e[2mmodels\e[0m          work: from the backend, fetched 5m ago

    \e[2msandbox\e[0m         \e[33munavailable\e[0m · bubblewrap is not installed · auto runs as cautious
    \e[2msandbox fix\e[0m     install bubblewrap
    \e[2mfull mode\e[0m       \e[33mrefused (efrd runs as root)\e[0m
    \e[2mdefault mode\e[0m    \e[31mfull\e[0m · efrd cannot run it, so a turn that names no mode runs as auto
    ");
}

#[test]
fn a_time_leaves_out_a_second_unit_of_zero() {
    assert_eq!(short_span(45), "45s");
    assert_eq!(short_span(300), "5m");
    assert_eq!(short_span(303), "5m 3s");
    assert_eq!(short_span(3_600), "1h");
    assert_eq!(short_span(2 * 3_600 + 300), "2h 5m");
    assert_eq!(short_span(3 * 86_400), "3d");
    assert_eq!(short_span(3 * 86_400 + 4 * 3_600), "3d 4h");
}

/// Design prompt 6 item 14: one age form for old limits, `12m ago`, with no seconds.
#[test]
fn the_age_of_limits_has_whole_minutes() {
    assert_eq!(limit_age(before(12 * 60 + 37), now()), "12m ago");
    assert_eq!(limit_age(before(5 * 60 + 1), now()), "5m ago");
    assert_eq!(limit_age(before(2 * 3_600 + 5 * 60 + 9), now()), "2h 5m ago");
}

#[test]
fn a_list_says_where_it_came_from_and_when() {
    let status = |origin, fetched_at| CatalogStatus {
        provider: None,
        origin,
        fetched_at,
        label: None,
        signed_out: false,
        limits: None,
    };
    let backend = status(CatalogOrigin::Backend, Some(before(5 * 60)));
    assert_eq!(origin(&backend, now()), "from the backend, fetched 5m ago");
    let cache = status(CatalogOrigin::Cache, Some(before(26 * 3_600)));
    assert_eq!(origin(&cache, now()), "from the cache, fetched 1d 2h ago");
    assert_eq!(origin(&status(CatalogOrigin::Builtin, None), now()), "built into efr");
    assert_eq!(
        origin(&status(CatalogOrigin::Missing, None), now()),
        "no list yet; efrd fetches it in the background"
    );
    // NOTE: a signed-out account that never had a login gets its list only with one.
    let signed_out = CatalogStatus { signed_out: true, ..status(CatalogOrigin::Missing, None) };
    assert_eq!(origin(&signed_out, now()), "no list yet; efrd fetches it after a login");
}

#[test]
fn status_text_from_the_daemon_cannot_drive_the_terminal() {
    let result = AdminStatusResult {
        version: "0.1\u{1b}[2J".to_owned(),
        providers: vec![provider("openai-subscription.b\u{1b}]52;c;aGk=\u{7}")],
        ..status_result()
    };
    let out = shown(&result, &[], &RenderOptions::new(100).with_terminal(false));
    assert!(!out.contains('\u{1b}'), "{out}");
}

/// A summary of conversation `n` with `status` and `attention`, updated `age` seconds
/// ago.
fn summary(
    n: u64,
    status: ConversationStatus,
    attention: Option<Attention>,
    title: Option<&str>,
    age: i64,
) -> ConversationSummary {
    ConversationSummary {
        id: format!("019a9b1c-3d00-7a10-8b20-00000000000{n}").parse().unwrap(),
        title: title.map(str::to_owned),
        status,
        attention,
        created_at: before(age + 600),
        updated_at: before(age),
        last_seq: Seq::new(n * 10),
        cwd: None,
        scope: None,
        tty: None,
    }
}

/// One conversation of each row state (TM-Commands 0.0.12).
fn each_state() -> ConversationsListResult {
    use ConversationStatus::{AwaitingApproval, Idle, Running};
    ConversationsListResult {
        conversations: vec![
            summary(1, AwaitingApproval, None, Some("push the steer fix"), 30),
            summary(2, Running, Some(Attention::Answer), Some("pick a test database"), 130),
            summary(3, Running, Some(Attention::Terminal), Some("prune old\nsnapshots"), 243),
            summary(4, Running, None, Some("migrate the session store"), 12),
            summary(5, Idle, Some(Attention::Failed), Some("upgrade to Expo SDK 58"), 3_720),
            summary(6, Idle, None, None, 200_000),
        ],
        next_cursor: Some(PageCursor::new("c2")),
    }
}

#[test]
fn conversations_list_newest_first_with_the_words_of_each_row_state() {
    let list = each_state();
    let plain = RenderOptions::new(100).with_terminal(false);
    insta::assert_snapshot!(conversations(&list, now(), &plain));
    assert_eq!(list.conversations[0].id, conversation());
}

#[test]
fn the_waiting_words_are_warning_running_is_muted_and_failed_is_an_error() {
    let options = design_options(Depth::Ansi16, 100);
    let shown = conversations(&each_state(), now(), &options);
    let warning = |words: &str| paint(words, Tone::Attention, &options);
    for words in ["needs approval", "needs an answer", "answer in the terminal"] {
        assert!(shown.contains(&warning(words)), "{words}: {shown:?}");
    }
    assert!(shown.contains(&paint("running", Tone::Dim, &options)), "{shown:?}");
    assert!(shown.contains(&paint("failed", Tone::Failure, &options)), "{shown:?}");
    // The columns stay where the plain rows have them.
    let plain = conversations(&each_state(), now(), &RenderOptions::new(100).with_terminal(false));
    assert_eq!(bare(&shown), plain);
}

/// `efr history --list` with one conversation of each row state is TM-Commands 0.0.12
/// (fixture 7), rows 1 to 7; rows 0 and 8 are the user's prompt.
#[test]
fn the_list_of_each_row_state_is_commands_7() {
    use ConversationStatus::{AwaitingApproval, Idle, Running};
    let row = |id: &str, status, attention, title: &str, age| ConversationSummary {
        id: id.parse().unwrap(),
        title: Some(title.to_owned()),
        ..summary(1, status, attention, None, age)
    };
    let list = ConversationsListResult {
        conversations: vec![
            row(
                "019a9b11-4c2e-7d10-9a3f-2b7c81d0e6a4",
                AwaitingApproval,
                None,
                "push the steer fix",
                30,
            ),
            row(
                "019a9b0f-81aa-7c31-b6d2-5e0f1a2c3d44",
                Running,
                Some(Attention::Answer),
                "pick a test database",
                130,
            ),
            row(
                "019a9a77-0b13-7e52-8c41-9d3e2f6a7b10",
                Running,
                Some(Attention::Terminal),
                "prune old snapshots",
                243,
            ),
            row(
                "019a9a52-6f20-7a83-a4c5-1b2c3d4e5f60",
                Running,
                None,
                "migrate the session store",
                12,
            ),
            row(
                "019a99e0-3c45-7b16-9e27-8f9a0b1c2d3e",
                Idle,
                Some(Attention::Failed),
                "upgrade to Expo SDK 58",
                3_720,
            ),
            row("019a9810-aa01-7f02-8b03-0c04d05e06f7", Idle, None, "rotate the logs", 200_000),
        ],
        next_cursor: Some(PageCursor::new("c2")),
    };
    let frame = Frame::load("Commands", 7).unwrap();
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, 1..=7, &conversations(&list, now(), &options), depth);
    }
}

#[test]
fn the_row_state_follows_the_order_of_the_rule() {
    use Attention::{Answer, Failed, Terminal, Unknown};
    use ConversationStatus::{AwaitingApproval, Idle, Running};
    let cases = [
        (AwaitingApproval, None, RowState::Approval),
        // A question also waits, but the approval comes first.
        (AwaitingApproval, Some(Answer), RowState::Approval),
        (AwaitingApproval, Some(Terminal), RowState::Terminal),
        (Running, Some(Answer), RowState::Answer),
        (Running, Some(Terminal), RowState::Terminal),
        (Running, None, RowState::Running),
        (Running, Some(Unknown), RowState::Running),
        (Idle, Some(Failed), RowState::Failed),
        (Idle, None, RowState::Idle),
        (Idle, Some(Unknown), RowState::Idle),
    ];
    for (status, attention, state) in cases {
        assert_eq!(row_state(status, attention), state, "{status:?} {attention:?}");
    }
    assert_eq!(RowState::Idle.words().0, "", "idle has no word");
}

#[test]
fn an_empty_list_says_so() {
    let options = RenderOptions::new(100).with_terminal(false);
    assert_eq!(
        conversations(&ConversationsListResult::default(), now(), &options),
        "no conversations yet\n"
    );
}
