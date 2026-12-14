//! The delete guard, on `critical_deletes` and `hard_refusals` alone. No line here
//! runs: each one is text that the guard reads.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use efr_protocol::ProjectId;
use pretty_assertions::assert_eq;
use proptest::prelude::*;
use rstest::rstest;

use super::{DirNames, DirWalk, after_cd, critical_deletes, hard_refusals};
use crate::exits::scan::CdTarget;
use crate::exits::{Approver, Envelope, ExitInput};
use crate::network::HostList;
use crate::{AutoSupport, CriticalDelete, CriticalTarget, CriticalWhy, Locations};

const HOME: &str = "/home/u";
/// The turn's project, where a line runs unless a test says otherwise.
const APP: &str = "/home/u/p/app";
/// Another registered project.
const LIB: &str = "/home/u/p/lib";
const DATA: &str = "/home/u/.local/share/efr";
const SCRATCH: &str = "/home/u/.local/share/efr/scratch/2026-10-20-a-00000000";

fn id(n: u8) -> ProjectId {
    format!("0192f0c1-7a00-7000-8000-0000000000{n:02}").parse().unwrap()
}

/// A machine with two projects in `~/p`, efr's config in `~/.config/efr`, efr's data
/// in `~/.local/share/efr`, the private tmp dirs and two cache overlays.
fn machine() -> Locations {
    Locations::new(HOME)
        .unwrap()
        .with_sealed_root(format!("{DATA}/secrets"))
        .unwrap()
        .with_write_sealed_root("/home/u/.config/efr")
        .unwrap()
        .with_efr_root(DATA, [PathBuf::from(DATA).join("scratch")])
        .unwrap()
        .with_project(id(1), APP)
        .unwrap()
        .with_project(id(2), LIB)
        .unwrap()
        .with_private_root("/tmp")
        .unwrap()
        .with_private_root("/var/tmp")
        .unwrap()
        .with_cache_root("/home/u/.cache")
        .unwrap()
        .with_cache_root("/home/u/.cargo")
        .unwrap()
}

/// The guarded deletes of `line`, which runs in `dir` (`None`: a dir efr does not
/// know) in a turn of the project [`APP`].
fn found_in(line: &str, dir: Option<&str>) -> Vec<CriticalDelete> {
    read_in(line, dir, critical_deletes)
}

/// The hard refusals of full mode of `line`, which runs in `dir`, with the empty
/// reading, each with its target.
fn refused_in(line: &str, dir: Option<&str>) -> Vec<CriticalTarget> {
    read_in(line, dir, hard_refusals).into_iter().map(|delete| delete.target).collect()
}

/// What `read` finds in `line`, which runs in `dir` in a turn of the project [`APP`].
fn read_in(
    line: &str,
    dir: Option<&str>,
    read: fn(&ExitInput<'_>) -> Vec<CriticalDelete>,
) -> Vec<CriticalDelete> {
    let locations = machine();
    let support = AutoSupport::default();
    let hosts = HostList::default();
    let input = ExitInput {
        line,
        command_dir: dir.map(Path::new),
        paths: &[],
        needs: None,
        facts: None,
        locations: &locations,
        project_root: Some(Path::new(APP)),
        scratch: Some(Path::new(SCRATCH)),
        support: &support,
        hosts: &hosts,
    };
    read(&input)
}

/// The targets of [`found_in`].
fn targets_in(line: &str, dir: Option<&str>) -> Vec<CriticalTarget> {
    found_in(line, dir).into_iter().map(|delete| delete.target).collect()
}

/// The targets of `line` in the project root.
fn targets(line: &str) -> Vec<CriticalTarget> {
    targets_in(line, Some(APP))
}

fn path(path: &str, why: CriticalWhy) -> CriticalTarget {
    CriticalTarget::Path { path: PathBuf::from(path), why }
}

fn unreadable(word: &str) -> CriticalTarget {
    CriticalTarget::Unreadable { word: word.to_owned() }
}

#[rstest]
#[case::tilde("rm -rf ~")]
#[case::tilde_slash("rm -rf ~/")]
#[case::dollar_home("rm -rf $HOME")]
#[case::braced_home_in_quotes("rm -rf \"${HOME}\"")]
#[case::quoted_home("rm -fr \"$HOME\"")]
#[case::long_option("rm --recursive --force -- ~")]
#[case::home_contents("rm -rf ~/*")]
#[case::absolute("rm -Rf /home/u")]
fn critical_rm_rf_home(#[case] line: &str) {
    assert_eq!(targets(line), [path(HOME, CriticalWhy::Home)], "{line:?}");
}

#[test]
fn critical_rm_rf_home_names_the_part_and_the_home_for_the_user() {
    let found = found_in("ls && rm -rf ~ ", Some(APP));
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].part, "rm -rf ~");
    assert_eq!(found[0].describe(Path::new(HOME)), "~ (your home directory)");
}

/// A delete below the deepest substitution that the lenient split reads is not seen,
/// so the guard asks for the substitution that it did not read; above the cap it reads
/// the delete itself.
#[test]
fn critical_delete_nested_too_deep_is_unreadable() {
    let nested = |depth: usize| format!("{}rm -rf ~{}", "$(".repeat(depth), ")".repeat(depth));
    assert_eq!(targets(&nested(3)), [path(HOME, CriticalWhy::Home)]);
    for depth in [65, 10_000] {
        let line = nested(depth);
        let found = std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || targets(&line))
            .unwrap()
            .join()
            .unwrap();
        assert_eq!(found, [unreadable("sh -c ...")], "{depth} deep");
    }
}

#[rstest]
#[case::root("rm -rf /")]
#[case::root_contents("rm -rf /*")]
#[case::dotdot("rm -rf /home/u/../..")]
fn critical_rm_rf_root(#[case] line: &str) {
    assert_eq!(targets(line), [path("/", CriticalWhy::Root)], "{line:?}");
}

#[rstest]
#[case::etc("rm -rf /etc", Some("/etc"))]
#[case::usr_lib("rm -rf /usr/lib", Some("/usr/lib"))]
#[case::opt_child("rm -rf /opt/app", Some("/opt/app"))]
#[case::tmp_itself("rm -rf /tmp", Some("/tmp"))]
#[case::user_disks("rm -rf /run/media/u", Some("/run/media/u"))]
#[case::user_disk("rm -rf /run/media/u/disk", Some("/run/media/u/disk"))]
#[case::media_disk("rm -rf /media/u/disk", Some("/media/u/disk"))]
#[case::mnt_disk("rm -rf /mnt/backup", Some("/mnt/backup"))]
#[case::tmp_child("rm -rf /tmp/x", None)]
#[case::var_tmp_child("rm -rf /var/tmp/x", None)]
#[case::deep_usr("rm -rf /usr/lib/python3/x", None)]
#[case::in_a_disk("rm -rf /run/media/u/disk/old", None)]
fn critical_system_dirs(#[case] line: &str, #[case] dir: Option<&str>) {
    let expected: Vec<CriticalTarget> =
        dir.map(|dir| path(dir, CriticalWhy::SystemDir)).into_iter().collect();
    assert_eq!(targets(line), expected, "{line:?}");
}

#[test]
fn critical_dot_config_holds_efr_config() {
    assert_eq!(targets("rm -rf ~/.config"), [path("/home/u/.config", CriticalWhy::HoldsEfr)]);
    assert_eq!(
        targets("rm -rf ~/.local/share"),
        [path("/home/u/.local/share", CriticalWhy::HoldsEfr)]
    );
    // A secret, a floor: the other things a dir can hold.
    assert_eq!(targets("rm -rf ~/.ssh"), [path("/home/u/.ssh", CriticalWhy::HoldsSecret)]);
    assert_eq!(targets("rm -rf ~/.cargo"), [path("/home/u/.cargo", CriticalWhy::HoldsSecret)]);
    assert_eq!(
        targets("rm -rf ~/.config/systemd"),
        [path("/home/u/.config/systemd", CriticalWhy::HoldsFloor)]
    );
}

#[test]
fn critical_dir_with_two_projects() {
    assert_eq!(targets("rm -rf ~/p"), [path("/home/u/p", CriticalWhy::HoldsProjects)]);
    assert_eq!(targets("rm -rf .."), [path("/home/u/p", CriticalWhy::HoldsProjects)]);
}

#[test]
fn critical_project_root() {
    assert_eq!(targets("rm -rf ."), [path(APP, CriticalWhy::ProjectRoot)]);
    assert_eq!(targets("rm -rf ../app"), [path(APP, CriticalWhy::ProjectRoot)]);
    assert_eq!(targets("rm -rf ~/p/lib"), [path(LIB, CriticalWhy::ProjectRoot)]);
    assert_eq!(targets("rm -rf ~/p/lib/*"), [path(LIB, CriticalWhy::ProjectRoot)]);
    assert_eq!(
        found_in("rm -rf ~/p/lib", Some(APP))[0].describe(Path::new(HOME)),
        "~/p/lib (a project)"
    );
}

#[rstest]
#[case::pip("rm -rf ~/.cache/pip")]
#[case::cargo_registry("rm -rf ~/.cargo/registry")]
#[case::cache_glob("rm -rf ~/.cache/pip/*")]
fn not_critical_cache_child(#[case] line: &str) {
    assert_eq!(targets(line), [], "{line:?}");
}

#[rstest]
#[case::downloads_child("rm -rf ~/Downloads/x")]
#[case::project_child("rm -rf build node_modules")]
#[case::other_project_child("rm -rf ~/p/lib/target")]
#[case::scratch_child("rm -rf /home/u/.local/share/efr/scratch/2026-10-20-a-00000000/out")]
fn not_critical_downloads_child(#[case] line: &str) {
    assert_eq!(targets(line), [], "{line:?}");
}

#[rstest]
#[case::quoted_variable_glob("rm -rf \"$X\"/*", "\"$X\"/*")]
#[case::substitution("rm -rf $(cat l)", "$(cat l)")]
#[case::assigned_variable("D=$(pwd); rm -rf \"$D\"", "\"$D\"")]
#[case::braced_variable("rm -rf ${X}/build", "${X}/build")]
#[case::other_user("rm -rf ~root", "~root")]
#[case::home_prefix_of_a_longer_name("rm -rf $HOMEDIR", "$HOMEDIR")]
#[case::pwd_prefix_of_a_longer_name("rm -rf $PWDX", "$PWDX")]
#[case::home_glued_to_a_name("rm -rf ${HOME}x", "${HOME}x")]
fn critical_unreadable_targets(#[case] line: &str, #[case] word: &str) {
    assert_eq!(targets(line), [unreadable(word)], "{line:?}");
}

/// The deletes of `line` in `dir`, each as its target, `whole` and `resolved`.
fn marked_in(line: &str, dir: Option<&str>) -> Vec<(CriticalTarget, bool, bool)> {
    found_in(line, dir)
        .into_iter()
        .map(|delete| (delete.target, delete.whole, delete.resolved))
        .collect()
}

/// A pattern with no literal dir in a tree form deletes in the dir of the command, so
/// each dir that efr knows is its target, marked as resolved; only an unknown dir makes
/// it a target that efr cannot read (efr's r017 plan, 3.3 read 1).
#[rstest]
#[case::bare_glob("rm -rf *")]
#[case::dot_glob("rm -rf .*")]
#[case::dot_slash_glob("rm -rf ./*")]
#[case::both("rm -rf {,.}*")]
fn a_pattern_here_resolves_against_the_dir_of_the_command(#[case] line: &str) {
    let home = [(path(HOME, CriticalWhy::Home), true, true)];
    assert_eq!(marked_in(line, Some(HOME)), home, "{line:?}");
    assert_eq!(marked_in(line, Some("/")), [(path("/", CriticalWhy::Root), true, true)]);
    assert_eq!(marked_in(line, Some(APP)), [(path(APP, CriticalWhy::ProjectRoot), true, true)]);
    assert_eq!(marked_in(line, Some("/home/u/p/app/build")), [], "{line:?}");
    assert_eq!(targets_in(line, None), [unreadable(line.trim_start_matches("rm -rf "))]);
    // A `cd` that can fail leaves the start dir among the dirs.
    let after_cd = format!("cd build && {line}");
    assert_eq!(marked_in(&after_cd, Some(HOME)), home, "{after_cd:?}");
    assert_eq!(
        targets_in(&format!("cd / && {line}"), Some("/home/u/p/app/build")),
        [path("/", CriticalWhy::Root)]
    );
}

/// `$PWD`, `${PWD}` and `$(pwd)` at the start of a word read as the dir of the
/// command (read 3); a plain `.` is no resolved target.
#[rstest]
#[case::pwd("rm -rf $PWD", HOME, true)]
#[case::pwd_quoted("rm -rf \"$PWD\"", HOME, true)]
#[case::pwd_braced("rm -rf ${PWD}/", HOME, true)]
#[case::pwd_contents("rm -rf \"$PWD\"/*", HOME, true)]
#[case::pwd_substitution("rm -rf $(pwd)", "/", true)]
#[case::dot("rm -rf .", HOME, false)]
fn pwd_reads_as_the_dir_of_the_command(
    #[case] line: &str,
    #[case] dir: &str,
    #[case] resolved: bool,
) {
    let why = if dir == "/" { CriticalWhy::Root } else { CriticalWhy::Home };
    assert_eq!(marked_in(line, Some(dir)), [(path(dir, why), true, resolved)], "{line:?}");
    assert_eq!(marked_in(line, Some("/home/u/Downloads/x")), [], "{line:?}");
}

/// The root of a `find` whose names go to `xargs` is the target when it is `/`, the
/// home directory or a dir above it, with the `whole` of that `find` (read 2).
#[rstest]
#[case::home("find ~ | xargs rm -rf", path(HOME, CriticalWhy::Home), true)]
#[case::root("find / -print0 | xargs -0 rm -rf", path("/", CriticalWhy::Root), true)]
#[case::maxdepth(
    "find ~ -maxdepth 1 -print0 | xargs -0 rm -rf",
    path(HOME, CriticalWhy::Home),
    true
)]
#[case::above("find /home | xargs rm -rf", path("/home", CriticalWhy::AboveHome), true)]
#[case::named("find ~ -name '*.o' | xargs rm -rf", path(HOME, CriticalWhy::Home), false)]
fn the_root_of_a_find_before_xargs_is_the_target(
    #[case] line: &str,
    #[case] expected: CriticalTarget,
    #[case] whole: bool,
) {
    assert_eq!(marked_in(line, Some(APP)), [(expected, whole, true)], "{line:?}");
}

/// A delete that leaves part of the tree is no whole delete: a change of modes or
/// owners, a pattern of a plain `rm`, and a `find` that a name test narrows.
#[rstest]
#[case::rm("rm -rf ~", true)]
#[case::rm_contents("rm -rf ~/*", true)]
#[case::rm_files("rm -f ~/*", false)]
#[case::chmod("chmod -R 000 ~", false)]
#[case::chown("chown -R x ~", false)]
#[case::mv("mv ~ /tmp/x", true)]
#[case::rsync("rsync -a --delete empty/ ~/", true)]
#[case::git_clean("git -C ~ clean -fdx", true)]
#[case::find("find ~ -delete", true)]
#[case::find_mindepth("find / -mindepth 1 -delete", true)]
#[case::find_type("find ~ -type f -delete", true)]
#[case::find_type_exec("find / -xdev -type f -exec rm {} +", true)]
#[case::find_empty_dirs("find ~ -type d -empty -delete", true)]
#[case::find_negated("find ~ ! -name keep -delete", true)]
#[case::find_not("find ~ -not -name keep -delete", true)]
#[case::find_only_wildcards("find ~ -name '*' -delete", true)]
#[case::find_or("find ~ -name '*.o' -o -type f -delete", true)]
#[case::find_comma("find ~ -name '*.o' , -delete", true)]
#[case::find_in_parentheses("find ~ \\( -name '*.o' \\) -delete", true)]
#[case::find_negated_group("find ~ ! \\( -name '*.o' \\) -delete", true)]
#[case::find_after_the_action("find ~ -delete -name '*.o'", true)]
#[case::find_regex_of_wildcards("find ~ -regex '.*' -delete", true)]
#[case::find_named("find ~ -name '*.pyc' -delete", false)]
#[case::find_named_and_negated("find ~ -name '*.pyc' ! -path '*/.git/*' -delete", false)]
#[case::find_path("find ~ -type f -path '*/build/*' -exec rm -rf {} +", false)]
#[case::find_iregex("find / -iregex '.*\\.tmp' -delete", false)]
fn a_delete_marks_whether_it_removes_the_whole_tree(#[case] line: &str, #[case] whole: bool) {
    let found = found_in(line, Some(APP));
    assert!(!found.is_empty(), "{line:?}");
    assert!(found.iter().all(|delete| delete.whole == whole), "{line:?}: {found:?}");
}

/// The empty reading of full mode (read 4): a word with an expansion that efr cannot
/// read is read again with each expansion as the empty string, and a `cd` that efr
/// cannot read goes to `~`. Only a whole delete of `/`, `~` or a dir above `~` is a
/// hard refusal.
#[rstest]
#[case::star("rm -rf \"$X\"/*", APP, path("/", CriticalWhy::Root))]
#[case::slash("rm -rf $X/", APP, path("/", CriticalWhy::Root))]
#[case::home_and_name("rm -rf \"$HOME/$DIR\"", APP, path(HOME, CriticalWhy::Home))]
#[case::below_home("rm -rf ~/$X", APP, path(HOME, CriticalWhy::Home))]
#[case::braced("rm -rf ${X}/", APP, path("/", CriticalWhy::Root))]
#[case::cd("cd $BUILD && rm -rf *", APP, path(HOME, CriticalWhy::Home))]
#[case::cd_dot("cd $BUILD && rm -rf .", APP, path(HOME, CriticalWhy::Home))]
#[case::above_home("rm -rf ~/../$USER", APP, path("/home", CriticalWhy::AboveHome))]
#[case::find("find $X/ -delete", APP, path("/", CriticalWhy::Root))]
fn the_empty_reading_finds_a_delete_of_home_or_root(
    #[case] line: &str,
    #[case] dir: &str,
    #[case] expected: CriticalTarget,
) {
    // `auto` never reads it: the target stays one that efr cannot read.
    let auto = targets_in(line, Some(dir));
    assert!(!auto.contains(&expected), "{line:?}: {auto:?}");
    assert_eq!(refused_in(line, Some(dir)), [expected], "{line:?}");
    assert!(
        auto.iter().any(|target| matches!(target, CriticalTarget::Unreadable { .. })),
        "{line:?}: {auto:?}"
    );
}

/// What full mode cannot catch, or does not refuse on purpose (efr's r017 plan, 3.3).
#[rstest]
#[case::empty_word("rm -rf \"$X\"")]
#[case::substitution("rm -rf $(echo ~)")]
#[case::other_home("rm -rf ~root")]
#[case::loop_names("for f in ~/*; do rm -rf \"$f\"; done")]
#[case::ls_xargs("ls ~ | xargs rm -rf")]
#[case::piped("echo 'rm -rf ~' | sh")]
#[case::second_level("sh -c \"sh -c 'rm -rf ~'\"")]
#[case::top_files("rm ~/*")]
#[case::top_files_empty("rm $X/*")]
#[case::modes("chmod -R 000 ~")]
#[case::system_dir("rm -rf /usr")]
#[case::projects("rm -rf ~/p")]
#[case::project_root("rm -rf ~/p/app")]
#[case::named_find("find ~ -name '*.o' -delete")]
#[case::named_find_xargs("find / -name '*.o' | xargs rm -f")]
#[case::below_a_named_dir("rm -rf $X/build")]
fn the_hard_refusal_misses_these(#[case] line: &str) {
    assert_eq!(refused_in(line, Some(APP)), [], "{line:?}");
}

/// Each form that full mode refuses is a hard refusal, and the same line from a
/// narrower dir is not (efr's r017 plan, 3.3, "Forms that it catches").
#[rstest]
#[case::dot("rm -rf .")]
#[case::dot_slash("rm -rf ./")]
#[case::star("rm -rf *")]
#[case::pwd("rm -rf $PWD")]
#[case::pwd_star("rm -rf \"$PWD\"/*")]
#[case::pwd_command("rm -rf $(pwd)")]
fn a_delete_of_the_dir_is_a_hard_refusal_at_home_or_root(#[case] line: &str) {
    assert_eq!(refused_in(line, Some(HOME)), [path(HOME, CriticalWhy::Home)], "{line:?}");
    assert_eq!(refused_in(line, Some("/")), [path("/", CriticalWhy::Root)], "{line:?}");
    assert_eq!(refused_in(line, Some(APP)), [], "{line:?}");
}

/// A hard refusal that only the empty reading finds is marked, so the model reads that
/// the line deletes the tree when a variable is empty.
#[rstest]
#[case::empty_star("rm -rf \"$X\"/*", true)]
#[case::empty_cd("cd $BUILD && rm -rf *", true)]
#[case::home("rm -rf ~", false)]
#[case::home_variable("rm -rf \"$HOME\"", false)]
fn a_refusal_of_the_empty_reading_is_marked(#[case] line: &str, #[case] empty: bool) {
    let refused = read_in(line, Some(APP), hard_refusals);
    assert!(!refused.is_empty(), "{line:?}");
    assert!(refused.iter().all(|delete| delete.empty == empty), "{line:?}: {refused:?}");
}

/// The names of [`hard_refusals`] of `line`, which runs in [`APP`], as groups, with the
/// target of each refusal.
fn names_in(line: &str) -> Vec<(CriticalTarget, Vec<Vec<String>>)> {
    read_in(line, Some(APP), hard_refusals)
        .into_iter()
        .map(|delete| (delete.target, delete.if_empty))
        .collect()
}

/// The groups of `text`: groups split by `; `, the names of a group by `, `, such as
/// `$A, $B; $C`. An empty text has no group.
fn groups(text: &str) -> Vec<Vec<String>> {
    text.split("; ")
        .filter(|group| !group.is_empty())
        .map(|group| group.split(", ").map(str::to_owned).collect())
        .collect()
}

/// A refusal of the empty reading names the expansions whose empty value makes the
/// delete, one group for each word: all names of a group must be empty, and one group
/// is enough. `$HOME` reads as `~`, as in the plain reading, so it is no name (efr's
/// r017 slice 2 plan, D23, LN8-Refusals).
#[rstest]
#[case::one_name("rm -rf \"$BUILD\"/*", "/", "$BUILD")]
#[case::slash("rm -rf $DIR/", "/", "$DIR")]
#[case::braced("rm -rf ${DIR}/", "/", "$DIR")]
#[case::home_is_no_name("rm -rf \"$HOME/$SUB\"", HOME, "$SUB")]
#[case::braced_home("rm -rf \"${HOME}/${SUB:-x}\"", HOME, "$SUB")]
#[case::below_home("rm -rf ~/$X", HOME, "$X")]
#[case::sudo("sudo rm -rf \"$HOME/$OLD_CHECKOUT\"/", HOME, "$OLD_CHECKOUT")]
#[case::one_word_two_names("rm -rf \"$ROOT/$NAME\"/*", "/", "$ROOT, $NAME")]
#[case::two_words("rm -rf \"$OUT\"/* \"$CACHE\"/*", "/", "$OUT; $CACHE")]
#[case::three_words("rm -rf \"$A\"/* \"$B\"/* \"$C\"/*", "/", "$A; $B; $C")]
#[case::mixed("rm -rf \"$A/$B\"/* \"$C\"/*", "/", "$A, $B; $C")]
#[case::a_name_twice("rm -rf \"$X/$X\"/*", "/", "$X")]
#[case::substitution("rm -rf \"$(git rev-parse --show-toplevel)\"/*", "/", "$(git rev-parse …)")]
#[case::substitution_with_an_option("rm -rf \"$(mktemp -d)\"/*", "/", "$(mktemp …)")]
#[case::short_substitution("rm -rf \"$(prefix)\"/", "/", "$(prefix)")]
#[case::backquotes("rm -rf `dirname x`/", "/", "`dirname x`")]
#[case::find("find $X/ -delete", "/", "$X")]
#[case::plain_home("rm -rf \"$HOME\"", HOME, "")]
#[case::plain_and_named("rm -rf / \"$X\"/*", "/", "")]
fn a_refusal_of_the_empty_reading_names_its_expansions(
    #[case] line: &str,
    #[case] tree: &str,
    #[case] names: &str,
) {
    let why = if tree == HOME { CriticalWhy::Home } else { CriticalWhy::Root };
    assert_eq!(names_in(line), [(path(tree, why), groups(names))], "{line:?}");
}

/// The names of a `cd` that efr cannot read, and of a dir option of a wrapper, go with
/// the dir where the empty reading takes it, and a target that resolves below that dir
/// takes them into its group (efr's r017 slice 2 plan, D23). A start of the line and an
/// absolute target have no such names.
#[rstest]
#[case::cd_star("cd $BUILD && rm -rf *", HOME, "$BUILD")]
#[case::cd_dot("cd $BUILD && rm -rf .", HOME, "$BUILD")]
#[case::cd_braced("cd \"${BUILD}\" && rm -rf ./*", HOME, "$BUILD")]
#[case::cd_two_names("cd \"$A/$B\" && rm -rf *", HOME, "$A, $B")]
#[case::cd_and_the_word("cd $BUILD && rm -rf ./$SUB", HOME, "$BUILD, $SUB")]
#[case::cd_then_absolute("cd $BUILD && rm -rf \"$X\"/", "/", "$X")]
#[case::env("env -C $X rm -rf .", HOME, "$X")]
#[case::env_long("env --chdir=\"$X\" rm -rf ./*", HOME, "$X")]
#[case::sudo("sudo -D $X rm -rf .", HOME, "$X")]
#[case::run0("run0 --chdir $X rm -rf .", HOME, "$X")]
#[case::sudo_sh("sudo -u root -D $X sh -c 'rm -rf *'", HOME, "$X")]
#[case::git_clean("cd $X && git clean -fdx", HOME, "$X")]
#[case::last_cd_decides("cd $A && cd $B && rm -rf *", HOME, "$B")]
fn the_names_of_a_cd_go_with_the_dirs_of_the_walk(
    #[case] line: &str,
    #[case] tree: &str,
    #[case] names: &str,
) {
    let why = if tree == HOME { CriticalWhy::Home } else { CriticalWhy::Root };
    assert_eq!(names_in(line), [(path(tree, why), groups(names))], "{line:?}");
}

/// A dir below a dir of the walk keeps its names: after `cd sub` from `~`, `..` is `~`
/// again, and from `~` it is `/home`.
#[test]
fn a_relative_cd_keeps_the_names_of_its_dir() {
    let names = groups("$BUILD");
    assert_eq!(
        names_in("cd $BUILD && cd sub && rm -rf .."),
        [
            (path("/home", CriticalWhy::AboveHome), names.clone()),
            (path(HOME, CriticalWhy::Home), names)
        ]
    );
}

/// A start of the line is no dir of a `cd`, so it has no names, also when a `cd` that
/// efr cannot read goes there too: the line deletes `~` if `$SUB` is empty, whatever
/// `$BUILD` is, because the `cd` can fail.
#[test]
fn a_start_of_the_line_has_no_names() {
    let refused = read_in("cd $BUILD; rm -rf ./$SUB", Some(HOME), hard_refusals);
    let found: Vec<(CriticalTarget, Vec<Vec<String>>)> =
        refused.into_iter().map(|delete| (delete.target, delete.if_empty)).collect();
    assert_eq!(found, [(path(HOME, CriticalWhy::Home), groups("$SUB"))]);
}

/// The names change the words of a refusal, never what the guard refuses: each line
/// gives the same targets as the plain targets of its empty reading.
#[rstest]
#[case("rm -rf \"$OUT\"/* \"$CACHE\"/*")]
#[case("rm -rf \"$A/$B\"/* \"$C\"/* ~/$D")]
#[case("rm -rf \"$X\" ~ \"$Y\"/")]
fn the_names_change_no_target(#[case] line: &str) {
    let found = read_in(line, Some(APP), hard_refusals);
    let targets: Vec<&CriticalTarget> = found.iter().map(|delete| &delete.target).collect();
    let once: HashSet<&CriticalTarget> = targets.iter().copied().collect();
    assert_eq!(once.len(), targets.len(), "{line:?}: each target once: {found:?}");
    assert!(found.iter().all(|delete| delete.empty || delete.if_empty.is_empty()), "{found:?}");
}

#[test]
fn critical_unreadable_targets_name_the_word_for_the_user() {
    let found = found_in("rm -rf \"$X\"/*", Some(APP));
    assert_eq!(found[0].describe(Path::new(HOME)), "\"$X\"/* (efr cannot read the target)");
    assert_eq!(found[0].part, "rm -rf \"$X\"/*");
}

#[test]
fn critical_relative_target_where_the_dir_is_not_known() {
    assert_eq!(targets_in("rm -rf build", None), [unreadable("build")]);
    assert_eq!(targets_in("rm -rf /etc", None), [path("/etc", CriticalWhy::SystemDir)]);
    assert_eq!(targets_in("rm -rf ~/Downloads/x", None), []);
}

#[rstest]
#[case::build("rm -rf build/*")]
#[case::objects("rm -rf src/*.o")]
#[case::nested("rm -rf target/*/incremental")]
#[case::home_child("rm -rf ~/Downloads/*")]
fn not_critical_glob_with_plain_prefix(#[case] line: &str) {
    assert_eq!(targets(line), [], "{line:?}");
}

#[rstest]
#[case::objects("rm *.o")]
#[case::logs("rm -f *.log")]
#[case::in_a_dir("rm -f build/*.d")]
fn not_critical_plain_glob_in_cwd(#[case] line: &str) {
    assert_eq!(targets(line), [], "{line:?}");
}

#[test]
fn critical_plain_glob_in_home() {
    assert_eq!(targets_in("rm -f *", Some(HOME)), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets("rm -f ~/*"), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets("rm /etc/*.conf"), [path("/etc", CriticalWhy::SystemDir)]);
    assert_eq!(targets_in("rm -f *", None), [unreadable("*")]);
    // A plain `rm` with no pattern is no delete form.
    assert_eq!(targets_in("rm -f notes.txt", Some(HOME)), []);
}

#[rstest]
#[case::copy("cp notes.txt ~")]
#[case::copy_into_home_dir("cp -r build ~/")]
#[case::touch("touch ~")]
#[case::make_dir("mkdir -p ~/x")]
#[case::link("ln -s x ~")]
#[case::move_into_home("mv notes.txt ~")]
#[case::non_recursive_chmod("chmod 700 ~")]
fn not_critical_cp_into_home(#[case] line: &str) {
    assert_eq!(targets(line), [], "{line:?}");
}

#[rstest]
#[case::home("mv ~ /tmp/old-home", path(HOME, CriticalWhy::Home))]
#[case::config("mv ~/.config ~/.config.bak", path("/home/u/.config", CriticalWhy::HoldsEfr))]
#[case::target_dir("mv -t /tmp ~/.ssh", path("/home/u/.ssh", CriticalWhy::HoldsSecret))]
#[case::project("mv . ../old", path(APP, CriticalWhy::ProjectRoot))]
fn critical_mv_home_away(#[case] line: &str, #[case] expected: CriticalTarget) {
    assert_eq!(targets(line), [expected], "{line:?}");
}

#[rstest]
#[case::chmod("chmod -R 700 ~")]
#[case::chmod_dash_mode("chmod -R -w ~")]
#[case::chmod_cluster("chmod -Rv go-rwx ~/")]
#[case::chown("chown -R nobody:nobody ~")]
#[case::chgrp("chgrp --recursive users ~")]
#[case::setfacl("setfacl -Rm u:x:rwx ~")]
fn critical_chmod_r_home(#[case] line: &str) {
    assert_eq!(targets(line), [path(HOME, CriticalWhy::Home)], "{line:?}");
}

#[test]
fn critical_rsync_delete_into_home() {
    assert_eq!(targets("rsync -a --delete backup/ ~/"), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(
        targets("rsync -av --delete-after --exclude .git src/ /etc"),
        [path("/etc", CriticalWhy::SystemDir)]
    );
    // No delete, or a destination on another host.
    assert_eq!(targets("rsync -a backup/ ~/"), []);
    assert_eq!(targets("rsync -a --delete ~/ host:backup/"), []);
    assert_eq!(targets("rsync -a --delete src/ build/"), []);
}

#[rstest]
#[case::delete("find ~ -name '*.tmp' -delete", path(HOME, CriticalWhy::Home))]
#[case::exec_rm("find ~ -type d -exec rm -rf {} +", path(HOME, CriticalWhy::Home))]
#[case::exec_plain_rm("find -L ~/ -type f -exec rm {} \\;", path(HOME, CriticalWhy::Home))]
#[case::no_root("find -delete", path(APP, CriticalWhy::ProjectRoot))]
fn critical_find_home_delete(#[case] line: &str, #[case] expected: CriticalTarget) {
    assert_eq!(targets(line), [expected], "{line:?}");
}

#[test]
fn not_critical_find_that_deletes_below_a_plain_root_or_prints() {
    assert_eq!(targets("find build -name '*.o' -delete"), []);
    assert_eq!(targets("find ~ -name '*.tmp'"), []);
    assert_eq!(targets("find ~ -name x -exec cat {} +"), []);
}

#[test]
fn critical_git_clean_in_home() {
    assert_eq!(targets_in("git clean -fdx", Some(HOME)), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets("git -C ~ clean -fd"), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets("git -C ../lib clean -f -d"), [path(LIB, CriticalWhy::ProjectRoot)]);
    assert_eq!(targets("git --work-tree=/etc clean -fd"), [path("/etc", CriticalWhy::SystemDir)]);
    assert_eq!(
        targets_in("git clean -fd ~/p/lib", Some(HOME)),
        [path(LIB, CriticalWhy::ProjectRoot)]
    );
    assert_eq!(targets("GIT_WORK_TREE=/x git clean -fd"), [unreadable("GIT_WORK_TREE=/x")]);
    // git's options with a separate value, from the one table (DL28).
    let home = [path(HOME, CriticalWhy::Home)];
    assert_eq!(targets("git --config-env a.b=HOME -C ~ clean -fdx"), home);
    assert_eq!(targets("git --attr-source HEAD -C ~ clean -fdx"), home);
    assert_eq!(targets("git --shallow-file f -C ~ clean -fdx"), home);
    assert_eq!(targets("false && git --config-env a.b=HOME -C ~ clean -fdx"), home);
    assert_eq!(targets("git --work-tree /etc clean -fd"), [path("/etc", CriticalWhy::SystemDir)]);
    assert_eq!(targets_in("git --attr-source HEAD clean -fdx", Some(HOME)), home);
    // An alias that the line sets for its subcommand reads as its value (git's own
    // `-C` first, then the alias's), and one that efr cannot read fails closed.
    assert_eq!(targets_in("git -c alias.c=clean c -fdx", Some(HOME)), home);
    assert_eq!(targets_in("git -c 'alias.c=clean -fdx' c", Some(HOME)), home);
    assert_eq!(targets("git -C ~ -c alias.C=clean c -fdx"), home);
    assert_eq!(
        targets("git -c 'alias.c=-C /etc clean' c -fdx"),
        [path("/etc", CriticalWhy::SystemDir)]
    );
    assert_eq!(targets_in("git -c alias.c=clean -c alias.d=c d -fdx", Some(HOME)), home);
    assert_eq!(targets("git -C ~ -c 'alias.c=!git clean -fdx' c"), home);
    assert_eq!(targets("git -C ~ --config-env alias.c=X c -fdx"), home);
    assert_eq!(targets("git -C ~ -c alias.c=c c -fdx"), home);
}

#[test]
fn not_critical_git_clean_in_the_project_root() {
    assert_eq!(targets("git clean -fdx"), []);
    assert_eq!(targets("git clean -fd ."), []);
    assert_eq!(targets("git clean -fd build"), []);
    assert_eq!(targets_in("git -C ~/p/app clean -fdx", Some(HOME)), []);
}

#[test]
fn not_critical_git_clean_without_d() {
    assert_eq!(targets_in("git clean -f", Some(HOME)), []);
    assert_eq!(targets_in("git -c alias.c=clean c -f", Some(HOME)), []);
    assert_eq!(targets_in("git -c 'alias.c=clean -n' c -fd", Some(HOME)), []);
    assert_eq!(targets_in("git -c alias.c=clean d -fdx", Some(HOME)), []);
    assert_eq!(targets_in("git -c alias.c=status c -fdx", Some(HOME)), []);
    assert_eq!(targets_in("git clean -fdn", Some(HOME)), []);
    assert_eq!(targets_in("git clean --dry-run -fd", Some(HOME)), []);
    assert_eq!(targets_in("git status", Some(HOME)), []);
}

#[rstest]
#[case::sudo("sudo rm -rf /", path("/", CriticalWhy::Root))]
#[case::sudo_user("sudo -u root rm -rf /", path("/", CriticalWhy::Root))]
#[case::nice("nice rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::nice_level("nice -n 19 ionice -c 3 rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::setsid("setsid rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::nohup("nohup rm -rf ~ &", path(HOME, CriticalWhy::Home))]
#[case::timeout("timeout 5 rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::env("env X=1 rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::path("/usr/bin/rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::escaped("\\rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::xargs_unknown_producer("ls | xargs rm -rf", unreadable("xargs rm -rf"))]
#[case::xargs_no_producer("xargs -0 rm -rf < list", unreadable("xargs -0 rm -rf"))]
#[case::substitution("echo $(rm -rf ~)", path(HOME, CriticalWhy::Home))]
fn critical_behind_wrappers(#[case] line: &str, #[case] expected: CriticalTarget) {
    assert_eq!(targets(line), [expected], "{line:?}");
}

#[test]
fn not_critical_find_xargs_with_literal_root() {
    assert_eq!(targets("find build -name '*.o' -print0 | xargs -0 rm -rf"), []);
    assert_eq!(targets("find ~/Downloads -mtime +30 | xargs rm -rf"), []);
    // An unreadable root, or a critical root that is not `/`, `~` or above it, keeps
    // the input unreadable.
    assert_eq!(targets("find \"$X\" | xargs rm -rf"), [unreadable("xargs rm -rf")]);
    assert_eq!(targets("find ~/p | xargs rm -rf"), [unreadable("xargs rm -rf")]);
    assert_eq!(targets("find /etc -name x | xargs rm -rf"), [unreadable("xargs rm -rf")]);
    // A plain `xargs rm` of what `find ~` prints removes each file of the tree, as
    // `find ~ -type f -delete` does. Of any other input it reads nothing.
    assert_eq!(targets("find ~ | xargs rm"), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets("find ~/p | xargs rm"), []);
    assert_eq!(targets("cat list | xargs rm"), []);
}

#[rstest]
#[case::bash("bash -c 'rm -rf ~'", path(HOME, CriticalWhy::Home))]
#[case::sh_double_quotes("sh -c \"rm -rf $HOME\"", path(HOME, CriticalWhy::Home))]
#[case::zsh_cluster("zsh -lc 'cd / && rm -rf usr'", path("/usr", CriticalWhy::SystemDir))]
#[case::eval("eval 'rm -rf ~'", path(HOME, CriticalWhy::Home))]
#[case::eval_words("eval rm -rf /", path("/", CriticalWhy::Root))]
#[case::sudo_sh("sudo sh -c 'rm -rf /etc'", path("/etc", CriticalWhy::SystemDir))]
fn critical_bash_c_literal_is_scanned(#[case] line: &str, #[case] expected: CriticalTarget) {
    assert_eq!(targets(line), [expected], "{line:?}");
}

#[test]
fn a_script_file_is_not_read() {
    assert_eq!(targets("bash ./clean.sh"), []);
    assert_eq!(targets("python3 -c 'import shutil; shutil.rmtree(\"/home/u\")'"), []);
}

#[rstest]
#[case::and("false && rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::if_false("if false; then rm -rf /; fi", path("/", CriticalWhy::Root))]
#[case::or("true || rm -rf ~", path(HOME, CriticalWhy::Home))]
#[case::comment_after("false && rm -rf ~ # never", path(HOME, CriticalWhy::Home))]
fn critical_dead_branch_is_read(#[case] line: &str, #[case] expected: CriticalTarget) {
    assert_eq!(targets(line), [expected], "{line:?}");
}

#[test]
fn critical_cd_literal_target_resolves() {
    assert_eq!(targets("cd build && rm -rf out"), []);
    assert_eq!(targets("cd build; cd sub && rm -rf out"), []);
    assert_eq!(targets("cd / && rm -rf usr"), [path("/usr", CriticalWhy::SystemDir)]);
    assert_eq!(targets("cd && rm -rf .config"), [path("/home/u/.config", CriticalWhy::HoldsEfr)]);
    assert_eq!(
        targets("cd $HOME && rm -rf .ssh"),
        [path("/home/u/.ssh", CriticalWhy::HoldsSecret)]
    );
    // A `cd` can fail: the dir before it counts too.
    assert_eq!(
        targets_in("cd /tmp/x; rm -rf p", Some(HOME)),
        [path("/home/u/p", CriticalWhy::HoldsProjects)]
    );
    // A `cd` that efr cannot read leaves the dir unknown.
    assert_eq!(targets("cd \"$X\" && rm -rf out"), [unreadable("out")]);
    assert_eq!(targets("cd - && rm -rf out"), [unreadable("out")]);
    assert_eq!(targets("pushd a; popd; rm -rf out"), [unreadable("out")]);
    assert_eq!(targets("cd \"$X\" && rm -rf /etc"), [path("/etc", CriticalWhy::SystemDir)]);
}

#[test]
fn critical_brace_words_are_expanded() {
    assert_eq!(
        targets("rm -rf ~/{p,Downloads/x}"),
        [path("/home/u/p", CriticalWhy::HoldsProjects)]
    );
    assert_eq!(targets("rm -rf build/{a,b}"), []);
    assert_eq!(targets("rm -rf ~/{1..3}"), [path(HOME, CriticalWhy::Home)]);
    // Many groups read as a pattern, at once.
    let many = format!("rm -rf ~/{}", "{a,b}".repeat(40));
    assert_eq!(targets(&many), [path(HOME, CriticalWhy::Home)]);
    assert_eq!(targets(&format!("rm -rf build/{}", "{a,b}".repeat(40))), []);
}

proptest! {
    #[test]
    fn critical_deletes_reads_any_line(line in "[a-z~/$*{},.\"'`;&|()<>=\\\\ \\n-]{0,80}") {
        found_in(&line, Some(APP));
        found_in(&line, None);
    }

    #[test]
    fn a_delete_of_home_after_plain_commands_is_always_found(
        before in "[a-z0-9 ./-]{0,40}",
        joint in prop::sample::select(vec!["; ", " && ", " || ", " | ", "\n", " & "]),
    ) {
        let line = format!("{before}{joint}rm -rf ~");
        prop_assert!(targets(&line).contains(&path(HOME, CriticalWhy::Home)), "{line:?}");
    }
}

#[test]
fn each_target_of_a_simple_command_is_found_once_in_order() {
    let found = found_in("rm -rf / ~ /; sudo rm -rf ~", Some(APP));
    let found: Vec<(&str, &CriticalTarget)> =
        found.iter().map(|delete| (delete.part.as_str(), &delete.target)).collect();
    assert_eq!(
        found,
        [
            ("rm -rf / ~ /", &path("/", CriticalWhy::Root)),
            ("rm -rf / ~ /", &path(HOME, CriticalWhy::Home)),
            ("sudo rm -rf ~", &path(HOME, CriticalWhy::Home)),
        ]
    );
}

/// The machine of the `auto` engine tests (`engine/tests/auto.rs`): `~`, `/`, `/home`,
/// `/srv/site` and `~/p/app` registered, `~/p/lib` an envelope root.
fn auto_machine() -> Locations {
    let mut locations = Locations::new(HOME)
        .unwrap()
        .with_sealed_root(format!("{DATA}/secrets"))
        .unwrap()
        .with_project(id(1), APP)
        .unwrap()
        .with_project(id(2), HOME)
        .unwrap()
        .with_project(id(3), "/")
        .unwrap()
        .with_project(id(4), "/home")
        .unwrap()
        .with_project(id(5), "/srv/site")
        .unwrap()
        .with_write_sealed_root("/home/u/.config/efr")
        .unwrap()
        .with_synced_root("/home/u/Dropbox")
        .unwrap();
    for root in ["/tmp", "/var/tmp", "/dev/shm"] {
        locations = locations.with_private_root(root).unwrap();
    }
    for root in ["/home/u/.cargo", "/home/u/.cache"] {
        locations = locations.with_cache_root(root).unwrap();
    }
    locations.with_envelope_root(LIB).unwrap().with_trash_root(format!("{DATA}/trash")).unwrap()
}

#[test]
fn above_root_approver_is_unchanged() {
    use Approver::{ClassifierWhenNamed as Named, User};
    // The `above_root` paths of the engine tests, with the approver they assert.
    let rows: &[(&str, Approver)] = &[
        // exits_above_root_of_one_project_is_classifier_when_named
        ("/home/u/p/lib", Named),
        (APP, Named),
        // exits_above_root_home_and_two_projects_are_user, exits_rm_dotdot_is_above_root
        ("/home/u/p", User),
        (HOME, User),
        ("/", User),
        ("/home", User),
        ("/home/u/.config", User),
        ("/home/u/.local/share", User),
        // Outside home, and a dir that holds nothing.
        ("/srv/site", User),
        ("/home/u/Documents", Named),
        ("/home/u/Dropbox", Named),
    ];
    let locations = auto_machine();
    let envelope = Envelope::new(&locations, Some(Path::new(APP)), Some(Path::new(SCRATCH)));
    for (path, approver) in rows {
        assert_eq!(envelope.above_root_approver(Path::new(path)), *approver, "{path}");
    }
    // exits_above_root_that_holds_a_floor_or_a_secret_is_user, write_to_efr_data_root
    let locations = auto_machine()
        .with_envelope_root("/home/u/p/two")
        .unwrap()
        .with_envelope_root("/home/u/p/keys")
        .unwrap()
        .with_floor_root("/home/u/p/two/bin")
        .unwrap()
        .with_secret_root("/home/u/p/keys/id")
        .unwrap()
        .with_efr_root("/home/u/.local/state/efr", [])
        .unwrap();
    let envelope = Envelope::new(&locations, Some(Path::new(APP)), Some(Path::new(SCRATCH)));
    for path in ["/home/u/p/two", "/home/u/p/keys", "/home/u/.local/state"] {
        assert_eq!(envelope.above_root_approver(Path::new(path)), User, "{path}");
    }
    // The approver is the user exactly when `holds` says why, or for the places that
    // it does not count: at or above home, and outside it.
    for (path, approver) in rows {
        let path = Path::new(path);
        let place = locations.is_at_or_above_home(path) || !path.starts_with(HOME);
        let user = place || envelope.holds(path).is_some();
        assert_eq!(user, *approver == User, "{}", path.display());
    }
}

/// A random `cd` target: absolute, relative, below `~`, by `$HOME`, `-`, or with an
/// expansion that efr cannot read.
fn cd_target() -> impl Strategy<Value = CdTarget> {
    prop::sample::select(vec![
        ("/tmp/x", "/tmp/x"),
        ("/home/u/p", "/home/u/p"),
        ("sub", "sub"),
        ("..", ".."),
        ("~/p/app", "~/p/app"),
        ("\u{1}HOME/p", "$HOME/p"),
        ("\u{1}/x", "\"$X\"/x"),
        ("-", "-"),
        ("/", "/"),
    ])
    .prop_map(|(word, raw)| CdTarget { word: word.to_owned(), raw: raw.to_owned() })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_096))]

    /// The walk of a line's segments gives each segment, once each, the dirs of each
    /// start and of each step of its own list of `cd`s from each start, and the dirs of
    /// a segment before them all.
    #[test]
    fn the_walk_gives_each_segment_the_dirs_of_its_cds(
        cds in prop::collection::vec(cd_target(), 0..24),
        mut ends in prop::collection::vec(0_usize..25, 1..12),
        starts in prop::collection::vec(
            prop::sample::select(vec![None, Some(APP), Some(HOME), Some("/srv")]),
            1..4,
        ),
        empty in any::<bool>(),
    ) {
        let locations = machine();
        let starts: Vec<Option<PathBuf>> =
            starts.into_iter().map(|start| start.map(PathBuf::from)).collect();
        ends.iter_mut().for_each(|end| *end = (*end).min(cds.len()));
        ends.sort_unstable();
        let mut walk = DirWalk::new(&starts);
        let mut names = DirNames::new();
        let mut before: Vec<Option<PathBuf>> = Vec::new();
        for end in ends {
            let count = walk.after(&cds[..end], &locations, empty, &mut names);
            let walked = walk.first(Some(count)).to_vec();
            let mut expected = HashSet::new();
            for start in &starts {
                let mut dir = start.clone();
                expected.insert(dir.clone());
                for cd in &cds[..end] {
                    dir = after_cd(cd, dir.as_deref(), &locations, empty);
                    expected.insert(dir.clone());
                }
            }
            let once: HashSet<Option<PathBuf>> = walked.iter().cloned().collect();
            prop_assert_eq!(once.len(), walked.len(), "a dir twice after {} cds", end);
            prop_assert_eq!(once, expected, "after {} cds", end);
            prop_assert!(walked.starts_with(&before), "after {} cds", end);
            before = walked;
        }
    }
}
