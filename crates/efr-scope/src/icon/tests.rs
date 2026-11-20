use pretty_assertions::assert_eq;

use super::{IconProblem, check_icon};

#[test]
fn one_plain_emoji_or_symbol_is_an_icon() {
    // An emoji of 2 columns, a symbol of 1, a Nerd Font glyph (U+E7A8, the Rust gear
    // of starship) of 1, a letter and a letter with a combining accent.
    for icon in ["🍳", "📚", "⚙", "★", "\u{e7a8}", "λ", "A", "e\u{301}"] {
        assert_eq!(check_icon(icon), Ok(()), "{icon:?}");
    }
}

#[test]
fn each_kind_that_zsh_and_the_terminal_count_differently_is_refused_by_name() {
    let refused = |icon: &str| check_icon(icon).unwrap_err().to_string();
    assert_eq!(
        refused("👩\u{200d}💻"),
        "👩\u{200d}💻 joins 2 emoji. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    assert_eq!(
        refused("👨\u{200d}👩\u{200d}👧"),
        "👨\u{200d}👩\u{200d}👧 joins 3 emoji. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    assert_eq!(
        refused("🇩🇪"),
        "🇩🇪 is a flag. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    let england = "🏴\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}";
    assert!(matches!(check_icon(england), Err(IconProblem::Flag { .. })));
    assert!(matches!(check_icon("\u{1f1e9}"), Err(IconProblem::Flag { .. })));
    assert_eq!(
        refused("👍\u{1f3fd}"),
        "👍\u{1f3fd} has a skin tone. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    assert_eq!(
        refused("❤\u{fe0f}"),
        "❤\u{fe0f} has a variation selector. zsh and the terminal count its width differently. Use one emoji or symbol."
    );
    assert!(matches!(check_icon("☺\u{fe0e}"), Err(IconProblem::VariationSelector { .. })));
}

#[test]
fn an_empty_icon_more_than_one_character_or_a_control_character_is_refused() {
    let refused = |icon: &str| check_icon(icon).unwrap_err().to_string();
    assert_eq!(refused(""), "the icon is empty. Use one emoji or symbol, such as 🍳.");
    assert_eq!(refused("app"), "app is 3 characters. Use one emoji or symbol.");
    assert_eq!(refused("🍳🍳"), "🍳🍳 is 2 characters. Use one emoji or symbol.");
    for icon in ["\t", "a\n", "\u{1b}[31m", "\u{7f}", "\u{9b}"] {
        assert_eq!(refused(icon), "the icon has a control character. Use one emoji or symbol.");
    }
}

#[test]
fn an_icon_of_no_width_is_named_by_its_code_points() {
    assert_eq!(
        check_icon("\u{200b}").unwrap_err().to_string(),
        "U+200B is 0 columns wide. Use one emoji or symbol that is 1 or 2 columns wide."
    );
    assert_eq!(
        check_icon("\u{301}").unwrap_err(),
        IconProblem::Width { icon: "\u{301}".to_owned(), columns: 0 }
    );
}
