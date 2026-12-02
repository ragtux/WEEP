//! M10: the editor's side of Fleet's file states (`file_states.rs`): edits
//! to a read-only file are refused and bring up the card under the caret's
//! line until the caret moves; a file too big to read shows the empty state
//! in place of the editor.

use super::*;
use gpui::AnyElement;

impl EditorView {
    /// Whether the document refuses edits: a read-only file (the card comes
    /// up) or one too big to have been read.
    pub(super) fn refuse_edit(&mut self, cx: &mut Context<Self>) -> bool {
        let doc = self.document.read(cx);
        if doc.too_big().is_some() {
            return true;
        }
        if !doc.is_read_only() {
            return false;
        }
        let head = self.with_buffer(cx, |c, _| c.selection.head);
        self.read_only_hint = Some(head);
        cx.notify();
        true
    }

    /// The card, while it is up: its top on the caret line's bottom, its
    /// left edge at the text column's start.
    pub(super) fn render_read_only_hint(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let shown_at = self.read_only_hint?;
        let head = self.with_buffer(cx, |c, _| c.selection.head);
        if head != shown_at || !self.document.read(cx).is_read_only() {
            self.read_only_hint = None;
            return None;
        }
        let caret = self.char_bounds(head, true, window, cx);
        let x = self.text_offset() + px(self.tm.gutter_width) - self.scroll_x;
        let lh = self.line_height();
        let theme = cx.global::<Theme>();
        let m = *cx.global::<Metrics>();
        let at = point(x.max(px(0.)), caret.origin.y + lh);
        Some(if Skin::current(cx) == Skin::Tui {
            crate::file_states::read_only_card_tui(at, theme, m, Cell::current(cx))
        } else {
            crate::file_states::read_only_card(at, theme, &m)
        })
    }

    /// The big-file empty state when the document was too big to read.
    pub(super) fn render_big_file(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let doc = self.document.read(cx);
        let bytes = doc.too_big()?;
        let path = doc.path.clone()?;
        let focused = self.focus_handle.is_focused(window);
        let tui = (Skin::current(cx) == Skin::Tui).then(|| Cell::current(cx));
        let theme = cx.global::<Theme>();
        let m = cx.global::<Metrics>();
        let state = crate::file_states::big_file(path, bytes, focused, tui, theme, m);
        Some(
            div()
                .key_context("Editor")
                .track_focus(&self.focus_handle)
                .on_mouse_down(
                    gpui::MouseButton::Left,
                    cx.listener(|this, _, window, cx| this.focus_handle.focus(window, cx)),
                )
                .size_full()
                .child(state)
                .into_any_element(),
        )
    }
}
