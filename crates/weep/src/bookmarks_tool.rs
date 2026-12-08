//! The Bookmarks tool (M12): the workspace's bookmarks (`bookmarks.rs`)
//! grouped by file, in path order, each file's in line order. Fleet has no
//! bookmarks, so the form is made of the Search tool's rows, which Fleet's
//! own list of places in files is: a file row (chevron, the file's icon,
//! its name in semibold, its folder in `text.secondary`, the count's
//! badge), then a row per bookmark indented as a match row: expui's
//! bookmark in `icon.background.yellow` and, as both IDEs' tools read
//! (the live pass), `line: text` or `line: description`. A bookmark whose
//! line was deleted stays, greyed (`text.tertiary`, no icon colour) with
//! its line's old text, until undo brings it back or it is deleted.
//! Without bookmarks, Fleet's empty tool.
//!
//! Both IDEs: a double click or Enter goes to the line, Delete removes,
//! F2 and the row menu's "Rename Bookmark" give the description (here in
//! place in WEEP's field: Enter keeps it, Escape drops the change, an empty
//! one clears it). A click selects; a click on a file row's chevron folds
//! it. Keys (context `BookmarksTool`): arrows move, Left and Right fold and
//! unfold a file. Words and sizes are estimates (`docs/fleet-probe.md`).
//!
//! The tui skin: `▾ ◆ name  dir  2` per file, `  ■ 12: text` per bookmark
//! (an invalid one dim), the selected row filled; the field after the
//! line's number while renaming.

use crate::actions::{PopupCancel, PopupConfirm, PopupDown, PopupUp};
use crate::assets::{file_icon, icon};
use crate::bookmarks::{row_text, BookmarkStore, FileBookmarks};
use crate::empty_state::EmptyState;
use crate::git_tool::tui_list;
use crate::input::{InputEvent, TextInput};
use crate::menu::{MenuEntry, MenuItem};
use crate::rust_tools::ToolShell;
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    div, prelude::*, px, AnyElement, App, Context, ElementId, Entity, EventEmitter, FocusHandle,
    Focusable, FontWeight, KeyBinding, MouseButton, Pixels, Point, Render, ScrollHandle,
    SharedString, Subscription, Window,
};
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::SystemTime;

gpui::actions!(
    bookmarks_tool,
    [DeleteBookmark, RenameBookmark, FoldFile, UnfoldFile]
);

/// What the tool asks of the workspace.
pub enum BookmarksToolEvent {
    /// Go to the line, the editor taking the focus.
    Open { path: PathBuf, line: usize },
    /// A row's menu at a window position.
    Menu {
        at: Point<Pixels>,
        entries: Rc<RefCell<Vec<MenuEntry>>>,
    },
}

/// A line's text from an open document (the workspace sets it; the disk
/// otherwise).
pub type LineSource = Rc<dyn Fn(&Path, usize, &App) -> Option<String>>;

/// One row of the list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Row {
    File {
        path: PathBuf,
        name: String,
        /// The folder relative to the root; `None` at the root.
        dir: Option<String>,
        count: usize,
        folded: bool,
    },
    Mark {
        path: PathBuf,
        /// The bookmark's id (`Bookmark::id`, `Invalid::id`).
        id: u64,
        line: usize,
        /// `line: description`, else `line: text`.
        text: String,
        /// Its line was deleted.
        invalid: bool,
    },
}

impl Row {
    /// The row's identity across changes: the file, and the id for a
    /// bookmark.
    pub fn key(&self) -> (PathBuf, Option<u64>) {
        match self {
            Row::File { path, .. } => (path.clone(), None),
            Row::Mark { path, id, .. } => (path.clone(), Some(*id)),
        }
    }
}

/// The rows for `files` (the store's, under `root`): a file row, then its
/// bookmarks in line order unless folded, the invalid ones among them by
/// the line they were on.
pub fn rows(
    files: &[FileBookmarks],
    root: &Path,
    folded: &HashSet<PathBuf>,
    mut text: impl FnMut(&Path, usize) -> Option<String>,
) -> Vec<Row> {
    let mut rows = Vec::new();
    for f in files {
        let path = &f.path;
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_else(|| path.display().to_string());
        let dir = path
            .parent()
            .and_then(|d| d.strip_prefix(root).ok())
            .map(|d| d.to_string_lossy().replace('\\', "/"))
            .filter(|d| !d.is_empty());
        let is_folded = folded.contains(path);
        rows.push(Row::File {
            path: path.clone(),
            name,
            dir,
            count: f.valid.len() + f.invalid.len(),
            folded: is_folded,
        });
        if is_folded {
            continue;
        }
        let mut marks: Vec<Row> = f
            .valid
            .iter()
            .map(|b| {
                let line_text = text(path, b.line);
                Row::Mark {
                    path: path.clone(),
                    id: b.id,
                    line: b.line,
                    text: row_text(b.line, b.description.as_deref(), line_text.as_deref()),
                    invalid: false,
                }
            })
            .chain(f.invalid.iter().map(|b| Row::Mark {
                path: path.clone(),
                id: b.id,
                line: b.line,
                text: row_text(b.line, b.description.as_deref(), Some(&b.text)),
                invalid: true,
            }))
            .collect();
        // Stable: a valid one before an invalid one of the same line.
        marks.sort_by_key(|r| match r {
            Row::Mark { line, .. } => *line,
            Row::File { .. } => 0,
        });
        rows.extend(marks);
    }
    rows
}

fn bind_keys(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static BOUND: AtomicBool = AtomicBool::new(false);
    if BOUND.swap(true, Ordering::SeqCst) {
        return;
    }
    let ctx = Some("BookmarksTool");
    cx.bind_keys([
        KeyBinding::new("up", PopupUp, ctx),
        KeyBinding::new("down", PopupDown, ctx),
        KeyBinding::new("left", FoldFile, ctx),
        KeyBinding::new("right", UnfoldFile, ctx),
        KeyBinding::new("enter", PopupConfirm, ctx),
        KeyBinding::new("delete", DeleteBookmark, ctx),
        KeyBinding::new("backspace", DeleteBookmark, ctx),
        KeyBinding::new("f2", RenameBookmark, ctx),
    ]);
}

/// The tool with no bookmark (estimate: WEEP's words, after the
/// Breakpoints tool's).
fn nothing() -> EmptyState {
    EmptyState {
        icon: "expui/gutter/bookmark",
        glyph: crate::bookmarks::GLYPH,
        title: "Bookmarks",
        description: "Toggle Bookmark in the editor marks the caret's line",
        button: None,
    }
}

pub struct BookmarksTool {
    shell: ToolShell,
    root: PathBuf,
    pub line_source: Option<LineSource>,
    /// Files' lines as last read from disk, with the time they were written.
    disk: HashMap<PathBuf, (Option<SystemTime>, Vec<String>)>,
    folded: HashSet<PathBuf>,
    selected: Option<(PathBuf, Option<u64>)>,
    /// Where the selection was, for when its row goes.
    selected_ix: usize,
    /// The bookmark whose description the field edits.
    renaming: Option<(PathBuf, u64)>,
    input: Entity<TextInput>,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    reveal: bool,
    _store: Option<Subscription>,
}

impl EventEmitter<BookmarksToolEvent> for BookmarksTool {}

impl Focusable for BookmarksTool {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.shell.focus_handle()
    }
}

impl BookmarksTool {
    pub fn new(root: PathBuf, window: &mut Window, cx: &mut Context<Self>) -> Self {
        bind_keys(cx);
        // Estimate: the field's hint.
        let input = cx.new(|cx| TextInput::new("Description", cx));
        cx.subscribe_in(&input, window, Self::on_input).detach();
        let store = BookmarkStore::try_global(cx).map(|s| cx.observe(&s, |_, _, cx| cx.notify()));
        BookmarksTool {
            shell: ToolShell::new(cx),
            root,
            line_source: None,
            disk: HashMap::new(),
            folded: HashSet::new(),
            selected: None,
            selected_ix: 0,
            renaming: None,
            input,
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            reveal: false,
            _store: store,
        }
    }

    pub fn shell(&self) -> &ToolShell {
        &self.shell
    }

    /// Line `line` of `path` from its open document, else as it stands on
    /// disk (read again when its modification time moved).
    fn line_text(&mut self, path: &Path, line: usize, cx: &App) -> Option<String> {
        if let Some(text) = self.line_source.as_ref().and_then(|s| s(path, line, cx)) {
            return Some(text);
        }
        let mtime = std::fs::metadata(path).and_then(|m| m.modified()).ok();
        let fresh = self.disk.get(path).is_some_and(|(t, _)| *t == mtime);
        if !fresh {
            let lines = std::fs::read_to_string(path)
                .map(|t| t.lines().map(str::to_string).collect())
                .unwrap_or_default();
            self.disk.insert(path.to_path_buf(), (mtime, lines));
        }
        self.disk.get(path)?.1.get(line).cloned()
    }

    fn rows(&mut self, cx: &App) -> Vec<Row> {
        let Some(store) = BookmarkStore::try_global(cx) else {
            return Vec::new();
        };
        let files = store.read(cx).listed(&self.root);
        self.disk.retain(|p, _| files.iter().any(|f| &f.path == p));
        self.folded.retain(|p| files.iter().any(|f| &f.path == p));
        let folded = self.folded.clone();
        let root = self.root.clone();
        rows(&files, &root, &folded, |p, l| self.line_text(p, l, cx))
    }

    /// The selected row's index in `rows`: its key's, else the place it
    /// was at.
    fn selected_index(&mut self, rows: &[Row]) -> Option<usize> {
        if rows.is_empty() {
            return None;
        }
        let ix = self
            .selected
            .as_ref()
            .and_then(|k| rows.iter().position(|r| &r.key() == k))
            .unwrap_or(self.selected_ix.min(rows.len() - 1));
        self.selected_ix = ix;
        self.selected = Some(rows[ix].key());
        Some(ix)
    }

    fn select(&mut self, ix: usize, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(row) = rows.get(ix) {
            self.selected = Some(row.key());
            self.selected_ix = ix;
            self.reveal = true;
            cx.notify();
        }
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(ix) = self.selected_index(&rows) {
            self.select(ix.saturating_sub(1), cx);
        }
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        if let Some(ix) = self.selected_index(&rows) {
            self.select((ix + 1).min(rows.len() - 1), cx);
        }
    }

    fn set_folded(&mut self, fold: bool, cx: &mut Context<Self>) {
        let Some((path, _)) = self.selected.clone() else {
            return;
        };
        let changed = if fold {
            self.folded.insert(path.clone())
        } else {
            self.folded.remove(&path)
        };
        if changed {
            // The selection goes to the file's row.
            self.selected = Some((path, None));
            cx.notify();
        }
    }

    fn fold(&mut self, _: &FoldFile, _: &mut Window, cx: &mut Context<Self>) {
        self.set_folded(true, cx);
    }

    fn unfold(&mut self, _: &UnfoldFile, _: &mut Window, cx: &mut Context<Self>) {
        self.set_folded(false, cx);
    }

    fn toggle_fold(&mut self, path: &Path, cx: &mut Context<Self>) {
        if !self.folded.remove(path) {
            self.folded.insert(path.to_path_buf());
        }
        cx.notify();
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let row = self
            .selected_index(&rows)
            .and_then(|ix| rows.get(ix).cloned());
        match row {
            Some(Row::Mark { path, line, .. }) => cx.emit(BookmarksToolEvent::Open { path, line }),
            Some(Row::File { path, .. }) => self.toggle_fold(&path, cx),
            None => {}
        }
    }

    fn delete(&mut self, _: &DeleteBookmark, _: &mut Window, cx: &mut Context<Self>) {
        if let Some((path, Some(id))) = self.selected.clone() {
            remove(&path, id, cx);
        }
    }

    fn rename(&mut self, _: &RenameBookmark, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((path, Some(id))) = self.selected.clone() {
            self.start_rename(path, id, window, cx);
        }
    }

    /// The field over the bookmark's label, holding its description.
    pub fn start_rename(
        &mut self,
        path: PathBuf,
        id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = BookmarkStore::try_global(cx) else {
            return;
        };
        let Some(description) = store.read(cx).description(&path, id) else {
            return;
        };
        let text = description.unwrap_or_default();
        self.input.update(cx, |i, cx| {
            i.set_text(&text, cx);
            i.select_all(cx);
        });
        self.selected = Some((path.clone(), Some(id)));
        self.renaming = Some((path, id));
        self.reveal = true;
        let handle = self.input.read(cx).focus_handle(cx);
        handle.focus(window, cx);
        cx.notify();
    }

    fn on_input(
        &mut self,
        input: &Entity<TextInput>,
        event: &InputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InputEvent::Submit { .. } => {
                let text = input.read(cx).text().to_string();
                if let (Some((path, id)), Some(store)) =
                    (self.renaming.take(), BookmarkStore::try_global(cx))
                {
                    store.update(cx, |s, cx| s.set_description(&path, id, &text, cx));
                }
                self.shell.focus_handle().focus(window, cx);
                cx.notify();
            }
            InputEvent::Cancel => {
                self.renaming = None;
                self.shell.focus_handle().focus(window, cx);
                cx.notify();
            }
            InputEvent::Changed | InputEvent::Tab { .. } => {}
        }
    }

    fn click(&mut self, ix: usize, count: usize, cx: &mut Context<Self>) {
        let rows = self.rows(cx);
        let Some(row) = rows.get(ix).cloned() else {
            return;
        };
        self.select(ix, cx);
        match row {
            Row::Mark { path, line, .. } if count >= 2 => {
                cx.emit(BookmarksToolEvent::Open { path, line })
            }
            Row::File { path, .. } if count >= 2 => self.toggle_fold(&path, cx),
            _ => {}
        }
    }

    /// The row menu (estimate: WEEP's words): Rename Bookmark, Delete
    /// Bookmark on a bookmark; nothing on a file.
    fn menu(&mut self, ix: usize, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.select(ix, cx);
        let Some((path, Some(id))) = self.selected.clone() else {
            return;
        };
        let entity = cx.entity();
        let item = |label: &'static str, f: crate::menu::SelectFn| {
            MenuEntry::Item(MenuItem {
                label: label.into(),
                shortcut: None,
                action: Box::new(PopupCancel),
                enabled: true,
                on_select: Some(f),
                icon: None,
                extra: Default::default(),
            })
        };
        let rename_path = path.clone();
        let entries = vec![
            item(
                "Rename Bookmark",
                Rc::new(move |window, cx| {
                    let path = rename_path.clone();
                    entity.update(cx, |t, cx| t.start_rename(path, id, window, cx));
                }),
            ),
            item(
                "Delete Bookmark",
                Rc::new(move |_, cx| remove(&path, id, cx)),
            ),
        ];
        cx.emit(BookmarksToolEvent::Menu {
            at,
            entries: Rc::new(RefCell::new(entries)),
        });
    }
}

fn remove(path: &Path, id: u64, cx: &mut App) {
    if let Some(store) = BookmarkStore::try_global(cx) {
        store.update(cx, |s, cx| s.remove(path, id, cx));
    }
}

impl Render for BookmarksTool {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let root = self
            .shell
            .root("BookmarksTool", cx)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::fold))
            .on_action(cx.listener(Self::unfold))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::rename));
        let rows = self.rows(cx);
        if rows.is_empty() {
            self.renaming = None;
            let empty = self.shell.empty(nothing(), cx);
            return root.child(empty);
        }
        // A bookmark gone while renamed ends the rename.
        if let Some((path, id)) = &self.renaming {
            let key = (path.clone(), Some(*id));
            if !rows.iter().any(|r| r.key() == key) {
                self.renaming = None;
            }
        }
        let selected = self.selected_index(&rows);
        let body = if Skin::current(cx) == Skin::Tui {
            self.render_tui(rows, selected, window, cx)
        } else {
            self.render_fleet(rows, selected, window, cx)
        };
        root.child(body)
    }
}

/// The count's badge, the Search tool's.
fn badge(count: usize, theme: &Theme, m: &Metrics) -> gpui::Div {
    div()
        .h(px(m.search_badge))
        .min_w(px(m.search_badge))
        .px(px(m.search_badge / 4.))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(theme.search_counter_bg)
        .text_color(theme.text_primary)
        .text_size(px(m.search_badge_font))
        .child(SharedString::from(count.to_string()))
}

impl BookmarksTool {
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
            if let Some(ix) = selected {
                self.scroll.scroll_to_item(ix);
            }
        }
        let renaming = self.renaming.clone();
        let children: Vec<AnyElement> =
            rows.into_iter()
                .enumerate()
                .map(|(ix, row)| {
                    let is_selected = selected == Some(ix);
                    let click = entity.clone();
                    let menu = entity.clone();
                    let inner = div()
                        .size_full()
                        .flex()
                        .items_center()
                        .rounded(px(m.tree_row_radius))
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .gap(px(m.tree_icon_gap))
                        .pr(px(m.search_badge_right))
                        .when(is_selected && focused, |d| d.bg(theme.list_bg_focused))
                        .when(is_selected && !focused, |d| d.bg(theme.list_bg_selected))
                        .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)));
                    let inner = match &row {
                        Row::File {
                            path,
                            name,
                            dir,
                            count,
                            folded,
                        } => {
                            let fold = entity.clone();
                            let path = path.clone();
                            inner
                                .pl(px(m.search_result_chevron_x))
                                .child(
                                    div()
                                        .id(ElementId::NamedInteger(
                                            "bookmark-chevron".into(),
                                            ix as u64,
                                        ))
                                        .flex_shrink_0()
                                        .on_click(move |_, _, cx| {
                                            cx.stop_propagation();
                                            fold.update(cx, |t, cx| t.toggle_fold(&path, cx));
                                        })
                                        .child(icon(
                                            if *folded {
                                                "expui/general/chevronRight"
                                            } else {
                                                "expui/general/chevronDown"
                                            },
                                            m.icon_size,
                                            theme.icon_secondary,
                                        )),
                                )
                                .child(icon(file_icon(name), m.icon_size, theme.icon_secondary))
                                .child(
                                    div()
                                        .flex_shrink_0()
                                        .text_color(theme.list_text)
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .child(SharedString::from(name.clone())),
                                )
                                .children(dir.clone().map(|d| {
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_color(theme.list_text_secondary)
                                        .child(crate::label::fitted(d))
                                }))
                                .child(div().flex_1().min_w_0())
                                .child(badge(*count, &theme, &m))
                        }
                        Row::Mark {
                            path,
                            id,
                            line,
                            text,
                            invalid,
                        } => {
                            let editing = renaming.as_ref() == Some(&(path.clone(), *id));
                            let (icon_color, text_color) = if *invalid {
                                (theme.icon_secondary, theme.text_tertiary)
                            } else {
                                (theme.icon_yellow, theme.list_text)
                            };
                            let inner = inner.pl(px(m.search_result_line_x)).child(icon(
                                "expui/gutter/bookmark",
                                m.icon_size,
                                icon_color,
                            ));
                            if editing {
                                inner
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_color(text_color)
                                            .child(SharedString::from(format!("{}:", line + 1))),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .h(px(m.search_result_row
                                                - 2. * m.search_result_fill_inset))
                                            .child(self.input.clone()),
                                    )
                            } else {
                                inner.child(
                                    div()
                                        .min_w_0()
                                        .overflow_hidden()
                                        .text_color(text_color)
                                        .child(SharedString::from(text.clone())),
                                )
                            }
                        }
                    };
                    div()
                        .id(ElementId::NamedInteger("bookmark-row".into(), ix as u64))
                        .h(px(m.search_result_row))
                        .py(px(m.search_result_fill_inset))
                        .flex_shrink_0()
                        .cursor_pointer()
                        .on_click(move |e, _, cx| {
                            let count = e.click_count();
                            click.update(cx, |t, cx| t.click(ix, count, cx))
                        })
                        .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                            let at = e.position;
                            menu.update(cx, |t, cx| t.menu(ix, at, cx));
                        })
                        .child(inner)
                        .into_any_element()
                })
                .collect();
        div()
            .id("bookmarks")
            .size_full()
            .pt(px(m.git_field_top))
            .px(px(m.panel_pad_x))
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .flex()
            .flex_col()
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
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
        let renaming = self.renaming.clone();
        let mark = |text: String, color| {
            div()
                .w(px(cell.w))
                .flex_shrink_0()
                .text_color(color)
                .child(SharedString::from(text))
        };
        let children: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let is_selected = selected == Some(ix);
                let click = entity.clone();
                let menu = entity.clone();
                let base = div()
                    .id(ElementId::NamedInteger(
                        "bookmark-row".into(),
                        (ix - top) as u64,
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
                    .on_click(move |e, _, cx| {
                        let count = e.click_count();
                        click.update(cx, |t, cx| t.click(ix, count, cx))
                    })
                    .on_mouse_down(MouseButton::Right, move |e, _, cx| {
                        let at = e.position;
                        menu.update(cx, |t, cx| t.menu(ix, at, cx));
                    });
                match row {
                    Row::File {
                        name,
                        dir,
                        count,
                        folded,
                        ..
                    } => {
                        let (glyph, color) = skin::file_glyph(&name, &theme);
                        base.child(mark(
                            if folded { "▸" } else { "▾" }.into(),
                            theme.icon_secondary,
                        ))
                        // `▾ ◆ name`: a blank cell between the chevron and
                        // the file's glyph, as the Symbols tool's rows have.
                        .child(div().w(px(cell.w)).flex_shrink_0())
                        .child(mark(glyph.into(), color))
                        .child(div().w(px(cell.w)).flex_shrink_0())
                        .child(
                            div()
                                .min_w_0()
                                .overflow_hidden()
                                .text_color(theme.list_text)
                                .child(SharedString::from(name)),
                        )
                        .children(dir.map(|d| {
                            div()
                                .ml(cell.cols(2))
                                .min_w_0()
                                .overflow_hidden()
                                .text_color(theme.text_tertiary)
                                .child(SharedString::from(d))
                        }))
                        .child(div().flex_1().min_w(px(cell.w)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(theme.text_tertiary)
                                .child(SharedString::from(count.to_string())),
                        )
                        .child(div().w(px(cell.w)).flex_shrink_0())
                        .into_any_element()
                    }
                    Row::Mark {
                        path,
                        id,
                        line,
                        text,
                        invalid,
                    } => {
                        let editing = renaming.as_ref() == Some(&(path, id));
                        let (glyph_color, text_color) = if invalid {
                            (theme.text_tertiary, theme.text_tertiary)
                        } else {
                            (theme.icon_yellow, theme.list_text)
                        };
                        let base = base
                            .child(div().w(cell.cols(2)).flex_shrink_0())
                            .child(mark(crate::bookmarks::GLYPH.into(), glyph_color))
                            .child(div().w(px(cell.w)).flex_shrink_0());
                        if editing {
                            base.child(
                                div()
                                    .flex_shrink_0()
                                    .text_color(text_color)
                                    .child(SharedString::from(format!("{}: ", line + 1))),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .h(px(cell.h))
                                    .bg(theme.input_bg)
                                    .child(self.input.clone()),
                            )
                            .into_any_element()
                        } else {
                            base.child(
                                div()
                                    .min_w_0()
                                    .overflow_hidden()
                                    .text_color(text_color)
                                    .child(SharedString::from(text)),
                            )
                            .into_any_element()
                        }
                    }
                }
            })
            .collect();
        tui_list(
            "bookmarks",
            &entity,
            |this: &mut BookmarksTool| &mut this.tui_scroll,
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bookmarks::{Bookmark, Invalid};

    fn mark(path: &str, id: u64, line: usize, text: &str, invalid: bool) -> Row {
        Row::Mark {
            path: PathBuf::from(path),
            id,
            line,
            text: text.into(),
            invalid,
        }
    }

    #[test]
    fn rows_read_line_colon_text_grouped_by_file() {
        let root = Path::new("/w");
        let files = vec![
            FileBookmarks {
                path: PathBuf::from("/w/main.rs"),
                valid: vec![
                    Bookmark {
                        id: 1,
                        line: 0,
                        description: None,
                    },
                    Bookmark {
                        id: 2,
                        line: 4,
                        description: Some("the loop".into()),
                    },
                ],
                invalid: vec![Invalid {
                    id: 3,
                    line: 2,
                    text: "    gone();".into(),
                    description: None,
                }],
            },
            FileBookmarks {
                path: PathBuf::from("/w/src/lib.rs"),
                valid: vec![Bookmark {
                    id: 4,
                    line: 9,
                    description: None,
                }],
                invalid: Vec::new(),
            },
        ];
        let text = |_: &Path, line: usize| match line {
            0 => Some("fn main() {".to_string()),
            4 => Some("    loop {".to_string()),
            _ => None,
        };
        let got = rows(&files, root, &HashSet::new(), text);
        assert_eq!(
            got,
            vec![
                Row::File {
                    path: PathBuf::from("/w/main.rs"),
                    name: "main.rs".into(),
                    dir: None,
                    count: 3,
                    folded: false,
                },
                mark("/w/main.rs", 1, 0, "1: fn main() {", false),
                mark("/w/main.rs", 3, 2, "3: gone();", true),
                mark("/w/main.rs", 2, 4, "5: the loop", false),
                Row::File {
                    path: PathBuf::from("/w/src/lib.rs"),
                    name: "lib.rs".into(),
                    dir: Some("src".into()),
                    count: 1,
                    folded: false,
                },
                mark("/w/src/lib.rs", 4, 9, "10: ", false),
            ]
        );
        // A folded file shows its row alone.
        let folded = HashSet::from([PathBuf::from("/w/main.rs")]);
        let got = rows(&files, root, &folded, text);
        assert_eq!(got.len(), 3);
        assert!(matches!(&got[0], Row::File { folded: true, .. }));
        assert_eq!(got[1].key(), (PathBuf::from("/w/src/lib.rs"), None));
        assert_eq!(got[2].key(), (PathBuf::from("/w/src/lib.rs"), Some(4)));
    }
}
