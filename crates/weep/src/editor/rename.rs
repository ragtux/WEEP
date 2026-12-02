//! The inline rename (`rename`) in Fleet's form (M10, the rename-forms lane;
//! `docs/fleet-probe.md`, "M10 forms: rename"): the name is edited in the
//! text itself, by the editor's own typing, inside a frame with a halo, and
//! a pill after the line reads "Renaming 'index'", "3 usages" and a
//! settings mark. The other occurrences keep the old name, in the
//! word-under-caret wash, until Enter.
//!
//! What the rename is on the buffer (the name's range through the edit
//! log, the other occurrences, when it stops holding, putting the old name
//! back) is `weep_text::Rename`, tested on its own. The workspace
//! (`workspace/smart/rename.rs`) holds what the server needs, keeps the
//! typed name from the server meanwhile and asks for the edit on Enter.
//!
//! Keys while it runs: Enter asks for the rename ([`RenameEvent::Confirm`]);
//! Escape first drops the name's selection, then ends it; the caret keys
//! stop at the name's ends; Up, Down, Tab and the line commands do nothing.
//! A caret that leaves the name (a click elsewhere, another caret), an edit
//! outside it, an undo past its start or the focus leaving the editor end
//! it with the typed text kept, as Fleet's Escape does.

use super::*;
use crate::theme::metrics::{
    RENAME_BORDER, RENAME_HALO, RENAME_HALO_ALPHA, RENAME_OUTSET, RENAME_PILL_FONT,
    RENAME_PILL_GAP, RENAME_PILL_HEIGHT, RENAME_PILL_ICON, RENAME_PILL_PAD, RENAME_PILL_PAD_END,
    RENAME_PILL_TEXT_GAP,
};
use gpui::{quad, BorderStyle, Subscription};
use weep_text::Rename;

/// What the editor tells the workspace about its rename.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RenameEvent {
    /// Enter, with a name other than the old one: the old name is to be
    /// put back ([`EditorView::restore_rename`]) and the server asked.
    Confirm,
    /// It ended without being done.
    Ended,
    /// A click on the pill's settings mark.
    OpenSettings,
}

/// A view's inline rename while it runs.
pub(super) struct Renaming {
    text: Rename,
    /// Where the last frame drew the pill's settings mark.
    mark: Option<Bounds<Pixels>>,
    _blur: Subscription,
}

/// The pill's texts, shaped for a frame.
pub(super) struct Pill {
    row: usize,
    description: ShapedLine,
    usages: ShapedLine,
}

/// The pill's words (Fleet's, `rename-open-81.png`: "Renaming 'index'",
/// "3 usages"; "0 usages" for none, `rename-f2-selected.png`).
pub fn pill_words(old: &str, usages: usize) -> (String, String) {
    let noun = if usages == 1 { "usage" } else { "usages" };
    (format!("Renaming '{old}'"), format!("{usages} {noun}"))
}

impl EditorView {
    /// Starts a rename of the name at the chars `name`, the name selected
    /// or not (`rename.selectOnRename`). It ends when the editor loses the
    /// focus.
    pub fn start_rename(
        &mut self,
        name: Range<usize>,
        select: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.close_smart_popups(cx);
        self.snippet = None;
        let mut text = None;
        self.go(cx, |c, b| text = Some(Rename::start(b, c, name, select)));
        let Some(text) = text else {
            return;
        };
        let blur = cx.on_blur(&self.focus_handle, window, |this, _, cx| {
            this.leave_rename(cx);
        });
        self.rename = Some(Renaming {
            text,
            mark: None,
            _blur: blur,
        });
        self.after_move(cx);
    }

    /// The server's other occurrences of the symbol, as chars of the text
    /// the rename started on.
    pub fn set_rename_entries(&mut self, others: Vec<Range<usize>>, cx: &mut Context<Self>) {
        let doc = self.document.read(cx);
        if let Some(renaming) = self.rename.as_mut() {
            renaming.text.set_others(&doc.buffer, others);
            cx.notify();
        }
    }

    /// Whether a rename runs in this view.
    pub fn is_renaming(&self) -> bool {
        self.rename.is_some()
    }

    /// Ends the rename quietly, the text as it is (the workspace's doing).
    pub fn end_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            cx.notify();
        }
    }

    /// Ends the rename and tells the workspace.
    pub fn leave_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            cx.emit(EditorEvent::Rename(RenameEvent::Ended));
            cx.notify();
        }
    }

    /// The rename, if it still holds; one that no longer does ends.
    fn live_rename(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(renaming) = self.rename.as_mut() else {
            return false;
        };
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        renaming.text.sync(&doc.buffer);
        if renaming.text.lost(&self.cursor.selections()).is_some() {
            self.leave_rename(cx);
            return false;
        }
        true
    }

    /// Enter's first step: the old name back where it was, the rename's
    /// own steps off the undo stack, and the rename over. The typed name
    /// when the text is the one it started on again; `None` when it is not
    /// (it lost track, or nothing was typed).
    pub fn restore_rename(&mut self, cx: &mut Context<Self>) -> Option<String> {
        let mut renaming = self.rename.take()?;
        let typed = {
            let doc = self.document.read(cx);
            renaming.text.sync(&doc.buffer);
            renaming.text.typed(&doc.buffer)
        };
        let mut restored = false;
        self.edit(cx, |c, b| restored = renaming.text.restore(b, c));
        if restored {
            // The caret at the name's end, which the server's edit moves to
            // the new name's (Fleet: `auto-rename-enter.png`, 25:19).
            let end = renaming.text.name().end;
            self.go(cx, |c, b| c.set_cursor(b, end));
        }
        self.after_edit(cx);
        restored.then_some(typed)
    }

    /// The name's range and the other occurrences, for the element's boxes.
    pub(super) fn rename_boxes(
        &mut self,
        cx: &mut Context<Self>,
    ) -> Option<(Range<usize>, Vec<Range<usize>>)> {
        if !self.live_rename(cx) {
            return None;
        }
        let renaming = self.rename.as_ref()?;
        Some((renaming.text.name(), renaming.text.others().to_vec()))
    }

    /// The symbol's other occurrences while it is being renamed: the
    /// server's, or none until it answers. Never those of its text.
    pub(super) fn rename_entries(&self, _cx: &App) -> Option<Vec<Range<usize>>> {
        let renaming = self.rename.as_ref()?;
        Some(renaming.text.others().to_vec())
    }

    /// The pill's texts for this frame: in the UI face (Fleet), or on the
    /// grid's cells (tui).
    pub(super) fn rename_pill(
        &self,
        tm: &TextMetrics,
        window: &mut Window,
        cx: &App,
    ) -> Option<Pill> {
        let renaming = self.rename.as_ref()?;
        let buffer = &self.document.read(cx).buffer;
        let row = buffer.offset_to_point(renaming.text.name().start).row;
        let (description, usages) = pill_words(renaming.text.old(), renaming.text.others().len());
        let theme = cx.global::<Theme>();
        let zoom = cx.global::<Metrics>().zoom;
        let shape = |text: String, color: Hsla, window: &mut Window| match tm.cell {
            Some(_) => shape_glyph(&text, color, theme, tm.font_size, &self.options, window),
            None => {
                let font = Font {
                    family: theme.ui_font.clone(),
                    features: FontFeatures::default(),
                    fallbacks: None,
                    weight: FontWeight::NORMAL,
                    style: FontStyle::Normal,
                };
                let text = SharedString::from(text);
                window.text_system().shape_line(
                    text.clone(),
                    px(RENAME_PILL_FONT * zoom),
                    &[TextRun {
                        len: text.len(),
                        font,
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
            }
        };
        Some(Pill {
            row,
            description: shape(description, theme.rename_postline_description, window),
            usages: shape(usages, theme.rename_postline_usages, window),
        })
    }

    /// A click on the pill's settings mark: `true` when it was one.
    fn rename_mark_click(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) -> bool {
        let on_mark = self
            .rename
            .as_ref()
            .and_then(|r| r.mark)
            .is_some_and(|b| b.contains(&position));
        if on_mark {
            cx.emit(EditorEvent::Rename(RenameEvent::OpenSettings));
        }
        on_mark
    }

    /// The caret keys stop at the name's ends (Fleet: Home goes to its
    /// start, Right at its end stays): every selection kept inside it.
    pub(super) fn confine_rename(&mut self, cx: &App) {
        let Some(renaming) = self.rename.as_mut() else {
            return;
        };
        let doc = self.document.read(cx);
        self.cursor.sync(&doc.buffer);
        renaming.text.sync(&doc.buffer);
        if self.cursor.has_multiple() {
            return;
        }
        let confined = renaming.text.confine(self.cursor.selection);
        if confined != self.cursor.selection {
            self.cursor
                .select(&doc.buffer, confined.anchor, confined.head);
        }
    }

    /// Select All during a rename: the name, the one caret on it (estimate:
    /// Fleet's form not seen; a text field's Select All takes its text).
    fn rename_select_all(&mut self, cx: &mut Context<Self>) {
        if !self.live_rename(cx) {
            return;
        }
        let Some(name) = self.rename.as_ref().map(|r| r.text.name()) else {
            return;
        };
        let doc = self.document.read(cx);
        self.cursor.clear_extra();
        self.cursor.select(&doc.buffer, name.start, name.end);
        cx.notify();
    }

    /// The keys typed between F2 and the rename opening, which the
    /// workspace held: typed into the name now as they would have been
    /// (over the name when it opened selected), then Enter when one came.
    pub fn type_into_rename(
        &mut self,
        typed: &str,
        enter: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for c in typed.chars() {
            if !self.live_rename(cx) {
                return;
            }
            let mut buf = [0u8; 4];
            self.replace_text_in_range(None, c.encode_utf8(&mut buf), window, cx);
        }
        if enter {
            self.rename_enter(cx);
        }
    }

    /// Enter: the rename is asked for, or ends when the name is the old one.
    fn rename_enter(&mut self, cx: &mut Context<Self>) {
        if !self.live_rename(cx) {
            return;
        }
        let changed = self.rename.as_ref().is_some_and(|r| {
            let buffer = &self.document.read(cx).buffer;
            r.text.typed(buffer).trim() != r.text.old()
        });
        if changed {
            cx.emit(EditorEvent::Rename(RenameEvent::Confirm));
        } else {
            self.leave_rename(cx);
        }
    }

    /// Escape: the name's selection goes first, then the rename (Fleet,
    /// `rename-escape-1-drops-selection.png`).
    fn rename_escape(&mut self, cx: &mut Context<Self>) {
        if !self.live_rename(cx) {
            return;
        }
        let dropped = match &self.rename {
            Some(r) => {
                let doc = self.document.read(cx);
                r.text.drop_selection(&doc.buffer, &mut self.cursor)
            }
            None => false,
        };
        if dropped {
            cx.notify();
        } else {
            self.leave_rename(cx);
        }
    }

    /// The editor's element wrapped for a running rename: its keys are
    /// caught before the editor's own.
    pub(super) fn wrap_for_rename(&mut self, el: gpui::Div, cx: &mut Context<Self>) -> gpui::Div {
        if !self.live_rename(cx) {
            return el;
        }
        macro_rules! nothing {
            ($el:expr, $($action:ty),* $(,)?) => {
                $el$(.capture_action(cx.listener(|_, _: &$action, _, cx| cx.stop_propagation())))*
            };
        }
        let el = nothing!(
            el,
            MoveUp,
            MoveDown,
            SelectUp,
            SelectDown,
            PageUp,
            PageDown,
            SelectPageUp,
            SelectPageDown,
            Tab,
            Outdent,
            NewlineAbove,
            NewlineBelow,
            AddCaretAbove,
            AddCaretBelow,
            RenameSymbol,
            CompleteStatement,
        );
        el.capture_action(cx.listener(|this, _: &Newline, _, cx| {
            cx.stop_propagation();
            this.rename_enter(cx);
        }))
        .capture_action(cx.listener(|this, _: &Cancel, _, cx| {
            cx.stop_propagation();
            this.rename_escape(cx);
        }))
        // Select All takes the name, as a field's would: the whole document
        // selected and typed over ended the rename with the file replaced.
        .capture_action(cx.listener(|this, _: &SelectAll, _, cx| {
            cx.stop_propagation();
            this.rename_select_all(cx);
        }))
        .capture_any_mouse_down(cx.listener(|this, e: &MouseDownEvent, _, cx| {
            if e.button == MouseButton::Left && this.rename_mark_click(e.position, cx) {
                cx.stop_propagation();
            }
        }))
    }
}

/// The rename's frame round the name and its pill after the line, over the
/// rows as painted. `text_x` is where unwrapped rows' text starts.
pub(super) fn paint_rename(
    editor: &Entity<EditorView>,
    prepaint: &Prepaint,
    bounds: Bounds<Pixels>,
    text_x: Pixels,
    text_mask: ContentMask<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(pill) = &prepaint.rename_pill else {
        return;
    };
    let theme = cx.global::<Theme>().clone();
    let m = *cx.global::<Metrics>();
    let tm = prepaint.tm;
    let lh = px(tm.line_height);
    let tui = tm.cell.is_some();
    let stroke = px(skin::stroke(window, &m));
    let mut mark = None;
    window.with_content_mask(Some(text_mask), |window| {
        for laid in &prepaint.rows {
            let y = bounds.origin.y + prepaint.map.top(laid.display) - prepaint.scroll_y;
            let row_text_x = if laid.continuation {
                text_x + px(tm.wrap_indent)
            } else {
                text_x
            };
            for (range, kind) in &laid.boxes {
                if *kind != BoxKind::Rename {
                    continue;
                }
                let x0 = row_text_x + laid.shaped.x_for_index(range.start);
                let x1 = row_text_x + laid.shaped.x_for_index(range.end);
                let x1 = if x1 <= x0 {
                    x0 + prepaint.space_width.min(px(2.))
                } else {
                    x1
                };
                if tui {
                    // No frame on the grid: a stroke along the bottom of the
                    // name's cells.
                    let x1 = x1.max(x0 + prepaint.space_width);
                    fill_cells(
                        window,
                        x0,
                        x1,
                        y + lh - stroke,
                        stroke,
                        theme.rename_current_border,
                    );
                    continue;
                }
                // Fleet's frame (`rename-open-81.png`): 1 px on the row's
                // first and last pixel rows and 1 px outside the name's
                // cells, with 2 px of halo outside it; the inside is left as
                // it is (the selection, or the line's wash).
                let outset = px(RENAME_OUTSET * m.zoom);
                let frame = Bounds::from_corners(point(x0 - outset, y), point(x1 + outset, y + lh));
                let halo = px(RENAME_HALO * m.zoom);
                window.paint_quad(quad(
                    frame.dilate(halo),
                    Corners::all(px(tm.occurrence_radius) + halo),
                    gpui::transparent_black(),
                    halo,
                    theme.rename_current_border.opacity(RENAME_HALO_ALPHA),
                    BorderStyle::Solid,
                ));
                window.paint_quad(quad(
                    frame,
                    Corners::all(px(tm.occurrence_radius)),
                    gpui::transparent_black(),
                    crate::theme::device_line(window, RENAME_BORDER * m.zoom),
                    theme.rename_current_border,
                    BorderStyle::Solid,
                ));
            }
            // The pill after the line's last char, on its last row.
            if laid.row != pill.row || laid.continues || laid.folded.is_some() {
                continue;
            }
            let end = row_text_x + laid.shaped.width;
            mark = Some(if tui {
                paint_pill_tui(pill, end, y, prepaint, &theme, window, cx)
            } else {
                paint_pill(pill, end, y, lh, &m, &theme, window, cx)
            });
        }
    });
    editor.update(cx, |e, _| {
        if let Some(r) = e.rename.as_mut() {
            r.mark = mark;
        }
    });
}

/// Fleet's pill, its left edge `RENAME_PILL_GAP` after `end`; the settings
/// mark's bounds.
#[allow(clippy::too_many_arguments)]
fn paint_pill(
    pill: &Pill,
    end: Pixels,
    y: Pixels,
    lh: Pixels,
    m: &Metrics,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Bounds<Pixels> {
    let z = m.zoom;
    let h = px(RENAME_PILL_HEIGHT * z);
    let pad = px(RENAME_PILL_PAD * z);
    let gap = px(RENAME_PILL_TEXT_GAP * z);
    let icon = px(RENAME_PILL_ICON * z);
    let left = end + px(RENAME_PILL_GAP * z);
    let top = y + (lh - h) / 2.;
    let end_pad = px(RENAME_PILL_PAD_END * z);
    let width = pad + pill.description.width + gap + pill.usages.width + gap + icon + end_pad;
    let bounds = Bounds::new(point(left, top), size(width, h));
    window.paint_quad(quad(
        bounds,
        Corners::all(h / 2.),
        theme.rename_postline_bg,
        crate::theme::device_line(window, z),
        theme.rename_postline_border,
        BorderStyle::Solid,
    ));
    let mut x = left + pad;
    let _ = pill
        .description
        .paint(point(x, top), h, TextAlign::Left, None, window, cx);
    x += pill.description.width + gap;
    let _ = pill
        .usages
        .paint(point(x, top), h, TextAlign::Left, None, window, cx);
    x += pill.usages.width + gap;
    let mark = Bounds::new(point(x, top + (h - icon) / 2.), size(icon, icon));
    let _ = window.paint_svg(
        mark,
        "icons/expui/general/settings.svg".into(),
        None,
        gpui::TransformationMatrix::unit(),
        theme.rename_postline_border,
        cx,
    );
    mark
}

/// The tui pill: a cell after the line, then the two texts and the mark on
/// cells in the pill's background.
fn paint_pill_tui(
    pill: &Pill,
    end: Pixels,
    y: Pixels,
    prepaint: &Prepaint,
    theme: &Theme,
    window: &mut Window,
    cx: &mut App,
) -> Bounds<Pixels> {
    let w = prepaint.space_width;
    let lh = px(prepaint.tm.line_height);
    let left = end + w;
    // A cell in, a cell between the texts and before the mark, the mark's
    // cell and a cell out.
    let width = w * 5. + pill.description.width + pill.usages.width;
    fill_cells(window, left, left + width, y, lh, theme.rename_postline_bg);
    let mut x = left + w;
    let _ = pill
        .description
        .paint(point(x, y), lh, TextAlign::Left, None, window, cx);
    x += pill.description.width + w;
    let _ = pill
        .usages
        .paint(point(x, y), lh, TextAlign::Left, None, window, cx);
    x += pill.usages.width + w;
    let side = w.min(lh);
    let mark = Bounds::new(point(x, y + (lh - side) / 2.), size(side, side));
    let _ = window.paint_svg(
        mark,
        "icons/expui/general/settings.svg".into(),
        None,
        gpui::TransformationMatrix::unit(),
        theme.rename_postline_border,
        cx,
    );
    mark
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pill_counts_the_usages() {
        assert_eq!(
            pill_words("index", 3),
            ("Renaming 'index'".to_string(), "3 usages".to_string())
        );
        assert_eq!(pill_words("total", 0).1, "0 usages");
        assert_eq!(pill_words("x", 1).1, "1 usage");
    }
}
