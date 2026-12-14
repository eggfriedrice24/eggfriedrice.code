use std::os::unix::fs::PermissionsExt as _;

use efr_protocol::{EffectiveSettings, Mode, ModeFallback, OverriddenSettings};
use efr_stdx::env::{Env, Var};
use pretty_assertions::assert_eq;

use super::{carried, hand_over, runs_as};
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
    let capped = EffectiveSettings {
        fallback: Some(ModeFallback {
            asked: Mode::Full,
            reason: ModeFallback::CARRIED_FULL_REASON.to_owned(),
        }),
        ..ran(Mode::Auto, Some(Mode::Full), false)
    };
    assert_eq!(carried(&capped), Some(Mode::Auto), "a pick of full hands auto over");
    let further = EffectiveSettings {
        fallback: Some(ModeFallback {
            asked: Mode::Full,
            reason: format!("{}; Landlock ABI 6", ModeFallback::CARRIED_FULL_REASON),
        }),
        ..ran(Mode::Cautious, Some(Mode::Full), false)
    };
    assert_eq!(carried(&further), None, "auto fell back too");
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

/// LN8-Pickup: the `↪` row names the mode of the turn only when the corner showed
/// another one, and never next to a fallback row.
#[test]
fn the_pick_up_row_names_the_mode_only_when_the_corner_showed_another() {
    let cautious = ran(Mode::Cautious, Some(Mode::Cautious), false);
    assert_eq!(runs_as(&cautious, Some(Mode::Auto)), Some(Mode::Cautious));
    assert_eq!(runs_as(&cautious, Some(Mode::Cautious)), None, "the same mode");
    assert_eq!(runs_as(&cautious, None), None, "no EFR_SHOWN_MODE: a plain efr send");
    let named = ran(Mode::Cautious, Some(Mode::Auto), true);
    assert_eq!(runs_as(&named, Some(Mode::Auto)), None, "the prompt named its mode");
    assert_eq!(runs_as(&ran(Mode::Auto, None, false), Some(Mode::Cautious)), None, "no pick");
    // A conversation in full: the fallback row names the mode, not the `↪` row.
    let capped = EffectiveSettings {
        fallback: Some(ModeFallback {
            asked: Mode::Full,
            reason: ModeFallback::CARRIED_FULL_REASON.to_owned(),
        }),
        ..ran(Mode::Auto, Some(Mode::Full), false)
    };
    assert_eq!(runs_as(&capped, Some(Mode::Cautious)), None);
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
