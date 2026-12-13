//! The built-in rows of a job outside `auto`, one line at a time.

use efr_protocol::ExitKind;
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::hits;

/// Each command of `line` that a row names: its part and its kind.
fn found(line: &str) -> Vec<(String, ExitKind)> {
    hits(line).into_iter().map(|hit| (hit.part, hit.row.kind)).collect()
}

/// The kind of the one command of `line` that a row names.
fn one(line: &str) -> ExitKind {
    let found = found(line);
    assert_eq!(found.len(), 1, "{line:?}: {found:?}");
    found[0].1
}

const P: ExitKind = ExitKind::Privilege;
const L: ExitKind = ExitKind::Persistence;

#[rstest]
#[case::docker_run("docker run -d alpine")]
#[case::docker_run_after_option("docker --context prod run alpine")]
#[case::docker_container_run("docker container run alpine")]
#[case::podman_run("podman run --rm alpine")]
#[case::podman_run_after_flag("podman --remote run alpine")]
#[case::busctl_call("busctl call org.x /x org.x M")]
#[case::busctl_user_emit("busctl --user emit /x org.x S")]
#[case::busctl_set_property("busctl set-property org.x /x org.x P b true")]
#[case::systemctl_restart("systemctl restart sshd")]
#[case::systemctl_enable("systemctl enable --now x.service")]
#[case::systemctl_reboot("systemctl reboot")]
#[case::systemctl_remote_start("systemctl -H box start x")]
#[case::systemd_run("systemd-run --scope x")]
fn privilege_rows(#[case] line: &str) {
    assert_eq!(one(line), P, "{line:?}");
}

#[rstest]
#[case::crontab_edit("crontab -e")]
#[case::crontab_file("crontab my.cron")]
#[case::crontab_stdin("crontab -")]
#[case::at("at now + 1 hour")]
#[case::batch("batch")]
#[case::user_enable("systemctl --user enable --now x.service")]
#[case::user_enable_option_after("systemctl enable --user x.service")]
#[case::user_link("systemctl --user link ~/x.service")]
#[case::linger("loginctl enable-linger")]
#[case::no_linger("loginctl disable-linger u")]
#[case::user_run("systemd-run --user x")]
#[case::start("systemctl --user start x.service")]
#[case::restart("systemctl --user restart x")]
#[case::option_after("systemctl start --user x")]
fn persistence_rows(#[case] line: &str) {
    assert_eq!(one(line), L, "{line:?}");
}

/// A command whose process or change ends with the job has no row (efr's r017 plan,
/// D8): the rows of full mode's old questions are gone.
#[rstest]
#[case::status("systemctl status x")]
#[case::failed("systemctl --failed")]
#[case::user_status("systemctl --user status x")]
#[case::list("systemctl list-units")]
#[case::user_stop("systemctl --user stop x")]
#[case::crontab_list("crontab -l")]
#[case::hostnamectl("hostnamectl")]
#[case::hostnamectl_set("hostnamectl set-hostname box")]
#[case::timedatectl("timedatectl set-timezone UTC")]
#[case::localectl("localectl set-locale LANG=C")]
#[case::loginctl("loginctl list-sessions")]
#[case::loginctl_terminate("loginctl terminate-session 2")]
#[case::busctl_list("busctl list")]
#[case::gdbus_call("gdbus call --session --dest org.x")]
#[case::gdbus_introspect("gdbus introspect --session --dest org.x --object-path /x")]
#[case::yay("yay -S foo")]
#[case::paru("paru -Syu")]
#[case::docker_ps("docker ps")]
#[case::podman_ps("podman ps")]
#[case::machinectl("machinectl shell x")]
#[case::nsenter("nsenter -t 1 -m")]
#[case::passwd("passwd")]
#[case::chsh("chsh -s /bin/zsh")]
#[case::newgrp("newgrp docker")]
#[case::cargo("cargo build")]
#[case::echo_word("echo docker")]
#[case::grep_word("grep crontab notes.txt")]
#[case::sudo("sudo pacman -Syu")]
fn other_commands_have_no_row(#[case] line: &str) {
    assert_eq!(found(line), [], "{line:?}");
}

#[rstest]
#[case::wrapper("nice -n 5 docker run alpine", "nice -n 5 docker run alpine")]
#[case::path("/usr/bin/crontab -e", "/usr/bin/crontab -e")]
#[case::env("env X=1 systemd-run --user x", "env X=1 systemd-run --user x")]
#[case::second_part("cargo build && docker run x", "docker run x")]
#[case::substitution("echo $(crontab -e)", "crontab -e")]
#[case::group("{ ls; at now; }", "at now")]
fn a_row_reads_wrappers_paths_and_every_part(#[case] line: &str, #[case] part: &str) {
    let found = found(line);
    assert_eq!(found.len(), 1, "{line:?}: {found:?}");
    assert_eq!(found[0].0, part, "{line:?}");
}

#[test]
fn each_command_gets_its_first_row() {
    let found = found("docker ps; docker run x; systemctl --user enable y");
    let kinds: Vec<(&str, ExitKind)> =
        found.iter().map(|(part, kind)| (part.as_str(), *kind)).collect();
    assert_eq!(kinds, [("docker run x", P), ("systemctl --user enable y", L)]);
}

#[test]
fn a_line_with_no_row_program_is_not_split() {
    // The quick check: no word of the line names a program of a row.
    assert_eq!(found("cargo test -- --nocapture | tee out.txt"), []);
}
