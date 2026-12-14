use pretty_assertions::assert_eq;

use super::plain_text;

#[test]
fn the_sample_of_the_board_loses_every_mark_and_keeps_the_list() {
    // LN7-Copy, "What lands in the clipboard".
    let answer = "The CPU reached **86°C** at 14:02, above the 80°C mark of the monitor.\n\
                  \n\
                  - it stayed above 80°C for *3 minutes*, while `cargo build --release` ran\n\
                  - the fan ran at 2400 rpm, and the CPU did not throttle\n\
                  \n\
                  The monitor goes on until 15:00. I tell you again if it passes 90°C.\n";
    assert_eq!(
        plain_text(answer),
        "The CPU reached 86°C at 14:02, above the 80°C mark of the monitor.\n\
         \n\
         - it stayed above 80°C for 3 minutes, while cargo build --release ran\n\
         - the fan ran at 2400 rpm, and the CPU did not throttle\n\
         \n\
         The monitor goes on until 15:00. I tell you again if it passes 90°C."
    );
}

#[test]
fn a_code_block_is_its_text_with_no_fence() {
    let answer = "Run this:\n\n```sh\ncargo build\n\ncargo test\n```\n\nDone.";
    assert_eq!(plain_text(answer), "Run this:\n\ncargo build\n\ncargo test\n\nDone.");
    assert_eq!(plain_text("    indented\n    code\n"), "indented\ncode");
}

#[test]
fn a_link_is_its_text_and_a_citation_mark_is_its_number() {
    assert_eq!(
        plain_text("See [the docs](https://x.dev/a) and <https://y.dev>, or ![a chart](c.png)."),
        "See the docs and https://y.dev, or a chart."
    );
    // The form of a citation mark that the view writes as ` [1]`.
    assert_eq!(plain_text("It is 86°C [[1]](<https://a.dev/x y>) now."), "It is 86°C [1] now.");
    // And the form after the view's rule has made it so.
    assert_eq!(plain_text("It is 86°C [1] now."), "It is 86°C [1] now.");
}

#[test]
fn control_characters_go_but_a_line_break_and_a_tab() {
    assert_eq!(plain_text("a\u{1b}[31mred\u{7} b\tc"), "a[31mred b\tc");
    assert_eq!(plain_text("```\nx\u{1b}]52;c;AA\u{7}\r\n\ty\n```"), "x]52;c;AA\n\ty");
}

#[test]
fn a_heading_a_quote_and_a_rule_keep_only_their_text() {
    let answer =
        "# Title\n\nSome ~~old~~ text.\n\n> quoted **line**\n> and more\n\n---\n\n## Next\n";
    assert_eq!(plain_text(answer), "Title\n\nSome old text.\n\nquoted line\nand more\n\nNext");
}

#[test]
fn nested_and_numbered_items_keep_their_marks_and_indent() {
    let answer = "3. first\n4. second\n   - inner\n     go on\n\n   ```\n   code\n\n   more\n   ```\n5. third\n\n- [x] done\n- [ ] open\n";
    assert_eq!(
        plain_text(answer),
        "3. first\n\
         4. second\n\
         \x20  - inner\n\
         \x20    go on\n\
         \n\
         \x20  code\n\
         \n\
         \x20  more\n\
         5. third\n\
         \n\
         - [x] done\n\
         - [ ] open"
    );
}

#[test]
fn a_table_row_is_its_cells_with_a_tab_between() {
    let answer = "| name | size |\n|---|---|\n| `a.rs` | 2 KB |\n| b.rs |  |\n";
    assert_eq!(plain_text(answer), "name\tsize\na.rs\t2 KB\nb.rs\t");
}

#[test]
fn nothing_gives_nothing() {
    assert_eq!(plain_text(""), "");
    assert_eq!(plain_text("\n\n---\n\n"), "");
}
