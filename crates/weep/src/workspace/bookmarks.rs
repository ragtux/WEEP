//! M12, the Bookmarks lane: the workspace's side of `bookmarks.rs`.
//!
//! - The Bookmarks tool (`bookmarks_tool.rs`, `weep/bookmarks/jump-to-tool`)
//!   in the left panel, its line texts read from the open documents; its
//!   rows go to their lines here and its menus open here.
//! - `weep/next-bookmark` and `weep/previous-bookmark`: from the active
//!   editor's caret through the file's bookmarks in line order, wrapping
//!   within the file (`bookmarks::step`), as both IDEs go.
//! - The gutter's right-click menu away from a breakpoint: Add or Remove
//!   Bookmark. The tool opens by itself on the workspace's first bookmark.
//! - The workspace's bookmarks are loaded from and kept in `layout.json`
//!   (`bookmarks::persist`).

use super::*;
use crate::bookmarks::{step, BookmarkStore, BookmarksEvent};
use crate::bookmarks_tool::{BookmarksTool, BookmarksToolEvent};

pub(super) fn actions(d: Div, cx: &Context<Workspace>) -> Div {
    d.on_action(cx.listener(Workspace::bookmarks_jump_to_tool))
        .on_action(cx.listener(Workspace::next_bookmark))
        .on_action(cx.listener(Workspace::previous_bookmark))
}

/// The tool, reading a line from its open document when there is one.
pub(super) fn new_tool(
    root: PathBuf,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) -> Entity<BookmarksTool> {
    let tool = cx.new(|cx| BookmarksTool::new(root, window, cx));
    let weak = cx.weak_entity();
    tool.update(cx, |tool, _| {
        tool.line_source = Some(Rc::new(move |path: &Path, line: usize, cx: &App| {
            let this = weak.upgrade()?;
            let doc = this
                .read(cx)
                .documents
                .iter()
                .find(|d| d.read(cx).path.as_deref() == Some(path))?
                .clone();
            let buffer = &doc.read(cx).buffer;
            (line < buffer.line_count()).then(|| buffer.line(line))
        }));
    });
    tool
}

impl Workspace {
    pub(super) fn init_bookmarks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::bookmarks::persist(self.root.clone(), cx);
        let tool = self.bookmarks.clone();
        cx.subscribe_in(&tool, window, Self::on_bookmarks_event)
            .detach();
        if let Some(store) = BookmarkStore::try_global(cx) {
            // What the layout loaded does not count as a first bookmark.
            self.bookmarks_seen = store.read(cx).any_under(&self.root);
            cx.subscribe_in(&store, window, |this, _, _: &BookmarksEvent, window, cx| {
                this.show_on_first_bookmark(window, cx)
            })
            .detach();
        }
    }

    fn on_bookmarks_event(
        &mut self,
        _: &Entity<BookmarksTool>,
        event: &BookmarksToolEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            BookmarksToolEvent::Open { path, line } => {
                self.go_to_bookmark(path.clone(), *line, cx);
            }
            BookmarksToolEvent::Menu { at, entries } => {
                let entries = std::mem::take(&mut *entries.borrow_mut());
                let focus = window.focused(cx);
                self.open_menu(entries, *at, focus, cx);
            }
        }
    }

    /// Opens `path` at `line`, the editor taking the focus.
    fn go_to_bookmark(&mut self, path: PathBuf, line: usize, cx: &mut Context<Self>) {
        self.open_path(path, false, cx);
        if let Some(editor) = self.active_editor().cloned() {
            editor.update(cx, |e, cx| e.goto(line, 0, cx));
        }
        self.focus_active_editor(cx);
    }

    /// `weep/bookmarks/jump-to-tool`.
    fn bookmarks_jump_to_tool(
        &mut self,
        _: &BookmarksJumpToTool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.jump_to_tool(Tool::Bookmarks, window, cx);
    }

    fn next_bookmark(&mut self, _: &NextBookmark, _: &mut Window, cx: &mut Context<Self>) {
        self.step_bookmark(false, cx);
    }

    fn previous_bookmark(&mut self, _: &PreviousBookmark, _: &mut Window, cx: &mut Context<Self>) {
        self.step_bookmark(true, cx);
    }

    /// From the active editor's caret to the file's next or previous
    /// bookmark, wrapping within the file (both IDEs, the live pass).
    fn step_bookmark(&mut self, back: bool, cx: &mut Context<Self>) {
        let Some(store) = BookmarkStore::try_global(cx) else {
            return;
        };
        let Some(editor) = self.active_editor().cloned() else {
            return;
        };
        let Some(path) = editor.read(cx).document.read(cx).path.clone() else {
            return;
        };
        let lines: Vec<usize> = store
            .read(cx)
            .in_file(&path)
            .iter()
            .map(|b| b.line)
            .collect();
        let row = editor.update(cx, |e, cx| e.cursor_position(cx).row);
        if let Some(line) = step(&lines, row, back) {
            editor.update(cx, |e, cx| e.goto(line, 0, cx));
        }
    }

    /// M12: a right click in an editor's gutter away from a breakpoint
    /// opens the gutter's menu, where both IDEs add a bookmark (the live
    /// pass): "Add Bookmark", or "Remove Bookmark" on a bookmarked line,
    /// with the toggle's chord (words: WEEP's estimate).
    pub(super) fn gutter_bookmark_menu(
        &mut self,
        editor: &Entity<EditorView>,
        position: Point<Pixels>,
        path: &Path,
        line: usize,
        cx: &mut Context<Self>,
    ) {
        let Some(store) = BookmarkStore::try_global(cx) else {
            return;
        };
        let has = store.read(cx).at(path, line).is_some();
        let path = path.to_path_buf();
        let entries = vec![crate::menu::MenuEntry::Item(crate::menu::MenuItem {
            label: if has {
                "Remove Bookmark"
            } else {
                "Add Bookmark"
            }
            .into(),
            shortcut: crate::keymap::hint_for(cx, "weep/toggle-bookmark").map(Into::into),
            action: Box::new(PopupCancel),
            enabled: true,
            on_select: Some(Rc::new(move |_, cx| {
                if let Some(store) = BookmarkStore::try_global(cx) {
                    store.update(cx, |s, cx| s.toggle(&path, &[line], cx));
                }
            })),
            icon: None,
            extra: Default::default(),
        })];
        let focus = editor.read(cx).focus_handle(cx);
        self.open_menu(entries, position, Some(focus), cx);
    }

    /// Both IDEs open their tool by itself on the first bookmark (the live
    /// pass): when the workspace goes from none to one, the tool shows,
    /// the focus staying where it was.
    fn show_on_first_bookmark(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(store) = BookmarkStore::try_global(cx) else {
            return;
        };
        let any = store.read(cx).any_under(&self.root);
        let first = any && !self.bookmarks_seen;
        self.bookmarks_seen = any;
        if first && self.side_showing(Tool::Bookmarks).is_none() {
            let focused = window.focused(cx);
            self.jump_to_tool(Tool::Bookmarks, window, cx);
            if let Some(handle) = focused {
                handle.focus(window, cx);
            }
        }
    }
}
