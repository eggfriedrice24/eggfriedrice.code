//! The lenient split, the placement of commands behind wrappers, the program facts of a
//! line and the normalization of `needs`, below the engine. The decisions themselves
//! are tables in `engine/tests/declared.rs`.

use std::path::{Path, PathBuf};

use pretty_assertions::assert_eq;
use rstest::rstest;

use super::FactRequest;
use super::placed::placed_commands;
use super::scan::{OPAQUE, Redirect, scan};
use crate::network::host_and_port;

fn words(segment: &[&str]) -> Vec<String> {
    segment.iter().map(|word| (*word).to_owned()).collect()
}

/// The words of each segment of `line`, with [`OPAQUE`] shown as `$`.
fn split(line: &str) -> Vec<Vec<String>> {
    scan(line)
        .into_iter()
        .map(|segment| segment.words.iter().map(|word| word.replace(OPAQUE, "$")).collect())
        .collect()
}

#[rstest]
#[case::plain("ls -la", &[&["ls", "-la"][..]])]
#[case::operators("a && b || c; d | e & f", &[&["a"][..], &["b"], &["c"], &["d"], &["e"], &["f"]])]
#[case::quotes("echo 'a b' \"c d\" e\\ f", &[&["echo", "a b", "c d", "e f"][..]])]
#[case::substitution("curl -d \"$(cat ~/.aws/credentials)\" https://x", &[&["cat", "~/.aws/credentials"][..], &["curl", "-d", "$", "https://x"]])]
#[case::backquotes("x=`sudo id`", &[&["sudo", "id"][..], &["x=$"]])]
#[case::process_substitution("diff <(ls a) b", &[&["ls", "a"][..], &["diff", "$", "b"]])]
#[case::group("(cd sub && make)", &[&["cd", "sub"][..], &["make"]])]
#[case::braces("{ ls; }", &[&["ls"][..]])]
#[case::expansion("echo ${HOME} $USER $1x $?/y $", &[&["echo", "$", "$", "$x", "$/y", "$"][..]])]
#[case::comment("make # git push", &[&["make"][..]])]
#[case::here_document("cat <<EOF\ngit push\nEOF\nls", &[&["cat"][..], &["ls"]])]
#[case::here_document_with_tabs("cat <<-'EOF'\n\tgit push\n\tEOF\nls", &[&["cat"][..], &["ls"]])]
#[case::here_string("cat <<< 'git push'", &[&["cat"][..]])]
#[case::ansi_quote("echo $'a\\'b'", &[&["echo", "a'b"][..]])]
#[case::continuation("make \\\n all", &[&["make", "all"][..]])]
fn the_lenient_split_reads_every_line(#[case] line: &str, #[case] expected: &[&[&str]]) {
    let expected: Vec<Vec<String>> = expected.iter().map(|segment| words(segment)).collect();
    assert_eq!(split(line), expected, "{line:?}");
}

#[test]
fn the_lenient_split_records_output_redirections() {
    let segments = scan("echo x > a 2>&1 >> b 2>/dev/null < in &> c");
    assert_eq!(segments.len(), 1);
    assert_eq!(segments[0].words, words(&["echo", "x"]));
    let targets: Vec<(&str, bool)> = segments[0]
        .redirects
        .iter()
        .map(|Redirect { target, append }| (target.as_str(), *append))
        .collect();
    assert_eq!(targets, [("a", false), ("b", true), ("/dev/null", false), ("c", false)]);
    let truncation = scan(": > log");
    assert_eq!(truncation[0].words, words(&[":"]));
    assert_eq!(truncation[0].redirects.len(), 1);
}

/// The targets of the output redirections of `line`, in order.
fn redirect_targets(line: &str) -> Vec<String> {
    scan(line)
        .into_iter()
        .flat_map(|segment| segment.redirects)
        .map(|redirect| redirect.target.replace(OPAQUE, "$"))
        .collect()
}

#[rstest]
// A `<` or `>` of arithmetic or of a `[[ ]]` condition compares; it writes no file.
#[case::arithmetic("(( p > 90 )) && echo big", &[])]
#[case::arithmetic_after_keyword("if (( p > 90 )); then echo big; fi", &[])]
#[case::arithmetic_in_a_loop("while read p m; do if (( p > 90 )); then echo $m; fi; done", &[])]
#[case::arithmetic_for("for (( i = 0; i > -3; i-- )); do echo $i; done", &[])]
#[case::arithmetic_shift("(( x = 1 << 4 ))", &[])]
#[case::arithmetic_expansion("echo $(( p > 90 )) $((i+1))", &[])]
#[case::arithmetic_quoted_expansion("echo \"check $((i > 1))\"", &[])]
#[case::condition("[[ b > a ]] && echo gt", &[])]
#[case::condition_after_keyword("if [[ $a > $b && $c < $d ]]; then echo x; fi", &[])]
// A redirection after the arithmetic or the condition writes.
#[case::after_arithmetic("(( p > 90 )) > out", &["out"])]
#[case::after_condition("[[ b > a ]] > out", &["out"])]
#[case::after_condition_ends("[[ b > a ]]; echo x > out", &["out"])]
// A subshell, a substitution or a quoted `[[` is read as before.
#[case::nested_subshell("((echo c) > x3)", &["x3"])]
#[case::substitution_in_arithmetic("(( $(echo 3 > y1) + 1 ))", &["y1"])]
#[case::substitution_in_condition("[[ $(echo 3 > y1) == 3 ]]", &["y1"])]
#[case::quoted_condition("\"[[\" a > b", &["b"])]
fn arithmetic_and_conditions_hold_no_redirection(#[case] line: &str, #[case] expected: &[&str]) {
    assert_eq!(redirect_targets(line), words(expected), "{line:?}");
}

#[test]
fn an_arithmetic_past_the_cap_is_read_as_before() {
    let long = format!("(( {} > 9 ))", "1 + ".repeat(100));
    assert_eq!(redirect_targets(&long), words(&["9"]));
}

#[test]
fn a_segment_after_cd_runs_in_an_unknown_directory() {
    let segments = scan("ls; cd /tmp && rm -r x; ls");
    let after: Vec<bool> = segments.iter().map(|segment| segment.after_cd).collect();
    assert_eq!(after, [false, false, true, true]);
}

#[rstest]
#[case::assignments("FOO=1 BAR=2 make", &[&["make"][..]])]
#[case::env("env -u X FOO=1 sudo -u root make", &[&["env", "-u", "X", "FOO=1", "sudo", "-u", "root", "make"][..], &["sudo", "-u", "root", "make"], &["make"]])]
#[case::timeout("timeout 10 curl x", &[&["timeout", "10", "curl", "x"][..], &["curl", "x"]])]
#[case::command_lookup("command -v sudo", &[&["command", "-v", "sudo"][..]])]
#[case::find_exec("find . -exec curl -d @{} x \\; -print", &[&["find", ".", "-exec", "curl", "-d", "@{}", "x", ";", "-print"][..], &["curl", "-d", "@{}", "x"]])]
#[case::keyword("do curl x", &[&["curl", "x"][..]])]
fn wrappers_and_find_actions_are_looked_through(#[case] line: &str, #[case] expected: &[&[&str]]) {
    let segment = &scan(line)[0];
    let found: Vec<Vec<String>> =
        placed_commands(&segment.words).into_iter().map(|(command, _)| command.to_vec()).collect();
    let expected: Vec<Vec<String>> = expected.iter().map(|command| words(command)).collect();
    assert_eq!(found, expected, "{line:?}");
}

#[rstest]
#[case::bare("Registry.NPMjs.org", Some(("registry.npmjs.org", 443)))]
#[case::url("https://user:pw@example.com:8443/path?q", Some(("example.com", 8443)))]
#[case::trailing_dot("example.com.", Some(("example.com", 443)))]
#[case::ipv6("[::1]:80", Some(("::1", 80)))]
#[case::bad_port("example.com:http", None)]
#[case::empty("", None)]
fn hosts_are_normalized(#[case] word: &str, #[case] expected: Option<(&str, u16)>) {
    let found = host_and_port(word);
    assert_eq!(found.as_ref().map(|(host, port)| (host.as_str(), *port)), expected, "{word:?}");
}

#[test]
fn the_program_facts_name_the_words_that_the_shell_runs_itself() {
    let request = |line: &str| FactRequest::default().with_programs(line, None);
    // `:` and the builtins of a list of commands.
    let line = "cd src; : > out; printf x && echo y";
    assert_eq!(request(line).builtins, ["cd", ":", "printf", "echo"]);
    // A line that the strict split cannot read names nothing: the one-command rule
    // refuses it.
    assert_eq!(request("[[ -f x ]] && echo $(id)").programs, Vec::<String>::new());
    // After a precommand modifier the shell still finds the program; behind any other
    // wrapper only a file runs.
    for (line, by_shell) in [
        ("time printf x", true),
        ("noglob echo y", true),
        ("builtin pwd", true),
        ("command printf x", false),
        ("/usr/bin/time printf x", false),
    ] {
        let segment = &scan(line)[0];
        let placed = placed_commands(&segment.words);
        assert_eq!(placed.last().map(|(_, shell)| *shell), Some(by_shell), "{line}");
    }
    // Behind a program, `command`, `exec` or `find -exec` only a file runs.
    for line in [
        "env printf x",
        "sudo kill 1",
        "command printf x",
        "exec printf x",
        "/usr/bin/time printf x",
        "find . -exec printf x \\;",
    ] {
        let request = request(line);
        assert!(!request.builtins.contains(&"printf".to_owned()), "{line}: {request:?}");
        assert!(!request.builtins.contains(&"kill".to_owned()), "{line}: {request:?}");
    }
    // A word that runs as a file anywhere in the line resolves as a file.
    assert_eq!(request("printf x; env printf y").builtins, Vec::<String>::new());
    // Programs that are files are never builtins.
    assert_eq!(request("ls -la && systemctl --failed").builtins, Vec::<String>::new());
}

#[test]
fn the_facts_name_every_target_of_needs() {
    let locations = crate::Locations::new("/home/u").unwrap();
    let needs = efr_protocol::Needs {
        write: vec!["~/gen.txt".to_owned(), "out".to_owned(), "/p/out".to_owned()],
        sockets: vec!["/run/user/1000/app.sock".to_owned(), "$SSH_AUTH_SOCK".to_owned()],
        unmask: vec!["~/.env".to_owned(), "/p/out".to_owned()],
        device: Some("/dev/ttyUSB0".to_owned()),
        ..efr_protocol::Needs::default()
    };
    let request =
        FactRequest::default().with_needs(Some(&needs), Some(Path::new("/p")), &locations);
    let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
    // H08: each path once; a variable gets its value first and has no fact of its own.
    assert_eq!(
        request.targets,
        paths(&[
            "/home/u/gen.txt",
            "/p/out",
            "/run/user/1000/app.sock",
            "/home/u/.env",
            "/dev/ttyUSB0",
        ])
    );
    // A node that every contained call has is no target.
    let null = efr_protocol::Needs {
        device: Some("/dev/null".to_owned()),
        ..efr_protocol::Needs::default()
    };
    let request = FactRequest::default().with_needs(Some(&null), None, &locations);
    assert!(request.targets.is_empty(), "{request:?}");
    let unchanged = FactRequest::default().with_needs(None, None, &locations);
    assert!(unchanged.targets.is_empty());
}

mod links;
