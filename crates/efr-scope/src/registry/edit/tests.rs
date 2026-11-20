use std::path::{Path, PathBuf};

use efr_protocol::ProjectId;
use pretty_assertions::assert_eq;

use super::RegistryEdit;
use crate::{Registry, RegistryProblem, ScopeError};

fn id(n: u8) -> ProjectId {
    format!("0192f0c1-7a00-7000-8000-0000000000{n:02}").parse().unwrap()
}

const COMMENTED: &str = r#"# My projects.

[[project]]
# The harness itself.
id = "0192f0c1-7a00-7000-8000-000000000001"
root = "/home/u/p/efr"   # keep this one
name = "efr"

# Infrastructure.
[[project]]
id = "0192f0c1-7a00-7000-8000-000000000002"
root = "/etc/nixos"
"#;

fn file(dir: &Path, text: &str) -> PathBuf {
    let path = dir.join("projects.toml");
    std::fs::write(&path, text).unwrap();
    path
}

fn roots(path: &Path) -> Vec<PathBuf> {
    Registry::load(path).unwrap().projects().iter().map(|p| p.root().to_owned()).collect()
}

#[test]
fn a_new_project_goes_after_the_others_and_every_comment_stays() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    let project = edit.register(id(3), "/home/u/p/app/", Some("app".to_owned())).unwrap();
    edit.save().unwrap();

    assert_eq!(project.root(), Path::new("/home/u/p/app"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!(
            "{COMMENTED}\n[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000003\"\nroot = \"/home/u/p/app\"\nname = \"app\"\n"
        )
    );
    assert_eq!(
        roots(&path),
        [PathBuf::from("/home/u/p/efr"), "/etc/nixos".into(), "/home/u/p/app".into()]
    );
}

#[test]
fn removing_a_project_keeps_the_comments_of_the_others() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    let removed = edit.remove_root(Path::new("/etc/nixos/")).unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!(removed.id(), id(2));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# My projects.\n\n[[project]]\n# The harness itself.\n"), "{text}");
    assert!(text.contains("root = \"/home/u/p/efr\"   # keep this one\n"), "{text}");
    assert!(!text.contains("nixos"), "{text}");
    assert_eq!(roots(&path), [PathBuf::from("/home/u/p/efr")]);
}

#[test]
fn removing_the_first_project_keeps_the_comment_at_the_top_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.remove_root(Path::new("/home/u/p/efr")).unwrap().unwrap();
    edit.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# My projects.\n\n# Infrastructure.\n[[project]]\n"), "{text}");
    assert!(!text.contains("harness"), "the comment right above the table went with it");
    assert_eq!(roots(&path), [PathBuf::from("/etc/nixos")]);
}

#[test]
fn removing_the_only_project_keeps_the_comment_at_the_top_of_the_file() {
    let dir = tempfile::tempdir().unwrap();
    let text = "# Mine.\n\n# The app.\n[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\n# end\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.remove_root(Path::new("/a")).unwrap().unwrap();
    edit.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# Mine.\n\n"), "{text}");
    assert!(!text.contains("The app"), "{text}");
    assert!(Registry::load(&path).unwrap().is_empty());
}

#[test]
fn removing_a_root_that_is_not_registered_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    assert_eq!(edit.remove_root(Path::new("/home/u/p")).unwrap(), None);
    assert_eq!(edit.text(), COMMENTED);
    assert_eq!(edit.registry().projects().len(), 2);
}

#[test]
fn a_rename_keeps_the_id_the_order_and_every_comment() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    let renamed = edit.rename(Path::new("/home/u/p/efr/"), "harness").unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!(renamed.id(), id(1));
    assert_eq!(renamed.name(), Some("harness"));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        COMMENTED.replace("name = \"efr\"", "name = \"harness\"")
    );
    let registry = Registry::load(&path).unwrap();
    let names: Vec<_> = registry.projects().iter().map(|p| (p.id(), p.name())).collect();
    assert_eq!(names, [(id(1), Some("harness")), (id(2), None)]);
}

#[test]
fn a_rename_gives_a_project_without_a_name_one_after_its_other_keys() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.rename(Path::new("/etc/nixos"), "nixos 🐧").unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        format!("{COMMENTED}name = \"nixos 🐧\"\n")
    );
    let registry = Registry::load(&path).unwrap();
    assert_eq!(registry.get(&id(2)).unwrap().name(), Some("nixos 🐧"));
}

#[test]
fn a_rename_keeps_the_comment_after_the_old_name() {
    let dir = tempfile::tempdir().unwrap();
    let text = "[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\nname = \"a\"  # short\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.rename(Path::new("/a"), "alpha").unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), text.replace("\"a\"  #", "\"alpha\"  #"));
}

#[test]
fn a_rename_changes_an_inline_list_of_projects_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let text = "project = [\n  { id = \"0192f0c1-7a00-7000-8000-000000000001\", root = \"/a\" },\n  { id = \"0192f0c1-7a00-7000-8000-000000000002\", root = \"/b\", name = \"b\" },\n]\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.rename(Path::new("/a"), "alpha").unwrap().unwrap();
    edit.rename(Path::new("/b"), "beta").unwrap().unwrap();
    edit.save().unwrap();

    let written = std::fs::read_to_string(&path).unwrap();
    assert_eq!(
        written,
        "project = [\n  { id = \"0192f0c1-7a00-7000-8000-000000000001\", root = \"/a\", name = \"alpha\" },\n  { id = \"0192f0c1-7a00-7000-8000-000000000002\", root = \"/b\", name = \"beta\" },\n]\n"
    );
    let registry = Registry::load(&path).unwrap();
    let names: Vec<_> = registry.projects().iter().map(|p| (p.id(), p.name())).collect();
    assert_eq!(names, [(id(1), Some("alpha")), (id(2), Some("beta"))]);
}

#[test]
fn a_rename_of_a_root_that_is_not_registered_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    assert_eq!(edit.rename(Path::new("/home/u/p"), "p").unwrap(), None);
    assert_eq!(edit.text(), COMMENTED);
    let relative = edit.rename(Path::new("p/efr"), "p").unwrap_err();
    assert!(matches!(relative, ScopeError::NotAbsolute { .. }), "{relative:?}");
}

#[test]
fn an_empty_name_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    for name in ["", "  \t"] {
        let error = edit.rename(Path::new("/home/u/p/efr"), name).unwrap_err();
        assert!(
            matches!(error, ScopeError::InvalidProject { problem: RegistryProblem::EmptyName }),
            "{error:?}"
        );
    }
    assert_eq!(edit.text(), COMMENTED);
}

#[test]
fn a_rename_to_the_same_name_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    let same = edit.rename(Path::new("/home/u/p/efr"), "efr").unwrap().unwrap();
    assert_eq!(same.name(), Some("efr"));

    // NOTE: a write would see the file changed and fail; nothing to write is no write.
    std::fs::write(&path, "# rewritten by hand\n").unwrap();
    edit.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# rewritten by hand\n");
}

#[test]
fn an_icon_goes_after_the_other_keys_and_the_id_the_order_and_every_comment_stay() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);

    let mut edit = RegistryEdit::open(&path).unwrap();
    let first = edit.set_icon(Path::new("/home/u/p/efr/"), Some("🍳")).unwrap().unwrap();
    let second = edit.set_icon(Path::new("/etc/nixos"), Some("\u{e7a8}")).unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!((first.id(), first.name(), first.icon()), (id(1), Some("efr"), Some("🍳")));
    assert_eq!((second.id(), second.name(), second.icon()), (id(2), None, Some("\u{e7a8}")));
    let expected = format!(
        "{}icon = \"\u{e7a8}\"\n",
        COMMENTED.replace("name = \"efr\"\n", "name = \"efr\"\nicon = \"🍳\"\n")
    );
    assert_eq!(std::fs::read_to_string(&path).unwrap(), expected);
    let registry = Registry::load(&path).unwrap();
    let icons: Vec<_> = registry.projects().iter().map(|p| (p.id(), p.icon())).collect();
    assert_eq!(icons, [(id(1), Some("🍳")), (id(2), Some("\u{e7a8}"))]);
}

#[test]
fn a_new_icon_keeps_the_comment_after_the_old_one_and_a_clear_takes_only_its_line() {
    let dir = tempfile::tempdir().unwrap();
    let text = "[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\nicon = \"📚\"  # books\nname = \"a\"  # short\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.set_icon(Path::new("/a"), Some("🍳")).unwrap().unwrap();
    edit.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text.replace("📚", "🍳"));

    let mut edit = RegistryEdit::open(&path).unwrap();
    let cleared = edit.set_icon(Path::new("/a"), None).unwrap().unwrap();
    edit.save().unwrap();
    assert_eq!((cleared.name(), cleared.icon()), (Some("a"), None));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\nname = \"a\"  # short\n"
    );
}

#[test]
fn an_icon_changes_an_inline_list_of_projects_in_place() {
    let dir = tempfile::tempdir().unwrap();
    let text = "project = [\n  { id = \"0192f0c1-7a00-7000-8000-000000000001\", root = \"/a\" },\n  { id = \"0192f0c1-7a00-7000-8000-000000000002\", root = \"/b\", icon = \"📚\", name = \"b\" },\n]\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.set_icon(Path::new("/a"), Some("🍳")).unwrap().unwrap();
    edit.set_icon(Path::new("/b"), None).unwrap().unwrap();
    edit.save().unwrap();
    let set = "project = [\n  { id = \"0192f0c1-7a00-7000-8000-000000000001\", root = \"/a\", icon = \"🍳\" },\n  { id = \"0192f0c1-7a00-7000-8000-000000000002\", root = \"/b\", name = \"b\" },\n]\n";
    assert_eq!(std::fs::read_to_string(&path).unwrap(), set);

    // A clear of the last key gives its blank before `}` to the key before it.
    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.set_icon(Path::new("/a"), None).unwrap().unwrap();
    edit.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), set.replace(", icon = \"🍳\" }", " }"));
    let registry = Registry::load(&path).unwrap();
    assert!(registry.projects().iter().all(|p| p.icon().is_none()));
}

#[test]
fn every_icon_that_breaks_the_rule_is_refused_and_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    let kinds = [
        "",
        "a\tb",
        "👩\u{200d}💻",
        "🇩🇪",
        "👍\u{1f3fd}",
        "❤\u{fe0f}",
        "☺\u{fe0e}",
        "🍳🍳",
        "app",
        "\u{200b}",
    ];
    for icon in kinds {
        let error = edit.set_icon(Path::new("/home/u/p/efr"), Some(icon)).unwrap_err();
        assert!(matches!(error, ScopeError::InvalidIcon { .. }), "{icon:?}: {error:?}");
        // NOTE: the rule is checked before the root, so a root of no project is no
        // way around it.
        let elsewhere = edit.set_icon(Path::new("/nowhere"), Some(icon)).unwrap_err();
        assert!(matches!(elsewhere, ScopeError::InvalidIcon { .. }), "{icon:?}");
    }
    assert_eq!(
        edit.set_icon(Path::new("/home/u/p/efr"), Some("🇩🇪")).unwrap_err().to_string(),
        "🇩🇪 is a flag. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    assert_eq!(edit.text(), COMMENTED);
}

#[test]
fn the_same_icon_again_or_a_clear_without_one_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    assert_eq!(edit.set_icon(Path::new("/etc/nixos"), None).unwrap().unwrap().icon(), None);
    assert_eq!(edit.set_icon(Path::new("/home/u/p"), Some("🍳")).unwrap(), None);
    assert_eq!(edit.text(), COMMENTED);

    let set = format!("{COMMENTED}icon = \"🍳\"\n");
    std::fs::write(&path, &set).unwrap();
    let mut edit = RegistryEdit::open(&path).unwrap();
    assert_eq!(
        edit.set_icon(Path::new("/etc/nixos"), Some("🍳")).unwrap().unwrap().icon(),
        Some("🍳")
    );
    // NOTE: a write would see the file changed and fail; nothing to write is no write.
    std::fs::write(&path, "# rewritten by hand\n").unwrap();
    edit.save().unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# rewritten by hand\n");
}

#[test]
fn a_rename_keeps_the_icon_and_a_hand_edit_may_break_the_rule() {
    let dir = tempfile::tempdir().unwrap();
    let text = "[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\nicon = \"🇩🇪\"\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    let renamed = edit.rename(Path::new("/a"), "alpha").unwrap().unwrap();
    edit.save().unwrap();

    assert_eq!((renamed.name(), renamed.icon()), (Some("alpha"), Some("🇩🇪")));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), format!("{text}name = \"alpha\"\n"));
}

#[test]
fn a_missing_file_starts_with_a_comment_that_says_what_it_is() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("efr").join("projects.toml");

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.register(id(1), "/home/u/p/app", None).unwrap();
    edit.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# The projects that efr knows."), "{text}");
    assert!(text.contains("the cautious and auto modes write freely below the root"), "{text}");
    assert!(text.contains("`efr project list` shows it."), "{text}");
    assert!(
        text.ends_with(
            "\n[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/home/u/p/app\"\n"
        ),
        "{text}"
    );
    assert_eq!(roots(&path), [PathBuf::from("/home/u/p/app")]);
}

#[test]
fn a_file_of_comments_keeps_them_before_the_first_project() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), "# Nothing yet.\n");

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.register(id(1), "/srv/site", None).unwrap();
    edit.save().unwrap();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("# Nothing yet.\n"), "{text}");
    assert_eq!(roots(&path), [PathBuf::from("/srv/site")]);
}

#[test]
fn an_inline_list_of_projects_takes_one_more() {
    let dir = tempfile::tempdir().unwrap();
    let text =
        "project = [\n  { id = \"0192f0c1-7a00-7000-8000-000000000001\", root = \"/a\" },\n]\n";
    let path = file(dir.path(), text);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.register(id(2), "/b", Some("b".to_owned())).unwrap();
    edit.save().unwrap();
    assert_eq!(roots(&path), [PathBuf::from("/a"), "/b".into()]);

    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.remove_root(Path::new("/a")).unwrap().unwrap();
    edit.save().unwrap();
    assert_eq!(roots(&path), [PathBuf::from("/b")]);
}

#[test]
fn a_root_or_an_id_that_is_registered_already_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();

    let twice = edit.register(id(3), "/etc/nixos", None).unwrap_err();
    assert!(
        matches!(
            twice,
            ScopeError::InvalidProject { problem: RegistryProblem::DuplicateRoot { .. } }
        ),
        "{twice:?}"
    );
    assert_eq!(edit.text(), COMMENTED, "a refused project leaves the file alone");
    let relative = edit.register(id(3), "p/app", None).unwrap_err();
    assert!(
        matches!(
            relative,
            ScopeError::InvalidProject { problem: RegistryProblem::RootNotAbsolute { .. } }
        ),
        "{relative:?}"
    );
}

#[test]
fn a_file_with_an_error_is_never_changed() {
    let dir = tempfile::tempdir().unwrap();
    let text = "[[project]]\nid = \"0192f0c1-7a00-7000-8000-000000000001\"\nroot = \"/a\"\ntitle = \"a\"\n";
    let path = file(dir.path(), text);
    let error = RegistryEdit::open(&path).unwrap_err();
    assert!(matches!(error, ScopeError::ParseRegistry { .. }), "{error:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), text);
}

#[test]
fn a_change_goes_to_the_file_behind_a_link_and_the_link_stays() {
    let dir = tempfile::tempdir().unwrap();
    let dotfiles = dir.path().join("dotfiles");
    std::fs::create_dir(&dotfiles).unwrap();
    let real = file(&dotfiles, COMMENTED);
    let config = dir.path().join("config");
    std::fs::create_dir(&config).unwrap();
    let path = config.join("projects.toml");
    std::os::unix::fs::symlink(&real, &path).unwrap();

    let mut edit = RegistryEdit::open(&path).unwrap();
    assert_eq!(edit.target(), std::fs::canonicalize(&real).unwrap());
    edit.register(id(3), "/srv/site", None).unwrap();
    edit.save().unwrap();

    assert!(std::fs::symlink_metadata(&path).unwrap().file_type().is_symlink());
    assert_eq!(roots(&real).len(), 3);
}

#[test]
fn a_link_to_nothing_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("projects.toml");
    std::os::unix::fs::symlink(dir.path().join("gone.toml"), &path).unwrap();
    let error = RegistryEdit::open(&path).unwrap_err();
    assert!(matches!(error, ScopeError::DanglingRegistryLink { .. }), "{error:?}");
    assert!(!dir.path().join("gone.toml").exists());
}

#[test]
fn a_file_that_changed_since_the_read_is_not_written() {
    let dir = tempfile::tempdir().unwrap();
    let path = file(dir.path(), COMMENTED);
    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.register(id(3), "/srv/site", None).unwrap();

    std::fs::write(&path, "# rewritten by hand\n").unwrap();
    let error = edit.save().unwrap_err();

    assert!(matches!(error, ScopeError::RegistryChanged { .. }), "{error:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# rewritten by hand\n");
}

#[test]
fn a_file_that_appeared_since_the_read_is_not_replaced() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("projects.toml");
    let mut edit = RegistryEdit::open(&path).unwrap();
    edit.register(id(1), "/srv/site", None).unwrap();

    std::fs::write(&path, "# mine\n").unwrap();
    let error = edit.save().unwrap_err();

    assert!(matches!(error, ScopeError::RegistryChanged { .. }), "{error:?}");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "# mine\n");
}
