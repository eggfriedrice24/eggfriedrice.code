//! The labels read the one command of an `outside` or login line, and only name a kind
//! or make a route stricter.

use efr_protocol::{ExitKind, ExitSource, Grant};
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::{PUBLISH_NOTE, apply};
use crate::{Approver, ExitNeed};

fn outside() -> ExitNeed {
    let mut need = ExitNeed::new(ExitKind::Outside, "needs.outside", ExitSource::Needs);
    need.approver = Approver::User;
    need
}

fn login() -> ExitNeed {
    let mut need = ExitNeed::new(ExitKind::MaskedRead, "needs.env NPM_TOKEN", ExitSource::Needs);
    need.grants = vec![Grant::Env { name: "NPM_TOKEN".to_owned() }];
    need.approver = Approver::User;
    need.names = vec!["NPM_TOKEN".to_owned()];
    need
}

#[rstest]
#[case::sudo("sudo pacman -S ripgrep", "sudo pacman -S ripgrep")]
#[case::path("/usr/bin/sudo make install", "/usr/bin/sudo make install")]
#[case::wrapped("env LANG=C sudo id", "env LANG=C sudo id")]
#[case::helper("echo x | sudo tee /etc/x", "sudo tee /etc/x")]
#[case::doas("doas reboot", "doas reboot")]
#[case::scratch(
    "sudo find /var/lib/docker/containers -name config.v2.json -exec cat '{}' + > $SCRATCH/c.json",
    "sudo find /var/lib/docker/containers -name config.v2.json -exec cat {} +"
)]
fn an_outside_line_of_a_privileged_program_is_a_privilege_exit(
    #[case] line: &str,
    #[case] part: &str,
) {
    let mut found = vec![outside()];
    apply(line, &mut found);
    assert_eq!(found[0].kind, ExitKind::Privilege, "{line:?}");
    assert_eq!(&*found[0].part, part);
    assert_eq!(found[0].grants, []);
    assert!(found[0].runs_unsandboxed(), "{line:?}");
}

#[rstest]
#[case::plain("pacman -Qi ripgrep")]
#[case::opaque("$(echo sudo) id")]
#[case::word_only("echo sudo")]
fn an_outside_line_of_no_privileged_program_stays_outside(#[case] line: &str) {
    let mut found = vec![outside()];
    apply(line, &mut found);
    assert_eq!(found[0].kind, ExitKind::Outside, "{line:?}");
}

#[test]
fn a_contained_call_gets_no_privilege_label() {
    let mut found = vec![login()];
    apply("sudo id", &mut found);
    assert_eq!(found[0].kind, ExitKind::MaskedRead);
}

#[rstest]
#[case::npm("npm publish", "publish")]
#[case::pnpm("pnpm publish --access public", "publish")]
#[case::yarn("yarn publish", "publish")]
#[case::yarn_npm("yarn npm publish", "publish")]
#[case::cargo("cargo publish -p efr", "publish")]
#[case::yank("cargo yank --version 1.0.0 efr", "yank")]
#[case::owner("cargo owner --add someone", "owner")]
#[case::twine("twine upload dist/*", "upload")]
#[case::gem("gem push x.gem", "push")]
#[case::wrapped("env NODE_ENV=production npm publish", "publish")]
// NOTE: the split failed on `$?` and on `$SCRATCH` before r015, so such a publish
// passed the one-command rule with no guard (r015 review 2, S2).
#[case::status("cargo publish; echo \"exit=$?\"", "publish")]
#[case::scratch("npm publish $SCRATCH/pkg.tgz", "publish")]
fn a_login_line_that_publishes_is_guarded_by_its_verb(#[case] line: &str, #[case] verb: &str) {
    let mut found = vec![login()];
    apply(line, &mut found);
    assert_eq!(found[0].approver, Approver::Guarded, "{line:?}");
    assert_eq!(found[0].names, [verb]);
    assert!(found[0].notes.iter().any(|note| note == PUBLISH_NOTE));
    assert_eq!(found[0].grants, login().grants, "a label gives no grant");
}

#[rstest]
#[case::install("npm install")]
#[case::view("npm view efr")]
#[case::build("cargo build")]
#[case::gh("gh pr create")]
fn a_login_line_that_does_not_publish_keeps_its_route(#[case] line: &str) {
    let mut found = vec![login()];
    apply(line, &mut found);
    assert_eq!(found, vec![login()], "{line:?}");
}

#[test]
fn a_publish_with_no_login_gets_no_label() {
    let mut need =
        ExitNeed::new(ExitKind::Host, "needs.hosts registry.npmjs.org", ExitSource::Needs);
    need.grants = vec![Grant::OpenNetwork];
    let mut found = vec![need.clone()];
    apply("npm publish", &mut found);
    assert_eq!(found, vec![need]);
}
