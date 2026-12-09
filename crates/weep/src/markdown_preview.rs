//! The Markdown preview: a Markdown file's document rendered beside its
//! editor (`toggle-split-preview`), painted with gpui elements. Fleet's is
//! Chromium (JCEF) with its own stylesheet; WEEP paints the blocks
//! `weep-markdown` parses itself, so nothing here was measured: the sizes
//! are `metrics::MD_*` (estimates), the colours Fleet's theme keys.
//!
//! The preview reads the editor's [`Document`], so it shows unsaved text
//! and follows every edit; it is read-only. The top-level blocks are the
//! items of a gpui `list`: only those in view (and a margin) are laid out
//! and painted, each measured as it comes into view and kept until an edit
//! changes it ([`weep_markdown::changed_blocks`]), so a document of 40,000
//! lines costs a frame what a short one does; a scroll to a line goes by
//! block, laid out or not. The text is parsed (and its code highlighted)
//! off the main thread when it changed, one parse at a time: when one lands
//! and the text has changed meanwhile, the next starts on the newest text,
//! so the editor never waits for the preview and an older parse never
//! replaces a newer one. Nothing is drawn again unless the text changed or
//! the preview moved. It follows the editor by
//! source line: the caret's line while `markdown.preview.scroll.on.editor.
//! selection` is on (brought into view when it leaves it), and the editor's
//! top line as it scrolls. A click on a link scrolls the preview (`#anchor`),
//! opens a file in WEEP (a path; with `#anchor` at that heading, found by
//! the same [`Markdown::anchor_line`]) or hands an `http`,
//! `https` or `mailto` URL to the desktop's handler; other schemes and
//! folders do nothing. Nothing is fetched: an image shows only when it is
//! a raster file inside the workspace (read from disk by gpui); a remote
//! one, one outside the workspace, an SVG (which could pull in files of its
//! own) and a file that fails to load show a box with their alt text.
//! Raw HTML shows as its source, never interpreted. Text is not
//! selectable: gpui's text elements have no selection of their own.
//!
//! The tui skin sets the same blocks on the character grid: everything in
//! the mono font at the cell's size on rows of `cell.h`, blocks a row apart,
//! headings bold (h1 and h2 underlined), rules and the table's head rule as
//! lines through the cells' centres, quotes behind a line through their
//! first column, task boxes as `[x]`, images as `⊡ alt`.

use crate::document::Document;
use crate::editor::EditorView;
use crate::settings::AppSettings;
use crate::skin::{self, Cell, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    canvas, div, img, list, point, prelude::*, px, size, AnyElement, App, Bounds, ClickEvent,
    Context, ElementId, EventEmitter, FocusHandle, Focusable, Font, FontFeatures, FontStyle,
    FontWeight, Hsla, InteractiveText, ListAlignment, ListOffset, ListState, ObjectFit, Pixels,
    SharedString, StrikethroughStyle, StyledImage, StyledText, Subscription, Task, TextRun,
    UnderlineStyle, WeakEntity, Window,
};
use std::cell::{Cell as StdCell, RefCell};
use std::collections::HashMap;
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use weep_markdown::{Align, Block, Image, Inline, Item, Kind, Markdown, Text};
use weep_settings::Settings;
use weep_syntax::{Highlighter, Language, Span};

/// What the preview asks of the workspace.
pub enum PreviewEvent {
    /// A link to a file: open it in WEEP, at the heading its `#anchor`
    /// names when it has one.
    OpenFile(PathBuf, Option<String>),
}

pub struct MarkdownPreview {
    document: Entity<Document>,
    /// The workspace's folder: images are read from inside it only.
    root: Option<PathBuf>,
    /// The parse of the buffer at `version`.
    parsed: Arc<Markdown>,
    version: Option<u64>,
    /// The parse running off the main thread, which holds the highlighter
    /// meanwhile.
    parsing: Option<Task<()>>,
    highlighter: Option<Highlighter>,
    /// Code blocks' highlights by (language, text), kept across edits.
    code_spans: Arc<CodeSpans>,
    /// The blocks as a virtual list: their measured heights and the scroll
    /// position (a block and the offset into it).
    list: ListState,
    /// A scroll to a line waiting for its block's height (the block has not
    /// been laid out yet): done on the frame after the list reaches it.
    goal: Option<Goal>,
    /// The page's spacing as last laid out: (block gap, top padding).
    spacing: (Pixels, Pixels),
    /// What the blocks' heights were measured at (zoom, font, skin): a
    /// change measures them again.
    measured_at: Option<(f32, f32, bool)>,
    focus_handle: FocusHandle,
    /// The editor's caret row and top row when the preview last followed.
    followed: (usize, usize),
    /// The editor's top row, for the first frame laid out: a new preview
    /// (a split, a second window, a restored session) starts where the
    /// editor's text does.
    start: Option<usize>,
    /// Images' pixel sizes, read from their headers once.
    image_sizes: Rc<ImageSizes>,
    /// The source line a link's `#anchor` brought the preview to: it stays
    /// there while the editor settles round that line, until the caret
    /// leaves it.
    anchored: Option<usize>,
    _watch: Vec<Subscription>,
}

use gpui::Entity;

/// Code blocks' highlights by (language, tab-expanded text).
type CodeSpans = HashMap<(Language, String), Arc<Vec<Span>>>;

/// Images' pixel sizes by file, `None` for one whose header did not read.
type ImageSizes = RefCell<HashMap<PathBuf, Option<(f32, f32)>>>;

/// Where [`MarkdownPreview::scroll_to_line`] is going: a fraction into a
/// block, and whether only to bring it into view (a third of the way down).
#[derive(Clone, Copy, Debug)]
struct Goal {
    ix: usize,
    fraction: f32,
    reveal: bool,
}

/// How far past the view's edges blocks are measured, so the wheel finds
/// them laid out (gpui's list renders those it has not measured yet).
const OVERDRAW: f32 = 400.;

impl EventEmitter<PreviewEvent> for MarkdownPreview {}

impl Focusable for MarkdownPreview {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

/// The language a fence's info string names, for the ones `weep-syntax`
/// has: a language's id in the language table or one of its extensions.
pub fn fence_language(info: &str) -> Option<Language> {
    let info = info.to_ascii_lowercase();
    if info == "json5" {
        return Some(Language::Json);
    }
    let row = weep_lang::language(&info)
        .or_else(|| weep_lang::of_path(std::path::Path::new(&format!("x.{info}"))))?;
    Language::from_grammar(row.grammar?)
}

/// Where a link goes, from the document at `base` (its folder).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LinkTarget {
    /// A heading in this document.
    Anchor(String),
    /// Something the system opens (a web page, a mail).
    Url(String),
    /// A file WEEP opens, and the part after its `#` (a heading's anchor
    /// in a Markdown file), if any.
    File(PathBuf, Option<String>),
}

/// Sorts a link's destination: `#x` an anchor here, a URL scheme the
/// browser's, anything else a path relative to `base` (`%20` decoded, its
/// `#x` kept beside it).
pub fn link_target(dest: &str, base: Option<&Path>) -> Option<LinkTarget> {
    let dest = dest.trim();
    if dest.is_empty() {
        return None;
    }
    if let Some(anchor) = dest.strip_prefix('#') {
        return Some(LinkTarget::Anchor(anchor.to_string()));
    }
    let scheme = dest.split_once(':').map(|(s, _)| s);
    if let Some(s) = scheme {
        let is_scheme = s.len() > 1
            && s.chars()
                .all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c));
        if is_scheme {
            if let Some(path) = dest.strip_prefix("file://") {
                let (path, anchor) = split_anchor(path);
                return Some(LinkTarget::File(PathBuf::from(decode(path)), anchor));
            }
            return Some(LinkTarget::Url(dest.to_string()));
        }
    }
    if dest.starts_with("www.") {
        return Some(LinkTarget::Url(format!("https://{dest}")));
    }
    let (path, anchor) = split_anchor(dest);
    let path = path.split('?').next().unwrap_or("");
    if path.is_empty() {
        return None;
    }
    let path = PathBuf::from(decode(path));
    Some(LinkTarget::File(
        normalize(&match base {
            Some(base) if path.is_relative() => base.join(path),
            _ => path,
        }),
        anchor,
    ))
}

/// A destination and the part after its `#`, when that is not empty.
fn split_anchor(dest: &str) -> (&str, Option<String>) {
    match dest.split_once('#') {
        Some((path, anchor)) => (path, (!anchor.is_empty()).then(|| anchor.to_string())),
        None => (dest, None),
    }
}

/// `a/./b/../c` as `a/c`, without the disk (a file opens under one name).
fn normalize(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push("..");
                }
            }
            c => out.push(c),
        }
    }
    out
}

fn decode(s: &str) -> String {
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

/// A local image's file, or `None` for a remote one (drawn as a placeholder).
pub fn image_path(src: &str, base: Option<&Path>) -> Option<PathBuf> {
    match link_target(src, base)? {
        LinkTarget::File(p, _) => Some(p),
        LinkTarget::Url(_) | LinkTarget::Anchor(_) => None,
    }
}

/// The image file the preview may read: a raster image (not an SVG, whose
/// own references could reach other files) that is, links resolved, inside
/// `root`. Anything else is drawn as its placeholder.
pub fn allowed_image(path: &Path, root: Option<&Path>) -> Option<PathBuf> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !["png", "jpg", "jpeg", "gif", "webp", "bmp"].contains(&ext.as_str()) {
        return None;
    }
    let path = path.canonicalize().ok()?;
    let root = root?.canonicalize().ok()?;
    (path.starts_with(&root) && path.is_file()).then_some(path)
}

/// Whether a click may hand `url` to the desktop: web pages and mail only.
pub fn openable_url(url: &str) -> bool {
    let scheme = url.split_once(':').map_or("", |(s, _)| s);
    ["http", "https", "mailto"]
        .iter()
        .any(|s| s.eq_ignore_ascii_case(scheme))
}

/// Tabs as spaces to the next multiple of four, for a code block's rows.
fn expand_tabs(s: &str) -> String {
    if !s.contains('\t') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut col = 0;
    for c in s.chars() {
        match c {
            '\t' => {
                let n = 4 - col % 4;
                out.extend(std::iter::repeat_n(' ', n));
                col += n;
            }
            '\n' => {
                out.push(c);
                col = 0;
            }
            _ => {
                out.push(c);
                col += 1;
            }
        }
    }
    out
}

impl MarkdownPreview {
    pub fn new(editor: &Entity<EditorView>, root: Option<PathBuf>, cx: &mut Context<Self>) -> Self {
        let document = editor.read(cx).document.clone();
        let followed = editor.update(cx, |e, cx| (e.cursor_position(cx).row, e.top_row()));
        let watch = vec![
            cx.observe(&document, |this, _, cx| this.parse(cx)),
            cx.observe(editor, |this, editor, cx| this.follow(&editor, cx)),
        ];
        let mut preview = MarkdownPreview {
            document,
            root,
            parsed: Arc::default(),
            version: None,
            parsing: None,
            highlighter: None,
            code_spans: Arc::default(),
            list: ListState::new(0, ListAlignment::Top, px(OVERDRAW)),
            goal: None,
            spacing: (px(0.), px(0.)),
            measured_at: None,
            focus_handle: cx.focus_handle(),
            followed,
            start: Some(followed.1),
            image_sizes: Rc::default(),
            anchored: None,
            _watch: watch,
        };
        preview.parse(cx);
        preview
    }

    /// Parses the buffer again off the main thread when it changed since the
    /// last parse, and highlights the code that is new. One parse runs at a
    /// time; when it lands it asks again, so the newest text is the next.
    fn parse(&mut self, cx: &mut Context<Self>) {
        let buffer = &self.document.read(cx).buffer;
        let version = buffer.version();
        if self.parsing.is_some() || self.version == Some(version) {
            return;
        }
        // A rope's clone shares its text: the string is made off the thread.
        let rope = buffer.rope().clone();
        let old = self.parsed.clone();
        let cache = self.code_spans.clone();
        let mut highlighter = self.highlighter.take().unwrap_or_default();
        let work = cx.background_spawn(async move {
            let parsed = weep_markdown::parse(&rope.to_string());
            let spans = highlight_code(&parsed.blocks, &cache, &mut highlighter);
            let change = weep_markdown::changed_blocks(&old.blocks, &parsed.blocks);
            (parsed, spans, change, highlighter)
        });
        self.parsing = Some(cx.spawn(async move |this, cx| {
            let (parsed, spans, change, highlighter) = work.await;
            this.update(cx, |this, cx| {
                this.parsing = None;
                this.highlighter = Some(highlighter);
                this.version = Some(version);
                this.code_spans = Arc::new(spans);
                this.parsed = Arc::new(parsed);
                this.apply_change(change);
                cx.notify();
                this.parse(cx);
            })
            .ok();
        }));
    }

    /// Tells the list which blocks the new parse changed (`changed_blocks`
    /// of the last parse's and the new): the heights of the others stay
    /// measured, and the scroll stays where it was.
    fn apply_change(&mut self, (range, count): (Range<usize>, usize)) {
        if range.is_empty() && count == 0 {
            return;
        }
        if count == range.len() {
            // Blocks changed in place: measured again where they are.
            self.list.remeasure_items(range);
            return;
        }
        let top = self.list.logical_scroll_top();
        self.list.splice(range.clone(), count);
        // A splice over the top block puts the view at the range's start;
        // a block typed into at the top keeps its place instead.
        if range.contains(&top.item_ix) && count > 0 {
            self.list.scroll_to(ListOffset {
                item_ix: top.item_ix.min(range.start + count - 1),
                offset_in_item: top.offset_in_item,
            });
        }
    }

    /// The workspace's settings (its `.fleet/settings.json` over the user's).
    fn settings<'a>(&self, cx: &'a App) -> &'a Settings {
        match &self.root {
            Some(root) => crate::settings::for_root(cx, root),
            None => &cx.global::<AppSettings>().settings,
        }
    }

    fn base_dir(&self, cx: &App) -> Option<PathBuf> {
        self.document
            .read(cx)
            .path
            .as_ref()
            .and_then(|p| p.parent())
            .map(Path::to_path_buf)
    }

    /// Follows the editor: its caret's line when it moved (and the setting
    /// is on), else its top line when it scrolled.
    fn follow(&mut self, editor: &Entity<EditorView>, cx: &mut Context<Self>) {
        let (caret, top) = editor.update(cx, |e, cx| (e.cursor_position(cx).row, e.top_row()));
        // A heading a link went to holds the preview until the caret leaves
        // its line (the editor centring it would move it off).
        self.anchored = self.anchored.filter(|line| *line == caret);
        if self.anchored.is_some() {
            self.followed = (caret, top);
            return;
        }
        let by_caret = self
            .settings(cx)
            .markdown_preview_scroll_on_editor_selection();
        // The editor notifies on every blink of its caret: the preview is
        // drawn again only when it moved.
        let moved = if caret != self.followed.0 && by_caret {
            self.scroll_to_line(caret, true)
        } else if top != self.followed.1 {
            self.scroll_to_line(top, false)
        } else {
            false
        };
        self.followed = (caret, top);
        if moved {
            cx.notify();
        }
    }

    /// A link's `#anchor` in this file: its heading's `line` at the top,
    /// held there while the caret stays on it.
    pub fn show_anchor(&mut self, line: usize, cx: &mut Context<Self>) {
        // Done once the blocks are laid out (a preview just made has not
        // been), in place of the editor's top row a new preview starts at.
        self.anchored = Some(line);
        self.start = Some(line);
        cx.notify();
    }

    /// Scrolls so source `line`'s block is at the top, or, with `reveal`,
    /// into view only if it is out of it (a third of the way down). A block
    /// never laid out is gone to first and placed once measured. Whether the
    /// view moved.
    pub fn scroll_to_line(&mut self, line: usize, reveal: bool) -> bool {
        let Some((ix, fraction)) = self.parsed.block_at_line(line) else {
            return false;
        };
        if reveal {
            let view = self.list.viewport_bounds();
            // Measured, and placed from the top of the view: where it shows.
            if let Some(b) = self.list.bounds_for_item(ix) {
                let y = b.top() - view.top() + self.offset_in(ix, fraction, b.size.height);
                if y >= px(0.) && y < view.size.height * 0.9 {
                    return false;
                }
            }
        }
        self.goal = Some(Goal {
            ix,
            fraction,
            reveal,
        });
        self.reach_goal();
        true
    }

    /// How far into block `ix`, `height` tall, its `fraction` is: past the
    /// gap above it (the page's top padding for the first block, except at
    /// its very top).
    fn offset_in(&self, ix: usize, fraction: f32, height: Pixels) -> Pixels {
        let (gap, pad) = self.spacing;
        let lead = match ix {
            0 if fraction == 0. => return px(0.),
            0 => pad,
            _ => gap,
        };
        lead + (height - lead).max(px(0.)) * fraction
    }

    /// Scrolls to the goal: at once when its block's height is known, else
    /// to the block's top until the next frame has measured it. Whether it
    /// is reached.
    fn reach_goal(&mut self) -> bool {
        let Some(goal) = self.goal else {
            return true;
        };
        self.list.scroll_to(ListOffset {
            item_ix: goal.ix,
            offset_in_item: px(0.),
        });
        let Some(b) = self.list.bounds_for_item(goal.ix) else {
            return false;
        };
        self.goal = None;
        let offset = self.offset_in(goal.ix, goal.fraction, b.size.height);
        self.list.scroll_to(ListOffset {
            item_ix: goal.ix,
            offset_in_item: offset,
        });
        if goal.reveal {
            self.list
                .scroll_by(-self.list.viewport_bounds().size.height / 3.);
        }
        true
    }

    fn open_link(&mut self, dest: &str, cx: &mut Context<Self>) {
        match link_target(dest, self.base_dir(cx).as_deref()) {
            Some(LinkTarget::Anchor(anchor)) => {
                if let Some(line) = self.parsed.anchor_line(&anchor) {
                    if self.scroll_to_line(line, false) {
                        cx.notify();
                    }
                }
            }
            Some(LinkTarget::Url(url)) if openable_url(&url) => cx.open_url(&url),
            Some(LinkTarget::Url(_)) => {}
            Some(LinkTarget::File(path, anchor)) if path.is_file() => {
                cx.emit(PreviewEvent::OpenFile(path, anchor))
            }
            Some(LinkTarget::File(..)) | None => {}
        }
    }
}

/// The highlights of every code block in `blocks` the highlighter has a
/// grammar for, at any depth: from `cache` when the block was there before,
/// else highlighted now. Only the code still in the document is kept.
fn highlight_code(blocks: &[Block], cache: &CodeSpans, highlighter: &mut Highlighter) -> CodeSpans {
    let mut code = Vec::new();
    collect_code(blocks, &mut code);
    code.into_iter()
        .map(|key| {
            let spans = cache
                .get(&key)
                .cloned()
                .unwrap_or_else(|| Arc::new(highlighter.highlight(key.0, key.1.as_bytes())));
            (key, spans)
        })
        .collect()
}

/// The (language, tab-expanded text) of every code block the highlighter
/// has a grammar for, at any depth.
fn collect_code(blocks: &[Block], out: &mut Vec<(Language, String)>) {
    for b in blocks {
        match &b.kind {
            Kind::Code { info, text } => {
                if let Some(lang) = fence_language(info) {
                    out.push((lang, expand_tabs(text)));
                }
            }
            Kind::Quote(inner) => collect_code(inner, out),
            Kind::List { items, .. } => {
                for item in items {
                    collect_code(&item.blocks, out);
                }
            }
            _ => {}
        }
    }
}

impl Render for MarkdownPreview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let (code_size, code_line) = m.editor_text(self.settings(cx));
        let tui = (Skin::current(cx) == Skin::Tui).then(|| Cell::current(cx));
        let (pad_x, pad_y, font_size, line) = match tui {
            Some(cell) => (px(cell.w), px(0.), px(cell.font_size), px(cell.h)),
            None => (
                px(m.md_padding_x),
                px(m.md_padding_y),
                px(m.md_font_size),
                px(m.md_line_height),
            ),
        };
        let gap = match tui {
            Some(cell) => px(cell.h),
            None => px(m.md_block_gap),
        };
        self.spacing = (gap, pad_y);
        // Heights measured at another zoom, font or skin are measured again.
        let measure = (m.zoom, f32::from(font_size), tui.is_some());
        if self.measured_at.is_some_and(|at| at != measure) {
            self.list.remeasure();
        }
        self.measured_at = Some(measure);
        if !self.parsed.blocks.is_empty() {
            // A new preview starts at the editor's top row (or the heading
            // a link named).
            if let Some(top) = self.start.take() {
                self.scroll_to_line(top, false);
            }
            // A block not laid out yet is measured this frame: placed on
            // the next.
            if !self.reach_goal() {
                let entity = cx.entity();
                window.on_next_frame(move |_, cx| entity.update(cx, |_, cx| cx.notify()));
            }
        }
        // The tui skin scrolls by whole rows (its rule 6).
        if let Some(cell) = tui {
            let top = self.list.logical_scroll_top();
            let y = f32::from(top.offset_in_item);
            let snapped = (y / cell.h).round() * cell.h;
            if snapped != y {
                self.list.scroll_to(ListOffset {
                    offset_in_item: px(snapped),
                    ..top
                });
            }
        }
        let frame = Rc::new(Frame {
            stroke: tui.map_or(1., |_| skin::stroke(window, &m)),
            hair: crate::theme::device_line(window, m.zoom),
            theme,
            m,
            tui,
            code_size,
            code_line,
            base: self.base_dir(cx),
            root: self.root.clone(),
        });
        let parsed = self.parsed.clone();
        let spans = self.code_spans.clone();
        let image_sizes = self.image_sizes.clone();
        let entity = cx.entity().downgrade();
        let count = parsed.blocks.len();
        let text_color = frame.theme.text_primary;
        let font = match tui {
            Some(_) => frame.theme.mono_font.clone(),
            None => frame.theme.ui_font.clone(),
        };
        let blocks = list(self.list.clone(), move |ix, _, _| {
            let painter = Painter {
                theme: &frame.theme,
                m: frame.m,
                tui: frame.tui,
                code_size: frame.code_size,
                code_line: frame.code_line,
                stroke: frame.stroke,
                hair: frame.hair,
                image_sizes: &image_sizes,
                spans: &spans,
                base: frame.base.clone(),
                root: frame.root.clone(),
                entity: entity.clone(),
                block: ix as u64,
                ids: StdCell::new(0),
            };
            // The page's padding and the gaps between blocks are the items'.
            div()
                .px(pad_x)
                .pt(if ix == 0 { pad_y } else { gap })
                .when(ix + 1 == count, |d| d.pb(pad_y))
                .child(painter.block(&parsed.blocks[ix], 0, text_color))
                .into_any_element()
        })
        .size_full();
        // Fleet's list keys scroll it while it has the focus: a click gives
        // it the focus, as the Only layout does (the sweep: focus never
        // entered, nothing moved it).
        let state = self.list.clone();
        let step = f32::from(line);
        let focus = self.focus_handle.clone();
        div()
            .id("markdown-preview")
            .key_context(crate::list::CONTEXT)
            .track_focus(&self.focus_handle)
            .on_mouse_down(gpui::MouseButton::Left, move |_, window, cx| {
                focus.focus(window, cx);
            })
            .map(|d| {
                crate::list::scroll_keys(d, None, move |mv, window, _| {
                    use crate::list::Move;
                    let page = f32::from(state.viewport_bounds().size.height);
                    match mv {
                        Move::Up => state.scroll_by(px(-step)),
                        Move::Down => state.scroll_by(px(step)),
                        Move::PageUp => state.scroll_by(px(-(page - step).max(step))),
                        Move::PageDown => state.scroll_by(px((page - step).max(step))),
                        Move::Home => state.scroll_to(ListOffset::default()),
                        Move::End => state.scroll_to_end(),
                    }
                    window.refresh();
                })
            })
            .size_full()
            .font_family(font)
            .text_size(font_size)
            .line_height(line)
            .text_color(text_color)
            .child(blocks)
    }
}

/// What a frame's blocks are painted with, shared by the list's items.
struct Frame {
    theme: Theme,
    m: Metrics,
    tui: Option<Cell>,
    code_size: f32,
    code_line: f32,
    stroke: f32,
    hair: Pixels,
    base: Option<PathBuf>,
    root: Option<PathBuf>,
}

/// What every block is painted with.
struct Painter<'a> {
    theme: &'a Theme,
    m: Metrics,
    /// The tui skin's cell, when it is on.
    tui: Option<Cell>,
    code_size: f32,
    code_line: f32,
    /// The tui skin's line width.
    stroke: f32,
    /// A 1 px line at the zoom, on whole device pixels.
    hair: Pixels,
    image_sizes: &'a ImageSizes,
    spans: &'a CodeSpans,
    base: Option<PathBuf>,
    root: Option<PathBuf>,
    entity: WeakEntity<MarkdownPreview>,
    /// The block being painted, and a count of the ids given in it: an
    /// element's id is unique in the page.
    block: u64,
    ids: StdCell<u64>,
}

/// How a text is set before its runs' own styles.
#[derive(Clone, Copy)]
struct Base {
    color: Hsla,
    weight: FontWeight,
    italic: bool,
    mono: bool,
    underline: bool,
}

impl Base {
    fn of(color: Hsla) -> Base {
        Base {
            color,
            weight: FontWeight::NORMAL,
            italic: false,
            mono: false,
            underline: false,
        }
    }
}

impl Painter<'_> {
    fn id(&self, name: &'static str) -> ElementId {
        let n = self.ids.get();
        self.ids.set(n + 1);
        ElementId::NamedInteger(name.into(), self.block << 24 | n)
    }

    fn font(&self, mono: bool, weight: FontWeight, italic: bool) -> Font {
        Font {
            family: if mono || self.tui.is_some() {
                self.theme.mono_font.clone()
            } else {
                self.theme.ui_font.clone()
            },
            features: FontFeatures::default(),
            fallbacks: None,
            weight,
            style: if italic {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        }
    }

    /// Styled text, its links clickable.
    fn text(&self, t: &Text, base: Base) -> AnyElement {
        let theme = self.theme;
        let mut runs = Vec::with_capacity(t.runs.len());
        let mut links: Vec<(Range<usize>, String)> = Vec::new();
        for run in &t.runs {
            let s = &run.style;
            let color = if s.link.is_some() {
                theme.link
            } else if s.html {
                theme.text_tertiary
            } else {
                base.color
            };
            let weight = if s.strong {
                FontWeight::BOLD
            } else {
                base.weight
            };
            runs.push(TextRun {
                len: run.range.len(),
                font: self.font(
                    base.mono || s.code || s.html,
                    weight,
                    base.italic || s.emphasis,
                ),
                color,
                background_color: s.code.then_some(theme.background_primary),
                underline: (s.link.is_some() || base.underline).then_some(UnderlineStyle {
                    thickness: self.hair,
                    color: Some(color),
                    wavy: false,
                }),
                strikethrough: s.strike.then_some(StrikethroughStyle {
                    thickness: self.hair,
                    color: Some(color),
                }),
            });
            if let Some(dest) = &s.link {
                match links.last_mut() {
                    Some((r, d)) if d == dest && r.end == run.range.start => r.end = run.range.end,
                    _ => links.push((run.range.clone(), dest.clone())),
                }
            }
        }
        let styled = StyledText::new(SharedString::from(t.text.clone())).with_runs(runs);
        if links.is_empty() {
            return styled.into_any_element();
        }
        let (ranges, dests): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let entity = self.entity.clone();
        InteractiveText::new(self.id("md-text"), styled)
            .on_click(ranges, move |ix, _, cx| {
                let dest = dests[ix].clone();
                entity.update(cx, |this, cx| this.open_link(&dest, cx)).ok();
            })
            .into_any_element()
    }

    fn block(&self, b: &Block, depth: usize, color: Hsla) -> AnyElement {
        let theme = self.theme;
        let m = &self.m;
        match &b.kind {
            Kind::Heading { level, text, .. } => {
                let mut base = Base::of(color);
                base.weight = FontWeight::SEMIBOLD;
                if let Some(_cell) = self.tui {
                    base.weight = FontWeight::BOLD;
                    base.underline = *level <= 2;
                    return div().child(self.text(text, base)).into_any_element();
                }
                let size = match level {
                    1 => m.md_h1,
                    2 => m.md_h2,
                    3 => m.md_h3,
                    4 => m.md_h4,
                    5 => m.md_h5,
                    _ => m.md_h6,
                };
                if *level == 6 {
                    base.color = theme.text_secondary;
                }
                div()
                    .text_size(px(size))
                    .line_height(px((size * 1.25).round()))
                    .when(*level <= 2, |d| {
                        d.pb(px(m.md_block_gap / 2.))
                            .border_b(self.hair)
                            .border_color(theme.separator)
                    })
                    .child(self.text(text, base))
                    .into_any_element()
            }
            Kind::Paragraph(inlines) => self.paragraph(inlines, color),
            Kind::Code { info, text } => self.code(info, text),
            Kind::Quote(inner) => {
                let inner_color = theme.text_secondary;
                let body = div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(self.gap())
                    .children(inner.iter().map(|b| self.block(b, depth, inner_color)));
                match self.tui {
                    Some(cell) => div()
                        .flex()
                        .child(self.vline(cell, theme.border))
                        .child(div().w(px(cell.w)).flex_shrink_0())
                        .child(body)
                        .into_any_element(),
                    None => div()
                        .flex()
                        .child(
                            div()
                                .w(px(m.md_quote_bar))
                                .flex_shrink_0()
                                .rounded(px(m.md_quote_bar / 2.))
                                .bg(theme.border),
                        )
                        .child(div().w(px(m.md_quote_gap)).flex_shrink_0())
                        .child(body)
                        .into_any_element(),
                }
            }
            Kind::List {
                start,
                tight,
                items,
            } => {
                // A tight list's items, and the blocks in each, sit close.
                let gap = if *tight {
                    match self.tui {
                        Some(_) => px(0.),
                        None => px(m.md_item_gap),
                    }
                } else {
                    self.gap()
                };
                div()
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .children(
                        items
                            .iter()
                            .enumerate()
                            .map(|(ix, item)| self.item(item, *start, ix, depth, color, gap)),
                    )
                    .into_any_element()
            }
            Kind::Table { align, head, rows } => self.table(align, head, rows, color),
            Kind::Rule => match self.tui {
                Some(cell) => self.hline(cell, theme.separator).into_any_element(),
                // As wide as the page, and kept from shrinking to nothing in
                // a page taller than the view (it has no content to hold it).
                None => div()
                    .w_full()
                    .flex_shrink_0()
                    .h(self.hair)
                    .my(px(m.md_block_gap / 2.))
                    .bg(theme.separator)
                    .into_any_element(),
            },
            Kind::Html(html) => {
                let mut base = Base::of(theme.text_tertiary);
                base.mono = true;
                div()
                    .when(self.tui.is_none(), |d| {
                        d.text_size(px(self.code_size))
                            .line_height(px(self.code_line))
                    })
                    .child(self.text(&Text::plain(html), base))
                    .into_any_element()
            }
        }
    }

    /// The gap between blocks: a row on the grid.
    fn gap(&self) -> Pixels {
        match self.tui {
            Some(cell) => px(cell.h),
            None => px(self.m.md_block_gap),
        }
    }

    fn paragraph(&self, inlines: &[Inline], color: Hsla) -> AnyElement {
        let only_images = inlines.iter().all(|i| match i {
            Inline::Image(_) => true,
            Inline::Text(t) => t.text.trim().is_empty(),
        });
        let m_item_gap = self.m.md_item_gap;
        if only_images {
            // A row of images (badges), wrapping.
            return div()
                .flex()
                .flex_wrap()
                .items_start()
                .gap(px(m_item_gap))
                .children(inlines.iter().filter_map(|i| match i {
                    Inline::Image(img) => Some(self.image(img)),
                    Inline::Text(_) => None,
                }))
                .into_any_element();
        }
        div()
            .flex()
            .flex_col()
            .children(inlines.iter().map(|i| match i {
                Inline::Text(t) => self.text(t, Base::of(color)),
                Inline::Image(img) => self.image(img),
            }))
            .into_any_element()
    }

    fn image(&self, image: &Image) -> AnyElement {
        let theme = self.theme;
        let alt = if image.alt.is_empty() {
            image.src.clone()
        } else {
            image.alt.clone()
        };
        let placeholder = {
            let tui = self.tui.is_some();
            let (text, border, pad, hair) = (
                theme.text_secondary,
                theme.border,
                self.m.md_item_gap,
                self.hair,
            );
            let label = if tui {
                format!("⊡ {alt}")
            } else {
                alt.clone()
            };
            // As wide as its words, not the page.
            move || {
                div()
                    .flex()
                    .child(
                        div()
                            .when(!tui, |d| {
                                d.px(px(pad * 2.)).border(hair).border_color(border)
                            })
                            .text_color(text)
                            .child(label.clone()),
                    )
                    .into_any_element()
            }
        };
        let path = image_path(&image.src, self.base.as_deref())
            .and_then(|p| allowed_image(&p, self.root.as_deref()));
        let element = match (path, self.tui) {
            // Its pixels are CSS pixels, scaled by the zoom as the text is.
            (Some(path), None) => img(path.clone())
                .map(|i| match self.image_size(&path) {
                    Some((w, h)) => i.w(px(w * self.m.zoom)).h(px(h * self.m.zoom)),
                    None => i,
                })
                .max_w_full()
                .object_fit(ObjectFit::ScaleDown)
                .with_fallback(placeholder)
                .into_any_element(),
            _ => placeholder(),
        };
        match &image.link {
            Some(dest) => {
                let entity = self.entity.clone();
                let dest = dest.clone();
                div()
                    .id(self.id("md-image"))
                    .cursor_pointer()
                    .child(element)
                    .on_click(move |_: &ClickEvent, _, cx| {
                        entity.update(cx, |this, cx| this.open_link(&dest, cx)).ok();
                    })
                    .into_any_element()
            }
            None => element,
        }
    }

    /// An image file's pixel size, from its header (cached).
    fn image_size(&self, path: &Path) -> Option<(f32, f32)> {
        *self
            .image_sizes
            .borrow_mut()
            .entry(path.to_path_buf())
            .or_insert_with(|| {
                imagesize::size(path)
                    .ok()
                    .filter(|s| s.width > 0 && s.height > 0)
                    .map(|s| (s.width as f32, s.height as f32))
            })
    }

    fn code(&self, info: &str, text: &str) -> AnyElement {
        let theme = self.theme;
        let text = expand_tabs(text);
        let spans = fence_language(info).and_then(|l| self.spans.get(&(l, text.clone())));
        // Runs over the text: the highlight's colours, the editor's text elsewhere.
        let mut runs = Vec::new();
        let mut at = 0;
        let plain = |len: usize| TextRun {
            len,
            font: self.font(true, FontWeight::NORMAL, false),
            color: theme.editor_text,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        if let Some(spans) = spans {
            for span in spans.iter() {
                if span.range.start < at || span.range.end > text.len() {
                    continue;
                }
                if span.range.start > at {
                    runs.push(plain(span.range.start - at));
                }
                let syntax = theme.syntax(span.attribute);
                runs.push(TextRun {
                    len: span.range.len(),
                    font: self.font(
                        true,
                        syntax.map_or(FontWeight::NORMAL, |s| s.weight),
                        syntax.is_some_and(|s| s.italic),
                    ),
                    color: syntax.and_then(|s| s.color).unwrap_or(theme.editor_text),
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                });
                at = span.range.end;
            }
        }
        if at < text.len() {
            runs.push(plain(text.len() - at));
        }
        let styled = if text.is_empty() {
            StyledText::new(" ")
        } else {
            StyledText::new(SharedString::from(text)).with_runs(runs)
        };
        let scroller = div()
            .id(self.id("md-code"))
            .overflow_x_scroll()
            .whitespace_nowrap()
            .child(styled);
        match self.tui {
            Some(cell) => div()
                .bg(theme.background_primary)
                .px(px(cell.w))
                .child(scroller)
                .into_any_element(),
            None => div()
                .bg(theme.background_primary)
                .rounded(px(self.m.md_code_radius))
                .p(px(self.m.md_code_padding))
                .text_size(px(self.code_size))
                .line_height(px(self.code_line))
                .child(scroller)
                .into_any_element(),
        }
    }

    fn item(
        &self,
        item: &Item,
        start: Option<u64>,
        ix: usize,
        depth: usize,
        color: Hsla,
        gap: Pixels,
    ) -> AnyElement {
        let theme = self.theme;
        let m = &self.m;
        let marker: AnyElement = match (item.task, self.tui) {
            (Some(done), Some(_)) => div()
                .text_color(theme.text_secondary)
                .child(skin::checkbox(done))
                .into_any_element(),
            (Some(done), None) => div()
                .h(px(m.md_line_height))
                .flex()
                .items_center()
                .child(
                    div()
                        .size(px(m.md_task_box))
                        .rounded(px(3. * m.zoom))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(m.md_task_box - 2.))
                        .line_height(px(m.md_task_box))
                        .when(done, |d| {
                            d.bg(theme.checkbox_on_bg)
                                .text_color(theme.checkbox_icon)
                                .child("✓")
                        })
                        .when(!done, |d| {
                            d.bg(theme.checkbox_off_bg)
                                .border(self.hair)
                                .border_color(theme.checkbox_off_border)
                        }),
                )
                .into_any_element(),
            (None, _) => {
                let label = match start {
                    Some(n) => format!("{}.", n + ix as u64),
                    None => match depth {
                        0 => "•",
                        1 => "◦",
                        _ => "▪",
                    }
                    .to_string(),
                };
                div()
                    .text_color(theme.text_secondary)
                    .child(label)
                    .into_any_element()
            }
        };
        let indent = match self.tui {
            Some(cell) => {
                // Whole cells: the marker's own width and a space.
                let chars = match (item.task, start) {
                    (Some(_), _) => 3,
                    (None, Some(n)) => format!("{}.", n + ix as u64).chars().count(),
                    (None, None) => 1,
                };
                px(cell.w * (chars.max(2) + 1) as f32)
            }
            None => px(m.md_list_indent),
        };
        div()
            .flex()
            .child(div().w(indent).flex_shrink_0().child(marker))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(gap)
                    .children(item.blocks.iter().map(|b| self.block(b, depth + 1, color))),
            )
            .into_any_element()
    }

    fn table(&self, align: &[Align], head: &[Text], rows: &[Vec<Text>], color: Hsla) -> AnyElement {
        let theme = self.theme;
        let m = &self.m;
        let cols = align.len().max(head.len());
        // Column widths from the longest cell, in chars: exact on the grid,
        // an average advance for the UI font.
        let chars: Vec<usize> = (0..cols)
            .map(|c| {
                std::iter::once(head.get(c))
                    .chain(rows.iter().map(|r| r.get(c)))
                    .flatten()
                    .map(|t| t.text.chars().count())
                    .max()
                    .unwrap_or(0)
                    .max(1)
            })
            .collect();
        let width = |c: usize| match self.tui {
            Some(cell) => px(cell.w * (chars[c] + 2) as f32),
            None => px(chars[c] as f32 * m.md_font_size * 0.72 + 2. * m.md_cell_padding_x),
        };
        let row = |cells: &[Text], header: bool| {
            div().flex().children((0..cols).map(|c| {
                let mut base = Base::of(color);
                if header {
                    base.weight = FontWeight::SEMIBOLD;
                    if self.tui.is_some() {
                        base.weight = FontWeight::BOLD;
                    }
                }
                let cell_text = cells.get(c).cloned().unwrap_or_default();
                let d = div()
                    .w(width(c))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .whitespace_nowrap();
                let d = match align.get(c) {
                    Some(Align::Center) => d.text_center(),
                    Some(Align::Right) => d.text_right(),
                    _ => d,
                };
                let d = match self.tui {
                    Some(cell) => d.px(px(cell.w)),
                    None => d
                        .px(px(m.md_cell_padding_x))
                        .py(px(m.md_cell_padding_y))
                        .when(c > 0, |d| d.border_l(self.hair).border_color(theme.border)),
                };
                d.child(self.text(&cell_text, base))
            }))
        };
        let body = match self.tui {
            Some(cell) => div()
                .flex()
                .flex_col()
                .child(row(head, true))
                .child(self.hline(cell, theme.border))
                .children(rows.iter().map(|r| row(r, false))),
            None => div()
                .flex()
                .flex_col()
                .border(self.hair)
                .border_color(theme.border)
                .rounded(px(m.md_code_radius))
                .child(row(head, true).bg(theme.background_primary))
                .children(
                    rows.iter()
                        .map(|r| row(r, false).border_t(self.hair).border_color(theme.border)),
                ),
        };
        div()
            .id(self.id("md-table"))
            .overflow_x_scroll()
            .child(div().flex().child(body))
            .into_any_element()
    }

    /// A row with a line through its cells' centres, as wide as the text
    /// (the tui skin's `─`, painted).
    fn hline(&self, cell: Cell, color: Hsla) -> impl IntoElement {
        let m = self.m;
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                let t = skin::stroke(window, &m);
                let y = skin::snap(window, f32::from(bounds.origin.y) + cell.h / 2.) - t / 2.;
                let x = skin::snap(window, f32::from(bounds.origin.x));
                let cols = Cell::fit(bounds.size.width, cell.w);
                let w = skin::snap(window, cols as f32 * cell.w);
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(x), px(y)), size(px(w), px(t))),
                    color,
                ));
            },
        )
        .w_full()
        .h(px(cell.h))
    }

    /// A column one cell wide with a line down its centre (`│`, painted).
    fn vline(&self, cell: Cell, color: Hsla) -> impl IntoElement {
        let t = self.stroke;
        canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, _, window, _| {
                let x = skin::snap(window, f32::from(bounds.origin.x) + cell.w / 2.) - t / 2.;
                let y = f32::from(bounds.origin.y);
                window.paint_quad(gpui::fill(
                    Bounds::new(point(px(x), px(y)), size(px(t), bounds.size.height)),
                    color,
                ));
            },
        )
        .w(px(cell.w))
        .flex_shrink_0()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn links_go_where_they_say() {
        let base = Path::new("/w/docs");
        assert_eq!(
            link_target("#a-b", Some(base)),
            Some(LinkTarget::Anchor("a-b".into()))
        );
        assert_eq!(
            link_target("https://x.org/p", Some(base)),
            Some(LinkTarget::Url("https://x.org/p".into()))
        );
        assert_eq!(
            link_target("mailto:a@b.c", None),
            Some(LinkTarget::Url("mailto:a@b.c".into()))
        );
        assert_eq!(
            link_target("www.x.org", None),
            Some(LinkTarget::Url("https://www.x.org".into()))
        );
        assert_eq!(
            link_target("roadmap.md#m3", Some(base)),
            Some(LinkTarget::File(
                PathBuf::from("/w/docs/roadmap.md"),
                Some("m3".into())
            ))
        );
        assert_eq!(
            link_target("guide.md?x=1#second-part", Some(base)),
            Some(LinkTarget::File(
                PathBuf::from("/w/docs/guide.md"),
                Some("second-part".into())
            ))
        );
        assert_eq!(
            link_target("guide.md#", Some(base)),
            Some(LinkTarget::File(PathBuf::from("/w/docs/guide.md"), None))
        );
        assert_eq!(
            link_target("file:///tmp/a.md#%C3%BCber", None),
            Some(LinkTarget::File(
                PathBuf::from("/tmp/a.md"),
                Some("%C3%BCber".into())
            ))
        );
        assert_eq!(
            link_target("../CLAUDE%20x.md", Some(base)),
            Some(LinkTarget::File(PathBuf::from("/w/CLAUDE x.md"), None))
        );
        assert_eq!(
            link_target("/abs/f.rs", Some(base)),
            Some(LinkTarget::File(PathBuf::from("/abs/f.rs"), None))
        );
        assert_eq!(
            link_target("file:///tmp/a.md", None),
            Some(LinkTarget::File(PathBuf::from("/tmp/a.md"), None))
        );
        // A Windows drive is a path, not a scheme.
        assert!(matches!(
            link_target("C:/x.md", None),
            Some(LinkTarget::File(..))
        ));
        assert_eq!(link_target("", None), None);
        assert_eq!(image_path("https://x/y.png", Some(base)), None);
        assert_eq!(
            image_path("img/a.png", Some(base)),
            Some(PathBuf::from("/w/docs/img/a.png"))
        );
        assert!(openable_url("https://x.org") && openable_url("MAILTO:a@b.c"));
        assert!(!openable_url("javascript:alert(1)") && !openable_url("smb://h/s"));
    }

    #[test]
    fn images_only_from_inside_the_workspace() {
        let dir = std::env::temp_dir().join(format!("weep-md-img-{}", std::process::id()));
        let root = dir.join("ws");
        std::fs::create_dir_all(root.join("img")).unwrap();
        for f in ["ws/img/a.png", "ws/img/b.svg", "out.png"] {
            std::fs::write(dir.join(f), b"x").unwrap();
        }
        let r = Some(root.as_path());
        assert!(allowed_image(&root.join("img/a.png"), r).is_some());
        assert!(allowed_image(&root.join("img/../img/a.png"), r).is_some());
        assert!(allowed_image(&root.join("img/b.svg"), r).is_none());
        assert!(allowed_image(&root.join("../out.png"), r).is_none());
        assert!(allowed_image(&dir.join("out.png"), r).is_none());
        assert!(allowed_image(&root.join("img/missing.png"), r).is_none());
        assert!(allowed_image(&root.join("img/a.png"), None).is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fences_and_tabs() {
        assert_eq!(fence_language("Rust"), Some(Language::Rust));
        assert_eq!(fence_language("rs"), Some(Language::Rust));
        assert_eq!(fence_language("json5"), Some(Language::Json));
        assert_eq!(fence_language("md"), Some(Language::Markdown));
        assert_eq!(fence_language("ts"), Some(Language::TypeScript));
        assert_eq!(fence_language("typescript"), Some(Language::TypeScript));
        assert_eq!(fence_language("tsx"), Some(Language::Tsx));
        assert_eq!(fence_language("js"), Some(Language::JavaScript));
        assert_eq!(fence_language("javascript"), Some(Language::JavaScript));
        assert_eq!(fence_language("toml"), Some(Language::Toml));
        assert_eq!(fence_language("python"), None);
        assert_eq!(expand_tabs("\ta\tb\n\tc"), "    a   b\n    c");
    }
}
