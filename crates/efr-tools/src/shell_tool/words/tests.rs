//! The move of the split to `efr_stdx::shell_words` changed no `Line`: the old split and
//! the new one give the same result for every string literal in the sources of this
//! crate and of `shell_words` (each command line of their tests among them), and for
//! random lines.

use std::path::{Path, PathBuf};

use efr_stdx::shell_words;
use proptest::prelude::*;

/// Every field of a `Line` of either split, as text.
macro_rules! shape {
    ($line:expr) => {{
        let line = $line;
        let mut out = format!("opaque {}\n", line.opaque);
        for command in &line.commands {
            out.push_str(&format!(
                "joint {:?}, {} program words\n",
                command.joint,
                command.program_and_args().len()
            ));
            for (kind, words) in
                [("word", &command.words), ("input", &command.inputs), ("output", &command.outputs)]
            {
                for word in words {
                    out.push_str(&format!(
                        "  {kind} {:?} tilde {} pattern {:?} expansion {}\n",
                        word.text, word.tilde, word.pattern, word.expansion
                    ));
                }
            }
        }
        out
    }};
}

/// Fails when the two splits differ for `line`, with and without a scratch dir.
fn same(line: &str) {
    assert_eq!(
        shape!(shell_words::split(line)),
        shape!(super::split(line)),
        "the split of {line:?} changed"
    );
    let scratch = Some("/home/u/.local/share/efr/scratch/c1");
    assert_eq!(
        shape!(shell_words::split_with_scratch(line, scratch)),
        shape!(super::split_with_scratch(line, scratch)),
        "the split of {line:?} with a scratch dir changed"
    );
}

/// The `.rs` files below `dir`.
fn sources(dir: &Path, found: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, found);
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
}

/// The string literals of Rust `source`, with their escapes read: plain, byte and raw
/// strings. Comments, chars and lifetimes are skipped.
fn literals(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let ident = |at: usize| at < chars.len() && (chars[at].is_alphanumeric() || chars[at] == '_');
    let mut found = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let next = chars.get(at + 1).copied();
        match chars[at] {
            '/' if next == Some('/') => {
                while at < chars.len() && chars[at] != '\n' {
                    at += 1;
                }
            }
            '/' if next == Some('*') => {
                at += 2;
                while at + 1 < chars.len() && !(chars[at] == '*' && chars[at + 1] == '/') {
                    at += 1;
                }
                at += 2;
            }
            'r' if matches!(next, Some('"' | '#'))
                && (at == 0
                    || !ident(at - 1)
                    || (chars[at - 1] == 'b' && (at < 2 || !ident(at - 2)))) =>
            {
                let hashes = chars[at + 1..].iter().take_while(|&&c| c == '#').count();
                let open = at + 1 + hashes;
                if chars.get(open) != Some(&'"') {
                    at += 1;
                    continue;
                }
                let mut end = open + 1;
                let mut text = String::new();
                while end < chars.len() {
                    let closes = chars[end] == '"'
                        && chars[end + 1..].iter().take(hashes).filter(|&&c| c == '#').count()
                            == hashes;
                    if closes {
                        break;
                    }
                    text.push(chars[end]);
                    end += 1;
                }
                found.push(text);
                at = end + 1 + hashes;
            }
            '\'' => {
                // A char such as 'a' or '\'' is skipped; a lifetime has no closing quote.
                if next == Some('\\') {
                    at += 3;
                    while at < chars.len() && chars[at] != '\'' {
                        at += 1;
                    }
                    at += 1;
                } else if chars.get(at + 2) == Some(&'\'') {
                    at += 3;
                } else {
                    at += 1;
                }
            }
            '"' => {
                at += 1;
                let mut text = String::new();
                while at < chars.len() && chars[at] != '"' {
                    if chars[at] != '\\' {
                        text.push(chars[at]);
                        at += 1;
                        continue;
                    }
                    at += 1;
                    let Some(&escaped) = chars.get(at) else { break };
                    at += 1;
                    match escaped {
                        'n' => text.push('\n'),
                        't' => text.push('\t'),
                        'r' => text.push('\r'),
                        '0' => text.push('\0'),
                        '\n' => {
                            while at < chars.len() && chars[at].is_whitespace() {
                                at += 1;
                            }
                        }
                        'x' => {
                            let hex: String = chars[at..].iter().take(2).collect();
                            at += 2;
                            text.extend(u8::from_str_radix(&hex, 16).ok().map(char::from));
                        }
                        'u' => {
                            let hex: String =
                                chars[at..].iter().skip(1).take_while(|&&c| c != '}').collect();
                            at += hex.len() + 2;
                            text.extend(
                                u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32),
                            );
                        }
                        other => text.push(other),
                    }
                }
                found.push(text);
                at += 1;
            }
            _ => at += 1,
        }
    }
    found
}

#[test]
fn the_move_changed_no_line_of_the_tests() {
    let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    sources(&crate_dir.join("src"), &mut files);
    sources(&crate_dir.join("tests"), &mut files);
    sources(&crate_dir.join("../efr-stdx/src/shell_words"), &mut files);
    let mut lines = 0;
    for file in &files {
        let source = std::fs::read_to_string(file).unwrap();
        for literal in literals(&source) {
            same(&literal);
            lines += 1;
        }
    }
    // The tests of the shell tool alone hold more than a thousand lines.
    assert!(lines > 3_000, "only {lines} literals in {} files", files.len());
}

#[test]
fn the_literals_are_read_with_their_escapes() {
    let source = r##"let a = "rg 'x' \"y\"\n"; let b = r#"cat "$f""#; // "no"
    let c = 'a'; let d = '"'; fn f<'s>(x: &'s str) {} let e = "a \
        b";"##;
    assert_eq!(literals(source), ["rg 'x' \"y\"\n", "cat \"$f\"", "a b"]);
}

/// A word of a random line: plain text, or a piece that a branch of the split reads.
fn piece() -> impl Strategy<Value = String> {
    prop_oneof![
        "[a-z0-9./~*?=-]{1,4}",
        prop::sample::select(vec![
            " ",
            "  ",
            "\t",
            "\n",
            ";",
            "&",
            "&&",
            "|",
            "||",
            "|&",
            "&>",
            ">",
            ">>",
            "<",
            "<<",
            "<<<",
            "2>",
            "2>&1",
            ">&",
            "<>",
            "(",
            ")",
            "((",
            "))",
            "{",
            "}",
            "`",
            "$(",
            "$((",
            "${",
            "$HOME",
            "${HOME}",
            "$SCRATCH",
            "${SCRATCH}",
            "$SCRATCH/x",
            "SCRATCH",
            "/SCRATCH",
            "'",
            "\"",
            "\\",
            "\\\n",
            "!",
            "[[",
            "]]",
            "if",
            "then",
            "for",
            "do",
            "cd",
            "/dev/null",
            "~",
            "~/",
            "#",
            "^",
            "[",
        ])
        .prop_map(str::to_owned),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(4_096))]

    /// Random lines of shell pieces split the same.
    #[test]
    fn random_lines_split_the_same(pieces in prop::collection::vec(piece(), 0..16)) {
        same(&pieces.concat());
    }

    /// Any text splits the same.
    #[test]
    fn any_text_splits_the_same(line in "(?s).{0,40}") {
        same(&line);
    }
}
