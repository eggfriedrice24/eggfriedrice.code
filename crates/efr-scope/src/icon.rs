//! The rule of a project's icon, which the zsh plugin's prompt corner shows in place of
//! the project's name.
//!
//! An icon is one plain emoji or symbol: one grapheme cluster, 1 or 2 columns wide,
//! with no control character. zsh puts the corner at the right edge by the width that
//! glibc's `wcwidth` gives each code point, and the terminal draws a cluster by its own
//! rules, so a cluster that the two count differently puts the corner one column or more
//! off. The rule refuses each such kind by name: a sequence that joins emoji with a zero
//! width joiner (U+200D), a flag (regional indicators, or the tag characters of a
//! subdivision flag), a skin tone (U+1F3FB to U+1F3FF) and a variation selector
//! (U+FE00 to U+FE0F, U+E0100 to U+E01EF). A glyph of a Nerd Font is one code point in
//! a private use area, which `wcwidth` and the terminal both count as 1 column, so it
//! is allowed.
//!
//! The widths come from `unicode-width`, as `efr-render` counts them for the
//! terminal.

use std::fmt;

use unicode_segmentation::UnicodeSegmentation as _;
use unicode_width::UnicodeWidthStr as _;

/// The joiner of an emoji sequence.
const ZWJ: char = '\u{200d}';

/// The widest icon, in columns.
const MAX_COLUMNS: usize = 2;

/// Why a text cannot be a project's icon. The text of each problem is a full message
/// for the user: what is wrong, then what to use.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum IconProblem {
    /// The icon is empty.
    Empty,
    /// The icon has a control character, such as a tab or an escape.
    ControlCharacter,
    /// The icon joins emoji with a zero width joiner, such as 👩‍💻.
    Joined {
        /// The icon.
        icon: String,
        /// How many emoji it joins.
        emoji: usize,
    },
    /// The icon is a flag, or has a part of one.
    Flag {
        /// The icon.
        icon: String,
    },
    /// The icon has a skin tone modifier.
    SkinTone {
        /// The icon.
        icon: String,
    },
    /// The icon has a variation selector, such as the U+FE0F of ❤️.
    VariationSelector {
        /// The icon.
        icon: String,
    },
    /// The icon is more than one character (grapheme cluster).
    TooMany {
        /// The icon.
        icon: String,
        /// How many characters it has.
        characters: usize,
    },
    /// The icon is 0 columns wide, or wider than 2.
    Width {
        /// The icon.
        icon: String,
        /// Its width in columns.
        columns: usize,
    },
}

/// The end of a message about a kind that zsh and the terminal count differently.
const COUNTED_DIFFERENTLY: &str =
    "zsh and the terminal count its width differently. Use one emoji or symbol.";

/// The end of a message about an icon of no width, or one that is too wide.
const ONE_OR_TWO_COLUMNS: &str = "Use one emoji or symbol that is 1 or 2 columns wide.";

impl fmt::Display for IconProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IconProblem::Empty => {
                write!(f, "the icon is empty. Use one emoji or symbol, such as 🍳.")
            }
            IconProblem::ControlCharacter => {
                write!(f, "the icon has a control character. Use one emoji or symbol.")
            }
            IconProblem::Joined { icon, emoji } => {
                write!(f, "{icon} joins {emoji} emoji. {COUNTED_DIFFERENTLY}")
            }
            IconProblem::Flag { icon } => write!(f, "{icon} is a flag. {COUNTED_DIFFERENTLY}"),
            IconProblem::SkinTone { icon } => {
                write!(f, "{icon} has a skin tone. {COUNTED_DIFFERENTLY}")
            }
            IconProblem::VariationSelector { icon } => {
                write!(f, "{icon} has a variation selector. {COUNTED_DIFFERENTLY}")
            }
            IconProblem::TooMany { icon, characters } => {
                write!(f, "{icon} is {characters} characters. Use one emoji or symbol.")
            }
            IconProblem::Width { icon, columns: 0 } => {
                // NOTE: an icon of no width shows nothing, so its code points name it.
                let points: Vec<String> =
                    icon.chars().map(|c| format!("U+{:04X}", u32::from(c))).collect();
                write!(f, "{} is 0 columns wide. {ONE_OR_TWO_COLUMNS}", points.join(" "))
            }
            IconProblem::Width { icon, columns } => {
                write!(f, "{icon} is {columns} columns wide. {ONE_OR_TWO_COLUMNS}")
            }
        }
    }
}

/// Checks that `icon` is one plain emoji or symbol (see the module), and says what is
/// wrong when it is not.
pub fn check_icon(icon: &str) -> Result<(), IconProblem> {
    if icon.is_empty() {
        return Err(IconProblem::Empty);
    }
    if icon.chars().any(char::is_control) {
        return Err(IconProblem::ControlCharacter);
    }
    let owned = || icon.to_owned();
    if icon.contains(ZWJ) {
        let emoji = icon.split(ZWJ).filter(|part| !part.is_empty()).count();
        return Err(IconProblem::Joined { icon: owned(), emoji });
    }
    if icon.chars().any(is_flag_part) {
        return Err(IconProblem::Flag { icon: owned() });
    }
    if icon.chars().any(is_skin_tone) {
        return Err(IconProblem::SkinTone { icon: owned() });
    }
    if icon.chars().any(is_variation_selector) {
        return Err(IconProblem::VariationSelector { icon: owned() });
    }
    let characters = icon.graphemes(true).count();
    if characters > 1 {
        return Err(IconProblem::TooMany { icon: owned(), characters });
    }
    let columns = icon.width();
    if columns == 0 || columns > MAX_COLUMNS {
        return Err(IconProblem::Width { icon: owned(), columns });
    }
    Ok(())
}

/// A regional indicator, two of which make a flag, or a tag character of a subdivision
/// flag such as England's.
fn is_flag_part(c: char) -> bool {
    matches!(c, '\u{1f1e6}'..='\u{1f1ff}' | '\u{e0020}'..='\u{e007f}')
}

/// A skin tone modifier (Fitzpatrick types 1-2 to 6).
fn is_skin_tone(c: char) -> bool {
    matches!(c, '\u{1f3fb}'..='\u{1f3ff}')
}

/// A variation selector: U+FE0E (text) and U+FE0F (emoji) among the others.
fn is_variation_selector(c: char) -> bool {
    matches!(c, '\u{fe00}'..='\u{fe0f}' | '\u{e0100}'..='\u{e01ef}')
}

#[cfg(test)]
mod tests;
