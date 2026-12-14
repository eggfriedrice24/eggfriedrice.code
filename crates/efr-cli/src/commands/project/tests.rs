use std::path::PathBuf;

use efr_protocol::{
    AdminConfigReloadResult, AdminProjectAdd, AdminProjectAddResult, AdminProjectIcon,
    AdminProjectIconResult, AdminProjectRemove, AdminProjectRemoveResult, AdminProjectRename,
    AdminProjectRenameResult, ConfigFileError, ErrorBody, ErrorCode, HELD_PROJECTS, HeldConfig,
    Method, Origin, ProjectInfo, ProjectsListResult,
};
use pretty_assertions::assert_eq;

use efr_test_support::design::{Depth, Frame, assert_rows};

use super::{changed_line, listing};
use crate::context::Context;
use crate::error::{CliError, Exit};
use crate::run;
use crate::testing::{TestEnv, capture, command, design_options};

fn app() -> ProjectInfo {
    ProjectInfo {
        id: "0192f0c1-7a00-7000-8000-000000000001".parse().unwrap(),
        root: "/home/user/project".into(),
        name: Some("project".to_owned()),
        icon: None,
    }
}

fn applied() -> AdminConfigReloadResult {
    AdminConfigReloadResult {
        applied: true,
        error: None,
        restart_needed: Vec::new(),
        warnings: Vec::new(),
    }
}

/// Runs `efr <args>` against a fake daemon that expects `expected` and answers with
/// `answer`, and returns the exit code, stdout and stderr.
async fn against<T: serde::Serialize>(
    ctx: &Context,
    env: &TestEnv,
    args: &[&str],
    expected: Method,
    answer: Result<T, ErrorBody>,
) -> (Exit, String, String) {
    let daemon = env.listen();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        assert_eq!(conn.hello().origin, Origin::Cli);
        let (id, method) = conn.request().await;
        assert_eq!(method, expected);
        match &answer {
            Ok(value) => conn.reply(id, value).await,
            Err(body) => conn.fail(id, body.clone()).await,
        }
        conn.until_closed().await;
    };
    let line = command(args);
    let (exit, ()) = tokio::join!(run::run(&line, ctx, &mut out), script);
    (exit, captured.stdout(), captured.stderr())
}

#[test]
fn the_listing_aligns_the_roots_and_marks_a_project_without_a_name() {
    let list = ProjectsListResult {
        file: "/home/user/.config/efr/projects.toml".into(),
        projects: vec![
            app(),
            ProjectInfo {
                id: "0192f0c1-7a00-7000-8000-000000000002".parse().unwrap(),
                root: "/etc/nixos".into(),
                name: None,
                icon: None,
            },
            ProjectInfo {
                id: "0192f0c1-7a00-7000-8000-000000000003".parse().unwrap(),
                root: "/srv/site".into(),
                name: Some("site\x1b]52;c;aGk=\x07".to_owned()),
                icon: None,
            },
        ],
    };
    let text = listing(&list);
    assert!(!text.contains('\x1b'));
    insta::assert_snapshot!(text);
}

#[test]
fn an_empty_listing_says_how_to_add_one() {
    let list = ProjectsListResult {
        file: "/home/user/.config/efr/projects.toml".into(),
        projects: Vec::new(),
    };
    assert_eq!(
        listing(&list),
        "no project is registered in /home/user/.config/efr/projects.toml; efr project add registers the one you are in\n"
    );
}

#[tokio::test]
async fn add_without_a_path_asks_for_the_work_tree_of_the_current_directory() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectAdd(AdminProjectAdd {
        path: "/home/user/project".into(),
        name: None,
        git_root: true,
    });
    let answer = AdminProjectAddResult {
        project: app(),
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: applied(),
    };

    let (exit, stdout, stderr) =
        against(&ctx, &env, &["project", "add"], expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, "added the project project  ~/project\n");
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn add_with_a_path_registers_it_against_the_current_directory_with_its_name() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectAdd(AdminProjectAdd {
        path: "/home/user/project/../site".into(),
        name: Some("site".to_owned()),
        git_root: false,
    });
    let answer = AdminProjectAddResult {
        project: ProjectInfo { root: "/home/user/site".into(), name: Some("site".into()), ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: AdminConfigReloadResult {
            applied: false,
            error: Some(ConfigFileError {
                message: "unknown field `idle_minuets`".to_owned(),
                line: Some(2),
                column: Some(1),
                key: None,
            }),
            restart_needed: Vec::new(),
            warnings: Vec::new(),
        },
    };

    let args = ["project", "add", "../site", "--name", "site"];
    let (exit, stdout, stderr) = against(&ctx, &env, &args, expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "the registry was written: {stderr}");
    assert_eq!(stdout, "added the project site  ~/site\n");
    assert!(
        stderr.starts_with("efr: config.toml has an error, so the permissions keep the old projects until a reload succeeds: unknown field `idle_minuets`"),
        "{stderr}"
    );
}

#[tokio::test]
async fn add_while_a_full_turn_runs_says_the_sentence_of_the_hold() {
    let env = TestEnv::new();
    let ctx = env.context();
    let sentence = HeldConfig { loosens: vec![HELD_PROJECTS.to_owned()] }.sentence();
    let answer = AdminProjectAddResult {
        project: ProjectInfo { root: "/home/user/site".into(), name: Some("site".into()), ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: AdminConfigReloadResult {
            applied: false,
            error: Some(ConfigFileError {
                message: sentence.clone(),
                line: None,
                column: None,
                key: None,
            }),
            restart_needed: Vec::new(),
            warnings: Vec::new(),
        },
    };
    // NOTE: only the fields that a status must have, and the held change.
    let status = serde_json::json!({
        "daemon_id": "019a9b1c-3d00-7a10-8b20-000000000007",
        "version": "0.1.0",
        "protocol": efr_protocol::PROTOCOL_VERSION,
        "pid": 7,
        "started_at": "2026-12-14T10:00:00Z",
        "screen_backend": "vt100",
        "conversations": 0,
        "shells": 0,
        "providers": [],
        "config": {
            "path": "/home/user/.config/efr/config.toml",
            "exists": true,
            "held": { "loosens": [HELD_PROJECTS] },
        },
    });
    let daemon = env.listen();
    let (mut out, captured) = capture();
    let script = async {
        let mut conn = daemon.accept().await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::AdminProjectAdd(_)), "{}", method.name());
        conn.reply(id, &answer).await;
        let (id, method) = conn.request().await;
        assert!(matches!(method, Method::AdminStatus(_)), "{}", method.name());
        conn.reply(id, &status).await;
        conn.until_closed().await;
    };
    let line = command(&["project", "add", "../site", "--name", "site"]);

    let (exit, ()) = tokio::join!(run::run(&line, &ctx, &mut out), script);

    assert_eq!(exit, Exit::Success, "the registry was written");
    assert_eq!(captured.stdout(), "added the project site  ~/site\n");
    assert_eq!(captured.stderr(), format!("efr: {sentence}\n"));
}

#[tokio::test]
async fn remove_names_the_project_it_took_out() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected =
        Method::AdminProjectRemove(AdminProjectRemove { path: "/home/user/project/sub".into() });
    let answer = AdminProjectRemoveResult {
        project: ProjectInfo { name: None, ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: applied(),
    };

    let (exit, stdout, stderr) =
        against(&ctx, &env, &["project", "remove", "sub"], expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, "removed the project at ~/project\n");
}

#[tokio::test]
async fn rename_without_a_path_names_the_project_of_the_current_directory() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectRename(AdminProjectRename {
        path: "/home/user/project".into(),
        name: "harness 🍳".into(),
        git_root: true,
    });
    let answer = AdminProjectRenameResult {
        project: ProjectInfo { name: Some("harness 🍳".into()), ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: applied(),
    };

    let args = ["project", "rename", "harness 🍳"];
    let (exit, stdout, stderr) = against(&ctx, &env, &args, expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, "renamed the project harness 🍳  ~/project\n");
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn rename_with_a_path_sends_it_against_the_current_directory() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectRename(AdminProjectRename {
        path: "/home/user/project/../site".into(),
        name: "site".into(),
        git_root: false,
    });
    let body = ErrorBody::new(
        ErrorCode::NotFound,
        "no project has the root /home/user/project/../site; efr project list shows the roots",
    );

    let args = ["project", "rename", "site", "../site"];
    let (exit, stdout, stderr) =
        against::<AdminProjectRenameResult>(&ctx, &env, &args, expected, Err(body)).await;

    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(stdout, "");
    assert!(stderr.contains("efr project list shows the roots"), "{stderr}");
}

#[tokio::test]
async fn icon_without_a_path_sets_the_icon_of_the_project_of_the_current_directory() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectIcon(AdminProjectIcon {
        path: "/home/user/project".into(),
        icon: Some("🍳".into()),
        git_root: true,
    });
    let answer = AdminProjectIconResult {
        project: ProjectInfo { icon: Some("🍳".into()), ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: applied(),
    };

    let args = ["project", "icon", "🍳"];
    let (exit, stdout, stderr) = against(&ctx, &env, &args, expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, "set the icon of the project project to 🍳  ~/project\n");
    assert_eq!(stderr, "");
}

#[tokio::test]
async fn icon_clear_takes_the_one_word_after_it_as_the_path() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectIcon(AdminProjectIcon {
        path: "/home/user/project/../site".into(),
        icon: None,
        git_root: false,
    });
    let answer = AdminProjectIconResult {
        project: ProjectInfo { root: "/home/user/site".into(), name: None, ..app() },
        file: "/home/user/.config/efr/projects.toml".into(),
        reload: applied(),
    };

    let args = ["project", "icon", "--clear", "../site"];
    let (exit, stdout, stderr) = against(&ctx, &env, &args, expected, Ok(answer)).await;

    assert_eq!(exit, Exit::Success, "{stderr}");
    assert_eq!(stdout, "removed the icon of the project at ~/site\n");
}

#[tokio::test]
async fn an_icon_that_the_daemon_refuses_is_its_reason_and_exit_one() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected = Method::AdminProjectIcon(AdminProjectIcon {
        path: "/home/user/project".into(),
        icon: Some("👩\u{200d}💻".into()),
        git_root: true,
    });
    let reason = "👩\u{200d}💻 joins 2 emoji. zsh and the terminal count its width differently. Use one emoji or symbol.";
    let body = ErrorBody::new(ErrorCode::Invalid, reason);

    let args = ["project", "icon", "👩\u{200d}💻"];
    let (exit, stdout, stderr) =
        against::<AdminProjectIconResult>(&ctx, &env, &args, expected, Err(body)).await;

    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(stdout, "");
    assert_eq!(stderr, format!("efr: {reason}\n"));
}

#[tokio::test]
async fn icon_clear_with_an_icon_and_a_path_is_a_usage_error() {
    let env = TestEnv::new();
    let (mut out, captured) = capture();
    let args = ["project", "icon", "--clear", "🍳", "../site"];
    let exit = run::run(&command(&args), &env.context(), &mut out).await;
    assert_eq!(exit, Exit::Usage);
    assert!(captured.stderr().contains("--clear takes no icon"), "{}", captured.stderr());
}

/// TM-Scope 29: `efr project icon 🍳` says `set the icon of the project app to 🍳  ~/p/app`
/// and `--clear` says `removed the icon of the project app  ~/p/app`: the name bold in
/// the text role, the icon plain, the root muted, in each depth.
#[test]
fn the_lines_of_a_set_and_a_cleared_icon_are_the_board() {
    let frame = Frame::load("TM-Scope", 29).unwrap();
    let row = |start: &str| frame.rows.iter().position(|row| row.text.starts_with(start)).unwrap();
    let (set, removed) = (row("set the icon"), row("removed the icon"));
    let app =
        ProjectInfo { root: "/home/user/p/app".into(), name: Some("app".to_owned()), ..app() };
    let with_icon = ProjectInfo { icon: Some("🍳".into()), ..app.clone() };
    let home = Some("/home/user".as_ref());
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        assert_rows(&frame, set..=set, &super::icon_line(&with_icon, home, &options), depth);
        assert_rows(&frame, removed..=removed, &super::icon_line(&app, home, &options), depth);
    }
}

/// TM-Scope 29: a refused icon is the daemon's reason after `efr:` in the error role,
/// the joined emoji and the flag as typed.
#[test]
fn the_lines_of_a_refused_icon_are_the_board() {
    let frame = Frame::load("TM-Scope", 29).unwrap();
    let reasons = [
        "👩\u{200d}💻 joins 2 emoji. zsh and the terminal count its width differently. Use one emoji or symbol.",
        "🇩🇪 is a flag. zsh and the terminal count its width differently. Use one emoji or symbol.",
    ];
    for reason in reasons {
        let row = frame.rows.iter().position(|row| row.text == format!("efr: {reason}")).unwrap();
        let error = CliError::IconRefused { reason: reason.to_owned() };
        for depth in Depth::ALL {
            let options = design_options(depth, frame.cols);
            let line = run::message_for(&error, "openai", &options);
            assert_rows(&frame, row..=row, &line, depth);
        }
    }
}

/// TM-Scope 30: `efr project list` puts a column of 2 cells before the names when a
/// project has an icon: the icon (an emoji of 2 columns, a Nerd Font glyph of 1), or
/// blanks.
#[test]
fn the_listing_with_icons_is_the_board() {
    let frame = Frame::load("TM-Scope", 30).unwrap();
    let project = |n: u8, root: &str, name: &str, icon: Option<&str>| ProjectInfo {
        id: format!("0192f0c1-7a00-7000-8000-0000000000{n:02}").parse().unwrap(),
        root: root.into(),
        name: Some(name.to_owned()),
        icon: icon.map(str::to_owned),
    };
    let list = ProjectsListResult {
        file: "/home/me/.config/efr/projects.toml".into(),
        projects: vec![
            project(1, "/home/me/p/app", "app", Some("🍳")),
            project(2, "/home/me/p/parser", "parser", Some("\u{e7a8}")),
            project(3, "/home/me/src/tool", "tool", None),
        ],
    };
    let text = listing(&list);
    for depth in Depth::ALL {
        assert_rows(&frame, 1..=3, &text, depth);
    }
    let without: Vec<ProjectInfo> =
        list.projects.iter().map(|p| ProjectInfo { icon: None, ..p.clone() }).collect();
    let plain = listing(&ProjectsListResult { projects: without, ..list });
    assert!(plain.starts_with("app     /home/me/p/app\n"), "{plain}");
}

#[tokio::test]
async fn a_refusal_of_the_daemon_is_its_message_and_exit_one() {
    let env = TestEnv::new();
    let ctx = env.context();
    let expected =
        Method::AdminProjectRemove(AdminProjectRemove { path: "/home/user/elsewhere".into() });
    let body = ErrorBody::new(ErrorCode::NotFound, "no project has the root /home/user/elsewhere");

    let args = ["project", "remove", "/home/user/elsewhere"];
    let (exit, stdout, stderr) =
        against::<AdminProjectRemoveResult>(&ctx, &env, &args, expected, Err(body)).await;

    assert_eq!(exit, Exit::DaemonError);
    assert_eq!(stdout, "");
    assert!(stderr.contains("no project has the root /home/user/elsewhere"), "{stderr}");
}

#[tokio::test]
async fn without_a_current_directory_a_relative_path_is_a_usage_error() {
    let env = TestEnv::new();
    let ctx = Context { cwd: None, ..env.context() };
    for args in [
        &["project", "add"][..],
        &["project", "remove", "sub"],
        &["project", "rename", "x"],
        &["project", "icon", "--clear"],
    ] {
        let (mut out, captured) = capture();
        let exit = run::run(&command(args), &ctx, &mut out).await;
        assert_eq!(exit, Exit::Usage, "{args:?}");
        assert!(captured.stderr().contains("the current directory is unknown"), "{args:?}");
    }
}

#[tokio::test]
async fn without_a_daemon_project_exits_with_three() {
    let env = TestEnv::new();
    let (mut out, captured) = capture();
    let exit = run::run(&command(&["project", "list"]), &env.context(), &mut out).await;
    assert_eq!(exit, Exit::NotRunning);
    assert!(captured.stderr().contains("systemctl --user start efrd"), "{}", captured.stderr());
}

#[test]
fn an_absolute_path_is_sent_as_given() {
    let env = TestEnv::new();
    let ctx = env.context();
    assert_eq!(
        super::absolute(&ctx, std::path::Path::new("/etc/nixos")).unwrap(),
        PathBuf::from("/etc/nixos")
    );
}

/// TM-Scope 21: `efr project add .` says `added the project tool  ~/src/tool`, the name
/// bold in the text role, the root muted with `~`, in each depth.
#[test]
fn the_line_of_an_added_project_is_the_board() {
    let frame = Frame::load("TM-Scope", 21).unwrap();
    let row = frame.rows.iter().position(|row| row.text.starts_with("added the project")).unwrap();
    let project =
        ProjectInfo { root: "/home/user/src/tool".into(), name: Some("tool".to_owned()), ..app() };
    for depth in Depth::ALL {
        let options = design_options(depth, frame.cols);
        let line = changed_line("added", &project, Some("/home/user".as_ref()), &options);
        assert_rows(&frame, row..=row, &line, depth);
    }
}
