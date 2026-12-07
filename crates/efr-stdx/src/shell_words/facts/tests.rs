use pretty_assertions::assert_eq;
use proptest::prelude::*;
use rstest::rstest;

use super::super::split;
use super::{LastCommand, MemberKind, Stage, Stderr, facts, is_probe};

/// The line of the rex turn of the boards: 4 commands, the last one a probe whose
/// stderr goes to `/dev/null`.
const REX: &str = "which rex; systemctl --user list-unit-files | rg -i rex; systemctl \
                   list-unit-files | rg -i rex; rg -il rex ~/.config/systemd ~/.config/autostart \
                   ~/.config/hypr ~/.config/sway ~/.config/niri ~/.xinitrc ~/.zprofile 2>/dev/null";

/// The status line of the rex turn.
const REX_STATUS: &str = "systemctl --user status rex.socket rex.service --no-pager; systemctl \
                          --user cat rex.service rex.socket --no-pager; journalctl --user -u \
                          rex.service -u rex.socket -b --no-pager | tail -40";

/// The write of the imv turn.
const IMV: &str = "mkdir -p ~/.local/share/applications && printf '[Desktop Entry]\\nName=imv\\n\
                   Exec=imv-dir %F\\n' > ~/.local/share/applications/imv.desktop && \
                   update-desktop-database ~/.local/share/applications";

fn programs(line: &str) -> Vec<(String, usize)> {
    facts(line).programs
}

fn owned(list: &[(&str, usize)]) -> Vec<(String, usize)> {
    list.iter().map(|(name, count)| ((*name).to_owned(), *count)).collect()
}

fn last(line: &str) -> LastCommand {
    facts(line).last.unwrap_or_else(|| panic!("no last command in {line:?}"))
}

#[test]
fn the_rex_line_has_4_commands_and_ends_in_a_hidden_probe() {
    let facts = facts(REX);
    assert_eq!(facts.commands, 4);
    assert_eq!(facts.programs, owned(&[("which", 1), ("systemctl", 2), ("rg", 3)]));
    assert_eq!(facts.heredoc_lines, None);
    let last = facts.last.unwrap();
    assert_eq!(last.stage.program, "rg");
    assert_eq!(last.stage.args[0], "-il");
    assert_eq!(last.stderr, Stderr::Hidden);
    assert!(last.list.is_empty());
    assert!(is_probe(&last.stage));
}

#[test]
fn the_rex_status_line_has_3_commands() {
    let facts = facts(REX_STATUS);
    assert_eq!(facts.commands, 3);
    assert_eq!(facts.programs, owned(&[("systemctl", 2), ("journalctl", 1), ("tail", 1)]));
    assert!(!is_probe(&facts.last.unwrap().stage));
}

#[test]
fn the_imv_line_has_3_commands() {
    let facts = facts(IMV);
    assert_eq!(facts.commands, 3);
    assert_eq!(
        facts.programs,
        owned(&[("mkdir", 1), ("printf", 1), ("update-desktop-database", 1)])
    );
    assert_eq!(facts.last.unwrap().list.len(), 2);
}

#[test]
fn a_here_document_gives_its_line_count_and_keeps_its_split() {
    let body: Vec<String> = (1..=12).map(|n| format!("- note {n} > out{n}")).collect();
    let line = format!("cat > notes.md <<'EOF'\n{}\nEOF", body.join("\n"));
    let facts = facts(&line);
    assert_eq!(facts.heredoc_lines, Some(12));
    assert_eq!(facts.commands, 1);
    assert_eq!(facts.programs, owned(&[("cat", 1)]));
    assert!(facts.breaks.is_empty(), "{:?}", facts.breaks);
    // The split still reads the body as commands, so the paths that it names stay
    // declared: the cat, 12 body lines and the end word.
    let split = split(&line);
    assert_eq!(split.commands.len(), 14);
    assert_eq!(split.commands[12].outputs[0].text, "out12");

    // Two documents add up; `<<-` strips the tabs of the end line; a command after the
    // body counts and breaks after the end line.
    let two = "cat <<A <<-B | wc -l\none\nA\ntwo\nthree\n\tB\nls";
    let facts = super::facts(two);
    assert_eq!(facts.heredoc_lines, Some(3));
    assert_eq!(facts.commands, 2);
    assert_eq!(facts.breaks, [two.len() - 2]);
    // A here-string is no here-document.
    assert_eq!(super::facts("rg x <<< \"$text\"").heredoc_lines, None);
    // A document whose end never comes runs to the end of the line.
    assert_eq!(super::facts("cat <<EOF\na\nb").heredoc_lines, Some(2));
}

#[rstest]
#[case::plain("ls", &["ls"])]
#[case::semicolons("which rex; rg x; ls", &["which rex;", " rg x;", " ls"])]
#[case::and_or("make && make test || echo failed", &["make &&", " make test ||", " echo failed"])]
#[case::newlines("ls\n\npwd\n", &["ls\n\n", "pwd\n"])]
#[case::operator_then_newline("make &&\n  make test", &["make &&\n", "  make test"])]
#[case::trailing_operator("ls;", &["ls;"])]
#[case::leading_blank_lines("\n\nls; pwd", &["\n\nls;", " pwd"])]
#[case::pipes_do_not_break("a | b |& c", &["a | b |& c"])]
#[case::background_does_not_break("a & b", &["a & b"])]
#[case::inside_a_group("(a; b) && c", &["(a; b) &&", " c"])]
#[case::inside_quotes("echo 'a; b' \"c && d\"; e", &["echo 'a; b' \"c && d\";", " e"])]
#[case::inside_a_substitution("x=$(a; b); c", &["x=$(a; b);", " c"])]
#[case::inside_an_if("if a; then b; fi; c", &["if a; then b; fi;", " c"])]
#[case::continued_line("a \\\n b; c", &["a \\\n b;", " c"])]
#[case::condition("[[ a && b ]] && c", &["[[ a && b ]] &&", " c"])]
fn breaks_cut_the_line_at_its_top_level_operators(#[case] line: &str, #[case] rows: &[&str]) {
    let breaks = facts(line).breaks;
    let mut start = 0;
    let mut pieces = Vec::new();
    for offset in breaks.iter().copied().chain([line.len()]) {
        pieces.push(&line[start..offset]);
        start = offset;
    }
    assert_eq!(pieces, rows, "{line:?}");
}

#[rstest]
#[case::two_pipelines("a | b; c", 2)]
#[case::and_list("a && b || c", 3)]
#[case::group("(cd x && make) && ls", 2)]
#[case::brace_group("{ a; b; } > log; c", 2)]
#[case::zsh_brace_group("{ a; b } && c", 2)]
#[case::if_fi("if test -f x; then rg y; else rg z; fi", 1)]
#[case::for_loop("for f in a b; do wc -l $f; done && echo ok", 2)]
#[case::while_loop("while read -r l; do echo $l; done < f", 1)]
#[case::case_esac("case $x in a) ls;; (b|c) pwd;; esac; echo", 2)]
#[case::arithmetic("(( n > 3 )) && echo big", 2)]
#[case::function("f() { rg x; }; f", 2)]
#[case::substitution("echo $(a; b; c)", 1)]
#[case::backticks("echo `a; b`", 1)]
#[case::comment("ls # a; b\npwd", 2)]
#[case::empty("", 0)]
#[case::blanks(" ;\n ", 0)]
fn commands_count_the_top_level_pipelines(#[case] line: &str, #[case] commands: usize) {
    assert_eq!(facts(line).commands, commands, "{line:?}");
}

#[rstest]
#[case::assignments("LC_ALL=C TZ=UTC sort -u x | uniq", &[("sort", 1), ("uniq", 1)])]
#[case::paths("/usr/bin/rg x; ./build.sh; rg y", &[("rg", 2), ("build.sh", 1)])]
#[case::quoted_program("\"rg\" x", &[("rg", 1)])]
#[case::not_inside_groups("(make) && ls && $(git rev-parse x)", &[("ls", 1)])]
#[case::condition("[[ -f x ]] && cat x", &[("[[", 1), ("cat", 1)])]
#[case::only_assignment("x=1", &[])]
fn programs_count_the_top_level_simple_commands(
    #[case] line: &str,
    #[case] expected: &[(&str, usize)],
) {
    assert_eq!(programs(line), owned(expected), "{line:?}");
}

/// The members of the list before the last command, and the stderr of the last one.
fn list(line: &str) -> (Vec<(MemberKind, Stderr)>, Stderr) {
    let last = last(line);
    (last.list.iter().map(|member| (member.kind, member.stderr)).collect(), last.stderr)
}

// The lines of the table of the quiet rule (plan section 5): the facts that the rule
// reads. efr-tools decides quiet or a real error from them and the exit and the count.
#[rstest]
#[case::probe_alone("rg TODO src", &[], Stderr::Terminal)]
#[case::probe_hidden("rg TODO src 2>/dev/null", &[], Stderr::Hidden)]
#[case::probe_to_stdout("rg TODO src 2>&1", &[], Stderr::Elsewhere)]
#[case::after_a_test("test -d x && rg y z 2>/dev/null", &[(MemberKind::Probe, Stderr::Terminal)], Stderr::Hidden)]
#[case::after_a_semicolon("make build; rg TODO src 2>/dev/null", &[], Stderr::Hidden)]
#[case::after_make("make build && test -f out/bin 2>/dev/null", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Hidden)]
#[case::after_pytest("pytest -q tests && rg TODO src 2>/dev/null", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Hidden)]
#[case::after_or("make build || test -f out/bin", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Terminal)]
#[case::after_cd_hidden("cd missing && rg x 2>/dev/null", &[(MemberKind::Cd, Stderr::Terminal)], Stderr::Hidden)]
#[case::after_cd("cd src && rg x", &[(MemberKind::Cd, Stderr::Terminal)], Stderr::Terminal)]
#[case::after_a_group("{ make build; } && rg x 2>/dev/null", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Hidden)]
#[case::after_a_subshell("(cd x) && rg y", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Terminal)]
#[case::cd_with_two_words("cd -P src && rg x", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Terminal)]
#[case::a_newline_starts_a_list("make\ncd x && rg y", &[(MemberKind::Cd, Stderr::Terminal)], Stderr::Terminal)]
#[case::an_and_across_a_newline("cd x &&\nrg y", &[(MemberKind::Cd, Stderr::Terminal)], Stderr::Terminal)]
#[case::a_background_job_starts_a_list("make & rg x", &[], Stderr::Terminal)]
#[case::a_negated_member("! rg a && rg b", &[(MemberKind::Other, Stderr::Terminal)], Stderr::Terminal)]
#[case::a_probe_pipeline("systemctl --user list-unit-files | rg -i rex && which rex", &[(MemberKind::Probe, Stderr::Terminal)], Stderr::Terminal)]
fn the_list_of_the_last_command(
    #[case] line: &str,
    #[case] members: &[(MemberKind, Stderr)],
    #[case] stderr: Stderr,
) {
    assert_eq!(list(line), (members.to_vec(), stderr), "{line:?}");
}

// Where zsh's options could change the exit code of the line: `errexit` when a command
// runs before the list, `pipefail` when a pipeline of the list has more than one stage.
#[rstest]
#[case::probe_alone("rg TODO src", true, false)]
#[case::after_a_test("test -d x && rg y z 2>/dev/null", true, false)]
#[case::after_a_semicolon("make build; rg TODO src 2>/dev/null", false, false)]
#[case::after_cd("cd src && rg x", true, false)]
#[case::a_newline_starts_a_list("make\ncd x && rg y", false, false)]
#[case::a_background_job_starts_a_list("make & rg x", false, false)]
#[case::a_piped_last("make 2>/dev/null | rg x", true, true)]
#[case::a_piped_member("systemctl --user list-unit-files | rg -i rex && which rex", true, true)]
#[case::a_pipe_before_the_list("a | rg x; rg y", false, false)]
#[case::the_rex_line(REX, false, false)]
fn whether_the_list_starts_the_line_and_holds_a_pipe(
    #[case] line: &str,
    #[case] starts_line: bool,
    #[case] piped: bool,
) {
    let last = last(line);
    assert_eq!((last.starts_line, last.piped), (starts_line, piped), "{line:?}");
}

#[rstest]
#[case::none("rg x", Stderr::Terminal)]
#[case::null("rg x 2>/dev/null", Stderr::Hidden)]
#[case::null_append("rg x 2>>/dev/null", Stderr::Hidden)]
#[case::both_null("rg x &>/dev/null", Stderr::Hidden)]
#[case::both_null_zsh("rg x >&/dev/null", Stderr::Hidden)]
#[case::closed("rg x 2>&-", Stderr::Hidden)]
#[case::out_null_then_copy("rg x >/dev/null 2>&1", Stderr::Hidden)]
#[case::copy_then_out_null("rg x 2>&1 >/dev/null", Stderr::Elsewhere)]
#[case::copy_to_stdout("rg x 2>&1", Stderr::Elsewhere)]
#[case::file("rg x 2>err.txt", Stderr::Elsewhere)]
#[case::other_descriptor("rg x 2>&3", Stderr::Elsewhere)]
#[case::both_to_a_file("rg x &>log", Stderr::Elsewhere)]
#[case::stdout_only("rg x >/dev/null", Stderr::Terminal)]
#[case::stdout_to_stderr("rg x >&2", Stderr::Terminal)]
#[case::quoted_null("rg x 2>\"/dev/null\"", Stderr::Hidden)]
#[case::spaced_null("rg x 2> /dev/null", Stderr::Hidden)]
#[case::pipe_both("a |& rg x", Stderr::Elsewhere)]
#[case::copy_into_a_pipe("a 2>&1 | rg x", Stderr::Elsewhere)]
#[case::earlier_stage_visible("a | rg x 2>/dev/null", Stderr::Terminal)]
#[case::every_stage_hidden("a 2>/dev/null | rg x 2>/dev/null", Stderr::Hidden)]
#[case::group_hidden("{ a; rg x; } 2>/dev/null && rg y 2>/dev/null", Stderr::Hidden)]
#[case::inner_redirections_do_not_count("rg x $(a 2>/dev/null)", Stderr::Terminal)]
fn the_stderr_of_the_last_pipeline(#[case] line: &str, #[case] stderr: Stderr) {
    assert_eq!(last(line).stderr, stderr, "{line:?}");
}

#[rstest]
#[case::unclosed_quote("rg 'x")]
#[case::unclosed_double_quote("rg \"x")]
#[case::unclosed_group("(rg x")]
#[case::unclosed_brace("{ rg x")]
#[case::unclosed_if("if rg x; then ls")]
#[case::unclosed_substitution("rg $(x")]
#[case::unclosed_condition("[[ -f x")]
#[case::stray_closer("rg x )")]
#[case::stray_keyword("then rg x")]
#[case::a_compound_last("rg x && (rg y)")]
#[case::an_if_last("if true; then rg x; fi")]
#[case::negated("! rg x")]
#[case::background("rg x &")]
#[case::only_assignments("x=1")]
#[case::only_a_redirection("> out")]
#[case::empty("")]
#[case::two_list_operators("a && || rg x")]
fn a_last_command_that_cannot_be_placed_is_none(#[case] line: &str) {
    assert_eq!(facts(line).last, None, "{line:?}");
}

fn stage(line: &str) -> Stage {
    let mut words = line.split(' ').map(str::to_owned);
    let program = words.next().unwrap_or_default();
    Stage { program, args: words.collect() }
}

#[rstest]
#[case::rg("rg -n x src", true)]
#[case::grep("grep -q x f", true)]
#[case::path("/usr/bin/grep x f", true)]
#[case::which("which rex", true)]
#[case::type_p("type -p rex", true)]
#[case::test_f("test -f x", true)]
#[case::bracket("[ -f x ]", true)]
#[case::condition("[[ -f x ]]", true)]
#[case::diff("diff a b", true)]
#[case::cmp("cmp a b", true)]
#[case::pgrep("pgrep -x rex", true)]
#[case::pidof("pidof rex", true)]
#[case::command_v("command -v rex", true)]
#[case::command_pv("command -pv rex", true)]
#[case::command_run("command rex", false)]
#[case::command_capital_v("command -V rex", false)]
#[case::git_grep("git grep x", true)]
#[case::git_c_grep("git -C dir grep x", true)]
#[case::git_config_grep("git -c core.x=y --no-pager grep x", true)]
#[case::git_diff_quiet("git diff --quiet HEAD", true)]
#[case::git_diff_quiet_late("git diff HEAD -- src --quiet", true)]
#[case::git_diff("git diff HEAD", false)]
#[case::git_status("git status", false)]
#[case::git_dir_value_is_no_subcommand("git -C grep status", false)]
#[case::systemctl_is_active("systemctl --user is-active rex", true)]
#[case::systemctl_is_enabled("systemctl is-enabled rex", true)]
#[case::systemctl_status("systemctl --user status rex", false)]
#[case::sudo("sudo rg x", false)]
#[case::env("env rg x", false)]
#[case::timeout("timeout 5 rg x", false)]
#[case::nice("nice rg x", false)]
#[case::cargo("cargo test", false)]
#[case::rgx("rgx x", false)]
fn probes(#[case] line: &str, #[case] probe: bool) {
    assert_eq!(is_probe(&stage(line)), probe, "{line:?}");
}

#[test]
fn the_last_command_keeps_its_program_as_written() {
    let last = last("cd src && LC_ALL=C /usr/bin/rg -n 'a b' \"c\" 2>/dev/null");
    assert_eq!(last.stage.program, "/usr/bin/rg");
    assert_eq!(last.stage.args, ["-n", "a b", "c"]);
    assert!(is_probe(&last.stage));
}

#[test]
fn compound_commands_hide_their_insides_from_the_top_level() {
    // The `&&` inside the condition, the `;;` of the case and the `|` of the pattern
    // belong to their compound commands.
    let facts = facts("[[ -n $x && -f y ]] && case $x in a|b) rg q;; esac; which z");
    assert_eq!(facts.commands, 3);
    assert_eq!(facts.programs, owned(&[("[[", 1), ("which", 1)]));
    let last = facts.last.unwrap();
    assert_eq!(last.stage.program, "which");
    assert!(last.list.is_empty());
}

#[test]
fn a_long_line_costs_one_pass() {
    let line = "rg -n 'x' src/a.rs 2>/dev/null && cd src; ".repeat(2_500);
    let facts = facts(&line);
    assert_eq!(facts.commands, 5_000);
    assert_eq!(facts.breaks.len(), 4_999);
    let deep = format!("echo {}{}", "\"$(".repeat(20_000), ")\"".repeat(20_000));
    assert_eq!(super::facts(&deep).commands, 1);
}

proptest! {
    /// Any bytes give facts without a panic, and the breaks are inside the line, in
    /// order, at character borders.
    #[test]
    fn any_bytes_give_facts(bytes in prop::collection::vec(any::<u8>(), 0..200)) {
        let line = String::from_utf8_lossy(&bytes);
        let facts = facts(&line);
        let mut previous = 0;
        for offset in facts.breaks {
            prop_assert!(offset > previous && offset < line.len());
            prop_assert!(line.is_char_boundary(offset));
            previous = offset;
        }
    }

    /// Lines of shell syntax give facts without a panic.
    #[test]
    fn shell_text_gives_facts(line in "[a-z0-9 ;&|<>(){}\\[\\]'\"`$#!=/\\\\\n-]{0,60}") {
        let facts = facts(&line);
        prop_assert!(facts.commands <= line.len());
    }
}
