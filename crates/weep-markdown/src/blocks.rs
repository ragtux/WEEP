//! A Markdown document as blocks for the preview to paint.
//!
//! `pulldown-cmark` reads the text (CommonMark, plus GFM's tables, task lists
//! and strikethrough) into events with byte ranges; [`parse`] folds them into
//! a tree of [`Block`]s whose inline text is one string with styled [`Run`]s,
//! and gives every block the source lines it spans (0-based, end exclusive),
//! which is what scroll sync follows. Raw HTML is kept as text and never
//! interpreted.

use pulldown_cmark::{Alignment, CodeBlockKind, Event, HeadingLevel, Options, Parser, Tag, TagEnd};
use std::collections::HashMap;
use std::ops::Range;

/// A parsed document.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Markdown {
    pub blocks: Vec<Block>,
    /// The source's line count (a trailing newline does not start a line).
    pub line_count: usize,
}

/// A block and the source lines it spans.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub kind: Kind,
    pub lines: Range<usize>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    /// `level` 1 to 6; `anchor` is the GitHub-style id a `#link` names.
    Heading {
        level: u8,
        text: Text,
        anchor: String,
    },
    /// Text with the images that sit in it, in order.
    Paragraph(Vec<Inline>),
    /// A fenced or indented code block: the fence's first word (empty for
    /// none) and the code with its final newline removed.
    Code {
        info: String,
        text: String,
    },
    Quote(Vec<Block>),
    /// `start` is the first number of an ordered list, `None` for bullets;
    /// a `tight` list has no blank lines between its items (their text is
    /// set close together).
    List {
        start: Option<u64>,
        tight: bool,
        items: Vec<Item>,
    },
    Table {
        align: Vec<Align>,
        head: Vec<Text>,
        rows: Vec<Vec<Text>>,
    },
    Rule,
    /// An HTML block, shown as its source.
    Html(String),
}

/// A list item: its task box (`- [x]`) if it has one, and its blocks.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub task: Option<bool>,
    pub blocks: Vec<Block>,
    pub lines: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    None,
    Left,
    Center,
    Right,
}

/// A run of styled text, or an image between runs.
#[derive(Clone, Debug, PartialEq)]
pub enum Inline {
    Text(Text),
    Image(Image),
}

/// `![alt](src "title")`; `link` is where a link around it points.
#[derive(Clone, Debug, PartialEq)]
pub struct Image {
    pub src: String,
    pub alt: String,
    pub title: String,
    pub link: Option<String>,
}

/// Text and its styles: the runs cover `text` end to end, in order, and
/// neighbours differ in style. A hard break is a `\n` in the text.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Text {
    pub text: String,
    pub runs: Vec<Run>,
}

/// A byte range of a [`Text`] and how it is drawn.
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub range: Range<usize>,
    pub style: Style,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Style {
    pub strong: bool,
    pub emphasis: bool,
    pub strike: bool,
    /// Inline code (also inline math).
    pub code: bool,
    /// Inline HTML, shown as its source.
    pub html: bool,
    /// The destination of the link this text is in.
    pub link: Option<String>,
}

impl Text {
    pub fn plain(s: &str) -> Text {
        let mut t = Text::default();
        t.push(s, &Style::default());
        t
    }

    /// Appends `s` in `style`, merging with the last run when it matches.
    pub fn push(&mut self, s: &str, style: &Style) {
        if s.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(s);
        let end = self.text.len();
        match self.runs.last_mut() {
            Some(last) if last.style == *style && last.range.end == start => last.range.end = end,
            _ => self.runs.push(Run {
                range: start..end,
                style: style.clone(),
            }),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

impl Markdown {
    /// The top-level block showing source `line` and how far into it the
    /// line is (0 at its first line, towards 1 at its end). A blank line
    /// between blocks answers the next block at 0; a line past the last
    /// block, the last block at 1.
    pub fn block_at_line(&self, line: usize) -> Option<(usize, f32)> {
        let ix = self.blocks.iter().position(|b| line < b.lines.end);
        match ix {
            Some(ix) => {
                let b = &self.blocks[ix];
                if line < b.lines.start {
                    return Some((ix, 0.));
                }
                let len = b.lines.len().max(1) as f32;
                Some((ix, (line - b.lines.start) as f32 / len))
            }
            None if self.blocks.is_empty() => None,
            None => Some((self.blocks.len() - 1, 1.)),
        }
    }

    /// The source line of the heading whose anchor is `anchor` (the part
    /// after `#` of a link, compared without case).
    pub fn anchor_line(&self, anchor: &str) -> Option<usize> {
        fn find(blocks: &[Block], anchor: &str) -> Option<usize> {
            blocks.iter().find_map(|b| match &b.kind {
                Kind::Heading { anchor: a, .. } if a.eq_ignore_ascii_case(anchor) => {
                    Some(b.lines.start)
                }
                Kind::Quote(inner) => find(inner, anchor),
                Kind::List { items, .. } => items.iter().find_map(|i| find(&i.blocks, anchor)),
                _ => None,
            })
        }
        find(&self.blocks, &percent_decode(anchor))
    }
}

/// What an edit changed in a document's top-level blocks: `old[range]` was
/// replaced by `count` blocks of `new`, everything before and after showing
/// as it did (the same kind and text; their lines may have moved). The
/// preview keeps the heights it measured for the blocks outside the range.
pub fn changed_blocks(old: &[Block], new: &[Block]) -> (Range<usize>, usize) {
    let same = |a: &Block, b: &Block| a.kind == b.kind;
    let prefix = old.iter().zip(new).take_while(|(a, b)| same(a, b)).count();
    let suffix = old[prefix..]
        .iter()
        .rev()
        .zip(new[prefix..].iter().rev())
        .take_while(|(a, b)| same(a, b))
        .count();
    (prefix..old.len() - suffix, new.len() - prefix - suffix)
}

/// `%20` and friends in a link's fragment, as the browser decodes them.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).unwrap_or("");
            if let Ok(b) = u8::from_str_radix(hex, 16) {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// GitHub's anchor for a heading's text: lower case, letters, digits, `-`
/// and `_` kept, spaces made `-`, everything else dropped.
pub fn slug(text: &str) -> String {
    text.trim()
        .chars()
        .flat_map(char::to_lowercase)
        .filter_map(|c| {
            if c.is_alphanumeric() || c == '-' || c == '_' {
                Some(c)
            } else if c == ' ' {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

/// Parses `source` into blocks.
pub fn parse(source: &str) -> Markdown {
    let options =
        Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let events: Vec<(Event, Range<usize>)> = Parser::new_ext(source, options)
        .into_offset_iter()
        .collect();
    let mut line_starts = vec![0];
    line_starts.extend(source.match_indices('\n').map(|(i, _)| i + 1));
    let line_count = if source.is_empty() {
        0
    } else if source.ends_with('\n') {
        line_starts.len() - 1
    } else {
        line_starts.len()
    };
    let mut walker = Walker {
        source,
        events,
        pos: 0,
        line_starts,
        task: None,
        paragraph: false,
    };
    let mut blocks = walker.blocks();
    let mut seen = HashMap::new();
    name_anchors(&mut blocks, &mut seen);
    Markdown { blocks, line_count }
}

/// Gives each heading its anchor, numbering repeats (`a`, `a-1`, `a-2`) as
/// GitHub does, in document order.
fn name_anchors(blocks: &mut [Block], seen: &mut HashMap<String, usize>) {
    for b in blocks {
        match &mut b.kind {
            Kind::Heading { text, anchor, .. } => {
                let base = slug(&text.text);
                let n = seen.entry(base.clone()).or_insert(0);
                *anchor = if *n == 0 { base } else { format!("{base}-{n}") };
                *n += 1;
            }
            Kind::Quote(inner) => name_anchors(inner, seen),
            Kind::List { items, .. } => {
                for item in items {
                    name_anchors(&mut item.blocks, seen);
                }
            }
            _ => {}
        }
    }
}

struct Walker<'a> {
    source: &'a str,
    events: Vec<(Event<'a>, Range<usize>)>,
    pos: usize,
    line_starts: Vec<usize>,
    /// A task box seen in the item being read.
    task: Option<bool>,
    /// A paragraph of its own (a loose item's) seen in the item being read.
    paragraph: bool,
}

fn is_inline(event: &Event) -> bool {
    match event {
        Event::Text(_)
        | Event::Code(_)
        | Event::InlineHtml(_)
        | Event::InlineMath(_)
        | Event::SoftBreak
        | Event::HardBreak
        | Event::FootnoteReference(_)
        | Event::TaskListMarker(_) => true,
        Event::Start(tag) => matches!(
            tag,
            Tag::Emphasis
                | Tag::Strong
                | Tag::Strikethrough
                | Tag::Superscript
                | Tag::Subscript
                | Tag::Link { .. }
                | Tag::Image { .. }
        ),
        Event::End(tag) => matches!(
            tag,
            TagEnd::Emphasis
                | TagEnd::Strong
                | TagEnd::Strikethrough
                | TagEnd::Superscript
                | TagEnd::Subscript
                | TagEnd::Link
                | TagEnd::Image
        ),
        _ => false,
    }
}

/// The styles open while reading inline events.
#[derive(Default)]
struct InlineState {
    strong: usize,
    emphasis: usize,
    strike: usize,
    links: Vec<String>,
}

impl InlineState {
    fn style(&self) -> Style {
        Style {
            strong: self.strong > 0,
            emphasis: self.emphasis > 0,
            strike: self.strike > 0,
            link: self.links.last().cloned(),
            ..Style::default()
        }
    }
}

impl<'a> Walker<'a> {
    fn line_of(&self, byte: usize) -> usize {
        self.line_starts
            .partition_point(|s| *s <= byte)
            .saturating_sub(1)
    }

    /// The lines a byte range spans, less the blank lines it ends with (a
    /// list's range takes in the blank line after it).
    fn lines(&self, range: &Range<usize>) -> Range<usize> {
        let start = self.line_of(range.start);
        let kept = self
            .source
            .get(range.clone())
            .map_or(range.len(), |s| s.trim_end().len());
        let end = if kept > 0 {
            self.line_of(range.start + kept - 1) + 1
        } else {
            start + 1
        };
        start..end.max(start + 1)
    }

    fn peek(&self) -> Option<&Event<'a>> {
        self.events.get(self.pos).map(|(e, _)| e)
    }

    fn next(&mut self) -> Option<(Event<'a>, Range<usize>)> {
        let e = self.events.get(self.pos).cloned();
        self.pos += 1;
        e
    }

    /// Blocks up to the end of the container being read (its `End` is
    /// consumed) or of the events.
    fn blocks(&mut self) -> Vec<Block> {
        let mut out = Vec::new();
        while let Some(event) = self.peek() {
            if is_inline(event) {
                let start = self.events[self.pos].1.start;
                let mut end = start;
                let mut inlines = Vec::new();
                let mut state = InlineState::default();
                while self.peek().is_some_and(is_inline) {
                    let (event, range) = self.next().unwrap();
                    end = end.max(range.end);
                    self.inline(event, &mut state, &mut inlines);
                }
                if !inlines.is_empty() {
                    out.push(Block {
                        kind: Kind::Paragraph(inlines),
                        lines: self.lines(&(start..end)),
                    });
                }
                continue;
            }
            let (event, range) = self.next().unwrap();
            let lines = self.lines(&range);
            let kind = match event {
                Event::End(_) => return out,
                Event::Rule => Kind::Rule,
                Event::Html(s) | Event::DisplayMath(s) => Kind::Html(s.trim_end().to_string()),
                Event::Start(tag) => match tag {
                    Tag::Paragraph => {
                        self.paragraph = true;
                        Kind::Paragraph(self.inlines_until_end())
                    }
                    Tag::Heading { level, .. } => Kind::Heading {
                        level: heading_level(level),
                        text: flatten(self.inlines_until_end()),
                        anchor: String::new(),
                    },
                    Tag::BlockQuote(_) => Kind::Quote(self.blocks()),
                    Tag::CodeBlock(kind) => {
                        let info = match kind {
                            CodeBlockKind::Fenced(info) => {
                                info.split_whitespace().next().unwrap_or("").to_string()
                            }
                            CodeBlockKind::Indented => String::new(),
                        };
                        let mut text = self.text_until_end();
                        if text.ends_with('\n') {
                            text.pop();
                        }
                        Kind::Code { info, text }
                    }
                    Tag::HtmlBlock => Kind::Html(self.text_until_end().trim_end().to_string()),
                    Tag::List(start) => {
                        let (items, tight) = self.items();
                        Kind::List {
                            start,
                            tight,
                            items,
                        }
                    }
                    Tag::Table(align) => self.table(align),
                    // Footnotes, metadata and definition lists are not
                    // enabled; anything else is skipped whole.
                    _ => {
                        self.skip();
                        continue;
                    }
                },
                _ => continue,
            };
            out.push(Block { kind, lines });
        }
        out
    }

    /// A list's items, up to and including its `End`, and whether the list
    /// is tight (pulldown-cmark wraps a loose item's text in paragraphs).
    fn items(&mut self) -> (Vec<Item>, bool) {
        let mut items = Vec::new();
        let mut tight = true;
        while let Some((event, range)) = self.next() {
            match event {
                Event::Start(Tag::Item) => {
                    let lines = self.lines(&range);
                    let outer = self.task.take();
                    let outer_paragraph = std::mem::replace(&mut self.paragraph, false);
                    let blocks = self.blocks();
                    let task = self.task.take();
                    self.task = outer;
                    tight &= !self.paragraph;
                    self.paragraph = outer_paragraph;
                    items.push(Item {
                        task,
                        blocks,
                        lines,
                    });
                }
                Event::End(_) => break,
                _ => {}
            }
        }
        (items, tight)
    }

    fn table(&mut self, align: Vec<Alignment>) -> Kind {
        let align = align
            .into_iter()
            .map(|a| match a {
                Alignment::None => Align::None,
                Alignment::Left => Align::Left,
                Alignment::Center => Align::Center,
                Alignment::Right => Align::Right,
            })
            .collect();
        let mut head = Vec::new();
        let mut rows: Vec<Vec<Text>> = Vec::new();
        let mut in_head = false;
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(Tag::TableHead) => in_head = true,
                Event::End(TagEnd::TableHead) => in_head = false,
                Event::Start(Tag::TableRow) => rows.push(Vec::new()),
                Event::Start(Tag::TableCell) => {
                    let cell = flatten(self.inlines_until_end());
                    if in_head {
                        head.push(cell);
                    } else if let Some(row) = rows.last_mut() {
                        row.push(cell);
                    }
                }
                Event::End(TagEnd::Table) => break,
                _ => {}
            }
        }
        Kind::Table { align, head, rows }
    }

    /// The inline events up to the `End` that closes the current block.
    fn inlines_until_end(&mut self) -> Vec<Inline> {
        let mut out = Vec::new();
        let mut state = InlineState::default();
        while let Some((event, _)) = self.next() {
            if let Event::End(
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::TableCell | TagEnd::Item,
            ) = event
            {
                break;
            }
            self.inline(event, &mut state, &mut out);
        }
        out
    }

    fn inline(&mut self, event: Event<'a>, state: &mut InlineState, out: &mut Vec<Inline>) {
        let push = |s: &str, style: Style, out: &mut Vec<Inline>| {
            if let Some(Inline::Text(t)) = out.last_mut() {
                t.push(s, &style);
            } else {
                let mut t = Text::default();
                t.push(s, &style);
                if !t.is_empty() {
                    out.push(Inline::Text(t));
                }
            }
        };
        match event {
            Event::Text(s) => push(&s, state.style(), out),
            Event::Code(s) => push(
                &s,
                Style {
                    code: true,
                    ..state.style()
                },
                out,
            ),
            Event::InlineMath(s) => push(
                &format!("${s}$"),
                Style {
                    code: true,
                    ..state.style()
                },
                out,
            ),
            Event::InlineHtml(s) | Event::Html(s) => push(
                &s,
                Style {
                    html: true,
                    ..state.style()
                },
                out,
            ),
            Event::SoftBreak => push(" ", state.style(), out),
            Event::HardBreak => push("\n", state.style(), out),
            Event::FootnoteReference(s) => push(&format!("[^{s}]"), state.style(), out),
            Event::TaskListMarker(done) => self.task = Some(done),
            Event::Start(tag) => match tag {
                Tag::Strong => state.strong += 1,
                Tag::Emphasis => state.emphasis += 1,
                Tag::Strikethrough => state.strike += 1,
                Tag::Link { dest_url, .. } => state.links.push(dest_url.to_string()),
                Tag::Image {
                    dest_url, title, ..
                } => {
                    let alt = self.plain_until_image_end();
                    out.push(Inline::Image(Image {
                        src: dest_url.to_string(),
                        alt,
                        title: title.to_string(),
                        link: state.links.last().cloned(),
                    }));
                }
                _ => {}
            },
            Event::End(tag) => match tag {
                TagEnd::Strong => state.strong = state.strong.saturating_sub(1),
                TagEnd::Emphasis => state.emphasis = state.emphasis.saturating_sub(1),
                TagEnd::Strikethrough => state.strike = state.strike.saturating_sub(1),
                TagEnd::Link => {
                    state.links.pop();
                }
                _ => {}
            },
            _ => {}
        }
    }

    /// An image's alt text: its contents as plain text, up to its `End`.
    fn plain_until_image_end(&mut self) -> String {
        let mut s = String::new();
        let mut depth = 0;
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(Tag::Image { .. }) => depth += 1,
                Event::End(TagEnd::Image) if depth == 0 => break,
                Event::End(TagEnd::Image) => depth -= 1,
                Event::Text(t) | Event::Code(t) => s.push_str(&t),
                Event::SoftBreak | Event::HardBreak => s.push(' '),
                _ => {}
            }
        }
        s
    }

    /// The text of a code or HTML block, up to its `End`.
    fn text_until_end(&mut self) -> String {
        let mut s = String::new();
        while let Some((event, _)) = self.next() {
            match event {
                Event::Text(t) | Event::Html(t) => s.push_str(&t),
                Event::End(_) => break,
                _ => {}
            }
        }
        s
    }

    /// Steps over a container this model does not show, nested ones too.
    fn skip(&mut self) {
        let mut depth = 1;
        while let Some((event, _)) = self.next() {
            match event {
                Event::Start(_) => depth += 1,
                Event::End(_) => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
}

fn heading_level(level: HeadingLevel) -> u8 {
    level as u8
}

/// Inline content as one text, an image standing as its alt text (a
/// heading's or a table cell's).
fn flatten(inlines: Vec<Inline>) -> Text {
    let mut out = Text::default();
    for inline in inlines {
        match inline {
            Inline::Text(t) => {
                for run in t.runs {
                    out.push(&t.text[run.range], &run.style);
                }
            }
            Inline::Image(img) => out.push(&img.alt, &Style::default()),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(md: &Markdown) -> Vec<&'static str> {
        md.blocks
            .iter()
            .map(|b| match b.kind {
                Kind::Heading { .. } => "heading",
                Kind::Paragraph(_) => "paragraph",
                Kind::Code { .. } => "code",
                Kind::Quote(_) => "quote",
                Kind::List { .. } => "list",
                Kind::Table { .. } => "table",
                Kind::Rule => "rule",
                Kind::Html(_) => "html",
            })
            .collect()
    }

    fn para(b: &Block) -> &[Inline] {
        match &b.kind {
            Kind::Paragraph(p) => p,
            k => panic!("not a paragraph: {k:?}"),
        }
    }

    fn text(b: &Block) -> &Text {
        match para(b).first() {
            Some(Inline::Text(t)) => t,
            other => panic!("no text: {other:?}"),
        }
    }

    #[test]
    fn headings_paragraphs_and_their_lines() {
        let md = parse("# Title\n\nOne line\nand another.\n\n## Sub *it*\n");
        assert_eq!(kinds(&md), ["heading", "paragraph", "heading"]);
        assert_eq!(md.line_count, 6);
        assert_eq!(md.blocks[0].lines, 0..1);
        assert_eq!(md.blocks[1].lines, 2..4);
        assert_eq!(md.blocks[2].lines, 5..6);
        // A soft break is a space.
        assert_eq!(text(&md.blocks[1]).text, "One line and another.");
        match &md.blocks[2].kind {
            Kind::Heading {
                level,
                text,
                anchor,
            } => {
                assert_eq!(*level, 2);
                assert_eq!(text.text, "Sub it");
                assert!(text.runs[1].style.emphasis);
                assert_eq!(anchor, "sub-it");
            }
            k => panic!("{k:?}"),
        }
        // Setext headings too.
        let md = parse("Title\n=====\n\ntext\n");
        assert_eq!(kinds(&md), ["heading", "paragraph"]);
        assert_eq!(md.blocks[0].lines, 0..2);
    }

    #[test]
    fn inline_styles_become_runs() {
        let md = parse("a **b** *c* ~~d~~ `e` [f](http://x.y) <span>g</span>\\\nh\n");
        let t = text(&md.blocks[0]);
        assert_eq!(t.text, "a b c d e f <span>g</span>\nh");
        let style_of = |needle: &str| {
            let at = t.text.find(needle).unwrap();
            t.runs
                .iter()
                .find(|r| r.range.contains(&at))
                .unwrap()
                .style
                .clone()
        };
        assert!(style_of("b").strong);
        assert!(style_of("c").emphasis);
        assert!(style_of("d").strike);
        assert!(style_of("e").code);
        assert_eq!(style_of("f").link.as_deref(), Some("http://x.y"));
        assert!(style_of("<span>").html);
        assert!(!style_of("g").html);
        assert_eq!(style_of("a"), Style::default());
        // The runs tile the text.
        let mut at = 0;
        for r in &t.runs {
            assert_eq!(r.range.start, at);
            at = r.range.end;
        }
        assert_eq!(at, t.text.len());
        // Nested emphasis inside strong.
        let md = parse("**bold *both* bold**");
        let t = text(&md.blocks[0]);
        let both = &t.runs[1];
        assert_eq!(&t.text[both.range.clone()], "both");
        assert!(both.style.strong && both.style.emphasis);
    }

    #[test]
    fn emphasis_follows_commonmark_rules() {
        // Intraword underscores are not emphasis; intraword stars are.
        let md = parse("snake_case_name and a*b*c\n");
        let t = text(&md.blocks[0]);
        assert_eq!(t.text, "snake_case_name and abc");
        assert!(t
            .runs
            .iter()
            .all(|r| !r.style.emphasis || &t.text[r.range.clone()] == "b"));
        assert!(t.runs.iter().any(|r| r.style.emphasis));
        // A reference link resolves.
        let md = parse("[x][r]\n\n[r]: /dest\n");
        assert_eq!(
            text(&md.blocks[0]).runs[0].style.link.as_deref(),
            Some("/dest")
        );
    }

    #[test]
    fn nested_lists_and_tasks() {
        let src = "- one\n- two\n  - inner\n  - [x] done\n- [ ] todo\n\n3. three\n4. four\n";
        let md = parse(src);
        assert_eq!(kinds(&md), ["list", "list"]);
        let Kind::List {
            start,
            items,
            tight,
        } = &md.blocks[0].kind
        else {
            panic!()
        };
        assert_eq!(*start, None);
        // A nested list keeps its parent tight.
        assert!(*tight);
        assert_eq!(items.len(), 3);
        assert_eq!(md.blocks[0].lines, 0..5);
        assert_eq!(items[0].lines, 0..1);
        assert_eq!(items[1].lines, 1..4);
        // Tight items hold their text as a paragraph.
        assert_eq!(text(&items[0].blocks[0]).text, "one");
        let Kind::List { items: inner, .. } = &items[1].blocks[1].kind else {
            panic!("{:?}", items[1].blocks)
        };
        assert_eq!(inner.len(), 2);
        assert_eq!(inner[0].task, None);
        assert_eq!(inner[1].task, Some(true));
        assert_eq!(text(&inner[1].blocks[0]).text, "done");
        assert_eq!(items[1].task, None);
        assert_eq!(items[2].task, Some(false));
        let Kind::List { start, items, .. } = &md.blocks[1].kind else {
            panic!()
        };
        assert_eq!(*start, Some(3));
        assert_eq!(items.len(), 2);
        assert_eq!(md.blocks[1].lines, 6..8);
    }

    #[test]
    fn loose_items_hold_paragraphs() {
        let md = parse("1. first\n\n   more\n2. [x] second\n");
        let Kind::List { items, tight, .. } = &md.blocks[0].kind else {
            panic!()
        };
        assert!(!tight);
        assert_eq!(items[0].blocks.len(), 2);
        assert_eq!(items[0].blocks[1].lines, 2..3);
        assert_eq!(items[1].task, Some(true));
    }

    #[test]
    fn code_fences_keep_their_language_and_text() {
        let md = parse("text\n\n```rust title\nfn main() {}\n\nlet x = 1;\n```\n\n    indented\n");
        assert_eq!(kinds(&md), ["paragraph", "code", "code"]);
        assert_eq!(
            md.blocks[1].kind,
            Kind::Code {
                info: "rust".into(),
                text: "fn main() {}\n\nlet x = 1;".into()
            }
        );
        assert_eq!(md.blocks[1].lines, 2..7);
        assert_eq!(
            md.blocks[2].kind,
            Kind::Code {
                info: String::new(),
                text: "indented".into()
            }
        );
        // An unclosed fence runs to the end.
        let md = parse("~~~\n# not a heading\n");
        assert_eq!(kinds(&md), ["code"]);
    }

    #[test]
    fn tables_with_alignment() {
        let src = "| a | b | c |\n|:--|:-:|--:|\n| 1 | **2** | 3 |\n| x |\n";
        let md = parse(src);
        let Kind::Table { align, head, rows } = &md.blocks[0].kind else {
            panic!("{:?}", md.blocks)
        };
        assert_eq!(*align, [Align::Left, Align::Center, Align::Right]);
        assert_eq!(
            head.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            ["a", "b", "c"]
        );
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][1].text, "2");
        assert!(rows[0][1].runs[0].style.strong);
        assert_eq!(md.blocks[0].lines, 0..4);
        // A short row is filled out by the parser.
        assert_eq!(rows[1].len(), 3);
    }

    #[test]
    fn quotes_rules_html_and_images() {
        let src = "> quoted\n> > deeper\n\n---\n\n<div>\n*raw*\n</div>\n\n![alt *t*](img.png \"T\") after [![b](b.svg)](http://l)\n";
        let md = parse(src);
        assert_eq!(kinds(&md), ["quote", "rule", "html", "paragraph"]);
        let Kind::Quote(inner) = &md.blocks[0].kind else {
            panic!()
        };
        assert_eq!(inner.len(), 2);
        assert!(matches!(inner[1].kind, Kind::Quote(_)));
        assert_eq!(md.blocks[1].lines, 3..4);
        assert_eq!(md.blocks[2].kind, Kind::Html("<div>\n*raw*\n</div>".into()));
        let p = para(&md.blocks[3]);
        assert_eq!(
            p[0],
            Inline::Image(Image {
                src: "img.png".into(),
                alt: "alt t".into(),
                title: "T".into(),
                link: None
            })
        );
        assert!(matches!(&p[1], Inline::Text(t) if t.text == " after "));
        assert!(matches!(&p[2], Inline::Image(i) if i.link.as_deref() == Some("http://l")));
    }

    #[test]
    fn anchors_and_lines_for_scroll_sync() {
        let md = parse("# A b\n\ntext\n\n# A b\n\n## Ünï-code_x!\n");
        let anchors: Vec<&str> = md
            .blocks
            .iter()
            .filter_map(|b| match &b.kind {
                Kind::Heading { anchor, .. } => Some(anchor.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(anchors, ["a-b", "a-b-1", "ünï-code_x"]);
        assert_eq!(md.anchor_line("a-b-1"), Some(4));
        assert_eq!(md.anchor_line("A-B"), Some(0));
        assert_eq!(md.anchor_line("%C3%BCn%C3%AF-code_x"), Some(6));
        assert_eq!(md.anchor_line("nope"), None);
        assert_eq!(md.block_at_line(0), Some((0, 0.)));
        // A blank line belongs to the block after it.
        assert_eq!(md.block_at_line(1), Some((1, 0.)));
        assert_eq!(md.block_at_line(99), Some((3, 1.)));
        let md = parse("```\na\nb\nc\n```\n");
        assert_eq!(md.block_at_line(2), Some((0, 0.4)));
        assert_eq!(parse("").block_at_line(0), None);
    }

    /// A document of `lines` lines mixing every block kind, as a long
    /// README or a changelog has them.
    fn long_document(lines: usize) -> String {
        let mut out = Vec::new();
        let mut n = 0;
        while out.len() < lines {
            n += 1;
            out.push(format!("## Section {n}: the preview and its blocks"));
            out.push(String::new());
            out.push(format!(
                "Text of section {n} with **bold**, *it*, `code` and [a link](#section-{}).",
                n.max(2) - 1
            ));
            out.push("A second line of the same paragraph, soft-wrapped.".into());
            out.push(String::new());
            match n % 6 {
                0 => out.extend(["- one".into(), "- two".into(), "  - [x] three".into()]),
                1 => out.extend([
                    "```rust".to_string(),
                    format!("fn f{n}() -> u32 {{ {n} }}"),
                    "```".into(),
                ]),
                2 => out.extend([
                    "| a | b |".to_string(),
                    "|:--|--:|".into(),
                    format!("| {n} | x |"),
                ]),
                3 => out.push(format!("![picture {n}](img/pic.png)")),
                4 => out.push(format!("> quoted {n}")),
                _ => out.push("---".into()),
            }
            out.push(String::new());
        }
        out.truncate(lines);
        out.join("\n") + "\n"
    }

    #[test]
    fn a_long_document_parses_in_time() {
        // 40,000 lines take about 35 ms in a release build and a few times
        // that in a test build here; the bound only catches a parse gone
        // quadratic (the preview parses on every edit, off the main thread).
        let text = long_document(40_000);
        let start = std::time::Instant::now();
        let md = parse(&text);
        let took = start.elapsed();
        assert_eq!(md.line_count, 40_000);
        assert!(md.blocks.len() > 10_000, "{}", md.blocks.len());
        assert!(
            took.as_secs_f32() < 5.,
            "parsing 40,000 lines took {took:?}"
        );
    }

    #[test]
    fn changed_blocks_keep_what_an_edit_left() {
        let base = long_document(400);
        let edits: Vec<(&str, String)> = vec![
            (
                "a letter typed",
                base.replacen("Text of section 7", "Text of sectionX 7", 1),
            ),
            (
                "a heading added",
                base.replacen("## Section 9", "# New\n\n## Section 9", 1),
            ),
            (
                "a paragraph split",
                base.replacen("with **bold**", "with\n\n**bold**", 1),
            ),
            ("a block deleted", base.replacen("> quoted 4\n", "", 1)),
            ("code edited", base.replacen("fn f7()", "fn g7()", 1)),
            (
                "a fence left open",
                base.replacen("```rust\nfn f13", "```rust\n```\nfn f13", 1),
            ),
            (
                "an anchor repeated",
                base.replacen("## Section 3:", "## Section 2:", 1),
            ),
            ("nothing", base.clone()),
            ("all gone", String::new()),
        ];
        let old = parse(&base);
        for (what, text) in edits {
            let new = parse(&text);
            let (range, count) = changed_blocks(&old.blocks, &new.blocks);
            // The old blocks with the range replaced are the new ones.
            let mut spliced: Vec<&Kind> =
                old.blocks[..range.start].iter().map(|b| &b.kind).collect();
            spliced.extend(
                new.blocks[range.start..range.start + count]
                    .iter()
                    .map(|b| &b.kind),
            );
            spliced.extend(old.blocks[range.end..].iter().map(|b| &b.kind));
            let fresh: Vec<&Kind> = new.blocks.iter().map(|b| &b.kind).collect();
            assert_eq!(spliced, fresh, "{what}");
            if what == "a letter typed" || what == "code edited" {
                assert_eq!((range.len(), count), (1, 1), "{what}");
            }
            if what == "nothing" {
                assert_eq!((range.len(), count), (0, 0));
            }
        }
    }

    #[test]
    fn crlf_lines() {
        let md = parse("# a\r\n\r\nb\r\nc\r\n");
        assert_eq!(md.blocks[1].lines, 2..4);
        assert_eq!(text(&md.blocks[1]).text, "b c");
    }
}
