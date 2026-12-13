use std::path::PathBuf;

use efr_permissions::Egress;
use efr_protocol::{Mode, ModeFallback, StoredCopyReason};
use efr_scope::Repo;
use insta::assert_snapshot;
use jiff::Timestamp;

use super::{LAST_WAKE_RULE, LiveState, WEB_OFF_MANUAL, WEB_OFF_SETTING, WEB_STORED, WEB_URLS};
use crate::web::{WebPlan, WhyOff};

fn minimal() -> LiveState {
    LiveState {
        cwd: PathBuf::from("/home/u"),
        oldpwd: None,
        last_command: None,
        last_status: None,
        recent_commands: Vec::new(),
        now: Timestamp::UNIX_EPOCH,
        repo: None,
        home: PathBuf::from("/home/u"),
        host: None,
        os: None,
        ssh: false,
        scratch: PathBuf::from("/home/u/.local/share/efr/scratch/2026-10-04-hello-0a1b2c3d"),
        agent_cwd: None,
        moved_from: None,
        busy_shell: None,
        mode: Mode::Cautious,
        fallback: None,
        model: "gpt-5.5".to_owned(),
        effort: None,
        egress: Egress::None,
        full_allowed: false,
        wake: false,
        last_wake: false,
        switched_from: None,
        web: WebPlan::Off(WhyOff::NoSupport),
        web_fetch_limited: false,
    }
}

fn full() -> LiveState {
    LiveState {
        cwd: PathBuf::from("/home/u/p/efr"),
        oldpwd: Some(PathBuf::from("/home/u")),
        last_command: Some("cargo test -p efr-store".to_owned()),
        last_status: Some(101),
        repo: Some(Repo { root: PathBuf::from("/home/u/p/efr"), branch: Some("main".to_owned()) }),
        host: Some("box".to_owned()),
        os: Some("Arch Linux".to_owned()),
        agent_cwd: Some(PathBuf::from("/etc")),
        mode: Mode::Auto,
        effort: Some("high".to_owned()),
        ..minimal()
    }
}

#[test]
fn a_full_live_state() {
    assert_snapshot!(full().render());
}

#[test]
fn a_minimal_live_state() {
    assert_snapshot!(minimal().render());
}

/// A wake turn (v0.0.4, C1.8): the block says that a job notice started the turn and
/// that the user sent no prompt, and names the job turn's directory as where the turn
/// works, not as the user's shell.
#[test]
fn wake_turn_preamble_names_no_prompt() {
    let state = LiveState {
        cwd: PathBuf::from("/home/u/p/efr"),
        agent_cwd: Some(PathBuf::from("/home/u/p/efr/web")),
        mode: Mode::Auto,
        wake: true,
        ..minimal()
    };
    let text = state.render();
    assert!(!text.contains("sent this prompt"), "{text}");
    assert!(!text.contains("The user's shell is in"), "{text}");
    assert!(!text.contains(LAST_WAKE_RULE), "only the last wake turn has it: {text}");
    assert_snapshot!(text);
}

/// The last wake turn of a chain (v0.0.14): the block tells the model that a job it
/// starts now reports only with the user's next prompt, so it does not promise a
/// report that never comes. The line comes after the directory of the job's turn.
#[test]
fn last_wake_turn_preamble_says_its_jobs_wait_for_a_prompt() {
    let state = LiveState {
        cwd: PathBuf::from("/home/u/p/efr"),
        mode: Mode::Auto,
        wake: true,
        last_wake: true,
        ..minimal()
    };
    let text = state.render();
    let directory = text.find("where the job's turn worked.").expect("the directory line");
    let rule = text.find(LAST_WAKE_RULE).expect("the rule of the last wake turn");
    assert!(directory < rule, "{text}");
}

#[test]
fn a_detached_head_over_ssh_with_only_a_status() {
    let state = LiveState {
        repo: Some(Repo { root: PathBuf::from("/srv/site"), branch: None }),
        cwd: PathBuf::from("/srv/site/public"),
        last_status: Some(0),
        ssh: true,
        os: Some("Debian GNU/Linux 13".to_owned()),
        mode: Mode::Manual,
        ..minimal()
    };
    assert_snapshot!(state.render());
}

#[test]
fn a_multi_line_command_goes_in_a_block() {
    let state = LiveState {
        last_command: Some("for f in *.log; do\n  gzip \"$f\"\ndone".to_owned()),
        last_status: Some(1),
        ..minimal()
    };
    assert_snapshot!(state.render());
}

#[test]
fn a_long_command_is_cut() {
    let state = LiveState { last_command: Some(format!("echo {}", "x".repeat(500))), ..minimal() };
    let text = state.render();
    assert!(text.contains(" [cut]`."), "{text}");
    assert!(!text.contains(&"x".repeat(400)), "{text}");
}

#[test]
fn the_hidden_shell_is_left_out_when_it_is_where_the_user_is() {
    let state = LiveState { agent_cwd: Some(PathBuf::from("/home/u")), ..minimal() };
    assert!(!state.render().contains("Your hidden shell"));
}

#[test]
fn a_move_of_the_user_since_the_last_prompt_is_one_line() {
    let state = LiveState {
        cwd: PathBuf::from("/home/u/p/efr"),
        moved_from: Some(PathBuf::from("/home/u")),
        ..minimal()
    };
    let text = state.render();
    assert!(
        text.contains(
            "\nThe user moved from /home/u to /home/u/p/efr since the last prompt; your hidden \
             shell moved with them.\n"
        ),
        "{text}"
    );
    assert!(!text.contains("Your hidden shell is in"), "{text}");

    let shell_there = LiveState { agent_cwd: Some(PathBuf::from("/home/u/p/efr")), ..state };
    assert_eq!(shell_there.render(), text, "a shell where the user is moved with them");
    assert!(!minimal().render().contains("moved"), "no move, no line");
}

#[test]
fn a_hidden_shell_that_could_not_move_says_where_it_stayed() {
    let state = LiveState {
        cwd: PathBuf::from("/home/u/p/efr"),
        moved_from: Some(PathBuf::from("/home/u")),
        agent_cwd: Some(PathBuf::from("/etc")),
        ..minimal()
    };
    assert_snapshot!(state.render());
}

#[test]
fn debug_leaves_out_the_last_command() {
    let state = LiveState { last_command: Some("export TOKEN=hunter2".to_owned()), ..minimal() };
    assert!(!format!("{state:?}").contains("hunter2"));
}

#[test]
fn debug_leaves_out_the_recent_commands() {
    let state = LiveState {
        recent_commands: vec![efr_protocol::RecentCommand::new("export TOKEN=hunter2")],
        ..minimal()
    };
    assert!(!format!("{state:?}").contains("hunter2"));
}

#[test]
fn the_recent_commands_follow_the_last_command() {
    let ended = "2026-10-20T11:57:00Z".parse().unwrap();
    let state = LiveState {
        last_command: Some("cargo test".to_owned()),
        last_status: Some(101),
        recent_commands: vec![
            efr_protocol::RecentCommand {
                status: Some(0),
                ended_at: Some(ended),
                ..efr_protocol::RecentCommand::new("git pull")
            },
            efr_protocol::RecentCommand::new("cargo test"),
        ],
        now: "2026-10-20T12:00:00Z".parse().unwrap(),
        repo: Some(Repo { root: PathBuf::from("/home/u"), branch: Some("main".to_owned()) }),
        ..minimal()
    };
    let text = state.render();
    assert!(
        text.contains(
            "The user's last command was `cargo test`; it exited with status 101.\n\
             The user's recent commands in this terminal, oldest first:\n\
             - `git pull` (status 0, ended 3 min ago)\n\
             Git work tree: /home/u, branch main.\n"
        ),
        "{text}"
    );
    let without = LiveState { recent_commands: Vec::new(), ..state.clone() };
    let only_the_last = LiveState {
        recent_commands: vec![efr_protocol::RecentCommand::new("cargo test")],
        ..state
    };
    assert_eq!(only_the_last.render(), without.render(), "no list, the block as before");
}

#[test]
fn the_preamble_shows_the_last_command_with_its_secrets_redacted() {
    let key = format!("sk-ant-api03-{}", "a".repeat(400));
    let state = LiveState {
        last_command: Some(format!("export TOKEN=hunter2 && curl -H 'x-api-key: {key}' x")),
        last_status: Some(0),
        ..minimal()
    };

    let text = state.render();

    assert!(
        text.contains(
            "The user's last command was `export TOKEN=[redacted] && curl -H 'x-api-key: \
             [redacted]' x`; it exited with status 0."
        ),
        "{text}"
    );
    assert!(!text.contains("hunter2") && !text.contains("aaaa"), "{text}");
}

/// The part of the preamble from the mode line on.
fn settings_part(state: &LiveState) -> String {
    let text = state.render();
    let start = text.find("Permission mode:").unwrap();
    text[start..].to_owned()
}

#[test]
fn the_settings_of_a_turn_with_its_effort() {
    let state = LiveState {
        mode: Mode::Manual,
        model: "gpt-5.4".to_owned(),
        effort: Some("xhigh".to_owned()),
        ..minimal()
    };
    assert_snapshot!(settings_part(&state));
}

#[test]
fn the_settings_of_a_turn_that_leaves_the_effort_to_the_backend() {
    assert_snapshot!(settings_part(&minimal()));
}

#[test]
fn the_three_modes_and_who_changes_the_settings_are_in_every_preamble() {
    for mode in [Mode::Manual, Mode::Cautious, Mode::Auto] {
        let text = LiveState { mode, ..minimal() }.render();
        for says in [
            "efr has four permission modes and no others. Full mode is off, so a turn runs \
             only in the first three:",
            "\n- manual: every read, write, command and network access asks the user",
            "\n- cautious: reads outside secrets, the read-only commands, and writes in \
             $SCRATCH and in the turn's registered project run at once",
            "\n- auto: do what the user asks. The request is the permission.",
            "Only the user changes this terminal's mode, model and effort, with the lines \
             ,mode ,model and ,effort",
            "in sticky mode a bare line such as mode auto works too",
            "never say that you switched or will switch one",
            "Your settings tool changes only the defaults in config.toml, after the user \
             approves its diff",
        ] {
            assert!(text.contains(says), "{mode}: {says:?} in {text}");
        }
        // The three modes that can run, and the line that says full mode is off.
        assert_eq!(text.matches("\n- ").count(), 4, "{text}");
        // The mode line names the mode, and the list alone says what it means.
        assert!(text.contains(&format!("\nPermission mode: {mode}\n")), "{text}");
        assert_eq!(text.matches("ask the user, except what").count(), 0, "{text}");
        assert_eq!(text.matches("except what the user's own rules allow").count(), 1, "{text}");
        assert!(text.ends_with(".\n</live_state>"), "{text}");
    }
}

#[test]
fn debug_shows_the_model_and_the_effort() {
    let state = LiveState { effort: Some("high".to_owned()), ..minimal() };
    let debug = format!("{state:?}");
    assert!(debug.contains("gpt-5.5") && debug.contains("high"), "{debug}");
}

#[test]
fn a_turn_that_fell_back_says_which_mode_it_runs_as_and_why() {
    let state = LiveState {
        fallback: Some(ModeFallback {
            asked: Mode::Auto,
            reason: "bubblewrap is not installed".to_owned(),
        }),
        ..minimal()
    };
    let text = state.render();
    assert!(
        text.contains(
            "Permission mode: cautious\nThe user asked for auto, but this turn runs as \
             cautious: bubblewrap is not installed.\n"
        ),
        "{text}"
    );
    assert!(!minimal().render().contains("The user asked for"));
}

#[test]
fn the_auto_rule_promises_nothing_of_a_later_phase() {
    // NOTE: with no proxy; the proxy's sentence comes only with `Egress::Proxy`.
    let text = minimal().render();
    for later in ["phase", "proxy", "undo", "registries"] {
        assert!(!text.contains(later), "{later:?} in {text}");
    }
}

#[test]
fn auto_rule_has_proxy_sentence_only_with_proxy() {
    // NOTE: the sentences name api.github.com, which the default list leaves out (r015
    // run, D04), as an example, not as a fact of every list (r015 review 2, N1).
    let sentence = "Shell commands reach package registries and GitHub's web, raw and release \
                    hosts through efr's proxy. Name every other host in needs.hosts, such as \
                    api.github.com for the GitHub API.";
    let proxy = LiveState { egress: Egress::Proxy, ..minimal() }.render();
    assert!(proxy.contains(sentence), "{proxy}");
    assert!(
        proxy.contains("name it in needs on the first call. Shell commands reach package"),
        "after the sentence about the first call: {proxy}"
    );
    let none = minimal().render();
    assert!(!none.contains("proxy"), "{none}");
    // The rest of the rule is the same in both.
    assert_eq!(proxy.replacen(&format!(" {sentence}"), "", 1), none);
}

/// The rule of `auto` alone.
fn auto_rule() -> String {
    super::mode_rule(Mode::Auto, Egress::None)
}

#[test]
fn prompt_auto_says_do_what_the_user_asks() {
    let rule = auto_rule();
    for says in [
        "do what the user asks.",
        "The request is the permission.",
        "Never tell the user that you lack permission before you try.",
        "Every shell command runs in a sandbox, and it gets more only through needs: efr does \
         not read the command to find what it needs.",
        "When you know what a command, a script or a job needs, name it in needs on the first \
         call.",
        "(needs.outside, the last resort, such as for sudo), must be alone in its call, with \
         its values written out (no $VAR but $SCRATCH, and no $(...)).",
        "If efr refuses a call, do not get the same result in another way: use a narrower \
         need, or finish the other work and tell the user what is blocked.",
    ] {
        assert!(rule.contains(says), "{says:?} in {rule}");
    }
    // The rule of efr's r014 plan, 3.6: efr reads no line, so nothing says that it does.
    for gone in ["efr decides", "efr reads sudo", "run such commands as they are"] {
        assert!(!rule.contains(gone), "{gone:?} in {rule}");
    }
    assert!(!rule.starts_with("In auto"), "the list names the mode already: {rule}");
}

#[test]
fn prompt_auto_has_no_cannot_list() {
    let rule = auto_rule();
    for refused in ["cannot", "have no network", "can write only", "D-Bus", "nested_shell", "ask;"]
    {
        assert!(!rule.contains(refused), "{refused:?} in {rule}");
    }
    // One short sentence about what differs in the sandbox, and nothing else of limits.
    let limits =
        rule.split(". ").filter(|sentence| sentence.contains("differ")).collect::<Vec<_>>();
    assert_eq!(limits, vec!["In the sandbox, tty and $$ can differ from the host."]);
}

#[test]
fn auto_preamble_has_no_df_sentence() {
    // df and findmnt show the host's mounts in the sandbox (the mount view), or run
    // outside it when efrd cannot read the user's mounts: either way they show the host.
    let rule = auto_rule();
    for word in ["df", "findmnt", "mounts"] {
        assert!(!rule.split([' ', ',', '.']).any(|token| token == word), "{word:?} in {rule}");
    }
}

#[test]
fn prompt_auto_names_scratch_and_background() {
    let rule = auto_rule();
    assert!(rule.contains("share files with the user through $SCRATCH"), "{rule}");
    assert!(
        rule.contains(
            "For long work, such as a server or a monitor, call shell with background: true; \
             you get a notice when it ends, so do not poll."
        ),
        "{rule}"
    );
    assert!(!rule.contains("Background processes stop"), "{rule}");
    // Jobs start in every mode; outside auto each one asks, and no text says otherwise.
    assert!(!rule.contains("need the auto mode"), "{rule}");
}

#[test]
fn gate_off_preamble_says_that_full_mode_is_off_and_who_turns_it_on() {
    // A model that does not know of full mode tells the user that it does not exist.
    for mode in [Mode::Manual, Mode::Cautious, Mode::Auto] {
        let text = LiveState { mode, ..minimal() }.render();
        assert!(text.contains("Full mode is off, so a turn runs only in the first three:\n"));
        assert!(
            text.contains(
                "\n- full: off. In full mode, commands run as the user, with no sandbox and \
                 no question. Only the user can turn it on, with efr config set \
                 permissions.allow_full true; never set it yourself.\n"
            ),
            "{text}"
        );
        // The rule of full mode is for a turn that can run in it.
        assert!(!text.contains("efr refuses only a delete of ~ or /"), "{text}");
    }
}

#[test]
fn full_preamble_names_full_and_its_rule() {
    let state = LiveState { mode: Mode::Full, full_allowed: true, ..minimal() };
    assert_snapshot!(settings_part(&state));
    let text = state.render();
    assert!(text.contains("\nPermission mode: full\n"), "{text}");
    assert!(text.contains("efr has four permission modes and no others:\n"), "{text}");
    assert!(
        text.contains(
            "\n- full: do what the user asks. Commands run as the user, with no sandbox and no \
             question. efr refuses only a delete of ~ or / (such as rm -rf ~ or rm -rf /*); \
             delete narrower paths that you can name. sudo asks for the user's password at \
             their terminal; when nobody types it, the command stops. If efr refuses an \
             action, do not try it another way. For long work, call shell with background: \
             true.\n"
        ),
        "{text}"
    );
    // Efr's r017 plan, 3.5: the rule promises no question and no floor that full mode
    // no longer has.
    for old in ["still denies", "asks the user before", "a system dir or a project"] {
        assert!(!text.contains(old), "{old}: {text}");
    }
    // A full turn names full also when the gate went off after the turn started.
    let off = LiveState { full_allowed: false, ..state };
    assert!(off.render().contains("four permission modes"));
}

#[test]
fn the_four_modes_are_in_the_preamble_when_full_mode_is_allowed() {
    for mode in Mode::ALL {
        let text = LiveState { mode, full_allowed: true, ..minimal() }.render();
        assert_eq!(text.matches("\n- ").count(), 4, "{text}");
        assert!(text.contains(&format!("\nPermission mode: {mode}\n")), "{text}");
        assert!(text.contains("\n- full: do what the user asks."), "{text}");
    }
}

/// A command left running in the hidden shell since the epoch.
fn busy(input: efr_protocol::InputWait, contained: bool) -> efr_protocol::BusyShell {
    efr_protocol::BusyShell {
        call_id: "01920000-0000-7000-8000-000000000003".parse().unwrap(),
        command: "rsync -a -e ssh\n  u@h:src/ dst/".to_owned(),
        since: Timestamp::UNIX_EPOCH,
        contained,
        input,
        looks_secret: false,
        prompt: "u@h's password: ".to_owned(),
        approved_by: Some(efr_protocol::ApprovedBy::You),
    }
}

/// The lines of the block that name the hidden shell's busy command.
fn busy_lines(state: &LiveState) -> Vec<String> {
    state
        .render()
        .lines()
        .filter(|line| line.starts_with("The hidden shell still runs"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_command_left_running_is_in_the_preamble() {
    use efr_protocol::InputWait;
    let at = |input, contained| LiveState {
        busy_shell: Some(busy(input, contained)),
        now: Timestamp::from_second(200).unwrap(),
        ..minimal()
    };
    assert_eq!(
        busy_lines(&at(InputWait::Hidden, false)),
        ["The hidden shell still runs: `rsync -a -e ssh u@h:src/ dst/` (for 3 min; it waits for \
          a password). The next shell call fails at once while it waits; the user answers or \
          stops it with ,shell. Never ask the user to type the answer at their prompt."]
    );
    assert_eq!(
        busy_lines(&at(InputWait::None, false)),
        ["The hidden shell still runs: `rsync -a -e ssh u@h:src/ dst/` (for 3 min). The next \
          shell call waits for it to end; the user can stop it with ,shell."]
    );
    // A command in the sandbox never gets a password, so the line says input.
    let contained = busy_lines(&at(InputWait::Visible, true));
    assert!(contained[0].contains("(for 3 min; it waits for input)"), "{contained:?}");
    // The prompt row is the program's text: it never goes into the block.
    assert!(!at(InputWait::Hidden, false).render().contains("password: "));
}

#[test]
fn no_busy_line_by_default() {
    assert!(busy_lines(&minimal()).is_empty());
    assert!(busy_lines(&full()).is_empty());
}

#[test]
fn the_first_turn_on_another_model_names_the_model_before_once() {
    let mut state = minimal();
    state.switched_from = Some(efr_protocol::SwitchedModel {
        provider: Some("anthropic-api".to_owned()),
        model: "claude-opus-5-5".to_owned(),
        effort: None,
        default_effort: None,
    });
    let text = state.render();
    assert!(
        text.contains(
            "\nThe earlier turns of this conversation ran on claude-opus-5-5 (anthropic-api). \
             You read their text, tool calls and results, but not their reasoning.\n"
        ),
        "{text}"
    );
    assert!(!minimal().render().contains("The earlier turns"), "only after a switch");
}

/// The line about web search (the build spec of web search, 3.6): a manual turn on a
/// provider with a web tool says that search is off and how the user turns it on (the
/// model's own sentence of TM-Web 9 needs both), the setting `off` names the setting, and
/// a stored copy says how old it can be. The line stands after the mode.
#[test]
fn the_web_line_says_why_search_is_off_or_that_it_reads_a_stored_copy() {
    let manual = LiveState { mode: Mode::Manual, web: WebPlan::Off(WhyOff::Manual), ..minimal() };
    let text = manual.render();
    assert!(
        text.contains(
            "Permission mode: manual\nWeb search is off in manual mode. The user turns it on \
             with \",mode cautious\" in this terminal.\nModel: gpt-5.5\n"
        ),
        "{text}"
    );
    let off = LiveState { web: WebPlan::Off(WhyOff::Setting), ..minimal() }.render();
    assert!(off.contains("Web search is off (web.search = \"off\" in efr's config).\n"), "{off}");
    let stored = LiveState { web: WebPlan::Stored(StoredCopyReason::Mode), ..minimal() }.render();
    assert!(
        stored.contains(
            "Web search reads a stored copy of the web, which can be some days old. The user \
             gets the live web with \",mode auto\".\n"
        ),
        "{stored}"
    );
    // NOTE: with `cached` a mode gives no live web, so the line names the setting.
    let cached =
        LiveState { web: WebPlan::Stored(StoredCopyReason::Setting), ..minimal() }.render();
    assert!(
        cached.contains(
            "Web search reads a stored copy of the web, which can be some days old \
             (web.search = \"cached\" in efr's config).\n"
        ),
        "{cached}"
    );
    for (line, text) in [(WEB_OFF_MANUAL, &text), (WEB_OFF_SETTING, &off), (WEB_STORED, &stored)] {
        assert_eq!(text.matches(line).count(), 1, "{text}");
    }
}

/// A turn whose provider has no web tool keeps the bytes of the block of before web
/// search, so no prompt cache breaks. A turn with the live web gets no line of search,
/// and only outside `full` the line of URLs.
#[test]
fn no_web_line_without_support_or_with_the_live_web() {
    let before = minimal().render();
    let full = LiveState { mode: Mode::Full, ..minimal() };
    let full_live = LiveState { web: WebPlan::Live, ..full.clone() }.render();
    assert_eq!(full_live, full.render());
    assert!(!before.contains("Web search"), "{before}");
    let live = LiveState { web: WebPlan::Live, web_fetch_limited: true, ..minimal() }.render();
    assert_eq!(live.replace(WEB_URLS, ""), before);
    let manual = LiveState { mode: Mode::Manual, ..minimal() };
    assert_eq!(
        manual.render(),
        LiveState { web: WebPlan::Off(WhyOff::NoSupport), ..manual.clone() }.render()
    );
    assert!(!manual.render().contains("Web search"));
}

/// Outside `full` the web tool of a provider that keeps its fetch to the pages of its
/// search opens only those pages, so the block sends a URL of the user to curl (efr's
/// r015 fix plan, C3); the line stands once, after the line of search, whether the web
/// is live or stored. A provider whose tool opens any URL, such as OpenAI's, gets no
/// such line, because it would be false there (the user's decision (a), r015 review S3).
#[test]
fn the_web_line_of_urls_stands_where_the_web_tool_takes_only_found_pages() {
    for mode in [Mode::Auto, Mode::Cautious] {
        for web in [WebPlan::Live, WebPlan::Stored(StoredCopyReason::Mode)] {
            let text = LiveState { mode, web, web_fetch_limited: true, ..minimal() }.render();
            assert_eq!(text.matches(WEB_URLS).count(), 1, "{mode} {web:?}: {text}");
            assert!(text.contains(&format!("{WEB_URLS}Model: ")), "{text}");
            let any_url = LiveState { mode, web, web_fetch_limited: false, ..minimal() };
            assert!(!any_url.render().contains(WEB_URLS), "{mode} {web:?}");
        }
    }
    assert!(WEB_URLS.contains("in auto, name its host in needs.hosts on the first call"));
    for (mode, web) in [
        (Mode::Full, WebPlan::Live),
        (Mode::Auto, WebPlan::Off(WhyOff::NoSupport)),
        (Mode::Auto, WebPlan::Off(WhyOff::Setting)),
        (Mode::Manual, WebPlan::Off(WhyOff::Manual)),
    ] {
        let text = LiveState { mode, web, web_fetch_limited: true, ..minimal() }.render();
        assert!(!text.contains(WEB_URLS), "{mode} {web:?}: {text}");
    }
}
