//! Vim mode in the view (`crate::vim` holds the rest): the view's
//! [`VimView`], a key fed to the engine over the document's buffer and
//! this view's cursor, typed text handed on from the text input (so insert
//! mode keeps the IME, dead keys and auto-pairs), the caret's shape and
//! place, the search highlight's boxes, the scrolls and re-indent the
//! engine asks for, and its messages for the status bar. What only the
//! workspace can do goes out as [`EditorEvent::Vim`].
//!
//! Nothing here runs with `vimEmulationEnabled` off: [`EditorView::vim_active`]
//! is false and the view keeps no state.

use super::{EditorEvent, EditorView};
use crate::vim::{self as app, Status};
use gpui::{px, App, ClipboardItem, Context, Pixels};
use std::ops::Range;
use weep_settings::CaretShape;
use weep_syntax::Language;
use weep_text::Buffer;
use weep_vim::{Effect, Key, Mode, Outcome, ScrollTo, Viewport, VimView};

/// The view's vim state while vim mode is on.
#[derive(Default)]
pub struct VimState {
    view: VimView,
    /// The key fed before this one (insert's and the command line's
    /// Ctrl+R read the clipboard with the next).
    last: Option<Key>,
    /// The last message or error (red) for the status bar's line, until
    /// the next key.
    message: Option<(String, bool)>,
    /// A message of several lines (`:reg`, `:marks`), shown over the
    /// status bar until the next key.
    output: Option<Vec<String>>,
}

impl EditorView {
    /// Whether vim mode acts in this view: on, and a view of its own (not
    /// Goto's preview, a hosted result, a bare preview), no rename running.
    pub fn vim_active(&self, cx: &App) -> bool {
        app::enabled(cx)
            && !self.read_only
            && !self.bare
            && self.embed.is_none()
            && self.rename.is_none()
    }

    pub fn vim_mode(&self) -> Mode {
        self.vim.as_ref().map_or(Mode::Normal, |s| s.view.mode())
    }

    /// A popup up that Escape closes before vim sees it (`crate::vim::route`).
    pub fn vim_popup_open(&self) -> bool {
        self.smart.any_popup()
            || self.macro_expansion.is_some()
            || self.interline.is_some()
            || self.snippet.is_some()
    }

    /// What the status bar shows of the mode.
    pub fn vim_status(&self, cx: &App) -> Option<Status> {
        if !self.vim_active(cx) {
            return None;
        }
        let fresh;
        let view = match &self.vim {
            Some(s) => &s.view,
            None => {
                fresh = VimView::new();
                &fresh
            }
        };
        let recording = cx
            .try_global::<app::VimGlobal>()
            .and_then(|g| g.vim.recording());
        Some(Status {
            mode: view.mode_name(),
            pending: view.pending_keys(),
            command_line: view.command_line().as_ref().map(app::command_line_text),
            recording,
        })
    }

    /// The last message (or error, `true`) and the lines of a long one.
    pub fn vim_message(&self) -> (Option<(String, bool)>, Option<Vec<String>>) {
        match &self.vim {
            Some(s) => (s.message.clone(), s.output.clone()),
            None => (None, None),
        }
    }

    /// The key fed last (Ctrl+R reads a register with the next).
    pub fn vim_last_key(&self) -> Option<Key> {
        self.vim.as_ref().and_then(|s| s.last)
    }

    /// A message (or error) of the workspace's for the status bar's line,
    /// as the engine's own are shown.
    pub fn vim_say(&mut self, text: String, error: bool, cx: &mut Context<Self>) {
        if let Some(state) = &mut self.vim {
            state.message = Some((text, error));
            cx.notify();
        }
    }

    /// The rows the view shows, for `H`, `M`, `L` and the scrolls.
    fn vim_viewport(&mut self, cx: &App) -> Viewport {
        self.sync_map(cx);
        let first = self.map.row_at(self.scroll_y.max(px(0.)) + self.top_inset);
        let top = self.map.at(first).0;
        Viewport {
            top,
            rows: self.rows_per_page().max(1),
        }
    }

    /// Feeds `key` to the engine (the clipboard's text read before, for
    /// a key that may put it): the view's own effects done here, the
    /// workspace's handed on as [`EditorEvent::Vim`].
    pub fn vim_feed(
        &mut self,
        key: Key,
        clipboard: Option<String>,
        cx: &mut Context<Self>,
    ) -> Outcome {
        let mut state = self.vim.take().unwrap_or_default();
        state.message = None;
        state.output = None;
        let path = self.path(cx).map(|p| p.to_string_lossy().into_owned());
        let viewport = self.vim_viewport(cx);
        let pairs = self.language(cx).is_some_and(Language::auto_pairs);
        let indenter = self.options.indenter;
        let read = move || clipboard.clone();
        let ctx = weep_vim::Context {
            file: path.as_deref(),
            viewport,
            clipboard: Some(&read),
            auto_pairs: pairs,
            indenter,
        };
        let before = self.document.read(cx).buffer.version();
        let scroll_before = self.scroll_y;
        let editable = {
            let doc = self.document.read(cx);
            doc.too_big().is_none() && !doc.is_read_only()
        };
        let outcome = if editable {
            let cursor = &mut self.cursor;
            let document = self.document.clone();
            let view = &mut state.view;
            app::with(cx, |vim, cx| {
                document.update(cx, |doc, cx| {
                    cursor.sync(&doc.buffer);
                    let mut out = Outcome::default();
                    doc.edit(cx, |buffer| out = vim.feed(view, buffer, cursor, &ctx, key));
                    out
                })
            })
        } else {
            // A read-only file moves but never changes: a key that would
            // edit is undone here and the read-only card shows.
            let mut buffer: Buffer = self.document.read(cx).buffer.clone();
            let saved = (state.view.clone(), self.cursor.clone());
            self.cursor.sync(&buffer);
            let view = &mut state.view;
            let cursor = &mut self.cursor;
            let out = app::with(cx, |vim, _| vim.feed(view, &mut buffer, cursor, &ctx, key));
            if buffer.version() != before {
                (state.view, self.cursor) = saved;
                self.refuse_edit(cx);
            }
            out
        };
        state.last = Some(key);
        let mut rest = Vec::new();
        let mut scroll = None;
        for effect in &outcome.effects {
            match effect {
                Effect::Scroll(rows) => scroll = Some(Err(*rows)),
                Effect::ScrollCaret(to) => scroll = Some(Ok(*to)),
                Effect::Message(text) => {
                    let (line, lines) = app::split_message(text);
                    state.message = Some((line, false));
                    state.output = lines;
                }
                Effect::Error(text) => state.message = Some((text.clone(), true)),
                Effect::ClipboardWrite(text) => {
                    cx.write_to_clipboard(ClipboardItem::new_string(text.clone()));
                    cx.emit(EditorEvent::Copied(text.clone()));
                }
                Effect::Beep | Effect::SearchHighlight(_) | Effect::OptionSet { .. } => {}
                Effect::Reindent(_) => {}
                other => rest.push(other.clone()),
            }
        }
        self.vim = Some(state);
        for effect in &outcome.effects {
            if let Effect::Reindent(rows) = effect {
                self.vim_reindent(rows.clone(), cx);
            }
        }
        if self.document.read(cx).buffer.version() != before {
            self.after_edit(cx);
        } else {
            self.after_move(cx);
        }
        match scroll {
            Some(Err(rows)) => self.vim_scroll(scroll_before, rows, cx),
            Some(Ok(to)) => self.vim_scroll_caret(to, cx),
            None => {}
        }
        if !rest.is_empty() {
            cx.emit(EditorEvent::Vim(rest));
        }
        cx.notify();
        outcome
    }

    /// Text from the text input with vim mode on: a typed char goes to the
    /// engine (insert and replace mode type it with the auto-pairs and the
    /// indenter, and keep it for `.` and a count; select mode replaces the
    /// selection), composed text in insert mode goes in as it is. Whether
    /// the text was taken here.
    pub(super) fn vim_typed(&mut self, text: &str, cx: &mut Context<Self>) -> bool {
        if !self.vim_active(cx) || self.marked.is_some() {
            return false;
        }
        let mut chars = text.chars();
        let single = matches!((chars.next(), chars.next()), (Some(_), None));
        let mode = self.vim_mode();
        if !single && matches!(mode, Mode::Insert | Mode::Replace) {
            return false;
        }
        let clipboard = self
            .vim
            .as_ref()
            .and_then(|s| s.last)
            .filter(|l| l.is_ctrl('r'))
            .and_then(|_| cx.read_from_clipboard())
            .and_then(|item| item.text());
        for c in text.chars() {
            self.vim_feed(Key::char(c), clipboard.clone(), cx);
        }
        if matches!(self.vim_mode(), Mode::Insert | Mode::Replace) {
            self.smart_typed(text, cx);
        }
        true
    }

    /// After a click or a drag changed the selection: a selection made in
    /// normal mode is visual mode, carets made in visual mode normal mode.
    pub(super) fn vim_observe(&mut self, cx: &mut Context<Self>) {
        if !self.vim_active(cx) {
            return;
        }
        let mut state = self.vim.take().unwrap_or_default();
        let cursor = &mut self.cursor;
        let document = self.document.clone();
        let view = &mut state.view;
        app::with(cx, |vim, cx| {
            document.update(cx, |doc, _| {
                cursor.sync(&doc.buffer);
                vim.observe(view, &mut doc.buffer, cursor);
            })
        });
        self.vim = Some(state);
        cx.notify();
    }

    /// Each frame: vim mode switched off drops the view's state.
    pub(super) fn vim_frame(&mut self, cx: &App) {
        if self.vim.is_some() && !self.vim_active(cx) {
            self.vim = None;
        }
    }

    /// The caret vim's mode draws, and whether it blinks: a block in
    /// normal, visual and operator-pending mode, still; a bar in insert and
    /// select mode, blinking as `editor.caretBlinkingEnabled` says; a line
    /// under the cell for `r` and replace mode. None with vim mode off.
    pub(super) fn vim_caret(&self, blink: bool, cx: &App) -> Option<(CaretShape, bool)> {
        if !self.vim_active(cx) {
            return None;
        }
        let shape = self
            .vim
            .as_ref()
            .map_or(weep_vim::CaretShape::Block, |s| s.view.caret_shape());
        Some(match shape {
            weep_vim::CaretShape::Block => (CaretShape::Block, false),
            weep_vim::CaretShape::Bar => (CaretShape::Line, blink),
            weep_vim::CaretShape::Underline => (CaretShape::Underline, blink),
        })
    }

    /// Where the block carets stand in visual and select mode (inside the
    /// selection, on the char each covers); None elsewhere, the carets
    /// being the selections' heads.
    pub(super) fn vim_caret_offsets(&self, cx: &App) -> Option<Vec<usize>> {
        if !self.vim_active(cx) {
            return None;
        }
        let state = self.vim.as_ref()?;
        matches!(state.view.mode(), Mode::Visual(_) | Mode::Select(_))
            .then(|| state.view.carets(&self.cursor))
    }

    /// The search highlight's matches in the rows in view (`hlsearch`) and
    /// the one incsearch or `:s///c` is on, as the find bar's boxes.
    pub(super) fn vim_boxes(&mut self, cx: &App) -> Vec<Range<usize>> {
        if !self.vim_active(cx) {
            return Vec::new();
        }
        let Some(state) = &self.vim else {
            return Vec::new();
        };
        let preview = state.view.preview();
        let first = self.map.row_at(self.scroll_y.max(px(0.)));
        let last = self
            .map
            .row_at(self.scroll_y.max(px(0.)) + self.last_bounds.size.height);
        let rows = self.map.at(first).0..self.map.at(last).0 + 1;
        let buffer = &self.document.read(cx).buffer;
        let mut boxes = cx
            .try_global::<app::VimGlobal>()
            .map(|g| g.vim.highlights(buffer, rows))
            .unwrap_or_default();
        boxes.extend(preview);
        boxes
    }

    /// Ctrl+E, Ctrl+Y, Ctrl+D and the other scrolls: `rows` display rows
    /// from where the view was before the key (the caret already where Vim
    /// puts it, so the caret's margins do not pull the view back).
    fn vim_scroll(&mut self, from: Pixels, rows: isize, cx: &App) {
        let max = self.max_scroll_y(cx);
        let lh = self.line_height();
        self.scroll_y = (from + lh * rows as f32).clamp(self.min_scroll_y(), max);
    }

    /// `zt`, `zz`, `zb`: the caret's row at the view's top, middle or bottom.
    fn vim_scroll_caret(&mut self, to: ScrollTo, cx: &App) {
        self.sync_map(cx);
        let lh = self.line_height();
        let point = self.cursor_position(cx);
        let top = self.map.top(self.map.display_row(point.row, point.column));
        let height = self.last_bounds.size.height;
        let y = match to {
            ScrollTo::Top => top - self.top_inset,
            ScrollTo::Center => top - (height - lh) / 2.,
            ScrollTo::Bottom => top + lh - height,
        };
        let max = self.max_scroll_y(cx);
        self.scroll_y = y.clamp(self.min_scroll_y(), max);
    }

    /// `=`: the rows re-indented by their brackets (`crate::vim::reindent`),
    /// the caret on the first row's first non-blank.
    fn vim_reindent(&mut self, rows: Range<usize>, cx: &mut Context<Self>) {
        let edits = {
            let buffer = &self.document.read(cx).buffer;
            // The rows above that decide are near: a screenful back is enough.
            let from = rows.start.saturating_sub(200);
            let end = rows.end.min(buffer.line_count());
            let lines: Vec<String> = (from..end).map(|r| buffer.line(r)).collect();
            let refs: Vec<&str> = lines
                .iter()
                .map(|l| l.trim_end_matches(['\n', '\r']))
                .collect();
            let unit = buffer.indent.unit();
            app::reindent(&refs, rows.start - from..end - from, &unit)
                .into_iter()
                .map(|(i, indent)| {
                    let row = i + from;
                    let start = buffer.line_to_char(row);
                    let old = refs[i]
                        .chars()
                        .take_while(|c| *c == ' ' || *c == '\t')
                        .count();
                    (start..start + old, indent)
                })
                .collect::<Vec<_>>()
        };
        if edits.is_empty() {
            return;
        }
        let first = rows.start;
        self.edit(cx, |cur, buffer| {
            cur.replace_ranges_in_place(buffer, edits);
            let line = buffer.line(first);
            let blank = line.chars().take_while(|c| *c == ' ' || *c == '\t').count();
            let at = buffer.line_to_char(first) + blank;
            cur.set_cursor(buffer, at);
        });
    }
}
