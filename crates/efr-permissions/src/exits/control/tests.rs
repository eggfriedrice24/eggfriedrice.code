//! The match of a `ControlPath` pattern.

use rstest::rstest;

use super::matches_pattern;

#[rstest]
#[case::exact("/tmp/cm", "/tmp/cm", true)]
#[case::exact_other("/tmp/cm", "/tmp/cm2", false)]
#[case::hash("/home/u/.cache/ssh/%C", "/home/u/.cache/ssh/0a1b2c", true)]
#[case::hash_other_dir("/home/u/.cache/ssh/%C", "/home/u/.cache/other/0a1b2c", false)]
#[case::tokens("/tmp/%r@%h:%p", "/tmp/u@example.org:22", true)]
#[case::tokens_need_the_at("/tmp/%r@%h:%p", "/tmp/u-example.org:22", false)]
#[case::variable("${XDG_RUNTIME_DIR}/ssh-%C", "/run/user/1000/ssh-0a1b", true)]
#[case::percent("/tmp/100%%-%h", "/tmp/100%-host", true)]
#[case::none("none", "none", false)]
#[case::prefix_only("/tmp/cm-%C", "/srv/tmp/cm-x", false)]
fn control_path_pattern(#[case] pattern: &str, #[case] path: &str, #[case] expected: bool) {
    assert_eq!(matches_pattern(pattern, path), expected, "{pattern:?} {path:?}");
}
