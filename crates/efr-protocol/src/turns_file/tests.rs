use pretty_assertions::assert_eq;

use super::*;

const ID: &[u8] = b"0193b8f0-0000-7000-8000-000000000001";

#[test]
fn a_written_line_reads_back_as_the_same_line() {
    for tty in [Some(b"/dev/pts/4".as_slice()), None] {
        let line = TurnsLine { tty, conversation: ID, place: b"/home/u/app" };
        let mut text = Vec::new();
        assert!(line.write(&mut text));
        let written = text.strip_suffix(b"\n").unwrap();
        assert_eq!(TurnsLine::parse(written), Some(line));
    }
}

#[test]
fn a_turn_with_no_terminal_has_the_dash() {
    let mut text = Vec::new();
    assert!(TurnsLine { tty: None, conversation: ID, place: b"/p" }.write(&mut text));
    assert_eq!(text, [b"-\t", ID, b"\t/p\n"].concat());
}

#[test]
fn a_field_with_a_break_is_not_written() {
    for place in [b"/a\tb".as_slice(), b"/a\nb", b"/a\rb"] {
        let mut text = b"kept".to_vec();
        assert!(!TurnsLine { tty: None, conversation: ID, place }.write(&mut text));
        assert_eq!(text, b"kept");
    }
}

#[test]
fn a_line_with_an_empty_or_a_missing_field_is_no_line() {
    for line in [b"".as_slice(), b"/dev/pts/4\tid", b"\tid\t/p", b"/dev/pts/4\t\t/p"] {
        assert_eq!(TurnsLine::parse(line), None, "{:?}", String::from_utf8_lossy(line));
    }
}
