//! Markdown as plain text, for a copy of an answer to the clipboard: the text of each
//! block in the reading order, with none of the marks of Markdown.

use pulldown_cmark::{Event, Parser, Tag, TagEnd};

use crate::outline::parser_options;

/// `markdown` as plain text, parsed with the dialect of the renderer.
///
/// - Paragraphs, headings, quotes, code blocks and tables are separated by one blank
///   line. A heading has no `#`, a quote no `>`.
/// - A list item keeps its mark, `- ` or `1. ` (the number of a list that starts at
///   another number counts from there), and a task item its box, `[ ]` or `[x]`. A
///   nested item and the next rows of an item are indented under the text of their
///   item.
/// - The marks of emphasis, strikethrough and inline code go; the text stays.
/// - A code block is its text, with no fence and no last line break.
/// - A link is its text, an image its alt text.
/// - A table row is its cells, separated by a tab.
/// - A rule leaves only the blank line.
/// - Control characters go, except a line break and a tab.
///
/// The text has no line break at its end.
pub fn plain_text(markdown: &str) -> String {
    let mut plain = Plain::default();
    for event in Parser::new_ext(markdown, parser_options()) {
        plain.event(event);
    }
    plain.out
}

/// What the next text needs before it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
enum Break {
    #[default]
    None,
    Line,
    Blank,
}

#[derive(Debug, Default)]
struct Plain {
    out: String,
    /// Written only before the next text, so nothing ends with a break.
    pending: Break,
    /// The next number of each open list, `None` for a bullet list; the innermost last.
    lists: Vec<Option<u64>>,
    /// The indent of the rows of the open items: the width of the mark of each.
    indent: String,
    /// The widths that `indent` holds, one for each open item.
    marks: Vec<usize>,
    /// The mark of an item is the last text: the first block of the item goes on its
    /// row.
    item_start: bool,
    /// A cell of the table row has started: the next one starts after a tab.
    cell: bool,
    /// The text of a code block or an HTML block, written at its end without its last
    /// line breaks.
    verbatim: Option<String>,
}

impl Plain {
    fn event(&mut self, event: Event<'_>) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text)
            | Event::Code(text)
            | Event::Html(text)
            | Event::InlineHtml(text)
            | Event::InlineMath(text)
            | Event::DisplayMath(text) => match &mut self.verbatim {
                Some(verbatim) => verbatim.push_str(&text),
                None => self.text(&text),
            },
            Event::SoftBreak | Event::HardBreak => self.pending = self.pending.max(Break::Line),
            Event::Rule => self.block(Break::Blank),
            Event::TaskListMarker(done) => self.text(if done { "[x] " } else { "[ ] " }),
            Event::FootnoteReference(_) => {}
        }
    }

    fn start(&mut self, tag: Tag<'_>) {
        match tag {
            Tag::Paragraph | Tag::Heading { .. } | Tag::BlockQuote(_) | Tag::Table(_) => {
                self.block(Break::Blank);
            }
            Tag::CodeBlock(_) | Tag::HtmlBlock => {
                self.block(Break::Blank);
                self.verbatim = Some(String::new());
            }
            Tag::List(start) => {
                // A list inside an item starts on the next row of the item.
                self.block(if self.lists.is_empty() { Break::Blank } else { Break::Line });
                self.lists.push(start);
            }
            Tag::Item => {
                self.pending = self.pending.max(Break::Line);
                let mark = match self.lists.last_mut() {
                    Some(Some(number)) => {
                        let mark = format!("{number}. ");
                        *number += 1;
                        mark
                    }
                    _ => "- ".to_owned(),
                };
                self.text(&mark);
                self.indent.push_str(&" ".repeat(mark.len()));
                self.marks.push(mark.len());
                self.item_start = true;
            }
            Tag::TableHead | Tag::TableRow => {
                self.pending = self.pending.max(Break::Line);
                self.cell = false;
            }
            Tag::TableCell => {
                if self.cell {
                    self.text("\t");
                }
                self.cell = true;
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::CodeBlock | TagEnd::HtmlBlock => {
                if let Some(verbatim) = self.verbatim.take() {
                    self.text(verbatim.trim_end_matches(['\n', '\r']));
                }
            }
            TagEnd::List(_) => {
                self.lists.pop();
            }
            TagEnd::Item => {
                if let Some(width) = self.marks.pop() {
                    self.indent.truncate(self.indent.len() - width);
                }
                self.item_start = false;
            }
            _ => {}
        }
    }

    /// A block starts: it needs `before`, unless it is the first block of an item.
    fn block(&mut self, before: Break) {
        if !self.item_start {
            self.pending = self.pending.max(before);
        }
    }

    fn text(&mut self, text: &str) {
        if !self.out.is_empty() {
            match self.pending {
                Break::None => {}
                Break::Line => self.out.push('\n'),
                Break::Blank => self.out.push_str("\n\n"),
            }
        }
        self.pending = Break::None;
        for c in text.chars() {
            if c == '\n' {
                self.out.push(c);
                continue;
            }
            if c.is_control() && c != '\t' {
                continue;
            }
            // NOTE: the indent goes before the first character of a row, not after its
            // line break, so an empty row of a code block in an item has no blanks.
            if self.out.ends_with('\n') {
                self.out.push_str(&self.indent);
            }
            self.out.push(c);
        }
        self.item_start = false;
    }
}

#[cfg(test)]
mod tests;
