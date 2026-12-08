use efr_shell::{CommandResult, Completion};
use efr_stdx::shell_words;
use rstest::rstest;
use serde_json::json;

use super::ProbeLine;
use crate::ProbeAsk;

/// What the call's run reported: the exit code, the count of the sandbox's launcher
/// (`None`: no count, as for a direct call), whether the options of the child shell are
/// strict (`None`: not known), and whether the call wrote any output.
#[derive(Debug, Clone, Copy)]
struct Ran {
    code: i32,
    count: Option<u64>,
    strict: Option<bool>,
    output: bool,
}

/// A contained call whose launcher counted `count` bytes and found no strict option.
const fn counted(code: i32, count: u64) -> Ran {
    Ran { code, count: Some(count), strict: Some(false), output: count > 0 }
}

/// A contained call whose stages hid their stderr: the launcher counted 0 bytes, the
/// options are not strict, and the output has a line (of the stdout).
const fn hidden(code: i32) -> Ran {
    Ran { code, count: Some(0), strict: Some(false), output: true }
}

/// A call typed into the hidden shell: no launcher fact.
const fn direct(code: i32, output: bool) -> Ran {
    Ran { code, count: None, strict: None, output }
}

fn result(ran: Ran) -> CommandResult {
    let output = if ran.output { "a line\n" } else { "" };
    let mut result = CommandResult::finished(Some(ran.code), output, "/p");
    if ran.count.is_some() || ran.strict.is_some() {
        let launcher = json!({ "stderr_bytes": ran.count, "strict_options": ran.strict });
        result = result.with_sandbox(serde_json::from_value(launcher).unwrap());
    }
    result
}

fn quiet(line: &str, ran: Ran) -> bool {
    ProbeLine::of(line, &shell_words::split(line)).is_some_and(|probe| probe.quiet(&result(ran)))
}

// The table of the quiet rule (efr's r016 plan, section 5), one row for each line.
#[rstest]
#[case::probe_said_no("rg TODO src", counted(1, 0), true)]
#[case::probe_hid_its_stderr("rg TODO src 2>/dev/null", hidden(2), true)]
#[case::probe_wrote_to_stderr("rg 'a(' src", counted(2, 31), false)]
#[case::probe_stderr_in_the_output("rg TODO src 2>&1", hidden(1), false)]
#[case::after_a_test("test -d x && rg y z 2>/dev/null", counted(1, 0), true)]
#[case::the_list_is_the_probe_alone("make build; rg TODO src 2>/dev/null", hidden(1), true)]
#[case::after_make("make build && test -f out/bin 2>/dev/null", hidden(2), false)]
#[case::after_pytest("pytest -q tests && rg TODO src 2>/dev/null", hidden(1), false)]
#[case::after_or("make build || test -f out/bin", counted(1, 0), false)]
#[case::cd_wrote_to_stderr("cd missing && rg x 2>/dev/null", counted(1, 40), false)]
#[case::after_cd("cd src && rg x", counted(1, 0), true)]
#[case::after_a_group("{ make build; } && rg x 2>/dev/null", hidden(2), false)]
#[case::not_found("rg x src", counted(127, 0), false)]
#[case::a_signal("rg x src", counted(137, 0), false)]
#[case::direct_with_output("rg x src", direct(1, true), false)]
#[case::direct_with_no_output("rg x src", direct(1, false), true)]
// NOTE: zsh writes its own errors to the shell's stderr, past the `2>/dev/null` of the
// stage, and exits 1 without running the probe: the count holds them.
#[case::zsh_found_no_glob("rg x *.nomatch 2>/dev/null", counted(1, 40), false)]
#[case::zsh_found_no_file("rg x <nofile 2>/dev/null", counted(1, 38), false)]
#[case::direct_hid_its_stderr("rg x src 2>/dev/null", direct(1, true), false)]
#[case::direct_hid_its_stderr_and_wrote_nothing("rg x src 2>/dev/null", direct(1, false), true)]
#[case::no_probe("cargo test", counted(101, 0), false)]
fn the_quiet_rule(#[case] line: &str, #[case] ran: Ran, #[case] quiet_probe: bool) {
    assert_eq!(quiet(line, ran), quiet_probe, "{line:?} {ran:?}");
}

#[rstest]
// errexit can end the line at `make`, with its code.
#[case::a_command_before_the_list("make build; rg TODO src 2>/dev/null")]
// pipefail can give the pipeline the code of `make`.
#[case::a_piped_probe("make 2>/dev/null | rg x 2>/dev/null")]
fn a_line_that_an_option_could_change_needs_the_options_of_the_launcher(#[case] line: &str) {
    let plain = Ran { code: 1, count: Some(0), strict: Some(false), output: true };
    assert!(quiet(line, plain), "{line:?}");
    for strict in [Some(true), None] {
        let ran = Ran { strict, ..plain };
        assert!(!quiet(line, ran), "{line:?} {ran:?}");
    }
    assert!(!quiet(line, direct(1, false)), "{line:?}: a direct call has no launcher fact");
}

#[test]
fn a_line_that_no_option_can_change_needs_no_options() {
    let ran = Ran { code: 1, count: Some(0), strict: Some(true), output: false };
    assert!(quiet("cd src && rg x", ran));
}

#[rstest]
#[case::set("set -o pipefail; cat f | rg x 2>/dev/null")]
#[case::setopt("setopt errexit; make; rg x 2>/dev/null")]
#[case::in_a_group("{ set -e; }; make; rg x 2>/dev/null")]
#[case::sourced(". ./env.sh; make; rg x 2>/dev/null")]
#[case::the_options_table("options[errexit]=on; make; rg x 2>/dev/null")]
#[case::an_expansion("$cmd errexit; make; rg x 2>/dev/null")]
fn a_line_that_may_set_an_option_itself_is_no_probe(#[case] line: &str) {
    assert_eq!(ProbeLine::of(line, &shell_words::split(line)), None, "{line:?}");
}

#[test]
fn a_line_that_sets_an_option_where_it_cannot_matter_stays_a_probe() {
    let line = "rg x $(set -e) 2>/dev/null";
    assert!(ProbeLine::of(line, &shell_words::split(line)).is_some());
}

#[rstest]
#[case::visible_and_plain("rg TODO src", ProbeAsk { count_stderr: true, check_options: false })]
#[case::hidden_and_plain("rg TODO src 2>/dev/null", ProbeAsk { count_stderr: true, check_options: false })]
#[case::visible_member("test -d x && rg y 2>/dev/null", ProbeAsk { count_stderr: true, check_options: false })]
#[case::hidden_after_a_command("make; rg x 2>/dev/null", ProbeAsk { count_stderr: true, check_options: true })]
#[case::visible_in_a_pipe("systemctl --user list-unit-files | rg -i rex", ProbeAsk { count_stderr: true, check_options: true })]
fn what_a_probe_asks_of_the_launcher(#[case] line: &str, #[case] ask: ProbeAsk) {
    let probe = ProbeLine::of(line, &shell_words::split(line)).unwrap();
    assert_eq!(probe.ask(), ask, "{line:?}");
}

#[test]
fn a_call_that_did_not_end_or_exited_0_is_never_quiet() {
    let line = "rg x";
    let probe = ProbeLine::of(line, &shell_words::split(line)).unwrap();
    let left = result(counted(1, 0)).with_completion(Completion::StillRunning);
    assert!(!probe.quiet(&left));
    assert!(!probe.quiet(&result(counted(0, 0))));
}
