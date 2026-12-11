//! A list in the Goto popup's frame (M7): the usages of a symbol
//! (`find-usages`) and the targets of a declaration with several, each a
//! row with an icon, a text and a right-aligned `file:line`; Up and Down
//! move, Enter opens, Escape closes, a click opens. The frame and the rows
//! are the Goto panel's measurements (batch 6); that Fleet lists usages in
//! this frame is an estimate (batch 12 has not run).
//!
//! Its switcher form is Ctrl+Tab's "Switch Files" (`switcher.rs`):
//! centred in the window and as wide as its longest name, no count, each
//! row with a × that closes its file (Delete the selected one's), and,
//! opened with Ctrl held, letting go of Ctrl opens the selected row.

use crate::actions::{
    PopupCancel, PopupConfirm, PopupDelete, PopupDown, PopupPageDown, PopupPageUp, PopupUp,
};
use crate::assets::icon;
use crate::scrollbar::{popup_list, popup_max_height};
use crate::skin::{self, Cell, RowScroll, Skin};
use crate::theme::{Metrics, Theme};
use gpui::{
    deferred, div, point, prelude::*, px, AnyElement, App, BoxShadow, Context, Div, ElementId,
    EventEmitter, FocusHandle, Focusable, FontWeight, HighlightStyle, Hsla, ModifiersChangedEvent,
    Pixels, Render, ScrollHandle, SharedString, Stateful, StyledText, Window,
};
use std::ops::Range;

#[derive(Clone, Debug)]
pub struct ListRow {
    pub icon: Option<&'static str>,
    pub text: SharedString,
    /// After the text, in the secondary colour (a usage's line).
    pub detail: Option<SharedString>,
    /// Right-aligned, in the secondary colour (`file:line`).
    pub right: Option<SharedString>,
    /// The switcher's file has unsaved changes: a dot where its × is.
    pub dirty: bool,
}

#[derive(Clone, Debug)]
pub enum ListPopupEvent {
    Open(usize),
    Cancel,
    /// The switcher form's × or Delete: close this row's file, the list
    /// staying.
    Close(usize),
}

pub struct ListPopup {
    title: SharedString,
    rows: Vec<ListRow>,
    selected: usize,
    focus_handle: FocusHandle,
    scroll: ScrollHandle,
    tui_scroll: RowScroll,
    /// The switcher form (Ctrl+Tab's "Switch Files").
    switcher: Option<Switcher>,
}

/// The switcher form: whether letting go of Ctrl opens.
#[derive(Clone, Copy)]
struct Switcher {
    /// Opened with Ctrl (Alt, Cmd) held: its release opens the selection.
    hold: bool,
    /// A row was opened or the list cancelled: nothing more is emitted.
    done: bool,
    /// The first frame has looked for a release that came before it.
    looked: bool,
}

impl EventEmitter<ListPopupEvent> for ListPopup {}

impl Focusable for ListPopup {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl ListPopup {
    pub fn new(title: impl Into<SharedString>, rows: Vec<ListRow>, cx: &mut Context<Self>) -> Self {
        ListPopup {
            title: title.into(),
            rows,
            selected: 0,
            focus_handle: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            tui_scroll: RowScroll::default(),
            switcher: None,
        }
    }

    /// The switcher form; `hold`: letting go of the held keys opens the
    /// selected row (`switcher::released`).
    pub fn switcher(mut self, hold: bool, selected: usize) -> Self {
        self.switcher = Some(Switcher {
            hold,
            done: false,
            looked: false,
        });
        self.selected = selected.min(self.rows.len().saturating_sub(1));
        self
    }

    /// Row `ix` gone (its file closed), the selection staying on the row
    /// it was on, or the one that took its place.
    pub fn remove_row(&mut self, ix: usize, cx: &mut Context<Self>) {
        if ix >= self.rows.len() {
            return;
        }
        self.rows.remove(ix);
        if self.selected > ix || self.selected >= self.rows.len() {
            self.selected = self.selected.saturating_sub(1);
        }
        cx.notify();
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Delete in the switcher: the selected row's file closes.
    fn delete(&mut self, _: &PopupDelete, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected < self.rows.len() {
            cx.emit(ListPopupEvent::Close(self.selected));
        }
    }

    /// One row on or back, wrapping: Ctrl+Tab again while it shows.
    pub fn step_selection(&mut self, forward: bool, cx: &mut Context<Self>) {
        self.step(if forward { 1 } else { -1 }, true, cx);
    }

    /// Emits `event` once in the switcher form (a release after Enter
    /// would open a second time).
    fn emit_once(&mut self, event: ListPopupEvent, cx: &mut Context<Self>) {
        if let Some(s) = &mut self.switcher {
            if s.done {
                return;
            }
            s.done = true;
        }
        cx.emit(event);
    }

    /// Whether the switcher waits for the held keys' release.
    fn holds(&self) -> bool {
        self.switcher.as_ref().is_some_and(|s| s.hold && !s.done)
    }

    /// The held keys let go: the selected row opens. On the focused card,
    /// as gpui hands a modifier change only along the focus's path.
    fn modifiers_changed(
        &mut self,
        e: &ModifiersChangedEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.holds() && crate::switcher::released(&e.modifiers) {
            self.open_selected(cx);
        }
    }

    fn open_selected(&mut self, cx: &mut Context<Self>) {
        let ix = self.selected;
        if ix < self.rows.len() {
            self.emit_once(ListPopupEvent::Open(ix), cx);
        }
    }

    /// A Ctrl let go before the card was drawn (a quick Ctrl+Tab) went
    /// along the editor's path, not the card's: looked for once, at its
    /// first frame. Later the card hears every change itself, and the
    /// window's modifiers are not read again (a resize on X11 can leave
    /// them stale).
    fn released_before(&mut self, window: &Window, cx: &mut Context<Self>) {
        let Some(s) = &mut self.switcher else {
            return;
        };
        if std::mem::replace(&mut s.looked, true) {
            return;
        }
        if self.holds() && crate::switcher::released(&window.modifiers()) {
            cx.defer_in(window, |this, _, cx| this.open_selected(cx));
        }
    }

    fn step(&mut self, delta: isize, wrap: bool, cx: &mut Context<Self>) {
        if self.rows.is_empty() {
            return;
        }
        let len = self.rows.len() as isize;
        let next = if wrap {
            (self.selected as isize + delta).rem_euclid(len)
        } else {
            (self.selected as isize + delta).clamp(0, len - 1)
        };
        self.selected = next as usize;
        self.scroll.scroll_to_item(self.selected);
        cx.notify();
    }

    fn up(&mut self, _: &PopupUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-1, true, cx);
    }

    fn down(&mut self, _: &PopupDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(1, true, cx);
    }

    fn page_up(&mut self, _: &PopupPageUp, _: &mut Window, cx: &mut Context<Self>) {
        self.step(-10, false, cx);
    }

    fn page_down(&mut self, _: &PopupPageDown, _: &mut Window, cx: &mut Context<Self>) {
        self.step(10, false, cx);
    }

    fn confirm(&mut self, _: &PopupConfirm, _: &mut Window, cx: &mut Context<Self>) {
        if self.selected < self.rows.len() {
            self.emit_once(ListPopupEvent::Open(self.selected), cx);
        }
    }

    fn cancel(&mut self, _: &PopupCancel, _: &mut Window, cx: &mut Context<Self>) {
        self.emit_once(ListPopupEvent::Cancel, cx);
    }
}

impl Render for ListPopup {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if Skin::current(cx) == Skin::Tui {
            return self.render_tui(window, cx);
        }
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let selected = self.selected;
        self.released_before(window, cx);
        let switcher = self.switcher.is_some();
        let rows: Vec<_> = self
            .rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                let is_selected = ix == selected;
                let row_h = if switcher {
                    m.switcher_row_highlight
                } else {
                    m.goto_row_pitch
                };
                div()
                    .id(ElementId::NamedInteger("list-row".into(), ix as u64))
                    .h(px(row_h))
                    .flex()
                    .items_center()
                    .px(px(m.popup_row_pad_x))
                    .rounded(px(m.popup_row_radius))
                    .cursor_pointer()
                    .when(is_selected, |d| d.bg(theme.list_bg_focused))
                    .when(!is_selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.selected = ix;
                        this.emit_once(ListPopupEvent::Open(ix), cx);
                    }))
                    .children(row.icon.map(|path| {
                        div()
                            .flex_shrink_0()
                            .mr(px(m.popup_row_icon_gap))
                            .child(icon(path, m.icon_size, theme.icon_secondary))
                    }))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(if is_selected {
                                theme.list_text_focused
                            } else {
                                theme.list_text
                            })
                            .child(row.text.clone()),
                    )
                    .children(row.detail.clone().map(|d| {
                        div()
                            .ml(px(m.popup_row_icon_gap))
                            .min_w_0()
                            .overflow_hidden()
                            .text_color(theme.list_text_secondary)
                            .child(crate::label::fitted(d))
                    }))
                    .child(div().flex_1().min_w(px(if switcher {
                        m.switcher_close_gap
                    } else {
                        m.popup_row_icon_gap
                    })))
                    .children(row.right.clone().map(|r| {
                        div()
                            .flex_shrink_0()
                            .text_color(theme.list_text_secondary)
                            .child(r)
                    }))
                    // The switcher's ×, VS Code's way (the owner's ask): a file
                    // with unsaved changes has a dot in its place, selected or
                    // not, the × showing while the pointer is on the row; a
                    // saved file's × shows on the selected or hovered row.
                    .when(switcher, |d| {
                        let dirty = row.dirty;
                        d.group("switch-row").child(
                            div()
                                .size(px(m.icon_size))
                                .flex_shrink_0()
                                .relative()
                                .when(dirty, |d| {
                                    d.child(
                                        div()
                                            .absolute()
                                            .inset_0()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .group_hover("switch-row", |s| s.invisible())
                                            .child(div().size(px(m.dirty_dot)).rounded_full().bg(
                                                if is_selected {
                                                    theme.list_text_focused
                                                } else {
                                                    theme.list_text
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .id(ElementId::NamedInteger("row-close".into(), ix as u64))
                                        .absolute()
                                        .inset_0()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .rounded(px(3. * m.zoom))
                                        .when(!is_selected || dirty, |d| {
                                            d.invisible().group_hover("switch-row", |s| s.visible())
                                        })
                                        .group("row-close")
                                        .hover(|s| s.bg(theme.ghost_hovered))
                                        .on_click(cx.listener(move |_, _, _, cx| {
                                            cx.stop_propagation();
                                            cx.emit(ListPopupEvent::Close(ix));
                                        }))
                                        .child(
                                            icon(
                                                "expui/general/closeSmall",
                                                m.icon_size,
                                                if is_selected {
                                                    theme.list_text_focused
                                                } else {
                                                    theme.tab_close_icon
                                                },
                                            )
                                            .group_hover("row-close", |s| {
                                                s.text_color(theme.tab_close_icon_hovered)
                                            }),
                                        ),
                                ),
                        )
                    })
            })
            .collect();
        if switcher {
            return self.render_switcher(rows, &theme, &m, window, cx);
        }
        let count: SharedString = format!("{}", self.rows.len()).into();
        deferred(
            div()
                .key_context("Popup")
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::page_up))
                .on_action(cx.listener(Self::page_down))
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .absolute()
                .top(px(m.goto_top))
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(
                    div()
                        .occlude()
                        .w(px(m.goto_width))
                        .max_h(popup_max_height(window.viewport_size(), &m))
                        .flex()
                        .flex_col()
                        .rounded(px(m.popup_radius))
                        .border_1()
                        .border_color(theme.popup_border)
                        .bg(theme.popup_goto_bg)
                        .shadow(vec![BoxShadow {
                            color: theme.shadow_medium,
                            offset: point(px(0.), px(m.popup_shadow_offset_y)),
                            blur_radius: px(m.popup_shadow_blur),
                            spread_radius: px(0.),
                            inset: false,
                        }])
                        .font_family(theme.ui_font.clone())
                        .text_size(px(m.ui_font_size))
                        .text_color(theme.popup_text)
                        .child(
                            div()
                                .h(px(m.goto_header_height))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .px(px(m.goto_pad))
                                .pt(px(m.goto_tab_top))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child(self.title.clone())
                                .child(div().flex_1())
                                .child(
                                    div()
                                        .font_weight(FontWeight::NORMAL)
                                        .text_color(theme.text_secondary)
                                        .child(count),
                                ),
                        )
                        .child(popup_list(
                            div()
                                .id("list-rows")
                                .px(px(m.goto_pad))
                                .pb(px(m.goto_bottom_pad))
                                .children(rows),
                            "list-scrollbar",
                            &self.scroll,
                            &theme,
                            &m,
                        )),
                ),
        )
        .into_any_element()
    }
}

impl ListPopup {
    /// The switcher form (Fleet's "Switch Files", `SWITCHER_*`), centred
    /// in the window and as wide as its longest row (the owner's ask; Fleet
    /// hangs it from the editor's island, as wide as that): a semibold title
    /// alone, the rows' highlight 24 tall in their 26, each with its ×.
    fn render_switcher<R: IntoElement>(
        &self,
        rows: Vec<R>,
        theme: &Theme,
        m: &Metrics,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let rows: Vec<AnyElement> = rows
            .into_iter()
            .map(|row| {
                div()
                    .h(px(m.goto_row_pitch))
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(row)
                    .into_any_element()
            })
            .collect();
        let viewport = window.viewport_size();
        let room = |side: Pixels| (side - px(2. * m.switcher_margin)).max(px(0.));
        let card = div()
            .key_context("Popup Switcher")
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::page_up))
            .on_action(cx.listener(Self::page_down))
            .on_action(cx.listener(Self::confirm))
            .on_action(cx.listener(Self::cancel))
            .on_action(cx.listener(Self::delete))
            .min_w(px(m.switcher_min_width).min(room(viewport.width)))
            .max_w(room(viewport.width))
            .max_h(room(viewport.height))
            .flex()
            .flex_col()
            .occlude()
            .rounded(px(m.popup_radius))
            .border_1()
            .border_color(theme.popup_border)
            .bg(theme.popup_goto_bg)
            .shadow(vec![BoxShadow {
                color: theme.shadow_medium,
                offset: point(px(0.), px(m.popup_shadow_offset_y)),
                blur_radius: px(m.popup_shadow_blur),
                spread_radius: px(0.),
                inset: false,
            }])
            .font_family(theme.ui_font.clone())
            .text_size(px(m.ui_font_size))
            .text_color(theme.popup_text)
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                this.emit_once(ListPopupEvent::Cancel, cx);
            }))
            .when(self.holds(), |d| {
                d.on_modifiers_changed(cx.listener(Self::modifiers_changed))
            })
            .child(
                div()
                    .h(px(m.switcher_header_height))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .px(px(m.switcher_title_pad_x))
                    .font_weight(FontWeight::SEMIBOLD)
                    .whitespace_nowrap()
                    .child(self.title.clone()),
            )
            .child(popup_list(
                div()
                    .id("list-rows")
                    .pt(px(m.switcher_list_top))
                    .px(px(m.switcher_list_pad_x))
                    .pb(px(m.switcher_bottom_pad))
                    .whitespace_nowrap()
                    .children(rows),
                "list-scrollbar",
                &self.scroll,
                theme,
                m,
            ));
        // Centred in the window, whatever its size; the card alone takes
        // the pointer.
        deferred(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .flex()
                .items_center()
                .justify_center()
                .child(card),
        )
        .with_priority(1)
        .into_any_element()
    }
}

// ---- the tui skin ---------------------------------------------------------------

/// A list row in the tui skin (`docs/tui-skin.md`, Goto): ` ◆ name  dim/path`
/// with the matched chars coloured and a right column, in whole cells.
pub struct TuiRow {
    pub glyph: Option<(&'static str, Hsla)>,
    /// Cells before the glyph (an outline's depth).
    pub indent: usize,
    pub title: SharedString,
    /// Byte ranges of `title` in `completion.match.text`.
    pub highlights: Vec<Range<usize>>,
    pub detail: Option<SharedString>,
    pub right: Option<SharedString>,
    /// After `right`, two cells apart, kept whole when the column is cut
    /// (`fit_right`).
    pub right_tail: Option<SharedString>,
    pub italic: bool,
    /// The title in the secondary text colour (a disabled action).
    pub dim: bool,
}

impl TuiRow {
    pub fn text(title: impl Into<SharedString>) -> TuiRow {
        TuiRow {
            glyph: None,
            indent: 0,
            title: title.into(),
            highlights: Vec::new(),
            detail: None,
            right: None,
            right_tail: None,
            italic: false,
            dim: false,
        }
    }
}

/// The one-cell mark for an icon path (rule 3: no SVG in the tui skin):
/// `ƒ` callables, `◇` types (green for a trait, an interface or an impl, as
/// Fleet's badges have them, so an impl and its type differ), `▪` fields
/// and constants, a file's glyph by its type, `·` the rest.
pub fn icon_glyph(path: &str, theme: &Theme) -> (&'static str, Hsla) {
    let name = path.rsplit('/').next().unwrap_or(path);
    match name {
        "function" | "method" => ("ƒ", theme.icon_red),
        "interface" => ("◇", theme.icon_green),
        "class" | "enum" | "module" | "package" => ("◇", theme.icon_blue),
        "field" | "property" | "constant" | "variable" | "parameter" => ("▪", theme.icon_green),
        "file-rust" => skin::file_glyph("a.rs", theme),
        "file-toml" => skin::file_glyph("a.toml", theme),
        "file-json" => skin::file_glyph("a.json", theme),
        "file-markdown" => skin::file_glyph("a.md", theme),
        "file-javascript" => skin::file_glyph("a.js", theme),
        "file-typescript" => skin::file_glyph("a.ts", theme),
        "file-react" => skin::file_glyph("a.tsx", theme),
        "file-html" => skin::file_glyph("a.html", theme),
        "file-css" => skin::file_glyph("a.css", theme),
        "file-vue" => skin::file_glyph("a.vue", theme),
        "file-svelte" => skin::file_glyph("a.svelte", theme),
        "file-astro" => skin::file_glyph("a.astro", theme),
        "file-c" => skin::file_glyph("a.c", theme),
        "file-cpp" => skin::file_glyph("a.cpp", theme),
        // A connection, as the Database tool's tree marks one.
        "database" => ("◆", theme.text_secondary),
        _ => ("·", theme.text_tertiary),
    }
}

/// A right column in at most `cols` cells: `head  tail`, the tail (a
/// recent location's time) kept whole and the head (its enclosing symbol)
/// cut with `…`; a head left with fewer than two cells goes, blanks and
/// all, and a tail alone too long is cut as any text is.
pub fn fit_right(head: Option<&str>, tail: Option<&str>, cols: usize) -> String {
    let (head, tail) = match (head, tail) {
        (head, None) => return skin::fit_text(head.unwrap_or(""), cols),
        (None, Some(tail)) => return skin::fit_text(tail, cols),
        (Some(head), Some(tail)) => (head, tail),
    };
    let tail_cols = Cell::text_cols(tail);
    let room = cols.saturating_sub(tail_cols + 2);
    if room < 2 {
        return skin::fit_text(tail, cols);
    }
    format!("{}  {tail}", skin::fit_text(head, room))
}

/// One row of `cols` cells: a cell of margin, the indent, the glyph and a
/// space, the title (cut with `…`), two cells, the detail, then the right
/// column right-aligned with a cell of margin. Selected rows are filled.
pub fn tui_row(
    id: impl Into<ElementId>,
    row: TuiRow,
    cols: usize,
    selected: bool,
    cell: Cell,
    theme: &Theme,
) -> Stateful<Div> {
    let right = (row.right.is_some() || row.right_tail.is_some())
        .then(|| fit_right(row.right.as_deref(), row.right_tail.as_deref(), cols / 2));
    let right_cols = right.as_ref().map_or(0, |r| Cell::text_cols(r) + 2);
    let lead = 1 + row.indent + if row.glyph.is_some() { 2 } else { 0 };
    let avail = cols.saturating_sub(lead + 1 + right_cols);
    let full = row.title.to_string();
    let title = skin::fit_text(&full, avail);
    let kept = if title.len() < full.len() {
        title.len() - '…'.len_utf8()
    } else {
        title.len()
    };
    let highlights: Vec<(Range<usize>, HighlightStyle)> = row
        .highlights
        .into_iter()
        .filter(|r| r.end <= kept && r.start < r.end)
        .map(|r| {
            (
                r,
                HighlightStyle {
                    color: Some(theme.completion_match_text),
                    ..Default::default()
                },
            )
        })
        .collect();
    let title_cols = Cell::text_cols(&title);
    let detail = row.detail.and_then(|d| {
        let room = avail.saturating_sub(title_cols + 2);
        (room > 1).then(|| skin::fit_text(&d, room))
    });
    let text = if row.dim {
        theme.list_text_secondary
    } else if selected {
        theme.list_text_focused
    } else {
        theme.list_text
    };
    div()
        .id(id.into())
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(px(cell.h))
        .flex()
        .whitespace_nowrap()
        .overflow_hidden()
        .cursor_pointer()
        .text_color(text)
        .when(selected, |d| d.bg(theme.list_bg_focused))
        .when(!selected, |d| d.hover(|s| s.bg(theme.list_bg_hovered)))
        .child(div().w(cell.cols(1 + row.indent)).flex_shrink_0())
        .children(
            row.glyph
                .map(|(g, c)| div().w(cell.cols(2)).flex_shrink_0().text_color(c).child(g)),
        )
        .child(
            div()
                .flex_shrink_0()
                .when(row.italic, |d| d.italic())
                .child(StyledText::new(SharedString::from(title)).with_highlights(highlights)),
        )
        .children(detail.map(|d| {
            div()
                .flex_shrink_0()
                .pl(cell.cols(2))
                .text_color(theme.list_text_secondary)
                .child(SharedString::from(d))
        }))
        .child(div().flex_1())
        .children(right.map(|r| {
            div()
                .flex_shrink_0()
                .pr(cell.cols(1))
                .text_color(theme.text_tertiary)
                .child(SharedString::from(r))
        }))
}

/// A scroll bar laid over a box's column `col`, rows `from..to` (on a frame
/// line or a vertical rule, so the thumb sits on the line).
#[allow(clippy::too_many_arguments)]
pub fn tui_scrollbar(
    cell: Cell,
    col: usize,
    from: usize,
    to: usize,
    top: usize,
    visible: usize,
    total: usize,
    theme: &Theme,
    m: Metrics,
) -> impl IntoElement {
    let thumb = theme.scrollbar_thumb;
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            skin::paint_scrollbar(
                window,
                bounds,
                cell,
                top as f32,
                visible as f32,
                total as f32,
                None,
                thumb,
                &m,
            );
        },
    )
    .absolute()
    .left(cell.cols(col))
    .top(cell.rows(from))
    .w(px(cell.w))
    .h(cell.rows(to.saturating_sub(from)))
}

/// Where a popup under the toolbar starts in the tui skin: the first whole
/// row at or below Fleet's offset.
pub fn tui_top(cell: Cell, m: &Metrics) -> usize {
    (m.goto_top / cell.h).ceil() as usize
}

/// The rows a popup under the toolbar may take in all, frame included.
pub fn tui_max_rows(cell: Cell, m: &Metrics, window: &Window) -> usize {
    let all = Cell::fit(window.viewport_size().height, cell.h);
    let cap = (m.goto_max_height / cell.h).round() as usize;
    cap.min(all.saturating_sub(tui_top(cell, m) + 1)).max(4)
}

/// A popup's width in columns: Fleet's `px` width in whole cells, inside
/// the window with a cell to spare on each side.
pub fn tui_cols(width: f32, cell: Cell, window: &Window) -> usize {
    let all = Cell::fit(window.viewport_size().width, cell.w);
    ((width / cell.w).round() as usize)
        .min(all.saturating_sub(2))
        .max(10)
}

impl ListPopup {
    fn render_tui(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.global::<Theme>().clone();
        let m = *cx.global::<Metrics>();
        let cell = Cell::current(cx);
        let cols = tui_cols(m.goto_width, cell, window);
        let total = self.rows.len();
        let visible = total
            .min(tui_max_rows(cell, &m, window).saturating_sub(2))
            .max(1);
        self.tui_scroll.follow(self.selected, total, visible);
        let top = self.tui_scroll.top;
        let selected = self.selected;
        let rows: Vec<AnyElement> = self
            .rows
            .iter()
            .enumerate()
            .skip(top)
            .take(visible)
            .map(|(ix, row)| {
                let mut r = TuiRow::text(row.text.clone());
                r.glyph = row.icon.map(|p| icon_glyph(p, &theme));
                r.detail = row.detail.clone();
                r.right = row.right.clone();
                tui_row(
                    ElementId::NamedInteger("list-row".into(), ix as u64),
                    r,
                    cols - 2,
                    ix == selected,
                    cell,
                    &theme,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.selected = ix;
                    this.emit_once(ListPopupEvent::Open(ix), cx);
                }))
                .into_any_element()
            })
            .collect();
        let box_rows = visible + 2;
        let bg = theme.popup_goto_bg;
        let body = div()
            .id("list-rows")
            .size_full()
            .flex()
            .flex_col()
            .on_scroll(cx.listener(move |this, e, _, cx| {
                if this.tui_scroll.wheel(e, cell, total, visible) {
                    cx.notify();
                }
            }))
            .children(rows)
            .into_any_element();
        // The switcher names no count (Fleet's "Switch Files" has none).
        let count = SharedString::from(if self.switcher.is_some() {
            String::new()
        } else {
            format!(" {total} ")
        });
        self.released_before(window, cx);
        let holds = self.holds();
        deferred(
            div()
                .key_context(if self.switcher.is_some() {
                    "Popup Switcher"
                } else {
                    "Popup"
                })
                .track_focus(&self.focus_handle)
                .on_action(cx.listener(Self::up))
                .on_action(cx.listener(Self::down))
                .on_action(cx.listener(Self::page_up))
                .on_action(cx.listener(Self::page_down))
                .on_action(cx.listener(Self::confirm))
                .on_action(cx.listener(Self::cancel))
                .on_action(cx.listener(Self::delete))
                .when(holds, |d| {
                    d.on_modifiers_changed(cx.listener(Self::modifiers_changed))
                })
                .absolute()
                .top(cell.rows(tui_top(cell, &m)))
                .left(skin::centred_x(window.viewport_size().width, cols, cell))
                .child(
                    skin::boxed(
                        cell,
                        cols,
                        box_rows,
                        vec![skin::title(self.title.clone(), theme.text_primary)],
                        Vec::new(),
                        body,
                        bg,
                        theme.border_focused,
                        &theme,
                        m,
                    )
                    .occlude()
                    .child(skin::edge_strip_end(
                        cell,
                        0,
                        vec![div()
                            .text_color(theme.text_tertiary)
                            .child(count)
                            .into_any_element()],
                        bg,
                    ))
                    .child(skin::edge_strip(
                        cell,
                        box_rows - 1,
                        2,
                        cols.saturating_sub(4),
                        skin::hints(&[("⏎", "open"), ("esc", "close")], &theme),
                        bg,
                    ))
                    .child(tui_scrollbar(
                        cell,
                        cols - 1,
                        1,
                        box_rows - 1,
                        top,
                        visible,
                        total,
                        &theme,
                        m,
                    )),
                ),
        )
        .into_any_element()
    }
}

/// An input row of the tui skin: a cell of margin, a prompt cell (`›`,
/// `/`, `↪`, or a painted mark such as the search lens, in the list rows'
/// glyph column; `inputField.focusBorder`
/// while the field has the keyboard) and a space, then the field on `input_bg` to the end of the row with `trailing` (toggles, a
/// counter) after it.
pub fn tui_input_row(
    prompt: impl IntoElement,
    focused: bool,
    input: impl IntoElement,
    trailing: Vec<AnyElement>,
    theme: &Theme,
    cell: Cell,
) -> Div {
    div()
        .h(px(cell.h))
        .w_full()
        .flex_shrink_0()
        .flex()
        .child(
            div()
                .w(cell.cols(3))
                .flex_shrink_0()
                .pl(cell.cols(1))
                .text_color(if focused {
                    theme.input_focus_border
                } else {
                    theme.text_tertiary
                })
                .child(prompt),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .bg(theme.input_bg)
                .child(div().flex_1().min_w_0().h_full().child(input))
                .children(trailing),
        )
}

/// An option toggle of the tui skin: `[Aa]`, filled when on.
pub fn tui_toggle(
    id: impl Into<ElementId>,
    label: &str,
    on: bool,
    theme: &Theme,
    cell: Cell,
) -> Stateful<Div> {
    let text = format!("[{label}]");
    div()
        .id(id.into())
        .flex_shrink_0()
        .w(cell.cols(Cell::text_cols(&text)))
        .h(px(cell.h))
        .whitespace_nowrap()
        .cursor_pointer()
        .map(|d| {
            if on {
                d.bg(theme.toggle_on_bg)
                    .text_color(theme.toggle_on_text)
                    .hover(|s| s.bg(theme.toggle_on_bg_hovered))
            } else {
                d.text_color(theme.toggle_off_text)
                    .hover(|s| s.bg(theme.toggle_off_bg_hovered))
            }
        })
        .child(SharedString::from(text))
}

/// A cell of space in a row.
pub fn tui_gap(cell: Cell, n: usize) -> AnyElement {
    div().w(cell.cols(n)).flex_shrink_0().into_any_element()
}

/// A section heading inside a list body: `─ title ──────`, a rule with the
/// title set in a cell from its start.
pub fn tui_heading(
    title: SharedString,
    cols: usize,
    bg: Hsla,
    theme: &Theme,
    cell: Cell,
    m: Metrics,
) -> AnyElement {
    div()
        .relative()
        .flex_shrink_0()
        .w(cell.cols(cols))
        .h(px(cell.h))
        .child(skin::rule(cell, cols, theme.border, m))
        .child(
            div()
                .absolute()
                .top_0()
                .left(cell.cols(1))
                .bg(bg)
                .text_color(theme.text_tertiary)
                .whitespace_nowrap()
                .child(SharedString::from(format!(" {title} "))),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::fit_right;

    #[test]
    fn a_long_symbol_gives_way_to_the_time() {
        let symbol = "impl Workspace > fn open_a_rather_long_named_function";
        let right = fit_right(Some(symbol), Some("5 minutes ago"), 30);
        assert_eq!(right, "impl Workspace…  5 minutes ago");
        assert_eq!(right.chars().count(), 30);
    }

    #[test]
    fn what_fits_is_left_alone() {
        assert_eq!(fit_right(Some("fn main"), Some("now"), 30), "fn main  now");
        assert_eq!(fit_right(Some("fn main"), None, 30), "fn main");
        assert_eq!(fit_right(None, Some("now"), 30), "now");
    }

    #[test]
    fn a_symbol_with_no_room_goes_and_a_tail_alone_is_cut() {
        let tail = Some("5 minutes ago");
        assert_eq!(fit_right(Some("fn main"), tail, 16), "5 minutes ago");
        assert_eq!(fit_right(Some("fn main"), tail, 17), "f…  5 minutes ago");
        assert_eq!(fit_right(Some("fn main"), tail, 8), "5 minut…");
        assert_eq!(fit_right(Some("a long symbol"), None, 8), "a long …");
    }
}
