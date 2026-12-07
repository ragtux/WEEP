//! M12: Fleet's Symbols tool (`new-symbols-tree-tool` and
//! `jump-to-symbols-tree-tool`, "Opens the Symbols in File tool"; named
//! "Symbols" in its chooser and tab; the IDEs' Structure tool): the outline
//! of the file in the active editor as a tree. What Fleet 1.48 does was
//! seen headless (`docs/fleet-probe.md`, "The Symbols tool"): every node
//! open, the caret's node selected as the caret moves, a click or Up and
//! Down putting the caret at the start of the symbol's name with the focus
//! staying in the tool, Left going out without moving the caret, Enter
//! opening or closing the node and giving the editor the focus.
//!
//! - The rows are the document's (`Document::outline_symbols`, which
//!   `show-file-symbols` lists too): of tree-sitter's symbols those Fleet's
//!   tool shows, per language (`weep_syntax::symbols`, seen in Fleet per
//!   construct), as the last parse found them, moved through the edits
//!   since, so typing never waits for the tool. Smart Mode's
//!   `documentSymbol` is not asked, as the popup does not ask it either,
//!   so the two never disagree.
//! - It follows the active editor (`Workspace::render` hands it over, as it
//!   does the find bar's), and redraws when the editor or its document
//!   changes the caret, the text or the parse.
//! - The caret's node is the innermost one holding it, or between two
//!   members the one that comes next, as Fleet's tool selects
//!   (`weep_syntax::outline::Outline::at`); it is selected, its
//!   ancestors opened and its row scrolled into view whenever the caret
//!   moves to another node. Up and Down, Home and End move the selection;
//!   Right opens or goes in, Left closes or goes out (the tree's logic is
//!   `weep_syntax::outline`, tested there).
//! - A click selects the row and puts the caret at the symbol, the focus
//!   staying in the tool; Enter also opens or closes it and gives the
//!   editor the focus; a double click or the chevron opens or closes a
//!   node. What is closed is kept per file by the nodes' keys, across
//!   reparses.
//! - With no editor, a file of no grammar, or one with nothing the walkers
//!   name, Fleet's empty tool (the first two in Fleet's words).
//! - Source order only: no probe report shows the IDEs' Structure sorting
//!   by name in its common form, and Fleet's tool has no sorting.
//!
//! Rows are the file tree's pieces (`tree_*` metrics) laid as Fleet's
//! Symbols rows are: a chevron box on every row (empty on a leaf), the
//! kind's badge (`badge`, Fleet's lettered discs, as in the popup) in another, the
//! popup's signature as the text, 24 px in for the first level and 16
//! for each one after (`symbols_tree_indent`, `symbols_tree_indent_deeper`,
//! measured). The tui skin
//! draws the hierarchy tool's rows: `▾`/`▸`, the kind's glyph
//! (`list_popup::icon_glyph`, as Goto's tui rows), the signature.

use crate::actions::{PopupConfirm, PopupDown, PopupLeft, PopupRight, PopupUp};
use crate::assets::icon;
use crate::editor::EditorView;
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::rust_tools::ToolShell;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, EntityId, FocusHandle,
    Focusable, FontWeight, Hsla, KeyBinding, Render, ScrollHandle, SharedString, Subscription,
    WeakEntity, Window,
};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use weep_syntax::outline::{Key, Move, Outline, Row};
use weep_syntax::{BadgeColor, BadgeShape, Symbol, SymbolKind};

gpui::actions!(structure_tool, [StructureHome, StructureEnd]);

/// The tree's indent per level in the tui skin, in cells (the hierarchy's).
const TUI_INDENT: usize = 2;

/// The key context the tool's keys are bound in.
const CONTEXT: &str = "SymbolsTreeTool";

/// What was last read off the editor: the document, the version of the
/// text and of the analysis shown, and the caret's byte.
type Seen = (EntityId, (u64, u64), usize);

pub struct StructureTool {
    shell: ToolShell,
    editor: Option<WeakEntity<EditorView>>,
    _subscriptions: Vec<Subscription>,
    seen: Option<Seen>,
    /// The followed document's path (`None` for an untitled one).
    path: Option<PathBuf>,
    /// Whether the followed document has a grammar.
    supported: bool,
    symbols: Vec<Symbol>,
    outline: Outline,
    /// What is closed, per file, by node key.
    collapsed: HashMap<Option<PathBuf>, HashSet<Key>>,
    /// The selected node, by key: it stays across a reparse.
    selected: Option<Key>,
    /// The node holding the caret when last read, by key.
    caret: Option<Key>,
    /// Siblings by name (`weep/symbols-tree/sort-alphabetically`).
    by_name: bool,
    /// The caret's node selected as the caret moves
    /// (`weep/symbols-tree/follow-caret`; on, as Fleet's tool).
    follow: bool,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    reveal: bool,
}

impl Focusable for StructureTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

/// Fleet's empty tool, its title the tool's name (seen).
fn empty(description: &'static str) -> EmptyState {
    EmptyState {
        icon: "expui/toolwindows/structure",
        glyph: "≡",
        title: "Symbols",
        description,
        button: None,
    }
}

/// No editor (Fleet's words, seen).
const NO_FILE: &str = "Open a file to see its symbols";
/// A file of no grammar (Fleet's words, seen on a `.txt` file).
const NOT_SUPPORTED: &str = "This file type is not supported";
/// A file with a grammar and nothing the walkers name (estimate: unseen).
const NO_SYMBOLS: &str = "No symbols in this file";

/// The key badge's fill: Fleet's palette `Purple_100`, which no theme key
/// reads (seen the same in the dark and light themes).
const BADGE_PURPLE: u32 = 0xA660D4;
/// The badge's letter: white in Fleet's dark and light themes alike (seen;
/// `text.bright` is black in the light one).
const BADGE_LETTER: u32 = 0xFFFFFF;

/// The badge a symbol row draws for `kind` in the 16 px icon box: Fleet's
/// Symbols tool's (`SymbolKind::badge`), shared by the tool, Goto's symbol
/// rows and `show-file-symbols` so the three agree. Drawn, not an expui
/// icon: gpui paints an SVG as a one-colour mask, so the expui `nodes/*`
/// discs with their letters came out as plain grey discs.
pub fn badge(kind: SymbolKind, m: &Metrics, theme: &Theme) -> gpui::Div {
    let b = kind.badge();
    let fill: Hsla = match b.color {
        BadgeColor::Red => theme.icon_red,
        BadgeColor::Yellow => theme.icon_yellow,
        BadgeColor::Blue => theme.icon_blue,
        BadgeColor::Green => theme.icon_green,
        BadgeColor::Purple => gpui::rgb(BADGE_PURPLE).into(),
    };
    // `{}`, `[ ]` and `<>` are the badge themselves, in its colour (seen:
    // no disc under them); `[ ]` is drawn without its space, which the
    // box has no room for.
    let glyph = b.shape == BadgeShape::Glyph;
    let letter = b.letter.map(|l| {
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .whitespace_nowrap()
            .font_family(theme.mono_font.clone())
            .line_height(px(m.icon_size))
            .map(|d| match glyph {
                true => d
                    .text_size(px(m.symbol_badge_glyph))
                    .font_weight(FontWeight::BOLD)
                    .text_color(fill)
                    .child(if l == "[ ]" { "[]" } else { l }),
                false => d
                    .text_size(px(m.symbol_badge_letter))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(gpui::rgb(BADGE_LETTER))
                    .child(l),
            })
    });
    let shape = match b.shape {
        BadgeShape::Disc => div()
            .size(px(m.symbol_badge_disc))
            .rounded_full()
            .bg(fill)
            .into_any_element(),
        BadgeShape::Square => div()
            .size(px(m.symbol_badge_square))
            .rounded(px(m.symbol_badge_square_radius))
            .bg(fill)
            .into_any_element(),
        BadgeShape::Diamond => icon("weep/badge-diamond", m.icon_size, fill).into_any_element(),
        BadgeShape::Glyph => div().into_any_element(),
    };
    div()
        .relative()
        .size(px(m.icon_size))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .child(shape)
        .children(letter)
}

/// The tool's keys (bound once, from the first tool made).
fn bind_keys(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some(CONTEXT);
    cx.bind_keys([
        KeyBinding::new("up", PopupUp, ctx),
        KeyBinding::new("down", PopupDown, ctx),
        KeyBinding::new("left", PopupLeft, ctx),
        KeyBinding::new("right", PopupRight, ctx),
        KeyBinding::new("home", StructureHome, ctx),
        KeyBinding::new("end", StructureEnd, ctx),
        KeyBinding::new("enter", PopupConfirm, ctx),
    ]);
}

impl StructureTool {
    pub fn new(cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        StructureTool {
            shell: ToolShell::new(cx),
            editor: None,
            _subscriptions: Vec::new(),
            seen: None,
            path: None,
            supported: false,
            symbols: Vec::new(),
            outline: Outline::default(),
            collapsed: HashMap::new(),
            selected: None,
            caret: None,
            by_name: false,
            follow: true,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: false,
        }
    }

    /// The focus, the tui grid and the tui scroll bars.
    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Follows `editor` (the workspace's active one, `None` without one).
    pub fn follow(&mut self, editor: Option<Entity<EditorView>>, cx: &mut Context<Self>) {
        let same = match (&self.editor, &editor) {
            (Some(old), Some(new)) => old.entity_id() == new.entity_id(),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self._subscriptions.clear();
        self.editor = editor.as_ref().map(Entity::downgrade);
        self.seen = None;
        self.caret = None;
        if let Some(editor) = editor {
            let document = editor.read(cx).document.clone();
            self._subscriptions = vec![
                cx.observe(&editor, |this, _, cx| this.refresh(cx)),
                cx.observe(&document, |this, _, cx| this.refresh(cx)),
            ];
        }
        self.refresh(cx);
        cx.notify();
    }

    /// Reads the editor again; redraws when the text, the parse or the
    /// caret's row changed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_ref().and_then(WeakEntity::upgrade) else {
            if self.seen.take().is_some() || !self.symbols.is_empty() {
                self.symbols.clear();
                self.outline = Outline::default();
                self.path = None;
                cx.notify();
            }
            return;
        };
        let caret = editor.update(cx, |e, cx| e.caret(cx));
        let document = editor.read(cx).document.clone();
        let version = document.read(cx).shown_key();
        let byte = {
            let buffer = &document.read(cx).buffer;
            buffer.char_to_byte(caret.min(buffer.len_chars()))
        };
        let seen = (document.entity_id(), version, byte);
        if self.seen == Some(seen) {
            return;
        }
        let text_changed = self.seen.is_none_or(|s| (s.0, s.1) != (seen.0, seen.1));
        self.seen = Some(seen);
        if text_changed {
            document.update(cx, |d, _| {
                self.path = d.path.clone();
                self.supported = d.language.is_some();
                self.symbols = d.outline_symbols().to_vec();
            });
            self.outline = Outline::new(&self.symbols);
            self.outline.by_name = self.by_name;
        }
        let caret = self.outline.at(&self.symbols, byte);
        let caret_key = caret.and_then(|ix| self.outline.key(ix).cloned());
        // The caret's node is known by key across an edit: only a move to
        // another node takes the selection.
        let moved = caret_key != self.caret;
        if self.follow && (moved || (text_changed && self.selected.is_none())) {
            if let Some(ix) = caret {
                let collapsed = self.collapsed.entry(self.path.clone()).or_default();
                self.outline.reveal(ix, collapsed);
                self.selected = caret_key.clone();
                self.reveal = true;
            }
        }
        self.caret = caret_key;
        cx.notify();
    }

    /// Siblings by name, or back to source order.
    pub fn toggle_by_name(&mut self, cx: &mut Context<Self>) {
        self.by_name = !self.by_name;
        self.outline.by_name = self.by_name;
        self.reveal = true;
        cx.notify();
    }

    /// Following the caret on or off; turned on, the caret's node is
    /// selected now.
    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.follow = !self.follow;
        if self.follow {
            self.caret = None;
            self.seen = None;
            self.refresh(cx);
        }
        cx.notify();
    }

    fn collapsed(&self) -> HashSet<Key> {
        self.collapsed.get(&self.path).cloned().unwrap_or_default()
    }

    fn rows(&self) -> Vec<Row> {
        self.outline.rows(&self.collapsed())
    }

    fn selected_node(&self) -> Option<usize> {
        self.selected.as_ref().and_then(|k| self.outline.find(k))
    }

    /// An arrow key. Fleet's tool moves the caret to the node a move
    /// selects (Up, Down, Home, End), not when Left goes out to the
    /// parent or Right in to a child (seen).
    fn step(&mut self, mv: Move, window: &mut Window, cx: &mut Context<Self>) {
        let selected = self.selected_node();
        let collapsed = self.collapsed.entry(self.path.clone()).or_default();
        if let Some(ix) = self.outline.step(selected, mv, collapsed) {
            self.selected = self.outline.key(ix).cloned();
            self.reveal = true;
            if matches!(mv, Move::Up | Move::Down | Move::Home | Move::End) {
                self.go(ix, false, window, cx);
            }
        }
        cx.notify();
    }

    fn toggle(&mut self, ix: usize, cx: &mut Context<Self>) {
        let collapsed = self.collapsed.entry(self.path.clone()).or_default();
        self.outline.toggle(ix, collapsed);
        cx.notify();
    }

    /// Puts the editor's caret at the start of node `ix`'s name (Fleet
    /// places it there, selecting nothing), giving the editor the focus
    /// when `focus` is set.
    fn go(&mut self, ix: usize, focus: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(range) = self.symbols.get(ix).map(|s| s.range.clone()) else {
            return;
        };
        let Some(editor) = self.editor.as_ref().and_then(WeakEntity::upgrade) else {
            return;
        };
        editor.update(cx, |e, cx| e.select_bytes(range.start..range.start, cx));
        if focus {
            editor.read(cx).focus_handle(cx).focus(window, cx);
        }
    }

    fn click(&mut self, ix: usize, count: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.outline.key(ix).cloned();
        if count >= 2 {
            self.toggle(ix, cx);
        } else {
            self.go(ix, false, window, cx);
        }
        // The click keeps the keys here.
        self.shell.focus_handle().focus(window, cx);
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::Up, window, cx);
    }
    fn down(&mut self, _: &PopupDown, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::Down, window, cx);
    }
    fn left(&mut self, _: &PopupLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::Left, window, cx);
    }
    fn right(&mut self, _: &PopupRight, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::Right, window, cx);
    }
    fn home(&mut self, _: &StructureHome, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::Home, window, cx);
    }
    fn end(&mut self, _: &StructureEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.step(Move::End, window, cx);
    }
    fn confirm(&mut self, _: &PopupConfirm, window: &mut Window, cx: &mut Context<Self>) {
        // Fleet's Enter opens or closes a node with members and gives
        // the editor the focus at the symbol (seen).
        if let Some(ix) = self.selected_node() {
            self.toggle(ix, cx);
            self.go(ix, true, window, cx);
        }
    }
}

impl Render for StructureTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .shell
            .root(CONTEXT, cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::confirm));
        let has_editor = self.editor.as_ref().is_some_and(|e| e.upgrade().is_some());
        if !has_editor {
            return root.child(self.shell.empty(empty(NO_FILE), cx));
        }
        if !self.supported {
            return root.child(self.shell.empty(empty(NOT_SUPPORTED), cx));
        }
        if self.outline.is_empty() {
            return root.child(self.shell.empty(empty(NO_SYMBOLS), cx));
        }
        let rows = self.rows();
        // The selected node, or the closed ancestor it hides in.
        let collapsed = self.collapsed();
        let selected = self
            .selected_node()
            .map(|ix| self.outline.shown(ix, &collapsed))
            .and_then(|ix| rows.iter().position(|r| r.node == ix));
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, selected, window, cx)
        } else {
            self.render_fleet(rows, selected, window, cx)
        };
        root.child(body)
    }
}

impl StructureTool {
    fn render_fleet(
        &mut self,
        rows: Vec<Row>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        if self.reveal {
            self.reveal = false;
            if let Some(at) = selected {
                self.scroll.scroll_to_item(at);
            }
        }
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .map(|(at, row)| {
                let symbol = &self.symbols[row.node];
                let is_selected = selected == Some(at);
                let node = row.node;
                let click = entity.clone();
                let chevron_click = entity.clone();
                let chevron = div()
                    .id(ElementId::NamedInteger("symbols-chevron".into(), at as u64))
                    .size(px(m.icon_size))
                    .flex_shrink_0()
                    .mr(px(m.tree_icon_gap))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when_some(row.chevron, |d, open| {
                        d.child(icon(
                            if open {
                                "expui/general/chevronDown"
                            } else {
                                "expui/general/chevronRight"
                            },
                            m.icon_size,
                            theme.icon_secondary,
                        ))
                        .on_click(move |_, _, cx| {
                            cx.stop_propagation();
                            chevron_click.update(cx, |this, cx| this.toggle(node, cx));
                        })
                    });
                let text = if is_selected && focused {
                    theme.list_text_focused
                } else {
                    theme.list_text
                };
                div()
                    .id(ElementId::NamedInteger("symbols-row".into(), at as u64))
                    .h(px(m.tree_row_height))
                    .flex_shrink_0()
                    .py(px(m.tree_row_inset))
                    .on_click(move |e, window, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(node, count, window, cx));
                    })
                    .child(
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .pl(px(m.tree_pad_left
                                + weep_syntax::outline::indent(
                                    row.depth,
                                    m.symbols_tree_indent,
                                    m.symbols_tree_indent_deeper,
                                )))
                            .pr(px(m.panel_pad_x))
                            .rounded(px(m.tree_row_radius))
                            .cursor_pointer()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                            .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                            .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                            .child(chevron)
                            .child(badge(symbol.kind, &m, &theme).mr(px(m.tree_icon_gap)))
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .truncate()
                                    .text_color(text)
                                    .child(SharedString::from(symbol.signature.clone())),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        div()
            .id("symbols-list")
            .size_full()
            .px(px(m.panel_pad_x))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .children(children)
            .into_any_element()
    }

    fn render_tui(
        &mut self,
        rows: Vec<Row>,
        selected: Option<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let cell = Cell::current(cx);
        let (cols, visible) = self.shell.tui_grid();
        let focused = self.shell.focus_handle().is_focused(window);
        let entity = cx.entity();
        let total = rows.len();
        if self.reveal {
            self.reveal = false;
            crate::file_tree::reveal_rows(&mut self.tui_scroll, selected, total, visible);
        }
        self.tui_scroll.top = self.tui_scroll.top.min(total.saturating_sub(visible));
        let top = self.tui_scroll.top;
        let children: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(at, row)| {
                let symbol = &self.symbols[row.node];
                let is_selected = selected == Some(at);
                let node = row.node;
                let click = entity.clone();
                let indent = 1 + row.depth * TUI_INDENT;
                let chevron = match row.chevron {
                    Some(true) => "▾ ",
                    Some(false) => "▸ ",
                    None => "  ",
                };
                let (glyph, glyph_color) =
                    crate::list_popup::icon_glyph(symbol.kind.icon(), &theme);
                let room = cols.saturating_sub(indent + 4 + 1);
                let text = skin::fit_text(&symbol.signature, room);
                div()
                    .id(ElementId::NamedInteger(
                        "symbols-row".into(),
                        (at - top) as u64,
                    ))
                    .h(px(cell.h))
                    .w(cell.cols(cols))
                    .flex_shrink_0()
                    .flex()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .cursor_pointer()
                    .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                    .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(move |e, window, cx| {
                        let count = e.click_count();
                        click.update(cx, |this, cx| this.click(node, count, window, cx));
                    })
                    .child(div().w(cell.cols(indent)).flex_shrink_0())
                    .child(
                        div()
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(theme.icon_primary)
                            .child(chevron),
                    )
                    .child(
                        div()
                            .w(cell.cols(2))
                            .flex_shrink_0()
                            .text_color(glyph_color)
                            .child(glyph),
                    )
                    .child(
                        div()
                            .text_color(if is_selected && focused {
                                theme.list_text_focused
                            } else {
                                theme.list_text
                            })
                            .child(SharedString::from(text)),
                    )
                    .into_any_element()
            })
            .collect();
        tui_list(
            "symbols-list",
            &entity,
            |this: &mut StructureTool| &mut this.tui_scroll,
            top,
            total,
            cols,
            visible,
            div()
                .flex()
                .flex_col()
                .children(children)
                .into_any_element(),
            cell,
            &self.shell.tui_bars(),
        )
        .into_any_element()
    }
}
