use efr_config::AutoOnOff;
use efr_render::{Colour, ColourMode, Glyphs, Palette, Role, Theme, WidthMethod};
use pretty_assertions::assert_eq;

use super::{Background, TermFacts, at_width, multiplexed, utf8_locale};
use crate::settings::Settings;
use crate::testing::terminal_facts;

fn with_colorterm(value: &str) -> TermFacts {
    TermFacts { colorterm: Some(value.to_owned()), ..terminal_facts() }
}

#[test]
fn no_color_turns_colour_off_whatever_colorterm_says() {
    let facts = TermFacts { no_color: true, ..with_colorterm("truecolor") };
    assert_eq!(facts.colour(), ColourMode::None);
}

#[test]
fn colorterm_truecolor_or_24bit_selects_truecolor() {
    assert_eq!(with_colorterm("truecolor").colour(), ColourMode::TrueColor);
    assert_eq!(with_colorterm("24bit").colour(), ColourMode::TrueColor);
    assert_eq!(with_colorterm("TrueColor").colour(), ColourMode::TrueColor);
}

#[test]
fn anything_else_is_sixteen_colours() {
    assert_eq!(terminal_facts().colour(), ColourMode::Ansi16);
    assert_eq!(with_colorterm("yes").colour(), ColourMode::Ansi16);
}

#[test]
fn replies_are_formatted_only_on_a_terminal_that_is_not_dumb() {
    assert!(terminal_facts().formats_stdout());
    let piped = TermFacts { stdout_tty: false, ..terminal_facts() };
    assert!(!piped.formats_stdout());
    let dumb = TermFacts { term: Some("dumb".to_owned()), ..terminal_facts() };
    assert!(!dumb.formats_stdout());
}

/// Settings with `theme` and an accent of their own.
fn settings(theme: Theme) -> Settings {
    Settings {
        theme,
        palette: Palette::new().with(Role::Accent, Colour::Palette(5)),
        ..Settings::default()
    }
}

#[test]
fn render_options_carry_every_fact() {
    let theme = Theme::from_name("nord").unwrap();
    let facts = TermFacts { no_color: true, ..terminal_facts() };
    let options = facts.render_options(120, &settings(theme));
    assert_eq!(options.width(), 120);
    assert_eq!(options.colour(), ColourMode::None);
    assert_eq!(options.theme(), theme);
    assert_eq!(options.palette().get(Role::Accent), Some(Colour::Palette(5)));
    assert_eq!(options.width_method(), WidthMethod::CodePoint);
    assert!(options.is_terminal());
    assert!(options.hyperlinks());
    assert_eq!(*options.glyphs(), Glyphs::UNICODE);
    let ascii = TermFacts { utf8: false, ..terminal_facts() };
    assert_eq!(*ascii.render_options(80, &Settings::default()).glyphs(), Glyphs::ASCII);

    let dumb = TermFacts { term: Some("dumb".to_owned()), ..terminal_facts() };
    assert!(!dumb.render_options(80, &Settings::default()).is_terminal());
}

#[test]
fn ghostty_and_rex_outside_a_multiplexer_count_widths_by_grapheme_cluster() {
    let facts = |program: Option<&str>, multiplexer: bool| TermFacts {
        term_program: program.map(str::to_owned),
        multiplexer,
        ..terminal_facts()
    };
    let table = [
        (Some("ghostty"), false, WidthMethod::Grapheme),
        (Some("Ghostty"), false, WidthMethod::Grapheme),
        (Some("ghostty"), true, WidthMethod::CodePoint),
        (Some("rex"), false, WidthMethod::Grapheme),
        (Some("REX"), false, WidthMethod::Grapheme),
        (Some("rex"), true, WidthMethod::CodePoint),
        (Some("tmux"), true, WidthMethod::CodePoint),
        (Some("kitty"), false, WidthMethod::CodePoint),
        (None, false, WidthMethod::CodePoint),
    ];
    for (program, multiplexer, method) in table {
        let facts = facts(program, multiplexer);
        assert_eq!(facts.width_method(), method, "{facts:?}");
        let options = facts.render_options(80, &Settings::default());
        assert_eq!(options.width_method(), method);
    }
}

#[test]
fn rex_is_no_ghostty_for_the_progress_bar_and_the_desktop_notice() {
    let rex = TermFacts {
        term_program: Some("rex".to_owned()),
        term_program_version: Some("1.3.1".to_owned()),
        ..terminal_facts()
    };
    assert!(rex.grapheme_terminal());
    assert!(!rex.ghostty());
    assert!(!crate::progress::wanted(AutoOnOff::Auto, &rex));
    assert!(!crate::notify::wanted(AutoOnOff::Auto, &rex));
}

#[test]
fn tmux_screen_and_zellij_are_multiplexers_by_their_variables_or_term() {
    let table: [(&[&str], Option<&str>, bool); 9] = [
        (&["TMUX"], Some("xterm-ghostty"), true),
        (&["STY"], Some("xterm-ghostty"), true),
        (&["ZELLIJ"], Some("xterm-ghostty"), true),
        // Through ssh the variables stay behind, and TERM still tells.
        (&[], Some("screen-256color"), true),
        (&[], Some("tmux-256color"), true),
        (&[], Some("xterm-ghostty"), false),
        (&[], None, false),
        (&["WT_SESSION"], Some("xterm-256color"), false),
        (&["ZELLIJ_SESSION_NAME"], Some("xterm-256color"), false),
    ];
    for (set, term, expected) in table {
        let multiplexed = multiplexed(|name| set.contains(&name), term.map(str::to_owned));
        assert_eq!(multiplexed, expected, "{set:?} {term:?}");
    }
}

#[test]
fn at_width_changes_only_the_width() {
    let theme = Theme::from_name("dracula").unwrap();
    let ghostty =
        TermFacts { term_program: Some("ghostty".to_owned()), ..with_colorterm("truecolor") };
    let options = ghostty.render_options(100, &settings(theme)).with_hyperlinks(false);
    let narrow = at_width(&options, 40);
    assert_eq!(narrow.width(), 40);
    assert_eq!(
        (narrow.colour(), narrow.theme(), narrow.hyperlinks(), narrow.is_terminal()),
        (ColourMode::TrueColor, theme, false, true)
    );
    assert_eq!(narrow.palette(), options.palette());
    assert_eq!(narrow.width_method(), WidthMethod::Grapheme);
    assert_eq!(at_width(&narrow, 100), options);
}

#[test]
fn the_background_is_dark_or_light_in_any_letter_case() {
    assert_eq!(Background::from_name("dark"), Ok(Background::Dark));
    assert_eq!(Background::from_name("Light"), Ok(Background::Light));
    assert_eq!(Background::from_name(" LIGHT "), Ok(Background::Light));
    assert_eq!(Background::from_name("grey"), Err("grey".to_owned()));
    assert_eq!(Background::Light.name(), "light");
}

#[test]
fn the_locale_is_utf8_by_the_rule_of_the_plugin() {
    let some = |value: &str| Some(value.to_owned());
    assert!(utf8_locale(None, None, some("en_US.UTF-8")));
    assert!(utf8_locale(None, None, some("C.utf8")));
    assert!(utf8_locale(None, None, some("de_DE.utf-8@euro")));
    // The first that is set decides, as `${LC_ALL:-${LC_CTYPE:-$LANG}}` does.
    assert!(!utf8_locale(some("C"), None, some("en_US.UTF-8")));
    assert!(utf8_locale(None, some("en_US.UTF-8"), some("C")));
    assert!(!utf8_locale(None, None, some("en_US.ISO-8859-1")));
    assert!(!utf8_locale(None, None, some("POSIX")));
    assert!(!utf8_locale(None, None, None));
}
