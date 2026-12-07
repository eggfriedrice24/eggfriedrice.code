//! The block layer: turns the events of a final slice of markdown into painted lines.
//! Containers (quotes and list items) give every line its prefix. No line is cut for
//! the width: a paragraph, a heading, a list item or a quote is one logical line for
//! each line that its author wrote, and the terminal wraps it, and wraps it again
//! when its width changes (TM-Narrow). Only tables and rules take the width.
//!
//! The marks of Markdown stay where they carry structure, in the `muted` role, so the
//! level of a heading or a list reads without colour and a copy pastes as Markdown:
//! `#` before a heading, `-` before an item at every level, the number of an ordered
//! item, `>` before a quote (TM-Markdown).
//!
//! A slice is rendered on its own, with a fresh parse. What links one slice to the
//! next is [`Flow`]: whether a blank line is owed before the next block, and how the
//! slice continues a block whose first part was committed earlier.

mod inline;

use std::mem;
use std::ops::Range;

use pulldown_cmark::{CodeBlockKind, Event, HeadingLevel, Parser, Tag, TagEnd};

use crate::code::{CodeBlock, CodeStyle, source_lines};
use crate::highlight::Assets;
use crate::link::is_citation;
use crate::link::{code_target, link_target};
use crate::options::{ColourMode, RenderOptions};
use crate::outline::parser_options;
use crate::palette::Role;
use crate::style::{Colour, Line, Painter, Span, Style, line_width, sanitize};
use crate::table::Table;

use inline::{Inline, InlineKind};

/// The mark before each line of a quote, and its width with the space after it.
const QUOTE_MARK: &str = ">";
const QUOTE_WIDTH: usize = 2;
/// The mark of an item of a bullet list, at every level: the indent shows the level.
const BULLET: &str = "-";
/// The mark of a heading, once for each level.
const HEADING_MARK: &str = "#";

/// A rule is never wider than this, so it does not wrap onto a second row when the
/// terminal gets narrower and reflows its scrollback.
const RULE_MAX_WIDTH: usize = 40;

/// Everything rendering needs that stays the same for a whole stream.
#[derive(Debug)]
pub(crate) struct Ctx {
    pub(crate) options: RenderOptions,
    pub(crate) painter: Painter,
    pub(crate) code: CodeStyle,
}

impl Ctx {
    pub(crate) fn new(options: RenderOptions, assets: &'static Assets) -> Ctx {
        let painter = Painter::new(options.colour(), options.hyperlinks())
            .with_text(options.palette().colour_in(Role::Text, options.colour()));
        let code = CodeStyle::new(&options, assets);
        Ctx { options, painter, code }
    }

    fn no_colour(&self) -> bool {
        self.options.colour() == ColourMode::None
    }

    /// The style of `role` in this stream's palette and colour mode.
    pub(crate) fn role(&self, role: Role) -> Style {
        self.options.role_style(role)
    }
}

/// How the next slice continues the last block of the slice before it.
#[derive(Clone, Debug, Default)]
pub(crate) enum Continuation {
    #[default]
    None,
    /// More lines of a paragraph whose first lines are committed.
    Paragraph,
    /// More items of a list whose first items are committed: the next item's number
    /// (for an ordered list) and whether a blank line separated it from the last one.
    List { next: Option<u64>, blank_before: bool },
    /// More lines of a top-level code block whose first lines are committed. `skip`
    /// counts the rendered lines still in the pending text (an indented block keeps
    /// them; a fenced block drops them and keeps only its opening line).
    Code { block: CodeBlock, skip: usize },
    /// The rest of a list item or a quote whose text up to an open fenced code block,
    /// and lines of that block, are committed. `before` is how the slice continues
    /// the block before that, `at` is where the block's fence starts in the slice, and
    /// `block` is the block's state after its last committed line. The slice renders
    /// whole, and its output starts after the committed lines; the committed lines are
    /// not in the slice.
    Nested { before: Box<Continuation>, at: usize, block: CodeBlock },
}

/// What carries over from one committed slice to the next.
#[derive(Clone, Debug, Default)]
pub(crate) struct Flow {
    written: bool,
    separator: bool,
    pub(crate) continuation: Continuation,
    /// The mark of an answer is still owed to the first row
    /// (`RenderOptions::with_answer_mark`).
    mark: bool,
}

impl Flow {
    /// A flow before the first block of a text, which owes the mark of an answer when
    /// `options` ask for it.
    pub(crate) fn new(options: &RenderOptions) -> Flow {
        Flow { mark: options.answer_mark(), ..Flow::default() }
    }

    /// The mark of an answer, alone on its row, when it is still owed: a table or a
    /// code block takes it on the row above its first row.
    pub(crate) fn mark_alone(&mut self, ctx: &Ctx, out: &mut String) {
        if self.mark {
            self.write(ctx, out, &[]);
        }
    }

    /// A new top-level block starts; it owes a blank line if anything came before it.
    pub(crate) fn begin_block(&mut self) {
        if self.written {
            self.separator = true;
        }
    }

    /// Paints one line, after the blank line a new block owes.
    pub(crate) fn write(&mut self, ctx: &Ctx, out: &mut String, line: &[Span]) {
        self.write_row(ctx, out, &[], line, None);
    }

    /// Paints one line of `prefix` and `content`, `content` on the background `fill` to
    /// 1 column after its text ([`Painter::paint_row`]), after the blank line a new
    /// block owes.
    pub(crate) fn write_row(
        &mut self,
        ctx: &Ctx,
        out: &mut String,
        prefix: &[Span],
        content: &[Span],
        fill: Option<Colour>,
    ) {
        if mem::take(&mut self.separator) {
            out.push('\n');
        }
        if mem::take(&mut self.mark) {
            // NOTE: the mark stands before the prefix of the row, so a list item reads
            // `● - item`; alone on its row it has no space after it.
            let mut marked = vec![Span::new(ctx.options.glyphs().answer, ctx.role(Role::Accent))];
            if !(prefix.is_empty() && content.is_empty()) {
                marked.push(Span::plain(" "));
            }
            marked.extend_from_slice(prefix);
            ctx.painter.paint_row(out, &marked, content, fill);
        } else {
            ctx.painter.paint_row(out, prefix, content, fill);
        }
        self.written = true;
    }
}

/// The last top-level list of a slice: the number its next item would get.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ListTail {
    pub(crate) next: Option<u64>,
}

/// Renders `text` as final blocks: nothing in it changes later. Consumes the flow's
/// continuation and returns the painted text and the tail of the last top-level list.
pub(crate) fn render_slice(ctx: &Ctx, flow: &mut Flow, text: &str) -> (String, Option<ListTail>) {
    let writer = write_slice(ctx, flow, text, false);
    (writer.out, writer.tail)
}

/// What [`render_slice`] gives for a slice that ends in a code block, kept so that
/// more lines of that block can be painted one at a time: the painted slice, the
/// block's state after its last line, and the prefix of the block's next line.
#[derive(Debug)]
pub(crate) struct OpenCode {
    pub(crate) out: String,
    pub(crate) block: CodeBlock,
    pub(crate) prefix: Line,
}

/// Renders `text` as [`render_slice`] does, for a slice whose last element is a
/// code block. `None` when the output does not end with that block's lines, or when
/// a next line of the block would not be painted as `prefix` and the line alone: an
/// item marker or a blank line between blocks is still owed.
pub(crate) fn render_open_code(ctx: &Ctx, flow: &mut Flow, text: &str) -> Option<OpenCode> {
    let mut writer = write_slice(ctx, flow, text, true);
    let (block, prefix, end, after) = writer.open_code?;
    // NOTE: the closing fence of a block without colour follows its lines; the block
    // is open, so its fence is not written yet.
    if after != writer.out.len() {
        return None;
    }
    writer.out.truncate(end);
    Some(OpenCode { out: writer.out, block, prefix })
}

/// Paints the next source line of an open code block under `prefix`, as
/// [`render_slice`] paints each line of a code block.
pub(crate) fn paint_code_line(
    ctx: &Ctx,
    prefix: &[Span],
    block: &mut CodeBlock,
    source: &str,
) -> String {
    let line = block.line(source);
    let mut out = String::new();
    ctx.painter.paint_row(&mut out, prefix, &line, block.fill());
    out
}

fn write_slice<'a>(ctx: &'a Ctx, flow: &'a mut Flow, text: &'a str, capture: bool) -> Writer<'a> {
    let (continuation, nested) = match mem::take(&mut flow.continuation) {
        Continuation::Nested { before, at, block } => (*before, Some((at, block))),
        other => (other, None),
    };
    let mut writer = Writer {
        ctx,
        continuing: nested.is_some() || !matches!(continuation, Continuation::None),
        continuation,
        nested,
        flow,
        source: text,
        out: String::new(),
        depth: 0,
        top_blocks: 0,
        containers: Vec::new(),
        lists: Vec::new(),
        inline: None,
        heading: None,
        styles: Vec::new(),
        links: Vec::new(),
        code: None,
        html: None,
        table: None,
        tail: None,
        capture,
        open_code: None,
    };
    for (event, range) in Parser::new_ext(text, parser_options()).into_offset_iter() {
        writer.event(event, range);
    }
    writer.flush_inline();
    writer
}

enum Container {
    Quote { blocks: usize },
    Item(Item),
}

struct Item {
    number: Option<u64>,
    task: Option<bool>,
    /// Set once the item's first line, the one with the marker, is written.
    marker_width: Option<usize>,
}

impl Item {
    /// The marker of the item's first line: the number of an ordered item or `-`, in
    /// `muted`; a task box in place of `-`, done in `done` (the `success` role) and
    /// open in `muted`.
    fn marker(&self, muted: Style, done: Style) -> Line {
        let mut line = Vec::new();
        if let Some(number) = self.number {
            line.extend([Span::new(format!("{number}."), muted), Span::plain(" ")]);
        }
        match self.task {
            Some(true) => line.extend([Span::new("[x]", done), Span::plain(" ")]),
            Some(false) => line.extend([Span::new("[ ]", muted), Span::plain(" ")]),
            None if self.number.is_none() => {
                line.extend([Span::new(BULLET, muted), Span::plain(" ")]);
            }
            None => {}
        }
        line
    }
}

struct ListState {
    next: Option<u64>,
    blank_before_next: bool,
}

struct LinkState {
    target: Option<String>,
    destination: String,
    /// Where the link text starts in the inline: (line, span).
    start: (usize, usize),
    /// For an image: its alt text, collected instead of shown as it arrives.
    alt: Option<String>,
}

struct Writer<'a> {
    ctx: &'a Ctx,
    flow: &'a mut Flow,
    source: &'a str,
    out: String,
    /// The slice continues a block of the previous one, so its first block owes no
    /// blank line.
    continuing: bool,
    /// Data the first block takes from the previous slice: list numbering or the
    /// code block state.
    continuation: Continuation,
    /// The fenced code block in a container whose first lines are committed: where
    /// its fence starts and its state ([`Continuation::Nested`]).
    nested: Option<(usize, CodeBlock)>,
    depth: usize,
    top_blocks: usize,
    containers: Vec<Container>,
    lists: Vec<ListState>,
    inline: Option<Inline>,
    /// The level of the heading in `inline`, for its mark.
    heading: Option<usize>,
    styles: Vec<Style>,
    links: Vec<LinkState>,
    /// The code block being collected: its state, its text so far, and how many of
    /// its lines a previous slice rendered.
    code: Option<(CodeBlock, String, usize)>,
    html: Option<String>,
    table: Option<Table>,
    tail: Option<ListTail>,
    /// Keep the state of the last code block for [`render_open_code`].
    capture: bool,
    /// That state: the block after its last line, the prefix of its next line, the
    /// length of the output after the block's lines, and after its closing fence.
    open_code: Option<(CodeBlock, Line, usize, usize)>,
}

impl Writer<'_> {
    fn event(&mut self, event: Event<'_>, range: Range<usize>) {
        match event {
            Event::Start(tag) => {
                let top = self.depth == 0;
                self.depth += 1;
                self.start(tag, range, top);
            }
            Event::End(tag) => {
                self.depth = self.depth.saturating_sub(1);
                self.end(tag);
            }
            Event::Text(text) => self.text(&text),
            Event::Code(code) => self.inline_code(&code),
            Event::Html(html) => match &mut self.html {
                Some(block) => block.push_str(&html),
                None => self.text(&html),
            },
            Event::InlineHtml(html) | Event::InlineMath(html) | Event::DisplayMath(html) => {
                self.text(&html);
            }
            Event::FootnoteReference(label) => self.text(&format!("[^{label}]")),
            Event::SoftBreak | Event::HardBreak => self.line_break(),
            Event::Rule => {
                self.block_start(self.depth == 0);
                let width = self.available_width().clamp(3, RULE_MAX_WIDTH);
                let muted = self.ctx.role(Role::Muted);
                let rule = self.ctx.options.glyphs().rule.repeat(width);
                self.emit(&[Span::new(rule, muted)]);
            }
            Event::TaskListMarker(done) => {
                if let Some(Container::Item(item)) =
                    self.containers.iter_mut().rev().find(|c| matches!(c, Container::Item(_)))
                {
                    item.task = Some(done);
                }
            }
        }
    }

    fn start(&mut self, tag: Tag<'_>, range: Range<usize>, top: bool) {
        match tag {
            Tag::Paragraph => {
                self.block_start(top);
                self.inline = Some(self.new_inline(InlineKind::Paragraph));
            }
            Tag::Heading { level, .. } => {
                self.block_start(top);
                let style = self.heading_style(level);
                self.inline = Some(self.new_inline(InlineKind::Heading(style)));
                self.heading = Some(heading_level(level));
            }
            Tag::BlockQuote(_) => {
                self.block_start(top);
                self.containers.push(Container::Quote { blocks: 0 });
            }
            Tag::CodeBlock(kind) => {
                self.block_start(top);
                if top {
                    self.flow.mark_alone(self.ctx, &mut self.out);
                }
                if let Some(block) = self.take_nested(range.start) {
                    self.code = Some((block, String::new(), 0));
                    return;
                }
                let continued = if top && self.top_blocks == 1 {
                    match mem::take(&mut self.continuation) {
                        Continuation::Code { block, skip } => Some((block, skip)),
                        other => {
                            self.continuation = other;
                            None
                        }
                    }
                } else {
                    None
                };
                let (block, skip) = continued.unwrap_or_else(|| {
                    let info = match &kind {
                        CodeBlockKind::Fenced(info) => info.as_ref(),
                        CodeBlockKind::Indented => "",
                    };
                    (CodeBlock::new(info, &self.ctx.code), 0)
                });
                self.code = Some((block, String::new(), skip));
            }
            Tag::HtmlBlock => {
                self.block_start(top);
                self.html = Some(String::new());
            }
            Tag::List(start) => {
                self.block_start(top);
                let mut state = ListState { next: start, blank_before_next: false };
                if top
                    && self.top_blocks == 1
                    && let Continuation::List { next, blank_before } =
                        mem::take(&mut self.continuation)
                {
                    state.next = start.and(next.or(start));
                    state.blank_before_next = blank_before;
                }
                self.lists.push(state);
            }
            Tag::Item => self.start_item(range),
            Tag::Table(aligns) => {
                self.block_start(top);
                if top {
                    self.flow.mark_alone(self.ctx, &mut self.out);
                }
                let muted = self.ctx.role(Role::Muted);
                self.table = Some(Table::new(aligns, muted, self.ctx.options.glyphs().rule));
            }
            Tag::TableHead | Tag::TableRow => {
                if let Some(table) = &mut self.table {
                    table.start_row();
                }
            }
            Tag::TableCell => self.inline = Some(self.new_inline(InlineKind::Cell)),
            Tag::Emphasis => self.styles.push(Style::PLAIN.italic()),
            Tag::Strong => self.styles.push(Style::PLAIN.bold()),
            Tag::Strikethrough => self.styles.push(Style::PLAIN.strike()),
            Tag::Link { dest_url, .. } => {
                let start = self.inline_mut().position();
                let destination = dest_url.to_string();
                self.links.push(LinkState {
                    target: link_target(&destination),
                    destination,
                    start,
                    alt: None,
                });
                self.styles.push(self.ctx.role(Role::Link));
            }
            Tag::Image { dest_url, .. } => {
                let start = self.inline_mut().position();
                let destination = dest_url.to_string();
                self.links.push(LinkState {
                    target: link_target(&destination),
                    destination,
                    start,
                    alt: Some(String::new()),
                });
            }
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) => self.flush_inline(),
            TagEnd::BlockQuote(_) => {
                self.flush_inline();
                self.containers.pop();
            }
            TagEnd::CodeBlock => {
                if let Some((mut block, text, skip)) = self.code.take() {
                    if let Some(label) = block.start() {
                        self.emit(&label);
                    }
                    for line in source_lines(&text).into_iter().skip(skip) {
                        let rendered = block.line(line);
                        let fill = block.fill();
                        self.emit_code(&rendered, fill);
                    }
                    let end = self.out.len();
                    let prefix = if self.capture { self.next_line_prefix() } else { None };
                    if let Some(fence) = block.end() {
                        self.emit(&fence);
                    }
                    if let Some(prefix) = prefix {
                        self.open_code = Some((block, prefix, end, self.out.len()));
                    }
                }
            }
            TagEnd::HtmlBlock => {
                if let Some(html) = self.html.take() {
                    let muted = self.ctx.role(Role::Muted);
                    for line in source_lines(&html) {
                        let text = sanitize(line.strip_suffix('\r').unwrap_or(line)).into_owned();
                        self.emit(&[Span::new(text, muted)]);
                    }
                }
            }
            TagEnd::List(_) => {
                self.flush_inline();
                if let Some(list) = self.lists.pop()
                    && self.depth == 0
                {
                    self.tail = Some(ListTail { next: list.next });
                }
            }
            TagEnd::Item => {
                self.flush_inline();
                let needs_marker = matches!(
                    self.containers.last(),
                    Some(Container::Item(Item { marker_width: None, .. }))
                );
                if needs_marker {
                    self.emit(&[]);
                }
                self.containers.pop();
            }
            TagEnd::Table => {
                if let Some(table) = self.table.take() {
                    for line in table.layout(self.available_width()) {
                        if line.is_empty() {
                            self.blank_line();
                        } else {
                            self.emit(&line);
                        }
                    }
                }
            }
            TagEnd::TableHead | TagEnd::TableRow => {
                if let Some(table) = &mut self.table {
                    if tag == TagEnd::TableHead {
                        table.end_head();
                    } else {
                        table.end_row();
                    }
                }
            }
            TagEnd::TableCell => {
                let cell = self.inline.take().map(Inline::finish).unwrap_or_default();
                if let Some(table) = &mut self.table {
                    table.push_cell(cell.into_iter().flatten().collect());
                }
            }
            TagEnd::Emphasis | TagEnd::Strong | TagEnd::Strikethrough => {
                self.styles.pop();
            }
            TagEnd::Link => {
                self.styles.pop();
                self.end_link();
            }
            TagEnd::Image => self.end_image(),
            _ => {}
        }
    }

    /// The state of the committed code block whose fence starts at `start`, when this
    /// is that block. Everything written before it is committed already, so it is
    /// dropped, and each item marker counts as written.
    fn take_nested(&mut self, start: usize) -> Option<CodeBlock> {
        if self.nested.as_ref().is_none_or(|(at, _)| *at != start) {
            return None;
        }
        let (_, block) = self.nested.take()?;
        self.out.clear();
        for container in &mut self.containers {
            if let Container::Item(item) = container
                && item.marker_width.is_none()
            {
                item.marker_width = Some(line_width(&item.marker(Style::PLAIN, Style::PLAIN)));
            }
        }
        Some(block)
    }

    fn start_item(&mut self, range: Range<usize>) {
        self.flush_inline();
        let ends_blank = ends_with_blank_line(self.source.get(range).unwrap_or_default());
        let (number, blank_before) = match self.lists.last_mut() {
            Some(list) => {
                let number = list.next;
                list.next = number.map(|n| n.saturating_add(1));
                (number, mem::replace(&mut list.blank_before_next, ends_blank))
            }
            None => (None, false),
        };
        if blank_before {
            self.blank_line();
        }
        self.containers.push(Container::Item(Item { number, task: None, marker_width: None }));
    }

    fn end_link(&mut self) {
        let Some(link) = self.links.pop() else { return };
        let shown = self.ctx.options.hyperlinks() && link.target.is_some();
        if shown || link.destination.is_empty() {
            return;
        }
        let muted = self.ctx.role(Role::Muted);
        let inline = self.inline_mut();
        let text = inline.text_since(link.start);
        // NOTE: a citation mark (`[1]`) points to the list of sources after the answer,
        // which names the whole URL, so it never shows its target (TM-Web 10 to 12).
        let redundant = text.as_deref().is_some_and(|text| {
            text == link.destination
                || link.destination.strip_prefix("mailto:") == Some(text)
                || is_citation(text)
        });
        if !redundant {
            let destination = sanitize(&link.destination).into_owned();
            inline.push_span(Span::new(format!(" ({destination})"), muted));
        }
    }

    fn end_image(&mut self) {
        let Some(image) = self.links.pop() else { return };
        let alt = image.alt.unwrap_or_default();
        let text = if alt.trim().is_empty() {
            "[image]".to_owned()
        } else {
            format!("[image: {}]", sanitize(alt.trim()))
        };
        let shown = self.ctx.options.hyperlinks() && image.target.is_some();
        let muted = self.ctx.role(Role::Muted);
        let style = self.style().patch(muted);
        let inline = self.inline_mut();
        inline.push_span(Span::linked(text, style, image.target));
        if !shown && !image.destination.is_empty() {
            let destination = sanitize(&image.destination).into_owned();
            inline.push_span(Span::new(format!(" ({destination})"), muted));
        }
    }

    fn text(&mut self, text: &str) {
        if let Some((_, buffer, _)) = &mut self.code {
            buffer.push_str(text);
            return;
        }
        if let Some(alt) = self.links.last_mut().and_then(|link| link.alt.as_mut()) {
            alt.push_str(text);
            return;
        }
        let style = self.style();
        let link = self.link();
        let autolink = self.links.is_empty();
        self.inline_mut().push_text(text, style, link, autolink);
    }

    fn inline_code(&mut self, code: &str) {
        if let Some(alt) = self.links.last_mut().and_then(|link| link.alt.as_mut()) {
            alt.push_str(code);
            return;
        }
        let clean = sanitize(code);
        let text = if self.ctx.no_colour() { format!("`{clean}`") } else { clean.into_owned() };
        let style = self.style().patch(self.ctx.role(Role::Code));
        let link = self.link().or_else(|| code_target(code));
        self.inline_mut().push_span(Span::linked(text, style, link));
    }

    fn line_break(&mut self) {
        if let Some(alt) = self.links.last_mut().and_then(|link| link.alt.as_mut()) {
            alt.push(' ');
            return;
        }
        let style = self.style();
        let link = self.link();
        let inline = self.inline_mut();
        if inline.breaks_lines() {
            inline.break_line();
        } else {
            inline.push_text(" ", style, link, false);
        }
    }

    /// The style for inline text here: the inline's base style with every open
    /// emphasis, strong, strikethrough and link style on top.
    fn style(&self) -> Style {
        let base = self.inline.as_ref().map_or_else(|| self.container_style(), Inline::base_style);
        self.styles.iter().fold(base, |style, over| style.patch(*over))
    }

    /// The style the containers give text: the `quote` role inside a quote.
    fn container_style(&self) -> Style {
        if self.containers.iter().any(|container| matches!(container, Container::Quote { .. })) {
            self.ctx.role(Role::Quote)
        } else {
            Style::PLAIN
        }
    }

    fn link(&self) -> Option<String> {
        self.links.last().and_then(|link| link.target.clone())
    }

    /// The current inline, starting one for text that arrives without a paragraph
    /// around it, as the text of a tight list item does.
    fn inline_mut(&mut self) -> &mut Inline {
        let inline = match self.inline.take() {
            Some(inline) => inline,
            None => self.new_inline(InlineKind::Paragraph),
        };
        self.inline.insert(inline)
    }

    /// A new inline of `kind`: links in the `link` role, and text inside a quote in the
    /// `quote` role.
    fn new_inline(&self, kind: InlineKind) -> Inline {
        Inline::new(kind).with_link(self.ctx.role(Role::Link)).with_base(self.container_style())
    }

    /// The style of a heading of `level`: the `heading` role for levels 1 and 2, level
    /// 1 also underlined; bold in the text colour for level 3, bold italic below.
    fn heading_style(&self, level: HeadingLevel) -> Style {
        match level {
            HeadingLevel::H1 => self.ctx.role(Role::Heading).underline(),
            HeadingLevel::H2 => self.ctx.role(Role::Heading),
            HeadingLevel::H3 => Style::PLAIN.bold(),
            _ => Style::PLAIN.bold().italic(),
        }
    }

    /// Writes out the paragraph or heading in progress. A heading starts with its
    /// mark: `#` once for each level, in `muted`, and a space.
    fn flush_inline(&mut self) {
        let Some(inline) = self.inline.take() else { return };
        let level = self.heading.take();
        for (index, mut line) in inline.finish().into_iter().enumerate() {
            if let Some(level) = level.filter(|_| index == 0) {
                let mark = Span::new(HEADING_MARK.repeat(level), self.ctx.role(Role::Muted));
                line.splice(0..0, [mark, Span::plain(" ")]);
            }
            self.emit(&line);
        }
    }

    /// A block starts: at the top level it owes a blank line after what came before
    /// (unless it continues the previous slice's last block); inside a quote it is
    /// separated from the quote's previous block by a quoted blank line. Inside a list
    /// item, blocks follow each other without blank lines.
    fn block_start(&mut self, top: bool) {
        self.flush_inline();
        if top {
            self.top_blocks += 1;
            if !(self.continuing && self.top_blocks == 1) {
                self.flow.begin_block();
            }
        } else if let Some(Container::Quote { blocks }) = self.containers.last_mut() {
            *blocks += 1;
            if *blocks > 1 {
                self.blank_line();
            }
        }
    }

    /// Columns left for content after the container prefixes.
    fn available_width(&self) -> usize {
        let prefix: usize = self
            .containers
            .iter()
            .map(|container| match container {
                Container::Quote { .. } => QUOTE_WIDTH,
                Container::Item(item) => item
                    .marker_width
                    .unwrap_or_else(|| line_width(&item.marker(Style::PLAIN, Style::PLAIN))),
            })
            .sum();
        self.ctx.options.columns().saturating_sub(prefix)
    }

    /// Writes `content` as one line under the current containers. It is never cut for
    /// the width: a line wider than the terminal is one logical line, which the
    /// terminal wraps and wraps again when its width changes (TM-Narrow).
    fn emit(&mut self, content: &[Span]) {
        let mut line = self.prefix();
        line.extend_from_slice(content);
        self.flow.write(self.ctx, &mut self.out, &line);
    }

    /// Writes one line of code under the current containers, on the background
    /// `fill` from the start of the code to 1 column after its text.
    fn emit_code(&mut self, content: &[Span], fill: Option<Colour>) {
        let prefix = self.prefix();
        self.flow.write_row(self.ctx, &mut self.out, &prefix, content, fill);
    }

    /// The prefix of the next line. The first line of a list item carries the item's
    /// marker; every later line of the item, such as the next line that its author
    /// wrote, an indent as wide.
    fn prefix(&mut self) -> Line {
        let mut prefix = Vec::new();
        let muted = self.ctx.role(Role::Muted);
        let done = self.ctx.role(Role::Success);
        for container in &mut self.containers {
            match container {
                Container::Quote { .. } => {
                    prefix.extend([Span::new(QUOTE_MARK, muted), Span::plain(" ")]);
                }
                Container::Item(item) => {
                    if let Some(width) = item.marker_width {
                        prefix.push(Span::plain(" ".repeat(width)));
                    } else {
                        let marker = item.marker(muted, done);
                        let width = line_width(&marker);
                        item.marker_width = Some(width);
                        prefix.extend(marker);
                    }
                }
            }
        }
        prefix
    }

    /// The prefix of the next line that [`Writer::emit`] writes, when that line is the
    /// prefix and the content alone: no item marker and no blank line are owed.
    fn next_line_prefix(&mut self) -> Option<Line> {
        let marker_owed = self
            .containers
            .iter()
            .any(|container| matches!(container, Container::Item(Item { marker_width: None, .. })));
        if marker_owed || self.flow.separator {
            return None;
        }
        Some(self.prefix())
    }

    /// A blank line inside the current containers: quote marks stay, indents go.
    fn blank_line(&mut self) {
        let mut line = Vec::new();
        let muted = self.ctx.role(Role::Muted);
        for container in &self.containers {
            match container {
                Container::Quote { .. } => line.push(Span::new(QUOTE_MARK, muted)),
                Container::Item(item) => {
                    line.push(Span::plain(" ".repeat(item.marker_width.unwrap_or(0))));
                }
            }
        }
        self.flow.write(self.ctx, &mut self.out, &line);
    }
}

/// The number of a heading level: 1 for `#`, 6 for `######`.
fn heading_level(level: HeadingLevel) -> usize {
    match level {
        HeadingLevel::H1 => 1,
        HeadingLevel::H2 => 2,
        HeadingLevel::H3 => 3,
        HeadingLevel::H4 => 4,
        HeadingLevel::H5 => 5,
        HeadingLevel::H6 => 6,
    }
}

/// True when the last line of `text` (before its final newline) is blank, as the
/// source of a list item followed by a blank line ends.
pub(crate) fn ends_with_blank_line(text: &str) -> bool {
    let body = text.strip_suffix('\n').unwrap_or(text);
    body.rsplit_once('\n').is_some_and(|(_, last)| last.trim().is_empty())
}

#[cfg(test)]
mod tests;
