use std::os::unix::fs::PermissionsExt as _;

use efr_protocol::{EffectiveSettings, Mode, ModeFallback, OverriddenSettings};
use efr_stdx::env::{Env, Var};
use pretty_assertions::assert_eq;

use super::{carried, hand_over};
use crate::context::Context;
use crate::testing::TestEnv;

/// The settings of a turn that ran in `mode` with the pick `pick`; `named` when its
/// prompt named the mode.
fn ran(mode: Mode, pick: Option<Mode>, named: bool) -> EffectiveSettings {
    EffectiveSettings {
        mode,
        model: "gpt-5.5".to_owned(),
        effort: None,
        default_effort: None,
        provider: None,
        many_accounts: false,
        overridden: OverriddenSettings { mode: named, ..OverriddenSettings::default() },
        fallback: None,
        mode_pick: pick,
    }
}

#[test]
fn a_turn_that_ran_in_the_pick_hands_its_mode_over_and_never_full() {
    assert_eq!(carried(&ran(Mode::Manual, Some(Mode::Manual), false)), Some(Mode::Manual));
    assert_eq!(carried(&ran(Mode::Auto, Some(Mode::Full), false)), Some(Mode::Auto));
    assert_eq!(carried(&ran(Mode::Full, Some(Mode::Full), false)), None, "never full");
    assert_eq!(carried(&ran(Mode::Auto, Some(Mode::Auto), true)), None, "the prompt named it");
    assert_eq!(carried(&ran(Mode::Cautious, None, false)), None, "no pick");
    let fell_back = EffectiveSettings {
        fallback: Some(ModeFallback {
            asked: Mode::Auto,
            reason: "bubblewrap is not installed".to_owned(),
        }),
        ..ran(Mode::Cautious, Some(Mode::Auto), false)
    };
    assert_eq!(carried(&fell_back), None, "a turn that fell back hands nothing over");
}

fn with_mode_file(env: &TestEnv, path: &std::path::Path) -> Context {
    Context { env: Env::fixed([(Var::ModeFile, path.as_os_str())]), ..env.context() }
}

#[tokio::test]
async fn the_mode_goes_to_the_plugins_file_as_one_private_word() {
    let env = TestEnv::new();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("drafts").join("4242.1.9.mode");
    let ctx = with_mode_file(&env, &path);

    hand_over(&ctx, Mode::Full).await;

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "full");
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);
}

#[tokio::test]
async fn without_the_plugin_nothing_is_written() {
    let env = TestEnv::new();
    hand_over(&env.context(), Mode::Auto).await;
    let dir = tempfile::tempdir().unwrap();
    let blocked = dir.path().join("not-a-dir");
    std::fs::write(&blocked, "").unwrap();
    // NOTE: a file where the directory must be: the write fails and nothing else does.
    hand_over(&with_mode_file(&env, &blocked.join("x.mode")), Mode::Auto).await;
    assert!(!blocked.join("x.mode").exists());
}
