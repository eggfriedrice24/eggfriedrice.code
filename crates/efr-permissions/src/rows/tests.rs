//! The built-in rows of full mode and of a job outside `auto`, one line at a time.

use efr_protocol::ExitKind;
use pretty_assertions::assert_eq;
use rstest::rstest;

use super::hits;

/// Each command of `line` that a row names: its part, its kind, and whether full mode
/// asks and a job is refused.
fn found(line: &str) -> Vec<(String, ExitKind, bool, bool)> {
    hits(line).into_iter().map(|hit| (hit.part, hit.row.kind, hit.row.full, hit.row.job)).collect()
}

/// The kind, the full flag and the job flag of the one command of `line` that a row
/// names.
fn one(line: &str) -> (ExitKind, bool, bool) {
    let found = found(line);
    assert_eq!(found.len(), 1, "{line:?}: {found:?}");
    let (_, kind, full, job) = &found[0];
    (*kind, *full, *job)
}

const P: ExitKind = ExitKind::Privilege;
const L: ExitKind = ExitKind::Persistence;

#[rstest]
#[case::yay("yay -S foo", P, false)]
#[case::paru("paru -Syu", P, false)]
#[case::pikaur("pikaur -S x", P, false)]
#[case::aura("aura -A x", P, false)]
#[case::docker_ps("docker ps", P, false)]
#[case::docker_run("docker run -d alpine", P, true)]
#[case::docker_run_after_option("docker --context prod run alpine", P, true)]
#[case::docker_container_run("docker container run alpine", P, true)]
#[case::podman_ps("podman ps", P, false)]
#[case::podman_run("podman run --rm alpine", P, true)]
#[case::podman_run_after_flag("podman --remote run alpine", P, true)]
#[case::machinectl("machinectl shell x", P, false)]
#[case::nsenter("nsenter -t 1 -m", P, false)]
#[case::passwd("passwd", P, false)]
#[case::chsh("chsh -s /bin/zsh", P, false)]
#[case::chfn("chfn -f x", P, false)]
#[case::newgrp("newgrp docker", P, false)]
#[case::busctl_call("busctl call org.x /x org.x M", P, true)]
#[case::busctl_user_emit("busctl --user emit /x org.x S", P, true)]
#[case::busctl_set_property("busctl set-property org.x /x org.x P b true", P, true)]
#[case::gdbus_call("gdbus call --session --dest org.x", P, false)]
#[case::gdbus_emit("gdbus emit --session --object-path /x", P, false)]
#[case::systemctl_restart("systemctl restart sshd", P, true)]
#[case::systemctl_enable("systemctl enable --now x.service", P, true)]
#[case::systemctl_reboot("systemctl reboot", P, true)]
#[case::systemctl_remote_start("systemctl -H box start x", P, true)]
#[case::hostnamectl_set("hostnamectl set-hostname box", P, false)]
#[case::hostnamectl_hostname("hostnamectl hostname box", P, false)]
#[case::timedatectl_set("timedatectl set-timezone UTC", P, false)]
#[case::localectl_set("localectl set-locale LANG=C", P, false)]
#[case::loginctl_terminate("loginctl terminate-session 2", P, false)]
#[case::systemd_run("systemd-run --scope x", P, true)]
fn privilege_rows(#[case] line: &str, #[case] kind: ExitKind, #[case] job: bool) {
    assert_eq!(one(line), (kind, true, job), "{line:?}");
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
fn persistence_rows(#[case] line: &str) {
    assert_eq!(one(line), (L, true, true), "{line:?}");
}

#[rstest]
#[case::start("systemctl --user start x.service")]
#[case::restart("systemctl --user restart x")]
#[case::option_after("systemctl start --user x")]
fn a_user_unit_start_is_a_job_row_only(#[case] line: &str) {
    assert_eq!(one(line), (L, false, true), "{line:?}");
}

#[rstest]
#[case::status("systemctl status x")]
#[case::failed("systemctl --failed")]
#[case::user_status("systemctl --user status x")]
#[case::list("systemctl list-units")]
#[case::user_stop("systemctl --user stop x")]
#[case::crontab_list("crontab -l")]
#[case::hostnamectl("hostnamectl")]
#[case::hostnamectl_read("hostnamectl hostname")]
#[case::timedatectl("timedatectl status")]
#[case::loginctl("loginctl list-sessions")]
#[case::busctl_list("busctl list")]
#[case::gdbus_introspect("gdbus introspect --session --dest org.x --object-path /x")]
#[case::cargo("cargo build")]
#[case::echo_word("echo docker")]
#[case::grep_word("grep crontab notes.txt")]
#[case::sudo("sudo pacman -Syu")]
fn read_forms_and_other_commands_have_no_row(#[case] line: &str) {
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
    let kinds: Vec<(&str, ExitKind, bool)> =
        found.iter().map(|(part, kind, _, job)| (part.as_str(), *kind, *job)).collect();
    assert_eq!(
        kinds,
        [
            ("docker ps", P, false),
            ("docker run x", P, true),
            ("systemctl --user enable y", L, true)
        ]
    );
}

#[test]
fn a_line_with_no_row_program_is_not_split() {
    // The quick check: no word of the line names a program of a row.
    assert_eq!(found("cargo test -- --nocapture | tee out.txt"), []);
}
